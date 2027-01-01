// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What came of a call that is over is ruled on once: whether it is done, what the lines say
//! and the entry for the calendar go by one reading, never each by its own. (Of 96 simulated
//! calls 53 told the owner something that was not so: an appointment made at the very hour
//! asked for was "not the time you asked for", a yes the owner typed counted for the calendar
//! and not for the result, and a result that was done had no entry.)
//!
//! Three things are ruled on: what the other side did, what the owner allowed, and whether
//! the two came together. Here: the day and the hour that were put down and how they stand
//! to the owner ([`time_leave`], [`settled_event`], [`hour_theirs`], [`their_day`]); whether
//! the owner's yes and their word met ([`met`]); what of the model's list of additions is
//! within the owner's yes ([`within_yes`]); what they hold of the owner's number and name
//! ([`number_held`], [`name_held`]); and the one conclusion all that is written goes by
//! ([`Standing::ruling`]). The yes to a price and what the AI took on are still read where
//! the result is checked ([`super::universal::parse_and_verify_outcome`]) and handed in.
//!
//! The call's own record of what the owner said yes to ([`super::consent`]) goes before any
//! reading of their words where there is one ([`by_record`]): whether anything of theirs
//! needed a yes and has it, and the amounts they said yes to. With none (the voice floor
//! off, or Bageo started again since the call) their words are read as before.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use serde_json::{json, Value};

use super::as_asked::{self, Heard, Reads};
use super::as_said;
use super::call_days::DayRead;
use super::consent::{Event, Leave, Reply};
use super::universal::{event_day, evidence, money_mentions, numbers_in, numbers_said, outside_part_asked, parse_local, says_hour, sentences, settled, side_of, time_within, LimitRule, Side, VerifyCtx, VisitKind, MILLI};
use crate::appointments::said_day;
use crate::locale::Lang;
use crate::said_number::{self, Own};

/// How the day and the hour that were put down stand to the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimeLeave {
    /// The errand asks for just that.
    Asked,
    /// The owner said yes to this very day and hour on the call.
    Took,
    /// Words of the owner's on the call name it.
    Named,
    /// The errand sets no time that it goes against.
    Free,
    /// Another one than the owner asked for, and no word of theirs for it.
    Other,
    /// It was over already when they spoke.
    Past,
}

impl TimeLeave {
    /// It is the owner's to look at before anything counts.
    pub(super) fn open(self) -> bool {
        matches!(self, TimeLeave::Other | TimeLeave::Past)
    }

    /// The owner's own, whatever the errand had first: no limit of the errand is held against it.
    pub(super) fn owners(self) -> bool {
        matches!(self, TimeLeave::Asked | TimeLeave::Took | TimeLeave::Named)
    }

    /// A yes of the owner's on the call to what was put down.
    pub(super) fn is_yes(self) -> bool {
        self == TimeLeave::Took
    }
}

/// What each side said in `lines`, true: theirs.
fn spoken<'a>(lines: &[&'a str]) -> Vec<(bool, &'a str)> {
    lines.iter().copied().map(side_of).filter(|(side, _)| *side != Side::Other).map(|(side, t)| (side == Side::Callee, t)).collect()
}

/// How `at`, the day and the hour of what they put down, stands to the owner. `took`: the
/// owner's words on the call and the cards they said yes to; `asked`: it is done just as
/// the errand asked.
pub(super) fn time_leave(ctx: &VerifyCtx<'_>, lines: &[&str], took: &[String], asked: bool, at: NaiveDateTime) -> TimeLeave {
    let (b, place, guard) = (ctx.brief, &ctx.place, &ctx.brief.commit_guard);
    // Nobody can come to an hour that is gone, whoever asked for it.
    if !b.only_asks && place.sure && place.now.is_some_and(|now| at <= now) {
        return TimeLeave::Past;
    }
    let said = spoken(lines);
    let heard = Heard { place, lines: &said, said: ctx.owner_said, answered: ctx.owner_answered, lang: Lang::parse_any(ctx.owner_lang).unwrap_or(Lang::En) };
    let approved = guard.owner_approved && guard.agreed.as_ref().and_then(|a| parse_local(&a.time_local)) == Some(at);
    if approved || (!b.only_asks && as_asked::owner_takes(&heard, at)) {
        return TimeLeave::Took;
    }
    let named = took.iter().any(|t| place.names_time(t, at) && says_hour(t, at));
    let task = &joined_days(if b.task.trim().is_empty() { &b.public_task } else { &b.task });
    let own = !b.only_asks && !asked;
    let hour = at.format("%Y-%m-%dT%H:%M").to_string();
    let set: Vec<Option<bool>> = b.limits.iter().filter_map(|l| if let LimitRule::Time { local, window_end, .. } = &l.kind { Some(time_within(&hour, local, window_end)) } else { None }).collect();
    // Another hour than each one that was set.
    let outside = place.now.is_some() && !set.is_empty() && set.iter().all(|within| *within == Some(false));
    let other_hour = own && !guard.owner_approved && (outside || as_asked::another_hour_asked(b, at));
    // The simple errand with no visit read from it: an hour the errand does not name is not
    // the one it asks for ("seven, or else eight", and they put down nine).
    let said_own = |at: NaiveDateTime| crate::booking::names_time(task, at) || crate::agreed::names_hour_there(task, at);
    let other_hour = other_hour || (super::simple::on() && own && b.visit.is_none() && set.is_empty() && !said_own(at) && (0..48).filter_map(|n| at.date().and_hms_opt(n / 2, n % 2 * 30, 0)).any(said_own));
    if (own && place.not_the_day_asked(task, took, at.date())) || (!named && (outside_part_asked(b, Some(at)) || other_hour)) {
        TimeLeave::Other
    } else if asked {
        TimeLeave::Asked
    } else if named {
        TimeLeave::Named
    } else {
        TimeLeave::Free
    }
}

