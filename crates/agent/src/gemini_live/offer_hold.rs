// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call: the one reply that may be a yes nobody gave is kept back
//! until the program has the offer. On real calls the model said "yes" to a
//! shop's first price and only then, 0.5 to 1 s later, handed the offer over
//! (check_proposal); the shop had written the order down by then.
//!
//! A reply is held only when their own words have in them what the owner has to
//! say yes to: an amount of money they have not said before or that no offer
//! handed over has followed ("20 more" when the task is for 20 people is one), a
//! condition ("half of it if you cancel"), or a question about another time than
//! the task's ("seven is full, half past?"), a condition once on a call and each time once. A phone
//! number, an hour, an order number or a number not finished yet ("five
//! hundred" / "and twenty dollars") is no price: on real calls most of the replies
//! dropped had been the answer to one of those or to a plain question. It makes
//! no difference whether the owner is being asked about another offer or they say
//! goodbye in the same breath. A reply that passes on what the owner answered is
//! never dropped: the price beside it is asked about once it is out.
//! Their words are in before the reply's first audio, so the program knows
//! this as the reply begins and does not have to guess how long to wait:
//!
//! - the function call comes first: nothing was held, nothing is late;
//! - audio comes first: it is held [`PRICE_WAIT`] for a call on its way. The
//!   call comes: what was held is dropped, never played nor written down, and
//!   the call's answer tells the model so. No call: it is dropped just the
//!   same and the model is told at once to hand the offer over
//!   ([`Late::Again`]; the server ends the reply within 20 ms and the next
//!   begins 0.4 s later, measured). What it says to that is held
//!   [`PRICE_WAIT`] once more for a call. With none again the program looks at
//!   what they asked and at the first words of the reply ([`WORDS_WAIT`]): what
//!   the owner has to answer it asks them itself, and the reply is not heard
//!   ([`OfferHold::asked_instead`]). A price or a condition they cannot be asked about is
//!   not agreed to either ([`OfferHold::kept_back`]). Any other goes out, and so does one that
//!   only says that nothing is decided yet.
//!
//! Every other reply goes out as it comes: nothing waits a second for a call
//! that may not come (that wait let a "yes" with no call through all the same,
//! and made every answer before the first offer a second late).
//!
//! Never held: the opening, a call that only asks or passes something on
//! ([`crate::errands::universal::UniversalBrief::only_asks`]), a turn a note
//! of the program's asked for, a reply to a recording, a menu or a queue.
//!
//! Their words come in before the reply's first audio (156 of 158 turns
//! measured). When they are not in yet the reply is held until they are, its
//! end included, and let go at once if there is no such price in them; when
//! they have not come after [`HOLD_MAX`] it is asked for again, for nobody
//! knows what it answered. A price in words that come after a reply has begun
//! to go out stops it there ([`Heard::Cut`]).
//!
//! A turn the program asked for only to have a function called
//! ([`OfferHold::call_wanted`]) is not heard either unless the call comes: the
//! model spoke first when told to ask the owner. Nothing is asked again then.
//!
//! A dropped reply ends with the server's `interrupted`, `generationComplete`
//! or `turnComplete` ([`OfferHold::rest_of_dropped`]): what comes after is
//! the next reply and is never taken for the rest of it. The owner's decision
//! withdraws an asking the model has not answered, and a new connection
//! starts with nothing held, looked at or dropped.

use unicode_normalization::UnicodeNormalization;
use std::time::Duration;

use tokio::time::Instant;

use crate::errands::unagreed::{amount_in_words, amounts_named};
use crate::errands::universal::{money_mentions, names_add_charge, names_condition, names_term, numbers_in, says_all_included, MILLI};

/// How long a reply waits for their words when they are not in yet.
pub const HOLD_MAX: Duration = Duration::from_millis(1_000);

/// How long a reply to a price waits for a function call on its way before
/// the model is asked for it: a call that comes first is there before the
/// audio; one that came after it took 0.48 s and more (15 real calls).
pub const PRICE_WAIT: Duration = Duration::from_millis(120);

/// How long the second reply waits at most for words enough to tell whether it answers
/// from what the AI was given.
pub const WORDS_WAIT: Duration = Duration::from_millis(1_200);

/// How often on one call the model is asked again; after that a reply to a
/// price goes out when its wait is over.
const AGAIN_MAX: u8 = 4;

/// A dropped reply goes on coming no longer than this: the server ends it
/// within 20 ms of the note (measured), and the next one begins 0.4 s later.
const DROP_MAX: Duration = Duration::from_secs(1);

/// How long the line stays open for the answer to a note after their goodbye.
const TOLD_MAX: Duration = Duration::from_secs(3);

/// How long the turn after [`OfferHold::call_wanted`] is taken for the one asked for.
const WANTED_MAX: Duration = Duration::from_secs(8);

/// Characters kept from a fragment that names an extra charge but not yet an
/// amount, so the next fragment can complete it ("另外加 80" / "元可以嗎").
const ADD_TAIL: usize = 24;

/// What the call is doing as a reply begins or words of theirs come.
#[derive(Debug, Clone, Copy, Default)]
pub struct Now {
    /// A recording, a menu or a queue plays, or the call is being wound up.
    pub no_reply_to_them: bool,
    /// The owner said yes to an offer.
    pub approved: bool,
    /// Their turns so far (their voice has ended this many times).
    pub their_turns: u64,
    /// The reply is to pass on what the owner answered.
    pub owes_answer: bool,
}

/// What becomes of a held reply no function call came for.
#[derive(Debug, PartialEq, Eq)]
pub enum Late {
    /// It goes out as it came.
    Go(Vec<String>),
    /// It answered a price: dropped, and the model is told to hand the offer
    /// over first.
    Again,
}

/// What words of theirs mean for the reply under way.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Heard {
    Nothing,
    /// The reply held until they were in may go.
    Go,
    /// They name a price and a reply to them is going out already: it stops
    /// here, and the model is told to hand the offer over first.
    Cut,
}

/// What a message of the server's is while a reply is being dropped.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Rest {
    /// Not of the dropped reply: handled as any message.
    No,
    /// Of the dropped reply: not heard, not handled.
    Dropped,
    /// The end of a turn that was to call a function and did not: nothing of
    /// it was heard, and nothing more comes of it.
    NoCall,
    /// The dropped reply was cut off, or the end of one that had begun to go
    /// out: the session clears up after the turn.
    CutOff,
}

/// A reply being dropped: its audio is still coming, or only its end is.
#[derive(Clone, Copy)]
enum Dropping {
    /// All of it, however long, unless it calls a function.
    NoCall,
    /// All of it, however long: the owner is asked instead, and the note about that
    /// comes when the question has reached them.
    Instead,
    Coming(Instant),
    Ending(Instant),
}

struct Held {
    since: Instant,
    /// The model's messages, as they came.
    messages: Vec<String>,
    /// Their words are not in yet.
    unsure: bool,
    /// Their words name a price the program was not handed.
    priced: bool,
    /// What the model says to being asked again.
    told: bool,
    /// Its turn is over: with `turnComplete`, or `generationComplete` alone.
    over: Option<bool>,
}

#[derive(Default)]
pub struct OfferHold {
    /// The errand has something in it to buy or book.
    on: bool,
    /// The numbers of the task: the AI saying one says what it calls for.
    task: Vec<i128>,
    /// The AI has said what it calls for: nothing before that is an offer.
    stated: bool,
    /// The AI has named a time nobody gave it: what they say to that is an offer.
    own_time: bool,
    ai_turns: u32,
    /// Their words no reply has begun to answer.
    words: String,
    /// Their amounts of money so far, and those no offer handed over has followed yet.
    money: Vec<i128>,
    open_money: Vec<i128>,
    /// Their turns when the last reply ended or a function was called.
    their_turns: u64,
    /// The model's turn under way has been looked at, and went out.
    looked: bool,
    passed: bool,
    held: Option<Held>,
    /// The model was told to hand the offer over first, and has not answered.
    told: Option<Instant>,
    /// The connection changed with a reply to a price held, dropped or asked
    /// for again: the first reply of the new one answers that price.
    owed: bool,
    again: u8,
    dropping: Option<Dropping>,
    /// The next turn is to call a function, and is heard only from there: since
    /// when, and their turns then.
    wanted: Option<(Instant, u64)>,
    /// The reply being dropped had begun to go out.
    dropping_seen: bool,
    /// `words` is only the tail of a fragment that named an extra charge and
    /// no amount yet, kept for the next fragment. A later turn does not inherit it.
    kept_tail: bool,
    /// The times the task gives, and every other that was looked at or handed over; none: not
    /// known, and no other is looked for.
    times: Vec<chrono::NaiveDateTime>,
    /// Of those the task's and the ones handed over: said back they are nothing new, whatever
    /// the AI had asked.
    settled: Vec<chrono::NaiveDateTime>,
    /// Those they named with no question ("we open at nine"): not put forward, and not the
    /// AI's own when it says one.
    heard_times: Vec<chrono::NaiveDateTime>,
    /// The AI's words of the turn under way.
    ai_said: String,
    /// Another time was looked at that cannot be told from the next one.
    other_time: bool,
    /// A reply went out with no function call though the model had been told to make one:
    /// whether money of theirs is still handed to nobody.
    unheeded: Option<bool>,
    /// The task itself is about calling off, money back or money ahead.
    term_task: bool,
    /// It is for a visit or a table ([`crate::errands::universal::UniversalBrief::visit`]).
    visit: bool,
    /// A reply was kept off the line then and nobody could be asked ([`Self::kept_back`]).
    kept_back: Option<Instant>,
    /// A condition of theirs without an amount ("half of it if you cancel"): looked at
    /// once on a call; handed to nobody yet.
    term_seen: bool,
    open_term: bool,
    /// The day at the place called ([`Self::on_day`]); None: the day here.
    today: Option<chrono::NaiveDate>,
}

impl OfferHold {
    /// `task`: what the call may say of the errand; None: nothing is held.
    pub fn new(task: Option<&str>) -> Self {
        let numbers = task.map(numbers_in).unwrap_or_default();
        OfferHold { on: task.is_some(), task: numbers, term_task: task.is_some_and(names_term), ..Default::default() }
    }

