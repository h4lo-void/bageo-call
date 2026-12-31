// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call: what the AI says reaches the other side only while nothing
//! of theirs waits for the owner's yes ([`Consent::standing`]).
//!
//! While nothing waits, a reply goes out as it comes: no reply is kept a
//! moment longer for this. Once they have named a price, a condition or
//! another time that no offer handed over accounts for, or an offer waits for
//! the owner, or the owner said no, a reply the model makes up is not heard,
//! whatever its words are and in whatever language: the program cannot read a
//! free sentence for a yes in every language, so it does not try. What is
//! heard then is one of a few sentences the program has by heart
//! ([`lines`]): the model is told to say that one in its own voice, the reply
//! is kept until it is over, and it goes out only when its words are that
//! sentence and it is no longer than that sentence takes. A sentence made
//! ready for a state that has changed since is not played. No wait ends by
//! itself in letting a reply through.
//!
//! A language without its sentences gets none in another language: nothing
//! more is said, the call ends and the owner is told.
//!
//! Whether their words may carry a price, a condition or another time is told
//! three ways, any one of which is enough: a number nobody on the call had
//! said before (digits of any script, Chinese numbers), the word lists the
//! program has for money, conditions and hours, and the model handing an offer
//! over. What cannot be told for sure counts as open.

use unicode_normalization::UnicodeNormalization;

use crate::errands::consent::{self, Consent, Event, Line, Standing};
use crate::errands::unagreed::amount_in_words;
use crate::errands::universal::{money_mentions, names_add_charge, names_condition, names_term, numbers_in, MILLI};

mod lines;

/// Replies kept back in one state before the call is wound up.
const KEPT_MAX: usize = 3;
/// And before it ends with nothing said.
const KEPT_END: usize = 6;

/// What the call knows from the start, and what has been said on it.
pub(super) struct Known {
    /// Numbers that are no news: the task's, its hour, the AI's own.
    pub numbers: Vec<i128>,
    pub times: Vec<chrono::NaiveDateTime>,
    pub visit: bool,
    /// The task itself is about calling off, money back or money ahead.
    pub term_task: bool,
    /// The owner's number as given to the call; empty: none.
    pub phone: String,
}

impl Known {
    pub(super) fn new(task: &str, times: Vec<chrono::NaiveDateTime>, visit: bool, phone: &str) -> Self {
        use chrono::{Datelike, Timelike};
        let mut numbers = numbers_in(task);
        for t in &times {
            // Not the day of the month: "two hours at most" is no news on the 2nd otherwise.
            let parts = [i128::from(t.year()), i128::from(t.hour()), i128::from(t.hour() % 12), i128::from(t.minute())];
            numbers.extend(parts.iter().map(|n| n * MILLI));
        }
        Known { numbers, times, visit, term_task: names_term(task), phone: digits_of(phone) }
    }
}

pub(super) struct Message<'a> {
    pub raw: &'a str,
    /// Bytes of the model's audio in it (24 kHz, 16 bit).
    pub audio: u64,
    pub words: Option<&'a str>,
    pub turn_complete: bool,
    pub generation_complete: bool,
    pub cut: bool,
    /// It calls a function.
    pub called: bool,
    /// It asks the owner something: all it hands over with the question.
    pub asks: Option<&'a str>,
    /// It hands an offer over.
    pub offers: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Take {
    /// Handled as any message.
    Pass,
    /// Kept, or of a reply that is not heard: not handled.
    Kept,
    /// These are handled now, in order.
    Go(Vec<String>),
    /// Not heard, and the model is told this.
    Tell(String),
    /// Nothing more can be said: the call ends.
    HangUp,
}

enum Turn {
    None,
    /// Going out as it comes. `muted`: they named something new while it did.
    Flowing { words: String, muted: bool },
    /// Kept until it is over: `line` is what it is to say.
    Held { line: Line, version: usize, messages: Vec<String>, words: String, audio: u64 },
    /// Not heard, to its end. `ended`: only the end of its turn is still to come.
    Dropping { ended: bool },
}

pub(super) struct VoiceFloor {
    lines: Option<&'static lines::Lines>,
    /// The AI speaks as the owner: the sentences are not its to say.
    own_voice: bool,
    known: Known,
    turn: Turn,
    /// Messages let go that are on their way through again.
    pass: usize,
    /// The sentence the model was told to say, and the state it was for.
    expect: Option<(Line, usize)>,
    /// The AI has said what it calls for.
    stated: bool,
    /// AI turns begun so far.
    rounds: u64,
    /// The closing sentence went out: the call ends when it has played.
    closed: bool,
    /// What is queued of the reply going out is not to be played.
    flush: bool,
}

