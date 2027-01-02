// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An appointment or a table made, moved or cancelled just as the owner asked, with nothing
//! added: that is what they sent the call for, and nobody has to ask them again. (Of 61
//! calls that had got it, 29 told the owner that the AI had agreed without their yes.)
//!
//! Whether it is so is the program's to say, on the call and after it: the errand is nothing
//! but that ([`super::universal::UniversalBrief::visit`]), the day and the hour are the ones
//! asked for, nobody named money, a deposit or a condition, and nothing was left to choose.
//! What cannot be told is not as asked, and goes to the owner as every offer does.

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde_json::Value;

use super::call_days::{CallPlace, DayRead};
use super::offer_reply::{asks_them, hour_said, number_words, other_terms, reply, without_weekdays, GOODBYES};
use super::universal::{
    ai_may_decide, charge_words, declines_offer, event_day, evidence, has_words, money_mentions, names_condition, names_term, negates, numbers_in, owner_took, parse_local, says_hour, sentences, side_of, unread_time_limit, unspaced, without_no_charge, without_waived, CommitState, LimitRule, Proposal,
    Side, UniversalBrief, VerifyCtx, Visit, VisitKind, MILLI,
};
use super::they_booked;
use crate::agreed::{named_beside_a_yes, names_beyond_there, names_hour_there, refuses, reply_to_offer, OfferReply};
use crate::appointments::said_day;
use crate::core_pack::words::gemini_live::ADD_CHARGE;
use crate::locale::{notify_lang, Lang};

mod words;

use words::*;

/// The call as far as it has gone.
pub(super) struct Heard<'a> {
    pub place: &'a CallPlace,
    /// What was said in order; true: by the other side.
    pub lines: &'a [(bool, &'a str)],
    /// What the owner answered and typed on the call, and the questions they answered.
    pub said: &'a [String],
    pub answered: &'a [String],
    pub lang: Lang,
}

/// Somebody named money, a deposit or a charge in `text`.
pub(super) fn costs(text: &str) -> bool {
    // 「1 月 1 日元旦」 is no yen, and "ten minutes in advance" no money ahead.
    let low = FREE.iter().fold(without_waived(&without_no_charge(text)).replace("元旦", " "), |t, w| t.replace(w, " "));
    // "Pour la prise en charge" is the care of a patient. What an insurance takes on is money.
    let low = if INSURES.iter().any(|w| low.contains(w)) { low } else { CARE.iter().fold(low, |t, w| t.replace(w, " ")) };
    let begins = |w: &str| low.match_indices(w).any(|(i, _)| !low[..i].chars().next_back().is_some_and(char::is_alphabetic));
    let charge = |w: &str| match w {
        "in advance" | "d'avance" => false,
        // Not "how do you feel".
        "fee" => has_words(&low, "fee") || has_words(&low, "fees"),
        w if w.is_ascii() || w.chars().any(|c| ('\u{C0}'..='\u{24F}').contains(&c)) => begins(w),
        w => low.contains(w),
    };
    let letters: Vec<char> = low.chars().filter(|c| !c.is_whitespace()).collect();
    let takes = letters.windows(2).any(|p| TAKES.contains(&p[0]) && (p[1].is_numeric() || "一二兩两三四五六七八九十百千半".contains(p[1])));
    takes
        || !money_mentions(&low).is_empty()
        || charge_words().any(charge)
        || MORE_CHARGES.iter().chain(ADD_CHARGE.iter()).any(|w| says(&low, &w.to_lowercase()))
        || PAY_BEGINS.iter().any(|w| begins(w))
        || PAY_INSIDE.iter().any(|w| low.contains(w))
}

fn has_any(text: &str, words: &[&str]) -> bool {
    let low = text.to_lowercase();
    words.iter().any(|w| says(&low, w))
}

fn not_final(text: &str) -> bool {
    has_any(text, NOT_FINAL)
}

/// `w` in `low`, also with the Arabic "and" written onto it.
fn says(low: &str, w: &str) -> bool {
    has_words(low, w) || (w.starts_with(|c| ('\u{620}'..='\u{64A}').contains(&c)) && has_words(low, &format!("و{w}")))
}

