// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call: what the AI says while something of theirs waits for the
//! owner's yes ([`Consent::standing`]) is looked at before the other side
//! hears it.
//!
//! While nothing waits, a reply goes out as it comes: no reply is kept a
//! moment longer for this. Once they have named a price, a condition or
//! another time that neither an offer handed over nor the owner's own words
//! account for, or an offer waits for the owner, or the owner said no, a
//! reply is kept until it is over and goes out only when
//!
//! - it gives no telephone number, in digits or in the words the program has
//!   for them, nor any other long number,
//! - every number in it is one the task, the AI before, or the owner
//!   themselves said: never one that only the other side named,
//! - it is not one of the sentences the program knows for taking, ordering or
//!   accepting, and
//! - it is no longer than a few sentences.
//!
//! So the AI can say in its own words, in any language, that it is asking, and
//! pass on what the owner answered, their limits too; it cannot say their
//! price or time back as agreed, nor give what a booking is written down with.
//! A plain "yes" with no number in a language the program has no words for is
//! what this cannot tell: the model is told each time what it may say, and
//! their side has no number and no name to book on.
//!
//! A reply that does not go out is not heard at all, and the model is told
//! why and what it may say instead; never while a function call of its own is
//! open, whose answer tells it what to do. Nobody asked yet: it is told to hand
//! the matter over, and when it does not the program asks the owner itself.
//! Only after several replies in a row were kept does the call wind up, and
//! no wait ends by itself in letting a reply through.
//!
//! On a simple errand ([`crate::errands::simple`]) nobody is asked, and a reply is a question
//! or a goodbye: it need not be short, and it is not kept to its end. Each sentence goes out
//! once it has been looked at, and the rest is stopped where one may not. (The model's audio
//! comes about as fast as it is spoken: kept to the end, ten seconds of a reply were ten
//! seconds of silence.) Whether their words have anything in them that the errand has not,
//! and whether a sentence takes it, is beside the lists asked of a small model
//! ([`crate::errands::simple::judge`]): the floor says what it wants to know
//! ([`VoiceFloor::take_asks`]), is told ([`VoiceFloor::judged`]) and goes on from there
//! ([`VoiceFloor::step`]). What is not known in time is not said.
//!
//! Whether their words may carry a price, a condition or another time is told
//! three ways, any one of which is enough: a number nobody on the call had
//! said before (digits of any script, Chinese numbers), the word lists the
//! program has for money, conditions and hours, and what the model itself
//! hands over or asks the owner. What cannot be told for sure counts as open.

use unicode_normalization::UnicodeNormalization;

use crate::errands::consent::{self, Consent, Event, Standing};
use crate::errands::simple::judge::{About, Ask, Says};
use crate::errands::unagreed::{amount_in_words, takes_it};
use crate::errands::universal::{money_mentions, names_add_charge, names_condition, names_term, numbers_in, MILLI};
use crate::said_number::Own;

/// Replies kept back in one state before the call is wound up.
const KEPT_MAX: usize = 3;
/// And before it ends with nothing said.
const KEPT_END: usize = 6;
/// Audio of a reply that is looked at, at most (24 kHz, 16 bit): 20 seconds.
const LONG: u64 = 48_000 * 20;
/// The same while nobody has answered, and its letters (two for a letter, five for a
/// character of the scripts that write a word in one or two).
const SHORT_AUDIO: u64 = 48_000 * 8;
const SHORT: usize = 150;
/// How often the other side hears that the owner has to be asked, or is being asked, before
/// anybody has answered. After that the answer is waited for in quiet.
const ASKING_MAX: usize = 2;
/// Letters of what they said while something waited that the model is given back.
const WAITED: usize = 400;

/// What the call knows from the start, and what has been said on it.
pub(super) struct Known {
    /// Numbers that are no news: the task's, its hour, the AI's own.
    pub numbers: Vec<i128>,
    /// The amounts of money the task itself names.
    pub money: Vec<i128>,
    pub times: Vec<chrono::NaiveDateTime>,
    pub visit: bool,
    /// The task itself is about calling off, money back or money ahead.
    pub term_task: bool,
    /// The owner's number as given to the call; empty: none.
    pub phone: String,
    /// The same, as it is said in words.
    pub own: Option<Own>,
    pub task: String,
    /// The errand as the small model gets it.
    pub judged_by: String,
    /// The AI speaks as the owner themselves.
    pub own_voice: bool,
    /// The day it is at the place called: "tomorrow" in their words counts from it. None:
    /// the day here.
    pub today: Option<chrono::NaiveDate>,
}