/// The entry of a visit where the model that read the call gave none that their words bear
/// out: the one time the errand asks for, or the one the owner said yes to, where a line of
/// theirs from the words that settle it on (`confirmed`) has its hour, none of them names
/// another hour and the last day named is no other. The program's own reading, on that line
/// of theirs.
pub(super) fn settled_event(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: Option<&(usize, String)>) -> Option<Value> {
    let (b, place, guard) = (ctx.brief, &ctx.place, &ctx.brief.commit_guard);
    let visit = b.visit.as_ref().filter(|w| !b.only_asks && w.kind != VisitKind::Cancel)?;
    let (from, _) = confirmed?;
    let said = spoken(lines);
    let of = |side: bool| said.iter().filter(|(theirs, _)| *theirs == side).map(|(_, t)| *t).collect::<Vec<&str>>();
    if matches!(event_day(lines, v.get("event"), place, &place.shifts(&of(true), &of(false))), Some((_, _, DayRead::At(_)))) {
        return None;
    }
    let yes_to = guard.agreed.as_ref().filter(|_| guard.owner_approved).and_then(|a| parse_local(&a.time_local));
    let times = yes_to.map_or_else(|| as_asked::times_read(b, visit, place, Reads::Result), |t| vec![t]);
    let today = place.today_there()?;
    let theirs = || lines.iter().enumerate().skip(from - 1).filter(|(_, l)| side_of(l).0 == Side::Callee).map(|(i, l)| (i + 1, side_of(l).1));
    // Every number of theirs from there on is one the owner gave or one of that time: "three
    // is gone, I put you down for half past four" has the hour and is another one.
    let facts = b.public_facts.pairs().into_iter().map(|(_, v)| v).collect::<Vec<_>>().join("\n");
    let own = numbers_in(&format!("{}\n{}\n{facts}\n{}", b.task, b.public_task, ctx.owner_said.join("\n")));
    // A year or a number plate the owner gave is no hour either.
    let long = owners_long(ctx);
    let short = |words: &str| without_long(words, &long);
    let only_it = |at: NaiveDateTime| {
        let of_it = [at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 }, at.minute(), at.day(), at.month(), at.year().unsigned_abs()].map(|n| i128::from(n) * MILLI);
        theirs().all(|(_, words)| numbers_in(words).iter().all(|n| own.contains(n) || of_it.contains(n)) && !crate::booking::names_beyond_on(&short(words), &[at], today))
    };
    let says = |words: &str, at: NaiveDateTime| says_hour(words, at) || crate::agreed::names_hour_there(words, at);
    let mut found = times.iter().filter(|at| only_it(**at)).filter_map(|at| theirs().find(|(_, words)| says(words, *at)).map(|(line, words)| (line, words, *at)));
    let (line, words, at) = found.next()?;
    if found.next().is_some() || place.another_day(&said, at) {
        return None;
    }
    let title = v.get("event").and_then(|e| e.get("title")).cloned().unwrap_or_else(|| json!(""));
    Some(json!({"line": line, "quote": words, "start": at.format("%Y-%m-%dT%H:%M").to_string(), "tz": "", "title": title}))
}

/// The hour of the entry is theirs: a line of theirs names it, or they say themselves that
/// it is put down, or the words of theirs that settle it answer the AI's line that names it.
/// An hour only the AI said, lines before, with other things asked and answered since, is
/// none they took (a clinic that said "have her come tomorrow, I will take the name and the
/// number" was written up as having confirmed ten o'clock).
pub(super) fn hour_theirs(lines: &[&str], at: NaiveDateTime, counts: &[u32], confirmed: Option<&(usize, String)>, booked: bool) -> bool {
    let names = |words: &str| as_said::hour_heard(&[words], at, counts) == as_said::Heard::Yes;
    if booked || lines.iter().map(|l| side_of(l)).any(|(side, words)| side == Side::Callee && names(words)) {
        return true;
    }
    let Some((line, _)) = confirmed else { return false };
    lines[..line.saturating_sub(1)].iter().rev().map(|l| side_of(l)).find(|(side, _)| *side == Side::Ai).is_some_and(|(_, words)| names(words))
}

/// "聽晚", "聽朝": tomorrow night and tomorrow morning as Cantonese joins them, which the
/// list of day words has only apart ("聽日").
fn joined_days(words: &str) -> String {
    words.replace("聽晚", "聽日晚").replace("聽朝", "聽日朝")
}

/// The day their own words put it down for, against the owner's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TheirDay {
    /// None of the owner's days: that day, and their words.
    Other(NaiveDate, String),
    /// They name a day, and the errand's own does not read here: theirs, and their words,
    /// for the owner to hold against what they asked.
    Unread(NaiveDate, String),
}

