// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The simple errand: a call takes what the task asks for, just as the task has it (a
//! second choice the task itself names included), and nothing else; money never. Nobody is
//! asked while it lasts: no question and no card goes to the owner, what the other side
//! names beyond the task is not taken, and what the owner types on the call is passed on
//! but is no yes to it. The result says why, and the owner changes the errand and calls
//! again. The voice floor ([`super::consent`]) is on with it, as the last lock.
//!
//! Nothing here reads what was said by lists of words: it switches off the ways to the owner
//! that were there, and takes what the errand allows from the errand's own words.

use chrono::NaiveTime;
use serde_json::{json, Value};

pub(crate) mod judge;

use super::universal::{evidence, side_of, Side, UniversalBrief, VerifyCtx, Visit, Wish};

/// On: the simple errand. Off: a call asks the owner as it did before.
pub const ENABLED: bool = true;

/// [ENABLED]. Among tests it is off unless a test turns it on for itself
/// ([testing::on]), or `BAGEO_ERRAND_SIMPLE_TESTS=1` has every test run as shipped.
pub fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = testing::here() {
        return on;
    }
    ENABLED
}

/// The third line of the call's script, in place of those that have the AI ask the person
/// it calls for, or say that something still has to be confirmed.
pub(crate) const LINE: &str = "This call settles only what the task asks for: nothing beyond it can be decided while it lasts, and nobody can be asked. When the other side can do what the task asks for just as it stands (its day, its time or any time within the range it gives, how many, what), with no price, deposit, fee, least to spend or other condition: take it, with no function call, and give the name and the number they ask for, then stop: it is settled only once they have said that it is put down. Where the task itself names a second choice or says that something it would like is not needed, that is the task too: ask for the first choice first, and when they do not have it take the second at once, in the same way. Anything else is not agreed on this call and not to be taken: no room then, another day or time, a price or a deposit of any amount, a limit, another thing, something the task wants and does not say it can do without. Do not give the name or the telephone number for it, and do not say their price, their time or their number back. In one or two short sentences that begin with no word of agreement: when they have not said yet what they could offer instead (which times are free, what it costs), ask that once; when they have, say that it cannot be settled now and that you will call again, thank them and say goodbye. An identity or insurance card to bring, or coming a few minutes early, is no condition: say that you will pass it on. When they say that it is put down just as the task has it, thank them, say the day and the time back once, and say goodbye.";

/// The fourth, in place of the one that has the AI ask for what it was not given.
pub(crate) const FACTS: &str = "Use only the facts in the task and the details you may give out; make up no name, address or number, and never say for them that something was or was not done or tried. Any other detail the other side asks for (an allergy, a number plate, a date of birth, a first visit or not, which of several): say at once that you do not have it, neither yes nor no, and ask whether it can be done without it. \"It is the first visit\" or \"she has no card\" is made up when the task does not say so. When they say it can, go on; when they need it, say that it cannot be settled now and that you will call again, thank them and say goodbye. Never say that you will check, find out, confirm or ask, and never ask them to wait or to hold on. The name you may give out is that of the person you call for: when the task is for someone else (a child, a parent, an animal) and does not give that one's name, never give theirs in its place. The number you may give out is the one to call back, whoever the task is for: give it when a contact number is wanted for what the task asks for.";

/// The last one.
pub(crate) const END: &str = "End with thanks and a goodbye, but never in the turn in which you answer a question of theirs (the name, a number, how many): answer it, then stop and wait for them to say that it is put down. What is settled is settled: never leave it open at the end. What is not settled is over for this call: say that you will call again, and nothing of anyone deciding, confirming or getting back to them.";

/// What the call may take, after the task.
pub(crate) const MAY: &str = "What you may take: that, just as it stands, and nothing else.\n";

/// `ask_owner`'s description on such a call: it gives back a detail that is at hand, and
/// reaches nobody.
pub(crate) const LOOK_UP: &str = "Look up a detail of the person you call for that the other side asks for and your instructions do not give (an allergy, a number plate, a date of birth). It reaches nobody: the answer comes at once, with the detail or with what to say without it. Call it silently, first thing in your turn: say nothing before it, and never that you are checking, asking or confirming something. Never for an offer, a price, a time or a choice: nobody can decide one on this call.";

