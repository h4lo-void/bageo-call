// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Who the answers of the functions speak of. To a caller the owner and the voice on
//! the phone are one person when it answers as the owner: "I'll pass it on to Alex",
//! said by Alex, is what this keeps out. An assistant still passes things on.

use super::*;

const NAME: &str = "王小明";

/// What the model is told to say or ask, wherever it is in an answer.
fn words(v: &Value) -> String {
    let mut out: Vec<String> = ["tell_caller", "ask_caller", "hint"].iter().filter_map(|k| v[*k].as_str().map(str::to_string)).collect();
    out.extend(v["ask_next"].as_array().into_iter().flatten().filter_map(|a| a["what"].as_str().map(str::to_string)));
    out.join(" ")
}

fn rt(style: &str, shop: bool, accept: &str, may: bool) -> RuntimeSettings {
    let mut rt = settings(accept);
    rt.owner_name = NAME.into();
    rt.answer_style = style.into();
    rt.shop_mode = shop;
    rt.shop_name = "Sunny Cafe".into();
    rt.appointment_caller_changes = may;
    rt.appointment_cancel_notice_minutes = 120;
    rt.appointment_ask = vec!["note".into()];
    rt
}

/// Someone who has an appointment at `at`, made a day ago, rings.
async fn rings(rt: &RuntimeSettings, lang: &str, at: &str) -> (World, ApptSession) {
    let w = world("rw").await;
    let had = w.had("direct", at, "Alex").await;
    w.store.made_ago(&had.id, 24 * 60).await;
    let mut s = w.call_with(rt, CALLER).await;
    s.set_prompt_lang(Lang::parse_any(lang));
    (w, s)
}

/// Every kind of answer such a call can get, by name.
async fn answers(rt: &RuntimeSettings, lang: &str) -> Vec<(&'static str, Value)> {
    let first = on(3, 10);
    let mut out = Vec::new();
    let one_more = |start: &str, yes: bool| json!({ "start": start, "title": "Lunch", "moves_earlier": false, "confirmed_by_caller": yes });

    let (_w, s) = rings(rt, lang, &first).await;
    out.push(("a free time", check(&s, json!({ "start": on(4, 13) })).await));
    out.push(("asked back", s.run_tool(&call_of(PROPOSE, one_more(&on(4, 13), false))).await));
    exchange(&s);
    out.push(("kept or booked", s.run_tool(&call_of(PROPOSE, one_more(&on(4, 13), true))).await));
    if !rt.shop_mode {
        out.push(("the days it suits", check(&s, json!({ "when_free": true })).await));
    }
    out.push(("out of the hours", check(&s, json!({ "start": on(4, 20) })).await));
    out.push(("out of the hours, noted", s.run_tool(&call_of(PROPOSE, one_more(&on(4, 20), false))).await));

    let (w, s) = rings(rt, lang, &first).await;
    w.taken(&on(6, 0), &on(7, 0));
    out.push(("a time that is taken", check(&s, json!({ "start": on(6, 10) })).await));
    out.push(("a day that is taken", check(&s, json!({ "date": &on(6, 10)[..10] })).await));
    for hour in [20, 21] {
        check(&s, json!({ "start": on(4, hour), "replaces_previous": false })).await;
    }
    out.push(("one of several", s.run_tool(&call_of(PROPOSE, one_more(&on(4, 20), false))).await));

    let (_w, s) = rings(rt, lang, &first).await;
    out.push(("cancel by the wrong function", propose(&s, &first, json!({ "withdraw": true, "confirmed_by_caller": true })).await));
    if rt.appointment_caller_changes {
        *s.clock.lock().unwrap() = Some(parse_local(&on(3, 9)).unwrap().and_local_timezone(chrono::Local).unwrap().to_utc());
        s.book.book().began = parse_local(&on(3, 9));
        let of = |action: &str, more: Value| {
            let mut args = json!({ "action": action, "date": &first[..10], "confirmed_by_caller": false });
            for (k, v) in more.as_object().unwrap() {
                args[k] = v.clone();
            }
            call_of(MANAGE, args)
        };
        out.push(("too late to cancel", s.run_tool(&of("cancel", json!({}))).await));
        out.push(("too late to move", s.run_tool(&of("reschedule", json!({ "new_start": on(4, 11) }))).await));
        out.push(("a word left", s.run_tool(&of("note", json!({ "note": "brings a friend" }))).await));
        let (_w, s) = rings(rt, lang, &first).await;
        exchange_saying(&s, "I'll be ten minutes late");
        let late = json!({ "action": "reschedule", "date": &first[..10], "new_start": first.replace("T10:00", "T10:10"), "confirmed_by_caller": false });
        out.push(("late", s.run_tool(&call_of(MANAGE, late)).await));
    } else {
        out.push(("a move that may not be", propose(&s, &on(4, 11), json!({ "moves_earlier": true })).await));
    }
    out
}

/// In the owner's voice no answer speaks of the owner as somebody else, has the caller's
/// wish passed on to anyone, or names the owner; as an assistant it does as before.
#[tokio::test]
async fn as_the_owner_nobody_else_is_spoken_of() {
    let mut wrong = Vec::new();
    for shop in [false, true] {
        for may in [true, false] {
            for (accept, lang) in [("hold", "zh-TW"), ("direct", "en"), ("hold", "ja"), ("hold", "th")] {
                let rt = rt("persona", shop, accept, may);
                let was = locale::set_thread_active(Some(rt.locale_active()));
                for (name, v) in answers(&rt, lang).await {
                    let said = words(&v);
                    let theirs = ["the owner", NAME, "老闆", "機主", "pass on", "passed on", "pass it on", "pass what", "gets this time"].iter().any(|w| said.contains(w));
                    if theirs || said.contains('{') || said.is_empty() {
                        wrong.push(format!("shop={shop} may={may} {accept} {lang}, {name}: {v}"));
                    }
                }
                locale::set_thread_active(was);
            }
        }
    }
    assert!(wrong.is_empty(), "{} answers: {:#?}", wrong.len(), &wrong[..wrong.len().min(4)]);
}