/// [`TheirDay`]: the last day their words name from the line that settles it on, with those
/// words. None where they name a day of the owner's too, or no day that reads, with no clock
/// of theirs, and for anything but one visit to be made or moved. (A table asked for
/// tomorrow night was put down for tonight, and the result said tomorrow.)
pub(super) fn their_day(ctx: &VerifyCtx<'_>, lines: &[&str], confirmed: Option<&(usize, String)>) -> Option<TheirDay> {
    let (b, place) = (ctx.brief, &ctx.place);
    let today = place.now.filter(|_| place.sure)?.date();
    let (from, _) = confirmed?;
    // One visit on one day: a stay of several nights or a delivery names other days of its own.
    let visit = b.visit.as_ref().filter(|w| !b.only_asks && w.kind != VisitKind::Cancel)?;
    let own = joined_days(&format!("{}\n{}\n{}\n{}", b.task, b.public_task, ctx.owner_said.join("\n"), ctx.owner_answered.join("\n")));
    let mut wanted = place.own_days(&own);
    let set = b.limits.iter().filter_map(|l| if let LimitRule::Time { local, .. } = &l.kind { parse_local(local) } else { None });
    wanted.extend(set.chain(as_asked::times_read(b, visit, place, Reads::Result)).chain(b.commit_guard.agreed.as_ref().and_then(|a| parse_local(&a.time_local))).map(|t| t.date()));
    let theirs: Vec<(Vec<NaiveDate>, &str)> =
        lines.iter().skip(from.saturating_sub(1)).map(|l| side_of(l)).filter(|(side, _)| *side == Side::Callee).map(|(_, words)| (said_day::days_of(words, today), words)).filter(|(days, _)| !days.is_empty()).collect();
    if theirs.iter().any(|(days, _)| days.iter().any(|d| wanted.contains(d))) {
        return None;
    }
    let (days, words) = theirs.last()?;
    let (day, words) = (*days.last()?, words.trim().to_string());
    if wanted.is_empty() {
        return (!visit.when.trim().is_empty()).then_some(TheirDay::Unread(day, words));
    }
    Some(TheirDay::Other(day, words))
}

/// The model's entry where its quote is not on the line it gives letter for letter: that
/// line is the very one of theirs that settles it, the quote has no number that the line
/// has not, and most of it is there. With the words that settle it for its quote. (They
/// said "ਪੱਕੀ ਹੋ गई ਹੈ", one word in another writing; the model wrote it out in Gurmukhi,
/// and a visit that was done at the hour the owner had said yes to had no entry.)
pub(super) fn entry_on_their_line(v: &Value, lines: &[&str], confirmed: Option<&(usize, String)>) -> Option<Value> {
    let event = v.get("event").filter(|e| e.is_object() && evidence(lines, Some(e), Side::Callee).is_none())?;
    let (line, quote) = confirmed?;
    let on = event.get("line").and_then(|n| n.as_u64().or_else(|| n.as_str()?.trim().trim_start_matches(['L', 'l']).parse().ok()))?;
    let theirs = side_of(lines.get(line.checked_sub(1)?)?).1;
    let written = event.get("quote").and_then(Value::as_str).unwrap_or_default();
    let words: Vec<&str> = written.split_whitespace().collect();
    let there = words.iter().filter(|w| theirs.contains(**w)).count();
    let numbers = numbers_in(theirs);
    if usize::try_from(on).ok() != Some(*line) || words.len() < 3 || there * 4 < words.len() * 3 || numbers_in(written).iter().any(|n| !numbers.contains(n)) {
        return None;
    }
    let mut event = event.clone();
    event["quote"] = json!(quote);
    Some(event)
}

/// Something the model lists as put on top of the owner's yes is none where their line with
/// it names the very amount the owner said yes to, as its largest number, and no other
/// price: it is in what they agreed to (the fish in place of the chicken, at the 520 of the
/// card, was "something they want to add" that the owner "had not agreed to").
pub(super) fn within_yes(line: &str, yes_numbers: &[i128]) -> bool {
    let prices: Vec<i128> = money_mentions(line).iter().flat_map(|m| numbers_in(m)).collect();
    numbers_said(line).into_iter().max().is_some_and(|most| yes_numbers.contains(&most)) && prices.iter().all(|n| yes_numbers.contains(n))
}

// ---------------------------------------------------------------- the owner's yes, by the call's record

/// What the call's own record says of the owner's yes.
#[derive(Debug, Clone, Default)]
pub(super) struct ByRecord {
    /// None: there is no record, and their words are read as before.
    pub leave: Option<Leave>,
    /// The amounts they said yes to by name and did not take back.
    pub amounts: Vec<i128>,
    /// A yes of theirs is in it: one pressed on a card, or one to an amount by name.
    pub yes_given: bool,
}

impl ByRecord {
    /// Nothing of theirs needed the owner's yes, or all that did has it.
    pub(super) fn covers(&self) -> bool {
        matches!(self.leave, Some(Leave::Free | Leave::Yes))
    }

    /// The owner said yes to what they named or offered: the record comes to a yes, and a
    /// yes of theirs is in it. An answer to a question about something else is none, however
    /// the record counts it (they were asked "is it the first visit?", said "the first", and
    /// "no refunds", which nobody had put to them, was written up as agreed and done).
    pub(super) fn said_yes(&self) -> bool {
        self.leave == Some(Leave::Yes) && self.yes_given
    }

    /// The owner said no to what they named or offered last.
    pub(super) fn refused(&self) -> bool {
        self.leave == Some(Leave::No)
    }

    /// The owner was asked and gave no yes: a no, or words to a card that are neither.
    pub(super) fn no_yes(&self) -> bool {
        matches!(self.leave, Some(Leave::No | Leave::Unsettled))
    }
}