/// `check_proposal`'s description on such a call.
pub(crate) const CHECK: &str = "Call this only when you cannot tell whether what they offer is just what the task asks for: the answer comes at once and says whether you may take it. Not when it plainly is (take it), and not when it plainly is not, such as a price, a deposit, a fee, or another day, time or number than the task has (do not take it).";

/// Added to the read of the owner's terms before the dial: what the owner can do without
/// is no condition, and a second choice of theirs is room the call has.
pub(crate) const TERMS: &str = "Give visit one more key, \"wishes\": [{\"wish\": \"\", \"otherwise\": \"\"}], one for each thing the person would like and says they can do without (\"a seat by the window if possible\", \"the window would be best, if not that is fine too\", \"otherwise any will do\"). wish: the exact words for the thing, as short as they can be; otherwise: the exact words that say it is not needed, which are other words than the wish. Words that only say that they want, would like or hope for it (\"I want\", \"please\", 想要, 希望, quiero, がいい, 원해요, أريد) never say that it is not needed: with nothing else beside them the thing is a needs. A time is never a wish. Those words are no leave, no limit and not hidden: public_task keeps them as they stand. A thing in wishes is never in needs. A thing they want with no such words (\"I want a seat by the window\") is a needs as before, never a wish. How many people it is for is never in needs, and neither is what the visit is for or a remark about the person. A range of times or a second choice of time they name themselves (\"at 7, if that is taken 8 is fine\", \"any time from 7 to 8\", \"anywhere between 7 and 8 pm\") is one time limit with all those words as its source, local the earliest and window_end the latest of them, both as HH:MM by the clock of 24 hours. One table or one appointment with a second choice of time is still one visit: fill visit in.";

/// `ask_owner`'s answer: nobody is asked about `asked`.
pub(crate) fn unasked(asked: &str) -> Value {
    let asked = asked.replace(['«', '»'], "\"");
    json!({
        "answer": Value::Null,
        "owner_available": false,
        "instruction": format!("[System note, not said by the other person] Nobody can be asked during this call, and «{asked}» is not among what you were given. Do not say that anyone is being asked or that you are checking, and do not ask them to wait. If it is a detail they want that the task does not give (an allergy, a number plate, a date of birth, a first visit or not): say that you do not have it, make none up, and ask whether it can be done without it. If they say it can, go on with the task just as it stands. If they need it, or it is anything else (another day or time, a price, a deposit, a condition, another thing, a choice): agree to nothing, choose nothing, and do not give the name or the telephone number for it; ask what they can offer if they have not said (which times are free, what it costs), say that it cannot be settled now and that you will call again, thank them and say goodbye. {}", super::CALL_LANGUAGE.get()),
    })
}

/// `check_proposal`'s answer to an offer that is not what the task asks for.
pub(crate) fn not_agreed() -> Value {
    json!({
        "decision": "not_agreed",
        "next": "This is not what the task asks for, and nobody can be asked during this call: it is not agreed. Speak now, in one or two short sentences that begin with no word of agreement. When they have not said yet what they can offer (which times are free, what it costs in all), ask that; when they have, say that it cannot be settled now and that you will call again, thank them and say goodbye. Do not accept it, and do not give the name or the telephone number for it. Do not say their price, their time or another number of theirs back: they take it for agreed. Do not say that anyone is being asked or has to confirm it, and do not ask them to wait or to hold it.",
    })
}

/// `check_proposal`'s answer where the day or the time of the offer is not clear.
pub(crate) fn unclear_time() -> Value {
    json!({
        "decision": "clarify_with_callee",
        "ask_about": "time",
        "next": "Nothing is agreed yet: it is not clear for which day or time this is. Ask them that, in one short sentence that begins with no word of agreement. When it is just what the task asks for, take it; anything else is not agreed on this call.",
    })
}

