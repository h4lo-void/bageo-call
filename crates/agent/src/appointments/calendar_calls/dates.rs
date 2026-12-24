// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which day "tomorrow" is counted from, at hours when the local date is not the
//! UTC one: the prompt a call starts with and every answer to the model say it.

use super::*;

struct Case {
    zone: &'static str,
    /// The moment, in UTC.
    at: &'static str,
    /// The same on the owner's clock.
    clock: &'static str,
    stamp: &'static str,
    days: &'static str,
    /// Ten o'clock tomorrow.
    start: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        zone: "Asia/Taipei",
        at: "2030-01-08T19:31:00Z",
        clock: "Now 2030-01-09 03:31 (Wednesday)",
        stamp: "2030-01-09T03:31 (Wednesday)",
        days: "today = Wed 2030-01-09, tomorrow = Thu 2030-01-10",
        start: "2030-01-10T10:00",
    },
    Case {
        zone: "Pacific/Auckland",
        at: "2030-01-08T20:30:00Z",
        clock: "Now 2030-01-09 09:30 (Wednesday)",
        stamp: "2030-01-09T09:30 (Wednesday)",
        days: "today = Wed 2030-01-09, tomorrow = Thu 2030-01-10",
        start: "2030-01-10T10:00",
    },
    Case {
        zone: "America/Los_Angeles",
        at: "2030-01-09T04:30:00Z",
        clock: "Now 2030-01-08 20:30 (Tuesday)",
        stamp: "2030-01-08T20:30 (Tuesday)",
        days: "today = Tue 2030-01-08, tomorrow = Wed 2030-01-09",
        start: "2030-01-09T10:00",
    },
];

/// The time zone belongs to the process, so each one gets its own.
#[tokio::test]
async fn the_prompt_and_every_answer_have_the_local_date() {
    const CHILD_ZONE: &str = "BAGEO_DATE_TEST_ZONE";
    let Ok(zone) = std::env::var(CHILD_ZONE) else {
        let test = format!("{}::the_prompt_and_every_answer_have_the_local_date", module_path!().split_once("::").unwrap().1);
        for case in &CASES {
            let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", &test, "--nocapture"])
                .env(CHILD_ZONE, case.zone)
                .env("TZ", case.zone)
                .output()
                .expect("run the test in a zone of its own");
            let out = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success() && out.contains("1 passed"), "{}\n{out}\n{}", case.zone, String::from_utf8_lossy(&child.stderr));
        }
        return;
    };
    let case = CASES.iter().find(|c| c.zone == zone).unwrap();
    let at = chrono::DateTime::parse_from_rfc3339(case.at).unwrap().to_utc();
    let w = world("rw").await;
    w.had("direct", &on(20, 10), "Alex").await;
    for (kind, shop, calendar) in [("ask me first", false, false), ("shop", true, true), ("everyday", false, true)] {
        let mut rt = settings("direct");
        rt.shop_mode = shop;
        rt.appointment_caller_changes = true;
        let s = if calendar { w.call_with(&rt, CALLER).await } else { ApptSession::for_call(&rt, CALLER).unwrap() };
        assert_eq!((s.looks_at_calendar(), s.changes_bookings()), (calendar, calendar), "{kind}");
        *s.clock.lock().unwrap() = Some(at);

        let opening = s.opening(s.now());
        assert!(opening.starts_with(&s.prompt_stub()) && opening.contains(case.clock) && opening.contains(case.days), "{zone} {kind}: {opening}");
        assert!(!opening.contains('{') && s.new_day_note().contains(case.days), "{zone} {kind}");

        let mut calls = vec![
            (CHECK, json!({ "start": case.start }), false),
            (CHECK, json!({ "start": "tomorrow at ten" }), false),
            (CHECK, json!({ "start": "2030-01-01T10:00" }), false),
            (PROPOSE, json!({ "start": case.start, "title": "Lunch", "confirmed_by_caller": false }), false),
            (PROPOSE, json!({ "start": "", "title": "Lunch", "confirmed_by_caller": true }), false),
            ("no_such_function", json!({}), false),
        ];
        if calendar {
            calls.push((MANAGE, json!({ "action": "cancel", "name": "Alex" }), false));
            calls.push((MANAGE, json!({}), false));
            calls.push((PROPOSE, json!({ "start": case.start, "title": "Lunch", "confirmed_by_caller": true }), true));
        }
        for (name, args, dropped) in calls {
            let v = s.run_tool_unless(&call_of(name, args.clone()), &AtomicBool::new(dropped), &Talk::default()).await;
            assert_eq!(v["now"], case.stamp, "{zone} {kind} {name} {args}: {v}");
            assert_eq!(v["error"] == "unknown_function", name == "no_such_function", "{zone} {kind} {name}: {v}");
        }
        if calendar {
            let v = s.run_tool_unless(&call_of(CHECK, json!({ "start": case.start })), &AtomicBool::new(false), &Talk::default()).await;
            assert_eq!((&v["free"], &v["start"]), (&json!(true), &json!(case.start)), "{zone} {kind}: {v}");
        }
    }
}
