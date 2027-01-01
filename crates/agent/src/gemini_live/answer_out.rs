// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner answered is owed to the other side until it was heard whole.
//!
//! On real calls the AI began to pass it on ("Alex would like a queen bed,") and broke off:
//! it called the next question in the middle of the sentence, or the other side or the next
//! answer cut in. Its next words were that it still waited for the answer, then goodbye. A
//! phone number read out by halves was written down by halves. Here is kept what broke off;
//! the session has the AI say it from the start, and no goodbye of the AI's goes before it.

use std::time::Duration;

use tokio::time::Instant;

use crate::errands::told_right::{says_it_waits, tells_all, Fix, Owed};
use crate::said_number::Own;

/// Notes about what is owed, per answer: a model that will not say it is not asked forever.
const NOTES_MAX: u32 = 3;
/// A goodbye of the AI's is put off this often on a call.
const GOODBYES_MAX: u32 = 2;
/// Nobody has said a word since the note went in with their next words: it is asked for now.
const QUIET: Duration = Duration::from_millis(2_500);
/// An answer that comes while the one before is being told waits no longer than this.
pub(super) const HELD_MAX: Duration = Duration::from_secs(8);

/// A reply cut off after this much of it was heard.
const HEARD_ENOUGH: f64 = 0.9;

/// `said` ends where a sentence does.
fn ends_whole(said: &str) -> bool {
    said.trim_end().ends_with(['.', '!', '?', '。', '！', '？', '।', '۔', '؟', '။', '։'])
}

/// What most letters of `text` are written in, Japanese and Chinese as one.
fn writing(text: &str) -> Option<bageo_packs::data::Script> {
    use bageo_packs::data::Script;
    crate::lang_lock::main_script(text).map(|(s, _)| if s == Script::Japanese { Script::Han } else { s })
}

#[derive(Debug, Default)]
pub(super) struct AnswerOut {
    answer: Option<String>,
    /// The reply under way began knowing the answer.
    telling: bool,
    /// It came in after their last words: what the AI says next is about it.
    fresh: bool,
    /// It broke off, or said something else.
    broke_off: bool,
    /// In this very reply: its end settles nothing.
    cut_now: bool,
    /// By a function of its own: what comes after the answer to that is another reply.
    called: bool,
    /// Said to its end before that function was called, and still being heard.
    playing: bool,
    number: bool,
    /// They asked for the number and were answered without it.
    wanted: bool,
    fixes: Vec<String>,
    fix_now: bool,
    /// The number to call back was read out or taken down wrong: what to say. Nobody hangs up
    /// on that.
    wrong: Option<String>,
    /// The note on it went out then, and no reply has begun since; whether it asked for one.
    noted: Option<(Instant, bool)>,
    notes: u32,
    goodbyes: u32,
}

impl AnswerOut {
    /// The owner's `answer` went to the model.
    pub(super) fn given(&mut self, answer: &str) {
        let answer = answer.trim();
        if answer.is_empty() {
            return;
        }
        self.telling = false;
        self.fresh = true;
        match &self.answer {
            Some(a) if a == answer => {}
            Some(a) if self.broke_off => self.answer = Some(format!("{a} / {answer}")),
            _ => (self.answer, self.broke_off, self.notes) = (Some(answer.to_string()), false, 0),
        }
    }

    /// Words of theirs came in.
    pub(super) fn they_spoke(&mut self) {
        self.fresh = false;
    }

    /// The next reply has an answer of the owner's to pass on: one that came in since they
    /// last spoke, or that broke off.
    pub(super) fn answer_next(&self) -> bool {
        self.answer.is_some() && (self.fresh || self.broke_off)
    }

    /// Whether they still want the number to call back
    /// ([`crate::errands::CallHooks::number_wanted`]).
    pub(super) fn wants_number(&mut self, wanted: bool) {
        self.wanted = wanted;
    }

    /// A reply is heard on the line from here on.
    pub(super) fn begun(&mut self) {
        if std::mem::take(&mut self.playing) {
            self.settle();
        }
        self.telling = self.answer.is_some();
        (self.cut_now, self.called) = (false, false);
        if self.noted.take().is_some() {
            // Read before this reply: said once, not with every note.
            self.fixes_told();
        }
    }

