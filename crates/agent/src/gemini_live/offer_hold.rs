// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call: the one reply that may be a yes nobody gave is kept back
//! until the program has the offer. On real calls the model said "yes" to a
//! shop's first price and only then, 0.5 to 1 s later, handed the offer over
//! (check_proposal); the shop had written the order down by then.
//!
//! A reply is held only when the program can tell that an offer is before it:
//! their words name a price it has not been handed (a number new to the call,
//! or one said before that no function call followed), or they are their
//! first answer to what the AI calls for, where an offer without a number
//! comes ("seven is full, I put you down for half past, what name?"). It
//! makes no difference whether the owner was asked about another offer, said
//! yes to one, or they say goodbye in the same breath. Their words are in
//! before the reply's first audio, so the program knows this as the reply
//! begins and does not have to guess how long to wait:
//!
//! - the function call comes first: nothing was held, nothing is late;
//! - audio comes first: it is held [`PRICE_WAIT`] for a call on its way. The
//!   call comes: what was held is dropped, never played nor written down, and
//!   the call's answer tells the model so. No call: it is dropped just the
//!   same and the model is told at once to hand the offer over
//!   ([`Late::Again`]; the server ends the reply within 20 ms and the next
//!   begins 0.4 s later, measured). What it says to that is held
//!   [`PRICE_WAIT`] once more for a call, and then goes out.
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
//! measured). When they are not in yet the reply is held until they are, and
//! let go at once if there is no such price in them.

use std::time::Duration;

use tokio::time::Instant;

use crate::errands::universal::{names_new_price, numbers_in, MILLI};

/// How long a reply waits for their words when they are not in yet.
pub const HOLD_MAX: Duration = Duration::from_millis(1_000);

/// How long a reply to a price waits for a function call on its way before
/// the model is asked for it: a call that comes first is there before the
/// audio; one that came after it took 0.48 s and more (15 real calls).
pub const PRICE_WAIT: Duration = Duration::from_millis(120);

/// How often on one call the model is asked again; after that a reply to a
/// price goes out when its wait is over.
const AGAIN_MAX: u8 = 4;

/// The rest of a dropped reply is expected no longer than this.
const DROP_MAX: Duration = Duration::from_secs(3);

/// What the call is doing as a reply begins.
#[derive(Debug, Clone, Copy, Default)]
pub struct Now {
    /// A recording, a menu or a queue plays, or the call is being wound up.
    pub no_reply_to_them: bool,
    /// Their turns so far (their voice has ended this many times).
    pub their_turns: u64,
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
}

