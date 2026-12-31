// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

fn asked(numbers: &[i128]) -> Consent {
    let mut c = Consent::default();
    c.terms(1, numbers.to_vec(), vec![numbers.to_vec()], false);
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
    c.terms(1, vec![600_000], vec![vec![600_000]], false);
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
    // Review A19, A20: yes, then the owner types on the call, whatever the words.
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
    c.owner_said();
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
    c.terms(2, vec![18_000], vec![vec![18_000]], true);
    c.offer(2, "1-2", vec![18_000], Verdict::AskOwner);
    c.answer(Some("1-1"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Open, "the yes was to the offer before");
    c.asked(Some("1-2"));
    c.answer(Some("1-2"), Reply::Expired);
    assert_eq!(c.standing(), Standing::Open, "no answer is no yes, however long it takes");
    c.answer(Some("1-2"), Reply::Yes);
    assert_eq!(c.standing(), Standing::Free);
    // After the yes they add a tax: open again, and the old yes does not come back.
    c.terms(3, vec![1_000_000], vec![], true);
    assert_eq!(c.standing(), Standing::Open);
    // The same price said again after the yes changes nothing (review B39).
    let mut c = asked(&[15_000]);
    c.answer(Some("1-1"), Reply::Yes);
    c.terms(4, vec![15_000], vec![vec![15_000]], false);
    assert_eq!(c.standing(), Standing::Free);
}

#[test]
fn money_they_named_has_to_be_in_the_offer() {
    // Review A04: they say 18, the offer and its card say 15, the owner says yes.
    let mut c = Consent::default();
    c.terms(1, vec![18_000], vec![vec![18_000]], false);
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
    c.terms(2, vec![500_000], vec![vec![500_000]], false);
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
fn off_unless_switched_on() {
    assert!(!ENABLED);
}