impl VoiceFloor {
    /// `code`: the language spoken on the call; `own_voice`: the AI speaks as the owner.
    pub(super) fn new(known: Known, code: &str, cantonese: bool, own_voice: bool) -> Self {
        // The sentences speak of "the person I am calling for".
        let lines = if own_voice { None } else { lines::of(code, cantonese) };
        VoiceFloor { lines, own_voice, known, turn: Turn::None, pass: 0, expect: None, stated: false, rounds: 0, closed: false, flush: false }
    }

    /// The call went on in another language.
    pub(super) fn language(&mut self, code: &str, cantonese: bool) {
        self.lines = if self.own_voice { None } else { lines::of(code, cantonese) };
    }

    /// The closing sentence has gone out.
    pub(super) fn closed(&self) -> bool {
        self.closed
    }

    /// What is queued of the reply going out is not to be played. Once.
    pub(super) fn take_flush(&mut self) -> bool {
        std::mem::take(&mut self.flush)
    }

    /// The call goes on over a new connection: nothing made on the old one is played.
    pub(super) fn reconnected(&mut self, c: &mut Consent) {
        if matches!(self.turn, Turn::Held { .. }) {
            c.note(Event::Kept);
        }
        (self.turn, self.pass, self.expect) = (Turn::None, 0, None);
        c.note(Event::Reconnected);
    }

    /// Words of theirs. Some: a reply going out stops here, what is queued of it
    /// is not played, and the model is told this.
    pub(super) fn their_words(&mut self, said: &str, c: &mut Consent) -> Option<Take> {
        let said: String = said.nfc().collect();
        let (rest, runs) = phone_runs(&said, &self.known.phone);
        for run in runs {
            let same = same_phone(&self.known.phone, &run);
            if same || c.phone() != consent::Phone::NotGiven {
                c.note(Event::PhoneBack { same });
            }
        }
        let (numbers, money, more, worded) = terms_in(&rest, &self.known)?;
        // Before the AI has said what it calls for, a bare number is their greeting's.
        if !self.stated && !worded {
            return None;
        }
        c.terms(self.rounds, numbers, money, more);
        match &mut self.turn {
            Turn::Flowing { muted, .. } if self.stated && !*muted => {
                *muted = true;
                c.note(Event::Kept);
                Some(self.tell(c))
            }
            _ => None,
        }
    }

    /// A message of the server's.
    pub(super) fn message(&mut self, m: &Message<'_>, c: &mut Consent) -> Take {
        if self.pass > 0 {
            self.pass -= 1;
            return Take::Pass;
        }
        if m.called {
            // What the model asks the owner about is theirs to say yes to when it has a
            // number in it nobody had said: the model read it out of their words.
            if let Some((numbers, money, more, _)) = m.asks.and_then(|q| terms_in(q, &self.known)) {
                c.terms(self.rounds, numbers, money, more);
            }
            if matches!(self.turn, Turn::Dropping { .. }) {
                // A reply being dropped ends where the model calls a function.
                self.turn = Turn::None;
            } else if let Turn::Flowing { muted, .. } = &mut self.turn {
                // It began to answer an offer and only then hands it over: the rest of
                // that answer is not heard.
                if m.offers && self.stated && !*muted {
                    *muted = true;
                    self.flush = true;
                    c.note(Event::Kept);
                }
            }
            return Take::Pass;
        }
        let speech = m.audio > 0 || m.words.is_some();
        let over = m.turn_complete || m.generation_complete || m.cut;
        if !speech && !over {
            return Take::Pass;
        }
        if let Turn::Dropping { ended } = &mut self.turn {
            if m.cut || m.turn_complete {
                self.turn = Turn::None;
                return Take::Kept;
            }
            if m.generation_complete {
                *ended = true;
                return Take::Kept;
            }
            if !*ended {
                return Take::Kept;
            }
            // Speech after its end is the next reply.
            self.turn = Turn::None;
        }
        match std::mem::replace(&mut self.turn, Turn::None) {
            Turn::None if !speech => Take::Pass,
            Turn::None => self.begins(m, over, c),
            Turn::Flowing { mut words, muted } => {
                words.push_str(m.words.unwrap_or_default());
                if over {
                    self.flowed(&words, m.cut || muted, c);
                } else {
                    self.turn = Turn::Flowing { words, muted };
                }
                match (muted, speech, over) {
                    (false, _, _) => Take::Pass,
                    (true, _, false) => Take::Kept,
                    // The session saw this turn begin: it sees its end too.
                    (true, _, true) => self.end_only(m),
                }
            }
            Turn::Held { line, version, mut messages, mut words, audio } => {
                messages.push(m.raw.to_string());
                words.push_str(m.words.unwrap_or_default());
                let audio = audio.saturating_add(m.audio);
                if !over {
                    self.turn = Turn::Held { line, version, messages, words, audio };
                    return Take::Kept;
                }
                if !m.turn_complete && !m.cut {
                    self.turn = Turn::Dropping { ended: true };
                }
                let text = self.lines.map(|l| l.text(line)).unwrap_or_default();
                if !m.cut && version == c.version() && same_line(&words, text) && fits(audio, text) {
                    self.turn = Turn::None;
                    self.pass = messages.len();
                    self.closed |= line == Line::Close;
                    c.note(Event::Said(line));
                    return Take::Go(messages);
                }
                c.note(Event::Kept);
                if m.cut {
                    // They are talking: what they say comes first.
                    return Take::Kept;
                }
                self.tell(c)
            }
            Turn::Dropping { .. } => Take::Kept,
        }
    }