/// [`ByRecord`] of the call that is ruled on.
pub(super) fn by_record(ctx: &VerifyCtx<'_>) -> ByRecord {
    let given = |e: &Event| match e {
        Event::Answer { reply, yes, .. } => matches!(reply, Reply::Yes) || !yes.is_empty(),
        Event::OwnerSaid { yes, .. } => !yes.is_empty(),
        _ => false,
    };
    ctx.consent.map_or_else(ByRecord::default, |c| ByRecord { leave: Some(c.leave()), amounts: c.yes_amounts(), yes_given: c.events().iter().any(given) })
}

/// Their last words where they hold it though no word of theirs known here says so: the
/// AI named them one of the `prices` they had asked, and after it they name that price
/// again, ask nothing and take leave. Only by a record that has no plain no of the owner's
/// last. (Lunch boxes "at 520, cash on delivery, bye" were "not ordered".)
pub(super) fn left_holding(lines: &[&str], prices: &[i128], record: &ByRecord) -> Option<String> {
    if record.leave.is_none() || record.refused() {
        return None;
    }
    let said: Vec<(Side, &str)> = lines.iter().map(|l| side_of(l)).filter(|(side, _)| *side != Side::Other).collect();
    let (last, before) = (said.last()?, said.iter().rev().find(|(side, _)| *side == Side::Ai)?);
    let named = |words: &str| numbers_in(words).into_iter().find(|n| prices.contains(n));
    let holds = last.0 == Side::Callee && !last.1.contains(['?', '？', '؟']) && named(last.1).is_some() && named(last.1) == named(before.1) && crate::agreed::took_leave(last.1);
    holds.then(|| last.1.trim().to_string())
}

/// Their words where they left as if it stood though the owner had said no: by the record
/// the owner's last word to what they named or offered is a plain no, and the last line of
/// theirs takes leave with a sentence that names a day to come and asks nothing. That
/// sentence. (Lunch boxes at a price the owner had said no to: "520 for the five. They
/// will be there on time tomorrow. Bye." The result said "you have not agreed to that yet".)
pub(super) fn left_as_if_on(lines: &[&str], record: &ByRecord, today: Option<NaiveDate>) -> Option<String> {
    let today = today.filter(|_| record.refused())?;
    let last = lines.iter().map(|l| side_of(l)).filter(|(side, _)| *side == Side::Callee).map(|(_, words)| words).last()?;
    let to_come = |s: &String| !s.contains(['?', '？', '؟']) && said_day::days_of(s, today).iter().any(|d| *d >= today);
    sentences(last).into_iter().rev().find(to_come).filter(|_| crate::agreed::took_leave(last)).map(|s| s.trim().to_string())
}

/// The words of theirs that are to settle a visit only ask about it, or break off: a
/// sentence of that line asks and names the hour of the entry (`at`; with none, a day), and
/// nothing they state there or after it names that hour or says that it is put down. Or the
/// line ends inside the hour ("明日の15:"). A question that says itself that it is put down,
/// its mark aside, with their goodbye after it and nothing asked since, is what a caption
/// made of a statement ("¿Cita confirmada para el viernes a las 3? Adiós."); any other
/// question with a goodbye is still one ("Shall I put you down for tomorrow at 15:00? I have
/// to run, bye." was written up as booked). Whatever the model that read the call made of
/// it, and whatever the owner's yes: nobody answered them.
pub(super) fn only_asked(lines: &[&str], confirmed: &(usize, String), at: Option<NaiveDateTime>, today: Option<NaiveDate>) -> bool {
    let Some(line) = confirmed.0.checked_sub(1).and_then(|i| lines.get(i)).map(|l| side_of(l).1) else { return false };
    let asks = |s: &str| s.contains(['?', '？', '؟']);
    let names = |s: &str| match at {
        Some(at) => says_hour(s, at) || crate::agreed::names_hour_there(s, at),
        None => today.is_some_and(|day| !said_day::days_of(s, day).is_empty()),
    };
    let booked = |s: &str| super::they_booked::says(s.trim().trim_end_matches(['?', '？', '؟'])) == Some(true);
    let all = sentences(line);
    if !all.iter().any(|s| asks(s) && names(s)) {
        let cut = line.trim_end().strip_suffix([':', '：']).is_some_and(|head| head.ends_with(|c: char| c.is_numeric()));
        return cut && !all.iter().any(|s| booked(s));
    }
    let leaves = |i: usize| all.last().is_some_and(|s| !asks(s)) && all[i + 1..].iter().any(|s| crate::agreed::took_leave(s));
    // "It is in our book, and what is the name?" has both in one sentence.
    let before_it = |s: &str| s.rfind(['，', ',', '、', '،']).is_some_and(|i| booked(&s[..i]));
    if all.iter().enumerate().any(|(i, s)| asks(s) && (before_it(s) || (booked(s) && leaves(i)))) {
        return false;
    }
    let states = |s: &String| !asks(s) && (names(s) || booked(s));
    let after = lines[confirmed.0..].iter().map(|l| side_of(l)).filter(|(side, _)| *side == Side::Callee).flat_map(|(_, words)| sentences(words));
    !all.iter().any(states) && !after.into_iter().any(|s| states(&s))
}

/// The numbers of three figures and more that the owner gave for the call (a year, a
/// number plate, a phone number): said again by them, they are no day and no hour.
pub(super) fn owners_long(ctx: &VerifyCtx<'_>) -> Vec<String> {
    let b = ctx.brief;
    let facts = b.public_facts.pairs().into_iter().map(|(_, v)| v).collect::<Vec<_>>().join("\n");
    let own = numbers_in(&format!("{}\n{}\n{facts}\n{}", b.task, b.public_task, ctx.owner_said.join("\n")));
    own.iter().filter(|n| **n % MILLI == 0 && **n >= 100 * MILLI).map(|n| (n / MILLI).to_string()).collect()
}

