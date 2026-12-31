// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What came of a call that is over is ruled on once: whether it is done, what the lines say
//! and the entry for the calendar go by one reading, never each by its own. (Of 96 simulated
//! calls 53 told the owner something that was not so: an appointment made at the very hour
//! asked for was "not the time you asked for", a yes the owner typed counted for the calendar
//! and not for the result, and a result that was done had no entry.)
//!
//! Here, so far: the day and the hour that were put down, and how they stand to the owner.
//! The price, what was added and whether a yes was heard are still read where the result is
//! checked ([`super::universal::parse_and_verify_outcome`]).

use chrono::{Datelike, NaiveDateTime, Timelike};
use serde_json::{json, Value};

use super::as_asked::{self, Heard, Reads};
use super::call_days::DayRead;
use super::universal::{event_day, numbers_in, outside_part_asked, parse_local, says_hour, side_of, time_within, LimitRule, Side, VerifyCtx, VisitKind, MILLI};
use crate::locale::Lang;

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
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let own = !b.only_asks && !asked;
    let hour = at.format("%Y-%m-%dT%H:%M").to_string();
    let set: Vec<Option<bool>> = b.limits.iter().filter_map(|l| if let LimitRule::Time { local, window_end, .. } = &l.kind { Some(time_within(&hour, local, window_end)) } else { None }).collect();
    // Another hour than each one that was set.
    let outside = place.now.is_some() && !set.is_empty() && set.iter().all(|within| *within == Some(false));
    let other_hour = own && !guard.owner_approved && (outside || as_asked::another_hour_asked(b, at));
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
    let long: Vec<String> = own.iter().filter(|n| **n % MILLI == 0 && **n >= 100 * MILLI).map(|n| (n / MILLI).to_string()).collect();
    let short = |words: &str| long.iter().fold(words.to_string(), |text, n| text.replace(n.as_str(), " "));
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