    fn begins(&mut self, m: &Message<'_>, over: bool, c: &mut Consent) -> Take {
        self.rounds += 1;
        let standing = c.standing();
        if standing == Standing::Ended {
            self.turn = if over && (m.turn_complete || m.cut) { Turn::None } else { Turn::Dropping { ended: m.generation_complete } };
            c.note(Event::Kept);
            return Take::Kept;
        }
        if standing == Standing::Free || !self.stated {
            self.expect = None;
            let words = m.words.unwrap_or_default().to_string();
            if over {
                self.flowed(&words, m.cut, c);
            } else {
                self.turn = Turn::Flowing { words, muted: false };
            }
            return Take::Pass;
        }
        let rest = if over && (m.turn_complete || m.cut) { Turn::None } else { Turn::Dropping { ended: m.generation_complete } };
        match self.expect.take() {
            Some((line, version)) if !over => {
                self.turn = Turn::Held { line, version, messages: vec![m.raw.to_string()], words: m.words.unwrap_or_default().to_string(), audio: m.audio };
                Take::Kept
            }
            _ => {
                // The model's own words while something waits for a yes: not heard.
                self.turn = rest;
                c.note(Event::Kept);
                self.tell(c)
            }
        }
    }

    /// A reply went out as it came: what it said is no news when they say it back.
    fn flowed(&mut self, words: &str, cut: bool, c: &mut Consent) {
        let said = numbers_in(words);
        self.stated |= self.known.numbers.is_empty() || said.iter().any(|n| self.known.numbers.contains(n));
        self.known.numbers.extend(said);
        c.note(Event::Flowed);
        if self.known.phone.is_empty() {
            return;
        }
        let digits = digits_of(words);
        let local = self.known.phone.trim_start_matches('0');
        if digits.contains(&self.known.phone) || (local.len() >= 7 && digits.contains(local)) {
            c.note(Event::PhoneSaid { whole: !cut });
        } else if self.known.phone.len() >= 7 && digits.len() >= 4 && self.known.phone.contains(&digits[digits.len().saturating_sub(4)..]) && digits.len() < self.known.phone.len() {
            c.note(Event::PhoneSaid { whole: false });
        }
    }

    /// The end of a turn whose audio is not heard any more, without that audio.
    fn end_only(&mut self, m: &Message<'_>) -> Take {
        let mut content = serde_json::Map::new();
        for (key, on) in [("turnComplete", m.turn_complete), ("generationComplete", m.generation_complete), ("interrupted", m.cut)] {
            if on {
                content.insert(key.to_string(), serde_json::Value::Bool(true));
            }
        }
        self.pass = 1;
        Take::Go(vec![serde_json::json!({ "serverContent": content }).to_string()])
    }

    /// What the model is told now that a reply of its own was not heard.
    fn tell(&mut self, c: &mut Consent) -> Take {
        let Some(lines) = self.lines else {
            c.note(Event::Ended);
            return Take::HangUp;
        };
        let kept = c.kept_since_change();
        let said = [Line::Asking, Line::Waiting, Line::Close, Line::Declined, Line::NotSettled].map(|line| c.said_since_change(line) > 0);
        let (line, hand_over) = match c.standing() {
            Standing::Free | Standing::Ended => return Take::Kept,
            Standing::Asking if !said[0] => (Line::Asking, false),
            Standing::Asking if !said[1] => (Line::Waiting, false),
            // They were told twice that the owner is being asked: quiet until the answer.
            Standing::Asking => return Take::Kept,
            _ if kept >= KEPT_END => {
                c.note(Event::Ended);
                return Take::HangUp;
            }
            _ if kept > KEPT_MAX || said[2] => (Line::Close, false),
            Standing::Refused if !said[3] => (Line::Declined, true),
            Standing::Open if !said[4] => (Line::NotSettled, true),
            _ => {
                self.expect = None;
                return Take::Tell(note("Say nothing to them now. Hand what they have just named or offered over with check_proposal first, with every amount, time and condition as they said it; when it is only a question of theirs, pass it on with ask_owner."));
            }
        };
        self.expect = Some((line, c.version()));
        let then = if hand_over { " Right after it, hand what they have named or offered over with check_proposal, with every amount, time and condition as they said it; when it is only a question of theirs, pass it on with ask_owner." } else { "" };
        Take::Tell(note(&format!("Say this one sentence now, word for word, with nothing before it and nothing after it: «{}»{then}", lines.text(line))))
    }
}