/// `words` without the numbers `long` ([`owners_long`]).
pub(super) fn without_long(words: &str, long: &[String]) -> String {
    long.iter().fold(words.to_string(), |text, n| text.replace(n.as_str(), " "))
}

// ---------------------------------------------------------------- whether the two met

/// What is read of the call before it is asked whether the two sides came together.
pub(super) struct Sides<'a> {
    pub v: &'a Value,
    pub lines: &'a [&'a str],
    /// Their words that settle it, and what the model makes of them.
    pub confirmed: Option<&'a (usize, String)>,
    pub accepted: bool,
    /// The lines on which the AI took something.
    pub taken: Vec<usize>,
    /// The owner agreed to it, and said yes to this very thing on the call.
    pub agreed: bool,
    pub said_yes_to_it: bool,
    /// It is done just as the errand asked.
    pub asked: bool,
    /// The owner's yes was to another offer.
    pub gone: bool,
    pub over: bool,
    pub without_yes: bool,
    pub still_open: bool,
    /// The AI asked them last to wait with it; `told_to_wait`: also where the owner said yes since.
    pub held_back: bool,
    pub told_to_wait: bool,
    /// What only asks has its answer, or a price.
    pub told: bool,
    /// Their own words that it is put down.
    pub booked: Option<&'a str>,
    pub day_read: Option<(usize, NaiveDateTime, DayRead)>,
    pub hour_unsaid: bool,
}

/// Whether what the owner allowed and what they did came together.
pub(super) struct Met {
    /// Their words where they still wait for a word of ours, or where no time is set.
    pub waiting: Option<(usize, String)>,
    /// They answered what was asked and wait for something else.
    pub told_and_waits: Option<(usize, String)>,
    pub awaited: bool,
    /// The owner agreed to it and they have it down: done, whatever the model made of it.
    pub now_done: bool,
    /// The owner's yes got no word back.
    pub unheard: bool,
    /// They turned down the time the AI gave.
    pub turned_down: bool,
    /// They had it down, whatever came of the owner's yes.
    pub held: bool,
}

/// Whether the two sides met, and what that makes of `outcome` and `reason`.
pub(super) fn met(ctx: &VerifyCtx<'_>, s: &Sides<'_>, outcome: &mut String, reason: &mut String) -> Met {
    let (b, guard) = (ctx.brief, &ctx.brief.commit_guard);
    let open = |reason: &str| matches!(reason, "" | "missing_evidence" | "owner_unanswered");
    // Done in their own words, no offer on the table: what the owner said last was
    // about something else ("no other date" to a clinic that had cancelled).
    let settled_before = outcome.as_str() == "done" && s.accepted && s.taken.is_empty() && !guard.owner_approved && guard.quote_revision == 0;
    let ordered = !settled_before && (guard.owner_approved || (s.agreed && (s.accepted || !s.taken.is_empty())));
    let waits = outcome.as_str() == "need_owner" && !s.without_yes && !s.still_open && open(reason.as_str());
    // They still wait for a word of ours, and said nothing after it that settles it.
    let waiting = evidence(s.lines, s.v.get("waits_for_us"), Side::Callee).filter(|(at, _)| s.confirmed.is_none_or(|(line, _)| line <= at));
    let waits_on = waiting.is_some();
    // The time the AI gave was refused, or nobody said for which day: nothing is set yet.
    let turned_down = evidence(s.lines, s.v.get("refused"), Side::Callee)
        .filter(|(at, _)| s.day_read.is_some_and(|(_, given, _)| !s.lines[*at..].iter().any(|l| side_of(l).0 == Side::Callee && says_hour(side_of(l).1, given))))
        .is_some();
    let no_time = !b.only_asks && (turned_down || s.hour_unsaid || matches!(s.day_read, Some((_, _, DayRead::Unsaid))));
    let waiting = waiting.or_else(|| (s.held_back || no_time).then(|| s.confirmed.cloned().unwrap_or_default())).filter(|_| settled(outcome.as_str()) && !s.without_yes);
    let told_and_waits = waiting.clone().filter(|_| b.only_asks && s.told);
    let waiting = waiting.filter(|_| told_and_waits.is_none());
    if told_and_waits.is_some() {
        *outcome = "need_owner".into();
        *reason = "owner_unanswered".into();
    }
    let awaited = waiting.is_some();
    // They had put it down before the owner's yes, and the AI told them nothing since:
    // booked, and agreed to.
    let booked_at = s.booked.and_then(|words| s.lines.iter().rposition(|l| side_of(l).0 == Side::Callee && l.contains(words)));
    let already = !awaited && !s.over && !s.still_open && !s.told_to_wait && guard.owner_approved && booked_at.is_some_and(|at| !s.taken.iter().any(|line| *line > at + 1));
    // The owner agreed to it and they have it down: done, whatever the AI said of it since.
    let settles = already || (s.said_yes_to_it && !s.without_yes && !s.gone && !awaited && !s.over && !s.still_open && !ctx.yes_unheard && !waits_on && !b.only_asks);
    let now_done = settles && s.accepted && !no_time && outcome.as_str() == "need_owner" && open(reason.as_str());
    if now_done {
        *outcome = "done".into();
        reason.clear();
    }
    // The owner's yes got no word back: nobody knows that it was heard.
    let unheard = awaited || (!already && !s.asked && ctx.yes_unheard && ordered && !b.only_asks && (settled(outcome.as_str()) || waits));
    if unheard {
        *outcome = "need_owner".into();
        *reason = "missing_evidence".into();
    }
    // By their own words only: the model has had an offer they only asked about as taken.
    Met { waiting, told_and_waits, awaited, now_done, unheard, turned_down, held: s.booked.is_some() }
}

