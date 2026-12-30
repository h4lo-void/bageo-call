// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The days of an errand's call, by the clock of the place called. The models count
//! "tomorrow" from the UTC day or from the owner's, and write last year now and then:
//! what was said on the call decides, never their date.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

use super::universal;
use crate::appointments::said_day;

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
        // A day they do name is meant as it stands.
        let named: Vec<NaiveDate> = but.iter().flat_map(|t| said_day::days_of(t, today)).collect();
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
        let named: Vec<NaiveDate> = lines.iter().flat_map(|l| said_day::days_of(l, today)).collect();
        let said = |d: NaiveDate| named.iter().any(|n| *n == d || *n + Duration::days(7) == d);
        if said(day) {
            return DayRead::At(day.and_time(at.time()));
        }
        if let [one] = said_day::days_of(on, today)[..] {
            return DayRead::At(one.and_time(at.time()));
        }
        // A date in a language whose months are not known here still has its number.
        let number = |l: &&str| universal::numbers_in(l).contains(&(i128::from(day.day()) * universal::MILLI));
        if lines.iter().any(|l| number(l)) || (named.is_empty() && !past) {
            return DayRead::At(day.and_time(at.time()));
        }
        DayRead::Unsaid
    }

    /// `day` is not the one the errand asks for, and the owner named it on the call
    /// neither. Only where the errand counts one day ("the day after tomorrow"), from the
    /// owner's today or from theirs.
    pub fn not_the_day_asked(&self, task: &str, owner_said: &[String], day: NaiveDate) -> bool {
        let Some(today) = self.today() else { return false };
        let [n] = said_day::counted(task)[..] else { return false };
        let from: Vec<NaiveDate> = self.asked_on.into_iter().chain([today]).collect();
        let named = |t: &String| from.iter().chain(&self.bases).any(|d| said_day::days_of(t, *d).contains(&day));
        self.asked_on.is_some() && !from.iter().any(|d| *d + Duration::days(n) == day) && !owner_said.iter().any(named)
    }

    /// The offer `args` of the call's tool with the day and the money as they were said.
    pub fn offer(&self, args: &Value, theirs: &[&str], ours: &[&str]) -> Value {
        let mut out = args.clone();
        let shifts = self.shifts(theirs, ours);
        for key in ["action", "notes", "conditions"] {
            if let Some(text) = args.get(key).and_then(Value::as_str) {
                out[key] = json!(right_days(text, &shifts));
            }
        }
        if let Some((day, time)) = args.get("time_local").and_then(Value::as_str).and_then(|t| t.trim().split_at_checked(10)) {
            if let Ok(day) = NaiveDate::parse_from_str(day, "%Y-%m-%d") {
                out["time_local"] = json!(format!("{}{time}", self.day_offered(day, theirs, ours, &shifts)));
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
        let mut named: Vec<NaiveDate> = theirs.iter().chain(ours).flat_map(|t| said_day::days_of(t, today)).collect();
        named.sort_unstable();
        named.dedup();
        match named[..] {
            // One day was named, and this is the one beside it.
            [one] if (one - day).num_days().abs() <= 2 => one,
            _ => day,
        }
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

/// `text` with the days of `shifts` as they were meant, by date or by weekday.
pub fn right_days(text: &str, shifts: &[(NaiveDate, NaiveDate)]) -> String {
    for (wrong, right) in shifts {
        let mut out = text.replace(&wrong.to_string(), &right.to_string());
        let (w, r) = (wrong.weekday().num_days_from_monday() as usize, right.weekday().num_days_from_monday() as usize);
        for names in WEEKDAYS {
            if !out.contains(names[r]) {
                out = out.replace(names[w], names[r]);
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

    /// The owner is a day ahead of the place called.
    #[test]
    fn their_day_counts_where_the_owner_is_ahead() {
        let place = CallPlace { now: date(12, 30).and_hms_opt(20, 0, 0), sure: true, bases: vec![date(12, 31)], ..Default::default() };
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