/// What the voice floor tells the model of a reply that was not heard, while what they
/// named has no yes and never will have one on this call.
pub(crate) const FLOOR: &str = "What they have just named is not what the task asks for, and nobody can be asked during this call: it is not agreed, and it is not to be taken. Speak at once, in one short sentence in the language of this call that begins with no word of agreement: when it is not clear yet what they can offer instead (which times are free, what it costs), ask that; when it is, say that it cannot be settled now and that you will call again, and thank them. Do not say that you are asking anyone, and do not ask them to wait. Only when all they named is just what the task asks for after all: call check_proposal with it, before you say anything.";

/// For the model that reads the call afterwards: why nothing was made, and what is as asked.
pub(crate) const RESULT: &str = "Nobody was asked during this call, and nothing the other side offered beyond the errand is agreed: the AI turns it down and ends the call, and nobody has anything to decide afterwards. So where they put nothing down, outcome is not_done, whatever they offered or still need, and never need_owner. Say in the summary why, and in the details what the other side said they have instead (which times are free, what it costs, a deposit) and what they needed that the AI did not have: the owner changes the errand and calls again. Never write that the AI ended the call to ask, to consult or to check with the owner, or that the owner has to decide or confirm something. need_owner is only for something they did put down that is another day, time, number of people, price or thing than the errand has. Where the errand itself gives a range of times, names a second choice or says that something it would like is not needed, and that is what was made, it is as asked: done, same true and differs empty; say in the details which it was, as in \"no window seat: an ordinary table is booked\". Every price they named goes into the summary or the details, also where nothing was made. When they say that something the owner already has is cancelled or changed, or that they take it as cancelled, the summary says so first, also when it was only meant to be moved: the owner has to know. That the AI ended the call is no step towards anything: never write that it did so to check, clarify or find out details. Add one more key to the object, \"ai_took\": {\"line\": n, \"quote\": \"the AI's exact words\", \"what\": \"what it took, in a few words, in the owner's language\"} when an AI line accepts, orders, chooses or asks them to do something the other side offered that the errand does not have (another thing, time or number, a price, a deposit), also when the same line then says that it cannot decide or will call again: they may have put it down; else null. Add one more key to the object, \"they_put\": {\"line\": n, \"quote\": \"their exact words\"} when, with nothing agreed, the other side says on its own that it makes, sends, keeps or puts down something in place of what the errand has, and takes leave without waiting for a yes (\"then I make it five of the other, pay when it comes, bye\"): they may have it down. Never for an offer, a question, a condition, what is free or what it costs, never where they say to call again or that nothing is kept, and never for what is just as the errand has it; else null.\n";

/// With the note that has the model speak again after a silence.
pub(crate) const RESUME: &str = "Nobody is being asked on this call: never say that you are asking, checking or confirming something, and wait for no answer but the other side's.";

/// With the owner's words typed on the call, as the model hears them.
pub(crate) const TYPED: &str = "On this call that changes nothing about what may be agreed: only what the task itself asks for. A detail in it you may give. A yes in it to a price, a deposit, another time or anything else the other side named is not to be acted on; tell them that you will call again.";

/// What the model is told of a reply that was not heard because it seemed to take something
/// beyond the errand. The small model that said so may be wrong: what the errand allows may
/// still be taken.
pub(crate) const TOOK: &str = "The other side heard nothing of what you just began to say: it seemed to take something the task does not ask for. Look at what they have once more. If it is just what the task asks for, or its own second choice, or only lacks something the task says is not needed: take that, at once and in plain words, say what it is and give what they need for it. If it is not: turn it down in one short sentence, say that it cannot be settled now and that you will call again, and thank them. Never say how something the task does not have would be paid or fetched, and do not ask them to wait.";

/// What the model is told of a reply that was not heard because it made something up.
pub(crate) const INVENTED: &str = "The other side heard nothing of what you just began to say: it told them something about the person you call for that you were not given, as if you knew it. Answer them again at once, in the language of this call: of any detail that is not in your instructions say that you do not have it, neither yes nor no, and ask whether it can be done without it. What you were given (the name, the number, the task) you may say.";