    /// The times the task gives.
    pub fn at_times(mut self, times: Vec<chrono::NaiveDateTime>) -> Self {
        self.settled.clone_from(&times);
        self.times = times;
        self
    }

    /// The day it is at the place called: "tomorrow" in what is said on the call counts from
    /// it, and not from the day here.
    pub fn on_day(mut self, today: Option<chrono::NaiveDate>) -> Self {
        self.today = today;
        self
    }

    fn day_there(&self) -> chrono::NaiveDate {
        self.today.unwrap_or_else(|| chrono::Local::now().date_naive())
    }

    /// The task is for a visit or a table.
    pub fn for_visit(mut self, visit: bool) -> Self {
        self.visit = visit;
        self
    }

    /// Words of theirs.
    pub fn their_words(&mut self, said: &str, now: Now, at: Instant) -> Heard {
        // What the model says next answers these.
        self.wanted = None;
        if !self.on {
            return Heard::Nothing;
        }
        self.words.push_str(said);
        self.words.push(' ');
        match self.held.as_ref().map(|h| h.unsure) {
            // Words that come while a reply waits for them are what it answers.
            Some(true) => {
                let mut priced = self.take_words(now.approved);
                self.their_turns = now.their_turns;
                if priced && now.owes_answer {
                    self.unheeded = Some(self.owes_price());
                    priced = false;
                }
                if let Some(h) = self.held.as_mut() {
                    (h.unsure, h.priced) = (false, priced);
                    // The wait for a call begins now.
                    h.since = at;
                }
                if priced {
                    Heard::Nothing
                } else {
                    Heard::Go
                }
            }
            Some(false) => Heard::Nothing,
            // A reply to them is going out: these are more of what it answers.
            None if self.passed && self.stated && !now.no_reply_to_them => {
                let priced = self.take_words(now.approved);
                self.their_turns = now.their_turns;
                if !priced || self.again >= AGAIN_MAX {
                    return Heard::Nothing;
                }
                if now.owes_answer {
                    self.unheeded = Some(self.owes_price());
                    return Heard::Nothing;
                }
                self.ask_again(at);
                (self.dropping, self.dropping_seen) = (Some(Dropping::Coming(at)), true);
                Heard::Cut
            }
            None => Heard::Nothing,
        }
    }

    /// Words the AI was heard to say.
    pub fn ai_words(&mut self, said: &str, opened: bool) {
        if !self.times.is_empty() {
            said.clone_into(&mut self.ai_said);
        }
        if self.on && !self.stated {
            self.stated = if self.task.is_empty() { opened } else { numbers_in(said).iter().any(|n| self.task.contains(n)) };
        }
    }

    /// Their words are being answered: whether they name what the owner has to say yes to
    /// and the program was not handed. `approved`: the owner said yes to an offer.
    fn take_words(&mut self, approved: bool) -> bool {
        // Composed, so a letter sent with separate marks reads as the same word.
        let words: String = std::mem::take(&mut self.words).nfc().collect();
        self.kept_tail = false;
        let beyond = names_other_time(&words, &self.times, self.today);
        let offered = self.stated && beyond && puts_forward(&words, &self.times, self.today) && (!self.other_time || self.new_times(&words).next().is_some());
        // "Booked for tomorrow at three" is the task's own, whatever the AI had asked.
        let as_settled = || self.settled.iter().any(|t| crate::booking::names_time(&words, *t)) && !names_other_time(&words, &self.settled, self.today);
        let time = (std::mem::take(&mut self.own_time) && !as_settled()) || offered;
        if offered {
            self.look_at_times(&words);
        } else if beyond {
            let named: Vec<_> = self.new_times(&words).collect();
            self.heard_times.extend(named);
        }
        let numbers = numbers_in(&words);
        // Their number goes on in the next fragment ("五百" / "二十塊"): no amount yet.
        let unfinished = money_mentions(&words).is_empty() && !numbers_in(&words.trim_end().chars().rev().take(1).collect::<String>()).is_empty();
        let amounts = if unfinished { Vec::new() } else { amounts_named(&words, &self.task) };
        let added = names_add_charge(&words);
        let money = amounts.iter().any(|a| !self.money.contains(a) || self.open_money.contains(a))
            // Money with its number written out ("fifty dollars more").
            || (numbers.iter().all(|n| *n == MILLI) && amount_in_words(&words))
            // After a yes, the same amount with an extra charge is a new price,
            // unless they say that charge is already in it.
            || (approved && added && !amounts.is_empty() && !says_all_included(&words));
        for &a in &amounts {
            if !self.money.contains(&a) {
                self.open_money.push(a);
                self.money.push(a);
            }
        }
        // The amount may be in the next fragment. Keep the end of this one.
        if (added || unfinished) && amounts.is_empty() {
            let keep: String = words.chars().rev().take(ADD_TAIL).collect::<Vec<_>>().into_iter().rev().collect();
            if !keep.trim().is_empty() {
                self.words = keep;
                self.kept_tail = true;
            }
        }
        let term = self.stated && !self.term_task && !self.term_seen && names_condition(&words, self.visit);
        if term {
            (self.term_seen, self.open_term) = (true, true);
        }
        money || term || time
    }