    fn fixes_told(&mut self) {
        self.fixes.clear();
        (self.fix_now, self.wrong) = (false, None);
    }

    /// The model called a function in the reply under way, with `heard` said. `played`: none
    /// of that is still to be heard. A sentence said to its end is a reply like any other; in
    /// another writing than the answer's, where its words tell nothing, also while its sound
    /// still plays, unless that is cut off after all ([`Self::cut`]).
    pub(super) fn called(&mut self, heard: &str, played: bool, own: Option<&Own>) {
        let whole = ends_whole(heard);
        if played && whole {
            self.over(heard, own);
        } else if whole && self.elsewhere(heard) && !own.is_some_and(|own| own.broken_off(heard)) {
            self.playing = true;
        } else {
            self.cut(heard, None, own);
        }
        self.called = true;
    }

    /// `said` is in another writing than the answer it passes on.
    fn elsewhere(&self, said: &str) -> bool {
        self.answer.as_deref().is_some_and(|a| matches!((writing(a), writing(said)), (Some(a), Some(b)) if a != b))
    }
    /// Sound after that belongs to a reply of its own.
    pub(super) fn goes_on(&self) -> bool {
        self.called
    }

    /// The reply under way passes the owner's answer on.
    pub(super) fn is_telling(&self) -> bool {
        self.telling
    }

    /// The reply under way stopped, `said` in it; `share`: how much of its sound was heard,
    /// when not all was ([`crate::heard::TurnHeard::share`]).
    pub(super) fn cut(&mut self, said: &str, share: Option<f64>, own: Option<&Own>) {
        let heard = share.map_or(said, |s| crate::heard::heard_part(said, s));
        self.cut_now = true;
        self.playing = false;
        // Nearly all of it was heard, and its words cannot be compared with the answer's.
        let enough = ends_whole(said) && share.is_none_or(|s| s >= HEARD_ENOUGH) && self.elsewhere(said) && !says_it_waits(said);
        self.number |= own.is_some_and(|own| own.broken_off(heard) || (own.reads_right(said) && !own.reads_right(heard)));
        self.broke_off |= self.telling && !enough && !self.answer.as_deref().is_some_and(|a| tells_all(a, heard));
    }

    /// The reply under way is over, `said` in it.
    pub(super) fn over(&mut self, said: &str, own: Option<&Own>) {
        self.playing = false;
        if own.is_some_and(|own| own.reads_right(said)) {
            self.number = false;
        }
        if self.cut_now || !self.telling {
            return;
        }
        self.telling = false;
        let told = self.answer.as_deref().is_some_and(|a| tells_all(a, said));
        // "I am still waiting for the answer" tells nobody anything.
        // In another writing nothing more can be told: it is asked for once.
        if told || !says_it_waits(said) || (self.notes > 0 && self.elsewhere(said)) {
            self.settle();
        } else {
            self.broke_off = true;
        }
    }

    /// They said `theirs`: what they have right already is not said again.
    pub(super) fn they_said(&mut self, theirs: &str, own: Option<&Own>) {
        if (self.number || self.wrong.is_some()) && own.is_some_and(|own| own.reads_right(theirs)) {
            (self.number, self.wrong) = (false, None);
        }
        if self.broke_off && self.answer.as_deref().is_some_and(|a| tells_all(a, theirs)) {
            self.settle();
        }
    }

    fn settle(&mut self) {
        (self.answer, self.broke_off, self.notes) = (None, false, 0);
    }

    pub(super) fn fix(&mut self, fix: Fix) {
        self.fix_now |= fix.at_once;
        self.fixes.push(fix.note);
    }

    /// The number to call back was read out or taken down wrong.
    pub(super) fn number_wrong(&mut self, note: String) {
        self.wrong = Some(note);
    }

    pub(super) fn number_is_wrong(&self) -> bool {
        self.wrong.is_some()
    }

    /// Something is said before the line closes on a goodbye; `theirs`: they said it, and
    /// only a wrong number keeps them.
    pub(super) fn before_goodbye(&self, theirs: bool) -> bool {
        self.owes() && (self.wrong.is_some() || (!theirs && self.goodbyes < GOODBYES_MAX))
    }

    /// Something is still to be said.
    pub(super) fn owes(&self) -> bool {
        self.notes < NOTES_MAX && (self.broke_off || self.number || self.wanted || self.wrong.is_some() || !self.fixes.is_empty())
    }