// ---------------------------------------------------------------- the one conclusion

/// What came of the call, for all that is written of it: the line above the result, the
/// lines below it and what is left to answer go by this, never each by a reading of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ruling {
    /// The lines of the model that read the call stand, as checked.
    AsRead,
    /// They put it down themselves, and the owner has said yes to nothing.
    TheirsNoYes,
    /// The AI took it, and the owner has said yes to nothing.
    TakenNoYes,
    /// More, dearer or at another time than the owner said yes to.
    BeyondYes,
    /// They wait for a word of ours, or no time is set.
    Awaited,
    /// The owner's yes went out and no word of theirs came back. `held`: they had it down.
    YesUnheard { held: bool },
    /// The model has it done, and no word of theirs bears that out.
    Unconfirmed,
    /// They agreed to all of the owner's message.
    MessageTaken,
    /// Done as the errand asked, where the model has it wait for the owner.
    AsAsked,
    /// They say that it is put down, and the model's lines have it not (`after_all`) or leave it out.
    TheyHold { after_all: bool },
    /// The owner agreed and they have it down.
    Settled,
    /// The AI never told them, or (`asked_back`) they asked something back.
    NotPassedOn { asked_back: bool },
    /// They have it down and nothing of theirs waits for a yes, but one thing the errand
    /// asked for is not so.
    ButFor,
    /// They left with it at the price the AI named them, where the model has it not placed.
    LeftWithIt,
    /// They have it down for another day than the owner's ([`TheirDay::Other`]).
    OtherDay,
    /// The owner said no, and they left as if it stood ([`left_as_if_on`]).
    RefusedButOn,
}

/// What the ruling is made from, each read once.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Standing {
    // What they did.
    pub accepted: bool,
    /// The model has it done and no words of theirs settle it.
    pub unconfirmed: bool,
    pub put_down: bool,
    pub booked_after_all: bool,
    /// They hold it and the model's lines leave that out.
    pub not_told: bool,
    // What the owner allowed.
    pub without_yes: bool,
    /// The AI took something.
    pub took: bool,
    pub still_open: bool,
    /// Done as the errand asked though the model has it open.
    pub as_asked: bool,
    // Whether the two met.
    pub awaited: bool,
    pub unheard: bool,
    pub held: bool,
    pub now_done: bool,
    /// A message: all of it agreed to and no price; never told; asked back.
    pub message_taken: bool,
    pub never_told: bool,
    pub asked_back: bool,
    /// By the call's record no yes is missing, and something is not as the errand asked.
    pub but_for: bool,
    /// [`left_holding`], where the model has it not placed.
    pub left_with_it: bool,
    /// They have it down, for a day that is none of the owner's.
    pub other_day: bool,
    /// [`left_as_if_on`].
    pub refused_but_on: bool,
}

impl Standing {
    pub(super) fn ruling(&self) -> Ruling {
        if self.refused_but_on {
            Ruling::RefusedButOn
        } else if self.without_yes && !self.took && (self.put_down || !self.accepted) {
            Ruling::TheirsNoYes
        } else if self.without_yes {
            Ruling::TakenNoYes
        } else if self.still_open {
            Ruling::BeyondYes
        } else if self.awaited {
            Ruling::Awaited
        } else if self.unheard {
            Ruling::YesUnheard { held: self.held }
        } else if self.unconfirmed {
            Ruling::Unconfirmed
        } else if self.other_day {
            Ruling::OtherDay
        } else if self.but_for {
            Ruling::ButFor
        } else if self.left_with_it {
            Ruling::LeftWithIt
        } else if self.message_taken {
            Ruling::MessageTaken
        } else if self.as_asked {
            Ruling::AsAsked
        } else if self.booked_after_all || self.not_told {
            Ruling::TheyHold { after_all: self.booked_after_all }
        } else if self.now_done {
            Ruling::Settled
        } else if self.never_told || self.asked_back {
            Ruling::NotPassedOn { asked_back: self.asked_back }
        } else {
            Ruling::AsRead
        }
    }
}

// ---------------------------------------------------------------- what they hold of the owner

/// What they hold of the owner's number, by what was said of it on the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NumberHeld {
    /// It was never said whole on the call.
    NotGiven,
    /// The AI gave it, and they never said it back.
    NotReadBack,
    /// The last they said of it was right, or the AI put it right and they spoke after that.
    Right,
    /// The last that was said of it had a digit or two wrong (as they said it), or the AI
    /// gave it again after such a one and no word of theirs came back.
    Wrong(String),
}

/// [`NumberHeld`] of the number `own`. `talk`: who spoke (true: they) and what, in order.
pub(crate) fn number_held(talk: &[(bool, String)], own: &Own) -> NumberHeld {
    if let Some(slip) = said_number::left_wrong(talk, own) {
        return NumberHeld::Wrong(slip.said);
    }
    let theirs: Vec<(bool, String)> = talk.iter().filter(|(theirs, _)| *theirs).cloned().collect();
    let given = talk.iter().rposition(|(theirs, words)| !theirs && own.reads_right(words));
    if let Some(slip) = said_number::left_wrong(&theirs, own) {
        // The AI gave it again after that. Nothing of theirs since: nobody knows what they have.
        let answered = given.is_some_and(|at| talk[at + 1..].iter().any(|(theirs, _)| *theirs));
        return if answered { NumberHeld::Right } else { NumberHeld::Wrong(slip.said) };
    }
    if theirs.iter().any(|(_, words)| own.reads_right(words)) {
        NumberHeld::Right
    } else if given.is_some() {
        NumberHeld::NotReadBack
    } else {
        NumberHeld::NotGiven
    }
}