impl Known {
    pub(super) fn new(task: &str, times: Vec<chrono::NaiveDateTime>, visit: bool, phone: &str, own: Option<Own>) -> Self {
        use chrono::{Datelike, Timelike};
        let mut numbers = numbers_in(task);
        for t in &times {
            // Not the day of the month: "two hours at most" is no news on the 2nd otherwise.
            let parts = [i128::from(t.year()), i128::from(t.hour()), i128::from(t.hour() % 12), i128::from(t.minute())];
            numbers.extend(parts.iter().map(|n| n * MILLI));
        }
        let money = money_mentions(task).iter().flat_map(|m| numbers_in(m)).collect();
        Known { numbers, money, times, visit, term_task: names_term(task), phone: digits_of(phone), own, task: task.to_string(), judged_by: task.to_string(), own_voice: false, today: None }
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
    /// A function call of the model's is open: its answer tells it what to do.
    pub busy: bool,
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

/// Why a reply is not heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Its words did not come: nobody knows what it says.
    Unheard,
    Long,
    /// A telephone number or another long number.
    Booking,
    /// A number only the other side has said.
    Number,
    /// It takes, orders or accepts.
    Takes,
    /// They named something new while it went out.
    Theirs,
    /// It says once more what they have heard twice, and nobody can be asked.
    Again,
    /// It tells them something of the person that the AI was not given.
    Invents,
}

/// A reply of a simple errand that is looked at as it comes.
#[derive(Default)]
struct Look {
    /// What of it has not gone out yet, and all its words and audio so far.
    messages: Vec<String>,
    words: String,
    audio: u64,
    /// The question about it that is open, the words it was asked of, how many of the
    /// messages they came with, and the answer (Some(None): none in time).
    asked: Option<u64>,
    asked_words: String,
    upto: usize,
    answer: Option<Option<Says>>,
    fine: bool,
    /// Some of it has gone out.
    out: bool,
    /// It is over; the second: with `turnComplete`.
    over: bool,
    complete: bool,
}

enum Turn {
    None,
    /// Going out as it comes. `muted`: they named something new while it did.
    Flowing { words: String, muted: bool },
    /// Kept until it is over.
    Held { messages: Vec<String>, words: String, audio: u64 },
    /// Looked at sentence by sentence (the simple errand).
    Look(Look),
    /// Some of it went out and the rest may not.
    Stopped,
    /// Not heard, to its end. `ended`: only the end of its turn is still to come.
    Dropping { ended: bool },
}

pub(super) struct VoiceFloor {
    known: Known,
    turn: Turn,
    /// Messages let go that are on their way through again.
    pass: usize,
    /// The AI's first turn is over: it has said who calls.
    stated: bool,
    /// AI turns begun so far.
    rounds: u64,
    /// The model was told to say goodbye: what it says next ends the call.
    closing: bool,
    closed: bool,
    /// What is queued of the reply going out is not to be played.
    flush: bool,
    /// The owner is to be asked by the program itself: their words to show them.
    ask: Option<String>,
    /// A reply went out that may say the owner has to be asked, and the model has handed
    /// what they named to nobody: the program asks once this turn is over.
    at_end: bool,
    /// The model has handed over what they last named: an offer, or a question that shows it.
    handed: bool,
    /// Numbers of theirs an answer of the owner's named and left with no yes ("520 is too
    /// much"): the program asks about them once more when the other side has spoken again
    /// and the model hands them to nobody (`again`: once the turn under way is over).
    left: Option<Vec<i128>>,
    again: bool,
    /// The numbers of theirs the program has asked the owner about a second time: once each.
    reasked: Option<Vec<i128>>,
    /// Their words of the turns in which they named something, by the round they came in.
    named: Vec<(u64, String)>,
    /// What they said while something waited for the owner's yes: what they asked for then
    /// is still theirs to get once the yes is there.
    waited: Vec<String>,
    /// Their words since the AI last began to speak, and what was found in them.
    theirs: String,
    found: Option<(Vec<i128>, Vec<Vec<i128>>, bool, bool)>,
    runs: usize,
    /// Their words the reply under way answers.
    answering: String,
    /// A simple errand: what is to be asked of the small model, the question about their
    /// last words that is open, and that those ask for a detail nobody gave.
    judge: bool,
    asks: Vec<Ask>,
    asked: u64,
    theirs_asked: Option<u64>,
    detail: bool,
    /// What they said that the small model took for more than the errand has: from then on
    /// each reply is looked at. It closes nothing by itself. ("The window is gone, would an
    /// ordinary table do?" was taken for that, and the table the errand allows was lost.)
    offers: Vec<String>,
    /// Replies not heard for taking such a thing, since one was heard whole.
    took: usize,
    /// What is done once the end of a stopped reply is through.
    then: Option<Take>,
    /// Questions about replies in a row that had no answer, and replies not heard for
    /// something made up.
    unjudged: usize,
    invented: usize,
}

impl VoiceFloor {
    pub(super) fn new(known: Known) -> Self {
        VoiceFloor { known, turn: Turn::None, pass: 0, stated: false, rounds: 0, closing: false, closed: false, flush: false, ask: None, at_end: false, handed: false, left: None, again: false, reasked: None, named: Vec::new(), waited: Vec::new(), theirs: String::new(), found: None, runs: 0, answering: String::new(), judge: crate::errands::simple::on(), asks: Vec::new(), asked: 0, theirs_asked: None, detail: false, offers: Vec::new(), took: 0, then: None, unjudged: 0, invented: 0 }
    }

    /// A reply is under way and not heard yet, or was let go this moment: the line is quiet,
    /// and the model is not.
    pub(super) fn holding(&self) -> bool {
        matches!(&self.turn, Turn::Held { .. }) || matches!(&self.turn, Turn::Look(l) if !l.out) || self.pass > 0 || self.then.is_some()
    }

    /// The goodbye the model was told to say has gone out.
    pub(super) fn closed(&self) -> bool {
        self.closed
    }

    /// What is queued of the reply going out is not to be played. Once.
    pub(super) fn take_flush(&mut self) -> bool {
        std::mem::take(&mut self.flush)
    }

    /// The model did not hand over what they named: the program asks the owner, with these
    /// words of theirs. Once.
    pub(super) fn take_ask(&mut self) -> Option<String> {
        self.ask.take()
    }

    /// What the other side said while something of theirs waited for the owner's yes, for
    /// the model once the yes is there: what they asked for in it goes out with the yes.
    pub(super) fn waited(&self) -> Option<String> {
        // And what they have said since the AI last spoke: no reply has answered that yet.
        let all = self.waited.iter().map(String::as_str).chain([self.theirs.as_str()]).collect::<Vec<_>>().join(" ");
        let from = all.char_indices().rev().nth(WAITED - 1).map_or(0, |(i, _)| i);
        Some(all[from..].trim().to_string()).filter(|w| !w.is_empty())
    }