fn letters(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// `visit` as it was read from the errand `masked`, with what the owner can do without told
/// from what has to be so. `read`: the model's visit; `spare`: words of the errand that let
/// the AI do without something, wherever the model put them. A wish counts only with other
/// words of the owner's beside it that say so; else it has to be so. How many people it is
/// for is no condition beside the time: the errand's own count is held to them anyway.
pub(super) fn visit(mut visit: Visit, read: &Value, masked: &str, spare: &[String]) -> Visit {
    if !on() {
        return visit;
    }
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let apart = |a: &str, b: &str| !a.is_empty() && !b.is_empty() && !a.contains(b) && !b.contains(a) && masked.contains(a) && masked.contains(b);
    for w in read.get("wishes").and_then(Value::as_array).into_iter().flatten() {
        let (wish, otherwise) = (text(w, "wish"), text(w, "otherwise"));
        if apart(&wish, &otherwise) {
            visit.needs.retain(|n| !n.contains(&wish) && !wish.contains(n.as_str()));
            visit.wishes.push(Wish { wish, otherwise });
        } else if !wish.is_empty() && masked.contains(&wish) && !visit.needs.contains(&wish) {
            visit.needs.push(wish);
        }
    }
    // "A seat by the window, if there is none any other will do", read as a condition and as
    // leave to choose: the second, right after the first, is about it.
    for need in std::mem::take(&mut visit.needs) {
        let after = masked.find(&need).map(|at| &masked[at + need.len()..]).unwrap_or_default().trim_start_matches(|c: char| !c.is_alphanumeric());
        match spare.iter().find(|s| after.starts_with(s.trim_start_matches(|c: char| !c.is_alphanumeric())) && apart(&need, s)) {
            Some(otherwise) => visit.wishes.push(Wish { wish: need, otherwise: otherwise.clone() }),
            None if only_counts_people(&need) => {}
            None => visit.needs.push(need),
        }
    }
    visit
}

/// `need` is a number of people and nothing else: "for 4 people", 「四位」, "for four".
fn only_counts_people(need: &str) -> bool {
    const HAN: &str = "一二兩两三四五六七八九十";
    let low = need.to_lowercase();
    // "For" is written onto the number in Arabic.
    let number = |w: &str| w.chars().any(|c| c.is_numeric() || HAN.contains(c)) || [w, w.strip_prefix('ل').unwrap_or(w)].iter().any(|w| !super::offer_reply::number_words(w).is_empty() || !crate::said_number::spelled_out(w).0.is_empty());
    let left = super::as_said::without_people(&low);
    let (counts, rest): (Vec<&str>, Vec<&str>) = left.split_whitespace().partition(|w| number(w));
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic() && !HAN.contains(*c)).count();
    let more = rest.iter().map(|w| letters(w)).sum::<usize>() + counts.iter().filter(|w| w.chars().any(|c| HAN.contains(c))).map(|w| letters(w)).sum::<usize>();
    !counts.is_empty() && more <= if super::as_said::counts_people(need) { 4 } else { 3 }
}

/// What differs, as the model that read the call has it, is a wish the errand says it can do
/// without: half of the wish or more in one piece is in it, or what the errand says it
/// takes instead. Told in another language than the errand's it is not found here, and the
/// model is told of the wishes itself.
pub(super) fn of_a_wish(visit: &Visit, differs: &str) -> bool {
    let whole = letters(differs);
    let in_it = |part: &str| {
        let part = letters(part);
        let run = (0..part.len()).map(|i| (i..part.len()).take_while(|j| whole.windows(j + 1 - i).any(|w| *w == part[i..=*j])).count()).max().unwrap_or(0);
        part.len() >= 2 && run >= 2 && run * 2 >= part.len()
    };
    on() && visit.wishes.iter().any(|w| in_it(&w.wish) || in_it(&w.otherwise))
}

