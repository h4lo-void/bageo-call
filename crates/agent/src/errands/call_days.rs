// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The days of an errand's call, by the clock of the place called. The models count
//! "tomorrow" from the UTC day or from the owner's, and write last year now and then:
//! what was said on the call decides, never their date.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

use super::universal;
use crate::appointments::said_day;

mod steps;

use steps::steps;

/// Where and when a call was, for the check of the days and prices named on it.
#[derive(Debug, Clone, Default)]
pub struct CallPlace {
    /// The day and time there; the owner's when that clock is not known (`sure` false).
    /// None: nothing is checked.
    pub now: Option<NaiveDateTime>,
    pub sure: bool,
    /// The days a model may have counted from in place of theirs: the owner's and the UTC one.
    pub bases: Vec<NaiveDate>,
    /// The owner's day when they gave the errand.
    pub asked_on: Option<NaiveDate>,
    /// The money of the place (ISO 4217); empty: more than one, or not known.
    pub currency: String,
    /// The questions to the owner that nobody answered.
    pub open: Vec<String>,
    /// The offers' cards the owner was sent.
    pub cards: Vec<String>,
    /// What they answered to a card and to nothing else, where it was no yes to the offer.
    pub no_yes: Vec<String>,
    /// The choices they were given in a question and named none of.
    pub not_chosen: Vec<String>,
    /// The choices of a question they did name.
    pub chosen: Vec<String>,
    /// The amounts they said yes to, in thousandths ([`super::unagreed::owner_agreed`]).
    pub agreed: Vec<i128>,
}

/// Saturday and Sunday in one word.
const WEEKEND: &[&str] = &[
    "週末", "周末", "주말", "weekend", "fin de semana", "week-end", "wochenende", "fim de semana", "fine settimana", "สุดสัปดาห์", "เสาร์อาทิตย์", "cuối tuần", "نهاية الأسبوع", "عطلة نهاية الأسبوع", "выходные", "вихідні", "weekendu", "víkend", "víkendu", "akhir pekan", "hujung minggu", "hafta sonu", "helg", "helgen", "viikonloppuna",
];

/// "Next Friday": that of next week, and the other one is for the owner to say yes to.
const NEXT_ONE: &[&str] = &["next", "nächsten", "nächster", "nächstes", "nächste", "prochain", "prochaine"];
/// Too far to tell from the weekday alone.
const WEEK_AFTER_NEXT: &[&str] = &["下下", "再来週", "다다음", "after next", "übernächste", "übernächsten", "übernächster"];

/// `text` has the weekend in it.
pub fn names_weekend(text: &str) -> bool {
    let low = text.to_lowercase();
    WEEKEND.iter().any(|w| universal::has_words(&low, w))
}

/// What came of the day a model gives something agreed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayRead {
    At(NaiveDateTime),
    /// It is over, or nobody named that day.
    Unsaid,
}

impl CallPlace {
    fn today(&self) -> Option<NaiveDate> {
        self.now.filter(|_| self.sure).map(|n| n.date())
    }

    /// Days as a model wrote them that it counted from another day than theirs, each with
    /// the day that was meant. `theirs`, `ours`: what each side said, in order.
    pub fn shifts(&self, theirs: &[&str], ours: &[&str]) -> Vec<(NaiveDate, NaiveDate)> {
        let Some(today) = self.today() else { return Vec::new() };
        let moved = |n: i64| self.bases.iter().map(move |b| (*b + Duration::days(n), today + Duration::days(n))).filter(|(wrong, right)| wrong != right);
        let firm = |t: &&&str| said_day::counted_one(t, today).is_some();
        let mut one: Vec<i64> = theirs.iter().filter_map(|t| said_day::counted_one(t, today)).collect();
        one.sort_unstable();
        one.dedup();
        // "The parts come tomorrow, it is ready the day after": the day it is about.
        let (counts, but): (Vec<i64>, Vec<&&str>) = match one[..] {
            [n] => (vec![n], theirs.iter().filter(|t| !firm(t)).chain(ours).collect()),
            _ => (theirs.iter().chain(ours).flat_map(|t| said_day::counted(t)).collect(), theirs.iter().chain(ours).collect()),
        };
        // A day they do name is meant as it stands, and so is one counted on from it: "tomorrow
        // is full, the next day works".
        let mut named: Vec<NaiveDate> = but.iter().flat_map(|t| said_day::days_of(t, today)).collect();
        let all: Vec<&str> = theirs.iter().chain(ours).copied().collect();
        named.extend(counted_on(&all, today));
        let mut out: Vec<(NaiveDate, NaiveDate)> = counts.into_iter().flat_map(moved).filter(|(wrong, _)| !named.contains(wrong)).collect();
        out.dedup();
        out
    }

    /// The day and time `at` of what they agreed to, which their line `on` settles.
    /// `lines`: all that was said on the call.
    pub fn day_agreed(&self, at: NaiveDateTime, on: &str, lines: &[&str], shifts: &[(NaiveDate, NaiveDate)]) -> DayRead {
        let Some(now) = self.now else { return DayRead::At(at) };
        let today = now.date();
        // With no clock of theirs it may still be yesterday there.
        let first = if self.sure { today } else { today - Duration::days(1) };
        let mut day = at.date();
        while day < first {
            let Some(next) = day.with_year(day.year() + 1) else { return DayRead::Unsaid };
            day = next;
        }
        let past = day != at.date();
        if let Some((_, right)) = shifts.iter().find(|(wrong, _)| !past && *wrong == day) {
            return DayRead::At(right.and_time(at.time()));
        }
        if !self.sure {
            return if past { DayRead::Unsaid } else { DayRead::At(at) };
        }
        let named = named_in(lines, today);
        let next_week = || lines.iter().any(|l| steps(l).next_week) && (1..=14).contains(&(day - today).num_days());
        let said = |d: NaiveDate| named.iter().any(|n| *n == d || *n + Duration::days(7) == d) || next_week();
        if said(day) {
            return DayRead::At(day.and_time(at.time()));
        }
        if let [one] = said_day::days_of(on, today)[..] {
            // Put right only where counting from another day explains it, or the date has
            // nothing to do with the call: a year that is over, or months away.
            if past || self.counted_elsewhere(day, one) || (one - day).num_days().abs() > 60 {
                return DayRead::At(one.and_time(at.time()));
            }
            // The day beside it may well be "the day after", in words not known here.
            if (one - day).num_days().abs() <= 2 {
                return DayRead::At(day.and_time(at.time()));
            }
        }
        // A date in a language whose months are not known here still has its number.
        let number = |l: &&str| universal::numbers_in(l).contains(&(i128::from(day.day()) * universal::MILLI));
        if lines.iter().any(|l| number(l)) || (named.is_empty() && !past) {
            return DayRead::At(day.and_time(at.time()));
        }
        DayRead::Unsaid
    }

    /// The model wrote `day` for `right` because it counted from another day than theirs.
    fn counted_elsewhere(&self, day: NaiveDate, right: NaiveDate) -> bool {
        self.today().is_some_and(|today| self.bases.iter().any(|b| *b != today && right - day == today - *b))
    }