/// All that `conditions` ties it to is a paper to bring or being there early. What it costs
/// without the paper, and a transfer made early, are conditions.
fn only_papers(conditions: &str) -> bool {
    let low = conditions.to_lowercase().replace("in advance", " early ").replace("d'avance", " avance ");
    // "Please cancel a day ahead" costs nothing and asks for no yes.
    let cancels = |c: &str| names_term(c) && !names_condition(c, true) && !costs(c) && !not_final(c);
    let paper = |c: &str| has_any(c, PAPERS) || (has_any(c, EARLY) && COMES.iter().any(|w| c.contains(w)));
    low.split([';', '；', ',', '，', '、', '.', '。', '\n', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).all(|c| cancels(c) || (paper(c) && !negates(c) && !costs(c) && !names_term(c) && !not_final(c)))
}

fn is_number(c: char) -> bool {
    c.is_numeric() || "零〇一二兩两三四五六七八九十".contains(c)
}

/// `text` without the number of a floor, a room or a queue, and without the last digits of a
/// telephone number: 「請到二樓」, "room 4", 「您是 12 號」 are of no time and no amount.
fn without_places(text: &str) -> String {
    // 「良い1日を」, have a good day, is not the first of the month (the simple errand).
    let good_day = |t: String, w: &str| t.replace(w, " ");
    let text = if super::simple::on() { ["良い", "よい", "いい", "素敵な"].iter().flat_map(|w| [format!("{w}1日を"), format!("{w}一日を")]).fold(text.to_string(), |t, w| good_day(t, &w)) } else { text.to_string() };
    let c: Vec<char> = text.chars().collect();
    let mut out = c.clone();
    let glued = |w: &str| w.chars().next().is_some_and(unspaced);
    let of_place = |before: &str, rest: &str| {
        let (before, mut rest) = (before.trim_end(), rest.trim_start());
        if CLOCK.iter().any(|w| rest.starts_with(w)) {
            return false;
        }
        rest = ORDINALS.iter().find_map(|w| rest.strip_prefix(w)).unwrap_or(rest).trim_start();
        PLACE_AFTER.iter().any(|w| rest.starts_with(w))
            || PLACE_BEFORE.iter().any(|w| before.strip_suffix(w).is_some_and(|b| glued(w) || !b.chars().next_back().is_some_and(char::is_alphabetic)))
            || (rest.starts_with(['號', '号']) && before.ends_with(['是', '路', '街', '巷', '弄', '段', '第']))
    };
    let mut i = 0;
    while i < c.len() {
        let from = i;
        i += c[from..].iter().take_while(|c| is_number(**c)).count();
        if i > from && of_place(&c[from.saturating_sub(24)..from].iter().collect::<String>().to_lowercase(), &c[i..c.len().min(i + 20)].iter().collect::<String>().to_lowercase()) {
            out[from..i].fill(' ');
        }
        i = i.max(from + 1);
    }
    let text: String = out.into_iter().collect();
    let words: Vec<&str> = text.split(' ').collect();
    let beside = |i: usize| of_place(&words[..i].join(" ").to_lowercase(), &words[i + 1..].join(" ").to_lowercase());
    words.iter().enumerate().filter(|(i, w)| number_words(&w.to_lowercase()).is_empty() || !beside(*i)).map(|(_, w)| *w).collect::<Vec<_>>().join(" ")
}

/// `text` without a telephone number, and without how many minutes early they are to come.
fn plain(text: &str) -> String {
    let mut c: Vec<char> = without_weekdays(&text.to_lowercase()).chars().collect();
    // "16.30 Uhr" is no 1630.
    for i in 1..c.len() {
        let (left, right) = (c[..i].iter().rev().take_while(|c| c.is_ascii_digit()).count(), c[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count());
        if c[i] == '.' && matches!(left, 1 | 2) && right == 2 && c[i + 1] < '6' {
            c[i] = ' ';
        }
    }
    let mut out = c.clone();
    let mut i = 0;
    while i < c.len() {
        if !is_number(c[i]) {
            i += 1;
            continue;
        }
        let from = i;
        let mut end = i;
        while i < c.len() && (is_number(c[i]) || " -.()+/".contains(c[i])) {
            if is_number(c[i]) {
                end = i + 1;
            }
            i += 1;
        }
        let rest: String = c[end..].iter().take(12).collect();
        let hour = c[..from].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| "點点時时시:：".contains(*c));
        if c[from..end].iter().filter(|c| is_number(**c)).count() >= 7 || (!hour && MINUTES.iter().any(|m| rest.trim_start().starts_with(m))) {
            out[from..end].fill(' ');
        }
    }
    let text: String = out.into_iter().collect();
    let words: Vec<&str> = text.split(' ').collect();
    let minutes = |w: Option<&&str>| w.is_some_and(|w| MINUTES.iter().any(|m| w.starts_with(m)));
    words.iter().enumerate().filter(|(i, w)| !(minutes(words.get(i + 1)) && !number_words(w).is_empty())).map(|(_, w)| *w).collect::<Vec<_>>().join(" ")
}

/// Every whole number `text` says, in figures or in words, one aside ("which one").
fn numbers(text: &str) -> Vec<u64> {
    let text = plain(text);
    let mut out: Vec<u64> = numbers_in(&text).into_iter().filter(|n| n % MILLI == 0).filter_map(|n| u64::try_from(n / MILLI).ok()).chain(number_words(&text)).filter(|n| *n > 1).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The numbers the owner gave, and those of `at`: any other one on the call is of something
/// they have not asked for, in whatever language ("a table for four", "200 on the day").
fn known_numbers(b: &UniversalBrief, said: &[String], at: Option<NaiveDateTime>) -> Vec<u64> {
    let facts = b.public_facts.pairs().into_iter().map(|(_, v)| v);
    let mut out: Vec<u64> = [b.task.clone(), b.public_task.clone()].into_iter().chain(facts).chain(said.iter().cloned()).flat_map(|t| {
        let there = named_beside_a_yes(&t, Some(notify_lang())).into_iter().flat_map(|(_, _, nums)| nums).map(u64::from).collect::<Vec<_>>();
        numbers(&t).into_iter().chain(there)
    }).collect();
    if let Some(at) = at {
        let half = if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 };
        out.extend([at.hour(), half, at.minute(), at.day(), at.month(), at.year().unsigned_abs()].map(u64::from));
        // "A quarter past".
        out.extend((at.minute() == 15 || at.minute() == 45).then_some(4));
    }
    out
}

/// The simple errand: the numbers in `text` that are pieces of the owner's own, which is said
/// back in it whole. ("010 1234에 5678로" has a word between them, and a table that was put
/// down as asked was the owner's to decide.)
fn pieces_of_the_phone(b: &UniversalBrief, text: &str) -> Vec<u64> {
    let digits = |t: &str| t.chars().filter_map(crate::extract::typed_digit).collect::<String>();
    let phone = digits(&b.public_facts.callback_number);
    if !super::simple::on() || phone.len() < 7 || !digits(text).contains(&phone) {
        return Vec::new();
    }
    numbers(text).into_iter().filter(|n| *n >= 100 && phone.contains(&n.to_string())).collect()
}

/// How many people `text` speaks of: "for four people", 「四位」, "a table for four".
fn people(text: &str) -> Vec<u64> {
    let low = plain(text).replace("個人", "人").replace("个人", "人");
    let mut out = Vec::new();
    let number = |t: &str| -> Option<u64> {
        let near: String = t.chars().take(14).collect();
        numbers_in(&near).into_iter().filter(|n| n % MILLI == 0).filter_map(|n| u64::try_from(n / MILLI).ok()).chain(number_words(&near)).next()
    };
    for w in TABLE_FOR {
        out.extend(low.match_indices(w).filter_map(|(i, _)| number(&low[i + w.len()..])));
    }
    for w in PEOPLE {
        for (i, _) in low.match_indices(w) {
            let before = low[..i].trim_end();
            let last: String = match before.rsplit(' ').next() {
                Some(l) if w.is_ascii() || !l.chars().any(is_number) => l.to_string(),
                _ => before.chars().rev().take_while(|c| is_number(*c)).collect::<Vec<_>>().into_iter().rev().collect(),
            };
            let whole = low[..i].ends_with(' ') || !w.chars().next().is_some_and(|c| c.is_alphabetic() && !unspaced(c));
            if whole || last.chars().all(is_number) {
                // Only with its counter is the Korean four a number. "Two people" is one with
                // the space in it (the simple errand; the others read it as they did).
                let gap = if super::simple::on() { " " } else { "" };
                out.extend(number(&format!("{last}{gap}{w}")));
            }
        }
    }
    out
}

/// For how many the owner wants it, where the errand says it apart from the time.
fn party(b: &UniversalBrief) -> Option<u64> {
    let mut all = b.limits.iter().filter_map(|l| if let LimitRule::Quantity { exact, .. } = &l.kind { Some(exact.map(u64::from)) } else { None });
    match (all.next(), all.next()) {
        (Some(one), None) => one,
        _ => None,
    }
}

/// They speak of other people than the owner's, or of an amount nobody gave.
fn others_counted(b: &UniversalBrief, visit: &Visit, said: &[String], t: &str, known: &[u64]) -> bool {
    let own = match party(b) {
        Some(n) => vec![n],
        None => own_counts(b, visit, said),
    };
    let more = party(b).is_some_and(|n| n > 1);
    people(t).iter().any(|n| !own.contains(n) && (*n > 1 || more)) || numbers(t).iter().any(|n| *n >= 60 && !known.contains(n))
}

/// [`crate::booking::names_beyond`] of words said on the call: "tomorrow" in them counts from
/// the day it is at the place called, which may not be the day here.
fn beyond_there(place: &CallPlace, text: &str, at: NaiveDateTime) -> bool {
    beyond_all(place, text, &[at])
}

/// The same, where more than one time is the errand's ([room]).
fn beyond_all(place: &CallPlace, text: &str, ats: &[NaiveDateTime]) -> bool {
    match place.today_there() {
        Some(today) => crate::booking::names_beyond_on(text, ats, today),
        None => crate::booking::names_beyond(text, ats),
    }
}

fn clauses(text: &str) -> Vec<&str> {
    text.split([',', '，', '。', '.', ';', '；', '!', '！', '?', '？', '\n', '،', '؟']).collect()
}

/// The hour either side named last in `lines` is not that of `at`: "three is gone, would half
/// past four do?" and "yes" before a "done" that names none. (To move it takes both times.)
fn another_hour(kind: VisitKind, lines: &[(bool, &str)], at: NaiveDateTime, known: &[u64], place: &CallPlace) -> bool {
    let other = |c: &str| beyond_there(place, c, at) || names_beyond_there(c, at) || numbers(c).iter().any(|n| *n <= 24 && !known.contains(n));
    let is_it = |c: &str| crate::booking::names_time(c, at) || names_hour_there(c, at);
    let last = lines.iter().rev().find_map(|(theirs, t)| {
        let text = plain(t);
        let named = clauses(&text).into_iter().rfind(|c| other(c) || is_it(c)).map(|c| other(c) && !(kind == VisitKind::Move && is_it(c)))?;
        Some(named || (*theirs && takes_off(t, Some(at))))
    });
    last.unwrap_or(false)
}

/// The owner's answer `a` to `q` (empty: typed on the call) agrees to nothing: a no, a stop,
/// or something to ask or to haggle about first. To a price only a yes, or one of the
/// `options`, is one. `task`: what they have called off is no stop.
pub(super) fn no_yes(q: &str, options: &[String], a: &str, task: &str) -> bool {
    let (low, known) = (a.to_lowercase().replace("幫我保留", " ").replace("帮我保留", " "), format!("{q}\n{task}").to_lowercase());
    if STOPS.iter().any(|w| says(&low, w) && !says(&known, w)) {
        return true;
    }
    let of_them = sentences(q).iter().rfind(|s| asks(s)).is_some_and(|s| has_any(s, EVER) && numbers(s).is_empty() && !costs(s));
    let of_the_deal = || q.is_empty() || (!of_them && (costs(q) || hour_said(&q.to_lowercase()) || has_any(q, BOOKS) || !said_day::days_of(q, chrono::Local::now().date_naive()).is_empty()));
    match reply(a, q, None) {
        OfferReply::Yes => false,
        _ if asks_them(a) => true,
        OfferReply::No => of_the_deal(),
        OfferReply::Neither => (!money_mentions(q).is_empty() || (costs(q) && !numbers(q).is_empty())) && !takes_it_up(a) && !super::as_said::names_choice(options, a),
    }
}

/// `answer` begins with "I accept" and goes on with nothing of its own (「接受兩盒九百元優惠」).
pub(super) fn takes_it_up(answer: &str) -> bool {
    let low = answer.to_lowercase();
    AGREES.iter().any(|w| low.trim().starts_with(w)) && !asks(answer) && !has_any(answer, TIES)
}

/// The numbers of the errand that are no day and no hour of it.
fn own_counts(b: &UniversalBrief, visit: &Visit, said: &[String]) -> Vec<u64> {
    let times = b.limits.iter().filter(|l| matches!(l.kind, LimitRule::Time { .. }) || unread_time_limit(l)).map(|l| l.source.as_str()).chain([visit.when.as_str()]).filter(|s| !s.trim().is_empty());
    let own = times.fold(format!("{}\n{}", b.task, b.public_task), |t, s| t.replace(s, " "));
    known_numbers(&UniversalBrief { task: own, ..Default::default() }, said, None)
}

/// What the owner sets beside the time, wherever the read of the errand put it.
pub(super) fn needs_of(b: &UniversalBrief, visit: &Visit) -> Vec<String> {
    let mut out = visit.needs.clone();
    for l in b.limits.iter().filter(|l| matches!(l.kind, LimitRule::Text { .. })) {
        let source = l.source.trim();
        let of_time = (!source.is_empty() && visit.when.contains(source)) || (unread_time_limit(l) && source.contains(visit.when.trim()) && !visit.when.trim().is_empty());
        // What they can do without is no condition, wherever the read of it was put.
        let wished = visit.wishes.iter().any(|w| [&w.wish, &w.otherwise].iter().any(|s| !source.is_empty() && (s.contains(source) || source.contains(s.as_str()))));
        if !of_time && !wished && !out.iter().any(|n| n.contains(source) || source.contains(n.as_str())) {
            out.push(if source.is_empty() { "?".into() } else { source.to_string() });
        }
    }
    out
}

/// A limit of the errand that no words of theirs can meet here.
fn bound(b: &UniversalBrief) -> bool {
    b.limits.iter().any(|l| matches!(&l.kind, LimitRule::Money { .. }) || matches!(&l.kind, LimitRule::Quantity { exact: None, .. }))
}

/// The simple errand: every day and hour of `at`'s day that is within the room the errand
/// itself gives (a window, a second choice), `at` first. Else `at` alone.
fn room(b: &UniversalBrief, visit: &Visit, at: NaiveDateTime, reads: Reads) -> Vec<NaiveDateTime> {
    let mut out = vec![at];
    if super::simple::on() {
        out.extend(with_the_party(b, visit, at));
    }
    if super::simple::on() && hour_asked(b, visit, at, reads) == Hour::Within {
        out.extend((0..48).filter_map(|n| at.date().and_hms_opt(n / 2, n % 2 * 30, 0)).filter(|t| *t != at && hour_asked(b, visit, *t, reads) != Hour::Other));
    }
    out
}

/// The hour of `at` with as many minutes as the errand has people: "at seven, for three" is
/// written down as "7시 3분" by what hears the call, one word for both in Korean, and nobody
/// is booked for three minutes past. Never a minute people do meet at.
fn with_the_party(b: &UniversalBrief, visit: &Visit, at: NaiveDateTime) -> Vec<NaiveDateTime> {
    let own = party(b).map_or_else(|| own_counts(b, visit, &[]), |n| vec![n]);
    own.into_iter().filter(|n| *n < 60 && (*n == 5 || *n % 5 != 0)).filter_map(|n| at.with_minute(u32::try_from(n).ok()?)).filter(|t| *t != at && at.minute() == 0).collect()
}

/// The simple errand: every time the errand leaves room for, with what may be heard for one
/// of them ([with_the_party]): said by the other side, they are nothing new.
pub(super) fn times_open(b: &UniversalBrief, visit: &Visit, place: &CallPlace) -> Vec<NaiveDateTime> {
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let days = place.days_wanted(&visit.when, task);
    let quarters = |d: NaiveDate| (0..96).filter_map(move |n| d.and_hms_opt(n / 4, n % 4 * 15, 0));
    let open = days.into_iter().flat_map(quarters).filter(|at| hour_asked(b, visit, *at, Reads::OnCall) != Hour::Other);
    open.flat_map(|at| std::iter::once(at).chain(with_the_party(b, visit, at))).collect()
}

fn time_of(local: &str) -> Option<NaiveTime> {
    let local = local.trim();
    parse_local(local).map(|t| t.time()).or_else(|| NaiveTime::parse_from_str(local, "%H:%M").ok())
}

const HALF: &[&str] = &["半", "half", "media", "demie", "halb", "meia", "반", "ครึ่ง", "نص", "نصف", "والنصف", "rưỡi", "mezza", "половин", "половина"];

/// How the hour that was asked for stands to one that is offered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hour {
    /// It is that hour.
    Same,
    /// It is in what they asked for, and so are others.
    Within,
    Other,
}

