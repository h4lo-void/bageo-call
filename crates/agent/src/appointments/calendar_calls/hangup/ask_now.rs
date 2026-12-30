// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A yes counts by its first clause once the model says so, and a model that says "noted"
//! instead of asking is told to ask.

use super::*;

const YES: fn() -> Value = || json!({ "confirmed_by_caller": true, "replaces_previous": false, "moves_earlier": false });

/// The calendar said that it is free, the AI asked in its own words, and nothing was kept yet.
#[tokio::test]
async fn the_first_yes_books_it() {
    let at = next(Weekday::Mon, 10);
    for (code, ai, said, booked) in [
        ("en", format!("That time is free, so would {} work for you?", say(&at, Lang::En)), "Yes, that works. Do I need to pay a deposit now, or can I pay by bank transfer when I come?", true),
        ("en", format!("That time is free, so would {} work for you?", say(&at, Lang::En)), "Yes, that works. I'd have to clear it with my boss.", false),
        // The hour is not to be read from this.
        ("en", "That one's open. Shall we go for it, then?".into(), "Spot on. And I'll pop in about 5 or 10 minutes early.", true),
        ("en", "That one's open. Anything else I can pass on?".into(), "Yes, thank you.", false),
        ("zh-TW", format!("請問是{}，對嗎？", say(&at, Lang::ZhTw)), "確認沒問題，我會準時過去，可能還會提早個五到十分鐘到喔。謝謝你，麻煩囉。拜拜。", true),
        ("zh-TW", format!("請問是{}，對嗎？", say(&at, Lang::ZhTw)), "對。我要先跟我老公講一下。", false),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
        c.caller("...");
        assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
        c.ai(&ai);
        c.caller(said);
        let v = propose(&c.s, &at, YES()).await;
        assert_eq!((v["status"] == "booked", c.w.events().len()), (booked, usize::from(booked)), "{ai} {said}: {v}");
    }
}

/// Another time was looked at since: a yes to words with no time in them is not to this one.
#[tokio::test]
async fn a_yes_to_no_time_is_to_the_last_that_was_free() {
    let (at, other) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let c = Call::new(world("rw").await, &usual("direct"), Lang::En).await;
    c.caller("...");
    check(&c.s, json!({ "start": at })).await;
    check(&c.s, json!({ "start": other })).await;
    c.ai("That one's open. Shall we go for it, then?");
    c.caller("Yes, please.");
    assert_ne!(propose(&c.s, &at, YES()).await["status"], "booked");
    assert_eq!(propose(&c.s, &other, YES()).await["status"], "booked");
}

#[tokio::test]
async fn noted_instead_of_asked_is_seen_once() {
    let at = next(Weekday::Mon, 10);
    for (code, ai, asked) in [
        ("en", "I've noted that down and passed it on to Sam. Anything else?", false), ("en", "All right, it's noted.", false), ("ko", "요청 전달해 두었습니다. Sam이 확인하는 대로 확정될 예정이며, 더 필요하신 사항이 있으실까요?", false), ("de", "Ich habe das so notiert. Kann ich sonst noch etwas für Sie tun?", false),
        ("en", "So that's Monday at ten, right?", true), ("zh-TW", "請問是星期一上午十點，對嗎？", true),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
        c.caller("...");
        assert_eq!(propose(&c.s, &at, YES()).await["ask_first"], true);
        assert_eq!(c.s.book.not_asked_for(), None, "it has said nothing yet");
        c.ai(ai);
        let open = c.s.book.not_asked_for();
        assert_eq!(open, (!asked).then(|| OpenMatter::Kept(at.clone())), "{ai}");
        if let Some(matter) = open {
            let talk = c.s.book.book().talk;
            assert!(c.s.ask_now_note(&matter, &talk).contains("Ask") || c.s.ask_now_note(&matter, &talk).contains("ask them now"));
            c.s.book.matter_told(&matter, Reminder::Pause);
            assert_eq!(c.s.book.not_asked_for(), None, "once");
        }
        c.caller("Bye.");
        assert_eq!(c.s.book.not_asked_for(), None, "they have the word");
    }
}

/// "I think that will do", and later "let's not settle it yet": not booked, and booked by
/// mistake taken back.
#[tokio::test]
async fn i_think_it_will_do_is_no_yes() {
    let at = next(Weekday::Mon, 10);
    for (code, done, later) in [
        ("fil", "Sige po, naka-schedule na po.", "Pero mas mabuti sigurong hindi na muna natin isara. Salamat po."),
        ("de", "Dass Sie noch nicht da waren, habe ich notiert. Wann genau möchten Sie denn kommen?", "Da bin ich mir noch gar nicht so sicher. Lassen wir das lieber noch offen."),
        ("de", "Passt, dann hab ich mir das notiert.", "Lieber nicht fixieren. Ich würde mir das lieber offen halten."),
        ("en", "You're booked.", "Actually, let's not settle it yet."),
        ("zh-TW", "已經幫您約好了。", "欸，先不要定下來好了。"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
        c.caller(if code == "fil" { "Gusto ko lang po sana magtanong tungkol doon sa flat, sa Lunes po ng umaga." } else { "..." });
        c.books(&at).await;
        c.ai(done);
        c.caller(later);
        let talk = c.s.book.book().talk;
        assert!(c.s.take_back_undecided(&talk).await.is_some() && c.w.events().is_empty(), "{later}");
    }
}