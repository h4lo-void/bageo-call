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

/// The floor on for the test on this thread, and off again after it.
struct On;

impl On {
    fn new() -> Self {
        ON_HERE.with(|on| on.set(true));
        On
    }
}

impl Drop for On {
    fn drop(&mut self) {
        ON_HERE.with(|on| on.set(false));
    }
}

/// They named `theirs` with no word for money, a question showed it to the owner, and the
/// owner answered `words`.
fn answered(theirs: &[i128], words: &str) -> Consent {
    let mut c = Consent::default();
    c.terms(1, theirs.to_vec(), vec![], false, false);
    c.note(Event::Asked { offer: None, shows: theirs.to_vec(), theirs: false });
    c.owner_answered(None, None, words);
    c
}

/// "Five boxes, 520": no word says that 520 is money. The owner naming it is a yes to it
/// only where their words are one, or keep it as the most to pay; "520 is too much" is none,
/// nor is an answer about something else. An hour or a number of people named is theirs as
/// before. The nine languages Bageo is in, Arabic, Punjabi, Taiwanese, Cantonese, and
/// others it calls in.
#[test]
fn a_number_that_may_be_money_is_agreed_only_by_a_yes_or_a_limit() {
    let _on = On::new();
    const N: i128 = 520_000;
    let mut wrong = Vec::new();
    // Too much: no yes. The number is still theirs to pass on, and the result has no yes either.
    for words in [
        "520 太貴", "520 有點多，便宜點", "520太贵了", "520 is too much", "520 is a bit steep", "520は高いです", "520은 비싸요", "520 es muy caro", "520 c'est trop cher", "520 ist zu teuer", "520 é caro demais", "520 غالي", "520 ਮਹਿੰਗਾ ਹੈ", "五百二十傷貴", "五百二十太貴喇",
        "520 дорого", "520 pahalı", "520 đắt quá", "520 महंगा है", "520 mahal", "520 ni ghali", "520 แพงไป",
        // No list has a word of it: named, and no yes that is known.
        "520 gehiegi da", "520 hm", "520？", "520?",
    ] {
        let c = answered(&[N], words);
        if c.standing() != Standing::Open || c.left_open() != Some((vec![N], false)) || !c.owner_numbers().contains(&N) || c.leave() != Leave::Open || c.yes_amounts().contains(&N) {
            wrong.push(format!("too much: {words}: {:?} {:?} {:?}", c.standing(), c.left_open(), c.leave()));
        }
    }
    // The most to pay, and it is what they named: agreed.
    for words in [
        "最多 520", "換魚排，超過 520 就不要", "超過五百二十元就不要", "不超过520", "520 at most", "Not if it is over 520", "520まで", "520を超えるならいりません", "최대 520", "520 넘으면 안 해요", "como máximo 520", "520 au maximum", "höchstens 520", "no máximo 520", "520 على الأكثر", "ਵੱਧ ਤੋਂ ਵੱਧ 520",
        "上濟五百二十", "最多五百二十蚊", "超過五百二十就唔要", "не больше 520", "en fazla 520", "tối đa 520", "ज़्यादा से ज़्यादा 520", "paling banyak 520", "isizidi 520", "ไม่เกิน 520",
    ] {
        let c = answered(&[N], words);
        if c.standing() != Standing::Free || c.leave() != Leave::Yes {
            wrong.push(format!("the most to pay: {words}: {:?} {:?}", c.standing(), c.leave()));
        }
    }
    // A yes to it in words, or the number and nothing else beside a yes.
    for words in [
        "520 可以", "好，520", "520可以", "520 is fine", "OK, 520.", "520で大丈夫です", "520 괜찮아요", "520 está bien", "520 d'accord", "520 passt", "520 tudo bem", "تمام، 520", "ਠੀਕ ਹੈ, 520", "會使，五百二十", "五百二十得", "Да, 520", "Tamam, 520", "Được, 520", "ठीक है, 520", "Boleh, 520", "Sawa, 520", "ได้, 520", "520 ondo",
    ] {
        let c = answered(&[N], words);
        if c.standing() != Standing::Free || c.leave() != Leave::Yes {
            wrong.push(format!("a yes: {words}: {:?} {:?}", c.standing(), c.leave()));
        }
    }
    // A yes no list has, written after the number with no stop between: not known for one,
    // and they are asked once more.
    for words in ["五百二十會使", "520 zzz"] {
        let c = answered(&[N], words);
        if c.standing() != Standing::Open || c.left_open() != Some((vec![N], false)) {
            wrong.push(format!("not known for a yes: {words}: {:?}", c.standing()));
        }
    }
    // Only something else: the price has no answer, and the program is to ask about it.
    for words in ["可以換魚排", "可以换鱼排", "Fish instead is fine", "魚フライで大丈夫です", "생선가스로 괜찮아요", "Pescado frito está bien", "Le poisson, d'accord", "Backfisch passt", "Peixe frito, tudo bem", "السمك تمام", "ਮੱਛੀ ਠੀਕ ਹੈ", "換魚排會使", "換魚排得", "Рыба нормально", "Balık olur", "Đổi cá được", "मछली ठीक है", "Ikan boleh", "Samaki sawa", "เปลี่ยนเป็นปลาได้"] {
        let c = answered(&[N], words);
        if c.standing() != Standing::Open || c.left_open() != Some((vec![N], true)) || c.leave() != Leave::Open {
            wrong.push(format!("something else: {words}: {:?} {:?} {:?}", c.standing(), c.left_open(), c.leave()));
        }
    }
    // An hour, a length of time, a number of people: named and no no, as before.
    for (n, words) in [
        (2, "兩點可以"), (2, "兩個鐘夠"), (4, "四個人"), (2, "两点可以"), (4, "四个人"), (2, "2 o'clock is fine"), (2, "2 hours will do."), (4, "4 people"), (2, "2時で大丈夫です"), (4, "4人です"), (2, "2시 괜찮아요"), (4, "4명이에요"), (2, "A las 2 está bien"), (4, "Somos 4"), (14, "14 h d'accord"), (4, "4 personnes"),
        (14, "14 Uhr passt"), (4, "4 Personen"), (2, "Às 2 tudo bem"), (4, "4 pessoas"), (2, "الساعة 2 تمام"), (4, "4 أشخاص"), (2, "2 ਵਜੇ ਠੀਕ ਹੈ"), (4, "4 ਲੋਕ"), (2, "兩點會使"), (4, "四个人"), (2, "В 2 нормально"), (4, "4 человека"), (2, "2 olur"), (4, "4 kişi"), (2, "2 giờ được"), (4, "4 người"),
        (2, "2 बजे ठीक है"), (4, "4 लोग"), (2, "Jam 2 boleh"), (4, "4 orang"), (2, "Saa 2 sawa"), (4, "Watu 4"), (2, "2 โมงได้"), (4, "4 คน"), (2, "2 ondo"), (4, "4 lagun"),
    ] {
        let c = answered(&[n * 1_000], words);
        if c.standing() != Standing::Free {
            wrong.push(format!("an hour or a count: {words}: {:?}", c.standing()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A yes to the hour is none to the price said beside it; each has its own, in one answer
/// or in two. A no after them is a no.
#[test]
fn a_yes_to_the_hour_is_none_to_the_price_beside_it() {
    let _on = On::new();
    let theirs = [3_000, 520_000];
    let mut c = answered(&theirs, "3 o'clock is fine");
    assert_eq!(c.standing(), Standing::Open);
    assert_eq!(c.left_open(), Some((theirs.to_vec(), false)));
    c.owner_said("520 is fine");
    assert_eq!(c.standing(), Standing::Free);
    assert_eq!(answered(&theirs, "3 o'clock, 520 at most").standing(), Standing::Free);
    let c = answered(&theirs, "No.");
    assert_eq!((c.standing(), c.left_open()), (Standing::Open, None));
    // Typed on the call: the same reading.
    let mut c = Consent::default();
    c.terms(1, vec![520_000], vec![], false, false);
    c.owner_said("520 太貴");
    assert_eq!(c.standing(), Standing::Open);
    c.owner_said("最多 520");
    assert_eq!(c.standing(), Standing::Free);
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

/// cross-en-02 (v27p): the program's card with their words went out as q2, the model's own
/// question took its place a second later, and the owner pressed the yes of q2 and answered
/// the other. The answer to the other question is on record between the card and its yes,
/// whichever came first: the yes pressed on the card counts all the same, and so does its
/// no. What they have named or offered since the card went out is not on it.
#[test]
fn a_yes_pressed_on_a_card_that_gave_way_counts_whatever_else_was_answered() {
    let card = || {
        let mut c = Consent::default();
        c.terms(2, vec![500_000], vec![vec![500_000]], false, false);
        c.card_sent("q2");
        c.delivered(vec![500_000, 10_000], true);
        // The model's question in its place.
        c.delivered(vec![10_000], false);
        c
    };
    // The card's yes first, then the answer to the other question; and the other way round.
    let mut c = card();
    assert_eq!(c.replaced_answered("q2", true, Some(true), "Accept: 500"), Some(true));
    c.owner_answered(None, None, "It started two days ago.");
    assert_eq!((c.standing(), c.leave()), (Standing::Free, Leave::Yes));
    let mut c = card();
    c.owner_answered(None, None, "It started two days ago.");
    assert_eq!(c.standing(), Standing::Open);
    assert_eq!(c.replaced_answered("q2", true, Some(true), "Accept: 500"), Some(true));
    assert_eq!((c.standing(), c.leave()), (Standing::Free, Leave::Yes));
    // The no of the card counts as well, in either order.
    for first in [true, false] {
        let mut c = card();
        if !first {
            c.owner_answered(None, None, "It started two days ago.");
        }
        assert_eq!(c.replaced_answered("q2", true, Some(false), "Decline: 500"), Some(false));
        if first {
            c.owner_answered(None, None, "It started two days ago.");
        }
        assert!(c.standing() != Standing::Free && c.yes_amounts().is_empty(), "{first}");
    }
    // One thing changed each time, and it is a yes to nothing.
    // They named something new after the card went out.
    let mut c = card();
    c.terms(3, vec![800_000], vec![vec![800_000]], false, false);
    assert_eq!(c.replaced_answered("q2", true, Some(true), "Accept: 500"), None);
    assert_eq!(c.standing(), Standing::Open);
    // An offer was handed over after it.
    let mut c = card();
    c.offer(3, "1-1", vec![800_000], Verdict::AskOwner);
    assert_eq!(c.replaced_answered("q2", true, Some(true), "Accept: 500"), None);
    assert!(c.standing() != Standing::Free);
    // The card was no card of their words, but a question of the model's own.
    let mut c = card();
    assert_eq!(c.replaced_answered("q2", false, None, "Yes"), None);
    assert_eq!(c.standing(), Standing::Open);
    // Their own words to the card, typed after they had answered something else: as before.
    let mut c = card();
    c.owner_answered(None, None, "It started two days ago.");
    assert_eq!(c.replaced_answered("q2", true, None, "500 is fine"), None);
    // A later card of their words, about something named since: the yes to the old one is none to it.
    let mut c = card();
    c.terms(3, vec![800_000], vec![vec![800_000]], false, false);
    c.card_sent("q4");
    c.delivered(vec![800_000], true);
    assert_eq!(c.replaced_answered("q2", true, Some(true), "Accept: 500"), None);
    assert!(c.standing() != Standing::Free);
    assert_eq!(c.replaced_answered("q4", true, Some(true), "Accept: 800"), Some(true));
    assert!(c.yes_amounts().contains(&800_000) && !c.yes_amounts().contains(&500_000));
}

/// What the card with their words leads with: the amounts with no yes, then their other
/// numbers with none; what has a yes comes last.
#[test]
fn the_card_is_told_what_has_no_yes() {
    let mut c = Consent::default();
    c.terms(2, vec![2_500], vec![], false, false);
    c.delivered(vec![2_500], true);
    c.theirs_answered(Some(true), "");
    c.terms(5, vec![70_000], vec![vec![70_000]], false, false);
    assert_eq!(c.for_card(), (vec![vec![70_000]], vec![70_000], vec![2_500, 2_500]));
    c.delivered(vec![70_000, 5_000], true);
    c.theirs_answered(Some(true), "");
    assert_eq!(c.standing(), Standing::Free);
    assert!(c.for_card().0.is_empty());
}