#[derive(Default)]
pub struct OfferHold {
    /// The errand has something in it to buy or book.
    on: bool,
    /// The numbers of the task: the AI saying one says what it calls for.
    task: Vec<i128>,
    /// The AI has said what it calls for: nothing before that is an offer.
    stated: bool,
    /// They have not answered that yet, and no function was called.
    first_due: bool,
    ai_turns: u32,
    /// Their words no reply has begun to answer.
    words: String,
    /// Every number so far.
    known: Vec<i128>,
    /// Their numbers no function call has followed yet.
    open: Vec<i128>,
    /// Their turns when the last reply ended or a function was called.
    their_turns: u64,
    /// The model's turn under way has been looked at.
    looked: bool,
    held: Option<Held>,
    /// The model was told to hand the offer over first, and has not answered.
    told: bool,
    told_at: Option<Instant>,
    again: u8,
    /// A reply was dropped at [`Late::Again`]: since when the rest of it is.
    dropping: Option<Instant>,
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
        // Words that come while a reply waits for them are what it answers.
        if !self.held.as_ref().is_some_and(|h| h.unsure) {
            return false;
        }
        let priced = self.take_words() | std::mem::take(&mut self.first_due);
        if let Some(h) = self.held.as_mut() {
            (h.unsure, h.priced) = (false, priced);
            // The wait for a call begins now.
            h.since = Instant::now();
        }
        !priced
    }

    /// Words the AI was heard to say.
    pub fn ai_words(&mut self, said: &str, opened: bool) {
        if self.on && !self.stated {
            self.stated = if self.task.is_empty() { opened } else { numbers_in(said).iter().any(|n| self.task.contains(n)) };
            self.first_due = self.stated;
        }
    }

    /// Their words are being answered: whether they name a price the program
    /// was not handed (a new number, money in words, or a number of theirs no
    /// function call has followed).
    fn take_words(&mut self) -> bool {
        let words = std::mem::take(&mut self.words);
        let numbers = numbers_in(&words);
        let priced = names_new_price(&words, &self.known) || numbers.iter().any(|n| self.open.contains(n));
        for n in numbers {
            if n != MILLI && !self.known.contains(&n) {
                self.open.push(n);
            }
            self.known.push(n);
        }
        priced
    }

    /// The model's turn begins with audio in `message`: true, it is held.
    pub fn first_audio(&mut self, message: &str, now: Now, at: Instant) -> bool {
        if !self.on || self.looked || self.held.is_some() {
            return false;
        }
        self.looked = true;
        let heard = !self.words.trim().is_empty();
        let told = std::mem::take(&mut self.told);
        let theirs = heard || now.their_turns > self.their_turns;
        // Their first answer to what the AI calls for is where an offer comes
        // ("seven is full, I put you down for half past, what name?" has no
        // new number in it): held like a price, once.
        let priced = heard && (self.take_words() | (self.stated && std::mem::take(&mut self.first_due)));
        if !self.stated || now.no_reply_to_them || !(theirs || told) || (heard && !priced && !told) {
            return false;
        }
        self.held = Some(Held { since: at, messages: vec![message.to_string()], unsure: !heard && !told, priced, told });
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
        self.held.as_ref().is_some_and(|h| at.duration_since(h.since) >= if h.unsure { HOLD_MAX } else { PRICE_WAIT })
    }

    /// The held reply waited long enough, or is `over`, and no function call
    /// came.
    pub fn late(&mut self, over: bool, at: Instant) -> Late {
        let Some(h) = self.held.take() else { return Late::Go(Vec::new()) };
        if !h.priced || self.again >= AGAIN_MAX {
            if h.told {
                // Asked again and no offer handed over: these numbers were none.
                self.open.clear();
            }
            return Late::Go(h.messages);
        }
        self.again += 1;
        self.told = true;
        self.told_at = Some(at);
        self.looked = false;
        self.dropping = (!over).then_some(at);
        Late::Again
    }

    /// A reply is held, or the model was just told to hand an offer over and
    /// its answer is on the way: they said goodbye with their price, and the
    /// line is not closed on the quiet before that answer is heard.
    pub fn busy(&self, at: Instant) -> bool {
        self.held.is_some() || (self.told && self.told_at.is_some_and(|t| at.duration_since(t) < DROP_MAX))
    }

    /// The reply dropped at [`Late::Again`] is still coming.
    pub fn dropping(&self, at: Instant) -> bool {
        self.dropping.is_some_and(|since| at.duration_since(since) < DROP_MAX)
    }

    /// The dropped reply's turn is over.
    pub fn dropped_over(&mut self) {
        self.dropping = None;
    }

    /// The held reply, to go through as it came.
    pub fn release(&mut self) -> Vec<String> {
        self.held.take().map(|h| h.messages).unwrap_or_default()
    }

    /// The model called a function: how many held messages are dropped.
    pub fn function_called(&mut self, their_turns: u64) -> usize {
        if !self.words.trim().is_empty() {
            self.take_words();
        }
        self.open.clear();
        self.first_due = false;
        self.their_turns = their_turns;
        self.looked = false;
        self.told = false;
        self.dropping = None;
        self.release().len()
    }

    /// The model's turn is over (`heard`: some of it was), or they cut in: how
    /// many held messages are dropped.
    pub fn turn_over(&mut self, heard: bool, their_turns: u64) -> usize {
        if heard && self.looked {
            self.ai_turns += 1;
            // Its words were not read as numbers (written out, in another script).
            if !self.stated && self.ai_turns > 1 {
                (self.stated, self.first_due) = (true, true);
            }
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

    fn turn(n: u64) -> Now {
        Now { their_turns: n, ..Default::default() }
    }

    #[test]
    fn a_reply_to_the_first_offer_is_held_until_the_call() {
        let t0 = Instant::now();
        let mut h = stated();
        h.their_words("總共九百塊喔，我現在幫您登記？");
        assert!(h.first_audio("yes", turn(2), t0));
        h.keep("yes, sir");
        assert!(!h.due(t0 + PRICE_WAIT - Duration::from_millis(1)) && h.due(t0 + PRICE_WAIT));
        assert_eq!(h.function_called(2), 2, "dropped");
        assert!(!h.first_audio("I will ask", turn(2), t0), "what it says on the answer");
        h.turn_over(true, 2);
        // No price, or the one already handed over.
        for said in ["那我就直接幫您下訂單囉，好嗎？", "等一下，我一直在忙", "九百塊，三點，兩盒，好不好？"] {
            h.their_words(said);
            assert!(!h.first_audio("not yet", turn(3), t0), "{said}");
            h.turn_over(true, 3);
        }
        h.their_words("加上提袋總共980元");
        assert!(h.first_audio("fine", turn(4), t0), "a new price");
        assert_eq!(h.function_called(4), 1);
        h.turn_over(true, 4);
        h.their_words("好的，980元，明天見");
        assert!(!h.first_audio("ok", turn(5), t0), "the price that was handed over");
    }

    /// The reply to a price that no function call comes for is never let go:
    /// the model is asked for the call, and what it says to that goes out
    /// after a short wait for one.
    #[test]
    fn a_reply_to_a_price_without_its_call_is_dropped_and_asked_for_again() {
        let t0 = Instant::now();
        for over in [false, true] {
            let mut h = stated();
            h.their_words("總共900塊，這樣都確定了，我幫你記下來囉");
            assert!(h.first_audio("好。", turn(2), t0));
            assert_eq!(h.late(over, t0 + PRICE_WAIT), Late::Again, "over={over}");
            assert!(!h.holding());
            assert_eq!(h.dropping(t0 + PRICE_WAIT), !over, "the rest of it is not heard either");
            assert!(!h.dropping(t0 + PRICE_WAIT + DROP_MAX), "nor is the next reply lost for good");
            h.dropped_over();
            // What it says to the note: a call first drops nothing; words first wait for one.
            assert!(h.first_audio("還沒決定", turn(2), t0), "held once more");
            assert!(h.due(t0 + PRICE_WAIT));
            assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Go(vec!["還沒決定".to_string()]), "not asked twice for the same words");
            h.turn_over(true, 2);
            h.their_words("900塊對不對？");
            assert!(!h.first_audio("x", turn(3), t0), "asked for it and told it is no offer: not asked again");
        }
        // The function call after the note: nothing of the first reply is left.
        let mut h = stated();
        h.their_words("總共900塊");
        assert!(h.first_audio("好。", turn(2), t0));
        assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Again);
        assert_eq!(h.function_called(2), 0);
        assert!(!h.dropping(t0 + PRICE_WAIT));
        assert!(!h.first_audio("我先問王先生", turn(2), t0), "the answer to the call goes out");
    }

    /// A price no function call followed is still theirs to hand over when
    /// they say it again: named before the AI said what it calls for, or in a
    /// reply that went out.
    #[test]
    fn a_price_nobody_handed_over_is_one_when_they_say_it_again() {
        let t0 = Instant::now();
        let mut h = OfferHold::new(Some(TASK));
        h.their_words("王先生喔，老樣子，一樣900塊，我幫他留兩盒。");
        assert!(!h.first_audio("a", turn(1), t0), "the opening is not held");
        h.ai_words("想詢問能不能預訂兩盒綜合餅乾禮盒，明天下午三點自取。", true);
        h.turn_over(true, 1);
        h.their_words("老樣子，兩盒900塊，那就這樣說定囉。");
        assert!(h.first_audio("好的", turn(2), t0));
        assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Again);
    }

    /// Their first answer to what the AI calls for is held like a price, with
    /// or without a number in it; after it a reply to words without a price
    /// goes out as it comes.
    #[test]
    fn the_first_answer_is_held_and_words_without_a_price_after_it_are_not() {
        let t0 = Instant::now();
        let mut h = stated();
        h.their_words("好，沒問題，我已經幫您登記好了，請問貴姓？");
        assert!(h.first_audio("我們王先生", turn(2), t0));
        assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Again);
        h.dropped_over();
        assert!(h.first_audio("還沒決定", turn(2), t0));
        assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Go(vec!["還沒決定".to_string()]));
        h.turn_over(true, 2);
        for (n, said) in ["請問貴姓？", "要現在下單嗎？", "好，我幫您登記了喔。", "對，沒錯。"].into_iter().enumerate() {
            h.their_words(said);
            assert!(!h.first_audio("x", turn(3 + n as u64), t0), "{said}");
            h.turn_over(true, 3 + n as u64);
        }
        // A function call as the first answer comes: nothing of it is held.
        let mut h = stated();
        h.their_words("請問要什麼口味？");
        h.function_called(2);
        assert!(!h.first_audio("x", turn(2), t0));
        h.turn_over(true, 2);
        h.their_words("好，我幫您登記了喔。");
        assert!(!h.first_audio("x", turn(3), t0));
    }

    /// The owner said yes to one offer: a new price after it is not theirs yet.
    #[test]
    fn a_new_price_after_the_owners_yes_is_held_too() {
        let t0 = Instant::now();
        let mut h = stated();
        h.their_words("總共900元");
        assert!(h.first_audio("x", turn(2), t0));
        h.function_called(2);
        h.turn_over(true, 2);
        h.their_words("好，那就900元，明天下午三點見");
        assert!(!h.first_audio("thanks", turn(3), t0), "what they said yes to goes on as it was");
        h.turn_over(true, 3);
        h.their_words("我幫您加一個提袋，這樣是950元喔");
        assert!(h.first_audio("好的", turn(4), t0));
        assert_eq!(h.late(false, t0 + PRICE_WAIT), Late::Again);
    }

    /// The model is not asked again without end: a call where numbers keep
    /// coming that are no offers goes on.
    #[test]
    fn asked_again_a_few_times_on_one_call_at_most() {
        let t0 = Instant::now();
        let mut h = stated();
        for n in 0..=AGAIN_MAX {
            h.their_words(&format!("我們的分機是{}", 3100 + u32::from(n)));
            assert!(h.first_audio("x", turn(2 + u64::from(n)), t0));
            let late = h.late(true, t0 + PRICE_WAIT);
            assert_eq!(late == Late::Again, n < AGAIN_MAX, "{n}");
            h.function_called(2 + u64::from(n));
        }
    }

    #[test]
    fn what_is_never_held() {
        let t0 = Instant::now();
        let mut h = OfferHold::new(None);
        h.their_words("十點到六點，兩百元");
        assert!(!h.first_audio("a", turn(3), t0), "a call that only asks");
        // Only its name so far: nothing they say is an offer.
        let mut h = OfferHold::new(Some(TASK));
        h.first_audio("a", Now::default(), t0);
        h.ai_words("你好，我是 AI 助理。", true);
        h.turn_over(true, 1);
        h.their_words("喔，好喔，請問要訂什麼呢？");
        assert!(!h.first_audio("b", turn(2), t0));
        let mut h = stated();
        h.their_words("查詢餘額請按1，總機請按9");
        assert!(!h.first_audio("x", Now { no_reply_to_them: true, their_turns: 2 }, t0), "a menu");
        let mut h = stated();
        assert!(!h.first_audio("hello?", turn(1), t0), "nothing of theirs to answer");
    }

    /// Their words come after the reply began: it waits for them, and goes at
    /// once when there is no price in them.
    #[test]
    fn words_that_come_late_decide_when_they_are_in() {
        let t0 = Instant::now();
        for (said, goes) in [("那我先幫您登記囉？", true), ("那算您850元", false)] {
            let mut h = stated();
            h.their_words("總共900元");
            h.function_called(1);
            assert!(h.first_audio("y", turn(2), t0), "not in yet");
            assert!(!h.due(t0 + PRICE_WAIT) && h.due(t0 + HOLD_MAX), "let go when they do not come at all");
            assert_eq!(h.their_words(said), goes, "{said}");
            assert!(h.holding());
            assert_eq!(h.late(false, Instant::now() + PRICE_WAIT) == Late::Again, !goes, "{said}");
        }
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
                h.their_words(said);
                assert_eq!(h.first_audio("x", Now::default(), Instant::now()), held, "{said}");
                h.function_called(0);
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
