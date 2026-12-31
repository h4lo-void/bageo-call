use super::*;
use crate::errands::call_days::CallPlace;
use crate::errands::universal::{Limit, LimitRule, Visit};

const NUMBER: &str = "0000000123";
const PHONE: Action<'static> = Action::Register(Registration::Phone(NUMBER));
const PRICE: &str = "USD 15.00";

fn now() -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339("2030-01-10T10:00:00+08:00").unwrap()
}

fn order() -> Gate {
    let subject = Subject {
        kind: None,
        item: "meal".into(),
        people: None,
        place: String::new(),
        cancel_target: None,
    };
    Gate::new(universal::prepare(None, "order", "order", "Guest", NUMBER, ""), subject, 1)
}

fn quoted(g: &Gate) -> Offer {
    Offer {
        subject: g.original.clone(),
        proposal: Proposal {
            action: g.original.item.clone(),
            total_minor: Some(1500),
            currency: Some("USD".into()),
            currency_explicit: true,
            includes_all_fees: true,
            just_as_asked: true,
            ..Default::default()
        },
        slot: None,
        needs_phone: false,
    }
}

fn observe(g: &mut Gate, offer: Offer, line: &str, lang: Lang) -> Version {
    let place = CallPlace {
        sure: true,
        now: Some(now().naive_local()),
        asked_on: Some(now().date_naive()),
        ..Default::default()
    };
    let heard = Heard { place: &place, lines: &[(true, line)], said: &[], answered: &[], lang };
    g.observe(g.version(), offer, &heard).unwrap()
}

fn price_call() -> (Gate, Version) {
    let mut g = order();
    let offer = quoted(&g);
    let v = observe(&mut g, offer, PRICE, Lang::En);
    (g, v)
}

fn approve(g: &mut Gate, v: Version) {
    assert!(g.sent(v, "price", Field::Price, PRICE, now()));
    assert!(g.answer(v, "price", Answer::Accept, now()));
}

fn visit(when: &str) -> (Gate, Offer) {
    let mut g = order();
    g.original.kind = Some(VisitKind::Book);
    g.original.item = "visit".into();
    g.brief.task = when.into();
    g.brief.public_task = when.into();
    g.brief.visit = Some(Visit { kind: VisitKind::Book, when: when.into(), needs: vec![] });
    g.brief.limits.push(Limit {
        id: "hour".into(),
        source: when.into(),
        kind: LimitRule::Time {
            local: "15:00".into(), tz: String::new(), window_end: String::new(),
        },
    });
    let mut offer = quoted(&g);
    offer.proposal.total_minor = None;
    offer.proposal.currency = None;
    offer.proposal.time_local = "2030-01-11T15:00".into();
    offer.slot = Some(Slot {
        at: DateTime::parse_from_rfc3339("2030-01-11T15:00:00+08:00").unwrap(),
        zone: "Asia/Taipei".into(),
        line: 0,
        alternatives: false,
    });
    (g, offer)
}

#[test]
fn disabled_by_default_and_no_implicit_approval_for_any_locale() {
    let g = order();
    assert!(Gate::for_call(g.brief, g.original, 1).is_none());
    let arabic = Lang::parse_any("ar").unwrap();
    for lang in crate::locale::CORE.into_iter().chain([arabic]) {
        let mut g = order();
        let offer = quoted(&g);
        let ProposalVerdict::AskOwner(ask) = universal::check_offer(&g.brief, &Proposal {
            brief_revision: g.brief.revision, ..offer.proposal.clone()
        }) else { panic!("missing question for {lang:?}") };
        let q = universal::owner_question(&g.brief, &ask, &offer.proposal, lang);
        let v = observe(&mut g, offer, PRICE, lang);
        assert!(g.sent(v, "quote", Field::Price, &q.text, now()), "{lang:?}");
        assert_eq!(g.decide(v, PHONE, now()), Decision::Wait(Field::Price));
        assert!(g.answer(v, "quote", Answer::Accept, now()));
        assert_eq!(g.decide(v, PHONE, now()), Decision::Allow, "{lang:?}");
    }
}

#[test]
fn rush_yue_01_no_acceptance_of_a_time_limit_before_its_own_answer() {
    let mut g = order();
    let mut offer = quoted(&g);
    offer.proposal.conditions = "限時一小時".into();
    let v = observe(&mut g, offer, "限時一小時", Lang::ZhTw);
    approve(&mut g, v);
    assert!(g.sent(v, "limit", Field::Terms, "meal 限時一小時", now()));
    assert!(g.sent(v, "food", Field::Detail, "口味？", now()));
    assert!(g.answer(v, "food", Answer::Accept, now()));
    assert_eq!(g.decide(v, Action::Accept, now()), Decision::Wait(Field::Terms));
    assert!(g.answer(v, "limit", Answer::Accept, now()));
    assert_eq!(g.decide(v, Action::Accept, now()), Decision::Allow);
}