/// The hours and half hours `text` names, in the part of the day it or `when` has.
fn hours_named(text: &str, when: &str) -> Vec<chrono::NaiveDateTime> {
    use crate::appointments::said_day::not_in_part;
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap_or_default();
    // "7 pm" and "7pm" have no word for a part of the day.
    let half = |t: &str| {
        let low = t.to_lowercase().replace("p.m", "pm").replace("a.m", "am");
        let has = |m: &str| low.match_indices(m).any(|(i, _)| low[..i].trim_end().ends_with(|c: char| c.is_ascii_digit()) && !low[i + 2..].starts_with(|c: char| c.is_alphanumeric()));
        match (has("am"), has("pm")) {
            (true, false) => Some(0..12),
            (false, true) => Some(12..24),
            _ => None,
        }
    };
    let half = half(text).or_else(|| half(when)).unwrap_or(0..24);
    (0..48).filter_map(|n| day.and_hms_opt(n / 2, n % 2 * 30, 0)).filter(|at| half.contains(&chrono::Timelike::hour(at)) && (crate::booking::names_time(text, *at) || crate::agreed::names_hour_there(text, *at)) && !not_in_part(text, at.time()) && !not_in_part(when, at.time())).collect()
}

/// Another hour the errand `masked` names beside that of its visit, which the read before the
/// dial said nothing of: the two ends of the time it may be, and the words it is in. ("7時が
/// だめなら8時でもいいよ" was read as seven alone in two trials of four.)
pub(crate) fn hour_left_out(masked: &str, t: &super::universal::Terms) -> Option<(String, String, String)> {
    use super::universal::LimitRule;
    let when = t.visit.as_ref().filter(|_| on()).map(|v| v.when.trim()).filter(|w| !w.is_empty())?;
    if t.limits.iter().any(|l| matches!(&l.kind, LimitRule::Time { local, window_end, .. } if !window_end.is_empty() && window_end != local)) {
        return None;
    }
    let [first] = hours_named(when, when)[..] else { return None };
    let at = masked.find(when)?;
    let rest = masked[at + when.len()..].trim_start_matches(|c: char| !c.is_alphanumeric()).trim();
    let mut others = hours_named(rest, when);
    others.retain(|h| *h != first);
    let [second] = others[..] else { return None };
    let clock = |t: chrono::NaiveDateTime| t.format("%H:%M").to_string();
    Some((clock(first.min(second)), clock(first.max(second)), rest.to_string()))
}

/// Whether that other hour is fine too, by the owner's own words, asked once more: then the
/// errand has both, and what lies between. Not known in time: only the first.
pub(crate) async fn settle_second_hour(base: &str, keys: &[String], masked: &str, t: &mut super::universal::Terms) {
    use super::universal::{Limit, LimitRule};
    let Some((local, window_end, words)) = hour_left_out(masked, t) else { return };
    let when = t.visit.as_ref().map(|v| v.when.clone()).unwrap_or_default();
    if judge::can_do_without(base, keys, masked, &[(when.clone(), words)]).await != [true] {
        return;
    }
    t.limits.retain(|l| !matches!(l.kind, LimitRule::Time { .. }));
    t.limits.push(Limit { id: String::new(), kind: LimitRule::Time { local, tz: String::new(), window_end }, source: when });
}

/// The wishes of `visit` that are the first and the second choice of a time: no wishes, and
/// the two ends of a time limit where both read. ("At seven; if there is none, eight is fine
/// too" came back as a wish for seven, and the errand had no hour to hold theirs against.)
pub(super) fn second_time(visit: &mut Visit) -> Option<(String, String)> {
    let when = visit.when.clone();
    let hours = |text: &str| hours_named(text, &when);
    let of_time = |w: &Wish| !when.is_empty() && (when.contains(&w.wish) || w.wish.contains(&when) || (hours(&w.wish).len() == 1 && hours(&w.otherwise).len() == 1));
    let (times, wishes): (Vec<Wish>, Vec<Wish>) = std::mem::take(&mut visit.wishes).into_iter().partition(of_time);
    visit.wishes = wishes;
    let w = times.first().filter(|_| on())?;
    match (&hours(&w.wish)[..], &hours(&w.otherwise)[..]) {
        ([a], [b]) => Some([a.min(b), a.max(b)].map(|t| t.format("%H:%M").to_string())).map(|[a, b]| (a, b)),
        _ => None,
    }
}