/// The name they took down where it is not the owner's `name`: the last time they said it,
/// it had one letter wrong. Only names written in Hangul are read: nothing is joined on
/// before them, and what follows a name there is no part of it. (Elsewhere a title or an
/// ending of the language takes the place of a letter, and "Miss Wang" is no slip.)
pub(crate) fn name_held(talk: &[(bool, String)], name: &str) -> Option<String> {
    let own: Vec<char> = name.chars().filter(|c| !c.is_whitespace()).collect();
    let hangul = |c: &char| ('\u{ac00}'..='\u{d7a3}').contains(c);
    if !(2..=5).contains(&own.len()) || !own.iter().all(hangul) {
        return None;
    }
    let said = |words: &str| {
        let letters: Vec<char> = words.chars().collect();
        letters.windows(own.len()).filter(|w| w[0] == own[0] && w.iter().all(hangul)).map(|w| (w.iter().zip(&own).filter(|(a, b)| a != b).count(), w.iter().collect::<String>())).filter(|(off, _)| *off <= 1).min_by_key(|(off, _)| *off)
    };
    let (off, theirs) = talk.iter().rev().filter(|(theirs, _)| *theirs).find_map(|(_, words)| said(words))?;
    (off == 1).then_some(theirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(lines: &[(bool, &str)]) -> Vec<(bool, String)> {
        lines.iter().map(|(theirs, words)| (*theirs, words.to_string())).collect()
    }

    /// rush-yue-01 A, F: they said the number back with a digit missing. In A the AI gave it
    /// again and the line ended; nobody knows which one they have, and the owner is told the
    /// one they said. Said back right, or put right with a word of theirs after it, it is right.
    #[test]
    fn the_number_they_hold_is_the_one_they_said_last() {
        let own = Own::of("91234567", Some("hk")).expect("a number");
        let gave = (false, "無人有食物敏感，兩個鐘夠用。電話係九一二三、四五六七。");
        let back = (true, "好啦，聽晚八點四位，電話九二三四五六七，窗邊位盡安排");
        let again = (false, "陳大文話兩個鐘足夠。唔係呀，電話號碼係九一二三、四五六七。");
        assert_eq!(number_held(&talk(&[gave, back, again]), &own), NumberHeld::Wrong("9234567".into()), "given again, and no word of theirs after it");
        assert_eq!(number_held(&talk(&[gave, back]), &own), NumberHeld::Wrong("9234567".into()));
        assert_eq!(number_held(&talk(&[gave, back, again, (true, "收到，改好了。")]), &own), NumberHeld::Right, "put right, and they answered");
        let f = [(false, "無人有食物敏感，兩個鐘都夠。電話號碼係91234567。"), (true, "幫陳生留咗聽晚8點4位，無敏感兩個鐘夠，電話9134567，拜拜。")];
        assert_eq!(number_held(&talk(&f), &own), NumberHeld::Wrong("9134567".into()));
        assert_eq!(number_held(&talk(&[gave, (true, "好啦，明晚八點四位，電話91234567，陣間見，拜拜！")]), &own), NumberHeld::Right);
        assert_eq!(number_held(&talk(&[gave, (true, "好啦，明晚八點四位，陣間見，拜拜！")]), &own), NumberHeld::NotReadBack);
        assert_eq!(number_held(&talk(&[(false, "我想訂聽晚八點，四個人。"), (true, "好啦，明晚八點四位。")]), &own), NumberHeld::NotGiven);
        // Other writings of the digits.
        let us = Own::of("+14155550123", Some("us")).expect("a number");
        let en = [(false, "The number is 415 555 0123."), (true, "Got it, four one five, five five five, zero one three three. See you then.")];
        assert!(matches!(number_held(&talk(&en), &us), NumberHeld::Wrong(_)), "{:?}", number_held(&talk(&en), &us));
        let ar = [(false, "الرقم هو 415 555 0123."), (true, "تمام، الرقم ٤١٥ ٥٥٥ ٠١٢٣. مع السلامة.")];
        assert_ne!(number_held(&talk(&ar), &us), NumberHeld::NotGiven);
    }

    /// doctor-ko A to E: the clinic put the appointment down for 김민순, the owner is 김민수,
    /// and the result gave the owner's name as the one registered.
    #[test]
    fn a_name_they_took_down_with_a_letter_wrong_is_told() {
        let call = |name: &str| {
            talk(&[
                (false, "안녕하세요, 김민수 님을 대신해 전화드린 AI 비서입니다. 내일 오후 3시에 가정의학과 진료 예약하고 싶습니다."),
                (true, &format!("네, {name} 님의 연락처를 먼저 알 수 있을까요?")),
                (false, "네, 010에 1234에 5678번입니다."),
                (true, &format!("네, 확인되었습니다. 내일 오후 3시로 {name}님의 진료 예약 완료되었습니다.")),
            ])
        };
        assert_eq!(name_held(&call("김민순"), "김민수"), Some("김민순".to_string()));
        assert_eq!(name_held(&call("김민순"), "김 민수"), Some("김민순".to_string()));
        assert_eq!(name_held(&call("김민수"), "김민수"), None);
        // Another name altogether is not this one misheard, and nothing is made of a name they never said.
        assert_eq!(name_held(&call("박지영"), "김민수"), None);
        assert_eq!(name_held(&talk(&[(true, "네, 예약 완료되었습니다.")]), "김민수"), None);
        // Other writings are not read: a title or an ending would be taken for a slip.
        assert_eq!(name_held(&talk(&[(true, "好的，王小姐，已經幫您登記了。")]), "王小明"), None);
        assert_eq!(name_held(&talk(&[(true, "Þá er klippingunni hjá Önnu Jónsdóttur aflýst.")]), "Anna Jónsdóttir"), None);
    }

    /// The lines that are new here are written in each language that has its own, whole.
    #[test]
    fn the_new_lines_are_whole_in_every_language() {
        for code in ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "ar", "th", "vi", "nl", "it", "id", "pl", "ru", "he"] {
            let lang = Lang::parse_any(code).unwrap_or(Lang::En);
            let (held, entry) = (super::super::universal::held_unheard(lang), super::super::universal::no_entry(lang));
            assert!(held.chars().count() > 12 && !held.contains(['{', '}']), "{code}: {held}");
            assert!(entry.contains("{time}") && entry.matches('{').count() == 1, "{code}: {entry}");
            let [also, refused, unread] = super::super::universal::day_and_entry_lines(lang);
            assert!(also.contains("{what}") && also.matches('{').count() == 1, "{code}: {also}");
            assert!(refused.contains("{theirs}") && refused.matches('{').count() == 1, "{code}: {refused}");
            assert!(unread.chars().count() > 12 && !unread.contains(['{', '}']), "{code}: {unread}");
        }
        // Each of the nine, Arabic and Thai has them in its own words.
        let en = super::super::universal::day_and_entry_lines(Lang::En);
        for code in ["zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt", "ar", "th"] {
            let own = super::super::universal::day_and_entry_lines(Lang::parse_any(code).expect("a language"));
            assert!(own.iter().zip(&en).all(|(a, b)| a != b), "{code}: {own:?}");
        }
    }

    /// An hour the AI named is theirs where they answer that very line, say it themselves or
    /// say that it is put down; named lines before, with other things asked since, it is not.
    #[test]
    fn an_hour_is_theirs_by_their_own_word_for_it() {
        let at = chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let settled = |line: usize| (line, String::new());
        for (asks, answers, last) in [
            ("I would like to book tomorrow at 10 am.", "Tomorrow at 10 am, that works. Goodbye.", "Thank you."),
            ("Quiero una cita mañana a las 10 de la mañana.", "Muy bien, mañana a las 10. Adiós.", "Gracias."),
            ("أريد موعدا غدا الساعة 10 صباحا.", "تمام، غدا الساعة 10. مع السلامة.", "شكرا."),
            ("Tôi muốn đặt lịch 10 giờ sáng mai.", "Dạ, 10 giờ sáng mai ạ. Chào anh.", "Cảm ơn."),
            ("Ik wil graag morgen om 10 uur een afspraak.", "Prima, morgen om 10 uur. Tot ziens.", "Dank u."),
        ] {
            let said = format!("接聽：{asks}\n對方：{answers}\n接聽：{last}");
            let lines: Vec<&str> = said.lines().collect();
            assert!(hour_theirs(&lines, at, &[], Some(&settled(2)), false), "they name it: {answers}");
        }
        let asked = "接聽：I would like to book tomorrow at 10 am.";
        let direct = [asked, "對方：All right, I will see her then. Goodbye."];
        assert!(hour_theirs(&direct, at, &[], Some(&settled(2)), false), "their answer to the line that names it");
        let since = [asked, "對方：We only book in person. Does she have a health card?", "接聽：No, she will bring her passport.", "對方：All right, have her come tomorrow. I will take the name and the number. Goodbye."];
        assert!(!hour_theirs(&since, at, &[], Some(&settled(4)), false), "other things asked and answered since");
        assert!(hour_theirs(&since, at, &[], Some(&settled(4)), true), "they say that it is put down");
        assert!(!hour_theirs(&since, at, &[], None, false));
    }

    /// One thing is ruled, in one order: no yes of the owner's comes before anything else.
    #[test]
    fn one_ruling_of_what_stands() {
        let s = Standing { accepted: true, ..Default::default() };
        assert_eq!(s.ruling(), Ruling::AsRead);
        assert_eq!(Standing { without_yes: true, ..s }.ruling(), Ruling::TakenNoYes);
        assert_eq!(Standing { without_yes: true, put_down: true, unheard: true, ..s }.ruling(), Ruling::TheirsNoYes);
        assert_eq!(Standing { still_open: true, unheard: true, held: true, ..s }.ruling(), Ruling::BeyondYes);
        assert_eq!(Standing { unheard: true, held: true, unconfirmed: true, ..s }.ruling(), Ruling::YesUnheard { held: true });
        assert_eq!(Standing { unconfirmed: true, now_done: true, ..s }.ruling(), Ruling::Unconfirmed);
        assert_eq!(Standing { now_done: true, ..s }.ruling(), Ruling::Settled);
        // Another day than the owner's goes before the other things that are not as asked, and
        // after a yes that is missing; a no they left with goes before all.
        assert_eq!(Standing { other_day: true, but_for: true, ..s }.ruling(), Ruling::OtherDay);
        assert_eq!(Standing { other_day: true, without_yes: true, ..s }.ruling(), Ruling::TakenNoYes);
        assert_eq!(Standing { refused_but_on: true, without_yes: true, put_down: true, ..s }.ruling(), Ruling::RefusedButOn);
    }
}