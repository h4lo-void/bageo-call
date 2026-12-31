// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

fn asked(numbers: &[i128]) -> Consent {
    let mut c = Consent::default();
    c.terms(1, numbers.to_vec(), vec![numbers.to_vec()], false, false);
    c.offer(1, "1-1", numbers.to_vec(), Verdict::AskOwner);
    c.asked(Some("1-1"));
    c
}

#[test]
fn nothing_named_or_just_as_asked_is_free() {
    let mut c = Consent::default();
    assert_eq!(c.standing(), Standing::Free);
    c.offer(1, "1-1", vec![], Verdict::AsAsked);
    assert_eq!(c.standing(), Standing::Free);
    let mut c = Consent::default();
    c.offer(1, "1-1", vec![15_000], Verdict::Allowed);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn an_offer_waits_for_the_owners_own_yes_to_that_offer() {
    let mut c = Consent::default();
    c.terms(1, vec![600_000], vec![vec![600_000]], false, false);
    assert_eq!(c.standing(), Standing::Open, "named, handed to nobody");
    c.offer(1, "1-1", vec![600_000], Verdict::AskOwner);
    assert_eq!(c.standing(), Standing::Open, "a card that has not reached the owner is no asking");
    c.asked(Some("1-1"));
    assert_eq!(c.standing(), Standing::Asking);
    // The flavour, the name, how they pay: an answer about something else.
    c.answer(None, Reply::Other);
    assert_eq!(c.standing(), Standing::Asking);
    c.answer(Some("1-1"), Reply::Other);
    assert_eq!(c.standing(), Standing::Open);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn a_yes_taken_back_is_no_yes() {
    // Review A18: yes, then no before the AI spoke.
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::Yes);
    c.answer(Some("1-1"), Reply::No);
    assert_eq!(c.standing(), Standing::Refused);
    // Review A19, A20: yes, then the owner types a no on the call.
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
    c.owner_said("不要了");
    assert_eq!(c.standing(), Standing::Open);
    // First no, then yes to the same offer: the last answer stands.
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::No);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn a_yes_is_for_one_offer_only() {
    // An answer to an older card, the card of another offer, and no answer in time.
    let mut c = asked(&[15_000]);
    c.terms(2, vec![18_000], vec![vec![18_000]], true, false);
    c.offer(2, "1-2", vec![18_000], Verdict::AskOwner);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Open, "the yes was to the offer before");
    c.asked(Some("1-2"));
    c.answer(Some("1-2"), Reply::Expired);
    assert_eq!(c.standing(), Standing::Open, "no answer is no yes, however long it takes");
    c.answer(Some("1-2"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
    // After the yes they add a tax: open again, and the old yes does not come back.
    c.terms(3, vec![1_000_000], vec![], true, false);
    assert_eq!(c.standing(), Standing::Open);
    // The same price said again after the yes changes nothing (review B39).
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::Yes);
    c.terms(4, vec![15_000], vec![vec![15_000]], false, false);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn money_they_named_has_to_be_in_the_offer() {
    // Review A04: they say 18, the offer and its card say 15, the owner says yes.
    let mut c = Consent::default();
    c.terms(1, vec![18_000], vec![vec![18_000]], false, false);
    c.offer(1, "1-1", vec![15_000], Verdict::AskOwner);
    c.asked(Some("1-1"));
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Open);
    // Handed over again with their amount, and a yes to that one.
    c.offer(2, "1-2", vec![18_000], Verdict::AskOwner);
    c.asked(Some("1-2"));
    c.answer(Some("1-2"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
    // 600 turned down, 500 offered and agreed: the 600 does not stay open.
    let mut c = asked(&[600_000]);
    c.answer(Some("1-1"), Reply::No);
    assert_eq!(c.standing(), Standing::Refused);
    c.terms(2, vec![500_000], vec![vec![500_000]], false, false);
    c.offer(2, "1-2", vec![500_000], Verdict::AskOwner);
    c.asked(Some("1-2"));
    c.answer(Some("1-2"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn nothing_is_agreed_once_the_call_is_over_or_the_owner_took_it() {
    let mut c = asked(&[15_000]);
    c.note(Event::Ended);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Ended, "an answer after the call cannot have been agreed on it");
    assert!(!c.events().iter().any(|e| matches!(e, Event::Answer { reply: Reply::Yes, .. })));
    let mut c = asked(&[15_000]);
    c.taken_over();
    assert_eq!(c.standing(), Standing::Ended);
    assert!(c.events().contains(&Event::TakenOver), "what the owner agrees to themselves is on record as theirs");
}

#[test]
fn the_number_counts_when_it_went_out_whole() {
    let mut c = Consent::default();
    assert_eq!(c.phone(), Phone::NotGiven);
    c.note(Event::PhoneSaid { whole: false });
    assert_eq!(c.phone(), Phone::Cut);
    assert!(!c.phone().done(), "cut off half way: said again whole");
    c.note(Event::PhoneSaid { whole: true });
    // Said whole and not said back: done, with a note (decided 2026-12-31).
    assert_eq!(c.phone(), Phone::Given);
    assert!(c.phone().done());
    c.note(Event::PhoneBack { same: false });
    assert_eq!(c.phone(), Phone::Differs);
    assert!(!c.phone().done());
    c.note(Event::PhoneSaid { whole: true });
    assert_eq!(c.phone(), Phone::Corrected);
    assert!(c.phone().done());
    c.note(Event::PhoneBack { same: false });
    assert_eq!(c.phone(), Phone::Wrong);
    assert!(!c.phone().done(), "put right once and still another number: not done");
    c.note(Event::PhoneSaid { whole: true });
    assert_eq!(c.phone(), Phone::Wrong);
    let mut c = Consent::default();
    c.note(Event::PhoneSaid { whole: true });
    c.note(Event::PhoneBack { same: true });
    assert_eq!(c.phone(), Phone::Matched);
}

#[test]
fn the_owners_own_words_settle_what_they_name() {
    // Asked with a plain question beside their price: a yes to the amount by name.
    let mut c = Consent::default();
    c.terms(1, vec![800_000], vec![vec![800_000]], false, false);
    c.asked(None);
    assert_eq!(c.standing(), Standing::Asking);
    c.owner_answered(None, None, "Since two days ago. I have my passport. 800 is fine.");
    assert_eq!(c.standing(), Standing::Free);
    // Only the flavour, or another amount: the price is still open.
    for words in ["Chocolate.", "500 at most.", "No."] {
        let mut c = Consent::default();
        c.terms(1, vec![800_000], vec![vec![800_000]], false, false);
        c.asked(None);
        c.owner_answered(None, None, words);
        assert_eq!(c.standing(), Standing::Open, "{words}");
        assert!(c.owner_has_answered());
    }
    // A number of theirs that is no money (two hours at the table): named, and no plain no.
    let mut c = Consent::default();
    c.terms(1, vec![2_000], vec![], false, false);
    c.asked(None);
    c.owner_answered(None, None, "2 hours will do.");
    assert_eq!(c.standing(), Standing::Free);
    // Nothing to name (fish instead of chicken): the question that put it to them.
    let mut c = Consent::default();
    c.terms(1, vec![], vec![], false, true);
    c.asked(None);
    c.owner_answered(None, None, "Fish will do.");
    assert_eq!(c.standing(), Standing::Free);
    // A number in the model's own question (ten minutes early?): a plain yes to it.
    let mut c = Consent::default();
    c.terms(1, vec![10_000], vec![], false, true);
    c.asked(None);
    c.owner_answered(None, None, "Yes.");
    assert_eq!(c.standing(), Standing::Free);
    // The same number in their own words, and a yes to a question about something else.
    let mut c = Consent::default();
    c.terms(1, vec![10_000], vec![], false, false);
    c.asked(None);
    c.owner_answered(None, None, "Yes.");
    assert_eq!(c.standing(), Standing::Open);
    // "How will you pay?": a word that may go with a charge and nothing more. Asked and
    // answered, it is settled.
    let mut c = Consent::default();
    c.soft_terms(1);
    assert_eq!(c.standing(), Standing::Open);
    c.asked(None);
    c.owner_answered(None, None, "By card.");
    assert_eq!(c.standing(), Standing::Free);
    // A price said in words, and a question about the colour: no answer to the price.
    let mut c = Consent::default();
    c.terms(1, vec![], vec![], false, false);
    c.asked(None);
    c.owner_answered(None, None, "Dark brown.");
    assert_eq!(c.standing(), Standing::Open);
    // Typed on the call, before they even offer it.
    let mut c = Consent::default();
    c.owner_said("16:00 is fine too");
    c.terms(1, vec![16_000], vec![], false, false);
    assert_eq!(c.standing(), Standing::Open, "said before they named it: it is looked at as it comes");
    let mut c = Consent::default();
    c.terms(1, vec![16_000], vec![], false, false);
    c.owner_said("16:00 is fine too");
    assert_eq!(c.standing(), Standing::Free);
    // What the owner said is theirs to pass on, their limits too.
    let mut c = asked(&[600_000]);
    c.owner_answered(Some("1-1"), Some(Reply::No), "No. 3 o'clock, 600 at most.");
    assert_eq!(c.standing(), Standing::Refused);
    assert!(c.owner_numbers().contains(&600_000) && c.owner_numbers().contains(&3_000));
}

#[test]
fn off_unless_switched_on() {
    assert!(!ENABLED);
}

/// A question that does not show what they named puts it to nobody; their own words put
/// to the owner by the program do, and the yes pressed under them is one to all they show.
#[test]
fn only_a_question_that_shows_it_asks_about_it() {
    let mut c = Consent::default();
    c.terms(1, vec![600_000], vec![vec![600_000]], false, false);
    c.delivered(Vec::new(), false);
    assert_eq!(c.standing(), Standing::Open);
    assert!(!c.shows_open(&[3_000]) && c.shows_open(&[600_000]));
    c.delivered(vec![600_000], true);
    assert_eq!(c.standing(), Standing::Asking);
    c.theirs_answered(Some(true), "");
    assert_eq!(c.standing(), Standing::Free);
    // The no under them, and words that are neither.
    for (pressed, words) in [(Some(false), ""), (None, "the dog is three")] {
        let mut c = Consent::default();
        c.terms(1, vec![600_000], vec![vec![600_000]], false, false);
        c.delivered(vec![600_000], true);
        c.theirs_answered(pressed, words);
        assert_eq!(c.standing(), Standing::Open, "{words}");
    }
    // The model's own question with the amount in it is one about it, as before.
    let mut c = Consent::default();
    c.terms(1, vec![600_000], vec![vec![600_000]], false, false);
    c.delivered(vec![600_000], false);
    assert_eq!(c.standing(), Standing::Asking);
}

/// The numbers of the owner's words against those of the card and of the errand.
#[test]
fn words_within_the_card() {
    let (card, task, hours) = (vec![600_000, 15_000, 3_000], vec![3_000, 15_000], vec![15_000, 3_000]);
    let prices = vec![vec![600_000]];
    let fits = |words: &str, no: bool| within(words, &card, &task, &prices, &hours, no);
    // After a no: the price and the hour, and nothing else.
    assert!(fits("No. Tomorrow at 3 and 600 at most.", true));
    for words in ["No. 600 is too much.", "No. At 3.", "No. Tomorrow at 3 and 500 at most.", "No. At 4 and 600 at most.", "No.", "At 3 for 600?"] {
        assert!(!fits(words, true), "{words}");
    }
    // The time is one they changed: what was asked for from the start is no part of it.
    assert!(!within("No. Tomorrow at 3 and 600 at most.", &[600_000, 16_000, 4_000], &[], &prices, &[16_000, 4_000], true));
    // With a yes in them (the caller's to tell): the hour or the price said back.
    assert!(within("Yes, 4 is fine. Cancel the other.", &[16_000, 4_000], &[], &[], &[16_000, 4_000], false));
    assert!(!within("Yes, 5 is fine.", &[16_000, 4_000], &[], &[], &[16_000, 4_000], false));
    assert!(!within("Yes, fine.", &[16_000, 4_000], &[], &[], &[16_000, 4_000], false));
}