#[tokio::test]
async fn an_assistant_still_passes_it_on_to_the_owner() {
    for (shop, may) in [(false, true), (false, false), (true, true), (true, false)] {
        let rt = rt("assistant", shop, "hold", may);
        let was = locale::set_thread_active(Some(rt.locale_active()));
        let all = answers(&rt, "en").await;
        let of = |name: &str| words(&all.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("{name}")).1);
        let owner = if shop { "the owner" } else { NAME };
        if !shop {
            assert!(of("a free time").contains(&format!("{owner} has the last word on it")), "{}", of("a free time"));
            assert!(of("out of the hours").contains(&format!("{owner}'s own to say yes or no to")), "{}", of("out of the hours"));
            assert!(of("out of the hours, noted").contains(&format!("{owner} gets this time")), "{}", of("out of the hours, noted"));
            assert!(of("one of several").contains(&format!("All of them go to {owner}")), "{}", of("one of several"));
        }
        if may {
            assert!(of("too late to cancel").contains("passed on to the owner, who decides"), "{}", of("too late to cancel"));
            assert!(of("a word left").contains("It is passed on"), "{}", of("a word left"));
        } else {
            for name in ["cancel by the wrong function", "a move that may not be"] {
                assert!(of(name).contains(&format!("you will pass what they want on to {owner}")), "{name}: {}", of(name));
            }
        }
        locale::set_thread_active(was);
    }
}

/// Said by the owner or for them, past the deadline nothing is agreed to: it stands,
/// it is told at once, and no answer is promised.
#[tokio::test]
async fn past_the_deadline_the_owners_voice_agrees_to_nothing() {
    for style in ["persona", "assistant"] {
        for shop in [false, true] {
            let rt = rt(style, shop, "direct", true);
            let was = locale::set_thread_active(Some(rt.locale_active()));
            let all = answers(&rt, "zh-TW").await;
            let v = &all.iter().find(|(n, _)| *n == "too late to cancel").unwrap().1;
            assert_eq!((v["status"].as_str(), &v["cancelled"]), (Some("owner_decides"), &json!(false)), "{v}");
            let tell = words(v);
            for part in ["past the deadline", "2 hours", "until then the appointment stands", "Promise no answer", "Never say it is cancelled or moved"] {
                assert!(tell.contains(part), "{style} shop={shop} {part}: {tell}");
            }
            locale::set_thread_active(was);
        }
    }
}

/// Where callers may not change what they have, the answer and the rule from the start
/// say so plainly: not whether there is one, and no promise of an answer. It is the
/// same for a caller who has none.
#[tokio::test]
async fn a_call_that_cannot_change_theirs_says_just_that() {
    for (style, note) in [("persona", "written down what they want"), ("assistant", "you will pass what they want on to")] {
        for shop in [false, true] {
            let rt = rt(style, shop, "hold", false);
            let was = locale::set_thread_active(Some(rt.locale_active()));
            let w = world("rw").await;
            let none = w.call_with(&rt, CALLER).await;
            w.had("direct", &on(3, 10), "Alex").await;
            let one = w.call_with(&rt, CALLER).await;
            let mut said = Vec::new();
            for s in [&none, &one] {
                let v = propose(s, &on(3, 10), json!({ "withdraw": true, "confirmed_by_caller": true })).await;
                assert!(v["error"] == "nothing_to_withdraw" && !v.to_string().contains("Alex"), "{v}");
                let tell = words(&v);
                assert!(tell.contains("can be neither changed nor cancelled on this call") && tell.contains(note), "{style}: {tell}");
                assert!(tell.contains("not that none is found") && tell.contains("Promise no answer"), "{style}: {tell}");
                for back in ["text them", "call them back", "you'll"] {
                    assert!(!tell.contains(back), "{style} {back}: {tell}");
                }
                let stub = s.prompt_stub();
                assert!(stub.contains("can be neither changed nor cancelled on it") && stub.contains(note) && !stub.contains(MANAGE) && !stub.contains('{'), "{stub}");
                assert!(s.session_note(chrono::Local::now()).contains("can be neither changed nor cancelled on it"));
                said.push((tell, stub));
            }
            assert_eq!(said[0], said[1], "it does not show who has one");
            assert_eq!(w.events().len(), 1);
            locale::set_thread_active(was);
        }
    }
}

/// The two wordings of a text take the same values, and both are rules of the product
/// where the first is.
#[test]
fn the_owners_own_wording_goes_with_the_other() {
    let builtin = crate::core_pack::builtin();
    let locked = |t: &crate::prompt_book::Text| crate::prompt_book::locked_for_test(builtin, t.name());
    for (theirs, own) in &SELF_TEXTS {
        assert_eq!(own.name(), format!("{}_self", theirs.name()));
        assert!(!locked(theirs) || locked(own), "{}", own.name());
        let text = own.get();
        assert!(!text.contains("{owner}") && !text.contains("the owner"), "{}", own.name());
        for value in ["{said}", "{when}", "{notice}"] {
            assert_eq!(theirs.get().contains(value), text.contains(value), "{} {value}", own.name());
        }
    }
}