    /// The note for it at `now`: whether it asks for a turn at once. None: nothing, or it is
    /// out already. `quiet`: nobody is talking; `goodbye`: the AI is saying goodbye.
    pub(super) fn due(&self, quiet: bool, goodbye: bool, now: Instant) -> Option<bool> {
        if !self.owes() {
            return None;
        }
        if goodbye {
            return (quiet && self.goodbyes < GOODBYES_MAX).then_some(true);
        }
        match self.noted {
            // Once nobody talks, not with their next words.
            None if self.wrong.is_some() => quiet.then_some(true),
            None => Some(quiet && self.fix_now),
            Some((at, false)) => (quiet && now.duration_since(at) >= QUIET).then_some(true),
            Some((_, true)) => None,
        }
    }

    /// What to say, `number` being the one to call back.
    pub(super) fn owed(&self, number: Option<String>) -> Owed {
        Owed { answer: self.answer.clone().filter(|_| self.broke_off), number: number.filter(|_| self.number || self.wanted), not_given: !self.number, fixes: self.fixes.iter().chain(&self.wrong).cloned().collect() }
    }

    /// The model was told.
    pub(super) fn told(&mut self, at_once: bool, goodbye: bool, now: Instant) {
        self.noted = Some((now, at_once));
        self.notes += 1;
        self.goodbyes += u32::from(goodbye);
        if at_once {
            self.fixes_told();
        }
    }

    /// A correction was asked for and has not begun: a voicemail is not hung up on it.
    pub(super) fn correcting(&self, now: Instant) -> bool {
        (self.fix_now && self.owes()) || self.noted.is_some_and(|(at, at_once)| at_once && now.duration_since(at) < Duration::from_secs(4))
    }