/// The numbers of `when` that may be its hour. Those of the date of `at` are left out only
/// where `when` writes a date with them ("le 3 mars à 15 h"): in "tomorrow at 3" the three
/// is the hour, on the third and in March too. (Left out there, any one time they offered
/// was the time asked for.)
fn hour_numbers(when: &str, at: NaiveDateTime) -> Vec<i128> {
    let of_date = [at.day(), at.month(), at.year() as u32].map(|n| i128::from(n) * MILLI);
    let dated = said_day::dated(when, at.date()) != said_day::dated(&without_numbers(when), at.date());
    numbers_in(when).into_iter().filter(|n| !(dated && of_date.contains(n))).collect()
}

/// `when` with a gap where each number was.
fn without_numbers(when: &str) -> String {
    when.chars().map(|c| if c.is_numeric() || "一二三四五六七八九十兩两".contains(c) { ' ' } else { c }).collect()
}

/// Who reads the hour of the errand. On the call a time that the read of the errand could
/// not make out is the owner's to look at. After it the hour they put down is there to
/// compare with the errand's own words for it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    OnCall,
    Result,
}

fn hour_asked(b: &UniversalBrief, visit: &Visit, at: NaiveDateTime, reads: Reads) -> Hour {
    let when = visit.when.to_lowercase();
    let part_of = |source: &str| {
        let source = source.trim().to_lowercase();
        !source.is_empty() && (when.contains(&source) || source.contains(&when))
    };
    let within = |local: &str, end: &str| -> Option<(bool, bool)> {
        let from = time_of(local)?;
        let to = if end.trim().is_empty() { from } else { time_of(end)? };
        let t = at.time();
        Some((if from <= to { from <= t && t <= to } else { t >= from || t <= to }, from == to))
    };
    // The simple errand: a window the owner gave is room the call has, wherever its words
    // stand in the errand; the one time they would like best within it is no other limit.
    if super::simple::on() {
        let times = || b.limits.iter().filter_map(|l| if let LimitRule::Time { local, window_end, .. } = &l.kind { Some((local, window_end)) } else { None });
        let inside = |local: &str, end: &str| within(local, end).is_some_and(|(is, _)| is);
        if times().any(|(local, end)| !end.trim().is_empty() && inside(local, end)) && times().all(|(local, end)| inside(local, end) || super::universal::only_preferred(local, end, &b.limits)) {
            return Hour::Within;
        }
    }
    // "Tomorrow, I have to leave by five." The other time of a move is the one it is now.
    if visit.kind != VisitKind::Move && b.limits.iter().filter(|l| !part_of(&l.source)).any(|l| matches!(&l.kind, LimitRule::Time { local, window_end, .. } if !within(local, window_end).is_some_and(|(is, _)| is))) {
        return Hour::Other;
    }
    let (mut set, mut windows, mut read) = (0, 0, false);
    for l in b.limits.iter().filter(|l| part_of(&l.source)) {
        match &l.kind {
            LimitRule::Time { local, window_end, .. } => {
                let Some((is, one)) = within(local, window_end) else { return Hour::Other };
                read |= is;
                if one { set += 1 } else { windows += 1 }
            }
            // "Demain à 15 h", not read before the call: its number or its hour in words is read below.
            LimitRule::Text { .. } if reads == Reads::Result && unread_time_limit(l) && (!numbers_in(&l.source).is_empty() || crate::booking::names_time(&l.source, at) || names_hour_there(&l.source, at)) => {}
            // "After work": no one can say when that is. "This weekend" is a day.
            LimitRule::Text { .. } if !(unread_time_limit(l) && !l.source.chars().any(char::is_numeric) && super::call_days::names_weekend(&l.source)) => return Hour::Other,
            _ => {}
        }
    }
    if set + windows > 0 {
        return match read {
            false => Hour::Other,
            true if set == 1 && windows == 0 => Hour::Same,
            true => Hour::Within,
        };
    }
    // No hour was read from it: by their own words.
    let of_date = [at.day(), at.month(), at.year() as u32].map(|n| i128::from(n) * MILLI);
    let numbers: Vec<i128> = match reads {
        Reads::Result => hour_numbers(&visit.when, at),
        Reads::OnCall => numbers_in(&visit.when).into_iter().filter(|n| !of_date.contains(n)).collect(),
    };
    let hours = [at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 }].map(|h| i128::from(h) * MILLI);
    let minutes = i128::from(at.minute()) * MILLI;
    let half = HALF.iter().any(|w| has_words(&when, w));
    // "3:30" and "half past three" are no three o'clock.
    let minute = if at.minute() == 0 { !half && numbers.iter().all(|n| *n == 0 || hours.contains(n)) } else { numbers.contains(&minutes) || (half && at.minute() == 30) || crate::booking::names_time(&visit.when, at) };
    let named = numbers.iter().any(|n| hours.contains(n)) || crate::booking::names_time(&visit.when, at) || names_hour_there(&visit.when, at);
    // "Three in the afternoon" is not three at night: the part of the day beside the hour.
    let outside = said_day::outside_part(&visit.when, at.date(), at.time()) || ((reads == Reads::Result || super::simple::on()) && said_day::not_in_part(&visit.when, at.time()));
    if named {
        return if minute && !outside { Hour::Same } else { Hour::Other };
    }
    let another = !numbers.is_empty() || !number_words(&when).is_empty() || (crate::booking::may_name_an_hour(&visit.when, at) && !said_day::names_part(&visit.when));
    if another || outside { Hour::Other } else { Hour::Within }
}