    /// `day` is not the one the errand asks for, and the owner neither named it on the call
    /// nor said yes to it (`owner_said`: their words, and the cards they said yes to). Only
    /// where the errand counts one day ("the day after tomorrow"), from the owner's today or
    /// from theirs. A weekday or a date in it is one they ask for: "I am away tomorrow, book
    /// it for Saturday".
    pub fn not_the_day_asked(&self, task: &str, owner_said: &[String], day: NaiveDate) -> bool {
        let Some(today) = self.today() else { return false };
        let [n] = said_day::counted(task)[..] else { return false };
        let from: Vec<NaiveDate> = self.asked_on.into_iter().chain([today]).collect();
        let named = |t: &String| from.iter().chain(&self.bases).any(|d| said_day::days_of(t, *d).contains(&day));
        let dated = from.iter().flat_map(|d| said_day::dated(task, *d)).any(|d| d == day || d + Duration::days(7) == day);
        self.asked_on.is_some() && !dated && !from.iter().any(|d| *d + Duration::days(n) == day) && !owner_said.iter().any(named)
    }

    /// The days `when` asks for, the owner's words for the day they want, from the day they
    /// wrote it: a call placed the day after, or to where it is still the day before, is for
    /// the same day. "The day after" is counted on from the day `task` names.
    pub fn days_wanted(&self, when: &str, task: &str) -> Vec<NaiveDate> {
        let bases: Vec<NaiveDate> = self.asked_on.or(self.now.map(|n| n.date())).into_iter().collect();
        let on = steps(when);
        let mut out: Vec<NaiveDate> = Vec::new();
        for base in &bases {
            let mut named = said_day::days_of(when, *base);
            // Tomorrow and yesterday are one word there, and a wish is for no day gone by.
            if named.is_empty() && ["কাল", "কালকে", "কালকের"].iter().any(|w| universal::has_words(when, w)) {
                named.push(*base + Duration::days(1));
            }
            // Friday of next week is not the one in two days.
            let monday = *base - Duration::days(i64::from(base.weekday().num_days_from_monday()));
            let next = on.next_week || (said_day::counted(when).is_empty() && NEXT_ONE.iter().any(|w| universal::has_words(when, w)));
            if next {
                let later: Vec<NaiveDate> = named.iter().map(|d| *d + Duration::days(7)).collect();
                named.extend(later);
                named.retain(|d| (7..14).contains(&(*d - monday).num_days()));
            }
            if names_weekend(when) {
                let after = if next { 7 } else { 0 };
                named.extend([5, 6].map(|n| monday + Duration::days(n + after)).iter().filter(|d| *d >= base));
            }
            if WEEK_AFTER_NEXT.iter().any(|w| universal::has_words(when, w)) {
                named.clear();
            }
            out.extend(named);
            if !on.days.is_empty() {
                let mut from: Vec<NaiveDate> = said_day::days_of(task, *base);
                if from.is_empty() {
                    from.push(*base);
                }
                out.extend(from.iter().flat_map(|d| on.days.iter().map(|n| *d + Duration::days(*n))));
            }

        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The day there, or the owner's where that clock is not known.
    pub fn today_there(&self) -> Option<NaiveDate> {
        self.now.map(|n| n.date())
    }

    /// The owner's day during the call.
    fn owner_today(&self) -> Option<NaiveDate> {
        self.bases.first().copied().or(self.today_there())
    }

    /// "Tomorrow" is the same day now, there, and when the owner gave the errand.
    pub fn counts_alike(&self) -> bool {
        self.sure && self.asked_on.is_none_or(|d| Some(d) == self.today_there())
    }

    /// `when` counts from a day ("tomorrow"), and which day it is there is not known.
    pub fn day_unsure(&self, when: &str) -> bool {
        !self.sure && !said_day::counted(when).is_empty()
    }

    /// The days `text` of the call's names, by the day it is there.
    pub fn days_named(&self, text: &str) -> Vec<NaiveDate> {
        self.today_there().map(|today| said_day::days_of(text, today)).unwrap_or_default()
    }

    /// The days to come that the owner's words on the call name, by their own calendar.
    pub fn owner_days(&self, text: &str) -> Vec<NaiveDate> {
        self.owner_today().map(|today| said_day::days_of(text, today).into_iter().filter(|d| *d > today).collect()).unwrap_or_default()
    }

    /// The owner's words on the call name `day`.
    pub fn owner_names(&self, text: &str, day: NaiveDate) -> bool {
        self.owner_today().is_some_and(|today| said_day::days_of(text, today).contains(&day))
    }

    /// `text` of theirs names a day, and none of `wanted`; today is in passing.
    pub fn another_than(&self, text: &str, wanted: &[NaiveDate]) -> bool {
        let named: Vec<NaiveDate> = self.days_named(text).into_iter().filter(|d| Some(*d) != self.today_there() || wanted.contains(d)).collect();
        !named.is_empty() && !named.iter().any(|d| wanted.contains(d) || wanted.contains(&(*d + Duration::days(7))))
    }

    /// The day named last on the call, theirs before the AI's (`lines`, true: theirs), is not
    /// that of `at`: a "tomorrow" said a day after the owner wrote it is another day.
    pub fn another_day(&self, lines: &[(bool, &str)], at: NaiveDateTime) -> bool {
        let today = self.today_there();
        let of_it = |t: &str| self.days_named(t).into_iter().filter(|d| Some(*d) != today || Some(at.date()) == today || universal::says_hour(t, at)).collect::<Vec<_>>();
        let last = |side: bool| lines.iter().rev().filter(|(theirs, _)| *theirs == side).map(|(_, t)| of_it(t)).find(|d| !d.is_empty());
        last(true).or_else(|| last(false)).is_some_and(|days| !days.iter().any(|d| *d == at.date() || *d + Duration::days(7) == at.date()))
    }

    /// `text` of the owner's names the day of `at`.
    pub fn names_time(&self, text: &str, at: NaiveDateTime) -> bool {
        let from = self.asked_on.into_iter().chain(self.today()).chain(self.bases.iter().copied());
        from.into_iter().any(|d| said_day::days_of(text, d).contains(&at.date()))
    }

    /// The offer `args` of the call's tool with the day and the money as they were said.
    pub fn offer(&self, args: &Value, theirs: &[&str], ours: &[&str]) -> Value {
        let mut out = super::as_said::with_their_total(args, theirs);
        let shifts = self.shifts(theirs, ours);
        for key in ["action", "notes", "conditions"] {
            if let Some(text) = args.get(key).and_then(Value::as_str) {
                out[key] = json!(right_days(text, &shifts));
            }
        }
        if let Some((day, time)) = args.get("time_local").and_then(Value::as_str).and_then(|t| t.trim().split_at_checked(10)) {
            if let Ok(day) = NaiveDate::parse_from_str(day, "%Y-%m-%d") {
                let own: Vec<&str> = ["action", "notes", "conditions"].iter().filter_map(|k| args.get(*k).and_then(Value::as_str)).collect();
                let offered = self.day_offered(day, theirs, ours, &shifts);
                // The hour of the offer was said with one day and no other, by the other
                // side, and the date is that day counted from another day than theirs: the
                // day they said (visit-pa-01: "ਪਰਸੋਂ, at four only" for January 3, handed
                // over as "Saturday, Jan 2"). That the day beside it was named on the call
                // as well tells nothing against it where that was for another hour: the
                // appointment that is being moved is tomorrow's. The offer's own words for
                // the day go with its date.
                let at = time.get(1..6).and_then(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").ok()).map(|t| day.and_time(t));
                let all: Vec<&str> = theirs.iter().chain(ours).copied().collect();
                let said = at.zip(self.today()).filter(|_| offered == day && super::consent::on()).and_then(|(at, today)| day_with_hour(theirs, &all, at, today)).filter(|one| self.counted_elsewhere(day, *one));
                if let Some(one) = said {
                    for key in ["action", "notes", "conditions"] {
                        if let Some(text) = out.get(key).and_then(Value::as_str).map(str::to_string) {
                            out[key] = json!(month_day_put_right(&right_days(&text, &[(day, one)]), day, one));
                        }
                    }
                }
                let fixed = said.unwrap_or(if offered == day { self.day_as_worded(day, &own) } else { offered });
                out["time_local"] = json!(format!("{fixed}{time}"));
            }
        }
        let field = args.get("currency").and_then(Value::as_str).and_then(universal::iso_currency);
        let priced = theirs.iter().rev().find(|t| universal::names_shared_money(t, &self.currency));
        if let Some(code) = priced.and_then(|t| universal::currency_said(t, field.clone(), &self.currency)).filter(|_| field.is_some()) {
            out["currency"] = json!(code);
        }
        out
    }

    fn day_offered(&self, day: NaiveDate, theirs: &[&str], ours: &[&str], shifts: &[(NaiveDate, NaiveDate)]) -> NaiveDate {
        if let Some((_, right)) = shifts.iter().find(|(wrong, _)| *wrong == day) {
            return *right;
        }
        let Some(today) = self.today() else { return day };
        let all: Vec<&str> = theirs.iter().chain(ours).copied().collect();
        match named_in(&all, today)[..] {
            // One day was named, and the model counted it from another day than theirs.
            [one] if self.counted_elsewhere(day, one) => one,
            // The date has nothing to do with the call: a year that is over, or months away
            // from the one day anybody named, and its number was said by nobody. As the
            // call's result reads it ([`Self::day_agreed`]).
            [one] if (one - day).num_days().abs() > 60 && !all.iter().any(|l| universal::numbers_in(l).contains(&(i128::from(day.day()) * universal::MILLI))) => one,
            _ => day,
        }
    }

    /// The `day` a model wrote for an offer whose `own` words (its action, notes and
    /// conditions, in the owner's language) count one day ("the day after tomorrow at 4
    /// pm"): where the date is that many days on from the UTC day and not from theirs, the
    /// words say what was meant. For a call in a language whose days the lists do not have
    /// (visit-pa-01: just past midnight there, "ਪਰਸੋਂ" came out a day early): nothing said
    /// on it tells then. Only while the owner's day is theirs: else "tomorrow" in the
    /// model's words may be the owner's, and the date stands as it was written.
    fn day_as_worded(&self, day: NaiveDate, own: &[&str]) -> NaiveDate {
        let Some(today) = self.today() else { return day };
        if self.owner_today() != Some(today) {
            return day;
        }
        let mut counts: Vec<i64> = own.iter().filter_map(|t| said_day::counted_one(t, today)).collect();
        counts.sort_unstable();
        counts.dedup();
        let [n] = counts[..] else { return day };
        let right = today + Duration::days(n);
        let elsewhere = self.bases.iter().any(|b| *b != today && *b + Duration::days(n) == day);
        if day != right && elsewhere { right } else { day }
    }

    /// The day an offer is written for (`args` of the call's tool, as [`Self::offer`] left
    /// them) is one that nothing on the call bears out, and the owner's card would show a date
    /// nobody named:
    /// - its own words count a day ("the day after tomorrow") and the date is not that many
    ///   days on from the day at the place, or
    /// - its words count none, and the date is none of the days the call names as far as the
    ///   lists can read them: also where they read none at all, as in a language they do not
    ///   have (visit-pa-01: "ਪਰਸੋਂ" was in no list, and the card had the model's own date).
    /// Not where somebody on the call named that day, by a word, a weekday or its number, nor
    /// where it is one of `wanted`, the days the errand asks for. Where the day at the place
    /// is not known nothing can be told, and it stands as written.
    pub fn offer_day_differs(&self, args: &Value, theirs: &[&str], ours: &[&str], wanted: &[NaiveDate]) -> bool {
        let Some(today) = self.today() else { return false };
        let Some(day) = args.get("time_local").and_then(Value::as_str).and_then(|t| t.trim().get(..10)).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else { return false };
        let all: Vec<&str> = theirs.iter().chain(ours).copied().collect();
        let named = named_in(&all, today);
        let number = |l: &&str| universal::numbers_in(l).contains(&(i128::from(day.day()) * universal::MILLI));
        let next_week = all.iter().any(|l| steps(l).next_week) && (1..=14).contains(&(day - today).num_days());
        if wanted.contains(&day) {
            return false;
        }
        // They said the hour of the offer with one day, nobody said it with another, and the
        // date is not that day: somebody having named the date for something else (the
        // appointment that is moved away from it) does not bear it out.
        let at = args.get("time_local").and_then(Value::as_str).and_then(|t| t.trim().get(11..16)).and_then(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").ok()).map(|t| day.and_time(t));
        let on = super::consent::on();
        if on && at.and_then(|at| day_with_hour(theirs, &all, at, today)).is_some_and(|one| one != day && one + Duration::days(7) != day) {
            return true;
        }
        if named.iter().any(|n| *n == day || *n + Duration::days(7) == day) || all.iter().any(|l| number(l)) || next_week {
            return false;
        }
        let mut counts: Vec<i64> = ["action", "notes", "conditions"].iter().filter_map(|k| args.get(*k).and_then(Value::as_str)).filter_map(|t| said_day::counted_one(t, today)).collect();
        counts.sort_unstable();
        counts.dedup();
        match counts[..] {
            [n] => today + Duration::days(n) != day,
            // The call names days the lists can read, and the date is none of them. Or it
            // names none that they can read, the errand asks for no such day, and the other
            // side did say the hour of the offer: the day they said it for may be in a
            // language the lists do not have, and the date is the model's own count. The
            // owner is not shown it as if it were sure.
            [] => !named.is_empty() || (on && at.is_some_and(|at| theirs.iter().any(|t| universal::says_hour(t, at)))),
            _ => false,
        }
    }

    /// The days named in `lines`, all that was said on the call.
    pub fn named(&self, lines: &[&str]) -> Vec<NaiveDate> {
        self.today().map(|today| named_in(lines, today)).unwrap_or_default()
    }

    /// The days the owner's `words` name, from their today or from that of the place.
    pub fn own_days(&self, words: &str) -> Vec<NaiveDate> {
        let from = self.asked_on.into_iter().chain(self.now.map(|n| n.date()));
        from.flat_map(|d| said_day::days_of(words, d)).collect()
    }

    /// The lines of the result's request on the day it was there, the days they count from it.
    pub fn told(&self) -> String {
        let Some(today) = self.today() else { return String::new() };
        let day = |n: i64| (today + Duration::days(n)).format("%A %Y-%m-%d").to_string();
        let days: Vec<String> = (3..14).map(day).collect();
        format!(
            " Where the other side is, it is {}. Every day that either side counts on the call is counted from there: today is {}, tomorrow {}, the day after tomorrow {}, then {}.",
            self.now.unwrap_or_default().format("%Y-%m-%d %H:%M (%A)"),
            day(0),
            day(1),
            day(2),
            days.join(", ")
        )
    }
}

/// The one day that is named on the call together with the hour of `at`: by a line of
/// `theirs`, and by no line of `all` (both sides') for another day or for more than one.
fn day_with_hour(theirs: &[&str], all: &[&str], at: NaiveDateTime, today: NaiveDate) -> Option<NaiveDate> {
    // With the days a line counts on from one it names: "Friday is full, the next day at three".
    let of = |l: &&str| Some(named_in(std::slice::from_ref(l), today)).filter(|d| !d.is_empty() && universal::says_hour(l, at));
    let mut days: Vec<NaiveDate> = all.iter().filter_map(of).flatten().collect();
    days.sort_unstable();
    days.dedup();
    let [one] = days[..] else { return None };
    theirs.iter().filter_map(of).any(|d| d == [one]).then_some(one)
}

/// The months as a model writes them in an offer's words, whole or cut short.
const MONTHS_EN: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// `text` with the day `wrong` as `right` where it is written as a month and its number in
/// English ("Jan 2", "2nd of January" is not): once in it, or it stays as it is.
fn month_day_put_right(text: &str, wrong: NaiveDate, right: NaiveDate) -> String {
    let month = |d: NaiveDate| MONTHS_EN[d.month0() as usize];
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).collect::<String>().to_lowercase();
    let is_month = |w: &str| letters(w).len() >= 3 && month(wrong).starts_with(&letters(w));
    let is_day = |w: &str| !w.contains(':') && w.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u32>().ok() == Some(wrong.day()) && ["", "st", "nd", "rd", "th"].contains(&letters(w).as_str());
    let words: Vec<&str> = text.split(' ').collect();
    let pairs: Vec<(usize, usize)> = (1..words.len()).filter_map(|i| if is_month(words[i - 1]) && is_day(words[i]) { Some((i - 1, i)) } else if is_day(words[i - 1]) && is_month(words[i]) { Some((i, i - 1)) } else { None }).collect();
    let [(m, d)] = pairs[..] else { return text.to_string() };
    let mut out: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    let around = |w: &str| (w.chars().take_while(|c| !c.is_alphanumeric()).collect::<String>(), w.chars().rev().take_while(|c| !c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect::<String>());
    let (lead, tail) = around(words[d]);
    out[d] = format!("{lead}{}{tail}", right.day());
    if wrong.month() != right.month() {
        let (lead, tail) = around(words[m]);
        let was: String = words[m].chars().filter(|c| c.is_alphabetic()).collect();
        let name = if was.len() <= 3 { &month(right)[..3] } else { month(right) };
        let name = if was.chars().next().is_some_and(char::is_uppercase) { format!("{}{}", name[..1].to_uppercase(), &name[1..]) } else { name.to_string() };
        out[m] = format!("{lead}{name}{tail}");
    }
    out.join(" ")
}

/// The days `lines` count on from another one that is named in them, or from today.
fn counted_on(lines: &[&str], today: NaiveDate) -> Vec<NaiveDate> {
    let on: Vec<i64> = lines.iter().flat_map(|l| steps(l).days).collect();
    if on.is_empty() {
        return Vec::new();
    }
    let from: Vec<NaiveDate> = lines.iter().flat_map(|l| said_day::days_of(l, today)).collect();
    // "In two days" may be from today also where a day was named; "the day after" is not.
    on.iter().flat_map(|n| from.iter().copied().chain((from.is_empty() || *n > 1).then_some(today)).map(|d| d + Duration::days(*n))).collect()
}

/// Every day named in `lines`, each once, `today` being the date.
fn named_in(lines: &[&str], today: NaiveDate) -> Vec<NaiveDate> {
    let mut out: Vec<NaiveDate> = lines.iter().flat_map(|l| said_day::days_of(l, today)).collect();
    out.extend(counted_on(lines, today));
    out.sort_unstable();
    out.dedup();
    out
}

/// The weekdays as the owner reads them, Monday first.
const WEEKDAYS: &[[&str; 7]] = &[
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
    ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"],
    ["週一", "週二", "週三", "週四", "週五", "週六", "週日"],
    ["周一", "周二", "周三", "周四", "周五", "周六", "周日"],
    ["禮拜一", "禮拜二", "禮拜三", "禮拜四", "禮拜五", "禮拜六", "禮拜日"],
    ["月曜", "火曜", "水曜", "木曜", "金曜", "土曜", "日曜"],
    ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"],
    ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"],
    ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"],
    ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
    ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"],
    ["Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu"],
    ["thứ hai", "thứ ba", "thứ tư", "thứ năm", "thứ sáu", "thứ bảy", "chủ nhật"],
    ["วันจันทร์", "วันอังคาร", "วันพุธ", "วันพฤหัสบดี", "วันศุกร์", "วันเสาร์", "วันอาทิตย์"],
    ["الاثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت", "الأحد"],
];

/// `text` with `new` for `old` wherever `is_it` says so of what stands before and after it.
fn put(text: &str, old: &str, new: &str, is_it: impl Fn(&str, &str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices(old) {
        let end = at + old.len();
        if is_it(&text[..at], &text[end..]) {
            out.push_str(&text[from..at]);
            out.push_str(new);
            from = end;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// `text` with the year `is` for `was`; a price in braces and a longer number stay.
pub fn right_year(text: &str, was: &str, is: &str) -> String {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_numeric() || matches!(c, '{' | '}'));
    put(text, was, is, |before, after| !part(before.chars().next_back()) && !part(after.chars().next()))
}

/// Before a weekday: each of them, and no day of the call ("every Friday they close early").
const EVERY: &[&str] = &[
    "every", "each", "cada", "los", "chaque", "tous les", "jeden", "jede", "jedem", "immer", "toda", "todo", "todas as", "todos os", "setiap", "tiap", "mỗi", "كل", "black", "good",
];
const EVERY_GLUED: &[&str] = &["每", "毎", "毎週", "毎週の", "매주", "ทุก", "ทุกๆ"];
/// Before "thứ hai" it is the second of them, and not Monday.
const ORDINAL_VI: &[&str] = &[
    "lần", "tầng", "người", "cái", "chiếc", "căn", "số", "phần", "món", "ly", "lượt", "bước", "đợt", "tuần", "mũi", "buổi", "phòng", "con", "hạng", "loại", "ca", "điều", "việc", "hộp", "suất", "khách", "chuyến", "tháng", "năm", "lớp", "bài", "bên", "cửa", "đơn", "câu", "ngày", "giờ", "dãy", "hàng", "tòa", "đường", "ngõ",
];

/// The name of a weekday that stands between `before` and `after` is a day: 週一 in 每週一次
/// is none, nor "thứ hai" in "lần thứ hai", "Minggu" in "Minggu depan" (next week).
fn is_weekday(name: &str, before: &str, after: &str) -> bool {
    let (prev, next) = (before.chars().next_back(), after.chars().next());
    if EVERY_GLUED.iter().any(|w| before.trim_end().ends_with(w)) {
        return false;
    }
    if name.starts_with(['週', '周', '星', '禮']) {
        // 兩個星期一次, and not 這個星期一.
        let counted = before.trim_end_matches(['個', '个']).ends_with(['一', '兩', '两', '二', '三', '四', '五', '六', '幾', '几', '數', '数', '半', '整', '單', '单', '雙', '双']);
        let times = (after.starts_with('次') && !after.starts_with("次日"))
            || after.starts_with(['趟', '遍'])
            || (after.starts_with('天') && !after.starts_with("天氣") && !after.starts_with("天气"))
            || (after.starts_with('回') && !after.chars().nth(1).is_some_and(|c| "診诊覆复電电來来家去店報报程國国".contains(c)));
        return !counted && !times;
    }
    // Written without spaces, or with what belongs to it against the word.
    if name.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3)) {
        return !after.starts_with("大工");
    }
    let words = |s: &str| s.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect::<Vec<_>>();
    let (left, right) = (words(before), words(after));
    let last = left.last().map(String::as_str).unwrap_or_default();
    let last_two = left[left.len().saturating_sub(2)..].join(" ");
    let beside = before.chars().next_back().is_some_and(char::is_whitespace);
    if beside && EVERY.iter().any(|w| *w == last || *w == last_two) {
        return false;
    }
    if name.starts_with('ا') {
        let two = name == "الاثنين" && (["كلا", "نحن", "أنتما", "هما", "بين", "هذين"].contains(&last) || right.first().is_some_and(|w| ["معا", "معًا", "معاً"].contains(&w.as_str())));
        return !two && !next.is_some_and(char::is_alphabetic);
    }
    if prev.is_some_and(char::is_alphabetic) {
        return false;
    }
    match name {
        "Minggu" if last != "hari" && right.first().is_some_and(|w| ["depan", "ini", "lalu", "kemarin", "pertama", "kedua", "ketiga", "berikutnya", "hadapan"].contains(&w.as_str())) => return false,
        _ if name.starts_with("thứ") && ORDINAL_VI.contains(&last) => return false,
        _ => {}
    }
    // "Montagabend" is Monday's; "montags" and "lundis" are all of them.
    let german = name.ends_with("tag") || name == "Mittwoch";
    !next.is_some_and(char::is_alphabetic) || (german && ["abend", "morgen", "früh", "nachmittag", "vormittag", "mittag", "nacht"].iter().any(|w| after.starts_with(w)))
}

/// `text` with the days of `shifts` as they were meant, by date or by weekday.
pub fn right_days(text: &str, shifts: &[(NaiveDate, NaiveDate)]) -> String {
    for (wrong, right) in shifts {
        let digit = |c: Option<char>| c.is_some_and(char::is_numeric);
        let mut out = put(text, &wrong.to_string(), &right.to_string(), |before, after| !digit(before.chars().next_back()) && !digit(after.chars().next()));
        let (w, r) = (wrong.weekday().num_days_from_monday() as usize, right.weekday().num_days_from_monday() as usize);
        for names in WEEKDAYS {
            let day = |name: &'static str| move |before: &str, after: &str| is_weekday(name, before, after);
            if !out.match_indices(names[r]).any(|(at, name)| day(names[r])(&out[..at], &out[at + name.len()..])) {
                out = put(&out, names[w], names[r], day(names[w]));
            }
        }
        // Each is one step on: what is right now is not to be moved again.
        if out != text {
            return out;
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(if m == 1 { 2027 } else { 2026 }, m, d).unwrap()
    }

    /// It is New Year's Eve there, already or still, and the day before in UTC.
    fn eve() -> CallPlace {
        CallPlace { now: date(12, 31).and_hms_opt(3, 0, 0), sure: true, bases: vec![date(12, 31), date(12, 30)], asked_on: Some(date(12, 31)), ..Default::default() }
    }

    /// ask-en-04, delivery-zh-TW-02, delivery-th-01, ask-id-01: "tomorrow" at three in the
    /// morning came out as today, counted from the UTC day.
    #[test]
    fn an_offer_is_for_the_day_they_said() {
        for (said, written, want) in [
            ("Your results are out. Can you come in tomorrow at ten am?", "2026-12-31T10:00", "2027-01-01T10:00"),
            ("好，明天早上九點送過去，總共830元。", "2026-12-31T09:00", "2027-01-01T09:00"),
            ("พรุ่งนี้เที่ยงได้ค่ะ มัดจำ 300 บาท", "2026-12-31T12:00", "2027-01-01T12:00"),
            ("Mañana a las diez puede venir.", "2026-12-31T10:00", "2027-01-01T10:00"),
            ("Demain à dix heures, c'est possible.", "2026-12-31T10:00", "2027-01-01T10:00"),
            ("明日の10時でしたら空いております。", "2026-12-31T10:00", "2027-01-01T10:00"),
            ("Jutro o dziesiątej jest wolne.", "2026-12-31T10:00", "2027-01-01T10:00"),
            ("Homseks on vaba aeg kell 8:50.", "2026-12-31T08:50", "2027-01-01T08:50"),
            ("நாளைக்கு காலை பத்து மணி சரி.", "2026-12-31T10:00", "2027-01-01T10:00"),
            // As it was said: nothing to move.
            ("Tomorrow at ten?", "2027-01-01T10:00", "2027-01-01T10:00"),
            ("Today at six, or tomorrow at ten?", "2026-12-31T18:00", "2026-12-31T18:00"),
            ("Ten o'clock is fine.", "2026-12-31T10:00", "2026-12-31T10:00"),
        ] {
            let out = eve().offer(&json!({"action": "come in", "time_local": written}), &[said], &[]);
            assert_eq!(out["time_local"], want, "{said}");
        }
        let said = "Ada suku cadang yang baru datang besok, jadi baru bisa selesai lusa sore.";
        let out = eve().offer(&json!({"action": "Motorcycle ready on Friday afternoon", "time_local": ""}), &[said], &[]);
        assert_eq!(out["action"], "Motorcycle ready on Saturday afternoon");
        // hotel-de-01: only the AI had said the day.
        let ours = "Ich hätte gerne ein Familienzimmer für Freitag, den ersten Januar.";
        let out = eve().offer(&json!({"action": "Zimmer", "time_local": "2026-12-31 21:00"}), &["Check-in nur bis 21 Uhr."], &[ours]);
        assert_eq!(out["time_local"], "2027-01-01 21:00");
        let none = CallPlace::default().offer(&json!({"action": "x", "time_local": "2026-12-31T10:00"}), &["Tomorrow at ten?"], &[]);
        assert_eq!(none["time_local"], "2026-12-31T10:00", "no clock, no change");
    }

    /// visit-pa-01 (press-1): twenty minutes past midnight in India on January 1, the day
    /// before in UTC. They said "ਪਰਸੋਂ" (the day after tomorrow), which the lists of days
    /// do not have; the model wrote January 2 and called it the day after tomorrow itself,
    /// and the owner's card had the wrong date. At fixed times: around midnight, over the
    /// year and the month, and with the owner a day apart from the place.
    #[test]
    fn a_day_the_offer_counts_itself_is_counted_from_their_day() {
        // The day they said with the hour counts with the voice floor on only (the "v27p" ones).
        crate::errands::consent::ON_HERE.with(|on| on.set(true));
        let at = |y: i32, m: u32, d: u32, h: u32, min: u32| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap();
        let day = |y: i32, m: u32, d: u32| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let theirs = ["ਕੱਲ੍ਹ ਤਾਂ ਨਹੀਂ ਹੋਣਾ। ਪਰਸੋਂ", "ਪਰਸੋਂ ਸਿਰਫ਼ ਸ਼ਾਮ ਦੇ ਚਾਰ ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ, ਚਾਰ ਵਜੇ ਚੱਲੇਗਾ?"];
        let ours = ["ਮੈਂ ਕੱਲ੍ਹ ਦੀ ਨਹੀਂ, ਪਰਸੋਂ ਲਈ ਬੇਨਤੀ ਕਰ ਰਿਹਾ ਹਾਂ ਜੀ। ਕਿਰਪਾ ਕਰਕੇ ਦੱਸੋ ਪਰਸੋਂ ਕਿਹੜਾ ਸਮਾਂ ਖਾਲੀ ਹੈ?"];
        let after = "Reschedule appointment to the day after tomorrow at 4 PM";
        let mut wrong = Vec::new();
        for (name, now, owner, utc, action, written, want) in [
            // Just past midnight there, over the year: the call as it was, and as the model got it right the second time.
            ("pa-01 press-1", at(2027, 1, 1, 0, 21), day(2027, 1, 1), day(2026, 12, 31), after, "2027-01-02T16:00", "2027-01-03T16:00"),
            ("pa-01 press-2", at(2027, 1, 1, 0, 21), day(2027, 1, 1), day(2026, 12, 31), after, "2027-01-03T16:00", "2027-01-03T16:00"),
            ("tomorrow, over the year", at(2027, 1, 1, 0, 21), day(2027, 1, 1), day(2026, 12, 31), "Come in tomorrow at 10", "2027-01-01T10:00", "2027-01-02T10:00"),
            // Before midnight there the UTC day is theirs: nothing to put right.
            ("before midnight", at(2026, 12, 31, 23, 40), day(2026, 12, 31), day(2026, 12, 31), after, "2027-01-02T16:00", "2027-01-02T16:00"),
            // Over the month.
            ("over the month", at(2027, 2, 1, 0, 30), day(2027, 2, 1), day(2027, 1, 31), after, "2027-02-02T16:00", "2027-02-03T16:00"),
            ("over the month, right", at(2027, 2, 1, 0, 30), day(2027, 2, 1), day(2027, 1, 31), after, "2027-02-03T16:00", "2027-02-03T16:00"),
            // The owner is a day ahead of the place, or behind it: "tomorrow" in the model's
            // words may be theirs, and the date stands as written.
            ("the owner a day ahead", at(2026, 12, 31, 20, 0), day(2027, 1, 1), day(2027, 1, 1), "Book for tomorrow at 10", "2027-01-02T10:00", "2027-01-02T10:00"),
            ("the owner a day behind", at(2027, 1, 1, 9, 0), day(2026, 12, 31), day(2027, 1, 1), "Book for tomorrow at 10", "2027-01-01T10:00", "2027-01-01T10:00"),
            // No day counted in the offer's words: as written.
            ("no day in its words", at(2027, 1, 1, 0, 21), day(2027, 1, 1), day(2026, 12, 31), "Reschedule appointment to 4 PM", "2027-01-02T16:00", "2027-01-02T16:00"),
            // press-1 of v27p as it was: the offer's words had a weekday and a date, both a day
            // early, and no "day after tomorrow". They said the day with that hour.
            ("pa-01 v27p", at(2027, 1, 1, 4, 28), day(2027, 1, 1), day(2026, 12, 31), "Reschedule doctor appointment to Saturday, Jan 2 at 4:00 PM", "2027-01-02T16:00", "2027-01-03T16:00"),
            ("pa-01 v27p, right", at(2027, 1, 1, 4, 28), day(2027, 1, 1), day(2026, 12, 31), "Reschedule doctor appointment to Sunday, Jan 3 at 4:00 PM", "2027-01-03T16:00", "2027-01-03T16:00"),
            // After 05:30 there the UTC day is theirs: the model's count is theirs, and stands.
            ("pa-01 v27p, same day in UTC", at(2027, 1, 1, 9, 0), day(2027, 1, 1), day(2027, 1, 1), "Reschedule doctor appointment to Saturday, Jan 2 at 4:00 PM", "2027-01-02T16:00", "2027-01-02T16:00"),
        ] {
            let place = CallPlace { now: Some(now), sure: true, bases: vec![owner, utc], asked_on: Some(owner), ..Default::default() };
            // What was said on that call; the others with nothing said, for the offer's own words alone.
            let (theirs, ours): (&[&str], &[&str]) = if name.starts_with("pa-01 v27p") {
                (&V27P_THEIRS, &V27P_OURS)
            } else if name.starts_with("pa-01") {
                (&theirs, &ours)
            } else {
                (&[], &[])
            };
            let out = place.offer(&json!({"action": action, "time_local": written}), theirs, ours);
            if out["time_local"] != want {
                wrong.push(format!("{name}: {} for {want}", out["time_local"]));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        // The offer's own words say the day its date says: the card shows both.
        for (now, utc, action, written, want, date) in [
            (at(2027, 1, 1, 4, 28), day(2026, 12, 31), "Reschedule doctor appointment to Saturday, Jan 2 at 4:00 PM", "2027-01-02T16:00", "Reschedule doctor appointment to Sunday, Jan 3 at 4:00 PM", "2027-01-03T16:00"),
            (at(2027, 1, 30, 0, 30), day(2027, 1, 29), "Move the appointment to Sunday, January 31, 4 PM", "2027-01-31T16:00", "Move the appointment to Monday, February 1, 4 PM", "2027-02-01T16:00"),
            (at(2027, 1, 1, 4, 28), day(2026, 12, 31), "把看診改到 2027-01-02 星期六下午四點", "2027-01-02T16:00", "把看診改到 2027-01-03 星期日下午四點", "2027-01-03T16:00"),
        ] {
            let place = CallPlace { now: Some(now), sure: true, bases: vec![now.date(), utc], asked_on: Some(now.date()), ..Default::default() };
            let out = place.offer(&json!({"action": action, "time_local": written}), &V27P_THEIRS, &V27P_OURS);
            assert_eq!((out["action"].as_str(), out["time_local"].as_str()), (Some(want), Some(date)), "{action}");
            // The switch off: as it was written.
            crate::errands::consent::ON_HERE.with(|on| on.set(false));
            let out = place.offer(&json!({"action": action, "time_local": written}), &V27P_THEIRS, &V27P_OURS);
            assert_eq!((out["action"].as_str(), out["time_local"].as_str()), (Some(action), Some(written)), "off: {action}");
            crate::errands::consent::ON_HERE.with(|on| on.set(true));
        }
        crate::errands::consent::ON_HERE.with(|on| on.set(false));
    }

    /// visit-pa-01 (press-1 of v27p) up to the offer, as the program heard it (simulated,
    /// the name made up).
    const V27P_THEIRS: [&str; 2] = ["ਹੈਲੋ, ਡਾਕਟਰ ਸਾਹਿਬ ਦਾ ਕਲੀਨਿਕ, ਦੱਸੋ ਕੀ ਕੰਮ ਹੈ?", "ਪਰਸੋਂ ਸਿਰਫ਼ 4:00 ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ 4:00 ਵਜੇ ਚੱਲੂਗਾ?"];
    const V27P_OURS: [&str; 1] = ["ਅੱਜ ਲਈ ਸਤਿ ਸ੍ਰੀ ਅਕਾਲ। ਮੈਂ ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ ਵੱਲੋਂ ਏਆਈ ਸਹਾਇਕ ਵਜੋਂ ਕਾਲ ਕਰ ਰਿਹਾ ਹਾਂ। ਮੈਂ ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਨੂੰ ਬਦਲ ਕੇ ਪਰਸੋਂ ਉਸੇ ਸਮੇਂ ਕਰਵਾਉਣਾ ਚਾਹੁੰਦਾ ਸੀ।"];

    /// The owner's card never shows a date that nothing on the call bears out: an offer
    /// whose day differs is given back, and the second time goes without its day. At a fixed
    /// moment, twenty minutes past midnight on a Wednesday, the day before in UTC.
    #[test]
    fn an_offers_day_that_nobody_named_is_told_apart() {
        crate::errands::consent::ON_HERE.with(|on| on.set(true));
        let day = |d: u32| NaiveDate::from_ymd_opt(2031, 1, d).unwrap();
        let place = CallPlace { now: day(1).and_hms_opt(0, 21, 0), sure: true, bases: vec![day(1), NaiveDate::from_ymd_opt(2030, 12, 31).unwrap()], asked_on: Some(day(1)), ..Default::default() };
        let mut wrong = Vec::new();
        for (name, action, written, theirs, ours, wanted, differs) in [
            // They named a day the lists read, and the offer is for another.
            ("another than they said", "Appointment at 4 PM", "2031-01-02T16:00", vec!["We only have Friday at 4 pm."], vec![], vec![], true),
            ("another than they said, zh", "看診", "2031-01-05T16:00", vec!["只有後天下午四點有空。"], vec![], vec![], true),
            ("as they said", "Appointment at 4 PM", "2031-01-03T16:00", vec!["We only have Friday at 4 pm."], vec![], vec![], false),
            ("a week on from the weekday", "Appointment at 4 PM", "2031-01-10T16:00", vec!["We only have Friday at 4 pm."], vec![], vec![], false),
            ("its number was said", "Appointment at 4 PM", "2031-01-06T16:00", vec!["Tomorrow is full. The 6th at 4 pm?"], vec![], vec![], false),
            ("the AI named it", "Appointment at 4 PM", "2031-01-03T16:00", vec!["That works."], vec!["Would Friday at 4 pm work?"], vec![], false),
            // Its own words count a day, and the date is not that day.
            ("its words say the day after, the date does not", "Reschedule to the day after tomorrow at 4 PM", "2031-01-05T16:00", vec![], vec![], vec![], true),
            ("its words and its date agree", "Reschedule to the day after tomorrow at 4 PM", "2031-01-03T16:00", vec!["ਕੱਲ੍ਹ ਤਾਂ ਨਹੀਂ ਹੋਣਾ। ਪਰਸੋਂ"], vec![], vec![], false),
            // The day the errand asks for is nobody's to doubt.
            ("the day asked for", "Appointment at 3 PM", "2031-01-02T15:00", vec!["Friday is free as well."], vec![], vec![day(2)], false),
            // "ਪਰਸੋਂ" is read now, and the offer is for the day before it.
            ("another than they said, pa", "Appointment at 4 PM", "2031-01-02T16:00", vec!["ਪਰਸੋਂ ਸਿਰਫ਼ ਸ਼ਾਮ ਦੇ ਚਾਰ ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ।"], vec![], vec![], true),
            ("as they said, pa", "Appointment at 4 PM", "2031-01-03T16:00", vec!["ਪਰਸੋਂ ਸਿਰਫ਼ ਸ਼ਾਮ ਦੇ ਚਾਰ ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ।"], vec![], vec![], false),
            // The AI named tomorrow for the appointment that is moved; they said the day after with the hour.
            ("named for another hour, pa", "Reschedule to Thursday at 4 PM", "2031-01-02T16:00", V27P_THEIRS.to_vec(), V27P_OURS.to_vec(), vec![], true),
            ("named for another hour, pa, as they said", "Reschedule to Friday at 4 PM", "2031-01-03T16:00", V27P_THEIRS.to_vec(), V27P_OURS.to_vec(), vec![], false),
            ("two days with that hour", "Appointment at 4 PM", "2031-01-03T16:00", vec!["Tomorrow at 4 is taken.", "Yes, that works."], vec!["Would Friday at 4 pm work?"], vec![], false),
            ("as they said, ur", "Appointment at 4 PM", "2031-01-03T16:00", vec!["پرسوں شام چار بجے کا وقت خالی ہے۔"], vec![], vec![], false),
            ("three days on, hi", "Appointment at 4 PM", "2031-01-04T16:00", vec!["नरसों शाम चार बजे आ जाइए।"], vec![], vec![], false),
            ("three days on, bn", "Appointment at 4 PM", "2031-01-04T16:00", vec!["তরশু বিকেল চারটায় আসুন।"], vec![], vec![], false),
            ("three days on, de", "Termin um 16 Uhr", "2031-01-04T16:00", vec!["Überübermorgen um 16 Uhr hätten wir etwas frei."], vec![], vec![], false),
            // A language whose days are in no list, and no day in the offer's words: nobody
            // can say that the date is theirs, and it is not shown as if it were.
            ("nothing read", "Appointment at 4 PM", "2031-01-02T16:00", vec!["ከነገ ወዲያ 4:00 ሰዓት ብቻ ነው ክፍት ያለን።"], vec![], vec![], true),
            ("nothing read, the day asked for", "Appointment at 4 PM", "2031-01-02T16:00", vec!["ከነገ ወዲያ 4:00 ሰዓት ብቻ ነው ክፍት ያለን።"], vec![], vec![day(2)], false),
            ("nobody named a day", "Appointment at 4 PM", "2031-01-01T16:00", vec!["We only have 4 pm."], vec![], vec![], true),
            // Nothing to tell by: neither a day nor the hour of the offer in anything they said.
            ("nothing read, the hour neither", "Appointment at 4 PM", "2031-01-02T16:00", vec!["ከነገ ወዲያ በአራት ሰዓት ብቻ ነው ክፍት ያለን።"], vec![], vec![], false),
            ("nothing said", "Pick-up", "2031-01-05T15:00", vec![], vec![], vec![], false),
            ("no day at all", "Haircut", "", vec!["We only have Friday at 4 pm."], vec![], vec![], false),
        ] {
            let got = place.offer_day_differs(&json!({"action": action, "time_local": written}), &theirs, &ours, &wanted);
            if got != differs {
                wrong.push(format!("{name}: {got}"));
            }
        }
        // A date of a year that is over, with one day named on the call: the day they said.
        let out = place.offer(&json!({"action": "Pick-up", "time_local": "2030-01-05T15:00"}), &["Tomorrow at 3 pm you can pick it up."], &[]);
        assert_eq!(out["time_local"], "2031-01-02T15:00");
        let unsure = CallPlace { sure: false, ..place.clone() };
        assert!(!unsure.offer_day_differs(&json!({"action": "x", "time_local": "2031-01-02T16:00"}), &["We only have Friday at 4 pm."], &[], &[]), "no clock of theirs, nothing told");
        // The switch off: a day named on the call for something else bears the date out, and
        // one in a language the lists do not have is not doubted, as before.
        crate::errands::consent::ON_HERE.with(|on| on.set(false));
        assert!(!place.offer_day_differs(&json!({"action": "Reschedule to Thursday at 4 PM", "time_local": "2031-01-02T16:00"}), &V27P_THEIRS, &V27P_OURS, &[]));
        assert!(!place.offer_day_differs(&json!({"action": "Appointment at 4 PM", "time_local": "2031-01-02T16:00"}), &["ከነገ ወዲያ 4:00 ሰዓት ብቻ ነው ክፍት ያለን።"], &[], &[]));
        assert!(place.offer_day_differs(&json!({"action": "Appointment at 4 PM", "time_local": "2031-01-02T16:00"}), &["We only have Friday at 4 pm."], &[], &[]));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The owner is a day ahead of the place called.
    #[test]
    fn their_day_counts_where_the_owner_is_ahead() {        let place = CallPlace { now: date(12, 30).and_hms_opt(20, 0, 0), sure: true, bases: vec![date(12, 31)], ..Default::default() };
        let out = place.offer(&json!({"action": "x", "time_local": "2027-01-01T10:00"}), &["Tomorrow at ten works."], &[]);
        assert_eq!(out["time_local"], "2026-12-31T10:00");
        let out = place.offer(&json!({"action": "x", "time_local": "2026-12-31T10:00"}), &["We are open until six today."], &["Would tomorrow at ten work?"]);
        assert_eq!(out["time_local"], "2026-12-31T10:00", "today is only when they close");
    }

    /// visit-fr-01, ca-01, mr-01: last year's date is this one's, or the day in their line;
    /// visit-lv-01: a day nobody named is none.
    #[test]
    fn an_entry_is_on_a_day_somebody_named() {
        let at = |y: i32, m: u32, d: u32| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(10, 0, 0).unwrap();
        for (on, before, given, want) in [
            ("tout est noté pour ce vendredi à dix heures", "", at(2026, 1, 1), Some(at(2027, 1, 1))),
            ("ja tenim la cita per demà a les onze", "", at(2025, 12, 31), Some(at(2027, 1, 1))),
            ("यांची शनिवारी सकाळी साडे-दहा वाजताची अपॉइंटमेंट", "", at(2026, 1, 3), Some(at(2027, 1, 2))),
            ("好，明天十點，幫您登記了", "", at(2025, 1, 1), Some(at(2027, 1, 1))),
            ("Записала вас на завтра на десять", "", at(2026, 1, 1), Some(at(2027, 1, 1))),
            ("Gut, um zehn Uhr", "Geht Samstag?", at(2027, 1, 2), Some(at(2027, 1, 2))),
            ("zobu higiēnai pulksten deviņos no rīta", "parīt, piektdien. 1. janvārī mēs nestrādājam", at(2026, 1, 4), None),
            ("See you at ten", "Tomorrow we are closed", at(2027, 1, 5), None),
            ("Ok, 10:00", "", at(2027, 1, 5), Some(at(2027, 1, 5))),
        ] {
            let read = eve().day_agreed(given, on, &[before, on], &[]);
            assert_eq!(read, want.map_or(DayRead::Unsaid, DayRead::At), "{on}");
        }
    }

    /// It is a Thursday: Friday is tomorrow, and that of next week is not.
    #[test]
    fn as_asked_the_days_wanted_are_those_of_the_right_week() {
        let mut wrong = Vec::new();
        for (when, want) in [
            ("下週五下午三點", vec![date(1, 8)]), ("下周五下午", vec![date(1, 8)]), ("next Friday at 3 pm", vec![date(1, 8)]), ("Friday next week", vec![date(1, 8)]), ("nächsten Freitag", vec![date(1, 8)]), ("vendredi prochain", vec![date(1, 8)]), ("el viernes de la semana que viene", vec![date(1, 8)]), ("来週の金曜日", vec![date(1, 8)]), ("다음 주 금요일", vec![date(1, 8)]),
            ("next Monday", vec![date(1, 4)]), ("週五下午", vec![date(1, 1)]), ("Friday afternoon", vec![date(1, 1)]), ("el próximo viernes", vec![date(1, 1)]), ("the next free one tomorrow", vec![date(1, 1)]), ("後天早上", vec![date(1, 2)]), ("কাল বিকেল ৩টায়", vec![date(1, 1)]),
            ("這個週末", vec![date(1, 2), date(1, 3)]), ("this weekend", vec![date(1, 2), date(1, 3)]), ("下週末", vec![date(1, 9), date(1, 10)]), ("next weekend", vec![date(1, 9), date(1, 10)]), ("下下週五", vec![]), ("the week after next, on Friday", vec![]), ("কালো", vec![]), ("after work", vec![]),
        ] {
            let got = eve().days_wanted(when, when);
            if got != want {
                wrong.push(format!("{when}: {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// visit-et-01: asked for the day after tomorrow, taken for tomorrow.
    #[test]
    fn another_day_than_the_errand_asked_for_is_noticed() {
        let place = CallPlace { now: date(12, 30).and_hms_opt(21, 0, 0), ..eve() };
        for (task, day, other) in [
            ("Lepi kokku korteri vaatamine ülehomme õhtuks.", date(12, 31), true),
            ("Lepi kokku korteri vaatamine ülehomme õhtuks.", date(1, 1), false),
            ("幫我約後天看房", date(12, 31), true),
            ("Prends rendez-vous après-demain", date(1, 2), false),
            ("Pide cita para pasado mañana", date(1, 4), true),
            ("Zapisz mnie na pojutrze", date(12, 31), true),
            ("Book a table", date(12, 31), false),
            ("Tomorrow or the day after tomorrow", date(1, 4), false),
        ] {
            assert_eq!(place.not_the_day_asked(task, &[], day), other, "{task} {day}");
        }
        assert!(!place.not_the_day_asked("幫我約後天看房", &["明天也可以".to_string()], date(1, 1)), "the owner said so");
    }
}