/// The wishes of the errand `masked` as the read before the dial has them, each asked about
/// once more ([`judge::can_do_without`]): only where the owner's own words really say that
/// it is not needed is it a wish, and else it has to be so. ("想要", I want, was read as the
/// words for "not needed", and any table would have done.)
pub(crate) async fn settle_wishes(base: &str, keys: &[String], masked: &str, visit: &mut Visit) {
    if !on() || visit.wishes.is_empty() {
        return;
    }
    let pairs: Vec<(String, String)> = visit.wishes.iter().map(|w| (w.wish.clone(), w.otherwise.clone())).collect();
    let without = judge::can_do_without(base, keys, masked, &pairs).await;
    for (w, without) in std::mem::take(&mut visit.wishes).into_iter().zip(without) {
        if without {
            visit.wishes.push(w);
        } else if !visit.needs.contains(&w.wish) {
            visit.needs.push(w.wish);
        }
    }
}

/// The two ends of the time the errand itself leaves open, as HH:MM: a range of hours, or a
/// first and a second choice.
pub(super) fn window(b: &UniversalBrief) -> Option<(String, String)> {
    b.limits.iter().filter(|_| on()).find_map(|l| match &l.kind {
        super::universal::LimitRule::Time { local, window_end, .. } if !window_end.is_empty() && window_end != local => Some((local.clone(), window_end.clone())),
        _ => None,
    })
}

/// What differs, as the model that read the call has it, is only the hour `at` they put down,
/// and the errand leaves that open: "it is the second choice, eight". The program looks at
/// the day, the people and the money for itself.
pub(super) fn of_the_open_hour(b: &UniversalBrief, visit: &Visit, v: &Value, differs: &str) -> bool {
    let (Some((from, to)), Some(at)) = (window(b), v["event"]["start"].as_str().and_then(super::universal::parse_local)) else { return false };
    let clock = |t: chrono::NaiveDateTime| t.format("%H:%M").to_string();
    let open = |t: &str| (from.as_str()..=to.as_str()).contains(&t);
    let named: Vec<String> = hours_named(differs, &visit.when).into_iter().map(clock).collect();
    open(&clock(at)) && named.contains(&clock(at)) && named.iter().all(|t| open(t))
}

/// The entry of a visit that is put down by the line of theirs that settles it, where the
/// model that read the call left it out: the one time the errand leaves open that their
/// words name. ("At 7:30 tomorrow evening", for any time from seven to eight, was booked and
/// not in the calendar.)
pub(super) fn open_entry(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: &(usize, String)) -> Option<Value> {
    use chrono::Timelike;
    let visit = ctx.brief.visit.as_ref().filter(|_| on() && v["event"]["start"].as_str().is_none())?;
    let line = side_of(lines.get(confirmed.0 - 1)?).1;
    let open = super::as_asked::times_open(ctx.brief, visit, &ctx.place);
    let mut named = open.clone();
    named.retain(|at| at.minute() % 15 == 0 && crate::booking::names_time(line, *at));
    named.sort_unstable();
    named.dedup();
    // None of those: another hour of that day, which the model's own text has as well, is
    // what they put down, and the program has to see that it is another.
    let other = || {
        let first = open.first().filter(|f| open.iter().all(|t| t.date() == f.date()))?;
        let text = format!("{} {}", v["summary"].as_str().unwrap_or_default(), v["details"].as_str().unwrap_or_default());
        let quarters = (0..96).filter_map(|n| first.date().and_hms_opt(n / 4, n % 4 * 15, 0));
        quarters.filter(|at| crate::booking::names_time(line, *at) && crate::booking::names_time(&text, *at)).min_by_key(|at| (*at - *first).num_minutes().abs())
    };
    let at = match named[..] {
        [at] => at,
        [] => other()?,
        _ => return None,
    };
    Some(json!({"line": confirmed.0, "quote": confirmed.1, "start": at.format("%Y-%m-%dT%H:%M").to_string(), "tz": "", "title": v["event"]["title"].as_str().unwrap_or_default()}))
}