    /// The times `words` name that were not looked at yet, on the days they name or else the
    /// task's.
    fn new_times<'a>(&'a self, words: &str) -> impl Iterator<Item = chrono::NaiveDateTime> + 'a {
        let own = self.times.first().copied().unwrap_or_default();
        let mut days = crate::appointments::said_day::days_of(words, self.day_there());
        if days.is_empty() {
            days.push(own.date());
        }
        let midnight = own.date().and_time(chrono::NaiveTime::MIN);
        let mut hours: Vec<chrono::NaiveTime> = (0..288).map(|n| midnight + chrono::Duration::minutes(5 * n)).filter(|t| crate::booking::names_time(words, *t)).map(|t| t.time()).collect();
        if hours.is_empty() {
            hours.push(own.time());
        }
        days.into_iter().flat_map(move |d| hours.clone().into_iter().map(move |h| d.and_time(h))).filter(|t| !self.times.contains(t))
    }

    /// The times in `words` are looked at now: said again they are no new ones.
    fn look_at_times(&mut self, words: &str) {
        let named: Vec<_> = self.new_times(words).collect();
        self.times.extend(named);
        self.other_time |= crate::booking::names_beyond_on(words, &self.times, self.day_there());
    }

    /// The owner is asked `question`: the other times in it are no new ones after that.
    pub fn times_asked(&mut self, question: &str) {
        if names_other_time(question, &self.times, self.today) {
            self.look_at_times(question);
        }
    }

    /// The AI handed over an offer for `at`.
    pub fn time_handed(&mut self, at: chrono::NaiveDateTime) {
        if !self.times.is_empty() {
            self.times.push(at);
            self.settled.push(at);
        }
    }

    /// The model was told to call a function before it says anything.
    pub fn call_wanted(&mut self, their_turns: u64, at: Instant) {
        self.wanted = Some((at, their_turns));
    }

    /// The model's turn begins with audio in `message`: true, it is held.
    pub fn first_audio(&mut self, message: &str, now: Now, at: Instant) -> bool {
        if let Some((since, turns)) = self.wanted.take() {
            if turns == now.their_turns && !now.no_reply_to_them && at.duration_since(since) < WANTED_MAX {
                (self.dropping, self.dropping_seen) = (Some(Dropping::NoCall), false);
                return true;
            }
        }
        if !self.on || self.looked || self.held.is_some() {
            return false;
        }
        self.looked = true;
        self.kept_back = None;
        let heard = !self.words.trim().is_empty();
        let told = self.told.take().is_some();
        let owed = std::mem::take(&mut self.owed);
        let theirs = heard || now.their_turns > self.their_turns;
        let mut priced = owed | (heard && self.take_words(now.approved));
        if priced && now.owes_answer && self.stated && !told {
            self.unheeded = Some(self.owes_price());
            priced = false;
        }
        if heard {
            // Taken: a later reply to the same turn does not wait for them.
            self.their_turns = now.their_turns;
        }
        if !self.stated || now.no_reply_to_them || !(theirs || told || owed) || (heard && !priced && !told) {
            self.passed = true;
            return false;
        }
        self.held = Some(Held { since: at, messages: vec![message.to_string()], unsure: !heard && !told && !owed, priced, told, over: None });
        true
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// More of the held reply; `over`: its turn ends with this message, with
    /// `turnComplete` (true) or `generationComplete` alone. True: it has ended
    /// and nothing more is waited for (their words are in).
    pub fn keep(&mut self, message: &str, over: Option<bool>) -> bool {
        let Some(h) = self.held.as_mut() else { return false };
        h.messages.push(message.to_string());
        if let Some(whole) = over {
            h.over = Some(whole || h.over == Some(true));
        }
        over.is_some() && !h.unsure
    }

    /// The held reply waited long enough.
    pub fn due(&self, at: Instant) -> bool {
        self.held.as_ref().is_some_and(|h| at.duration_since(h.since) >= if h.unsure { HOLD_MAX } else { PRICE_WAIT })
    }

    /// The held reply waited long enough, or is over, and no function call
    /// came.
    pub fn late(&mut self, at: Instant) -> Late {
        let Some(h) = self.held.take() else { return Late::Go(Vec::new()) };
        // Their words never came: what it answered is not known, and it is
        // asked for again rather than let go.
        if !(h.priced || h.unsure) || self.again >= AGAIN_MAX {
            if h.told {
                self.unheeded = Some(self.owes_price());
                // An amount of money stays theirs to hand over when it is said again.
            }
            self.passed = true;
            return Late::Go(h.messages);
        }
        self.ask_again(at);
        self.dropping_seen = false;
        self.dropping = match h.over {
            None => Some(Dropping::Coming(at)),
            Some(false) => Some(Dropping::Ending(at)),
            Some(true) => None,
        };
        Late::Again
    }

    /// Money or a condition of theirs is still handed to nobody.
    pub fn owes_price(&self) -> bool {
        !self.open_money.is_empty() || self.open_term
    }

    /// The words of the held reply so far and whether it is over, when it is what the model
    /// said to being asked again and no words of theirs wait behind it. With when it began.
    pub fn second(&self) -> Option<(String, bool, Instant)> {
        let h = self.held.as_ref().filter(|h| h.told && !h.priced && !h.unsure)?;
        let words = h.messages.iter().filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok()).filter_map(|v| super::output_transcription_text(&v).map(|s| s.to_string())).collect();
        Some((words, h.over.is_some(), h.since))
    }

    /// The owner is asked by the program instead of what the held reply says: none of it is
    /// heard, to its end.
    pub fn asked_instead(&mut self, at: Instant) {
        let Some(h) = self.held.take() else { return };
        self.open_money.clear();
        self.open_term = false;
        (self.unheeded, self.told) = (None, None);
        (self.looked, self.passed, self.dropping_seen) = (false, false, false);
        self.dropping = match h.over {
            None => Some(Dropping::Instead),
            Some(false) => Some(Dropping::Ending(at)),
            Some(true) => None,
        };
    }

    /// The held reply is not heard and nobody can be asked: their price or condition stays
    /// open, and is looked at again when they say it again.
    pub fn kept_back(&mut self, at: Instant) {
        let (money, term) = (std::mem::take(&mut self.open_money), self.open_term);
        self.asked_instead(at);
        self.open_money = money;
        self.open_term = term;
        self.term_seen &= !term;
        self.kept_back = Some(at);
    }

    /// The turn just over went out though the model had been told to call a function first
    /// and called none ([`Self::unheeded`]). Once.
    pub fn take_unheeded(&mut self) -> Option<bool> {
        self.unheeded.take()
    }

    fn ask_again(&mut self, at: Instant) {
        self.again += 1;
        self.told = Some(at);
        self.looked = false;
        self.passed = false;
    }

    /// A reply is held, or the model was just told to hand an offer over and
    /// its answer is on the way: they said goodbye with their price, and the
    /// line is not closed on the quiet before that answer is heard.
    pub fn busy(&self, at: Instant) -> bool {
        self.held.is_some() || self.told.into_iter().chain(self.kept_back).any(|t| at.duration_since(t) < TOLD_MAX)
    }

    /// A message of the server's while a reply is being dropped: with audio or
    /// the AI's words in it (`speech`), or one of the three ends of a turn.
    pub fn rest_of_dropped(&mut self, speech: bool, generation_complete: bool, turn_complete: bool, interrupted: bool, at: Instant) -> Rest {
        let (coming, since) = match self.dropping {
            Some(Dropping::NoCall) if interrupted || generation_complete || turn_complete => {
                self.dropping = (!turn_complete).then_some(Dropping::Ending(at));
                return if interrupted { Rest::CutOff } else { Rest::NoCall };
            }
            Some(Dropping::Instead) if interrupted || generation_complete || turn_complete => {
                self.dropping = (!turn_complete).then_some(Dropping::Ending(at));
                return if interrupted { Rest::CutOff } else { Rest::Dropped };
            }
            Some(Dropping::NoCall | Dropping::Instead) => return if speech { Rest::Dropped } else { Rest::No },
            Some(Dropping::Coming(since)) => (true, since),
            Some(Dropping::Ending(since)) => (false, since),
            None => return Rest::No,
        };
        if at.duration_since(since) >= if coming { DROP_MAX } else { TOLD_MAX } {
            self.dropping = None;
            return Rest::No;
        }
        // A reply that had begun to go out is a turn the session saw begin: it
        // sees its end too.
        let end = if self.dropping_seen { Rest::CutOff } else { Rest::Dropped };
        if interrupted {
            // No turnComplete follows a cut turn for sure: only its end may still come.
            self.dropping = (!turn_complete).then_some(Dropping::Ending(at));
            return Rest::CutOff;
        }
        if turn_complete {
            self.dropping = None;
            return end;
        }
        if generation_complete {
            self.dropping = Some(Dropping::Ending(at));
            return end;
        }
        match (speech, coming) {
            (true, true) => Rest::Dropped,
            // Speech after its end is the next reply.
            (true, false) => {
                self.dropping = None;
                Rest::No
            }
            (false, _) => Rest::No,
        }
    }

    /// The held reply, to go through as it came.
    pub fn release(&mut self) -> Vec<String> {
        self.passed = true;
        self.held.take().map(|h| h.messages).unwrap_or_default()
    }

    /// The model called a function (`offer`: it handed an offer over; else
    /// `handed`: the numbers in what it asks): how many held messages are
    /// dropped. An offer handed over settles their numbers so far; a question
    /// about something else settles only the numbers in it.
    pub fn function_called(&mut self, their_turns: u64, offer: bool, handed: &[i128], approved: bool) -> usize {
        if !self.words.trim().is_empty() {
            self.take_words(approved);
        }
        if offer {
            self.open_money.clear();
            self.open_term = false;
        } else {
            self.open_money.retain(|n| !handed.contains(n));
        }
        self.own_time = false;
        self.unheeded = None;
        self.their_turns = their_turns;
        self.looked = false;
        self.passed = false;
        self.told = None;
        self.wanted = None;
        let unheard = matches!(self.dropping.take(), Some(Dropping::NoCall | Dropping::Instead));
        self.held.take().map_or(usize::from(unheard), |h| h.messages.len())
    }

    /// The owner's decision has come: an asking the model has not answered is
    /// withdrawn, so that what it says of the decision goes out as it comes.
    pub fn owner_decided(&mut self) {
        self.told = None;
        self.owed = false;
    }

    /// The owner said yes to these amounts by name: said again they are no new price.
    pub fn prices_agreed(&mut self, amounts: &[i128]) {
        self.open_money.retain(|n| !amounts.contains(n));
        self.money.extend(amounts);
    }

    /// The note that asks for the offer could not be sent: the price is still
    /// owed its function call, and the next reply is asked for it.
    pub fn not_told(&mut self) {
        self.told = None;
        self.owed = true;
    }

    /// The call goes on over a new connection: nothing of the old one is
    /// held, looked at or being dropped. Their words and numbers stay, and a
    /// reply to a price that never went out is still owed its function call.
    pub fn reconnected(&mut self) {
        if self.kept_tail {
            self.words.clear();
            self.kept_tail = false;
        }
        self.owed |= self.held.as_ref().is_some_and(|h| h.priced) || self.told.is_some() || self.dropping.is_some();
        self.held = None;
        self.looked = false;
        self.passed = false;
        self.told = None;
        self.dropping = None;
        self.wanted = None;
    }

    /// The model's turn is over (`heard`: some of it was), or they cut in: how
    /// many held messages are dropped.
    pub fn turn_over(&mut self, heard: bool, their_turns: u64) -> usize {
        if heard && self.looked {
            self.ai_turns += 1;
            // Its words were not read as numbers (written out, in another script).
            if !self.stated && self.ai_turns > 1 {
                self.stated = true;
            }
            // "Closed that day." "Then the 2nd at two?": a time nobody gave it. What they say to
            // that is an offer. A year, a date of birth or "for three days" it tells them is none.
            let known = [&self.times[..], &self.heard_times].concat();
            if self.stated && !self.other_time && questions(&self.ai_said).into_iter().any(|s| names_other_time(&s, &known, self.today)) {
                self.own_time = true;
                let said = std::mem::take(&mut self.ai_said);
                self.look_at_times(&said);
            }
        }
        self.ai_said.clear();
        self.wanted = None;
        self.looked = false;
        self.passed = false;
        if self.kept_tail {
            self.words.clear();
            self.kept_tail = false;
        }
        self.their_turns = their_turns;
        // Cut off while held: the price it answered is still owed its call.
        self.owed |= self.held.as_ref().is_some_and(|h| h.priced);
        self.held.take().map_or(0, |h| h.messages.len())
    }
}

fn asks(words: &str) -> bool {
    words.contains(['?', '？', '؟']) || crate::end_call::ends_on_question(words)
}

/// The sentences of `said` that ask something, "Saturday, the 2. Januar" in one piece.
fn questions(said: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in crate::errands::sentences(said) {
        match out.last_mut().filter(|l| l.trim_end().strip_suffix('.').is_some_and(|l| l.ends_with(char::is_numeric))) {
            Some(last) => last.push_str(s),
            None => out.push(s.to_string()),
        }
    }
    out.retain(|s| asks(s));
    out
}

/// `words` ask about a time that is none of `known`: "half past eight?", or "only half past
/// eight is left. Shall I put you down?", or say that one is free. When
/// they open is none.
fn puts_forward(words: &str, known: &[chrono::NaiveDateTime], today: Option<chrono::NaiveDate>) -> bool {
    let all = crate::errands::sentences(words);
    if words.split([',', '，', '、', '،', ';', '；', '.', '。']).any(|c| crate::errands::says_free(c) && names_other_time(c, known, today)) {
        return true;
    }
    all.iter().enumerate().any(|(i, s)| all[i..].iter().take(2).any(|s| asks(s)) && names_other_time(s, known, today))
}