    /// Their words in which they named what is open, the latest turns of them.
    fn their_named(&self) -> Option<String> {
        let all = self.named.iter().map(|(_, t)| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        Some(all).filter(|t| !t.is_empty()).or_else(|| Some(self.answering.trim().to_string()).filter(|t| !t.is_empty()))
    }

    /// A question of the model's went to the owner, showing the numbers `shows`: its own
    /// words and, beside them, the other side's that hold a number it had left out. One that
    /// shows the owner what they named has put it to them: the program does not send their
    /// words as a card of its own, which took the place of that question while the owner was
    /// answering it (delivery-zh-TW-01).
    pub(super) fn asked_as_sent(&mut self, shows: &[i128], c: &Consent) {
        if c.shows_open(shows) {
            (self.handed, self.at_end) = (true, false);
        }
    }

    /// The numbers in what the model asks the owner (`asks`: the call of its function, or
    /// the question alone) that are the other side's to say yes to, and those of them named
    /// as money. Its question only: the choices it offers with it are its own answers to it,
    /// and "both of them" among them is no condition of anybody's (cross-en-02: «兩者皆有»
    /// was taken for a two they had named, and the owner was asked to agree to a time they
    /// had only said back). A number written out in words counts where the question names
    /// it as money or the other side has said it on this call: "the two of them", "a couple
    /// of things", a counter or a turn of phrase of the model's own is nobody's to agree to,
    /// in whichever language. One in figures counts as it did.
    fn asked_terms(&self, asks: &str) -> Option<(Vec<i128>, Vec<Vec<i128>>)> {
        let question = serde_json::from_str::<serde_json::Value>(asks).ok().and_then(|v| v.get("question").and_then(serde_json::Value::as_str).map(str::to_string)).unwrap_or_else(|| asks.to_string());
        let (numbers, money, ..) = terms_in(&question, &self.known)?;
        let worded = numbers_in(&question.chars().map(|c| if crate::extract::typed_digit(c).is_some() { ' ' } else { c }).collect::<String>());
        let heard = numbers_in(&self.named.iter().map(|(_, t)| t.as_str()).chain(self.waited.iter().map(String::as_str)).chain([self.answering.as_str(), self.theirs.as_str()]).collect::<Vec<_>>().join(" "));
        let figured = numbers_in(&question.chars().map(|c| if crate::extract::typed_digit(c).is_some() || matches!(c, '.' | ',') { c } else { ' ' }).collect::<String>());
        let numbers: Vec<i128> = numbers.into_iter().filter(|n| !worded.contains(n) || figured.contains(n) || heard.contains(n) || money.iter().flatten().any(|m| m == n)).collect();
        (!numbers.is_empty()).then_some((numbers, money))
    }

    /// A turn of the model's is over. It said that the owner has to be asked and handed
    /// what they named to nobody: only once the question is on its way is that true.
    fn turn_over(&mut self, c: &Consent) {
        let again = std::mem::take(&mut self.again);
        if std::mem::take(&mut self.at_end) && !self.handed && c.standing() == Standing::Open && !c.owner_has_answered() {
            self.ask = self.their_named();
        } else if again && !self.handed && c.standing() == Standing::Open && c.owner_has_answered() {
            // The owner found it too much or said something else of it, the other side has
            // spoken since and the model hands nothing over: they are asked once more.
            if let Some(numbers) = self.left.take().filter(|n| self.reasked.as_ref() != Some(n)) {
                self.ask = self.their_named();
                self.reasked = Some(numbers);
            }
        }
    }

    /// The owner has answered a question in their own words. Some: the answer left what
    /// they named with no yes and has none of its numbers in it (the model's question
    /// showed the swap and the price, and "fish instead is fine" came back): nobody would
    /// ask about the price again, so the program puts their words to the owner now. Once
    /// for the same numbers. An answer that names them and is no yes to them ("520 is too
    /// much") goes to the other side first ([`Self::turn_over`]).
    pub(super) fn owner_answered(&mut self, c: &Consent) -> Option<String> {
        if c.standing() != Standing::Open {
            return None;
        }
        let (numbers, unnamed) = c.left_open()?;
        // The question that showed it to the owner has its answer: it is with nobody again.
        (self.handed, self.at_end) = (false, false);
        if self.reasked.as_ref() == Some(&numbers) {
            return None;
        }
        if !unnamed {
            self.left = Some(numbers);
            return None;
        }
        self.reasked = Some(numbers);
        self.their_named()
    }

    /// The call goes on over a new connection: nothing made on the old one is played.
    pub(super) fn reconnected(&mut self, c: &mut Consent) {
        if matches!(self.turn, Turn::Held { .. } | Turn::Look(_)) {
            c.note(Event::Kept);
        }
        (self.turn, self.pass) = (Turn::None, 0);
        (self.theirs_asked, self.then) = (None, None);
        self.asks.clear();
        c.note(Event::Reconnected);
    }

    /// Words of theirs, as they come. Some: a reply going out stops here and what is
    /// queued of it is not played.
    pub(super) fn their_words(&mut self, said: &str, busy: bool, c: &mut Consent) -> Option<Take> {
        self.theirs.push_str(said);
        if self.judge && self.stated && weight(&self.theirs) > 10 {
            self.detail = false;
            self.theirs_asked = Some(self.ask(About::Theirs, self.theirs.clone(), String::new()));
        }
        let all: String = self.theirs.nfc().collect();
        let (rest, runs) = phone_runs(&all, &self.known.phone);
        for run in runs.iter().skip(self.runs) {
            let same = same_phone(&self.known.phone, run);
            if same || c.phone() != consent::Phone::NotGiven {
                c.note(Event::PhoneBack { same });
            }
        }
        self.runs = runs.len();
        // The rest of a turn in which they named something belongs to it.
        if let Some((_, turn)) = self.named.last_mut().filter(|(round, _)| *round == self.rounds) {
            turn.clone_from(&rest);
        }
        let (numbers, money, more, worded, soft) = terms_in(&rest, &self.known)?;
        // Before the AI has said who calls, a bare number is their greeting's.
        if !self.stated && !worded {
            return None;
        }
        let found = (numbers, money, more, soft);
        if self.found.as_ref() == Some(&found) {
            return None;
        }
        self.found = Some(found.clone());
        self.handed = false;
        if self.named.last().is_none_or(|(round, _)| *round != self.rounds) {
            self.named.push((self.rounds, rest.clone()));
            let old = self.named.len().saturating_sub(2);
            self.named.drain(..old);
        }
        if soft {
            c.soft_terms(self.rounds);
        } else {
            c.terms(self.rounds, found.0, found.1, found.2, false);
        }
        match &mut self.turn {
            Turn::Flowing { muted, .. } if self.stated && !*muted => {
                *muted = true;
                c.note(Event::Kept);
                Some(if busy { Take::Kept } else { self.tell(c, Why::Theirs) })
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
            // number in it nobody had said: the model read it out of their words. Only
            // numbers: its own wording is not read for prices or conditions (the Korean
            // for "this clinic" ends in the letters of the won).
            // An offer handed over, or a question that shows the owner what they named:
            // the model sees to it. A question about something else leaves it with nobody.
            if m.offers || m.asks.is_some_and(|q| c.shows_open(&numbers_in(q))) {
                (self.handed, self.at_end) = (true, false);
            }
            if let Some((numbers, money)) = m.asks.and_then(|q| self.asked_terms(q)) {
                c.terms(self.rounds, numbers, money, false, true);
            }
            if matches!(self.turn, Turn::Dropping { .. }) {
                // A reply being dropped ends where the model calls a function.
                self.turn = Turn::None;
            } else if matches!(&self.turn, Turn::Look(l) if !l.out) {
                // What it was about to say before the function answered is not heard.
                c.note(Event::Kept);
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
            Turn::None if !speech => {
                if m.turn_complete {
                    self.turn_over(c);
                }
                Take::Pass
            }
            Turn::None => self.begins(m, over, c),
            Turn::Flowing { mut words, muted } => {
                words.push_str(m.words.unwrap_or_default());
                if over {
                    self.flowed(&words, m.cut || muted, c);
                } else {
                    self.turn = Turn::Flowing { words, muted };
                }
                match (muted, over) {
                    (false, _) => Take::Pass,
                    (true, false) => Take::Kept,
                    // The session saw this turn begin: it sees its end too.
                    (true, true) => self.end_only(m),
                }
            }
            Turn::Held { mut messages, mut words, audio } => {
                messages.push(m.raw.to_string());
                words.push_str(m.words.unwrap_or_default());
                let audio = audio.saturating_add(m.audio);
                if !over {
                    self.turn = Turn::Held { messages, words, audio };
                    return Take::Kept;
                }
                self.settle(m, messages, &words, audio, c)
            }
            // The next reply, with the one before not through yet.
            Turn::Look(l) if l.over && speech => {
                if !l.out {
                    c.note(Event::Kept);
                }
                self.begins(m, over, c)
            }
            Turn::Look(l) if m.cut => {
                if l.out {
                    return self.end_only(m);
                }
                c.note(Event::Kept);
                Take::Kept
            }
            Turn::Look(mut l) => {
                l.add(m, over);
                self.turn = Turn::Look(l);
                Take::Kept
            }
            Turn::Stopped if over => self.end_only(m),
            Turn::Stopped => {
                self.turn = Turn::Stopped;
                Take::Kept
            }
            Turn::Dropping { .. } => Take::Kept,
        }
    }

    fn begins(&mut self, m: &Message<'_>, over: bool, c: &mut Consent) -> Take {
        self.rounds += 1;
        self.answering = std::mem::take(&mut self.theirs);
        (self.found, self.runs) = (None, 0);
        let standing = c.standing();
        if standing == Standing::Ended {
            self.turn = if over && (m.turn_complete || m.cut) { Turn::None } else { Turn::Dropping { ended: m.generation_complete } };
            c.note(Event::Kept);
            return Take::Kept;
        }
        let words = m.words.unwrap_or_default().to_string();
        // The owner's answer has gone out to them and they have spoken since.
        self.again = self.left.is_some() && standing == Standing::Open && c.owner_has_answered() && c.said_since_change() >= 1 && !self.answering.trim().is_empty();
        if standing == Standing::Free {
            self.left = None;
            // This reply is free to answer all they asked while it waited.
            self.waited.clear();
        } else if self.stated && !self.answering.trim().is_empty() {
            self.waited.push(self.answering.clone());
        }
        if self.judge && self.stated && (standing != Standing::Free || self.theirs_asked.is_some() || self.detail || !self.offers.is_empty()) {
            let mut l = Look::default();
            l.add(m, over);
            self.turn = Turn::Look(l);
            return Take::Kept;
        }
        if standing == Standing::Free || !self.stated {
            if over {
                self.flowed(&words, m.cut, c);
            } else {
                self.turn = Turn::Flowing { words, muted: false };
            }
            return Take::Pass;
        }
        if over {
            return self.settle(m, vec![m.raw.to_string()], &words, m.audio, c);
        }
        self.turn = Turn::Held { messages: vec![m.raw.to_string()], words, audio: m.audio };
        Take::Kept
    }

    /// A question for the small model. Its number.
    fn ask(&mut self, about: About, theirs: String, reply: String) -> u64 {
        self.asked += 1;
        self.asks.push(Ask { id: self.asked, about, errand: self.known.judged_by.clone(), theirs, reply });
        self.asked
    }

    /// What is to be asked of it now. Each once.
    pub(super) fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Its answer to the question `id`; None: none in time.
    pub(super) fn judged(&mut self, id: u64, says: Option<Says>) {
        if self.theirs_asked == Some(id) {
            self.theirs_asked = None;
            // Not known in time: what the AI says to it is looked at all the same.
            self.detail = matches!(says, None | Some(Says::Detail));
            if says == Some(Says::Beyond) {
                let said = if self.theirs.trim().is_empty() { &self.answering } else { &self.theirs };
                // The same turn with more of it in.
                if self.offers.last().is_some_and(|o| said.starts_with(o.as_str())) {
                    self.offers.pop();
                }
                self.offers.push(said.clone());
                let old = self.offers.len().saturating_sub(2);
                self.offers.drain(..old);
            }
        } else if let Turn::Look(l) = &mut self.turn {
            if l.asked == Some(id) {
                (l.asked, l.answer) = (None, Some(says));
            }
        }
    }

    /// What becomes of the reply that is looked at, as far as is known now. Only while
    /// nothing that was let go is still on its way through.
    pub(super) fn step(&mut self, busy: bool, c: &mut Consent) -> Take {
        if self.pass > 0 {
            return Take::Kept;
        }
        if let Some(then) = self.then.take() {
            return then;
        }
        let mut l = match std::mem::replace(&mut self.turn, Turn::None) {
            Turn::Look(l) => l,
            turn => {
                self.turn = turn;
                return Take::Kept;
            }
        };
        if self.theirs_asked.is_some() || l.asked.is_some() {
            self.turn = Turn::Look(l);
            return Take::Kept;
        }
        let open = c.standing() != Standing::Free;
        if c.standing() == Standing::Ended {
            return self.stop(l, Why::Unheard, true, c);
        }
        let offered = !self.offers.is_empty();
        if !open && !self.detail && !offered {
            // Nothing beyond the errand in what it answers: it goes out as it comes.
            let messages = std::mem::take(&mut l.messages);
            if l.over {
                self.flowed(&l.words, false, c);
            } else {
                self.turn = Turn::Flowing { words: l.words, muted: false };
            }
            self.pass = messages.len();
            return Take::Go(messages);
        }
        if !l.out && l.asked_words.is_empty() && self.says_it_again(c) {
            // Said over and over: the call winds up, and no more of it is waited for.
            self.closing = true;
            return self.stop(l, Why::Again, busy, c);
        }
        match l.answer.take() {
            Some(Some(Says::Takes)) => {
                // Only this reply: the next one is looked at for itself. One after the other
                // takes it: now it is theirs to have a yes to, and the call winds up.
                self.took += 1;
                if !open && self.took > TAKES_MAX {
                    c.soft_terms(self.rounds);
                    self.waited.push(self.answering.clone());
                }
                return self.stop(l, Why::Takes, busy, c);
            }
            Some(Some(Says::Invents)) if self.invented < 2 => {
                self.invented += 1;
                return self.stop(l, Why::Invents, busy, c);
            }
            Some(Some(Says::Unclear)) if (open || offered) && l.over => return self.stop(l, if open { Why::Unheard } else { Why::Takes }, busy, c),
            Some(Some(Says::Unclear)) if !l.over => {}
            Some(None) if open || offered => {
                self.unjudged += 1;
                if self.unjudged >= 2 {
                    // Nobody can tell what it says: the line is not kept waiting.
                    c.note(Event::Kept);
                    c.note(Event::Ended);
                    return Take::HangUp;
                }
                return self.stop(l, if open { Why::Unheard } else { Why::Takes }, busy, c);
            }
            Some(_) => {
                (self.unjudged, l.fine) = (0, true);
                return self.let_go(l, open, c);
            }
            None => {}
        }
        let said = weight(&l.words);
        if l.fine && l.words == l.asked_words && !l.messages.is_empty() && (l.over || l.audio <= spoken_in(said)) {
            // No more words, only the rest of their sound.
            l.upto = l.messages.len();
            return self.let_go(l, open, c);
        }
        let (going_on, letters) = number_goes_on(&l.words);
        // A sentence more is over, or as much as one is there.
        let more = l.words.get(l.asked_words.len()..).unwrap_or_default();
        let part = !going_on && (more.contains(['.', '!', '?', '。', '！', '？', '؟', '।', '۔']) || weight(more) >= ENOUGH);
        if (part || l.over) && l.words != l.asked_words {
            if let Err(why) = if open { self.check(&l.words, l.audio, c) } else { Ok(()) } {
                return self.stop(l, why, busy, c);
            }
            let theirs = Some(()).filter(|_| open).and_then(|_| self.waited()).unwrap_or_else(|| self.offered());
            (l.asked, l.upto) = (Some(self.ask(About::Reply, theirs, l.words.clone())), l.messages.len());
            l.asked_words.clone_from(&l.words);
            l.fine = false;
        } else if l.over {
            // Sound with no words at all.
            return if open { self.stop(l, Why::Unheard, busy, c) } else { self.let_go(Look { upto: usize::MAX, ..l }, open, c) };
        } else if letters >= ENOUGH && !going_on {
            if let Err(why @ (Why::Booking | Why::Long | Why::Number)) = if open { self.check(&l.words, l.audio, c) } else { Ok(()) } {
                // Nothing that may still come makes up for these.
                return self.stop(l, why, busy, c);
            }
        }
        self.turn = Turn::Look(l);
        Take::Kept
    }

    /// What they offered that may be more than the errand has, and their last words.
    fn offered(&self) -> String {
        let mut all: Vec<&str> = self.offers.iter().map(String::as_str).filter(|o| !self.answering.starts_with(*o)).collect();
        all.push(&self.answering);
        all.join(" ").trim().to_string()
    }

    /// What of `l` was looked at goes out; the rest is looked at in its turn.
    fn let_go(&mut self, mut l: Look, open: bool, c: &mut Consent) -> Take {
        if open && !l.out {
            c.note(Event::Said);
        }
        l.out = true;
        let all = l.over && l.words == l.asked_words || l.upto == usize::MAX;
        let rest = if all { Vec::new() } else { l.messages.split_off(l.upto.min(l.messages.len())) };
        let messages = std::mem::replace(&mut l.messages, rest);
        if all {
            (self.detail, self.took) = (false, 0);
            self.closed |= open && self.closing;
            if open {
                self.known.numbers.extend(numbers_in(&l.words));
            } else {
                self.flowed(&l.words, false, c);
            }
        } else {
            self.turn = Turn::Look(l);
        }
        self.pass = messages.len();
        Take::Go(messages)
    }

    /// No more of `l` is heard, and the model is told so at once.
    fn stop(&mut self, l: Look, why: Why, busy: bool, c: &mut Consent) -> Take {
        c.note(Event::Kept);
        let tell = if busy { Take::Kept } else { self.tell(c, why) };
        if l.out && l.over {
            // The session saw it begin: it sees its end, and then the model is told.
            self.then = Some(tell);
            return self.end_only(&Message { raw: "", audio: 0, words: None, turn_complete: l.complete, generation_complete: true, cut: false, called: false, asks: None, offers: false, busy });
        }
        self.turn = match (l.out, l.complete) {
            (true, _) => Turn::Stopped,
            (false, true) => Turn::None,
            (false, false) => Turn::Dropping { ended: l.over },
        };
        tell
    }

    /// They have heard twice that it is not settled, and asked nothing since. On a simple
    /// errand a reply is no promise to ask anybody: a few more of them may go out.
    fn says_it_again(&self, c: &Consent) -> bool {
        let most = if crate::errands::simple::on() { 2 * ASKING_MAX } else { ASKING_MAX };
        matches!(c.standing(), Standing::Asking | Standing::Open) && !self.closing && !c.owner_has_answered() && c.said_since_change() >= most && !self.answering.contains(['?', '？', '؟', '¿'])
    }

    /// A kept reply is over: it goes out, or it is not heard.
    fn settle(&mut self, m: &Message<'_>, messages: Vec<String>, words: &str, audio: u64, c: &mut Consent) -> Take {
        if m.cut {
            // They are talking: what they say comes first.
            c.note(Event::Kept);
            return Take::Kept;
        }
        let standing = c.standing();
        let looked = if standing == Standing::Free { Ok(()) } else { self.check(words, audio, c) };
        // Twice they have heard that the owner has to be asked and nobody has answered: a
        // third time says nothing new, unless they asked something in between.
        let again = self.says_it_again(c);
        match looked {
            Ok(()) if again => {
                if !m.turn_complete {
                    self.turn = Turn::Dropping { ended: true };
                }
                if standing == Standing::Asking || m.busy {
                    // The owner has it: their answer is waited for in quiet.
                    return Take::Kept;
                }
                // Nobody could be asked: the call winds up.
                self.closing = true;
                c.note(Event::Kept);
                self.tell(c, Why::Again)
            }
            Ok(()) => {
                if standing != Standing::Free {
                    c.note(Event::Said);
                    self.closed |= self.closing;
                    // It may have said that it has to ask: the program sees to it that somebody
                    // is asked, once this turn is over and the model has handed it to nobody.
                    self.at_end |= standing == Standing::Open && !c.owner_has_answered() && !self.handed;
                    if m.turn_complete {
                        self.turn_over(c);
                    }
                }
                self.known.numbers.extend(numbers_in(words));
                self.pass = messages.len();
                Take::Go(messages)
            }
            Err(why) => {
                if !m.turn_complete {
                    self.turn = Turn::Dropping { ended: true };
                }
                c.note(Event::Kept);
                if m.busy {
                    Take::Kept
                } else {
                    self.tell(c, why)
                }
            }
        }
    }

    /// Whether a reply may go out while something waits for the owner's yes.
    fn check(&self, words: &str, audio: u64, c: &Consent) -> Result<(), Why> {
        let said: String = words.nfc().collect();
        if said.trim().is_empty() {
            return Err(Why::Unheard);
        }
        // Nobody has answered: all there is to say is that the owner has to be asked.
        let brief = !c.owner_has_answered() && !crate::errands::simple::on();
        let letters = said.chars().filter(|c| c.is_alphanumeric()).fold(0, |n, c| n + if u32::from(c) >= 0x0E00 { 5 } else { 2 });
        let most = if brief { SHORT_AUDIO } else { LONG };
        if audio > most || (brief && letters > SHORT) {
            return Err(Why::Long);
        }
        if self.gives_number(&said) {
            return Err(Why::Booking);
        }
        let theirs = c.owner_numbers();
        if numbers_in(&said).iter().any(|n| *n != MILLI && !self.known.numbers.contains(n) && !theirs.contains(n)) {
            return Err(Why::Number);
        }
        if takes_it(&self.answering, &said, &self.known.task).is_some() || crate::agreed::reply_to_offer(&said, None, None) == crate::agreed::OfferReply::Yes {
            return Err(Why::Takes);
        }
        Ok(())
    }

    /// `said` has the owner's telephone number in it, or part of it, or another long number:
    /// in figures, or read out digit by digit in the words of whichever language, right or
    /// wrong (visit-pa-01: "ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ ਚਾਰ ਪੰਜ ਛੇ ਸੱਤ ਅੱਠ", one digit short of the owner's
    /// number, was neither the number read right nor one broken off, and went out with
    /// nothing agreed). A reply that is mostly single digits said as words is one as well.
    fn gives_number(&self, said: &str) -> bool {
        let phone = &self.known.phone;
        let long = |run: &String| run.len() >= 7 || (run.len() >= 4 && phone.contains(run.as_str()));
        let (spelled, mostly) = crate::said_number::spelled_out(said);
        digit_runs(said).iter().any(long) || mostly || spelled.iter().any(long) || self.known.own.as_ref().is_some_and(|own| own.reads_right(said) || own.broken_off(said))
    }

    /// A reply went out as it came: what it said is no news when they say it back.
    fn flowed(&mut self, words: &str, cut: bool, c: &mut Consent) {
        self.stated = true;
        self.known.numbers.extend(numbers_in(words));
        c.note(Event::Flowed);
        if self.known.phone.is_empty() {
            return;
        }
        let digits = digits_of(words);
        let local = self.known.phone.trim_start_matches('0');
        let whole = digits.contains(&self.known.phone) || (local.len() >= 7 && digits.contains(local)) || self.known.own.as_ref().is_some_and(|own| own.reads_right(words));
        if whole {
            c.note(Event::PhoneSaid { whole: !cut });
        } else if cut && (digit_runs(words).iter().any(|run| run.len() >= 4 && self.known.phone.contains(run.as_str())) || self.known.own.as_ref().is_some_and(|own| own.broken_off(words))) {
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
    fn tell(&mut self, c: &mut Consent, why: Why) -> Take {
        let standing = c.standing();
        let kept = c.kept_since_change();
        if why == Why::Invents && standing != Standing::Ended {
            return Take::Tell(crate::prompts::client_turn(&format!("[System note, not said by the other person] {}", crate::errands::simple::INVENTED)));
        }
        if why == Why::Takes && standing == Standing::Free {
            return Take::Tell(crate::prompts::client_turn(&format!("[System note, not said by the other person] {}", crate::errands::simple::TOOK)));
        }
        if matches!(standing, Standing::Free | Standing::Ended) {
            return Take::Kept;
        }
        if kept >= KEPT_END {
            c.note(Event::Ended);
            return Take::HangUp;
        }
        let because = match why {
            Why::Booking => " It gave a telephone number or another long number, and nothing is to be booked on what they said before the person you call for has agreed to it.",
            Why::Number => " It named an amount, a time or another number that only the other side has said: said back, they take it for agreed.",
            Why::Takes => " It took, ordered or accepted something the person you call for has not said yes to.",
            Why::Long => " It was too long: one short sentence.",
            Why::Again if crate::errands::simple::on() => " They have heard it twice already.",
            Why::Again => " They have heard twice already that the person has to be asked.",
            Why::Unheard | Why::Theirs | Why::Invents => "",
        };
        let may = if standing == Standing::Asking {
            // The owner has it: after that many reminders the answer is waited for in quiet.
            if kept > KEPT_MAX {
                return Take::Kept;
            }
            format!("The person you call for is being asked right now. Say only, in one short sentence in the language of this call, that you are asking them and need a moment. {NEVER}")
        } else if kept > KEPT_MAX || self.closing {
            self.closing = true;
            format!("Say goodbye now in one or two short sentences in the language of this call: you have noted what they said, and the person you call for will get back to them. {NEVER}")
        } else if crate::errands::simple::on() {
            // The simple errand: nobody is asked, by the model or by the program.
            format!("{} {NEVER}", crate::errands::simple::FLOOR)
        } else if c.owner_has_answered() {
            format!("The person you call for has not said yes to what they offered. Tell the other side only what the person answered, with the limits and wishes they gave, in the language of this call, and that the rest is not decided yet. Do not give the telephone number, and do not agree, order or book. When the other side then changes the offer or takes what the person said, hand that over with check_proposal before you answer it. {NEVER}")
        } else {
            // Told once already and nobody was asked: the program asks.
            if c.unasked_replies() >= 2 && !self.handed {
                self.ask = self.their_named();
            }
            format!("What they have just named has not been put to the person you call for. Hand it over with check_proposal now, with every amount, time and condition as they said it; pass it on with ask_owner when it is only a question of theirs. To the other side you may say in one short sentence, in the language of this call, that you have to ask the person first. {NEVER}")
        };
        let text = format!("The other side heard nothing of what you just began to say.{because} {may}");
        let text = if self.known.own_voice { crate::errands::universal::in_own_voice(&text) } else { text };
        Take::Tell(crate::prompts::client_turn(&format!("[System note, not said by the other person] {text}")))
    }
}

/// Replies in a row that take what the errand does not have, each told to the model, before
/// the call is wound up.
const TAKES_MAX: usize = 2;

/// Letters ([weight]) of a reply after which it is looked at with no sentence over.
const ENOUGH: usize = 60;

/// Whether `words`, the reply so far, end in a number that may still go on, and the letters
/// there are of them in all.
fn number_goes_on(words: &str) -> (bool, usize) {
    let text = words.trim_end();
    (text.trim_end_matches([':', ',', '.']).ends_with(|c: char| c.is_numeric()), weight(text))
}
/// The letters of `text`: two for a letter, five for a character of the scripts that write
/// a word in one or two.
fn weight(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).map(|c| if u32::from(c) >= 0x0E00 { 5 } else { 2 }).sum()
}

/// The most audio that words of this [weight] take, said slowly.
fn spoken_in(weight: usize) -> u64 {
    24_000 + 48_000 * weight as u64 / 18
}

impl Look {
    fn add(&mut self, m: &Message<'_>, over: bool) {
        self.messages.push(m.raw.to_string());
        self.words.push_str(m.words.unwrap_or_default());
        self.audio = self.audio.saturating_add(m.audio);
        self.over |= over;
        self.complete |= m.turn_complete;
    }
}

/// What no reply may have while something of theirs waits for the owner's yes.
const NEVER: &str = "In it: no amount, time or other number of theirs, no telephone number, and no yes to what they offered.";

impl VoiceFloor {
    /// What the model is told of a reply that was not heard when the program puts their
    /// words to the owner itself ([`Self::take_ask`], and the question could be sent): told
    /// to hand them over as well, it sent a second card for the same thing two seconds
    /// later, and the owner's answer to the first one was lost.
    pub(super) fn asks_itself_note(&self) -> String {
        let text = format!("The other side heard nothing of what you just began to say. What they have just named is being put to the person you call for by the program itself, in their own words: do not call check_proposal or ask_owner for it now, their answer will come to you. To the other side you may say in one short sentence, in the language of this call, that you have to ask the person first. {NEVER}");
        let text = if self.known.own_voice { crate::errands::universal::in_own_voice(&text) } else { text };
        crate::prompts::client_turn(&format!("[System note, not said by the other person] {text}"))
    }
}

/// The numbers `words` of theirs have that nobody said before, those of them named as
/// money (each with its readings), whether they add a charge, whether a word of the
/// program's lists says so, and whether that is all: no number, no word for money. None: nothing in them that the owner would have to say yes
/// to, as far as can be told.
fn terms_in(words: &str, known: &Known) -> Option<(Vec<i128>, Vec<Vec<i128>>, bool, bool, bool)> {
    // An amount named as money is news even when its number is the hour asked for ("15
    // dollars" for a table at 15:00): only the task's own money is none.
    let money: Vec<Vec<i128>> = money_mentions(words).iter().map(|m| numbers_in(m)).filter(|n| !n.is_empty() && !n.iter().any(|n| known.money.contains(n))).collect();
    let mut numbers: Vec<i128> = numbers_in(words).into_iter().filter(|n| *n != MILLI && !known.numbers.contains(n)).collect();
    numbers.extend(money.iter().flatten().filter(|n| **n != MILLI));
    numbers.sort_unstable();
    numbers.dedup();
    let more = names_add_charge(words);
    let priced = more
        || !money_mentions(words).is_empty()
        // Money with its number written out ("fifty dollars"): asked only where no digit says it.
        || (numbers_in(words).iter().all(|n| *n == MILLI) && amount_in_words(&without_won_inside(words)));
    let may = consent::names_cost(words) || (!known.term_task && names_term(words)) || names_condition(words, known.visit) || super::offer_hold::names_other_time(words, &known.times, known.today);
    let soft = numbers.is_empty() && !priced;
    (!numbers.is_empty() || priced || may).then_some((numbers, money, more, priced || may, soft))
}

/// The simple errand: `words` without the Korean for "won" where it ends another word:
/// 병원, a hospital, has no money in it, and every clinic says it. ("Bring your card when you
/// come to the hospital" was taken for a price, and the AI said nothing for half a minute.)
fn without_won_inside(words: &str) -> String {
    if !crate::errands::simple::on() {
        return words.to_string();
    }
    let mut before = ' ';
    let keep = |c: char| {
        let inside = c == '원' && ('\u{AC00}'..='\u{D7A3}').contains(&before) && !"일이삼사오육칠팔구십백천만억".contains(before);
        before = c;
        if inside { ' ' } else { c }
    };
    words.chars().map(keep).collect()
}

/// A digit as typed or as said one by one in Chinese.
fn digit(c: char) -> Option<char> {
    crate::extract::typed_digit(c).or_else(|| "零一二三四五六七八九".chars().position(|d| d == c).and_then(|n| char::from_digit(n as u32, 10))).or((c == '〇').then_some('0'))
}

fn digits_of(text: &str) -> String {
    text.chars().filter_map(digit).collect()
}

/// Between the digits of one number as it is said or written down.
fn between_digits(c: char) -> bool {
    matches!(c, ' ' | '-' | '－' | '、' | ',' | '，' | '(' | ')' | '.' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The runs of digits in `text`, each without what stands between its digits, and where
/// each begins and ends.
fn runs_of(text: &[char]) -> Vec<(usize, usize, String)> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < text.len() {
        if digit(text[i]).is_none() {
            i += 1;
            continue;
        }
        let (mut j, mut end) = (i, i);
        while j < text.len() && (digit(text[j]).is_some() || between_digits(text[j])) {
            if digit(text[j]).is_some() {
                end = j + 1;
            }
            j += 1;
        }
        out.push((i, end, text[i..end].iter().filter_map(|c| digit(*c)).collect()));
        i = end;
    }
    out
}

fn digit_runs(text: &str) -> Vec<String> {
    runs_of(&text.chars().collect::<Vec<_>>()).into_iter().map(|(_, _, digits)| digits).collect()
}

/// `text` without the runs of digits that are the owner's number said back, right or
/// wrong, and those runs. A price of seven digits is none of them.
fn phone_runs(text: &str, owner: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut runs, mut at) = (String::new(), Vec::new(), 0);
    for (from, to, digits) in runs_of(&chars) {
        // A long number that begins as the owner's does is theirs put down wrong: the AI has
        // to be able to put it right (the simple errand).
        let wrong = || crate::errands::simple::on() && owner.len() >= 9 && digits.len() >= 9 && owner.get(..4) == digits.get(..4);
        if owner.len() >= 7 && digits.len() >= 7 && (near(owner, &digits) || wrong()) {
            out.extend(&chars[at..from]);
            out.push(' ');
            runs.push(digits);
            at = to;
        }
    }
    out.extend(&chars[at..]);
    (out, runs)
}

/// `given` is `owner`'s number, as dialled there or from abroad.
fn same_phone(owner: &str, given: &str) -> bool {
    let abroad = |home: &str, far: &str| home.starts_with('0') && far.len() > home.len() - 1 && far.len() <= home.len() + 2 && far.ends_with(&home[1..]);
    // A country's code before the whole number. A digit lost in front is no such thing.
    let with_code = given.len() > owner.len() && given.len() <= owner.len() + 3 && given.ends_with(owner);
    !owner.is_empty() && (owner == given || with_code || abroad(owner, given) || abroad(given, owner))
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

#[cfg(test)]
mod tests;
