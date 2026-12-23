// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call: the one reply that may be a yes nobody gave is kept back
//! for a moment. On real calls the model said "yes" to a shop's first price
//! and only then, 0.5 to 1 s later, handed the offer over (check_proposal);
//! the shop had written the order down by then.
//!
//! A reply is held ([`OfferHold::first_audio`]) when the function call is
//! likely to come after its first words:
//!
//! - after the AI has said what it calls for and before the owner was asked
//!   about any offer: every reply to them;
//! - once they were asked: only a reply to words with a new number or price in
//!   them. "Shall I put it down then?" while the owner is asked is answered at
//!   once, as before.
//!
//! The function call comes: what was held is dropped, never played nor written
//! down. The reply ends or [`HOLD_MAX`] passes without one: it goes out as it
//! came. Never held: the opening, a call that only asks or passes something on
//! ([`crate::errands::universal::UniversalBrief::only_asks`]), a goodbye, a turn
//! a note of the program's asked for, anything once the owner has said yes.
//!
//! Their words come in before the reply's first audio (156 of 158 turns
//! measured). When they are not in yet and it matters what they say, the reply
//! is held until they are, and let go at once if there is no new price in them.

use std::time::Duration;

use tokio::time::Instant;

use crate::errands::universal::{names_new_price, numbers_in};

/// How long a reply waits for the function call. Measured from the first audio
/// to the call on 15 real calls: 0.48 to 0.98 s.
pub const HOLD_MAX: Duration = Duration::from_millis(1_000);

/// What the call is doing as a reply begins.
#[derive(Debug, Clone, Copy, Default)]
pub struct Now {
    /// A question is with the owner.
    pub waiting: bool,
    /// The owner said yes to an offer.
    pub approved: bool,
    /// The closing is under way, or a recording, a menu or a queue plays.
    pub no_reply_to_them: bool,
    /// Their turns so far (their voice has ended this many times).
    pub their_turns: u64,
}

struct Held {
    since: Instant,
    /// The model's messages, as they came.
    messages: Vec<String>,
    /// Their words are not in yet.
    unsure: bool,
}

#[derive(Default)]
pub struct OfferHold {
    /// The errand has something in it to buy or book.
    on: bool,
    /// The numbers of the task: the AI saying one says what it calls for.
    task: Vec<i128>,
    /// The AI has said what it calls for: nothing before that is an offer.
    stated: bool,
    ai_turns: u32,
    /// The owner was asked about an offer on this call.
    asked: bool,
    /// Their words no reply has begun to answer, and the last ones answered.
    words: String,
    answered: String,
    /// Every number so far, and whether a price came in words alone.
    known: Vec<i128>,
    /// Their turns when the last reply ended or a function was called.
    their_turns: u64,
    /// The model's turn under way has been looked at.
    looked: bool,
    held: Option<Held>,
}

impl OfferHold {
    /// `task`: what the call may say of the errand; None: nothing is held.
    pub fn new(task: Option<&str>) -> Self {
        let numbers = task.map(numbers_in).unwrap_or_default();
        OfferHold { on: task.is_some(), known: numbers.clone(), task: numbers, ..Default::default() }
    }

    /// Words of theirs. True: the reply held until they were in may go.
    pub fn their_words(&mut self, said: &str) -> bool {
        if !self.on {
            return false;
        }
        self.words.push_str(said);
        self.words.push(' ');
        if !self.held.as_ref().is_some_and(|h| h.unsure) {
            return false;
        }
        if self.take_words() {
            if let Some(h) = self.held.as_mut() {
                h.unsure = false;
            }
            return false;
        }
        true
    }

    /// Words the AI was heard to say.
    pub fn ai_words(&mut self, said: &str, opened: bool) {
        if self.on && !self.stated {
            self.stated = if self.task.is_empty() { opened } else { numbers_in(said).iter().any(|n| self.task.contains(n)) };
        }
    }