    /// A new connection: the reply under way is gone, what is owed stays.
    pub(super) fn reconnected(&mut self) {
        self.broke_off |= self.telling;
        (self.telling, self.noted) = (false, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Queen bed. Card on arrival. No breakfast";

    #[test]
    fn told_right_a_broken_off_answer_is_owed_until_it_was_told() {
        let now = Instant::now();
        let mut a = AnswerOut::default();
        a.given(ANSWER);
        assert_eq!(a.due(true, false, now), None, "given, nothing broke off");
        a.begun();
        a.cut("Alex would like a queen bed,", None, None);
        a.over("Alex would like a queen bed,", None);
        assert_eq!(a.due(false, false, now), Some(false), "read with their next words");
        assert_eq!(a.owed(None).answer.as_deref(), Some(ANSWER));
        a.told(false, false, now);
        assert_eq!(a.due(true, false, now), None);
        assert_eq!(a.due(true, false, now + QUIET), Some(true), "nobody talks");
        // The same answer again (the owner was asked for the rest) changes nothing.
        a.given(ANSWER);
        a.begun();
        a.over("It is not decided yet, I am still waiting for Alex's answer.", None);
        assert_eq!(a.due(true, true, now), Some(true), "no goodbye before it");
        a.told(true, true, now);
        a.begun();
        a.over("A queen bed, card on arrival, and no breakfast, please.", None);
        assert_eq!(a.due(true, true, now), None);
    }

    #[test]
    fn told_right_an_answer_told_or_said_back_is_not_owed() {
        let now = Instant::now();
        let mut a = AnswerOut::default();
        a.given(ANSWER);
        a.begun();
        a.over("La chambre avec un grand lit, sans petit-déjeuner.", None);
        assert!(!a.owes(), "a whole reply in another language stands");
        a.given(ANSWER);
        a.begun();
        a.cut("A queen", None, None);
        a.they_said("Queen bed, card on arrival, no breakfast, got it.", None);
        assert_eq!(a.due(true, true, now), None);
        // A reply that began before the answer was in tells nothing of it.
        a.begun();
        a.given(ANSWER);
        a.cut("I am checking on", None, None);
        assert!(!a.owes());
    }

    /// The owner typed in another writing than the call is in: said to its end, the answer is
    /// told, and what was cut off is asked for once.
    #[test]
    fn told_right_an_answer_in_another_writing_is_not_said_twice() {
        let now = Instant::now();
        for (answer, said, half, waits) in [
            ("小型犬", "It's a small dog.", "It's a", "A small dog, and I'm asking about the weight."),
            ("small dog", "Это маленькая собака.", "Это", "Маленькая собака, а про вес я сейчас уточняю."),
            ("작은 개", "Es un perro pequeño.", "Es un", "Un perro pequeño, y estoy consultando el peso."),
            ("собака маленькая", "是小型犬。", "是小", "是小型犬，體重我正在詢問。"),
        ] {
            let given = || {
                let mut a = AnswerOut::default();
                a.given(answer);
                a.begun();
                a
            };
            let mut a = given();
            a.called(said, false, None);
            assert!(!a.owes(), "{said}: its sound still plays");
            a.begun();
            a.over(waits, None);
            assert!(!a.owes(), "{said}: told");
            let mut a = given();
            a.cut(said, Some(0.95), None);
            assert!(!a.owes(), "{said}: they cut in at its very end");
            let mut a = given();
            a.called(said, false, None);
            a.cut(said, Some(0.3), None);
            assert!(a.owes(), "{said}: cut off by the function after all");
            let mut a = given();
            a.cut(half, None, None);
            assert_eq!(a.due(false, false, now), Some(false), "{half}");
            a.told(false, false, now);
            a.begun();
            a.over(waits, None);
            assert!(!a.owes(), "{waits}: asked for once");
        }
    }

    /// They asked for the number and heard nothing of it: owed until they have.
    #[test]
    fn told_right_a_number_they_asked_for_is_owed_until_it_is_given() {
        let now = Instant::now();
        let mut a = AnswerOut::default();
        a.wants_number(true);
        assert_eq!(a.due(true, true, now), Some(true), "no goodbye before it");
        let owed = a.owed(Some("0912345678".into()));
        assert!(owed.text(true).contains("you have not given it") && owed.text(true).contains("0912345678"));
        a.told(true, true, now);
        a.begun();
        a.wants_number(false);
        assert_eq!(a.due(true, true, now), None);
    }

    /// What the owner answered is what the AI says next, until they have said something else.
    #[test]
    fn told_right_an_answer_is_next_until_they_speak_or_it_was_told() {
        let mut a = AnswerOut::default();
        assert!(!a.answer_next());
        a.given(ANSWER);
        assert!(a.answer_next());
        a.they_spoke();
        assert!(!a.answer_next(), "the reply answers them as well");
        a.begun();
        a.cut("Alex would like", None, None);
        assert!(a.answer_next(), "it broke off");
        a.begun();
        a.over("A queen bed, card on arrival, and no breakfast, please.", None);
        assert!(!a.answer_next(), "told");
    }

    #[test]
    fn told_right_a_number_that_broke_off_is_said_from_the_start() {
        for (number, region, heard, whole) in [
            ("09012345678", "jp", "這筆預約請登記山田太郎，電話是零九零一、二三四、", "電話是零九零一二三四五六七八。"),
            ("11912345678", "br", "O callback é 11 912", "O número é 11 91234 5678."),
            ("2025550123", "us", "It is two oh two, five five", "It is 202 555 0123."),
            ("612345678", "es", "Es el seis uno dos tres", "Es el 612 345 678."),
            ("0612345678", "fr", "C'est le 06 12 34", "C'est le 06 12 34 56 78."),
            ("9161234567", "ru", "Номер девять один шесть один", "Номер 916 123 45 67."),
        ] {
            let own = Own::of(number, Some(region)).unwrap();
            let mut a = AnswerOut::default();
            a.begun();
            a.cut(heard, None, Some(&own));
            assert_eq!(a.due(false, false, Instant::now()), Some(false), "{heard}");
            assert_eq!(a.owed(Some(number.into())).number.as_deref(), Some(number));
            a.begun();
            a.over(whole, Some(&own));
            assert!(!a.owes(), "{whole}");
            a.begun();
            a.cut(whole, None, Some(&own));
            assert!(!a.owes(), "cut after the number: {whole}");
            a.cut("We will be 12 people", None, Some(&own));
            assert!(!a.owes(), "no phone number");
            // rush-pt-01: written whole, and dropped after "O número é".
            a.cut(whole, Some(0.4), Some(&own));
            assert!(a.owes(), "not heard whole: {whole}");
        }
    }
}