fn note(text: &str) -> String {
    crate::prompts::client_turn(&format!("[System note, not said by the other person] The other side heard nothing of what you just began to say: something they named is not agreed by the person you call for. {text}"))
}

/// The numbers `words` of theirs have that nobody said before, those of them named as
/// money (each with its readings), and whether they add a charge. None: nothing in them
/// that the owner would have to say yes to, as far as can be told.
fn terms_in(words: &str, known: &Known) -> Option<(Vec<i128>, Vec<Vec<i128>>, bool, bool)> {
    let numbers: Vec<i128> = numbers_in(words).into_iter().filter(|n| *n != MILLI && !known.numbers.contains(n)).collect();
    let money: Vec<Vec<i128>> = money_mentions(words).iter().map(|m| numbers_in(m)).filter(|n| !n.is_empty() && !n.iter().any(|n| known.numbers.contains(n))).collect();
    let more = names_add_charge(words);
    let worded = more
        || !money_mentions(words).is_empty()
        // Money with its number written out ("fifty dollars"): asked only where no digit says it.
        || (numbers_in(words).iter().all(|n| *n == MILLI) && amount_in_words(words))
        || consent::names_cost(words)
        || (!known.term_task && names_term(words))
        || names_condition(words, known.visit)
        || super::offer_hold::names_other_time(words, &known.times);
    (!numbers.is_empty() || worded).then_some((numbers, money, more, worded))
}

/// A digit as typed or as said one by one in Chinese.
fn digit(c: char) -> Option<char> {
    crate::extract::typed_digit(c).or_else(|| "零一二三四五六七八九".chars().position(|d| d == c).and_then(|n| char::from_digit(n as u32, 10))).or((c == '〇').then_some('0'))
}

fn digits_of(text: &str) -> String {
    text.chars().filter_map(digit).collect()
}

/// `text` without the runs of digits that are the owner's number said back, right or
/// wrong, and those runs. A price of seven digits is none of them.
fn phone_runs(text: &str, owner: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let sep = |c: char| matches!(c, ' ' | '-' | '－' | '、' | '(' | ')' | '.' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let (mut out, mut runs, mut i) = (String::new(), Vec::new(), 0);
    while i < chars.len() {
        if digit(chars[i]).is_none() && chars[i] != '+' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        let mut last = i;
        while j < chars.len() && (digit(chars[j]).is_some() || sep(chars[j]) || (j == i && chars[j] == '+')) {
            if digit(chars[j]).is_some() {
                last = j + 1;
            }
            j += 1;
        }
        let run: String = chars[i..last.max(i + 1)].iter().collect();
        let digits = digits_of(&run);
        if owner.len() >= 7 && digits.len() >= 7 && near(owner, &digits) {
            runs.push(digits);
            out.push(' ');
        } else {
            out.push_str(&run);
        }
        i = last.max(i + 1);
    }
    (out, runs)
}

/// `given` is `owner`'s number, as dialled there or from abroad.
fn same_phone(owner: &str, given: &str) -> bool {
    let abroad = |home: &str, far: &str| home.starts_with('0') && far.len() > home.len() - 1 && far.len() <= home.len() + 2 && far.ends_with(&home[1..]);
    !owner.is_empty() && (owner == given || abroad(owner, given) || abroad(given, owner))
}

/// `digits` is `owner`'s number or a slip of it: a few digits lost, added or changed.
fn near(owner: &str, digits: &str) -> bool {
    if same_phone(owner, digits) {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (owner.chars().collect(), digits.chars().collect());
    a.len().abs_diff(b.len()) <= 3 && distance(&a, &b) <= 3
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (last + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            last = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

fn letters(text: &str) -> Vec<char> {
    crate::zh_tw::to_tw(text).nfkc().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric()).collect()
}

/// The words heard of a reply are the sentence it was to say, give or take what
/// speech-to-text does to a word.
fn same_line(said: &str, line: &str) -> bool {
    let (a, b) = (letters(said), letters(line));
    !b.is_empty() && distance(&a, &b) <= (b.len() / 8).max(1)
}

/// The reply is no longer than the sentence takes to say, so nothing rides on it unheard.
fn fits(audio: u64, line: &str) -> bool {
    let chars = letters(line);
    let wide = chars.iter().filter(|c| u32::from(**c) >= 0x0E00).count();
    let secs = 2.0 + wide as f64 * 0.45 + (chars.len() - wide) as f64 * 0.14;
    (audio as f64) / 48_000.0 <= secs
}

#[cfg(test)]
mod tests;