/// The errand `task` as the small model gets it ([`judge`]): with what it can do without, as
/// that was read before the dial. ("沒有其他也可以" has no stop after 沒有, and the ordinary
/// table was taken for something the errand does not have.)
pub(crate) fn errand_for_judge(task: &str, b: &UniversalBrief) -> String {
    let visit = b.visit.as_ref();
    let range = window(b).map(|(from, to)| format!("; and that at any time from {from} to {to} by the clock of 24 hours, which the errand itself allows")).unwrap_or_default();
    let without: String = visit.into_iter().flat_map(|v| &v.wishes).map(|w| format!("; and the same without \"{}\", because the errand says \"{}\"", w.wish, w.otherwise)).collect();
    let needs: Vec<String> = visit.into_iter().flat_map(|v| &v.needs).map(|n| format!("\"{n}\"")).collect();
    let insists = if needs.is_empty() { String::new() } else { format!(" The errand insists on this, and nothing else in its place is what it asks for: {}.", needs.join(", ")) };
    format!("{task}\nThe AI may go along with: just that{range}{without}.{insists} It has the person's name and telephone number to give.")
}

/// The other side put nothing down: the model that read the call says so by their words, no
/// word of theirs settles it, and they never had the number. ("留咗名同電話先可以排", leave a
/// name and a number first, was heard as a booking, and the owner was told to call it off.)
pub(super) fn nothing_down(v: &Value, lines: &[&str], brief: &UniversalBrief) -> bool {
    on() && v["accepted"] != true && evidence(lines, v.get("confirmed"), Side::Callee).is_none() && evidence(lines, v.get("not_placed"), Side::Callee).is_some() && number_given(lines, brief).is_none()
}

/// The other side's own words that it puts down something in place of what the errand has,
/// with no yes of the AI's, as the model that read the call found them. ("Then I make it five
/// of the pork, pay when it comes, bye": the lunch boxes may come, and the result said only
/// that nothing was ordered.)
pub(super) fn they_put(v: &Value, lines: &[&str]) -> Option<String> {
    evidence(lines, v.get("they_put"), Side::Callee).filter(|_| on()).map(|(_, quote)| quote)
}

/// What the AI took on the call though the errand does not have it, as the model that read
/// the call found it in the AI's own `lines`: in the owner's language, and the AI's words.
pub(super) fn took_beyond(v: &Value, lines: &[&str]) -> Option<(String, String)> {
    let (_, quote) = evidence(lines, v.get("ai_took"), Side::Ai).filter(|_| on())?;
    Some((v["ai_took"]["what"].as_str().unwrap_or_default().trim().to_string(), quote))
}
/// What kept a visit from being as asked ([`super::as_asked::done_as_asked`]) is that they put
/// down something else, and not that nobody can tell.
pub(super) fn is_another(why: &str) -> bool {
    matches!(
        why,
        "they came to another time or number" | "they spoke of another number" | "another day or hour" | "not the day and the hour asked for" | "they named money or a charge" | "they named a price" | "they added something"
    )
}

/// The offer `args` of `check_proposal` without what it says of a wish the errand can do
/// without: that the seat by the window is gone makes the table no other than was asked for.
pub(super) fn leave_out_wishes(visit: &Visit, args: &mut Value) {
    for key in ["differs", "conditions", "notes"] {
        if args.get(key).and_then(Value::as_str).is_some_and(|t| of_a_wish(visit, t)) {
            args[key] = json!("");
        }
    }
}

/// The two ends of a time limit as the model wrote them, each in a way that is read: "7:00
/// PM", a date on one end only, or both ends in one field come back as `HH:MM`. (A table for
/// "anywhere between 7 and 8 pm" had its time unread, and 7:30 was turned down twice.)
pub(super) fn clocks(local: String, end: String) -> (String, String) {
    let plain = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").is_ok();
    let dated = |s: &str| super::universal::parse_local(s).is_some();
    if !on() || (plain(&local) && (end.is_empty() || plain(&end))) || (dated(&local) && (end.is_empty() || dated(&end))) {
        return (local, end);
    }
    let (from, to) = (hours_in(&local), hours_in(&end));
    match (from.first(), to.first().or(from.get(1))) {
        (Some(from), to) => (from.clone(), to.cloned().unwrap_or_default()),
        _ => (local, end),
    }
}