/// What the owner has said on the call of the time `at`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Own {
    Nothing,
    /// They want that one.
    This,
    /// Something else, or nothing yet; also what cannot be told.
    Else,
}

/// `text` of the owner's says yes to `at` and to nothing else: "four tomorrow is fine", and
/// not "four does not work" or "four is fine, but ask what it costs".
fn wants(h: &Heard<'_>, text: &str, at: NaiveDateTime) -> bool {
    let o = other_terms(text, "", Some(at));
    let one = text.split([',', '，', '。', '.', ';', '；', '、', '!', '！', '\n', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).count() == 1;
    let hour = crate::booking::names_time(text, at) || names_hour_there(text, at);
    hour && one && !asks(text) && !o.word && !o.day && !negates(text) && !has_any(text, STOPS) && h.place.owner_names(text, at.date()) && !refuses(&[text], at, &[], Some(h.lang))
}

fn asks(text: &str) -> bool {
    text.contains(['?', '？', '؟'])
}

/// Whatever the owner typed on the call that is no plain yes makes it theirs to look at; an
/// answer to a question only where it has more in it than that.
fn owner_on(h: &Heard<'_>, at: NaiveDateTime) -> Own {
    let pairs: Vec<(&str, &str)> = h.answered.iter().filter_map(|a| a.split_once('\n')).collect();
    let mut own = Own::Nothing;
    for s in h.said.iter().filter(|s| !pairs.iter().any(|(_, a)| a == s)) {
        let o = other_terms(s, "", Some(at));
        if wants(h, s, at) {
            own = Own::This;
        } else if o.any() || asks(s) || reply_to_offer(s, Some(at), Some(h.lang)) != OfferReply::Yes {
            return Own::Else;
        }
    }
    for (q, a) in pairs {
        let days = h.place.days_named(q);
        let times = crate::booking::names_time(q, at) || names_hour_there(q, at);
        let other_hour = beyond_there(h.place, q, at) && !times;
        // "Were you here today?" is about no day of theirs.
        let only_today = days.iter().all(|d| Some(*d) == h.place.today_there());
        let other = other_hour || (!days.is_empty() && !days.contains(&at.date()) && (!only_today || times));
        let took = !owner_took(&[], &[format!("{q}\n{a}")], h.lang).is_empty();
        let no = declines_offer(a, h.lang) || (!took && reply_to_offer(a, Some(at), Some(h.lang)) == OfferReply::No);
        if took {
            if other {
                return Own::Else;
            }
            if times && h.place.owner_names(q, at.date()) && days.contains(&at.date()) {
                own = Own::This;
            }
        } else if no {
            if other || times || !days.is_empty() || has_any(q, BOOKS) {
                return Own::Else;
            }
        } else if wants(h, a, at) {
            own = Own::This;
            continue;
        }
        // "Yes, and make it the day after": more than the answer. Since when it hurts is none.
        let more = other_terms(a, q, Some(at));
        let born = numbers_in(a).iter().any(|n| (1900 * MILLI..2020 * MILLI).contains(n));
        let day = !born && h.place.owner_days(a).iter().any(|d| *d != at.date());
        let hour = other_terms(a, q, Some(at)).day && crate::booking::names_beyond(a, &[at]) && !born && h.place.owner_days(a).is_empty() && numbers(a).iter().any(|n| *n < 25);
        if (more.word && !took) || day || hour || asks(a) || has_any(a, STOPS) || (!took && (has_any(a, TIES) || asks_them(a))) {
            return Own::Else;
        }
    }
    own
}

/// The owner changed something in their answer `a` to `q` on an earlier try.
pub(super) fn changed(q: &str, a: &str) -> bool {
    let o = other_terms(a, q, None);
    o.word || o.day || asks(a) || has_any(a, STOPS) || has_any(a, TIES) || !said_day::days_of(q, chrono::Local::now().date_naive()).is_empty()
}

/// What `text` of theirs names that is too much for an hour or a day, and that nobody gave
/// them: in a language whose word for money is not known here, a price.
pub(super) fn strange_amounts(b: &UniversalBrief, said: &[String], text: &str) -> Vec<i128> {
    if b.visit.is_none() {
        return Vec::new();
    }
    let known = known_numbers(b, said, None);
    numbers(&without_places(text)).into_iter().filter(|n| *n >= 60 && !(1900..2100).contains(n) && !known.contains(n)).map(|n| i128::from(n) * MILLI).collect()
}

/// The errand names an hour in its own words, and `at` is another one.
pub(super) fn another_hour_asked(b: &UniversalBrief, at: NaiveDateTime) -> bool {
    let Some(visit) = b.visit.as_ref().filter(|v| !b.only_asks && v.kind != VisitKind::Cancel) else { return false };
    hour_numbers(&visit.when, at).iter().any(|n| *n < 25 * MILLI) && hour_asked(b, visit, at, Reads::Result) == Hour::Other
}

/// The owner still wants it called off: they typed nothing else, and took no other time that
/// they were offered. Their no to one is no change of mind.
fn still_off(h: &Heard<'_>) -> bool {
    let pairs: Vec<(&str, &str)> = h.answered.iter().filter_map(|a| a.split_once('\n')).collect();
    let typed = h.said.iter().filter(|s| !pairs.iter().any(|(_, a)| a == s));
    let took = |q: &str, a: &str| !owner_took(&[], &[format!("{q}\n{a}")], h.lang).is_empty();
    typed.into_iter().all(|s| !asks(s) && !has_any(s, STOPS)) && !pairs.iter().any(|(q, a)| (hour_said(&q.to_lowercase()) || !h.place.days_named(q).is_empty()) && took(q, a))
}

/// `at` is when the owner wanted it: the day and the hour of the errand, or what they said
/// themselves on the call. Where they left it open ("tomorrow afternoon"), the other side
/// has to have named that one time and no other: a choice is the owner's.
fn time_fits(b: &UniversalBrief, visit: &Visit, h: &Heard<'_>, at: NaiveDateTime, reads: Reads) -> bool {
    match owner_on(h, at) {
        Own::This => return true,
        Own::Else => return false,
        Own::Nothing => {}
    }
    let names_it = |t: &str| says_hour(t, at) || names_hour_there(t, at);
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    // "Tomorrow", where nobody knows which day it is there: after the call their own words
    // may name the very date ("el viernes 1 de enero"), which is that day whichever day it
    // is there. Read from the day before, the day and the day after the owner's.
    let dated = || {
        let today = h.place.today_there();
        let on_any = |t: &str| today.is_some_and(|d| (-1..=1).all(|n| said_day::days_of(t, d + chrono::Duration::days(n)).contains(&at.date())));
        reads == Reads::Result && h.lines.iter().any(|(theirs, t)| *theirs && on_any(t))
    };
    if !h.place.days_wanted(&visit.when, task).contains(&at.date()) || (h.place.day_unsure(&visit.when) && !dated()) {
        return false;
    }
    match hour_asked(b, visit, at, reads) {
        Hour::Same => true,
        Hour::Other => false,
        // The simple errand: any time within what the errand gives is the errand's.
        Hour::Within if super::simple::on() => true,
        Hour::Within => {
            let first = h.lines.iter().find(|(_, t)| names_it(t));
            let known = known_numbers(b, h.said, Some(at));
            let another = |t: &str| beyond_there(h.place, t, at) || names_beyond_there(t, at) || numbers(t).iter().any(|n| *n <= 24 && !known.contains(n));
            first.is_some_and(|(theirs, _)| *theirs) && !h.lines.iter().any(|(theirs, t)| *theirs && another(t))
        }
    }
}

/// The day and the hour of the errand, where it has just one of each.
fn errand_at(b: &UniversalBrief, visit: &Visit, place: &CallPlace) -> Option<NaiveDateTime> {
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let [day] = place.days_wanted(&visit.when, task)[..] else { return None };
    let set: Vec<Option<NaiveTime>> = b.limits.iter().filter_map(|l| if let LimitRule::Time { local, .. } = &l.kind { Some(time_of(local)) } else { None }).collect();
    match set[..] {
        [Some(time)] => Some(day.and_time(time)),
        _ => None,
    }
}

/// The day with the hour or half hour that is just what the visit asks for; two where its words
/// may be the morning or the afternoon. None: a part of the day, or more than one day.
pub(super) fn times_asked(b: &UniversalBrief, visit: &Visit, place: &CallPlace) -> Vec<NaiveDateTime> {
    times_read(b, visit, place, Reads::OnCall)
}

/// [times_asked], as the call or its result reads the hour.
pub(super) fn times_read(b: &UniversalBrief, visit: &Visit, place: &CallPlace, reads: Reads) -> Vec<NaiveDateTime> {
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let [day] = place.days_wanted(&visit.when, task)[..] else { return Vec::new() };
    let times: Vec<NaiveDateTime> = (0..48).filter_map(|n| day.and_hms_opt(n / 2, n % 2 * 30, 0)).filter(|at| hour_asked(b, visit, *at, reads) == Hour::Same).collect();
    if times.len() <= 2 { times } else { Vec::new() }
}

/// The owner's own words on the call take the day and the hour `at`, and nothing they
/// said is about another one.
pub(super) fn owner_takes(h: &Heard<'_>, at: NaiveDateTime) -> bool {
    owner_on(h, at) == Own::This || says_time_back(h, at)
}

/// An answer of the owner's says back the very day and hour of the question it answers, in
/// one go and with nothing tied to it: 「可以改明天下午四點半。」 to "they have tomorrow at half
/// past four, is that all right?". (The hour said back is their yes on the call too.)
fn says_time_back(h: &Heard<'_>, at: NaiveDateTime) -> bool {
    let names = |t: &str| crate::booking::names_time(t, at) || names_hour_there(t, at);
    let today = h.place.today_there().unwrap_or(at.date());
    h.answered.iter().filter_map(|qa| qa.split_once('\n')).any(|(q, a)| {
        let one = a.split([',', '，', '。', '.', ';', '；', '、', '!', '！', '\n', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).count() == 1;
        let no = declines_offer(a, h.lang) || negates(a) || reply_to_offer(a, Some(at), Some(h.lang)) == OfferReply::No || refuses(&[a], at, &[], Some(h.lang));
        h.place.days_named(q).contains(&at.date()) && names(q) && h.place.owner_names(a, at.date()) && names(a) && one && !no && !asks(a) && !asks_them(a) && !has_any(a, STOPS) && !has_any(a, TIES) && !crate::booking::names_beyond_on(a, &[at], today)
    })
}

/// So many people as the errand has, where a number is given.
fn as_many(b: &UniversalBrief, visit: &Visit, said: &[String], n: Option<u32>) -> bool {
    let Some(n) = n.map(u64::from) else { return true };
    match party(b) {
        Some(own) => n == own,
        None => n <= 1 || own_counts(b, visit, said).contains(&n),
    }
}

/// They go and look after the last they said of the time in `text`.
fn goes_to_look(text: &str, at: Option<NaiveDateTime>) -> bool {
    let clauses = clauses(text);
    let time = at.and_then(|at| clauses.iter().rposition(|c| says_hour(c, at) || names_hour_there(c, at)));
    clauses.iter().rposition(|c| has_any(c, LOOKS)).is_some_and(|look| time.is_none_or(|t| look >= t))
}

/// They have taken it back, or do not have it: "sorry, that one is gone". What they say no to
/// before they come to the time ("no e-mail needed, tomorrow at three it is") is something else.
fn takes_off(text: &str, at: Option<NaiveDateTime>) -> bool {
    takes_off_since(text, at, false)
}

/// `second`: `at` is a second choice the errand itself gives (the simple errand): that the
/// first is gone is how they come to it, and only what they say from `at` on counts.
fn takes_off_since(text: &str, at: Option<NaiveDateTime>, second: bool) -> bool {
    // Where it is a second choice, the comma of Japanese parts the two as well.
    let marks = |c: char| matches!(c, ',' | '，' | '。' | '.' | ';' | '；' | '!' | '！' | '،') || (second && c == '、');
    let from = at.and_then(|at| text.match_indices(marks).map(|(i, c)| i + c.len()).filter(|i| says_hour(&text[*i..], at) || names_hour_there(&text[*i..], at)).last()).unwrap_or(0);
    sentences(if second { &text[from..] } else { text }).iter().any(|s| they_booked::says(s) == Some(false)) || at.is_some_and(|at| refuses(&[&text[from..]], at, &[], None))
}

/// The offer `p`, handed over on the call, is just what the errand asks for. A thing the
/// owner set beside the time ("only with Dr. Li") is theirs to look at.
pub(super) fn offer_fits(b: &UniversalBrief, p: &Proposal, h: &Heard<'_>) -> bool {
    let Some(visit) = b.visit.as_ref().filter(|v| !b.only_asks && !ai_may_decide() && !bound(b) && needs_of(b, v).is_empty()) else { return false };
    let lines: Vec<(bool, String)> = h.lines.iter().map(|(theirs, t)| (*theirs, without_places(t))).collect();
    let lines: Vec<(bool, &str)> = lines.iter().map(|(theirs, t)| (*theirs, t.as_str())).collect();
    let h = &Heard { place: h.place, lines: &lines, said: h.said, answered: h.answered, lang: h.lang };
    let g = &b.commit_guard;
    let free = |price: Option<i64>| price.is_none_or(|p| p == 0);
    let theirs: Vec<&str> = h.lines.iter().filter(|(theirs, _)| *theirs).map(|(_, t)| *t).collect();
    // What they said last, also where the AI has said "one moment" since.
    let end = h.lines.iter().rposition(|(theirs, _)| *theirs).map_or(0, |i| i + 1);
    let from = h.lines[..end].iter().rposition(|(theirs, _)| !theirs).map_or(0, |i| i + 1);
    let last: Vec<&str> = h.lines[from..end].iter().map(|(_, t)| *t).collect();
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let own = format!("{task}\n{}\n{}", b.public_task, visit.when);
    if !matches!(g.state, CommitState::None | CommitState::PendingCheck)
        || !g.refused.is_empty()
        || p.brief_revision != b.revision
        || !p.just_as_asked
        || !free(p.total_minor)
        || !free(p.unit_minor)
        || !as_many(b, visit, h.said, p.quantity)
        || !only_papers(&p.conditions)
        || [&p.action, &p.notes].iter().any(|t| costs(t) || not_final(t) || (visit.kind != VisitKind::Cancel && names_condition(t, true)) || (visit.kind == VisitKind::Book && other_terms(t, &own, p.at()).word))
        || theirs.iter().any(|t| costs(t))
        || waits(&theirs)
    {
        return false;
    }
    let day = match h.place.days_wanted(&visit.when, task)[..] {
        [one] => Some(one),
        _ => None,
    };
    let at = p.at().or_else(|| Some(day?.and_time(time_of(&p.time_local)?)));
    let fits = |at: NaiveDateTime| {
        let known = known_numbers(b, h.said, Some(at));
        let room = room(b, visit, at, Reads::OnCall);
        !h.place.another_day(h.lines, at)
            && !theirs.iter().any(|t| others_counted(b, visit, h.said, t, &known))
            && !last.iter().any(|t| {
                let other = visit.kind == VisitKind::Book && beyond_all(h.place, t, &room);
                other || numbers(t).iter().any(|n| !known.contains(n)) || goes_to_look(t, Some(at)) || (visit.kind != VisitKind::Cancel && takes_off_since(t, Some(at), room.len() > 1))
            })
            && time_fits(b, visit, h, at, Reads::OnCall)
    };
    match at {
        Some(at) => fits(at),
        None if visit.kind == VisitKind::Cancel => {
            let (at, wanted) = (errand_at(b, visit, h.place), h.place.days_wanted(&visit.when, task));
            let known = known_numbers(b, h.said, at);
            p.time_local.trim().is_empty() && owner_on(h, at.unwrap_or_default()) != Own::Else && !last.iter().any(|t| h.place.another_than(t, &wanted) || goes_to_look(t, at) || numbers(t).iter().any(|n| !known.contains(n)))
        }
        // The offer has no time, and the errand has one: nobody named another.
        None => {
            p.time_local.trim().is_empty() && h.place.counts_alike() && errand_at(b, visit, h.place).is_some_and(|at| !theirs.iter().any(|t| beyond_there(h.place, t, at) || names_beyond_there(t, at)) && fits(at))
        }
    }
}

/// They said that it counts only later, and not since that it is in their book.
fn waits(theirs: &[&str]) -> bool {
    theirs.iter().rposition(|t| not_final(t)).is_some_and(|i| !theirs[i + 1..].iter().any(|t| sentences(t).iter().any(|s| they_booked::says(s) == Some(true))))
}

/// Their words that settle it say so of this very one: more than "good" or "one moment", and
/// no question. `lines`: what each side said, `line`: the one of theirs (from 0) with `quote`.
fn settles(visit: &Visit, lines: &[(bool, &str)], line: usize, quote: &str, at: Option<NaiveDateTime>, wanted: &[NaiveDate], h: &Heard<'_>) -> bool {
    let fold = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (whole, words) = (lines[line].1, fold(quote));
    let booked = |s: &String| they_booked::says(s) == Some(true);
    let quoted = |s: &String| {
        let s = fold(s);
        !s.is_empty() && (s.contains(&words) || words.contains(&s))
    };
    // A caption may write what they state as a question ("¿Cita confirmada para el viernes a
    // las 3? Que tenga un buen día. Adiós."): where it says itself that it is put down, and
    // they take leave after it in the same breath and ask nothing more, they wait for no
    // answer, and it is what they state. Any other question with a goodbye after it is still
    // one ("¿Quiere que le apunte mañana a las 15:00? Tengo que colgar. Adiós.").
    let all = sentences(whole);
    let leaves = all.last().is_some_and(|s| !asks(s)) && all.iter().rposition(|s| asks(s)).is_some_and(|q| all[q + 1..].iter().any(|s| crate::agreed::took_leave(s)));
    // "It is in our book, and what is the name?" has both in one sentence.
    let stated = |s: String| match asks(&s) {
        true if leaves => Some(s.replace(['?', '？', '؟', '¿'], "")).filter(booked),
        true => s.rfind(['，', ',', '、', '،']).map(|i| s[..i].to_string()).filter(booked),
        false => Some(s),
    };
    let said: Vec<String> = sentences(whole).into_iter().filter(&quoted).filter_map(stated).filter(&quoted).collect();
    let hour = |t: &str| at.is_some_and(|at| says_hour(t, at) || names_hour_there(t, at));
    let cancel = visit.kind == VisitKind::Cancel;
    if said.is_empty() || goes_to_look(whole, at) || (cancel && said.iter().all(|s| negates(s) && names_term(s))) {
        return false;
    }
    let before = |keep: &dyn Fn(&str) -> bool| lines[..line].iter().any(|(theirs, t)| !*theirs && keep(t));
    // "Three is free", with nobody saying that it is booked.
    let holds = || lines[line + 1..].iter().rfind(|(theirs, _)| *theirs).is_some_and(|(_, t)| has_any(t, HOLDS));
    let names_day = |t: &str| h.place.days_named(t).iter().any(|d| wanted.contains(d));
    match visit.kind {
        VisitKind::Book => said.iter().any(|s| booked(s) || (hour(s) && !only_free(s) && !holds())),
        // The old one is off, and the new one is not in their book yet.
        VisitKind::Move => hour(quote) || (numbers(quote).is_empty() && !names_term(quote) && before(&hour)),
        VisitKind::Cancel => {
            let which = |t: &str| hour(t) || names_day(t) || (!numbers(t).is_empty() && numbers(t).iter().all(|n| known_numbers(&UniversalBrief { task: visit.when.clone(), ..Default::default() }, &[], None).contains(n)));
            // In a language whose words for it, for the days or the hours are not known here, the
            // model's reading stands.
            let unread = crate::urgency::read_language(whole).is_none_or(|r| !r.clear);
            let timeless = unread && !lines[..=line].iter().any(|(_, t)| !h.place.days_named(t).is_empty() || !numbers(t).is_empty());
            said.iter().any(|s| names_term(s) || booked(s) || which(s) || unread) && (wanted.is_empty() || !h.place.another_than(whole, wanted)) && (visit.when.trim().is_empty() || which(whole) || before(&which) || timeless)
        }
    }
}

/// `text` says no more than that a time is free.
fn only_free(text: &str) -> bool {
    has_any(text, FREE_THEN) && !has_any(text, GOODBYES) && !has_any(text, AWAITED)
}

/// They say that a time is free, in words that are not said of other things too.
pub(super) fn says_free(text: &str) -> bool {
    const OF_ANYTHING: &[&str] = &["可以", "works", "geht", "se puede", "可能です", "libre", "is open", "available", "disponible", "disponível"];
    FREE_THEN.iter().filter(|w| !OF_ANYTHING.contains(w)).any(|w| has_any(text, &[*w]))
}

/// All they said of it (`quote`, on `line`) is that the time is free, and the last they said is
/// "one moment": nothing is settled.
pub(super) fn left_at_free(b: &UniversalBrief, lines: &[&str], line: usize, quote: &str) -> bool {
    let theirs: Vec<&str> = lines[line - 1..].iter().map(|l| side_of(l)).filter(|(side, _)| *side == Side::Callee).map(|(_, t)| t).collect();
    let booked = theirs.iter().flat_map(|t| sentences(t)).any(|s| they_booked::says(&s) == Some(true));
    b.visit.as_ref().is_some_and(|v| v.kind == VisitKind::Book) && !b.commit_guard.owner_approved && !booked && only_free(quote) && theirs.last().is_some_and(|t| has_any(t, HOLDS))
}

/// What the two sides came to is another time, other people or, called off, another booking
/// than the errand's, by what was spoken of last before their words that settle it
/// (`confirmed`), where those name none. No answer of the owner's to anything else is a yes to it.
pub(super) fn came_to_another(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: &(usize, String)) -> bool {
    let (b, place) = (ctx.brief, &ctx.place);
    let Some(visit) = b.visit.as_ref().filter(|_| !b.only_asks) else { return false };
    let said = spoken(lines);
    let said: Vec<(bool, &str)> = said.iter().map(|(theirs, t)| (*theirs, t.as_str())).collect();
    let line = lines[..confirmed.0].iter().filter(|l| side_of(l).0 != Side::Other).count() - 1;
    if visit.kind == VisitKind::Cancel {
        let wanted = place.days_wanted(&visit.when, if b.task.trim().is_empty() { &b.public_task } else { &b.task });
        let known = known_numbers(b, ctx.owner_said, errand_at(b, visit, place));
        let small = |t: &str| numbers(t).into_iter().filter(|n| *n <= 31).collect::<Vec<u64>>();
        // "Would the day after do instead?" is another one they offer, where the owner was asked
        // about it and did not take it; else it may be the only one they see.
        let lang = Lang::parse_any(ctx.owner_lang).unwrap_or(Lang::En);
        let turned = ctx.owner_answered.iter().any(|qa| qa.split_once('\n').is_some_and(|(q, _)| hour_said(&q.to_lowercase()) || place.days_named(q).iter().any(|d| !wanted.contains(d))) && owner_took(&[], std::slice::from_ref(qa), lang).is_empty());
        let stated: Vec<String> = said[..=line].iter().map(|(theirs, t)| if *theirs && turned { sentences(t).into_iter().filter(|s| !asks(s)).collect() } else { t.to_string() }).collect();
        let last = stated.iter().rfind(|t| !small(t).is_empty() || !place.days_named(t).is_empty());
        // Where the day of the errand cannot be told here, no day they name is another one.
        return last.is_some_and(|t| (!wanted.is_empty() && place.another_than(t, &wanted)) || small(t).iter().any(|n| !known.contains(n)));
    }
    let of = |side: bool| said.iter().filter(|(theirs, _)| *theirs == side).map(|(_, t)| *t).collect::<Vec<&str>>();
    let Some((_, _, DayRead::At(at))) = event_day(lines, v.get("event"), place, &place.shifts(&of(true), &of(false))) else { return false };
    let own = party(b).map_or_else(|| own_counts(b, visit, ctx.owner_said), |n| vec![n]);
    let named = says_hour(said[line].1, at) || names_hour_there(said[line].1, at);
    let table = said[..=line].iter().rev().filter(|(theirs, _)| *theirs).map(|(_, t)| people(t)).find(|n| !n.is_empty()).unwrap_or_default();
    (!named && another_hour(visit.kind, &said[..line], at, &known_numbers(b, ctx.owner_said, Some(at)), &ctx.place)) || (!own.is_empty() && table.iter().any(|n| *n > 1 && !own.contains(n)))
}
/// What each side said, true: theirs, [without_places].
fn spoken(lines: &[&str]) -> Vec<(bool, String)> {
    lines.iter().map(|l| side_of(l)).filter(|(side, _)| *side != Side::Other).map(|(side, t)| (side == Side::Callee, without_places(t))).collect()
}

/// A condition of the errand (`need`) is borne out: in their words (`theirs`), or by the
/// lines the model names for it; what the visit is for ("the family doctor") only has to
/// have been told them before the words that settle it (`confirmed`).
fn shown(v: &Value, lines: &[&str], theirs: &[&str], confirmed: &(usize, String), need: &str) -> bool {
    let like = |a: &str, b: &str| {
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        plain(a) == plain(b)
    };
    // The simple errand: in what they say as they put it down. "The seat by the window is
    // gone" has the words too, and not every "not" is known here.
    let settled = spoken(&lines[confirmed.0 - 1..]);
    let settled: Vec<&str> = settled.iter().filter(|(theirs, _)| *theirs).map(|(_, t)| t.as_str()).collect();
    let theirs = if super::simple::on() { &settled[..] } else { theirs };
    let in_words = theirs.iter().any(|t| sentences(t).iter().any(|s| !asks(s) && !negates(s) && has_words(&s.to_lowercase(), &need.to_lowercase())));
    in_words || v["as_asked"]["needs"].as_array().into_iter().flatten().filter(|n| n["need"].as_str().is_some_and(|s| like(s, need))).any(|n| evidence(lines, Some(n), Side::Callee).is_some() || (n["what_for"] == true && evidence(lines, Some(n), Side::Ai).is_some_and(|(at, _)| at < confirmed.0)))
}

/// The conditions of the errand that nothing bears out ([`shown`]), as [`done_as_asked`]
/// holds a visit to them.
pub(super) fn needs_unmet(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: &(usize, String)) -> Vec<String> {
    let b = ctx.brief;
    let Some(visit) = b.visit.as_ref().filter(|_| !b.only_asks) else { return Vec::new() };
    let said = spoken(lines);
    let theirs: Vec<&str> = said.iter().filter(|(theirs, _)| *theirs).map(|(_, t)| t.as_str()).collect();
    needs_of(b, visit).into_iter().filter(|need| !shown(v, lines, &theirs, confirmed, need)).collect()
}

/// What came of the call is just what the errand asked for: the model that read it says so
/// (`v`), and nothing in the words says otherwise. `confirmed`: the line and the words of
/// theirs that settle it. Err: what does not hold, for the log.
pub(super) fn done_as_asked(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: &(usize, String)) -> Result<(), &'static str> {
    let b = ctx.brief;
    let Some(visit) = b.visit.as_ref().filter(|_| !b.only_asks && !ai_may_decide()) else { return Err("the errand is no single visit") };
    let cancels = visit.kind == VisitKind::Cancel;
    let hold = |is: bool, what: &'static str| if is { Ok(()) } else { Err(what) };
    hold(!bound(b), "the errand has a limit")?;
    let since = |key: &str| evidence(lines, v.get(key), Side::Callee).is_some_and(|(at, _)| at >= confirmed.0);
    let any = |key: &str, field: &str| v.get(key).and_then(Value::as_array).into_iter().flatten().any(|x| x.get(field).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()));
    let fee = v.get("commitments").and_then(Value::as_array).into_iter().flatten().any(|c| c.get("kind").and_then(Value::as_str) == Some("fee"));
    let differs = v["as_asked"]["differs"].as_str();
    // "No window seat, as the owner allowed": what they said they can do without.
    let only_a_wish = differs.is_some_and(|d| !is_nothing(d)) && (super::simple::of_a_wish(visit, differs.unwrap_or_default()) || super::simple::of_the_open_hour(b, visit, v, differs.unwrap_or_default()));
    hold((v["as_asked"]["same"] == true && differs.is_some_and(is_nothing)) || only_a_wish, "the model says that something differs")?;
    hold(cancels || b.commit_guard.refused.is_empty(), "the owner said no to an offer")?;
    hold(!since("waits_for_us"), "they wait for us")?;
    hold(!since("refused") && !since("not_placed"), "they did not put it down")?;
    hold(!any("added", "what") && !fee, "they added something")?;
    let said = spoken(lines);
    let said: Vec<(bool, &str)> = said.iter().map(|(theirs, t)| (*theirs, t.as_str())).collect();
    let quote = without_places(&confirmed.1);
    let theirs: Vec<&str> = said.iter().filter(|(theirs, _)| *theirs).map(|(_, t)| *t).collect();
    let line = lines[..confirmed.0].iter().filter(|l| side_of(l).0 != Side::Other).count() - 1;
    let since_then: Vec<&str> = said[line..].iter().filter(|(theirs, _)| *theirs).map(|(_, t)| *t).collect();
    hold(!theirs.iter().any(|t| costs(t)), "they named money or a charge")?;
    hold(!waits(&theirs) && !since_then.iter().any(|t| not_final(t)), "it counts only later")?;
    hold(!came_to_another(v, lines, ctx, confirmed), "they came to another time or number")?;
    hold(needs_of(b, visit).iter().all(|need| shown(v, lines, &theirs, confirmed, need)), "a condition of the errand was not confirmed")?;
    let of = |side: bool| said.iter().filter(|(theirs, _)| *theirs == side).map(|(_, t)| *t).collect::<Vec<&str>>();
    let shifts = ctx.place.shifts(&of(true), &of(false));
    let heard = Heard { place: &ctx.place, lines: &said, said: ctx.owner_said, answered: ctx.owner_answered, lang: Lang::parse_any(ctx.owner_lang).unwrap_or(Lang::En) };
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let wanted = ctx.place.days_wanted(&visit.when, task);
    if cancels {
        hold(still_off(&heard), "the owner wants something else now")?;
    }
    let nothing_else = |at: Option<NaiveDateTime>| {
        let mut known = known_numbers(b, ctx.owner_said, at);
        known.extend(theirs.iter().copied().chain([said[line].1]).flat_map(|t| pieces_of_the_phone(b, t)));
        hold(!theirs.iter().any(|t| others_counted(b, visit, ctx.owner_said, t, &known)), "they spoke of another number")?;
        hold(cancels || !numbers(said[line].1).iter().any(|n| !known.contains(n)), "a number the owner never gave")?;
        hold(settles(visit, &said, line, &quote, at, &wanted, &heard), "their words do not settle it")
    };
    match event_day(lines, v.get("event"), &ctx.place, &shifts) {
        Some((_, _, DayRead::At(at))) if !cancels => {
            // The owner has said yes to another time since.
            let other = b.commit_guard.owner_approved && b.commit_guard.agreed.as_ref().and_then(|a| parse_local(&a.time_local)).is_some_and(|t| t != at);
            // Another time said where it was settled, or after it.
            // "Tomorrow" is counted from the day it is there.
            // A year or a number plate the owner gave is no day and no hour of theirs ("the
            // Yaris 2018, Friday at three" was another hour than three).
            let long = super::verdict::owners_long(ctx);
            let ats = room(b, visit, at, Reads::Result);
            let beyond = |t: &str| {
                let t = super::verdict::without_long(t, &long);
                ctx.place.today_there().map_or_else(|| crate::booking::names_beyond(&t, &ats), |today| crate::booking::names_beyond_on(&t, &ats, today))
            };
            let gone = since_then[1..].iter().any(|t| takes_off(t, Some(at)) || beyond(t)) || (visit.kind == VisitKind::Book && beyond(since_then[0]));
            let short: Vec<(bool, String)> = said.iter().map(|(theirs, t)| (*theirs, super::verdict::without_long(t, &long))).collect();
            let short: Vec<(bool, &str)> = short.iter().map(|(theirs, t)| (*theirs, t.as_str())).collect();
            hold(!other && !gone && !ctx.place.another_day(&short, at), "another day or hour")?;
            nothing_else(Some(at))?;
            hold(time_fits(b, visit, &heard, at, Reads::Result), "not the day and the hour asked for")
        }
        _ if cancels => nothing_else(errand_at(b, visit, &ctx.place)),
        Some(_) => Err("nobody said for which day"),
        None => Err("no day and hour in the result"),
    }
}

/// The AI, or the model that read the call, names nothing that is different.
pub(super) fn is_nothing(differs: &str) -> bool {
    matches!(differs.trim().trim_end_matches('.').to_lowercase().as_str(), "" | "none" | "n/a" | "-")
}