    /// Their words are being answered: whether there is a new price in them.
    fn take_words(&mut self) -> bool {
        let words = std::mem::take(&mut self.words);
        let new = names_new_price(&words, &self.known);
        self.known.extend(numbers_in(&words));
        self.answered = words;
        new
    }

    /// The model's turn begins with audio in `message`: true, it is held.
    pub fn first_audio(&mut self, message: &str, now: Now, at: Instant) -> bool {
        if !self.on || self.looked || self.held.is_some() {
            return false;
        }
        self.looked = true;
        let heard = !self.words.trim().is_empty();
        let theirs = heard || now.their_turns > self.their_turns;
        let new_price = heard && self.take_words();
        if !theirs || !self.stated || now.approved || now.no_reply_to_them {
            return false;
        }
        let only_a_new_price = self.asked || now.waiting;
        if heard && only_a_new_price && !new_price {
            return false;
        }
        self.held = Some(Held { since: at, messages: vec![message.to_string()], unsure: !heard && only_a_new_price });
        true
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// More of the held reply.
    pub fn keep(&mut self, message: &str) {
        if let Some(h) = self.held.as_mut() {
            h.messages.push(message.to_string());
        }
    }

    /// The held reply waited long enough.
    pub fn due(&self, at: Instant) -> bool {
        self.held.as_ref().is_some_and(|h| at.duration_since(h.since) >= HOLD_MAX)
    }

    /// The held reply, to go through as it came.
    pub fn release(&mut self) -> Vec<String> {
        self.held.take().map(|h| h.messages).unwrap_or_default()
    }

    /// The owner is being asked about an offer.
    pub fn owner_asked(&mut self) {
        self.asked = true;
    }

    /// The model called a function (`asks_owner`: about what they just said, an
    /// offer when a price was in it): how many held messages are dropped.
    pub fn function_called(&mut self, asks_owner: bool, their_turns: u64) -> usize {
        if !self.words.trim().is_empty() {
            self.take_words();
        }
        self.asked |= asks_owner && names_new_price(&self.answered, &[]);
        self.their_turns = their_turns;
        self.looked = false;
        self.release().len()
    }

    /// The model's turn is over (`heard`: some of it was), or they cut in: how
    /// many held messages are dropped.
    pub fn turn_over(&mut self, heard: bool, their_turns: u64) -> usize {
        if heard && self.looked {
            self.ai_turns += 1;
            // Its words were not read as numbers (written out, in another script).
            self.stated |= self.ai_turns > 1;
        }
        self.looked = false;
        self.their_turns = their_turns;
        self.release().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = "幫我訂 2 盒綜合餅乾禮盒，明天下午 3 點自取。";

    fn stated() -> OfferHold {
        let mut h = OfferHold::new(Some(TASK));
        assert!(!h.first_audio("a", Now { their_turns: 1, ..Default::default() }, Instant::now()), "the opening");
        h.ai_words("想幫忙預訂兩盒綜合餅乾禮盒，明天下午三點自取。", true);
        h.turn_over(true, 1);
        h
    }

    #[test]
    fn a_reply_to_the_first_offer_is_held_until_the_call_or_the_limit() {
        let t0 = Instant::now();
        let mut h = stated();
        h.their_words("總共九百塊喔，我現在幫您登記？");
        assert!(h.first_audio("yes", Now { their_turns: 2, ..Default::default() }, t0));
        h.keep("yes, sir");
        assert!(!h.due(t0 + HOLD_MAX - Duration::from_millis(1)) && h.due(t0 + HOLD_MAX));
        assert_eq!(h.function_called(false, 2), 2, "dropped");
        h.owner_asked();
        assert!(!h.first_audio("I will ask", Now { waiting: true, their_turns: 2, ..Default::default() }, t0), "what it says on the answer");
        h.turn_over(true, 2);
        // No price, or the one already asked about.
        for said in ["那我就直接幫您下訂單囉，好嗎？", "等一下，我一直在忙", "九百塊，三點，兩盒，好不好？"] {
            h.their_words(said);
            assert!(!h.first_audio("not yet", Now { waiting: true, their_turns: 3, ..Default::default() }, t0), "{said}");
            h.turn_over(true, 3);
        }
        h.their_words("加上提袋總共980元");
        assert!(h.first_audio("fine", Now { waiting: true, their_turns: 4, ..Default::default() }, t0), "a new price");
        assert_eq!(h.release(), vec!["fine".to_string()], "no call: as it came");
        h.turn_over(true, 4);
        h.their_words("一共1000元");
        assert!(!h.first_audio("ok", Now { approved: true, their_turns: 5, ..Default::default() }, t0), "the owner said yes");
    }

    /// Sent back to ask the other side, or a detail asked of the owner: no
    /// offer is with them yet, so "that's right" to it is still held.
    #[test]
    fn a_function_call_that_asks_the_owner_nothing_of_an_offer_changes_nothing() {
        let mut h = stated();
        for (said, asks_owner) in [("請問貴姓？", true), ("要現在下單嗎？", false)] {
            h.their_words(said);
            assert!(h.first_audio("x", Now::default(), Instant::now()), "{said}");
            h.function_called(asks_owner, 2);
            h.turn_over(true, 2);
        }
        h.their_words("對，沒錯。");
        assert!(h.first_audio("x", Now::default(), Instant::now()));
    }

    #[test]
    fn what_is_never_held() {
        let t0 = Instant::now();
        let mut h = OfferHold::new(None);
        h.their_words("十點到六點，兩百元");
        assert!(!h.first_audio("a", Now { their_turns: 3, ..Default::default() }, t0), "a call that only asks");
        // Only its name so far: nothing they say is an offer.
        let mut h = OfferHold::new(Some(TASK));
        h.first_audio("a", Now::default(), t0);
        h.ai_words("你好，我是 AI 助理。", true);
        h.turn_over(true, 1);
        h.their_words("喔，好喔，請問要訂什麼呢？");
        assert!(!h.first_audio("b", Now { their_turns: 2, ..Default::default() }, t0));
        let mut h = stated();
        h.their_words("九百塊，掰掰");
        assert!(!h.first_audio("bye", Now { no_reply_to_them: true, their_turns: 2, ..Default::default() }, t0));
        let mut h = stated();
        assert!(!h.first_audio("hello?", Now { their_turns: 1, ..Default::default() }, t0), "nothing of theirs to answer");
    }

    /// Their words come after the reply began: it waits for them, and goes at
    /// once when there is no new price in them.
    #[test]
    fn words_that_come_late_decide_when_they_are_in() {
        let t0 = Instant::now();
        for (said, goes) in [("那我先幫您登記囉？", true), ("那算您850元", false)] {
            let mut h = stated();
            h.their_words("總共900元");
            assert!(h.first_audio("x", Now { their_turns: 2, ..Default::default() }, t0));
            h.function_called(true, 2);
            assert!(h.first_audio("y", Now { waiting: true, their_turns: 3, ..Default::default() }, t0), "not in yet");
            assert_eq!(h.their_words(said), goes, "{said}");
            assert!(h.holding());
        }
        let mut h = stated();
        assert!(h.first_audio("x", Now { their_turns: 2, ..Default::default() }, t0), "before anyone was asked: held whatever they said");
        assert!(!h.their_words("好的"));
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
            h.asked = true;
            for (said, held) in [(first, true), (again, false), (raised, true)] {
                h.their_words(said);
                assert_eq!(h.first_audio("x", Now { waiting: true, ..Default::default() }, Instant::now()), held, "{said}");
                h.release();
                h.turn_over(true, 0);
            }
        }
        assert!(names_new_price("That will be forty-five dollars.", &[]));
    }
}