/// `words` name a day or an hour that is none of `known`; none known, or a phone number: no.
pub(super) fn names_other_time(words: &str, known: &[chrono::NaiveDateTime], today: Option<chrono::NaiveDate>) -> bool {
    // The Vietnamese for "name" is read as ten, "this year" as this day, and a car's year is none.
    let words = words.to_lowercase().replace("tên", " ").replace("今年", " ");
    let of_a_year = |w: &str| w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && !known.iter().any(|t| t.format("%Y").to_string() == w);
    let words = &words.split_inclusive(|c: char| !c.is_ascii_digit()).map(|w| if of_a_year(w.trim_end_matches(|c: char| !c.is_ascii_digit())) { " " } else { w }).collect::<String>();
    let digits = words.split(|c: char| !(c.is_numeric() || c == ':')).filter(|w| !w.contains(':')).map(|w| w.chars().count()).sum::<usize>();
    !known.is_empty() && digits < 8 && crate::booking::names_beyond_on(words, known, today.unwrap_or_else(|| chrono::Local::now().date_naive()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errands::universal::names_new_price;

    /// "Tomorrow" in what is said on a call counts from the day at the place called, not from
    /// the day here: at fixed days, with the two a day apart either way, over the year and
    /// over the month.
    #[test]
    fn another_time_is_told_by_the_day_at_the_place_called() {
        let at = |y: i32, m: u32, d: u32| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let mut wrong = Vec::new();
        for (name, words, known, there, other) in [
            ("their tomorrow, over the year", "Tomorrow at three is fine.", at(2031, 1, 1), at(2030, 12, 31), false),
            ("the day here is one on", "Tomorrow at three is fine.", at(2031, 1, 1), at(2031, 1, 1), true),
            ("their tomorrow, over the month", "明天下午三點可以。", at(2031, 2, 1), at(2031, 1, 31), false),
            ("the place is a day ahead", "明天下午三點可以。", at(2031, 2, 2), at(2031, 2, 1), false),
            ("the place is a day ahead, counted from here", "明天下午三點可以。", at(2031, 2, 2), at(2031, 1, 31), true),
            ("just before midnight there", "Mañana a las tres está bien.", at(2031, 3, 1), at(2031, 2, 28), false),
        ] {
            let known = [known.and_hms_opt(15, 0, 0).unwrap()];
            if names_other_time(words, &known, Some(there)) != other {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Their turns on the 72 calls to a clinic, a garage or a restaurant of one run (simulated,
    /// the names and numbers made up), in order: `T` they, `A` what the AI asked, opened
    /// with or said with a number in it, `Q` what the owner was asked. On twelve of them a reply had been dropped with no
    /// price, no condition and no other time in their words; two lost their booking by it.
    #[test]
    fn on_whole_calls_only_a_price_a_condition_or_another_time_holds_a_reply() {
        use chrono::Datelike;
        let t0 = Instant::now();
        let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(1);
        let new_year = chrono::NaiveDate::from_ymd_opt(tomorrow.year() + i32::from(tomorrow.ordinal() > 1), 1, 1).unwrap();
        let friday = (0..7).map(|n| tomorrow + chrono::Duration::days(n)).find(|d| d.weekday() == chrono::Weekday::Fri).unwrap();
        let calls = include_str!("offer_hold_calls.txt").replace("2027", &new_year.year().to_string());
        let mut held: Vec<String> = Vec::new();
        for call in calls.split("# ").skip(1) {
            let mut lines = call.lines();
            let (name, task) = lines.next().unwrap().split_once(" | ").unwrap();
            let hour = if name.starts_with("restaurant") { 19 } else { 15 };
            let mut h = OfferHold::new(Some(task)).for_visit(true).at_times([tomorrow, new_year, friday].map(|d| d.and_hms_opt(hour, 0, 0).unwrap()).to_vec());
            let mut turns = 1;
            for line in lines {
                let (who, said) = line.split_at(2);
                match who {
                    "A " => {
                        h.first_audio("a", turn(turns), t0);
                        h.release();
                        h.ai_words(said, true);
                        h.turn_over(true, turns);
                    }
                    "Q " => {
                        h.function_called(turns, false, &numbers_in(said), false);
                        h.times_asked(said);
                    }
                    _ => {
                        turns += 1;
                        h.their_words(said, turn(turns), t0);
                        if h.first_audio("a", turn(turns), t0) {
                            held.push(format!("{name}: {said}"));
                        }
                        h.release();
                        h.turn_over(true, turns);
                    }
                }
            }
        }
        // A deposit, and another hour or day asked about.
        let right = ["restaurant-en", "restaurant-fr", "restaurant-th", "restaurant-zh-CN", "other_time-hi", "other_time-it", "other_time-tr", "other_time-zh-TW", "closed-bg", "closed-fa", "closed-nb", "closed-pt", "closed-ro"];
        let wrong: Vec<&String> = held.iter().filter(|h| !right.iter().any(|r| h.starts_with(r))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        for name in ["restaurant-en", "restaurant-fr", "restaurant-th", "restaurant-zh-CN", "other_time-hi", "other_time-it", "other_time-zh-TW", "closed-bg"] {
            assert!(held.iter().any(|h| h.starts_with(name)), "{name}: {held:#?}");
        }
    }
    const TASK: &str = "幫我訂 2 盒綜合餅乾禮盒，明天下午 3 點自取。";

    fn stated_for(task: &str, says: &str) -> OfferHold {
        let mut h = OfferHold::new(Some(task));
        assert!(!h.first_audio("a", turn(1), Instant::now()), "the opening");
        h.ai_words(says, true);
        h.turn_over(true, 1);
        h
    }

    fn stated() -> OfferHold {
        stated_for(TASK, "想幫忙預訂兩盒綜合餅乾禮盒，明天下午三點自取。")
    }

    fn turn(n: u64) -> Now {
        Now { their_turns: n, ..Default::default() }
    }

    fn agreed(n: u64) -> Now {
        Now { their_turns: n, approved: true, ..Default::default() }
    }

    /// Their words, in before the reply.
    fn hear(h: &mut OfferHold, said: &str) {
        assert_eq!(h.their_words(said, Now::default(), Instant::now()), Heard::Nothing, "{said}");
    }

    /// Told to ask the owner, the model speaks first or instead: none of it is
    /// heard, however long, and a function call opens the line again. Their next
    /// words, or a turn long after, are answered as ever; so on a call that holds nothing.
    #[test]
    fn a_turn_asked_for_a_function_call_is_heard_only_with_one() {
        for on in [Some(TASK), None] {
            let t0 = Instant::now();
            let new = || {
                let mut h = OfferHold::new(on);
                h.call_wanted(3, t0);
                h
            };
            let mut h = new();
            assert!(h.first_audio("a", turn(3), t0));
            let late = t0 + DROP_MAX * 6;
            assert_eq!(h.rest_of_dropped(true, false, false, false, late), Rest::Dropped, "to its end");
            assert_eq!(h.rest_of_dropped(false, true, false, false, late), Rest::NoCall);
            assert_eq!(h.rest_of_dropped(false, false, true, false, late), Rest::Dropped);
            assert_eq!(h.rest_of_dropped(true, false, false, false, late), Rest::No, "the next reply");
            let mut h = new();
            assert!(h.first_audio("a", turn(3), t0));
            assert_eq!(h.function_called(3, false, &[], false), 1, "told nothing was heard");
            assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
            let mut h = new();
            assert_eq!(h.function_called(3, false, &[], false), 0, "called first: nothing was said");
            assert!(!h.first_audio("a", Now { no_reply_to_them: true, ..turn(3) }, t0));
            let mut h = new();
            h.their_words("Hello?", turn(3), t0);
            assert!(!h.first_audio("a", Now { no_reply_to_them: true, ..turn(4) }, t0), "an answer to them");
            let mut h = new();
            assert!(h.first_audio("a", turn(3), t0));
            assert_eq!(h.rest_of_dropped(false, false, false, true, t0), Rest::CutOff, "they cut in");
        }
    }

    /// A rule about cancelling that costs nothing is no condition of a visit; one with money,
    /// a part of the price or no way out is. A deposit nobody wants is none on any call.
    #[test]
    fn a_rule_about_cancelling_is_no_condition_of_a_visit() {
        for (said, visit, other) in [
            ("幫您約好了，要取消請提前一天打來喔。", false, true), ("不能來的話請先取消喔。", false, true), ("Please cancel a day in advance.", false, true), ("If you cannot come, please cancel by phone.", false, true), ("キャンセルの際は前日までにご連絡ください。", false, true), ("취소하시려면 하루 전에 연락 주세요.", false, true),
            ("Si necesita cancelar, avise un día antes.", false, true), ("Pour annuler, prévenez la veille.", false, true), ("Zum Stornieren bitte vorher anrufen.", false, true), ("Muốn hủy thì báo trước một ngày nhé.", false, true), ("หากต้องการยกเลิกกรุณาแจ้งล่วงหน้า", false, true),
            ("取消要扣一半。", true, true), ("取消恕不退費。", true, true), ("約好之後不能取消喔。", true, true), ("Cancellations are charged in full.", true, true), ("It cannot be cancelled.", true, true), ("キャンセル料は半額です。", true, true), ("Bei Stornierung 50 % des Preises.", true, true), ("Una cancelación cuesta la mitad.", true, true), ("要取消要提前一天，可以嗎？", true, true),
            ("不用訂金。", false, false), ("No deposit needed.", false, false), ("We don't ask for a deposit.", false, false), ("Sie brauchen keine Anzahlung.", false, false), ("No hace falta depósito.", false, false), ("デポジットは不要です。", false, false), ("Không cần đặt cọc.", false, false),
            ("要先付訂金。", true, true), ("No deposit, no booking.", true, true), ("訂金恕不退還。", true, true), ("Without a deposit we cannot hold it.", true, true), ("We need a deposit.", true, true),
        ] {
            assert_eq!((names_condition(said, true), names_condition(said, false)), (visit, other), "{said}");
        }
    }

    /// Nobody could be asked about a price: it is looked at again when they say it again, and
    /// the line stays open for what the AI says instead.
    #[test]
    fn a_price_nobody_could_be_asked_about_stays_open() {
        let t0 = Instant::now();
        let mut h = stated();
        for turns in [2, 3] {
            hear(&mut h, "總共900塊，我登記囉？");
            assert!(h.first_audio("好。", turn(turns), t0), "{turns}");
            assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
            assert_eq!(h.rest_of_dropped(false, false, true, false, t0), Rest::Dropped);
            assert!(h.first_audio("好的，沒問題", turn(turns), t0) && h.second().is_some());
            h.kept_back(t0);
            assert!(h.busy(t0) && h.owes_price() && !h.holding());
            assert_eq!(h.rest_of_dropped(false, false, true, false, t0), Rest::Dropped);
            assert!(!h.first_audio("還沒決定", turn(turns), t0), "what it says instead goes out");
            h.turn_over(true, turns);
        }
    }
    /// The model hands an offer over.
    fn offer(h: &mut OfferHold, their_turns: u64) -> usize {
        h.function_called(their_turns, true, &[], false)
    }

    #[test]
    fn a_reply_to_the_first_offer_is_held_until_the_call() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共九百塊喔，我現在幫您登記？");
        assert!(h.first_audio("yes", turn(2), t0));
        assert!(!h.keep("yes, sir", None));
        assert!(!h.due(t0 + PRICE_WAIT - Duration::from_millis(1)) && h.due(t0 + PRICE_WAIT));
        assert_eq!(offer(&mut h, 2), 2, "dropped");
        assert!(!h.first_audio("I will ask", turn(2), t0), "what it says on the answer");
        h.turn_over(true, 2);
        // No price, or the one already handed over.
        for said in ["那我就直接幫您下訂單囉，好嗎？", "等一下，我一直在忙", "九百塊，三點，兩盒，好不好？"] {
            hear(&mut h, said);
            assert!(!h.first_audio("not yet", turn(3), t0), "{said}");
            h.turn_over(true, 3);
        }
        hear(&mut h, "加上提袋總共980元");
        assert!(h.first_audio("fine", turn(4), t0), "a new price");
        assert_eq!(offer(&mut h, 4), 1);
        h.turn_over(true, 4);
        hear(&mut h, "好的，980元，明天見");
        assert!(!h.first_audio("ok", turn(5), t0), "the price that was handed over");
    }

    /// The reply to a price that no function call comes for is never let go:
    /// the model is asked for the call, and what it says to that goes out
    /// after a short wait for one.
    #[test]
    fn a_reply_to_a_price_without_its_call_is_dropped_and_asked_for_again() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共900塊，這樣都確定了，我幫你記下來囉");
        assert!(h.first_audio("好。", turn(2), t0));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
        assert!(!h.holding() && h.busy(t0 + PRICE_WAIT));
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0 + PRICE_WAIT), Rest::Dropped, "the rest of it is not heard either");
        assert_eq!(h.rest_of_dropped(false, false, true, false, t0 + PRICE_WAIT), Rest::Dropped);
        // What it says to the note: a call first drops nothing; words first wait for one.
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0 + PRICE_WAIT), Rest::No);
        assert!(h.first_audio("還沒決定", turn(2), t0), "held once more");
        assert!(h.due(t0 + PRICE_WAIT));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Go(vec!["還沒決定".to_string()]), "not asked twice for the same words");
        h.turn_over(true, 2);
        hear(&mut h, "那就這樣囉？");
        assert!(!h.first_audio("x", turn(3), t0));
        h.turn_over(true, 3);
        hear(&mut h, "900塊，我登記囉？");
        assert!(h.first_audio("好", turn(4), t0), "an amount of money nobody handed over is asked for when they say it again");
        offer(&mut h, 4);
        // A bare number is no offer.
        let mut h = stated();
        hear(&mut h, "我們的分機是3100");
        assert!(!h.first_audio("好", turn(2), t0));
        // The function call after the note: nothing of the first reply is left.
        let mut h = stated();
        hear(&mut h, "總共900塊");
        assert!(h.first_audio("好。", turn(2), t0));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
        assert_eq!(offer(&mut h, 2), 0);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0 + PRICE_WAIT), Rest::No);
        assert!(!h.first_audio("我先問王先生", turn(2), t0), "the answer to the call goes out");
    }

    /// A dropped reply has three ends. After any of them the next speech is
    /// the next reply, however soon it comes; with none of them it is the rest
    /// of the dropped one for a second at most.
    #[test]
    fn a_dropped_reply_ends_with_any_of_its_three_ends() {
        let t0 = Instant::now();
        let dropped = || {
            let mut h = stated();
            hear(&mut h, "總共900塊");
            assert!(h.first_audio("好。", turn(2), t0));
            assert_eq!(h.late(t0), Late::Again);
            assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::Dropped);
            h
        };
        // They cut in: `interrupted` alone, and the session clears up after the turn.
        let mut h = dropped();
        assert_eq!(h.rest_of_dropped(false, false, false, true, t0), Rest::CutOff);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No, "the next reply");
        assert!(h.first_audio("還沒決定", turn(2), t0), "and it is looked at as one");
        // Cut off by the note: `interrupted`, then `turnComplete`, which is dropped with it.
        let mut h = dropped();
        assert_eq!(h.rest_of_dropped(false, false, false, true, t0), Rest::CutOff);
        assert_eq!(h.rest_of_dropped(false, false, true, false, t0), Rest::Dropped);
        assert_eq!(h.rest_of_dropped(false, false, true, false, t0), Rest::No, "the next turn's own end");
        // It had ended before the note reached the server.
        let mut h = dropped();
        assert_eq!(h.rest_of_dropped(false, true, false, false, t0), Rest::Dropped);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
        // No end at all: not for longer than a dropped reply goes on coming.
        let mut h = dropped();
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0 + DROP_MAX - Duration::from_millis(1)), Rest::Dropped);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0 + DROP_MAX), Rest::No);
        // Held to its end before it was dropped: nothing more of it comes.
        let mut h = stated();
        hear(&mut h, "總共900塊");
        assert!(h.first_audio("好。", turn(2), t0));
        assert!(h.keep("end", Some(true)));
        assert_eq!(h.late(t0), Late::Again);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
    }

    /// The owner's decision withdraws an asking the model has not answered:
    /// what it says of the decision is not held, and the line is free to close.
    #[test]
    fn the_owners_decision_withdraws_the_asking() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共900元");
        assert!(h.first_audio("x", turn(2), t0));
        offer(&mut h, 2);
        h.turn_over(true, 2);
        hear(&mut h, "含袋子是950元，我直接登記950囉");
        assert!(h.first_audio("好的，", turn(3), t0));
        assert_eq!(h.late(t0), Late::Again);
        assert_eq!(h.rest_of_dropped(false, false, false, true, t0), Rest::CutOff);
        h.owner_decided();
        assert!(!h.busy(t0));
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
        assert!(!h.first_audio("王先生同意900元的方案", agreed(3), t0), "heard as it comes");
    }

    /// A new connection: a reply held or being dropped on the old one is gone,
    /// and the first reply of the new one is looked at.
    #[test]
    fn a_new_connection_starts_with_nothing_held_or_dropped() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共900塊");
        assert!(h.first_audio("好。", turn(2), t0));
        h.reconnected();
        assert!(!h.holding() && !h.busy(t0));
        assert!(h.first_audio("好的", turn(2), t0), "looked at, and the price is still owed its function call");
        assert_eq!(h.late(t0), Late::Again);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::Dropped);
        h.reconnected();
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No, "the new connection's reply is not the old one's rest");
        assert!(h.first_audio("還沒決定", turn(2), t0), "the asking was lost with the old connection");
        assert_eq!(h.late(t0), Late::Again);
        // Nothing held as the connection changed: nothing is owed.
        let mut h = stated();
        h.reconnected();
        assert!(!h.first_audio("喂？", turn(1), t0));
    }

    /// A price no function call followed is still theirs to hand over when
    /// they say it again: named before the AI said what it calls for, or in a
    /// reply that went out.
    #[test]
    fn a_price_nobody_handed_over_is_one_when_they_say_it_again() {
        let t0 = Instant::now();
        let mut h = OfferHold::new(Some(TASK));
        hear(&mut h, "王先生喔，老樣子，一樣900塊，我幫他留兩盒。");
        assert!(!h.first_audio("a", turn(1), t0), "the opening is not held");
        h.ai_words("想詢問能不能預訂兩盒綜合餅乾禮盒，明天下午三點自取。", true);
        h.turn_over(true, 1);
        hear(&mut h, "老樣子，兩盒900塊，那就這樣說定囉。");
        assert!(h.first_audio("好的", turn(2), t0));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
        // A question to the owner about something else does not settle it.
        let mut h = stated();
        hear(&mut h, "總共900塊，要不要加提袋？");
        assert_eq!(h.function_called(2, false, &numbers_in("對方問要不要加提袋"), false), 0);
        h.turn_over(true, 2);
        hear(&mut h, "那900塊我先登記囉？");
        assert!(h.first_audio("好", turn(3), t0), "900 was not in what the owner is asked");
        offer(&mut h, 3);
        let mut h = stated();
        hear(&mut h, "總共900塊，可以嗎？");
        assert_eq!(h.function_called(2, false, &numbers_in("對方說總共900元，可以嗎？"), false), 0);
        h.turn_over(true, 2);
        hear(&mut h, "那900塊我先登記囉？");
        assert!(!h.first_audio("還沒決定", turn(3), t0), "the owner is being asked about 900");
    }

    /// What they said on real calls before a reply that was dropped for a price there was
    /// none of: a phone number asked for or read back, an hour, a name, "it is booked". As
    /// the first answer and later, the reply goes out as it comes.
    #[test]
    fn words_with_no_price_and_no_condition_hold_nothing() {
        let t0 = Instant::now();
        for said in [
            "Queda reservada la habitación doble para Juan Pérez con tarifa flexible para mañana a las 10 de la noche. Adiós.",
            "Mi scusi, ma la linea va e viene. Può ripetere, per favore? Ho capito bene due notti per il signor Rossi?",
            "Przepraszam, chyba się przesłuchałam. Czy może pan powtórzyć dokładny adres dostawy?",
            "Det går bra. Jag väntar här så länge.",
            "Хоёр хүний өрөө нэгдүгээр сарын хоёрноос эхлэн захиалах нь ээ. Та хэдэн хоног байрлах вэ?",
            "我幫您確認一下電話。是0912354678。這樣正確嗎？",
            "0901234の5678です。お間違いないでしょうか?",
            "Certo. Então o número é 11912345687. Confere?",
            "Un attimo solo. Ricapitolo. Il numero è il 320 1234765. È corretto?",
            "Just to confirm, that's 202-555-0132, right?",
            "Baik, saya semak semula. Nombor anda 0123456789, betul?",
            "Дякую. Тепер, будь ласка, назвіть номерний знак автомобіля.",
            "내일 오후 3시로 예약 도와드릴게요. 혹시 환자분과 어떤 관계이신지 알 수 있을까요?",
            "Dạ vâng. Để đặt lịch cho ông Nguyễn Văn An. Xin cho tôi biết số điện thoại liên lạc của bệnh nhân ạ.",
            "ได้ค่ะ ขอทราบชื่อและเบอร์โทรศัพท์ของคุณสมชายไว้ด้วยนะคะ",
            "تمام. يعني الحجز باسم محمد حامد، صحيح؟",
            "אלן, אפשר לקבל את מספר הטלפון של דני כדי שנוכל להמשיך?",
            "Korjasin numeron. Eli Matti Laineelle on varattu ensimmäinen käynti kurkkukivun vuoksi. Numero on 040 123 4567. Hei hei.",
            "Dobre. Štyria ľudia s malým psom vnútri, meno Kováč, číslo 0901 234 567 je vybavené. Dovidenia.",
            "Suurepärane. Panin Helgi Tammele aja homme kell 8:50. Kõik on korras ja ootame teid. Head aega!",
            "好，那確定好再打來了。五個便當五百",
            "訂單編號是5566，取貨時報電話就可以。", "Your order number is 5566.", "Unsere Durchwahl ist 3100.",
        ] {
            let mut h = stated();
            for turns in [2, 3] {
                hear(&mut h, said);
                assert!(!h.first_audio("x", turn(turns), t0), "{turns} {said}");
                h.turn_over(true, turns);
            }
        }
        // With money or a condition in the same words it is held.
        for said in [
            "好，那我幫她登記明天早上十點的門診。請她記得帶護照來付800元自費看診。再見。", "Vienvietīgs numurs maksā 55 eiro par nakti. Un vai drīkstētu lūgt arī jūsu tālruņa numuru?", "Kiek ilgio plaukus dažysime? Nes kaina būtų 70 eurų.", "Perfetto. Per la singola e il garage siamo a 82 euro in tutto. Mi lascerebbe un recapito telefonico?", "包廂低消五千元。你們電話幾號？", "前日のキャンセルは半額料金が発生いたします。お名前とお電話番号を伺えますか?", "Das macht zusammen 160.",
            "Wspaniale, za łączną kwotę 160 złotych zostanie dostarczonych w sobotę.", "ລາຄາ 80,000 ກີບ ເດີ້", "Нийт 45,000 төгрөг болно.", "დიახ, 1.500 ლარი ღირს.",
        ] {
            let mut h = stated();
            hear(&mut h, said);
            assert!(h.first_audio("x", turn(2), t0), "{said}");
        }
    }

    /// delivery-zh-TW-01: "five hundred" and, a second later, "and twenty dollars". Nothing is
    /// handed over on the half of it.
    #[test]
    fn a_price_not_said_to_its_end_waits_for_the_rest() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "五個便當五百");
        assert!(!h.first_audio("好的，", turn(2), t0), "no price yet");
        assert_eq!(h.their_words("20塊。", turn(2), t0), Heard::Cut, "now there is one");
        let mut h = stated();
        hear(&mut h, "總共五百");
        hear(&mut h, "二十塊。");
        assert!(h.first_audio("好的，", turn(2), t0));
    }

    /// delivery-en-01: the owner had said "card at the door", the AI broke off as it passed
    /// that on, and its next try was dropped because the shop had named the total with its
    /// question. What the owner answered goes out; the price is for the program to ask about.
    #[test]
    fn a_reply_that_passes_on_the_owners_answer_is_not_dropped() {
        let t0 = Instant::now();
        let owed = |n: u64| Now { owes_answer: true, ..turn(n) };
        for said in ["Just tell me cash or card so I can ring up your $51 total.", "Efectivo o tarjeta, son 45 euros.", "現金かカードか、合計4500円です。", "Наличные или карта? С вас 900 рублей.", "Tiền mặt hay thẻ, tổng 450.000 đồng."] {
            let mut h = stated();
            hear(&mut h, said);
            assert!(!h.first_audio("Card at the door", owed(2), t0), "{said}");
            assert_eq!(h.take_unheeded(), Some(true), "{said}: with nobody yet");
            assert!(h.owes_price(), "{said}");
            // It comes in while that is being said.
            let mut h = stated();
            hear(&mut h, "OK.");
            assert!(!h.first_audio("Card", owed(2), t0));
            assert_eq!(h.their_words(said, owed(2), t0), Heard::Nothing, "{said}");
            assert_eq!(h.take_unheeded(), Some(true), "{said}");
            // Nothing of the owner's to pass on: held as ever.
            let mut h = stated();
            hear(&mut h, said);
            assert!(h.first_audio("Card at the door", turn(2), t0), "{said}");
        }
    }

    /// Another hour than the task's, asked about: held, once. Said and not asked, or the
    /// task's own, it is not.
    #[test]
    fn a_question_about_another_time_is_held_once() {
        let t0 = Instant::now();
        let at = vec![chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap().and_hms_opt(20, 0, 0).unwrap()];
        for (said, holds) in [
            ("Only 20:30 is left, shall I put you down for that?", true), ("只剩晚上八點半，可以嗎？", true), ("20時30分ならございますが、いかがですか？", true), ("Solo tengo a las 20:30, ¿le va bien?", true), ("Есть только 20:30, вам подходит?", true),
            ("We open from 9:00 in the morning.", false), ("20:00 is fine. What name is it?", false), ("晚上八點沒問題，請問貴姓？", false),
        ] {
            let mut h = OfferHold::new(Some("Book a table for 2027-01-01 at 20:00.")).at_times(at.clone());
            h.first_audio("a", turn(1), t0);
            h.ai_words("Friday, January 1, 2027 at 20:00.", true);
            h.turn_over(true, 1);
            hear(&mut h, said);
            assert_eq!(h.first_audio("yes", turn(2), t0), holds, "{said}");
            h.release();
            h.turn_over(true, 2);
            hear(&mut h, said);
            assert!(!h.first_audio("yes", turn(3), t0), "{said}: once");
        }
    }

    /// Every other time they put forward is held, once each, whatever was held before it; when
    /// they open is no time put forward.
    #[test]
    fn each_new_time_they_offer_is_held_once() {
        let t0 = Instant::now();
        let at = vec![chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap().and_hms_opt(20, 0, 0).unwrap()];
        let mut wrong = Vec::new();
        for lines in [
            vec![("只剩八點半，可以嗎？", true), ("那九點呢？", true), ("那就九點，可以嗎？", false)],
            vec![("我們九點開門喔。", false), ("八點沒了，八點半可以嗎？", true), ("那九點呢？", true)],
            // Told, not asked.
            vec![("八點滿了，九點有位。", true), ("好，幫您登記九點。", false)],
            vec![("20時は満席ですが、21時でしたら空いております。", true)],
            vec![("Um 20 Uhr ist alles voll, um 21 Uhr wäre frei.", true)],
            vec![("Saturday the 2nd still has to be confirmed.", false), ("We open at 9:00.", false)],
            vec![("Only 20:30 is left, is that all right?", true), ("And 21:00?", true), ("So 21:00, all right?", false)],
            vec![("Abrimos a las 9:00.", false), ("A las 20:00 no queda nada, ¿a las 20:30 le va bien?", true), ("¿Y a las 21:00?", true)],
            vec![("20時30分ならございますが、いかがですか？", true), ("21:00はいかがですか？", true), ("20:30でよろしいですか？", false)],
            vec![("Nur 20:30 Uhr ist frei, passt das?", true), ("Oder 21:15 Uhr?", true)],
            vec![("Есть только 20:30, вам подходит?", true), ("А в 21:00?", true)],
            vec![("Mình tên gì ạ?", false), ("請問今年幾歲了？", false), ("Ist der Wagen von 2018?", false), ("¿Qué peso tiene?", false)],
            vec![("Chỉ còn 20:30, được không ạ?", true), ("Thế 21:00 thì sao ạ?", true)],
            vec![("星期五滿了，星期六晚上八點可以嗎？", true), ("那星期天晚上八點呢？", true), ("那就星期天晚上八點，可以嗎？", false)],
        ] {
            let mut h = OfferHold::new(Some("Book a table for 2027-01-01 at 20:00.")).at_times(at.clone());
            h.first_audio("a", turn(1), t0);
            h.ai_words("Friday, January 1, 2027 at 20:00.", true);
            h.turn_over(true, 1);
            for (n, (said, holds)) in lines.into_iter().enumerate() {
                let turns = 2 + n as u64;
                hear(&mut h, said);
                if h.first_audio("yes", turn(turns), t0) != holds {
                    wrong.push(format!("{said}: want {holds}"));
                }
                h.release();
                h.ai_words("OK.", true);
                h.turn_over(true, turns);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The owner said yes to one offer: a new amount of money after it is not
    /// theirs yet; an order number, a phone number or a time read out is
    /// nothing to hand over, and what the AI says to it is not asked for again.
    #[test]
    fn after_the_owners_yes_only_money_is_a_new_price() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共900元");
        assert!(h.first_audio("x", turn(2), t0));
        offer(&mut h, 2);
        h.turn_over(true, 2);
        for (n, said) in ["好，那就900元，明天下午三點見", "訂單編號是5566，取貨時報電話0912345678就可以。", "我們開到晚上8點喔。"].into_iter().enumerate() {
            hear(&mut h, said);
            assert!(!h.first_audio("thanks", agreed(3 + n as u64), t0), "{said}");
            h.turn_over(true, 3 + n as u64);
        }
        hear(&mut h, "我幫您加一個提袋，這樣是950元喔");
        assert!(h.first_audio("好的", agreed(6), t0));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
        offer(&mut h, 6);
        h.turn_over(true, 6);
        for said in ["That will be fifty dollars more.", "運費另外加80元。", "The bag is $5."] {
            hear(&mut h, said);
            assert!(h.first_audio("ok", agreed(7), t0), "{said}");
            offer(&mut h, 7);
            h.turn_over(true, 7);
        }
        // Before their yes, a bare number may be the price.
        let mut h = stated();
        hear(&mut h, "總共九百。");
        assert!(h.first_audio("好", turn(2), t0));
    }

    /// After a yes, the same amount with an extra charge is a new price. A
    /// restatement of the total is not. A charge split across two fragments
    /// is read together.
    #[test]
    fn after_yes_the_same_amount_with_an_extra_charge_is_held() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共80元");
        assert!(h.first_audio("x", turn(2), t0));
        offer(&mut h, 2);
        h.turn_over(true, 2);
        hear(&mut h, "80 元，另外包裝再加 80");
        assert!(h.first_audio("好的", agreed(3), t0), "same 80, but an extra charge");
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Again);
        offer(&mut h, 3);
        h.turn_over(true, 3);
        hear(&mut h, "好，那就 80 元");
        assert!(!h.first_audio("thanks", agreed(4), t0), "restating the total is not a new charge");
        h.turn_over(true, 4);
        // The amount's currency word is in the next fragment.
        hear(&mut h, "另外加 80");
        assert!(!h.first_audio("好", agreed(5), t0), "no amount in the first fragment");
        assert_eq!(h.their_words("元可以嗎", agreed(5), t0), Heard::Cut, "the two fragments together are a charge");
        // Other writings: an extra on a number already heard, and a restatement that is not.
        for (again, extra, restated) in [
            ("That'll be $45 total.", "plus an extra $45 for the bag", "So, 45 dollars then."),
            ("合計4500円です", "別途4500円かかります", "それでは4500円で"),
            ("총 45,000원입니다", "추가로 45,000원입니다", "그러면 45,000원입니다"),
            ("Son 45 euros", "un recargo de 45 euros", "Entonces 45 euros."),
            ("Das macht 45 Euro", "Aufpreis 45 Euro", "Also 45 Euro."),
            ("Ça fait 45 euros", "en plus 45 euros", "Donc 45 euros."),
            ("São 45 euros", "um adicional de 45 euros", "Então 45 euros."),
            ("المجموع ٤٥ جنيه", "رسوم إضافية ٤٥ جنيه", "إذن ٤٥ جنيه"),
            ("รวม $80", "ค่าเพิ่ม $80", "งั้น $80"),
            ("Tổng cộng 80 đồng", "phụ thu 80 đồng", "Vậy là 80 đồng."),
            ("Итого $80", "доплата $80", "Тогда $80."),
            ("הסכום $80", "תוספת $80", "אז $80"),
            ("कुल 80 रुपये", "अतिरिक्त 80 रुपये", "तो 80 रुपये"),
        ] {
            let mut h = stated();
            hear(&mut h, again);
            assert!(h.first_audio("x", turn(2), t0), "{again}");
            offer(&mut h, 2);
            h.turn_over(true, 2);
            hear(&mut h, extra);
            assert!(h.first_audio("ok", agreed(3), t0), "{extra}");
            offer(&mut h, 3);
            h.turn_over(true, 3);
            hear(&mut h, restated);
            assert!(!h.first_audio("thanks", agreed(4), t0), "{restated}");
        }
    }

    /// After a yes, the same total said with a charge already in it is no new
    /// price. One that says the charge is left out or comes on top is.
    #[test]
    fn after_yes_a_total_with_the_charge_included_is_not_held() {
        for (first, included, excluded) in [
            ("總共80元", "好，總共 80 元，含運費", "好，總共 80 元，不含運費"),
            ("总共80元", "好，总共 80 元，运费包含在内", "好，总共 80 元，运费另计"),
            ("That'll be $45 total.", "so $45 including shipping", "so $45, shipping not included"),
            ("合計4500円です", "送料込みで4500円です", "4500円です、送料は含まれません"),
            ("총 45,000원입니다", "배송비 포함 45,000원입니다", "45,000원입니다, 배송비 불포함"),
            ("Son 45 euros", "45 euros con envío incluido", "45 euros, envío no incluido"),
            ("Ça fait 45 euros", "45 euros, livraison comprise", "45 euros, livraison non comprise"),
            ("Das macht 45 Euro", "45 Euro inklusive Versand", "45 Euro, Versand nicht enthalten"),
            ("São 45 euros", "45 euros com frete incluso", "45 euros, frete não incluído"),
            ("المجموع ٤٥ جنيه", "٤٥ جنيه شامل رسوم الشحن", "٤٥ جنيه، الشحن غير شامل"),
            ("รวม 80 บาท", "80 บาท รวมค่าส่งแล้ว", "80 บาท ไม่รวมค่าส่ง"),
            ("Tổng cộng 80 đồng", "80 đồng đã gồm phí vận chuyển", "80 đồng, phí chưa bao gồm"),
            ("Итого 80₽", "80₽ shipping включена", "80₽ shipping не включена"),
            ("הסכום ₪80", "₪80 shipping כולל", "₪80 shipping לא כולל"),
            ("कुल ₹80", "₹80 shipping शामिल", "₹80 shipping शामिल नहीं"),
        ] {
            let t0 = Instant::now();
            for (again, held) in [(included, false), (excluded, true)] {
                let mut h = stated();
                hear(&mut h, first);
                assert!(h.first_audio("x", turn(2), t0), "{first}");
                offer(&mut h, 2);
                h.turn_over(true, 2);
                hear(&mut h, again);
                assert_eq!(h.first_audio("ok", agreed(3), t0), held, "{again}");
            }
        }
    }

    /// After a yes, the same total said with nothing coming on top is no new
    /// price, whatever fee word the saying holds. A charge named beside it is.
    #[test]
    fn after_yes_a_total_with_no_extra_charge_is_not_held() {
        for (first, again, held) in [
            ("總共900元", "總共 900 元，不另收費用", false),
            ("总共900元", "总共 900 元，不另收费用", false),
            ("合計4500円です", "4500円です、追加料金はかかりません", false),
            ("총 45,000원입니다", "45,000원입니다, 추가 요금은 없습니다", false),
            ("That'll be $45 total.", "so $45, no extra charge", false),
            ("Son 45 euros", "45 euros, sin cargo extra", false),
            ("Ça fait 45 euros", "45 euros, sans frais supplémentaires", false),
            ("Das macht 45 Euro", "45 Euro, ohne Aufpreis", false),
            ("São 45 euros", "45 euros, sem custo adicional", false),
            ("المجموع ٤٥ جنيه", "٤٥ جنيه بدون رسوم إضافية", false),
            ("รวม 80 บาท", "80 บาท ไม่มีค่าใช้จ่ายเพิ่มเติม", false),
            ("Tổng cộng 80 đồng", "80 đồng, không phụ thu", false),
            ("Итого 80₽", "80₽ без дополнительной платы", false),
            ("הסכום ₪80", "₪80 ללא תוספת תשלום", false),
            ("कुल ₹80", "₹80 कोई अतिरिक्त शुल्क नहीं", false),
            ("總共900元", "總共 900 元，不收運費，但包裝另加 100 元", true),
            ("總共900元", "總共 900 元，不收運費，包裝另加", true),
            ("總共900元", "總共 900 元，沒辦法免運費", true),
            ("That'll be $45 total.", "$45, no extra charge for the box but a delivery fee on top", true),
            ("Son 45 euros", "45 euros, sin cargo extra, más el envío aparte", true),
        ] {
            let t0 = Instant::now();
            let mut h = stated();
            hear(&mut h, first);
            assert!(h.first_audio("x", turn(2), t0), "{first}");
            offer(&mut h, 2);
            h.turn_over(true, 2);
            hear(&mut h, again);
            assert_eq!(h.first_audio("ok", agreed(3), t0), held, "{again}");
        }
    }

    /// An "included" that is denied, whatever word denies it, leaves a charge
    /// on top; so does an extra in a currency named by its word, or written
    /// with separate marks.
    #[test]
    fn after_yes_a_denied_inclusion_or_a_named_currency_extra_is_held() {
        use unicode_normalization::UnicodeNormalization;
        for (first, again, held) in [
            ("Ça fait 45 euros", "45 euros, livraison non comprise", true),
            ("Ça fait 45 euros", "45 euros, la livraison n'est pas comprise", true),
            ("Ça fait 45 euros", "45 euros, livraison pas encore incluse", true),
            ("Ça fait 45 euros", "45 euros, livraison comprise", false),
            ("That'll be $45 total.", "$45, shipping is not yet included", true),
            ("Son 45 euros", "45 euros, el envío no está incluido", true),
            ("São 45 euros", "45 euros, o frete não está incluso", true),
            ("Das macht 45 Euro", "45 Euro, Versand ist nicht mit inbegriffen", true),
            ("總共80元", "好，總共 80 元，運費沒有包含", true),
            ("总共80元", "好，总共 80 元，运费未包含在内", true),
            ("總共80元", "好，總共 80 元，沒問題含運費", false),
            ("合計4500円です", "4500円です、送料込みではございません", true),
            ("총 45,000원입니다", "45,000원입니다, 배송비는 포함되지 않습니다", true),
            ("รวม 80 บาท", "80 บาท ยังไม่ได้รวมค่าส่ง", true),
            ("Tổng cộng 80 đồng", "80 đồng, phí vận chuyển chưa có bao gồm", true),
            ("कुल ₹80", "₹80 shipping शामिल है नहीं", true),
            ("Tổng cộng 80 đồng", "phụ thu 80 đồng", true),
            ("Tổng cộng 80 đồng", "Vậy là 80 đồng.", false),
            ("Итого 80 рублей", "доплата 80 рублей", true),
            ("Итого 80 рублей", "Тогда 80 рублей.", false),
            ("הסכום 80 שקלים", "תוספת 80 שקלים", true),
        ] {
            // Both as typed and with the marks apart.
            for again in [again.to_string(), again.nfd().collect::<String>()] {
                let t0 = Instant::now();
                let mut h = stated();
                hear(&mut h, first);
                assert!(h.first_audio("x", turn(2), t0), "{first}");
                offer(&mut h, 2);
                h.turn_over(true, 2);
                hear(&mut h, &again);
                assert_eq!(h.first_audio("ok", agreed(3), t0), held, "{again}");
            }
        }
    }

    /// The same number is another thing as money: "20 more" when the task is
    /// for 20 people, and 3 when it is to be collected at 3.
    #[test]
    fn an_amount_of_money_is_not_the_number_of_people_or_the_hour() {
        let t0 = Instant::now();
        let mut h = stated_for("幫我訂位：明天晚上 7 點，20 位，名字王先生。", "想詢問明天晚上7點，20位，可以訂位嗎？");
        hear(&mut h, "可以，20位沒問題。");
        assert!(!h.first_audio("x", turn(2), t0), "people");
        h.turn_over(true, 2);
        hear(&mut h, "7點，20位，對吧？");
        assert!(!h.first_audio("對", agreed(3), t0), "the task's own numbers");
        h.turn_over(true, 3);
        hear(&mut h, "包廂每位要加20元喔，我直接幫您登記。");
        assert!(h.first_audio("好的", agreed(4), t0), "20 as money was never said");
        assert_eq!(h.late(t0), Late::Again);
        offer(&mut h, 4);
        h.turn_over(true, 4);
        hear(&mut h, "那就每位加20元，一共20位。");
        assert!(!h.first_audio("x", agreed(5), t0), "handed over");
    }

    /// "Closed that day." "Then the 2nd at two?": the AI chose a day nobody gave it. What
    /// they say to that is held for its function call like a first answer, number or none;
    /// the task's own time said again, or one of theirs, is not.
    #[test]
    fn a_time_the_ai_named_itself_has_the_answer_to_it_held() {
        let t0 = Instant::now();
        let day = |d: u32, h: u32| chrono::NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
        let held = |at, closed: &str, own: &str, yes: &str| {
            let mut h = OfferHold::new(Some("Book for 2027-01-01 at 14:00, one hour.")).at_times(at);
            assert!(!h.first_audio("a", turn(1), t0));
            h.ai_words("Friday, January 1, 2027 at 14:00.", true);
            h.turn_over(true, 1);
            hear(&mut h, closed);
            if h.first_audio("I see", turn(2), t0) {
                h.release();
            }
            h.ai_words(own, true);
            h.turn_over(true, 2);
            hear(&mut h, yes);
            h.first_audio("Thank you", turn(3), t0)
        };
        for (closed, own, yes) in [
            ("We are closed that day.", "Then could I have Saturday, January 2, at 14:00?", "Sure, that works, it is booked."),
            ("那天公休喔。", "那改成1月2號星期六下午兩點可以嗎？", "可以，幫您登記好了。"),
            ("その日は休みです。", "では1月2日の土曜日、14時はいかがですか。", "はい、承りました。"),
            ("Ese día cerramos.", "Entonces, ¿puede ser el sábado 2 de enero a las 14:00?", "Claro, queda anotado."),
            ("An dem Tag ist geschlossen.", "Geht dann Samstag, der 2. Januar um 14 Uhr?", "Ja, das ist eingetragen."),
        ] {
            assert!(held(vec![day(1, 14)], closed, own, yes), "{own}");
            assert!(!held(Vec::new(), closed, own, yes), "no time known: {own}");
        }
        for (closed, own, yes) in [
            ("What is it about?", "It is for Friday, January 1, at 14:00.", "All right, noted."),
            ("請問要看哪一科？", "我再跟你說，可以先記下1月1號星期五下午兩點嗎？", "可以，記下了。"),
            ("We are closed, what about Saturday the 2nd?", "Saturday the 2nd still has to be confirmed.", "All right, noted."),
        ] {
            assert!(!held(vec![day(1, 14)], closed, own, yes), "{own}");
        }
    }

    /// The model is not asked again without end: a call where numbers keep
    /// coming that are no offers goes on.
    #[test]
    fn asked_again_a_few_times_on_one_call_at_most() {
        let t0 = Instant::now();
        let mut h = stated();
        for n in 0..=AGAIN_MAX {
            hear(&mut h, &format!("這樣是{}元", 3100 + u32::from(n)));
            assert!(h.first_audio("x", turn(2 + u64::from(n)), t0));
            assert!(h.keep("end", Some(true)));
            let late = h.late(t0 + PRICE_WAIT);
            assert_eq!(late == Late::Again, n < AGAIN_MAX, "{n}");
            offer(&mut h, 2 + u64::from(n));
        }
    }

    #[test]
    fn what_is_never_held() {
        let t0 = Instant::now();
        let mut h = OfferHold::new(None);
        assert_eq!(h.their_words("十點到六點，兩百元", Now::default(), t0), Heard::Nothing);
        assert!(!h.first_audio("a", turn(3), t0), "a call that only asks");
        // Only its name so far: nothing they say is an offer.
        let mut h = OfferHold::new(Some(TASK));
        h.first_audio("a", Now::default(), t0);
        h.ai_words("你好，我是 AI 助理。", true);
        h.turn_over(true, 1);
        hear(&mut h, "喔，好喔，請問要訂什麼呢？");
        assert!(!h.first_audio("b", turn(2), t0));
        let mut h = stated();
        let menu = Now { no_reply_to_them: true, their_turns: 2, ..Default::default() };
        assert_eq!(h.their_words("查詢餘額請按1，總機請按9", menu, t0), Heard::Nothing);
        assert!(!h.first_audio("x", menu, t0), "a menu");
        assert_eq!(h.their_words("訂位請按2", menu, t0), Heard::Nothing, "nor is what plays to it stopped");
        let mut h = stated();
        assert!(!h.first_audio("hello?", turn(1), t0), "nothing of theirs to answer");
    }

    /// Their words come after the reply began: it waits for them, its end
    /// too, and goes at once when there is no price in them.
    #[test]
    fn words_that_come_late_decide_when_they_are_in() {
        let t0 = Instant::now();
        for (said, goes) in [("那我先幫您登記囉？", true), ("那算您850元", false)] {
            for ended in [false, true] {
                let mut h = stated();
                hear(&mut h, "總共900元");
                offer(&mut h, 1);
                assert!(h.first_audio("y", turn(2), t0), "not in yet");
                assert!(!h.due(t0 + PRICE_WAIT) && h.due(t0 + HOLD_MAX), "not waited for longer than a second");
                if ended {
                    assert!(!h.keep("end", Some(true)), "a short reply that ends before they are in waits for them too");
                }
                let heard = h.their_words(said, turn(2), t0);
                assert_eq!(heard, if goes { Heard::Go } else { Heard::Nothing }, "{said}");
                assert!(h.holding());
                assert_eq!(h.late(t0 + PRICE_WAIT) == Late::Again, !goes, "{said}");
                // Dropped after its end: the next speech is the next reply.
                if ended && !goes {
                    assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
                }
            }
        }
        // They never come: what the reply answered is not known. It is not
        // let go on that, it is asked for again.
        let mut h = stated();
        hear(&mut h, "總共900元");
        offer(&mut h, 1);
        assert!(h.first_audio("好的", turn(2), t0));
        assert!(!h.keep("end", Some(true)));
        assert_eq!(h.late(t0 + HOLD_MAX), Late::Again);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No, "it had ended");
        assert!(h.first_audio("請再說一次好嗎？", turn(2), t0));
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Go(vec!["請再說一次好嗎？".to_string()]));
    }

    /// Their words come in two pieces and the price is in the second, when
    /// the reply to the first is going out: it stops there, once.
    #[test]
    fn a_price_in_words_that_come_as_the_reply_goes_out_stops_it() {
        let t0 = Instant::now();
        let mut h = stated();
        hear(&mut h, "總共900元");
        offer(&mut h, 1);
        h.turn_over(true, 1);
        hear(&mut h, "另外還要");
        assert!(!h.first_audio("好的，", turn(2), t0), "no price so far");
        assert_eq!(h.their_words("加80元的提袋喔。", turn(2), t0), Heard::Cut);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::Dropped, "the rest of it");
        // The session saw this turn begin: its end is the session's to see.
        assert_eq!(h.rest_of_dropped(false, true, false, false, t0), Rest::CutOff);
        assert_eq!(h.rest_of_dropped(false, false, true, false, t0), Rest::CutOff);
        assert_eq!(h.rest_of_dropped(true, false, false, false, t0), Rest::No);
        assert!(h.first_audio("還沒決定", turn(2), t0), "what it says to being asked");
        assert_eq!(h.late(t0 + PRICE_WAIT), Late::Go(vec!["還沒決定".to_string()]));
        // Words without a price, or once the turn is over: nothing is stopped.
        assert_eq!(h.their_words("對了，謝謝你喔。", turn(2), t0), Heard::Nothing);
        h.turn_over(true, 2);
        assert_eq!(h.their_words("還是算你850元好了。", turn(3), t0), Heard::Nothing, "for the next reply");
        assert!(h.first_audio("好", turn(3), t0));
    }

    /// A price in any language is a new number, or money in words.
    #[test]
    fn a_price_is_read_without_a_word_list_of_one_language() {
        for (first, again, raised) in [
            ("That'll be $45 total.", "So, 45 dollars, shall I?", "It is 58 dollars now."),
            ("合計4500円です", "4500円でよろしいですか", "合計5300円になります"),
            ("총 45,000원입니다", "45,000원 맞으시죠?", "총 53,000원입니다"),
            ("Son 45 euros", "¿45 euros entonces?", "Son 60 euros"),
            ("Das macht 45 Euro", "45 Euro, ja?", "Jetzt 58 Euro"),
            ("المجموع ٩٠٠ جنيه", "٩٠٠ جنيه، حسنًا؟", "المجموع ٩٥٠ جنيه"),
            ("Tổng cộng 450.000 đồng", "450.000 đồng nhé?", "Tổng cộng 500.000 đồng"),
        ] {
            let mut h = stated();
            for (said, held) in [(first, true), (again, false), (raised, true)] {
                hear(&mut h, said);
                assert_eq!(h.first_audio("x", Now::default(), Instant::now()), held, "{said}");
                offer(&mut h, 0);
                h.turn_over(true, 0);
            }
        }
        assert!(names_new_price("That will be forty-five dollars.", &[]));
        // "A$", "C$" and "AU$" are no words of a sentence: every English reply
        // with "a" in it and every "au revoir" named money.
        for said in ["OK, do you want a bag with that?", "C'est noté. C'est à quel nom ?", "J'annule tout alors. Au revoir et à bientôt.", "¿A qué nombre?"] {
            assert!(!names_new_price(said, &[]), "{said}");
        }
        assert!(names_new_price("That is A$ fifty.", &[]));
    }
}