#[test]
fn rush_es_01_no_registration_without_a_total() {
    for total in [None, Some(1500)] {
        let mut g = order();
        let mut offer = quoted(&g);
        offer.proposal.total_minor = total;
        let v = observe(&mut g, offer, "¿Su teléfono?", Lang::Es);
        let next = if total.is_none() { Decision::Clarify } else { Decision::Ask(Field::Price) };
        assert_eq!(g.decide(v, PHONE, now()), next);
        if total.is_some() {
            approve(&mut g, v);
            assert_eq!(g.decide(v, PHONE, now()), Decision::Allow);
        }
    }
}

#[test]
fn hotel_vi_01_an_extra_tax_invalidates_even_a_previously_approved_quote() {
    let (mut g, v) = price_call();
    approve(&mut g, v);
    assert_eq!(g.decide(v, Action::Accept, now()), Decision::Allow);
    let mut offer = quoted(&g);
    offer.proposal.includes_all_fees = false;
    let next = observe(&mut g, offer, "Chưa bao gồm thuế", Lang::parse_any("vi").unwrap());
    assert_eq!(g.decide(next, Action::Accept, now()), Decision::Clarify);
    assert!(!g.brief.commit_guard.owner_approved);
    assert!(g.brief.commit_guard.agreed.is_some());
    assert_eq!(g.decide(v, Action::Accept, now()), Decision::Deny);
}

#[test]
fn visit_lt_01_can_ask_but_no_registration_under_new_terms() {
    let (mut g, offer) = visit("tomorrow at 15:00");
    let mut offer = offer;
    offer.proposal.conditions = "Tik su naryste".into();
    let v = observe(&mut g, offer, "Tomorrow at 15:00", Lang::En);
    let name = Action::Register(Registration::Name("Guest"));
    for action in [Action::Ask, Action::Clarify, Action::Close, Action::NotSettled, Action::RelayItem("visit")] {
        assert_eq!(g.decide(v, action, now()), Decision::Allow);
    }
    assert_eq!(g.decide(v, Action::RelayItem("unknown"), now()), Decision::Deny);
    assert_eq!(g.decide(v, name, now()), Decision::Ask(Field::Terms));
    assert_eq!(g.decide(v, PHONE, now()), Decision::Ask(Field::Terms));
    assert!(g.sent(v, "rule", Field::Terms, "visit Tik su naryste", now()));
    assert!(g.answer(v, "rule", Answer::Accept, now()));
    assert_eq!(g.decide(v, name, now()), Decision::Allow);
    assert_eq!(g.decide(v, PHONE, now()), Decision::Allow);
    let other = Action::Register(Registration::Name("Different"));
    assert_eq!(g.decide(v, other, now()), Decision::Ask(Field::Detail));
}

#[test]
fn visit_nan_01_the_hour_must_be_on_the_callee_turn_not_just_in_the_task() {
    for (line, expected) in [("明天，三歲", Decision::Clarify), ("明天 15:00", Decision::Allow)] {
        let (mut g, offer) = visit("明天 15:00");
        let v = observe(&mut g, offer, line, Lang::ZhTw);
        assert_eq!(g.decide(v, Action::Accept, now()), expected);
    }
}

#[test]
fn other_time_zh_tw_recheck_the_local_instant_at_playout() {
    let (mut g, offer) = visit("明天 15:00");
    let at = offer.slot.as_ref().unwrap().at;
    let v = observe(&mut g, offer, "明天 15:00", Lang::ZhTw);
    let minute = chrono::Duration::minutes(1);
    assert_eq!(g.decide(v, Action::Accept, at - minute), Decision::Allow);
    assert_eq!(g.decide(v, Action::Accept, at + minute), Decision::Clarify);
}

#[test]
fn car_es_and_doctor_ko_exact_single_visit_needs_no_card() {
    for (lang, when, line) in [
        (Lang::Es, "mañana a las 15:00", "Sí, mañana a las 15:00."),
        (Lang::Ko, "내일 오후 3시", "네, 내일 오후 3시 가능합니다."),
    ] {
        for alternatives in [false, true] {
            let (mut g, mut offer) = visit(when);
            offer.slot.as_mut().unwrap().alternatives = alternatives;
            let v = observe(&mut g, offer, line, lang);
            let expected = if alternatives { Decision::Ask(Field::Time) } else { Decision::Allow };
            assert_eq!(g.decide(v, Action::Accept, now()), expected, "{lang:?}");
            if !alternatives {
                assert!(!g.sent(v, "again", Field::Time, "2030-01-11T15:00 Asia/Taipei", now()));
                assert_eq!(g.decide(v, Action::NotSettled, now()), Decision::Deny);
                let play = g.begin(v, Action::Accept, 1, now()).unwrap();
                assert!(g.finish(play, 2, true, now()));
                assert!(g.heard(v, 3, Callee::Confirmed, now()));
                assert!(g.confirmed().is_some());
            }
        }
    }
}