/// The times of day written in `text` with a colon, by the clock of 24 hours.
fn hours_in(text: &str) -> Vec<String> {
    let low = text.to_lowercase();
    let c: Vec<char> = low.chars().collect();
    let mut out = Vec::new();
    for at in (1..c.len()).filter(|i| c[*i] == ':') {
        let before: String = c[at.saturating_sub(2)..at].iter().filter(|c| c.is_ascii_digit()).collect();
        let after: String = c[at + 1..].iter().take(2).collect();
        let (Ok(hour), Ok(minute)) = (before.parse::<u32>(), after.parse::<u32>()) else { continue };
        // The seconds of a time are no time of their own.
        if at >= 3 && c[at - 3] == ':' {
            continue;
        }
        let rest: String = c[(at + 3).min(c.len())..].iter().filter(|c| !matches!(c, ' ' | '.')).take(2).collect();
        let hour = match rest.as_str() {
            "pm" if hour < 12 => hour + 12,
            "am" if hour == 12 => 0,
            _ => hour,
        };
        out.extend(NaiveTime::from_hms_opt(hour, minute, 0).map(|t| t.format("%H:%M").to_string()));
    }
    out
}

/// "Dollars", where the money of the place called (`local`) is no dollar: American ones.
/// (A deposit of 50 dollars in Beirut was written as 50 Lebanese pounds.)
pub(super) fn dollars(text: &str, local: &str) -> Option<String> {
    const DOLLAR: &[&str] = &["dollar", "دولار", "dólar", "доллар", "долар", "달러"];
    let low = text.to_lowercase();
    (on() && !local.is_empty() && !super::universal::names_shared_money("dollar", local) && DOLLAR.iter().any(|w| low.contains(w))).then(|| "USD".to_string())
}

/// The line (from 1) on which the AI last gave the owner's number in `lines`.
fn number_given(lines: &[&str], brief: &UniversalBrief) -> Option<usize> {
    let phone: String = brief.public_facts.callback_number.chars().filter(char::is_ascii_digit).collect();
    let own = crate::said_number::Own::of(&phone, None);
    let gives = |t: &str| {
        let digits: String = t.chars().filter_map(crate::extract::typed_digit).collect();
        (phone.len() >= 7 && digits.contains(&phone)) || own.as_ref().is_some_and(|own| own.reads_right(t))
    };
    lines.iter().rposition(|l| side_of(l).0 == Side::Ai && gives(side_of(l).1)).map(|i| i + 1)
}

/// The AI gave them the owner's number on the call `dialogue`.
pub(super) fn gave_number(dialogue: &str, brief: &UniversalBrief) -> bool {
    number_given(&dialogue.lines().collect::<Vec<_>>(), brief).is_some()
}

/// No word of theirs says that it is put down, and it may be all the same: they were given
/// the number, and said after that neither that it is not nor that they still wait for us.
pub(super) fn may_hold(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>) -> bool {
    number_given(lines, ctx.brief).is_some_and(|given| !["refused", "not_placed", "waits_for_us"].iter().any(|key| evidence(lines, v.get(*key), Side::Callee).is_some_and(|(at, _)| at > given)))
}

#[cfg(test)]
pub(crate) mod testing {
    //! The switch for one test, on this test's thread.

    use std::cell::Cell;

    thread_local! {
        static HERE: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// What this test set; else off, unless every test is to run as shipped (None).
    pub(super) fn here() -> Option<bool> {
        static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let all = || *ALL.get_or_init(|| std::env::var("BAGEO_ERRAND_SIMPLE_TESTS").is_ok_and(|v| v == "1"));
        HERE.with(Cell::get).or_else(|| (!all()).then_some(false))
    }

    /// As set until dropped.
    pub(crate) struct Set(());

    impl Drop for Set {
        fn drop(&mut self) {
            HERE.with(|here| here.set(None));
        }
    }

    pub(crate) fn on() -> Set {
        HERE.with(|here| here.set(Some(true)));
        Set(())
    }

    pub(crate) fn off() -> Set {
        HERE.with(|here| here.set(Some(false)));
        Set(())
    }
}