#[test]
fn visit_pa_01_requires_delivery_then_confirmation() {
    for complete in [false, true] {
        let (mut g, v) = price_call();
        approve(&mut g, v);
        let play = g.begin(v, Action::Accept, 1, now()).unwrap();
        assert_eq!(g.finish(play, 2, complete, now()), complete);
        assert!(g.confirmed().is_none());
        assert!(g.heard(v, 3, Callee::Confirmed, now()));
        assert_eq!(g.confirmed().is_some(), complete);
        assert!(g.heard(v, 4, Callee::Withdrawn, now()));
        assert!(g.confirmed().is_none());
    }
}

#[test]
fn restaurant_zh_cn_do_not_claim_to_be_asking_or_reverse_a_refusal() {
    let (mut g, v) = price_call();
    let asking = Action::Asking("q");
    assert!(!g.sent(v, "q", Field::Price, "姓名？", now()));
    assert_eq!(g.decide(v, asking, now()), Decision::Deny);
    assert!(g.sent(v, "q", Field::Price, "USD 15.00 可以吗？", now()));
    assert_eq!(g.decide(v, asking, now()), Decision::Allow);
    assert_eq!(g.decide(v, Action::Refuse, now()), Decision::Deny);
    assert!(g.answer(v, "q", Answer::Decline, now()));
    assert_eq!(g.decide(v, asking, now()), Decision::Deny);
    assert_eq!(g.decide(v, Action::Refuse, now()), Decision::Allow);
    assert!(!g.answer(v, "q", Answer::Accept, now()));
    assert_eq!(g.decide(v, Action::Accept, now()), Decision::Refused);
}

#[test]
fn interrupted_phone_or_one_missing_digit_is_not_complete() {
    for (complete, read, matched) in [
        (true, NUMBER, true),
        (false, NUMBER, false),
        (true, "000000012", false),
        (true, "0000000124", false),
        (true, "٠٠٠٠٠٠٠١٢٣", true),
        (true, "", false),
    ] {
        let mut g = order();
        let mut offer = quoted(&g);
        offer.needs_phone = true;
        let v = observe(&mut g, offer, PRICE, Lang::En);
        approve(&mut g, v);
        let accept = g.begin(v, Action::Accept, 1, now()).unwrap();
        assert!(g.finish(accept, 2, true, now()));
        let phone = g.begin(v, PHONE, 3, now()).unwrap();
        assert_eq!(g.finish(phone, 4, complete, now()), complete);
        assert!(g.heard(v, 5, Callee::Readback(read), now()));
        assert!(g.heard(v, 6, Callee::Confirmed, now()));
        assert_eq!(g.confirmed().is_some(), matched);
        assert!(g.heard(v, 7, Callee::Readback("000000012"), now()));
        assert!(g.confirmed().is_none());
    }
}

#[test]
fn stale_duplicate_foreign_expired_and_late_cards_never_authorize() {
    let (mut g, old) = price_call();
    assert!(g.sent(old, "q", Field::Price, PRICE, now()));
    let mut next = quoted(&g);
    next.proposal.currency = Some("CAD".into());
    let v = observe(&mut g, next, "CAD 15.00", Lang::En);
    assert!(!g.answer(old, "q", Answer::Accept, now()));
    assert!(!g.sent(v, "q", Field::Price, "CAD 15.00", now()));
    assert!(!g.sent(v, "new", Field::Price, PRICE, now()));
    assert!(g.sent(v, "new", Field::Price, "CAD 15.00", now()));
    assert!(!g.answer(price_call().1, "new", Answer::Accept, now()));
    assert!(g.answer(v, "new", Answer::Expired, now()));
    assert!(!g.answer(v, "new", Answer::Accept, now()));
    assert_eq!(g.decide(v, PHONE, now()), Decision::Deny);
    let (mut g, v) = price_call();
    assert!(g.sent(v, "q", Field::Price, PRICE, now()));
    g.end();
    assert!(!g.answer(v, "q", Answer::Accept, now()));
    assert!(!g.heard(v, 5, Callee::Confirmed, now()));
    assert_eq!(g.decide(v, Action::Ask, now()), Decision::Deny);
}

#[test]
fn names_flavours_or_echoed_amounts_are_not_price_approval() {
    for (words, lang, accepted) in [
        ("Guest", Lang::En, false),
        ("換魚排，付現", Lang::ZhTw, false),
        ("USD 15.00", Lang::En, false),
        ("yes", Lang::En, true),
    ] {
        let (mut g, v) = price_call();
        assert!(g.sent(v, "q", Field::Price, PRICE, now()));
        assert!(g.answer(v, "q", Answer::Words(words, lang), now()));
        assert_eq!(g.decide(v, PHONE, now()) == Decision::Allow, accepted);
    }
}
