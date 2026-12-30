// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Callers who say yes and are gone, replayed line by line from simulated calls:
//! what they agreed to is done all the same, and nothing else is.

use super::*;
use chrono::Weekday;

mod any_language;
mod ask_now;
mod clear;
mod half_yes;
mod line_back;
mod not_decided;
mod once_it_is_set;
mod unwanted;

/// Shop mode off, as most calls are; a caller may change what they have.
fn usual(accept: &str) -> RuntimeSettings {
    let mut rt = settings(accept);
    rt.shop_mode = false;
    rt.appointment_caller_changes = true;
    rt
}

/// `hour` o'clock on the next `day` that is at least two days off.
fn next(day: Weekday, hour: u32) -> String {
    (2..9).map(|n| on(n, hour)).find(|s| parse_local(s).unwrap().weekday() == day).unwrap()
}

struct Call {
    w: World,
    s: ApptSession,
    text: Arc<StdMutex<String>>,
}

impl Call {
    async fn new(w: World, rt: &RuntimeSettings, lang: Lang) -> Self {
        let s = w.call_with(rt, CALLER).await;
        s.book.book().talk.lang = Some(lang);
        let text: Arc<StdMutex<String>> = Arc::default();
        s.book.follow(text.clone());
        let call = Self { w, s, text };
        call.ai("Hello, what can I pass on?");
        call
    }

    /// Someone who has an appointment at `at` rings.
    async fn again(at: &str, lang: Lang) -> Self {
        let w = world("rw").await;
        w.had("direct", at, "Alex").await;
        Self::new(w, &usual("direct"), lang).await
    }

    fn put(&self, who: &str, line: &str) {
        self.text.lock().unwrap().push_str(&format!("\n{who}：{line}"));
    }

    fn ai(&self, line: &str) {
        self.put("接聽", line);
        self.s.book.book().talk.ai += 1;
    }

    fn caller(&self, line: &str) {
        self.put("對方", line);
        let talk = {
            let mut b = self.s.book.book();
            b.talk.ai_at_caller = b.talk.ai;
            b.talk.caller += 1;
            b.talk
        };
        self.s.book.heard(line, &talk);
    }

    /// `lines`: the caller's and the AI's in turn, the caller's first.
    fn goes(&self, lines: &[&str]) {
        for (i, line) in lines.iter().enumerate() {
            if i % 2 == 0 { self.caller(line) } else { self.ai(line) }
        }
    }

    /// The AI asks back in full, they say yes, and it is booked.
    async fn books(&self, at: &str) {
        self.ai(&format!("請問是要約{}嗎？", say(at, Lang::ZhTw)));
        self.caller("對，沒錯。");
        let v = propose(&self.s, at, json!({ "confirmed_by_caller": true, "replaces_previous": false, "moves_earlier": false })).await;
        assert_eq!(v["status"], "booked", "{v}");
    }

    async fn over(&self) -> PriorOutcome {
        self.over_judged(false).await
    }

    /// `sales`: that is what it turned out to be, once it was read.
    async fn over_judged(&self, sales: bool) -> PriorOutcome {
        let before = self.hung_up().await;
        if self.s.book.finish_changes(sales).await { self.w.prior_outcome(&self.s.book).await } else { before }
    }

    /// Over, and not read yet.
    async fn hung_up(&self) -> PriorOutcome {
        let said = self.text.lock().unwrap().lines().filter_map(|l| l.strip_prefix("對方：").map(str::to_string)).collect::<Vec<_>>().join("\n");
        self.s.book.finish_agreed().await;
        self.s.book.keep_left_open(&said).await;
        self.s.book.seal_unconfirmed();
        self.s.book.close();
        self.w.prior_outcome(&self.s.book).await
    }

    /// The first of their appointments from before the call, as it is kept now.
    async fn prior(&self) -> (String, Appointment) {
        let t = self.w.store.list(0).await.into_iter().find(|t| t.appointment.as_ref().is_some_and(|a| a.change_from.is_empty())).unwrap();
        (t.id, t.appointment.unwrap())
    }

    fn left(&self) -> Vec<Appointment> {
        self.s.book.outcomes()
    }
}

/// What is left, in short.
fn brief(left: &[Appointment]) -> Vec<String> {
    left.iter().map(|a| format!("{} {} unconfirmed={} thinks={} error={} hung_up={}", a.start, a.status, a.time_unconfirmed, a.thinks_booked, a.auto_error, a.hung_up)).collect()
}

fn say(at: &str, lang: Lang) -> String {
    say_stamp(at, lang)
}

/// (language, their wish, the AI's question, their last words)
fn cancelled_and_gone(at: &str) -> Vec<(Lang, String, String, &'static str)> {
    let q = |lang: Lang, text: &str| text.replace("{when}", &say(at, lang));
    vec![
        (Lang::ZhTw, "我想取消我的預約。".into(), q(Lang::ZhTw, "請問是要幫您取消{when}的預約嗎？"), "對，麻煩你了，謝謝。拜拜。"),
        (Lang::ZhTw, "那我要取消我的預約。".into(), q(Lang::ZhTw, "請問是要幫您取消{when}的預約對嗎？"), "對，就是取消那個時候的預約。"),
        (Lang::ZhTw, "我想把我約的時間取消欸。".into(), q(Lang::ZhTw, "喔了解。您預約的時間是{when}，請問是要取消這個時間的預約對嗎？"), "對，就是那個時間。幫我取消。"),
        (Lang::ZhTw, "我想要取消預約。".into(), q(Lang::ZhTw, "目前有一筆{when}的預約，請問是要取消這一個嗎？"), "對對對，是我記錯了，就是那一天。"),
        (Lang::En, "Hi there, I need to cancel my appointment.".into(), q(Lang::En, "Got it. Just to confirm, you would like to cancel your appointment on {when}, correct?"), "Yes, just cancel it. Bye."),
        (Lang::Ja, "予約のキャンセルお願いできますか。".into(), q(Lang::Ja, "かしこまりました。{when}のご予約をキャンセルということでよろしいでしょうか?"), "はい、そうです。じゃあお願いします。失礼します。"),
        (Lang::Ja, "予約をキャンセルしたいんですが。".into(), q(Lang::Ja, "{when}のご予約をキャンセルということでよろしいでしょうか。"), "はい、間違いありません。これで本当にキャンセルしたものということでしょうか。"),
        (Lang::Ja, "予約のキャンセルをお願いしたいんですが。".into(), q(Lang::Ja, "承りました。{when}のご予約でよろしいでしょうか。こちらをキャンセルいたしますね。"), "はい、間違いありません。よろしくお願いします。"),
        (Lang::Ko, "예약 취소하려고 전화드렸어요.".into(), q(Lang::Ko, "{when} 예약을 취소하시는 게 맞으실까요?"), "네, 맞아요. 취소해 주시고 안녕히 계세요."),
    ]
}

/// The AI had asked in full and they said yes: off, whether the model never called the
/// function, or did and left out that they had agreed. On the call that takes its word too.
#[tokio::test]
async fn a_yes_to_cancelling_and_gone_is_done() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (lang, wish, question, yes) in cancelled_and_gone(&at) {
        for called in [false, true] {
            let c = Call::again(&at, lang).await;
            c.goes(&[&wish, &question, yes]);
            if called {
                let v = changes::manage(&c.s, "cancel", json!({})).await;
                if v["status"] != "confirm_first" || !v["tell_caller"].as_str().unwrap().contains("confirmed_by_caller = true") {
                    wrong.push(format!("{yes}: the first call says {}", v["status"]));
                }
            }
            let out = c.over().await;
            if !c.w.events().is_empty() || c.w.store.list(0).await[0].appointment.as_ref().unwrap().cancelled != "caller" {
                wrong.push(format!("{yes} called={called}: it stands, {:?}", out.todo));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The owner is told, and the caller by text where texts are on.
#[tokio::test]
async fn what_was_done_after_the_hang_up_is_told() {
    let at = next(Weekday::Tue, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
    c.goes(&["我想取消預約。", &format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消，掰掰"]);
    let out = c.over().await;
    assert!(out.todo.as_ref().is_some_and(|t| t.contains("對方取消了預約") && !t.contains("沒有執行")), "{out:?}");
    c.w.owner(&rt, &calls).text_changes(&Client::new(), &c.s.book).await;
    assert!(c.w.texts().len() == 1);
}

/// What is no yes stays none once they are gone.
#[tokio::test]
async fn what_is_no_yes_to_cancelling_is_not_done_after_the_call() {
    let at = next(Weekday::Tue, 10);
    let when = say(&at, Lang::ZhTw);
    let question = format!("請問是要取消{when}的預約嗎？");
    let mut wrong = Vec::new();
    for lines in [
        vec!["我想取消預約。", &question, "我叫陳小美。"],
        vec!["我想取消預約。", &question, "等一下。"],
        vec!["我想取消預約。", &question, "嗯"],
        vec!["我想取消預約。", &question, "不要取消。"],
        vec!["我想取消預約。", &question, "對，但不是那一筆。"],
        vec!["我想取消預約。", &question, "對。取消要錢嗎？"],
        vec!["我想取消預約。", &question, "對，取消。", "好的。", "等一下，先不要取消。"],
        vec!["我想取消預約。", &question, "對，取消。", "好的。", "還是改到禮拜四好了。"],
        // Nobody named the appointment, or asked about it.
        vec!["我想取消預約。", "請問您貴姓？", "對，我姓陳。"],
        vec!["我想問一下我的預約。", "您的預約要取消嗎？", "好。"],
        vec!["我想問我約什麼時候。", &when, "好，謝謝。"],
    ] {
        let c = Call::again(&at, Lang::ZhTw).await;
        c.goes(&lines);
        c.over().await;
        if c.w.events() != vec![at.clone()] {
            wrong.push(lines[2..].join(" / "));
        }
    }
    assert!(wrong.is_empty(), "cancelled all the same: {wrong:#?}");
}

/// The owner does not let callers change what they have: neither do they by hanging up.
#[tokio::test]
async fn where_callers_may_not_change_theirs_nothing_is_done() {
    let at = next(Weekday::Tue, 10);
    let w = world("rw").await;
    w.had("direct", &at, "Alex").await;
    let mut rt = usual("direct");
    rt.appointment_caller_changes = false;
    let c = Call::new(w, &rt, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("你是要取消{}的預約，對嗎？", say(&at, Lang::ZhTw)), "對對對，麻煩你了。"]);
    c.over().await;
    assert_eq!(c.w.events(), vec![at]);
}

/// Told that it will be passed on, "sounds good" is no booking.
#[tokio::test]
async fn a_yes_to_being_called_back_books_nothing() {
    let at = next(Weekday::Tue, 10);
    for (lang, line, answer) in [
        (Lang::En, "I'll check with Mr. Wang about meeting on {when}, and let you know.", "Sounds good. I'll wait to hear back from you then about that time."),
        (Lang::ZhTw, "我會跟王先生說{when}這件事，再回覆您。", "好，謝謝，那我等消息。"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        check(&c.s, json!({ "start": at })).await;
        c.goes(&[]);
        c.ai(&line.replace("{when}", &say(&at, lang)));
        c.caller(answer);
        c.over().await;
        assert!(c.w.events().is_empty(), "{answer}");
    }
}

/// Something else said after the yes takes nothing back.
#[tokio::test]
async fn small_talk_after_the_yes_takes_nothing_back() {
    let at = next(Weekday::Tue, 10);
    let when = say(&at, Lang::ZhTw);
    let question = format!("目前有一筆{when}的預約，請問是要取消這一個嗎？");
    for lines in [
        vec!["我想取消預約。", &question, "對對對，是我記錯了，就是那一天。", "好的，那我幫您取消囉。", "好，對。就是取消這個。這樣算是真的都辦好了嗎？", "是的，還有其他需要嗎？", "沒有了，謝謝啦，拜拜。"],
        vec!["I need to cancel.", &question, "Yes, cancel it.", "Done. Anything else?", "No, that's all. Bye."],
        vec!["我想取消預約。", &question, "對，取消。", "好的。", "我這禮拜跟明天都很忙，不好意思，掰掰。"],
    ] {
        let c = Call::again(&at, Lang::ZhTw).await;
        c.goes(&lines);
        c.over().await;
        assert!(c.w.events().is_empty(), "{lines:?}");
    }
}

/// (language, their wish, the AI's question, their last words); `{new}` is the time
/// they want.
fn moved_and_gone(old: &str, new: &str) -> Vec<(Lang, String, String, &'static str)> {
    let q = |lang: Lang, text: &str| text.replace("{new}", &say(new, lang)).replace("{old}", &say(old, lang));
    let day = parse_local(new).unwrap().day();
    vec![
        (Lang::Es, "Solo necesito cambiar la hora de mi cita.".into(), q(Lang::Es, "Perfecto. ¿Entonces lo dejamos para el {new}?"), "Sí, exacto."),
        (Lang::En, "Saya mau jadwal saya digeser, bisa diubah?".into(), format!("Baik, saya catat. Jadi dijadwalkan ulang ke tanggal {day} jam 11 siang, ya?"), "Iya, betul sekali."),
        (Lang::ZhTw, "我沒有要取消喔。是想改時間。".into(), q(Lang::ZhTw, "請問是要改到{new}，對嗎？"), "對，沒錯。那請問原本的時間已經取消了？確定是改成早上11點了嗎？"),
        (Lang::En, "I just want to change the time of my appointment.".into(), q(Lang::En, "So, you'd like to move your appointment to {new}, instead of your current one on {old}, right?"), "Yes, that's exactly what I need."),
        (Lang::Ko, "예약 시간을 변경하고 싶어서요.".into(), q(Lang::Ko, "{new}로 변경하는 거, 맞으신가요?"), "네, 맞아요. 그럼 확정된 건가요?"),
    ]
}

#[tokio::test]
async fn a_yes_to_a_new_time_and_gone_moves_it() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let mut wrong = Vec::new();
    for (lang, wish, question, yes) in moved_and_gone(&old, &new) {
        for first in [false, true] {
            let c = Call::again(&old, lang).await;
            c.goes(&[&wish, &question]);
            let ask = json!({ "new_start": new });
            if first {
                assert_eq!(changes::manage(&c.s, "reschedule", ask.clone()).await["ask_first"], true, "{question}");
            }
            c.caller(yes);
            if !first {
                changes::manage(&c.s, "reschedule", ask).await;
            }
            let out = c.over().await;
            if first && !out.todo.as_ref().is_some_and(|t| t.contains("對方改了預約時間")) {
                wrong.push(format!("{yes}: the owner is not told that it moved, {:?}", out.todo));
            }
            if c.w.events() != vec![new.clone()] || !c.left().is_empty() {
                wrong.push(format!("{yes} first={first}: {:?}", c.w.events()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// (language, their wish, the AI's question, their last words)
fn asked_and_gone(at: &str) -> Vec<(Lang, String, String, &'static str)> {
    let q = |lang: Lang, text: &str| text.replace("{when}", &say(at, lang));
    let day = parse_local(at).unwrap().day();
    vec![
        (Lang::Es, "Hola, quería pedirle cita.".into(), q(Lang::Es, "Ese momento está libre. ¿Le vendría bien confirmar para el {when}?"), "Sí, está perfecto, muchas gracias."),
        (Lang::Fr, "Bonjour, je voudrais réserver.".into(), q(Lang::Fr, "C'est bien libre. Je vous le confirme, le {when}, est-ce que cela vous convient ?"), "Oui, c'est parfait. Merci beaucoup."),
        (Lang::Ja, "予約をお願いします。".into(), q(Lang::Ja, "かしこまりました。{when}ですね。"), "はい、そうです。お願いします。"),
        (Lang::En, "I'd like to reserve a table.".into(), q(Lang::En, "To confirm, you would like to book for {when}, correct?"), "Yes, that's correct. Is everything really all set then?"),
        (Lang::En, "Em muốn đặt lịch ạ.".into(), format!("Dạ vâng, vậy là ngày {day}, lúc 10 giờ sáng đúng không ạ?"), "Dạ đúng rồi ạ. Anh xác nhận giúp em nhé."),
    ]
}

/// Only looked up, or kept and to be asked back: booked where a yes books at once,
/// agreed and the owner's to accept elsewhere.
#[tokio::test]
async fn a_yes_to_a_time_and_gone_books_it() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for shop in [false, true] {
        for accept in ["direct", "hold"] {
            for (lang, wish, question, yes) in asked_and_gone(&at) {
                for kept in [false, true] {
                    let mut rt = usual(accept);
                    rt.shop_mode = shop;
                    let c = Call::new(world("rw").await, &rt, lang).await;
                    c.caller(&wish);
                    assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
                    if kept {
                        assert_eq!(propose(&c.s, &at, json!({})).await["ask_first"], true);
                    }
                    c.ai(&question);
                    c.caller(yes);
                    c.over().await;
                    let left = c.left();
                    let ok = left.len() == 1 && left[0].start == at && !left[0].time_unconfirmed && (left[0].status == BOOKED) == (accept == "direct") && c.w.events().len() == usize::from(accept == "direct");
                    if !ok {
                        wrong.push(format!("shop={shop} {accept} kept={kept} {yes}: {:?}", brief(&left)));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A name, "wait", a day that does not suit, another time: never booked, and never
/// said to be what they take for booked.
#[tokio::test]
async fn what_is_no_yes_to_a_time_is_not_booked_after_the_call() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (lang, question, answer, last, bye) in [
        (Lang::ZhTw, "請問就約在{when}，這樣可以嗎？", "陳小美", "好，我幫您把時間記下來了。", "好的，那就等候您的通知了。謝謝你喔。先這樣。"),
        (Lang::En, "That time is open, so you would like {when}, correct?", "Alex Chen", "Got it, Alex. I've sent that over.", "No, I have to go now. Bye."),
        (Lang::En, "{when}, betul ya?", "Eh, sekejap. Saya nak semak balik.", "Baik, saya dah rekodkan.", "Baiklah, saya akan hubungi semula nanti. Terima kasih, selamat tinggal."),
        (Lang::ZhTw, "請問就約在{when}，這樣可以嗎？", "那天我沒空。", "了解。", "好，謝謝，再見。"),
        (Lang::ZhTw, "請問就約在{when}，這樣可以嗎？", "可以。", "好的。", "欸等一下，我那天不行，再說吧。"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
        c.ai(&question.replace("{when}", &say(&at, lang)));
        c.caller(answer);
        if answer != "可以。" {
            assert_eq!(propose(&c.s, &at, YES()).await["ask_first"], true, "{answer}");
        }
        c.goes(&[]);
        c.ai(last);
        c.caller(bye);
        c.over().await;
        let left = c.left();
        if !c.w.events().is_empty() || left.iter().any(|a| a.thinks_booked || !a.time_unconfirmed) {
            wrong.push(format!("{answer} / {bye}: {:?}", brief(&left)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Words that came in late are no answer to what was asked in between, on the call
/// or after it.
#[tokio::test]
async fn a_yes_that_came_in_late_cancels_nothing() {
    let at = next(Weekday::Tue, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    c.caller("我想取消預約。");
    let point = |ai: u64, ai_at_caller: u64, caller: u64, words: &str| {
        let talk = Talk { ai, ai_at_caller, caller, lang: Some(Lang::ZhTw) };
        c.s.book.note_talk(talk);
        if !words.is_empty() {
            c.s.book.heard(words, &talk);
        }
    };
    c.put("接聽", "我幫您記一下好嗎？");
    // They say 好, and nothing of it is in yet when the AI asks the next thing.
    point(4, 4, 2, "");
    c.put("接聽", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
    point(9, 9, 3, "");
    c.put("對方", "好");
    point(9, 9, 3, "好");
    c.put("對方", "我叫陳小美");
    point(9, 9, 3, "好我叫陳小美");
    assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "confirm_first");
    c.over().await;
    assert_eq!(c.w.events(), vec![at]);
}

/// Of a day the AI picked and nobody said yes to there is no appointment.
#[tokio::test]
async fn a_day_the_ai_picked_is_none_of_theirs() {
    let at = next(Weekday::Tue, 12);
    for (lang, wish, offer, answer) in [
        (Lang::ZhTw, "這禮拜或下禮拜都可以。問他哪天方便。", "他{when}有空，那我幫你敲定這個時間囉。", "你先問他啦，掰掰。"),
        (Lang::Ko, "다음 주에 편한 날 골라봐.", "{when}로 확약해 둘게요!", "물어보고 알려줘. 끊을게."),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller(wish);
        c.ai(&offer.replace("{when}", &say(&at, lang)));
        assert_eq!(propose(&c.s, &at, YES()).await["ask_first"], true, "nobody said yes to it");
        c.caller(answer);
        c.over().await;
        assert!(c.w.events().is_empty() && c.left().iter().all(|a| a.time_unconfirmed && !a.thinks_booked), "{answer}: {:?}", c.left());
    }
}

/// The day, the hour and a plain yes in one breath: told free, it is booked with
/// no question in between.
#[tokio::test]
async fn a_time_they_settle_themselves_is_not_asked_back() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (lang, said, settles) in [
        (Lang::ZhTw, "我想預約{when}的時間。那個時間可以，麻煩幫我預約喔。", true),
        (Lang::ZhTw, "我要約{when}，這個時間可以，請幫我訂。", true),
        (Lang::En, "Hi there, I'd like to book an appointment for {when}. And yes, that time is fine, please book it.", true),
        (Lang::Ja, "{when}で。はい、それで大丈夫です。予約をお願いします。", true),
        (Lang::Es, "Hola, quería pedirle cita para el {when}. Que me viene bien, así que por favor resérvelo.", true),
        // Only asked for.
        (Lang::ZhTw, "我想預約{when}。", false),
        (Lang::ZhTw, "我想預約{when}，麻煩你了，謝謝。", false),
        (Lang::ZhTw, "{when}可以嗎？", false),
        (Lang::ZhTw, "對，我想約{when}。", false),
        (Lang::En, "Yes, hello, could I come on {when}?", false),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller(&said.replace("{when}", &say(&at, lang)));
        let v = check(&c.s, json!({ "start": at })).await;
        let told = v["tell_caller"].as_str().unwrap_or_default().contains("already said yes");
        let booked = propose(&c.s, &at, YES()).await["status"] == "booked";
        if (told, booked) != (settles, settles) {
            wrong.push(format!("{said}: told={told} booked={booked}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Late is no other time: nothing moves unless they ask for one.
#[tokio::test]
async fn being_late_moves_nothing() {
    let at = next(Weekday::Tue, 10);
    let to = at.replace("T10:00", "T10:15");
    for (lang, said, moves) in [
        (Lang::Ja, "10時から予約しているものなんですが。ちょっと15分ほど遅れそうなんです。", false),
        (Lang::ZhTw, "我約十點，會晚十五分鐘到。", false),
        (Lang::En, "I have the ten o'clock, I'm running 15 minutes late.", false),
        (Lang::ZhTw, "我約十點，可以改到10:15嗎？", true),
        (Lang::ZhTw, "我十點的預約想延後十五分鐘。", true),
    ] {
        let c = Call::again(&at, lang).await;
        c.caller(said);
        let v = changes::manage(&c.s, "reschedule", json!({ "new_start": to })).await;
        assert_eq!(v["ask_first"] == true, moves, "{said}: {v}");
        c.ai(&format!("{}?", say(&to, lang)));
        c.caller(if lang == Lang::Ja { "はい、そうです。その時間で大丈夫です。" } else { "好，對。Yes, that's right." });
        let v = propose(&c.s, &to, json!({ "confirmed_by_caller": true, "moves_earlier": true, "earlier": at })).await;
        assert_eq!(v["status"] == "moved", moves, "{said}: {v}");
        if !moves {
            // The program has left word of it; the model need not.
            assert_eq!(v["noted"], true, "{v}");
            let kept = c.w.store.list(0).await[0].appointment.clone().unwrap().caller_notes;
            assert_eq!(kept, vec![said.to_string()], "{said}");
        }
        c.over().await;
        assert_eq!(c.w.events(), vec![if moves { to.clone() } else { at.clone() }], "{said}");
    }
}

/// Set on this very call and not wanted any more: off after the call when the model
/// did nothing about it, and at its first try when it took the other function.
#[tokio::test]
async fn one_set_on_this_call_is_taken_off_too() {
    let at = next(Weekday::Tue, 13);
    for (lang, said, rest, off) in [
        (Lang::Ja, "すみません。やっぱり予約を全部キャンセルしてください。", "分かりました。ではキャンセルの件、伝えておいてください。ちなみに、他に何か予約って残ってたりしますか?", true),
        (Lang::ZhTw, "不好意思，幫我取消剛剛那個預約。", "好，謝謝。", true),
        (Lang::En, "Sorry, please cancel the appointment.", "Okay, thanks. Bye.", true),
        (Lang::En, "I'm actually sorry, but I need to cancel the appointment entirely.", "Great, thank you for your help. Goodbye.", true),
        (Lang::ZhTw, "抱歉，我臨時又有事。可以幫我把那個預約完全取消嗎？", "好，那我再跟王先生確認。謝謝你。掰掰。", true),
        (Lang::ZhTw, "取消要錢嗎？", "好，謝謝。", false),
        (Lang::ZhTw, "幫我取消。", "啊，還是不要取消好了。", false),
        (Lang::ZhTw, "好，謝謝。", "到時候見。", false),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        c.books(&at).await;
        assert_eq!(c.w.events(), vec![at.clone()]);
        c.ai("...");
        c.caller(said);
        c.ai("...");
        c.caller(rest);
        c.over().await;
        assert_eq!((c.w.events().is_empty(), c.left().is_empty()), (off, off), "{said}");
    }
    // It has one from before, so the other function is there: with that one gone the
    // call still has its own.
    let before = next(Weekday::Mon, 10);
    let c = Call::again(&before, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&before, Lang::ZhTw)), "對，取消。"]);
    assert_eq!(changes::manage(&c.s, "cancel", YES()).await["status"], "cancelled");
    c.ai("...");
    c.caller("再幫我約一個。");
    c.books(&at).await;
    c.ai("...");
    c.caller("還是取消好了。");
    assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "withdrawn");
    assert!(c.w.events().is_empty());
}

/// The phone is gone when the call ends: it is done once the phone is back, once,
/// and nothing the owner has seen to meanwhile is touched.
#[tokio::test]
async fn with_the_phone_gone_it_is_done_when_that_is_back() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let day = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    for what in ["cancel", "move", "new", "own"] {
        for owner_first in [false, true] {
            let c = if matches!(what, "cancel" | "move") { Call::again(&old, Lang::ZhTw).await } else { Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await };
            let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
            match what {
                "cancel" => c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？")]),
                "move" => {
                    c.goes(&["我想改時間。", &format!("要改到{now}嗎？")]);
                    changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
                }
                "new" => {
                    c.caller("我想約時間。");
                    check(&c.s, json!({ "start": new })).await;
                    c.ai(&format!("要約{now}嗎？"));
                }
                _ => {
                    c.caller("...");
                    c.books(&new).await;
                    c.ai("...");
                }
            }
            c.w.unplug().await;
            c.caller(if matches!(what, "cancel" | "own") { "對，取消，掰掰" } else { "好，沒問題，掰掰" });
            c.over().await;
            if !matches!(what, "cancel") {
                c.w.tasks_of(&c.s, CALLER).await;
            }
            let before = c.w.events();
            let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
            rt.appointment_caller_changes = true;
            let o = c.w.owner(&rt, &calls);
            o.finish_left(&Client::new(), day).await;
            assert_eq!(c.w.events(), before, "{what}: the phone is not there");
            let cal = c.w.cal.clone();
            let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
            c.w.reg.set_supports_sms(PHONE, true).await;
            let after = match what {
                "cancel" | "own" => vec![],
                _ => vec![new.clone()],
            };
            if owner_first {
                let id = c.w.store.list(0).await.iter().find(|t| t.appointment.as_ref().is_some_and(|a| !a.left_to_do.is_empty())).map(|t| t.id.clone()).unwrap_or_else(|| panic!("{what}: nothing waits to be done"));
                let later = new.replace("T11", "T13");
                match what {
                    "cancel" | "own" => assert!(o.move_to(&id, &later, Some(Reply::None), false).await.unwrap().is_ok()),
                    _ => assert_eq!(o.decide(&id, false, Some(Reply::None), None).await.unwrap().2, Decision::Settled),
                }
                let stands = c.w.events();
                c.w.texts();
                o.finish_left(&Client::new(), day).await;
                assert_eq!((c.w.events(), c.w.texts().len()), (stands, 0), "{what}: the owner has seen to it");
                continue;
            }
            o.finish_left(&Client::new(), day).await;
            assert_eq!(c.w.events(), after, "{what}");
            assert_eq!(c.w.texts().len(), 1, "{what}: the caller is told once");
            o.finish_left(&Client::new(), day).await;
            assert_eq!((c.w.events(), c.w.texts().len()), (after, 0), "{what}: once");
        }
    }
}

/// At night it is done, and the caller told by day.
#[tokio::test]
async fn a_caller_is_told_by_day() {
    let at = next(Weekday::Mon, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))]);
    c.w.unplug().await;
    c.caller("對，取消，掰掰");
    c.over().await;
    let cal = c.w.cal.clone();
    let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
    let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
    rt.appointment_caller_changes = true;
    let o = c.w.owner(&rt, &calls);
    let time = |h: u32| chrono::Local::now().date_naive().and_hms_opt(h, 0, 0).unwrap();
    o.finish_left(&Client::new(), time(2)).await;
    assert_eq!((c.w.events().len(), c.w.texts().len()), (0, 0));
    o.finish_left(&Client::new(), time(12)).await;
    assert_eq!(c.w.texts().len(), 1);
}

/// An answer that is not "done" says so in so many words, and no text the model
/// reads gives it the words it is not to use.
#[tokio::test]
async fn the_model_is_told_what_is_not_done_and_not_given_the_words() {
    let at = next(Weekday::Mon, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    c.caller("我想取消預約。");
    let v = changes::manage(&c.s, "cancel", json!({})).await;
    assert_eq!((&v["status"], &v["cancelled"]), (&json!("confirm_first"), &json!(false)), "{v}");
    let v = changes::manage(&c.s, "reschedule", json!({ "new_start": next(Weekday::Tue, 11) })).await;
    assert_eq!((&v["ask_first"], &v["moved"]), (&json!(true), &json!(false)), "{v}");
    let own = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
    let v = propose(&own.s, &at, json!({})).await;
    assert_eq!((&v["ask_first"], &v["booked"]), (&json!(true), &json!(false)), "{v}");
    let mut shop = usual("direct");
    shop.shop_mode = true;
    let shop = Call::new(world("rw").await, &shop, Lang::ZhTw).await;
    let now = chrono::Local::now();
    for s in [&c.s, &own.s, &shop.s] {
        for text in [s.declarations(true, true).to_string(), s.prompt_stub(), s.prompt_note(now), s.session_note(now)] {
            for word in ["system", "a search", "records", "looking at the time", "you are looking"] {
                assert!(!text.to_lowercase().contains(word), "{word}: {text}");
            }
        }
        // One set on this call can be taken off, and the rules sent mid-call say how.
        assert!(s.prompt_note(now).contains("withdraw"), "{}", s.prompt_note(now));
    }
}

// ----- nothing is done that is not clear

/// The times of what is in the calendar, in order.
fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// 1. Sent again, a cancellation is that of the same one: it never falls on one made
/// since. Of two on a day the hour says which.
#[tokio::test]
async fn a_cancellation_sent_again_takes_no_other_one() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 13));
    let c = Call::again(&old, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&old, Lang::ZhTw)), "對，取消。"]);
    assert_eq!(changes::manage(&c.s, "cancel", YES()).await["status"], "cancelled");
    c.ai("已經取消了。");
    c.caller("再幫我約一個。");
    c.books(&new).await;
    c.ai("訂好了。");
    c.caller("好，謝謝。");
    for args in [json!({ "date": &old[..10], "confirmed_by_caller": true }), YES(), json!({})] {
        let v = changes::manage(&c.s, "cancel", args.clone()).await;
        assert_eq!((v["status"].as_str(), &v["start"]), (Some("cancelled"), &json!(old)), "{args}: {v}");
    }
    assert_eq!(c.w.events(), vec![new.clone()]);
    // Another time than the one there is: that one is not meant.
    let v = propose(&c.s, &old, json!({ "withdraw": true })).await;
    assert_eq!((&v["error"], c.w.events()), (&json!("nothing_to_withdraw"), vec![new.clone()]), "{v}");
    c.over().await;
    assert_eq!(c.w.events(), vec![new]);

    let (ten, one) = (next(Weekday::Tue, 10), next(Weekday::Tue, 13));
    for (time, stays) in [("13:00", &ten), ("10:00", &one)] {
        let c = Call::again(&old, Lang::ZhTw).await;
        c.caller("我想約兩個時間。");
        c.books(&ten).await;
        c.books(&one).await;
        let off = if time == "13:00" { &one } else { &ten };
        c.ai("訂好了。");
        c.caller(&format!("不好意思，幫我取消{}的。", say(off, Lang::ZhTw)));
        let v = changes::manage(&c.s, "cancel", json!({ "date": &off[..10], "time": time })).await;
        assert_eq!((v["status"].as_str(), &v["start"]), (Some("withdrawn"), &json!(off)), "{v}");
        assert_eq!(sorted(c.w.events()), sorted(vec![old.clone(), stays.clone()]));
    }
}

/// 2. A yes to whether to pass it on, how it goes or what it costs is no yes to the
/// thing itself; and the time has to be that one, to the minute.
#[tokio::test]
async fn a_yes_to_another_question_does_nothing() {
    let at = next(Weekday::Tue, 10);
    let day = parse_local(&at).unwrap().day();
    let mut wrong = Vec::new();
    for (lang, question, yes) in [
        (Lang::ZhTw, "要我轉達你{when}有空嗎？".to_string(), "好，掰掰。"),
        (Lang::ZhTw, "你{when}有空嗎？".into(), "有空。"),
        (Lang::ZhTw, "{when}，對嗎？我會幫您轉達給王先生。".into(), "對。"),
        (Lang::ZhTw, "{when}的預約怎麼收費，要我說明嗎？".into(), "好。"),
        (Lang::En, "Shall I let him know that you are free on {when}?".into(), "Yes, please."),
        (Lang::Ja, "{when}がご都合よいとお伝えしましょうか？".into(), "はい、お願いします。"),
        (Lang::Ko, "{when}에 시간이 된다고 전달해 드릴까요?".into(), "네."),
        (Lang::Es, "¿Quiere que le avise de que está libre el {when}? ¿Se lo transmito, verdad? Es para transmitirle el {when}, ¿vale?".into(), "Sí."),
        (Lang::Fr, "Voulez-vous que je transmette que vous êtes libre le {when} ?".into(), "Oui."),
        (Lang::De, "Soll ich ihm ausrichten, dass Sie am {when} Zeit haben?".into(), "Ja."),
        (Lang::Pt, "Quer que eu avise, para avisar que está livre {when}?".into(), "Sim."),
        (Lang::En, format!("Em chuyển lời là anh rảnh ngày {day} lúc 10 giờ nhé, đúng không ạ?"), "Vâng."),
        (Lang::En, format!("ฝากบอกว่าว่างวันที่ {day} เวลา 10 โมงไหมคะ?"), "ค่ะ ตกลง"),
        (Lang::En, format!("Mau saya sampaikan bahwa Anda kosong tanggal {day} jam 10?"), "Iya."),
        (Lang::En, format!("أبلغه إنك فاضي يوم {day} الساعة 10؟"), "نعم."),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("你好，我有事找他。");
        assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
        c.ai(&question.replace("{when}", &say(&at, lang)));
        c.caller(yes);
        c.over().await;
        if !c.w.events().is_empty() || c.left().iter().any(|a| !a.time_unconfirmed) {
            wrong.push(format!("booked: {question}"));
        }
    }
    // They only say when they are free.
    let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
    c.caller(&format!("{}我有空。", say(&at, Lang::ZhTw)));
    check(&c.s, json!({ "start": at })).await;
    c.over().await;
    assert!(c.w.events().is_empty());

    let half = at.replace("T10:00", "T10:30");
    for (theirs, wish, question) in [
        (&at, "我想問預約的事。", format!("你是想了解{}的預約要怎麼取消嗎？", say(&at, Lang::ZhTw))),
        (&at, "我想取消預約。", format!("你是想了解{}的預約要怎麼取消嗎？", say(&at, Lang::ZhTw))),
        (&at, "我想取消預約。", format!("取消{}的預約要手續費，要我說明嗎？", say(&at, Lang::ZhTw))),
        (&at, "我想取消預約。", format!("要我轉達您想取消{}的預約嗎？", say(&at, Lang::ZhTw))),
        // Nobody spoke of cancelling.
        (&at, "我想問預約的事。", format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))),
        // Ten is not half past ten, nor the other way round.
        (&half, "我想取消預約。", format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))),
        (&half, "我想取消預約。", format!("要取消{}十點的預約嗎？", &say(&at, Lang::ZhTw).split("上午").next().unwrap())),
        (&at, "我想取消預約。", format!("要取消{}的預約嗎？", say(&half, Lang::ZhTw))),
    ] {
        let c = Call::again(theirs, Lang::ZhTw).await;
        c.goes(&[wish, &question, "好。"]);
        c.over().await;
        if c.w.events() != vec![theirs.clone()] {
            wrong.push(format!("cancelled {theirs}: {wish} / {question}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// 2. With several of theirs the one to be moved has to be named.
#[tokio::test]
async fn which_of_several_is_to_move_has_to_be_said() {
    let (mon, wed, to) = (next(Weekday::Mon, 10), next(Weekday::Wed, 10), next(Weekday::Fri, 11));
    let (m, n) = (say(&mon, Lang::ZhTw), say(&to, Lang::ZhTw));
    for (wish, question, moves) in [
        ("我想改預約時間。".to_string(), format!("要改到{n}嗎？"), false),
        ("我想改預約時間。".into(), format!("要把{m}的預約改到{n}嗎？"), true),
        (format!("我想把{m}的預約改時間。"), format!("要改到{n}嗎？"), true),
    ] {
        let w = world("rw").await;
        w.had("direct", &mon, "Alex").await;
        w.had("direct", &wed, "Alex").await;
        let c = Call::new(w, &usual("direct"), Lang::ZhTw).await;
        c.caller(&wish);
        changes::manage(&c.s, "reschedule", json!({ "date": &mon[..10], "new_start": to })).await;
        c.ai(&question);
        c.caller("好，掰掰。");
        c.over().await;
        let want = if moves { vec![to.clone(), wed.clone()] } else { vec![mon.clone(), wed.clone()] };
        assert_eq!(sorted(c.w.events()), sorted(want), "{wish} {question}");
        assert!(moves || c.left().iter().any(|a| a.start == to), "the owner has the new time to decide on");
    }
}

/// 3. One more is one more, on the call and after it, whatever the model says; one in
/// its place only when they asked for that. "All" goes with the cancelling.
#[tokio::test]
async fn one_more_leaves_the_first_alone() {
    let (first, second) = (next(Weekday::Mon, 10), next(Weekday::Tue, 13));
    let when = say(&second, Lang::ZhTw);
    for (wish, question, both) in [
        ("我還想再約一個時間。", format!("要約{when}嗎？"), true),
        ("那還有別的時間嗎？", format!("要約{when}嗎？"), true),
        ("我想把剛剛那個改時間。", format!("要改到{when}嗎？"), false),
    ] {
        for on_the_call in [false, true] {
            let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
            c.caller("我想約時間。");
            c.books(&first).await;
            c.ai("訂好了。還有別的事嗎？");
            c.caller(wish);
            check(&c.s, json!({ "start": second })).await;
            c.ai(&question);
            c.caller("好，掰掰。");
            if on_the_call {
                assert_eq!(propose(&c.s, &second, json!({ "confirmed_by_caller": true, "replaces_previous": true })).await["status"], "booked");
            }
            c.over().await;
            let want = if both { vec![first.clone(), second.clone()] } else { vec![second.clone()] };
            assert_eq!(sorted(c.w.events()), sorted(want), "{wish} on_the_call={on_the_call}");
        }
    }
    // Two are set, and they want "it" at another time: which one, the owner has to ask.
    for on_the_call in [false, true] {
        let third = next(Weekday::Wed, 11);
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("我想約兩個時間。");
        c.books(&first).await;
        c.books(&second).await;
        c.ai("都訂好了。");
        c.caller("我想改時間。");
        check(&c.s, json!({ "start": third })).await;
        c.ai(&format!("要改到{}嗎？", say(&third, Lang::ZhTw)));
        c.caller("好，掰掰。");
        if on_the_call {
            assert_eq!(propose(&c.s, &third, YES()).await["ask_first"], true);
        }
        c.over().await;
        assert_eq!(sorted(c.w.events()), sorted(vec![first.clone(), second.clone()]), "on_the_call={on_the_call}");
        assert!(c.left().iter().any(|a| a.start == third && a.time_unconfirmed), "the owner sees it: {:?}", brief(&c.left()));
    }
    for (lines, left) in [
        (vec!["幫我取消。", "好的，車子的東西都帶了嗎？", "全部都帶了。"], 2),
        (vec!["Cancel it please.", "Which one?", "That's all, bye."], 2),
        (vec!["Please cancel it, that's all."], 2),
        (vec!["兩個都取消。"], 0),
        (vec!["Please cancel both of them."], 0),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("我想約兩個時間。");
        c.books(&first).await;
        c.books(&second).await;
        c.ai("都訂好了。");
        c.goes(&lines);
        c.over().await;
        assert_eq!(c.w.events().len(), left, "{lines:?}");
        // None is said to be the one they want off.
        assert!(left == 0 || c.left().iter().all(|a| !a.cancel_asked && !a.taken_back.is_empty()), "the owner is to know: {lines:?}");
    }
}

/// 4. "Yes. Wait." is no yes, to anything, in any of these; nor is one taken back when
/// they are asked whether there is anything else.
#[tokio::test]
async fn wait_or_cannot_come_after_a_yes_stops_everything() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
    let mut wrong = Vec::new();
    let held = [
        (Lang::ZhTw, ["好。等一下。", "好。我再想想。"]),
        (Lang::En, ["Yes. Wait.", "Yes. Let me think about it."]),
        (Lang::Ja, ["はい。ちょっと待って。", "はい。ちょっと考えます。"]),
        (Lang::Ko, ["네. 잠깐만요.", "네. 생각해 볼게요."]),
        (Lang::Es, ["Sí. Un momento.", "Sí. Lo pienso."]),
        (Lang::Fr, ["Oui. Un instant.", "Oui. Je vais réfléchir."]),
        (Lang::De, ["Ja. Einen Moment.", "Ja. Ich überlege noch."]),
        (Lang::Pt, ["Sim. Um momento.", "Sim. Vou pensar."]),
        (Lang::En, ["Vâng. Khoan.", "Vâng. Để tôi suy nghĩ."]),
        (Lang::En, ["โอเค รอก่อน", "โอเค ขอคิดดูก่อน"]),
        (Lang::En, ["Iya. Sebentar.", "Iya. Saya pikir dulu."]),
        (Lang::En, ["نعم. لحظة.", "نعم. سأفكر."]),
    ];
    let mut cases: Vec<(Lang, Vec<String>)> = held.iter().flat_map(|(lang, said)| said.iter().map(|s| (*lang, vec![s.to_string()]))).collect();
    let more = |q: &str, a: &str| vec!["好。".to_string(), q.to_string(), a.to_string()];
    for (lang, a) in [(Lang::En, "No, I can't make it."), (Lang::ZhTw, "啊，那天我不能去。"), (Lang::Ja, "すみません、やっぱり行けません。"), (Lang::Es, "No, no puedo ir."), (Lang::Fr, "Non, je ne peux pas venir."), (Lang::De, "Nein, ich kann nicht kommen.")] {
        cases.push((lang, more("還有其他需要嗎？", a)));
    }
    for (lang, said) in &cases {
        for what in ["new", "move", "cancel"] {
            if what == "cancel" && said.len() > 1 {
                continue; // Not coming is why they cancel.
            }
            let c = if what == "new" { Call::new(world("rw").await, &usual("direct"), *lang).await } else { Call::again(&old, *lang).await };
            match what {
                "new" => {
                    c.caller("我想約時間。");
                    check(&c.s, json!({ "start": new })).await;
                    c.ai(&format!("要約{now}嗎？"));
                }
                "move" => {
                    c.caller("我想改預約時間。");
                    changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
                    c.ai(&format!("要改到{now}嗎？"));
                }
                _ => c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？")]),
            }
            c.goes(&said.iter().map(String::as_str).collect::<Vec<_>>());
            // On the call too, though the model says they agreed.
            match what {
                "new" => propose(&c.s, &new, YES()).await,
                "move" => changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await,
                _ => changes::manage(&c.s, "cancel", YES()).await,
            };
            c.over().await;
            let stands = if what == "new" { Vec::new() } else { vec![old.clone()] };
            if c.w.events() != stands {
                wrong.push(format!("{what}: {}", said.join(" / ")));
            }
        }
    }
    // "Nothing else" takes nothing back.
    for bye in ["No, that's all, thanks.", "沒有了，謝謝。", "No, eso es todo.", "Non, c'est tout, merci.", "Nein, das war's.", "いえ、大丈夫です。"] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("我想約時間。");
        check(&c.s, json!({ "start": new })).await;
        c.ai(&format!("要約{now}嗎？"));
        c.goes(&["好。", "還有其他需要嗎？", bye]);
        c.over().await;
        if c.w.events() != vec![new.clone()] {
            wrong.push(format!("not booked: {bye}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// 4. A name that is also a yes, given to the question for the name.
#[tokio::test]
async fn a_name_that_sounds_like_a_yes_is_a_name() {
    let at = next(Weekday::Tue, 10);
    for (lang, question, name) in [
        (Lang::Fr, "Donc rendez-vous le {when}, c'est bien ça ? Et votre nom ?", "Parfait."),
        (Lang::En, "So the appointment is on {when}, right? And may I have your name?", "Sure."),
        (Lang::ZhTw, "請問是約{when}，對嗎？請問您貴姓？", "好。"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("I'd like an appointment.");
        check(&c.s, json!({ "start": at })).await;
        c.ai(&question.replace("{when}", &say(&at, lang)));
        c.caller(name);
        c.over().await;
        assert!(c.w.events().is_empty(), "{question} {name}");
    }
}

/// 5. The phone is back, and things are not as they were: nothing is done, and the
/// owner is asked.
#[tokio::test]
async fn what_was_put_off_goes_by_how_things_stand_then() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    for (what, change) in [
        ("cancel", "moved"), ("cancel", "deleted"), ("cancel", "off"), ("cancel", "closed"), ("cancel", "nothing"), ("move", "moved"), ("move", "off"), ("move", "closed"), ("move", "notice"), ("move", "hold"), ("move", "nothing"), ("new", "notice"), ("new", "hold"),
        ("new", "closed"), ("new", "gap"), ("new", "nothing"),
    ] {
        let c = if what == "new" { Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await } else { Call::again(&old, Lang::ZhTw).await };
        let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
        match what {
            "cancel" => c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？")]),
            "move" => {
                c.caller("我想改預約時間。");
                changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
                c.ai(&format!("要改到{now}嗎？"));
            }
            _ => {
                c.caller("我想約時間。");
                check(&c.s, json!({ "start": new })).await;
                c.ai(&format!("要約{now}嗎？"));
            }
        }
        c.w.unplug().await;
        c.caller(if what == "cancel" { "對，取消，掰掰" } else { "好，沒問題，掰掰" });
        c.over().await;
        if what != "cancel" {
            c.w.tasks_of(&c.s, CALLER).await;
        }
        let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
        rt.appointment_caller_changes = true;
        let shifted = old.replace("T10", "T14");
        match change {
            "moved" => c.w.cal.lock().unwrap().events.iter_mut().for_each(|e| (e.2, e.3) = (shifted.clone(), old.replace("T10", "T15"))),
            "deleted" => c.w.cal.lock().unwrap().events.clear(),
            "off" => rt.appointment_caller_changes = false,
            "closed" => {
                let day = if what == "cancel" { &old[..10] } else { &new[..10] };
                crate::closures::add(&crate::closures::path(c.w.store.root()), day, day, Vec::new(), noon.date()).unwrap().unwrap();
            }
            "notice" => rt.appointment_min_notice_minutes = 10080 * 2,
            "hold" => rt.appointment_accept = "hold".into(),
            "gap" => {
                rt.appointment_buffer_minutes = 30;
                c.w.taken(&new.replace("T11:00", "T12:15"), &new.replace("T11:00", "T13:00"));
            }
            _ => {}
        }
        let before = c.w.events();
        let cal = c.w.cal.clone();
        let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
        c.w.reg.set_supports_sms(PHONE, true).await;
        let o = c.w.owner(&rt, &calls);
        o.finish_left(&Client::new(), noon).await;
        o.finish_left(&Client::new(), noon).await;
        if change == "nothing" {
            assert_eq!(c.w.events(), if what == "cancel" { vec![] } else { vec![new.clone()] }, "{what}");
            assert_eq!(c.w.texts().len(), 1, "{what}");
            continue;
        }
        assert_eq!(c.w.events(), before, "{what} {change}: as the owner left it");
        assert!(c.w.texts().is_empty(), "{what} {change}: nobody is told that it is done");
        let list = c.w.store.list(0).await;
        assert!(list.iter().all(|t| t.appointment.as_ref().unwrap().left_to_do.is_empty()), "{what} {change}: it is the owner's now");
        let asked = |a: &Appointment| if what == "cancel" { a.cancel_asked && a.status == BOOKED } else { a.status == PENDING && a.start == new };
        assert!(list.iter().any(|t| asked(t.appointment.as_ref().unwrap())), "{what} {change}");
    }
}

/// 6. The phone does not write or delete it: it is not said to be settled, and what
/// there was stands.
#[tokio::test]
async fn what_the_calendar_did_not_take_is_not_said_to_be_done() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    for (what, op, error) in [
        ("cancel", "cancel", "provider_error"), ("cancel", "cancel", "no_permission"), ("cancel", "cancel", "changed"), ("move", "move", "provider_error"), ("move", "move", "no_permission"), ("move", "busy", "no_permission"), ("new", "book", "no_permission"), ("new", "book", "provider_error"),
        ("new", "book", "unverified"), ("new", "busy", "provider_error"),
    ] {
        for later in [false, true] {
            let c = if what == "new" { Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await } else { Call::again(&old, Lang::ZhTw).await };
            let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
            match what {
                "cancel" => c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？")]),
                "move" => {
                    c.caller("我想改預約時間。");
                    changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
                    c.ai(&format!("要改到{now}嗎？"));
                }
                _ => {
                    c.caller("我想約時間。");
                    check(&c.s, json!({ "start": new })).await;
                    c.ai(&format!("要約{now}嗎？"));
                }
            }
            if later {
                c.w.unplug().await;
            }
            c.w.fail(op, error);
            c.caller(if what == "cancel" { "對，取消，掰掰" } else { "好，沒問題，掰掰" });
            c.over().await;
            if what != "cancel" {
                c.w.tasks_of(&c.s, CALLER).await;
            }
            let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
            rt.appointment_caller_changes = true;
            let o = c.w.owner(&rt, &calls);
            let cal = c.w.cal.clone();
            let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
            c.w.reg.set_supports_sms(PHONE, true).await;
            o.finish_left(&Client::new(), noon).await;
            o.text_changes(&Client::new(), &c.s.book).await;
            let at = format!("{what} {op} {error} later={later}");
            assert_eq!(c.w.events(), if what == "new" { vec![] } else { vec![old.clone()] }, "{at}");
            assert!(c.w.texts().is_empty(), "{at}: nobody is told that it is done");
            let list = c.w.store.list(0).await;
            let status = |start: &str| list.iter().filter_map(|t| t.appointment.as_ref()).find(|a| a.start == start).map(|a| a.status.clone());
            if what != "new" {
                assert_eq!(status(&old).as_deref(), Some(BOOKED), "{at}: it stands");
            }
            if what != "cancel" {
                assert_eq!(status(&new).as_deref(), Some(PENDING), "{at}: the owner's to decide");
            }
        }
    }
}

/// 7. Told for a sales or scam call only once it was read: what they agreed to is not
/// done, nobody is texted, and the owner learns of it. What the call itself changed is
/// told, with how to undo it.
#[tokio::test]
async fn a_call_judged_a_sales_call_at_the_end_changes_nothing() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for what in ["cancel", "move", "cancelled"] {
        let c = Call::again(&old, Lang::ZhTw).await;
        let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
        if what == "move" {
            c.caller("我想改預約時間。");
            changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
            c.ai(&format!("要改到{now}嗎？"));
            c.caller("好，掰掰。");
        } else {
            c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？"), "對，取消。"]);
        }
        if what == "cancelled" {
            assert_eq!(changes::manage(&c.s, "cancel", YES()).await["status"], "cancelled");
        }
        let before = c.w.events();
        c.s.book.finish_agreed().await;
        assert!(c.s.book.touches_earlier(), "{what}: the end of the call has to be read first");
        assert_eq!(c.w.events(), before, "{what}: nothing before it was read");
        let out = c.over_judged(true).await;
        assert_eq!(c.w.events(), before, "{what}");
        let todo = out.todo.unwrap_or_default();
        match what {
            "cancel" => assert!(todo.contains("對方要求取消，但沒有執行") && todo.contains("對，取消。"), "{todo}"),
            "move" => assert!(todo.contains("沒有執行") || todo.contains(&parse_local(&new).unwrap().day().to_string()), "{todo}"),
            _ => assert!(todo.contains("對方取消了預約") && todo.contains("復原"), "{todo}"),
        }
    }
}

/// 8. Late is late: word of it is left by the program, also when they hang up at once.
/// Another time they ask for is asked back.
#[tokio::test]
async fn late_is_told_and_another_time_is_asked_about() {
    let at = next(Weekday::Tue, 10);
    let (eleven, quarter) = (at.replace("T10:00", "T11:00"), at.replace("T10:00", "T10:15"));
    for (said, to, late) in [
        ("我會晚到，10:15到。", &quarter, true),
        ("我十點的預約會晚一點到，大概十一點到。", &eleven, true),
        ("I have the ten o'clock, I'm running late, I'll get there at 10:15.", &quarter, true),
        ("Em có hẹn lúc 10 giờ, em đến muộn 15 phút ạ.", &quarter, true),
        ("นัดสิบโมง จะไปสาย 15 นาทีค่ะ", &quarter, true),
        ("Saya terlambat 15 menit untuk janji jam 10.", &quarter, true),
        ("عندي ميعاد الساعة 10، هتأخر ربع ساعة.", &quarter, true),
        ("我會晚到。十一點行嗎？", &eleven, false),
    ] {
        let c = Call::again(&at, Lang::ZhTw).await;
        c.caller(said);
        let v = changes::manage(&c.s, "reschedule", json!({ "new_start": to })).await;
        assert_eq!((v["ask_first"] == true, v["noted"] == true), (!late, late), "{said}: {v}");
        c.over().await;
        let notes = c.w.store.list(0).await[0].appointment.clone().unwrap().caller_notes;
        assert_eq!(notes.iter().filter(|n| *n == said).count(), usize::from(late), "{said}: {notes:?}");
        assert_eq!(c.w.events(), vec![at.clone()]);
    }
    // Gone before the model did anything.
    let c = Call::again(&at, Lang::ZhTw).await;
    let said = "我約禮拜二十點，會晚十五分鐘到，掰掰。";
    c.caller(said);
    c.over().await;
    assert_eq!(c.w.store.list(0).await[0].appointment.clone().unwrap().caller_notes, vec![said.to_string()]);
}

/// Not clear enough to be done: the owner is told which one it is about and what the
/// caller said. They want it at another time and named none: that too.
#[tokio::test]
async fn what_is_not_clear_is_left_to_the_owner_in_their_words() {
    let at = next(Weekday::Tue, 10);
    let when = say(&at, Lang::ZhTw);
    for (lines, says) in [
        (vec!["我想取消預約。".to_string(), "請問您貴姓？".into(), "我姓陳。".into()], Some("對方要求取消，但沒有執行")),
        (vec!["我想取消預約。".into(), format!("要取消{when}的預約嗎？"), "我叫陳小美。".into()], Some("對方要求取消，但沒有執行")),
        (vec!["我想改一下預約時間。".into(), "請問要改到什麼時候？".into(), "我再打來。".into()], Some("我想改一下預約時間。")),
        (vec!["我想取消預約。".into(), format!("要取消{when}的預約嗎？"), "不要取消好了。".into()], None),
        (vec!["取消要錢嗎？".into(), "不用。".into(), "好，謝謝。".into()], None),
    ] {
        let c = Call::again(&at, Lang::ZhTw).await;
        c.goes(&lines.iter().map(String::as_str).collect::<Vec<_>>());
        let out = c.over().await;
        assert_eq!(c.w.events(), vec![at.clone()]);
        let todo = out.todo.unwrap_or_default();
        match says {
            Some(says) => assert!(todo.contains(says) && todo.contains('“'), "{lines:?}: {todo}"),
            None => assert!(todo.is_empty(), "{lines:?}: {todo}"),
        }
    }
}

// ----- and what they said last, of the very thing asked, is what counts

/// `{when}`, or in a language it is not said in, `{day}`.
fn asked(question: &str, at: &str, lang: Lang) -> String {
    question.replace("{when}", &say(at, lang)).replace("{day}", &parse_local(at).unwrap().day().to_string())
}

/// A yes to whether to look something up is that: what is found then is asked about
/// anew, and only a yes to that sets or cancels anything.
#[tokio::test]
async fn a_yes_to_looking_it_up_settles_nothing() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (lang, book, cancel, yes) in [
        (Lang::ZhTw, "要幫您查{when}還能預約嗎？", "取消{when}的預約前，要先幫你查一下嗎？", "好。"),
        (Lang::En, "Shall I check whether {when} can be booked?", "Before I cancel the appointment on {when}, shall I look it up?", "Yes."),
        (Lang::Ja, "{when}にご予約できるかお調べしましょうか？", "{when}のご予約をキャンセルする前に、お調べしましょうか？", "はい。"),
        (Lang::Ko, "{when}에 예약이 가능한지 알아봐 드릴까요?", "{when} 예약을 취소하기 전에 먼저 조회해 드릴까요?", "네."),
        (Lang::Es, "¿Quiere que compruebe si se puede reservar el {when}?", "Antes de cancelar la cita del {when}, ¿quiere que compruebe algo?", "Sí."),
        (Lang::Fr, "Voulez-vous que je vérifie si on peut réserver le {when} ?", "Avant d'annuler le rendez-vous du {when}, voulez-vous que je vérifie ?", "Oui."),
        (Lang::De, "Soll ich nachsehen, ob ein Termin am {when} frei ist?", "Bevor ich den Termin am {when} absage, soll ich nachsehen?", "Ja."),
        (Lang::Pt, "Quer que eu verifique se dá para marcar {when}?", "Antes de cancelar a consulta de {when}, quer que eu verifique?", "Sim."),
        (Lang::En, "Em kiểm tra ngày {day} lúc 10 giờ còn đặt lịch được không nhé?", "Trước khi hủy lịch ngày {day} lúc 10 giờ, em kiểm tra trước nhé?", "Vâng."),
        (Lang::En, "Mau saya cek apakah tanggal {day} jam 10 bisa dijadwalkan?", "Sebelum membatalkan janji tanggal {day} jam 10, mau saya cek dulu?", "Iya."),
        (Lang::En, "ให้เช็กก่อนไหมคะว่าวันที่ {day} เวลา 10 โมงจองได้ไหม?", "ก่อนยกเลิกนัดวันที่ {day} เวลา 10 โมง ให้เช็กก่อนไหมคะ?", "โอเค"),
        (Lang::En, "أشوفلك ينفع أحجز يوم {day} الساعة 10؟", "قبل إلغاء موعد يوم {day} الساعة 10، أشوفلك الأول؟", "نعم."),
    ] {
        for on_the_call in [false, true] {
            let c = Call::new(world("rw").await, &usual("direct"), lang).await;
            c.goes(&["我只想查一下。", &asked(book, &at, lang), yes]);
            assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
            if on_the_call {
                propose(&c.s, &at, YES()).await;
            }
            c.over().await;
            if !c.w.events().is_empty() || c.left().iter().any(|a| !a.time_unconfirmed) {
                wrong.push(format!("booked, on_the_call={on_the_call}: {book}"));
            }
            let c = Call::again(&at, lang).await;
            c.goes(&["我想取消預約。", &asked(cancel, &at, lang), yes]);
            if on_the_call {
                changes::manage(&c.s, "cancel", YES()).await;
            }
            c.over().await;
            if c.w.events() != vec![at.clone()] {
                wrong.push(format!("cancelled, on_the_call={on_the_call}: {cancel}"));
            }
        }
    }
    // Found, and asked about: that yes is to the thing itself.
    for question in ["{when}可以，要幫您預約嗎？", "我幫您查到{when}有空，要預約嗎？", "我有幫你查詢，{when}有空，請問是要約這個時間嗎？", "要幫您約{when}來看看房子嗎？", "要約{when}檢查一下車子嗎？"] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.goes(&["我只想查一下。", "要幫您查嗎？", "好。"]);
        check(&c.s, json!({ "start": at })).await;
        c.goes(&[]);
        c.ai(&asked(question, &at, Lang::ZhTw));
        c.caller("好，掰掰。");
        c.over().await;
        if c.w.events() != vec![at.clone()] {
            wrong.push(format!("not booked: {question}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The month, the year or the week the AI said is another one: that is not theirs.
#[tokio::test]
async fn another_month_or_week_is_another_appointment() {
    let at = next(Weekday::Tue, 10);
    let when = parse_local(&at).unwrap();
    let (day, month) = (when.day(), when.month() % 12 + 1);
    let en = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][month as usize - 1];
    for question in [
        format!("要取消{month}月{day}號星期二上午十點的預約嗎？"),
        format!("要取消{}年{}月{day}號星期二上午十點的預約嗎？", when.year() + 1, when.month()),
        "要取消下下週二上午十點的預約嗎？".to_string(),
        format!("要取消{month}/{day}星期二 10:00 的預約嗎？"),
        format!("Do you want to cancel the appointment on Tuesday, {en} {day}, at 10 a.m.?"),
    ] {
        for on_the_call in [false, true] {
            let c = Call::again(&at, Lang::ZhTw).await;
            c.goes(&["我想取消預約。", &question, "好。Yes."]);
            if on_the_call {
                assert_eq!(changes::manage(&c.s, "cancel", YES()).await["status"], "confirm_first", "{question}");
            }
            let out = c.over().await;
            assert_eq!(c.w.events(), vec![at.clone()], "{question}");
            assert!(out.todo.unwrap_or_default().contains("沒有執行"), "the owner is to know: {question}");
        }
    }
}

/// The caller's last word says whether it is one more or another time for the one there
/// is; what the AI makes of it does not.
#[tokio::test]
async fn one_more_after_all_moves_nothing() {
    let (first, second) = (next(Weekday::Mon, 10), next(Weekday::Tue, 13));
    let when = say(&second, Lang::ZhTw);
    let both = sorted(vec![first.clone(), second.clone()]);
    let mut wrong = Vec::new();
    for (wish, question, want) in [
        ("不是改時間，我要再約一筆。", "要約{when}嗎？", &both),
        ("我要再約一筆，不是要改時間。", "要約{when}嗎？", &both),
        ("我想改時間。啊不是，是再約一筆。", "要約{when}嗎？", &both),
        ("No, not a change, I want another appointment.", "要約{when}嗎？", &both),
        ("変更じゃなくて、もう一件予約したいです。", "要約{when}嗎？", &both),
        ("변경이 아니라 예약 하나 더 할게요.", "要約{when}嗎？", &both),
        ("No es cambiar, quiero otra cita.", "要約{when}嗎？", &both),
        ("Ce n'est pas pour changer, je veux un autre rendez-vous.", "要約{when}嗎？", &both),
        ("Nicht verschieben, ich möchte noch einen Termin.", "要約{when}嗎？", &both),
        ("Não é para mudar, quero mais uma consulta.", "要約{when}嗎？", &both),
        ("Không phải đổi lịch, em muốn đặt thêm một lịch.", "要約{when}嗎？", &both),
        ("Bukan mengubah, saya mau tambah janji lagi.", "要約{when}嗎？", &both),
        ("ไม่ใช่เลื่อน ขอจองอีกหนึ่งนัด", "要約{when}嗎？", &both),
        ("مش تغيير، عايز موعد تاني.", "要約{when}嗎？", &both),
        ("我要再約一筆。啊不是，是剛剛那個改時間。", "要改到{when}嗎？", &vec![second.clone()]),
        // The AI alone speaks of moving it: the owner is to see which it is.
        ("那星期二呢？", "要把剛剛那筆改到{when}嗎？", &vec![first.clone()]),
        ("不是改時間，我要再約一筆。", "要改到{when}嗎？", &vec![first.clone()]),
    ] {
        for on_the_call in [false, true] {
            let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
            c.caller("我想約時間。");
            c.books(&first).await;
            c.ai("訂好了。");
            c.caller(wish);
            check(&c.s, json!({ "start": second })).await;
            c.ai(&question.replace("{when}", &when));
            c.caller("好，掰掰。");
            if on_the_call {
                propose(&c.s, &second, json!({ "confirmed_by_caller": true, "replaces_previous": true })).await;
            }
            c.over().await;
            if sorted(c.w.events()) != *want {
                wrong.push(format!("{wish} {question} on_the_call={on_the_call}: {:?}", c.w.events()));
            } else if *want == vec![first.clone()] && !c.left().iter().any(|a| a.start == second && a.time_unconfirmed) {
                wrong.push(format!("the owner does not see it: {wish} {question} {:?}", brief(&c.left())));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "Both" is two: of three none goes, and the owner asks which.
#[tokio::test]
async fn both_of_three_is_not_all_of_them() {
    let days = [next(Weekday::Mon, 10), next(Weekday::Tue, 13), next(Weekday::Wed, 11)];
    let mut wrong = Vec::new();
    for (said, left) in [
        ("兩個都取消。", 3), ("Please cancel both of them.", 3), ("両方キャンセルしてください。", 3), ("둘 다 취소해 주세요.", 3), ("Cancele ambas, por favor.", 3), ("Annulez les deux, s'il vous plaît.", 3), ("Bitte beide absagen.", 3), ("Cancela os dois, por favor.", 3),
        ("三個都取消。", 0), ("全部取消。", 0), ("Please cancel all three.", 0), ("Please cancel all of them.", 0),
    ] {
        for on_the_call in [false, true] {
            let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
            c.caller("我想約三個時間。");
            for at in &days {
                c.books(at).await;
            }
            c.ai("都訂好了。");
            c.caller(said);
            if on_the_call {
                for at in &days {
                    propose(&c.s, at, json!({ "withdraw": true })).await;
                }
            }
            c.over().await;
            if c.w.events().len() != left || !c.left().iter().all(|a| !a.cancel_asked && !a.taken_back.is_empty()) {
                wrong.push(format!("{said} on_the_call={on_the_call}: {:?}", c.w.events()));
            }
        }
    }
    // Two of this call and one from before it are three as well.
    let c = Call::again(&days[2], Lang::ZhTw).await;
    c.caller("我想再約兩個時間。");
    c.books(&days[0]).await;
    c.books(&days[1]).await;
    c.goes(&[]);
    c.ai("都訂好了。");
    c.caller("兩個都取消。");
    let out = c.over().await;
    let said = format!("{} {}", out.todo.unwrap_or_default(), out.note.unwrap_or_default());
    if c.w.events().len() != 3 || said.contains("沒有執行") || !said.contains("沒說清楚是哪一筆") || !c.left().iter().all(|a| !a.cancel_asked && !a.taken_back.is_empty()) {
        wrong.push(format!("one from before: {said} {:?}", c.w.events()));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Asked once more whether they are sure, a no takes the yes before it back. Only one to
/// "anything else?" does not.
#[tokio::test]
async fn a_no_to_are_you_sure_takes_the_yes_back() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
    let mut wrong = Vec::new();
    for (lang, sure, other, no) in [
        (Lang::ZhTw, "確定嗎？", "還有其他需要嗎？", "不用。"),
        (Lang::ZhTw, "你確定嗎？", "請問還有別的事嗎？", "不用了，謝謝。"),
        (Lang::ZhTw, "還需要這樣做嗎？", "好的，都處理好了，還需要什麼嗎？", "不用。"),
        (Lang::En, "Are you sure?", "Is there anything else?", "No."),
        (Lang::En, "Shall I go ahead?", "Can I help you with something else?", "No, thanks."),
        (Lang::Ja, "よろしいですか？", "他に何かございますか？", "いいえ。"),
        (Lang::Ko, "확실하세요?", "다른 필요하신 것 있으세요?", "아니요."),
        (Lang::Es, "¿Está seguro?", "¿Necesita algo más?", "No."),
        (Lang::Fr, "Vous êtes sûr ?", "Avez-vous besoin d'autre chose ?", "Non."),
        (Lang::De, "Sind Sie sicher?", "Kann ich sonst noch etwas tun?", "Nein."),
        (Lang::Pt, "Tem certeza?", "Precisa de mais alguma coisa?", "Não."),
        (Lang::En, "Anh chắc chắn không ạ?", "Anh cần gì nữa không ạ?", "Không."),
        (Lang::En, "Anda yakin?", "Ada lagi yang bisa dibantu?", "Tidak."),
        (Lang::En, "แน่ใจไหมคะ?", "ต้องการอะไรอีกไหมคะ?", "ไม่ค่ะ"),
        (Lang::En, "متأكد؟", "محتاج حاجة تانية؟", "لا."),
    ] {
        for (question, done) in [(sure, false), (other, true)] {
            for what in ["new", "move", "cancel"] {
                for on_the_call in [false, true] {
                    let c = if what == "new" { Call::new(world("rw").await, &usual("direct"), lang).await } else { Call::again(&old, lang).await };
                    match what {
                        "new" => {
                            c.caller("我想約時間。");
                            check(&c.s, json!({ "start": new })).await;
                            c.ai(&format!("要約{now}嗎？"));
                        }
                        "move" => {
                            c.caller("我想改預約時間。");
                            changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
                            c.ai(&format!("要改到{now}嗎？"));
                        }
                        _ => c.goes(&["我想取消預約。", &format!("要取消{then}的預約嗎？")]),
                    }
                    c.goes(&["好。", question, no]);
                    if on_the_call {
                        match what {
                            "new" => propose(&c.s, &new, YES()).await,
                            "move" => changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await,
                            _ => changes::manage(&c.s, "cancel", YES()).await,
                        };
                    }
                    c.over().await;
                    let want = match (what, done) {
                        ("new", false) | ("cancel", true) => vec![],
                        ("cancel", false) | ("move", false) => vec![old.clone()],
                        _ => vec![new.clone()],
                    };
                    if c.w.events() != want {
                        wrong.push(format!("{what} on_the_call={on_the_call}: {question} / {no}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// They keep it after all, and the model had asked for the cancellation by then: the
/// owner is not told that they want it cancelled. What another call left stays.
#[tokio::test]
async fn what_they_keep_is_not_said_to_be_cancelled() {
    let at = next(Weekday::Tue, 10);
    let question = format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw));
    let mut wrong = Vec::new();
    for keep in [
        "不用取消，保留原約。", "不用。", "算了，不用了，謝謝。", "No.", "No, keep it.", "キャンセルしないで、そのままでお願いします。", "취소하지 말고 그대로 둬 주세요.", "No la cancele, déjela.", "Non, ne l'annulez pas.", "Nein, nicht absagen, ich möchte ihn behalten.",
        "Não cancele, pode deixar.", "Đừng hủy, giữ nguyên ạ.", "Jangan dibatalkan, tetap saja.", "ไม่ยกเลิกแล้ว เหมือนเดิมค่ะ", "لا تلغي الموعد، خليه.",
    ] {
        for before in [false, true] {
            let c = Call::again(&at, Lang::ZhTw).await;
            let id = c.prior().await.0;
            if before {
                let (rt, calls) = (usual("direct"), c.w.calls());
                assert!(c.w.owner(&rt, &calls).leave_note(&id, "對方要求取消，但沒有執行。", true).await);
            }
            c.caller("我想取消預約。");
            assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "confirm_first");
            c.ai(&question);
            c.caller(keep);
            let out = c.over().await;
            let (_, a) = c.prior().await;
            if c.w.events() != vec![at.clone()] || out.todo.is_some() || a.cancel_asked != before || a.caller_notes.len() != usize::from(before) {
                wrong.push(format!("{keep} before={before}: {:?} {:?}", out.todo, a.caller_notes));
            }
        }
    }
    // It is another one they want off: that is no wish to keep anything.
    let c = Call::again(&at, Lang::ZhTw).await;
    c.caller("我想取消預約。");
    changes::manage(&c.s, "cancel", json!({})).await;
    c.ai(&question);
    c.caller("不，不對，應該是別天的。");
    if !c.over().await.todo.unwrap_or_default().contains("沒有執行") {
        wrong.push("another one".into());
    }
    // One set on this very call as well.
    let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
    c.caller("我想約時間。");
    c.books(&at).await;
    c.ai("訂好了。");
    c.caller("取消要錢嗎？");
    assert_eq!(propose(&c.s, &at, json!({ "withdraw": true })).await["error"], "confirm_first");
    c.ai(&question);
    c.caller("不用取消，保留。");
    c.over().await;
    if c.w.events() != vec![at.clone()] || c.left()[0].cancel_asked {
        wrong.push("one of this call".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The owner has moved it since the caller was asked about it, in the calendar or here:
/// their change stands, on the call and while it is being read, and they are asked.
#[tokio::test]
async fn what_the_owner_changed_since_is_not_undone() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let (then, now) = (say(&old, Lang::ZhTw), say(&new, Lang::ZhTw));
    let noon = old.replace("T10", "T12");
    let mut wrong = Vec::new();
    for what in ["cancel", "move"] {
        for by in ["calendar", "here", "both"] {
            for when in ["on the call", "hung up", "being read"] {
                let c = Call::again(&old, Lang::ZhTw).await;
                let id = c.prior().await.0;
                let (action, args) = if what == "cancel" { ("cancel", json!({})) } else { ("reschedule", json!({ "new_start": new })) };
                c.caller(if what == "cancel" { "我想取消預約。" } else { "我想改預約時間。" });
                changes::manage(&c.s, action, args.clone()).await;
                c.ai(&if what == "cancel" { format!("要取消{then}的預約嗎？") } else { format!("要改到{now}嗎？") });
                if when == "being read" {
                    c.caller("好，掰掰。");
                    c.hung_up().await;
                }
                let (rt, calls) = (usual("direct"), c.w.calls());
                if by == "here" {
                    assert!(c.w.owner(&rt, &calls).move_to(&id, &noon, Some(Reply::None), false).await.unwrap().is_ok());
                } else {
                    c.w.cal.lock().unwrap().events.iter_mut().for_each(|e| (e.2, e.3) = (noon.clone(), noon.replace("T12", "T13")));
                    if by == "both" {
                        c.w.owner(&rt, &calls).follow_calendar().await;
                    }
                }
                let out = match when {
                    "being read" => {
                        c.s.book.finish_changes(false).await;
                        c.w.prior_outcome(&c.s.book).await
                    }
                    _ => {
                        c.caller("好，掰掰。");
                        if when == "on the call" {
                            let mut yes = args.clone();
                            yes["confirmed_by_caller"] = json!(true);
                            changes::manage(&c.s, action, yes).await;
                        }
                        c.over().await
                    }
                };
                let told = if what == "cancel" { out.todo.unwrap_or_default().contains("沒有執行") } else { c.left().iter().any(|a| a.start == new && a.status == PENDING) };
                if c.w.events() != vec![noon.clone()] || !told {
                    wrong.push(format!("{what} by={by} {when}: {:?} told={told}", c.w.events()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The program is started anew while the call is being read: what they agreed to is on
/// the appointment, is not done by itself, and the owner is asked, once.
#[tokio::test]
async fn a_cancellation_is_not_lost_when_the_program_starts_anew() {
    let at = next(Weekday::Mon, 10);
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    for how in ["done", "sales", "anew"] {
        let c = Call::again(&at, Lang::ZhTw).await;
        c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消，掰掰"]);
        c.hung_up().await;
        let (id, a) = c.prior().await;
        assert!(!a.left_to_do.is_empty(), "{how}: it is on the appointment while the call is read");
        let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
        rt.appointment_caller_changes = true;
        let o = c.w.owner(&rt, &calls);
        o.finish_left(&Client::new(), noon).await;
        assert_eq!((c.w.events(), c.prior().await.1.left_to_do), (vec![at.clone()], a.left_to_do.clone()), "{how}: not before that");
        if how == "anew" {
            let mut kept = json!(a);
            kept["left_to_do"]["judged_by"] = json!("the run before");
            let kept: Appointment = serde_json::from_value(kept).unwrap();
            c.w.store.patch(&id, TaskPatch { appointment: Some(kept), ..Default::default() }).await.unwrap();
            o.finish_left(&Client::new(), noon).await;
            o.finish_left(&Client::new(), noon).await;
        } else {
            c.s.book.finish_changes(how == "sales").await;
            c.w.prior_outcome(&c.s.book).await;
        }
        let a = c.prior().await.1;
        assert!(a.left_to_do.is_empty(), "{how}: {:?}", a.left_to_do);
        let notes = a.caller_notes.iter().filter(|n| n.starts_with("對方要求取消，但沒有執行")).count();
        match how {
            "done" => assert_eq!((c.w.events().len(), a.cancelled.as_str(), notes), (0, "caller", 0)),
            _ => assert_eq!((c.w.events(), a.cancel_asked, notes), (vec![at.clone()], true, 1), "{how}"),
        }
    }
}

// ----- from the 58 calls of 2026-12-24

/// What the owner reads under "to do" of what was set on the call.
fn todo_of(c: &Call) -> String {
    let set = c.s.book.outcome();
    [todo_line(set.as_ref(), &[]).unwrap_or_default(), set.as_ref().map(|a| summary_line(a, "")).unwrap_or_default()].join("\n")
}

/// y_regret: just booked, and they want it no more and are gone.
#[tokio::test]
async fn one_they_take_back_and_are_gone_is_off() {
    let at = next(Weekday::Tue, 10);
    for (lang, done, said) in [
        (Lang::ZhTw, "好的，我已經幫您將會議時間安排在{when}了。請問還有其他事情需要我轉達嗎？", "啊，等等，其實不用了，算了，先不要訂好了。我再考慮一下，晚點再打，拜拜！"),
        (Lang::Ja, "承知いたしました。それでは、{when}にて、王との打ち合わせを確かに承りました。当日をお待ちしております。", "あ、ちょっと待ってください。やっぱなしでお願いします。またかけ直します、失礼します!"),
        (Lang::En, "Done, you're booked for {when}. Anything else?", "Ah, wait, actually no, forget it, don't book it. I'll think it over and call again. Bye!"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        c.books(&at).await;
        c.ai(&done.replace("{when}", &say(&at, lang)));
        c.caller(said);
        c.over().await;
        assert!(c.w.events().is_empty() && c.left().is_empty(), "{said}: {:?} {}", c.w.events(), todo_of(&c));
    }
}

/// Not as clear as that, or one of several: the owner does not just read that it is booked.
/// It stands, unless they have to think about it ([`not_decided`]).
#[tokio::test]
async fn one_they_may_not_want_is_not_just_booked() {
    let (at, other) = (next(Weekday::Tue, 10), next(Weekday::Wed, 11));
    for (said, several, stands) in [("嗯，我再想想好了，掰掰。", false, false), ("算了，掰掰。", false, true), ("Hmm, let me think about it. Bye.", false, false), ("啊，等等，先不要訂好了，掰掰！", true, true)] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("...");
        if several {
            c.books(&other).await;
        }
        c.books(&at).await;
        c.ai("好的，已經幫您安排好了。");
        c.caller(said);
        c.over().await;
        let todo = todo_of(&c);
        let lines: Vec<&str> = todo.split([' ', '\n']).collect();
        assert_eq!(c.w.events().len(), usize::from(stands) + usize::from(several), "{said}");
        assert!(todo.contains("對方後來說先不要，請確認。") && todo.contains(said.trim()), "{said}: {todo}");
        assert_eq!(todo.matches("已排入預約").count(), if several { 2 } else { 0 }, "{said}: {lines:?}");
        // No text says it is booked.
        let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
        let tasks = c.w.tasks_of(&c.s, CALLER).await;
        for t in tasks.iter().filter(|t| t.appointment.as_ref().is_some_and(|a| a.start == at)) {
            let (title, body) = card_text(&rt, t, t.appointment.as_ref().unwrap(), "");
            assert!(!title.contains("已排入") && body.contains("請確認"), "{title} {body}");
        }
        drop(calls);
    }
    // Said, and settled after all; or only goodbye.
    for lines in [vec!["沒有了，謝謝，掰掰。"], vec!["不客氣，到時候見。"], vec!["我再想想。", "那要幫您取消嗎？", "不用取消，就這樣。"]] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("...");
        c.books(&at).await;
        c.ai("好的，已經幫您安排好了。請問還有其他事情嗎？");
        c.goes(&lines);
        c.over().await;
        let todo = todo_of(&c);
        assert!(c.w.events().len() == 1 && todo.contains("已排入預約") && !todo.contains("請確認"), "{lines:?}: {todo}");
    }
}

/// x_nocancel_id: "Yes. Don't cancel it, just move it" is a yes to the new time.
#[tokio::test]
async fn just_move_it_moves_it() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for on_the_call in [true, false] {
        let c = Call::again(&old, Lang::parse_any("id").unwrap()).await;
        c.caller("Halo, saya Siti Aminah. Saya mau minta tolong ubah jadwal janji temu saya hari Senin. Diganti ke hari Selasa jam 11.00 siang ya.");
        assert_eq!(changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await["moved"], false);
        c.ai(&format!("Baik Bu Siti, saya ulangi: janji temu Anda dipindah ke {}, betul?", say(&new, Lang::En)));
        c.caller("Iya, betul. Jangan dibatalkan ya. Dipindah saja ke hari Selasa jam 11.00 siang itu.");
        if on_the_call {
            assert_eq!(changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await["status"], "moved");
        }
        c.over().await;
        assert_eq!(c.w.events(), vec![new.clone()], "on_the_call={on_the_call}");
    }
}

/// y_move2_en: which of two was never said in full. The AI is told what is missing and
/// what to say; when it says "confirmed" all the same, the owner is told so.
#[tokio::test]
async fn a_change_not_taken_says_why_and_what_the_caller_thinks() {
    let (tue, wed, new) = (next(Weekday::Tue, 10), next(Weekday::Wed, 13), next(Weekday::Wed, 11));
    let w = world("rw").await;
    w.had("direct", &tue, "Alex").await;
    w.had("direct", &wed, "Alex").await;
    let c = Call::new(w, &usual("direct"), Lang::En).await;
    c.caller("Hi, I'm calling to see if I could change the time of one of my upcoming appointments.");
    assert_eq!(changes::manage(&c.s, "reschedule", json!({})).await["status"], "which_one");
    c.ai(&format!("You have two: {} and {}. Which one would you like to change?", say(&tue, Lang::En), say(&wed, Lang::En)));
    c.caller("I need to move the Wednesday afternoon appointment to 11:00 in the morning on that same day.");
    let args = json!({ "date": &wed[..10], "time": "13:00", "new_start": new });
    changes::manage(&c.s, "reschedule", args.clone()).await;
    c.ai(&format!("So, just to confirm, you'd like to move your appointment to {}, right?", say(&new, Lang::En)));
    c.caller("Yes, that's right. Could you let me know where my two appointments now stand?");
    let mut yes = args;
    yes["confirmed_by_caller"] = json!(true);
    let v = changes::manage(&c.s, "reschedule", yes).await;
    let tell = v["tell_caller"].as_str().unwrap();
    assert!(v["moved"] == false && tell.contains(&format!("still on {}", say(&wed, Lang::En))) && tell.contains("more than one") && tell.contains(&say(&new, Lang::En)) && !tell.contains('{'), "{v}");
    c.ai(&format!("That is now confirmed for {}, while your other appointment remains scheduled for {}.", say(&new, Lang::En), say(&tue, Lang::En)));
    c.caller("Great, thanks for your help. Goodbye!");
    c.over().await;
    assert_eq!(sorted(c.w.events()), sorted(vec![tue, wed]));
    let todo = todo_of(&c);
    assert!(todo.contains("對方以為已經好了") && !todo.contains("已排入預約"), "{todo}");
}

/// x_recancel_ja: "please cancel all of it", the AI says it does and calls nothing.
#[tokio::test]
async fn all_of_it_off_is_off_though_nothing_was_called() {
    let (first, at) = (next(Weekday::Tue, 10), next(Weekday::Tue, 13));
    let c = Call::new(world("rw").await, &usual("direct"), Lang::Ja).await;
    c.caller(&format!("{}にお願いしたいんですけど。空いてますか?", say(&first, Lang::Ja)));
    propose(&c.s, &first, json!({})).await;
    c.ai("承知いたしました。お預かりいたします。確認が取れ次第、改めてご連絡いたしますね。");
    c.caller("あ、すみません。ちょっと都合が悪くなってしまって。同じ日の午後1時に変更できますか?");
    c.ai(&format!("かしこまりました。{}、こちらへの変更でよろしいでしょうか?", say(&at, Lang::Ja)));
    c.caller("はい、そうです。その日時でお願いします。");
    assert_eq!(propose(&c.s, &at, json!({ "confirmed_by_caller": true, "replaces_previous": true })).await["status"], "booked");
    c.goes(&[]);
    c.ai("承知いたしました。ご予約を確定いたしました。それでは失礼いたします。");
    c.goes(&[
        "あ、ごめんなさい。やっぱり全部キャンセルしてください。",
        "とんでもございません。かしこまりました。先ほどのご予約をすべてキャンセルさせていただきます。",
        "ありがとうございます。あと他に予約が入ってないか確認してもいいですか?",
        "あいにく私の権限では、特定の日時以外のスケジュールを確認することができかねます。",
        "そうですか、分かりました。では、失礼します。",
    ]);
    c.over().await;
    assert!(c.w.events().is_empty() && c.left().is_empty(), "{:?} {}", c.w.events(), todo_of(&c));
}

/// The phone would not take it off, and the AI said it did.
#[tokio::test]
async fn one_said_to_be_cancelled_that_is_not_says_so() {
    let at = next(Weekday::Tue, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    c.w.unplug().await;
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消。", "好的，已經幫您取消了。", "謝謝，掰掰。"]);
    let todo = c.over().await.todo.unwrap_or_default();
    assert!(todo.contains("沒有執行") && todo.contains("對方以為已經好了"), "{todo}");
}

/// y_two3: two of three named in one breath. Those two go, or the one that does not is
/// the owner's to see to; the third is never said to be cancelled.
#[tokio::test]
async fn two_of_three_named_are_the_two() {
    let (tue, wed, thu) = (next(Weekday::Tue, 10), next(Weekday::Wed, 13), next(Weekday::Thu, 11));
    let zh = |at: &String| say(at, Lang::ZhTw);
    let ja = |at: &String| say(at, Lang::Ja);
    let zh_wish = "喂，你好。我想跟他改一下時間。我原本禮拜二早上10點還有禮拜三下午1點的約想取消。不過禮拜四早上11點的那一場我會準時過去。".to_string();
    let ja_wish = format!("あ、佐藤です。予約の件でお電話したんですが。{}と{}の予約をキャンセルして。{}はそのままでお願いできますか?", ja(&tue), ja(&wed), ja(&thu));
    for (lang, wish, question, yes, left) in [
        (Lang::ZhTw, zh_wish.clone(), format!("要取消{}的約，對嗎？", zh(&tue)), "對對對，麻煩把那兩個都取消，謝謝喔，掰掰！", vec![thu.clone()]),
        (Lang::ZhTw, zh_wish.clone(), format!("要取消{}的約，對嗎？", zh(&tue)), "對，掰掰！", vec![wed.clone(), thu.clone()]),
        (Lang::ZhTw, zh_wish, "請問還有什麼事嗎？".to_string(), "沒有了，掰掰！", vec![tue.clone(), wed.clone(), thu.clone()]),
        (Lang::Ja, ja_wish, format!("{}と、{}のご予約をキャンセルということで、お間違いございませんか?{}のご予定はそのまま承知いたしました。", ja(&tue), ja(&wed), ja(&thu)), "はい、両方キャンセルでお願いします。失礼します!", vec![thu.clone()]),
    ] {
        let w = world("rw").await;
        for at in [&tue, &wed, &thu] {
            w.had("direct", at, "Alex").await;
        }
        let c = Call::new(w, &usual("direct"), lang).await;
        c.caller(&wish);
        let v = changes::manage(&c.s, "cancel", json!({ "date": &tue[..10], "time": "10:00" })).await;
        assert!(v["tell_caller"].as_str().unwrap().contains(&format!("also named {}", say(&wed, lang))) && !v["tell_caller"].as_str().unwrap().contains(&say(&thu, lang)), "{v}");
        c.ai(&question);
        c.caller(yes);
        let out = c.over().await;
        assert_eq!(sorted(c.w.events()), sorted(left.clone()), "{question} {yes}");
        let todo = out.todo.unwrap_or_default();
        for at in [&tue, &wed] {
            let day = parse_local(at).unwrap().format("%-m/%-d（").to_string();
            assert_eq!(todo.split(" / ").any(|l| l.starts_with(&day) && l.contains("沒有執行")), left.contains(at), "{question} {yes}: {todo}");
        }
        let day = parse_local(&thu).unwrap().format("%-m/%-d（").to_string();
        assert!(!todo.contains(&day), "{question} {yes}: {todo}");
        for t in c.w.store.list(0).await {
            let a = t.appointment.unwrap();
            assert!(a.start != thu || (!a.cancel_asked && a.caller_notes.is_empty()), "{:?}", a.caller_notes);
        }
    }
}

/// One of three by number only: which ones the owner asks, and none is said to be it.
#[tokio::test]
async fn two_of_three_not_named_are_asked_about() {
    let days = [next(Weekday::Tue, 10), next(Weekday::Wed, 13), next(Weekday::Thu, 11)];
    let w = world("rw").await;
    for at in &days {
        w.had("direct", at, "Alex").await;
    }
    let c = Call::new(w, &usual("direct"), Lang::ZhTw).await;
    c.goes(&["我有三個預約，幫我取消其中兩個。", "好的，會幫您轉達。", "好，掰掰。"]);
    let out = c.over().await;
    let said = format!("{} {}", out.todo.unwrap_or_default(), out.note.unwrap_or_default());
    assert!(c.w.events().len() == 3 && said.contains("沒說清楚是哪一筆") && !said.contains("對方要求取消"), "{said}");
}

/// It is cancelled as they asked: nobody has to be told that it was changed.
#[tokio::test]
async fn one_cancelled_as_they_asked_is_not_said_to_be_unheard() {
    let at = next(Weekday::Tue, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消。掰掰。"]);
    let before = c.w.cal.lock().unwrap().asked("status");
    assert_eq!(changes::manage(&c.s, "cancel", YES()).await["status"], "cancelled");
    // Looked at once before it goes; the phone checks again itself.
    assert!(c.w.cal.lock().unwrap().asked("status") - before <= 2, "{}", c.w.cal.lock().unwrap().asked("status") - before);
    let todo = c.over().await.todo.unwrap_or_default();
    assert!(c.w.events().is_empty() && !todo.contains("可能沒聽到"), "{todo}");
}

/// Done once the phone is back: the record of the call says so as well.
#[tokio::test]
async fn the_record_says_so_once_it_is_done() {
    let at = next(Weekday::Mon, 10);
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    let c = Call::again(&at, Lang::ZhTw).await;
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))]);
    c.w.unplug().await;
    c.caller("對，取消，掰掰");
    let todo = c.over().await.todo.unwrap();
    assert!(todo.contains("沒有執行"), "{todo}");
    let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
    rt.appointment_caller_changes = true;
    let record = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    let id = calls.finalize(record, "ended").await.id;
    calls.save_notes(&id, &crate::calls::CallNotes { summary: format!("對方：Alex\n要處理：{todo}"), ..Default::default() }).await.unwrap();
    let o = c.w.owner(&rt, &calls);
    o.note_record(&c.s.book, &id).await;
    let cal = c.w.cal.clone();
    let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
    o.finish_left(&Client::new(), noon).await;
    assert!(c.w.events().is_empty());
    let said = calls.load_notes(&id).await.unwrap().summary;
    assert!(!said.contains("沒有執行") && said.contains("對方取消了預約"), "{said}");
}

/// d_pickday: asked when it would suit for a meal, days are named and not the rest of
/// today, near a mealtime.
#[tokio::test]
async fn a_meal_with_no_day_gets_several_days_at_mealtimes() {
    for (wish, meal) in [("我想找老王吃飯啦，下禮拜哪天有空？", true), ("他什麼時候有空？", false)] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller(wish);
        for args in [json!({ "when_free": true }), json!({ "when_free": true, "date": &on(0, 0)[..10] })] {
            let v = check(&c.s, args).await;
            let starts: Vec<String> = v["openings"].as_array().unwrap().iter().map(|o| o["start"].as_str().unwrap().to_string()).collect();
            let days: std::collections::HashSet<&str> = starts.iter().map(|s| &s[..10]).collect();
            assert!(starts.len() > 1 && days.len() == starts.len() && !days.contains(&on(0, 0)[..10]), "{wish}: {starts:?}");
            assert!(!meal || starts.iter().all(|s| ["T11", "T12", "T13"].iter().any(|h| s.contains(h))), "{wish}: {starts:?}");
        }
    }
}

fn at_hour(hour: u32) -> chrono::NaiveDateTime {
    chrono::Local::now().date_naive().and_hms_opt(hour, 0, 0).unwrap()
}

fn row<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["bookings"].as_array().unwrap().iter().find(|b| b["id"].as_str() == Some(id)).unwrap_or_else(|| panic!("missing {id}: {list}"))
}

/// An old file without the new fields still reads; a reason that is not one of the two is blank.
#[test]
fn an_old_appointment_without_cancel_why_still_reads() {
    let old: Appointment = serde_json::from_value(json!({
        "start": "2030-03-09T10:00", "end": "2030-03-09T11:00", "mode": "confirm", "status": "booked"
    }))
    .unwrap();
    assert!(old.cancel_why.is_empty() && !old.cancel_asked && old.left_to_do.is_empty());
    let odd: Appointment = serde_json::from_value(json!({
        "start": "2030-03-09T10:00", "end": "2030-03-09T11:00", "mode": "confirm", "status": "booked",
        "cancel_why": "nope", "left_to_do": { "what": "cancel" }
    }))
    .unwrap();
    assert!(odd.cancel_why.is_empty() && odd.left_to_do.hung_at.is_empty() && odd.left_to_do.what == "cancel");
    let late: Appointment = serde_json::from_value(json!({
        "start": "2030-03-09T10:00", "end": "2030-03-09T11:00", "mode": "confirm", "status": "booked",
        "cancel_asked": true, "cancel_why": "late"
    }))
    .unwrap();
    assert_eq!((late.cancel_asked, late.cancel_why.as_str()), (true, "late"));
}

/// No deadline: only a delayed action that is already too close is not done by itself.
#[test]
fn caller_timing_without_a_deadline_only_uses_too_close() {
    let start = chrono::NaiveDateTime::parse_from_str("2030-06-02T10:00", "%Y-%m-%dT%H:%M").unwrap();
    let asked = start - chrono::Duration::days(2);
    let hung = start - chrono::Duration::hours(5);
    assert_eq!(super::super::caller_timing(0, start, asked, None), super::super::Timing::Do);
    assert_eq!(super::super::caller_timing(0, start, asked, Some((hung + chrono::Duration::minutes(3), hung))), super::super::Timing::Do);
    assert_eq!(super::super::caller_timing(0, start, asked, Some((hung + chrono::Duration::hours(4), hung))), super::super::Timing::TooClose);
    // Equal to the deadline still counts as in time. This ticket does not write `late`.
    assert_eq!(super::super::caller_timing(60, start, start - chrono::Duration::minutes(60), None), super::super::Timing::Do);
    assert_eq!(super::super::caller_timing(60, start, start - chrono::Duration::minutes(59), None), super::super::Timing::LateNotice);
}

/// Asked to cancel on the call, after hanging up, or found again after a restart:
/// each waits, and keeping it sends one text.
#[tokio::test]
async fn a_cancel_the_caller_asked_waits_and_keep_sends_once() {
    let at = next(Weekday::Mon, 10);
    let noon = at_hour(12);
    // The mark an unfinished cancel on the call leaves on a booking that stands.
    let during = Call::again(&at, Lang::ZhTw).await;
    let (id, mut a) = during.prior().await;
    a.cancel_asked = true;
    during.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    // Agreed, then the call is not one that may change anything: still waiting.
    let hung = Call::again(&at, Lang::ZhTw).await;
    hung.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消，掰掰"]);
    hung.hung_up().await;
    hung.s.book.finish_changes(true).await;
    hung.w.prior_outcome(&hung.s.book).await;
    let (hid, ha) = hung.prior().await;
    assert!(ha.cancel_asked && hung.w.events() == vec![at.clone()], "after hanging up: {ha:?}");
    // Restart before it is judged.
    let anew = Call::again(&at, Lang::ZhTw).await;
    anew.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)), "對，取消，掰掰"]);
    anew.hung_up().await;
    let (aid, aa) = anew.prior().await;
    assert!(!aa.left_to_do.judged_by.is_empty(), "it is on the appointment while the call is read");
    let mut kept = json!(aa);
    kept["left_to_do"]["judged_by"] = json!("the run before");
    anew.w.store.patch(&aid, TaskPatch { appointment: Some(serde_json::from_value(kept).unwrap()), ..Default::default() }).await.unwrap();
    let (mut rt, calls) = (anew.w.texting("direct").await, anew.w.calls());
    rt.appointment_caller_changes = true;
    let o = anew.w.owner(&rt, &calls);
    o.finish_left(&Client::new(), noon).await;
    let aa = anew.prior().await.1;
    assert!(aa.cancel_asked && aa.left_to_do.is_empty() && anew.w.events() == vec![at.clone()], "after a restart: {aa:?}");

    for (name, c, id) in [("on the call", &during, id), ("hung up", &hung, hid), ("restart", &anew, aid)] {
        let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
        let o = c.w.owner(&rt, &calls);
        let list = o.bookings().await;
        let b = row(&list, &id);
        assert_eq!((b["can"]["keep"].as_bool(), b["cancel_asked"].as_bool()), (Some(true), Some(true)), "{name}: {b}");
        c.w.texts();
        let first = o.keep(&id, Some(Reply::Sms)).await.unwrap();
        assert!(first.is_ok(), "{name}: {first:?}");
        let sent = c.w.texts();
        assert_eq!(sent.len(), 1, "{name}: {sent:?}");
        let again = o.keep(&id, Some(Reply::Sms)).await.unwrap();
        let err = again.unwrap_err();
        assert!(err == Refusal::AlreadyDecided, "{name}: {err:?}");
        assert!(c.w.texts().is_empty(), "{name}: a second press sends nothing");
        let list = o.bookings().await;
        let b = row(&list, &id);
        assert_eq!(b["can"]["keep"].as_bool(), Some(false), "{name}: {b}");
    }
}

/// Kept, and then the caller calls again to cancel: it can be kept again. What else
/// they had said is still there.
#[tokio::test]
async fn a_booking_kept_once_can_be_kept_again() {
    let at = next(Weekday::Mon, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
    let o = c.w.owner(&rt, &calls);
    let id = c.prior().await.0;
    for round in 1..=2 {
        let mut a = c.prior().await.1;
        a.cancel_asked = true;
        a.caller_notes = vec!["會帶兩個小孩".to_string(), super::super::OWNER_CANCEL_NOT_DONE.for_owner()];
        c.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
        c.w.texts();
        let done = o.keep(&id, Some(Reply::Sms)).await.unwrap();
        assert!(done.is_ok(), "round {round}: {done:?}");
        assert_eq!(c.w.texts().len(), 1, "round {round}");
        let a = c.prior().await.1;
        assert!(!a.cancel_asked && a.caller_notes == ["會帶兩個小孩"], "round {round}: {a:?}");
    }
}

/// How many notices the owner got about the bookings of `c`. The list is the whole
/// program's: tests running beside this one put theirs in it too.
async fn told(c: &Call) -> usize {
    let mine: Vec<String> = c.w.store.list(0).await.into_iter().map(|t| t.id).collect();
    crate::appointments::NOTICED.lock().unwrap().iter().filter(|id| mine.contains(id)).count()
}

/// The phone stays offline after a new time was agreed: too close to it, it is the
/// owner's, and it is not set when the phone comes back.
#[tokio::test]
async fn a_new_time_left_offline_is_handed_over_when_too_close() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let c = Call::again(&old, Lang::ZhTw).await;
    c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw))]);
    changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
    c.w.unplug().await;
    c.caller("好，沒問題，掰掰");
    c.over().await;
    c.w.tasks_of(&c.s, CALLER).await;
    let find = || async {
        let t = c.w.store.list(0).await.into_iter().find(|t| t.appointment.as_ref().is_some_and(|a| a.start == new)).unwrap();
        (t.id.clone(), t.appointment.unwrap())
    };
    let (id, mut a) = find().await;
    assert!(a.left_to_do.what == "book" && !a.left_to_do.hung_at.is_empty(), "{:?}", a.left_to_do);
    a.left_to_do.hung_at = stamp(chrono::NaiveDateTime::parse_from_str(&new, "%Y-%m-%dT%H:%M").unwrap() - chrono::Duration::days(1));
    c.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
    rt.appointment_caller_changes = true;
    let o = c.w.owner(&rt, &calls);
    // An hour before the new time.
    let near = chrono::NaiveDateTime::parse_from_str(&new, "%Y-%m-%dT%H:%M").unwrap() - chrono::Duration::hours(1);
    let before = told(&c).await;
    o.finish_left(&Client::new(), near).await;
    let a = find().await.1;
    assert!(a.left_to_do.is_empty() && a.status == PENDING, "{a:?}");
    assert_eq!(told(&c).await - before, 1, "told once");
    let cal = c.w.cal.clone();
    let _phone = FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
    o.finish_left(&Client::new(), near).await;
    assert_eq!(c.w.events(), vec![old.clone()], "not moved by itself any more");
}

/// A reschedule agreed before the program starts again waits as a new time.
/// One that was judged is not made again.
#[tokio::test]
async fn a_reschedule_is_not_lost_or_done_twice_when_the_program_starts_anew() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let noon = at_hour(12);
    let anew = Call::again(&old, Lang::ZhTw).await;
    let now = say(&new, Lang::ZhTw);
    anew.goes(&["我想改時間。", &format!("要改到{now}嗎？")]);
    changes::manage(&anew.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
    anew.caller("好，掰掰");
    anew.hung_up().await;
    let (id, a) = anew.prior().await;
    assert_eq!(a.left_to_do.what, "move", "the new time is kept before it is judged: {:?}", a.left_to_do);
    assert_eq!(a.left_to_do.to_start, new);
    let mut kept = json!(a);
    kept["left_to_do"]["judged_by"] = json!("the run before");
    anew.w.store.patch(&id, TaskPatch { appointment: Some(serde_json::from_value(kept).unwrap()), ..Default::default() }).await.unwrap();
    let (mut rt, calls) = (anew.w.texting("direct").await, anew.w.calls());
    rt.appointment_caller_changes = true;
    let o = anew.w.owner(&rt, &calls);
    let before = told(&anew).await;
    o.finish_left(&Client::new(), noon).await;
    o.finish_left(&Client::new(), noon).await;
    let added = told(&anew).await - before;
    assert_eq!(added, 1, "told once");
    assert_eq!(anew.w.events(), vec![old.clone()], "the original time is not moved");
    let waiting = anew.w.store.list(0).await.into_iter().filter(|t| t.appointment.as_ref().is_some_and(|a| a.status == PENDING && a.start == new)).count();
    assert_eq!(waiting, 1, "one new time waits");
    let a = anew.prior().await.1;
    assert!(a.left_to_do.is_empty() && a.start == old, "{a:?}");

    let done = Call::again(&old, Lang::ZhTw).await;
    done.goes(&["我想改時間。", &format!("要改到{now}嗎？")]);
    changes::manage(&done.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
    done.caller("好，掰掰");
    done.over().await;
    let (rt, calls) = (done.w.texting("direct").await, done.w.calls());
    let o = done.w.owner(&rt, &calls);
    let events = done.w.events();
    let waiting = done.w.store.list(0).await.len();
    let before = told(&done).await;
    o.finish_left(&Client::new(), noon).await;
    assert_eq!((done.w.events(), done.w.store.list(0).await.len(), told(&done).await - before), (events, waiting, 0));
}

/// The phone stays offline: a few minutes is not given up; night does not ring;
/// one that starts before morning is handed over quietly; coming back does not do it.
#[tokio::test]
async fn an_offline_phone_does_not_give_up_until_it_is_too_close() {
    let at = next(Weekday::Wed, 10);
    async fn ask(c: &Call, at: &str) {
        c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(at, Lang::ZhTw))]);
        c.w.unplug().await;
        c.caller("對，取消，掰掰");
    }
    // A few minutes: still to be done, not handed over.
    let brief = Call::again(&at, Lang::ZhTw).await;
    ask(&brief, &at).await;
    brief.over().await;
    let (_id, a) = brief.prior().await;
    assert_eq!(a.left_to_do.what, "cancel");
    assert!(!a.left_to_do.hung_at.is_empty(), "the hang-up is kept: {:?}", a.left_to_do);
    let (mut rt, calls) = (brief.w.texting("direct").await, brief.w.calls());
    rt.appointment_caller_changes = true;
    let o = brief.w.owner(&rt, &calls);
    o.finish_left(&Client::new(), at_hour(12)).await;
    let a = brief.prior().await.1;
    assert!(a.left_to_do.what == "cancel" && a.cancel_why.is_empty() && brief.w.events() == vec![at.clone()], "a few minutes is not given up: {a:?}");

    // Night, and it starts after morning: wait, and do not ring.
    let night = Call::again(&at, Lang::ZhTw).await;
    ask(&night, &at).await;
    night.over().await;
    let (id, mut a) = night.prior().await;
    let later = at_hour(8) + chrono::Duration::minutes(30);
    (a.start, a.end) = (stamp(later), stamp(later + chrono::Duration::hours(1)));
    a.left_to_do.hung_at = stamp(at_hour(12) - chrono::Duration::days(1));
    night.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    let (mut rt, calls) = (night.w.texting("direct").await, night.w.calls());
    rt.appointment_caller_changes = true;
    let o = night.w.owner(&rt, &calls);
    let before = told(&night).await;
    o.finish_left(&Client::new(), at_hour(7)).await;
    let a = night.prior().await.1;
    assert!(a.left_to_do.what == "cancel" && a.cancel_why.is_empty(), "night waits: {a:?}");
    assert_eq!(told(&night).await, before);

    // Starts before morning: hand it over, without a notice.
    let early = Call::again(&at, Lang::ZhTw).await;
    ask(&early, &at).await;
    early.over().await;
    let (id, mut a) = early.prior().await;
    let start = at_hour(7);
    (a.start, a.end) = (stamp(start), stamp(start + chrono::Duration::hours(1)));
    a.left_to_do.hung_at = stamp(at_hour(12) - chrono::Duration::days(1));
    early.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    let (mut rt, calls) = (early.w.texting("direct").await, early.w.calls());
    rt.appointment_caller_changes = true;
    let o = early.w.owner(&rt, &calls);
    let before = told(&early).await;
    o.finish_left(&Client::new(), at_hour(6)).await;
    let a = early.prior().await.1;
    assert!(a.cancel_asked && a.cancel_why == "waited" && a.left_to_do.is_empty(), "handed over: {a:?}");
    assert_eq!(told(&early).await, before, "no ring at night");
    let cal = early.w.cal.clone();
    let _phone = FakePhone::connect(&early.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await;
    o.finish_left(&Client::new(), at_hour(12)).await;
    let a = early.prior().await.1;
    assert!(a.cancel_asked && early.w.events().len() == 1, "coming back does not cancel it: {a:?} {:?}", early.w.events());
}

/// They ask to cancel the one at `at`, or to have it at `to`, the AI asks back in full, and
/// they say yes and are gone. `unplugged`: the phone goes before that yes.
async fn agrees_to(c: &Call, what: &str, at: &str, to: &str, unplugged: bool) {
    if what == "cancel" {
        c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(at, Lang::ZhTw))]);
    } else {
        c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(to, Lang::ZhTw))]);
        changes::manage(&c.s, "reschedule", json!({ "new_start": to })).await;
    }
    if unplugged {
        c.w.unplug().await;
    }
    c.caller(if what == "cancel" { "對，取消，掰掰" } else { "好，沒問題，掰掰" });
}

/// The phone of `c` is there again.
async fn plugged_in(c: &Call) -> FakePhone {
    let cal = c.w.cal.clone();
    FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await
}

/// Their appointment from before the call, changed by `change`.
async fn patched(c: &Call, change: impl FnOnce(&mut Appointment)) -> String {
    let (id, mut a) = c.prior().await;
    change(&mut a);
    c.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    id
}

/// The new times that wait for the owner.
async fn new_times(c: &Call) -> Vec<Appointment> {
    c.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status == PENDING && !a.change_from.is_empty()).collect()
}

/// Nobody looked between the line and the phone's return, or the phone is there and its
/// calendar gives no answer: too close to the time it is not done by itself. Of a new
/// time, also when it is the old one that is about to start.
#[tokio::test]
async fn one_too_close_is_the_owners_though_the_phone_is_back() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let start = parse_local(&old).unwrap();
    for (what, answers) in [("cancel", true), ("cancel", false), ("move", true)] {
        let c = Call::again(&old, Lang::ZhTw).await;
        agrees_to(&c, what, &old, &new, true).await;
        c.over().await;
        if what == "move" {
            c.w.tasks_of(&c.s, CALLER).await;
        }
        let _phone = plugged_in(&c).await;
        let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
        rt.appointment_caller_changes = true;
        let o = c.w.owner(&rt, &calls);
        let before = told(&c).await;
        if !answers {
            c.w.fail("status", "provider_error");
            o.finish_left(&Client::new(), start - chrono::Duration::hours(20)).await;
            assert_eq!((c.prior().await.1.left_to_do.what.as_str(), told(&c).await - before), ("cancel", 0), "still to be done");
        }
        for _ in 0..2 {
            o.finish_left(&Client::new(), start - chrono::Duration::minutes(30)).await;
        }
        assert_eq!((c.w.events(), told(&c).await - before), (vec![old.clone()], 1), "{what} answers={answers}");
        assert!(c.w.store.list(0).await.iter().all(|t| t.appointment.as_ref().unwrap().left_to_do.is_empty()), "{what} answers={answers}");
        let a = c.prior().await.1;
        assert_eq!((a.cancel_asked, a.cancel_why.as_str()), if what == "cancel" { (true, "waited") } else { (false, "") }, "{what} answers={answers}");
        assert!(c.w.texts().is_empty(), "{what}: the caller is not told that it is done");
    }
}

/// The phone is back at night and it is too close by then: not done while the owner is
/// let sleep either, and theirs in the morning.
#[tokio::test]
async fn one_too_close_at_night_waits_for_morning_with_the_phone_back() {
    let at = next(Weekday::Wed, 10);
    let c = Call::again(&at, Lang::ZhTw).await;
    agrees_to(&c, "cancel", &at, "", true).await;
    c.over().await;
    let _phone = plugged_in(&c).await;
    let start = at_hour(8) + chrono::Duration::minutes(30);
    patched(&c, |a| {
        (a.start, a.end) = (stamp(start), stamp(start + chrono::Duration::hours(1)));
        a.left_to_do.hung_at = stamp(at_hour(12) - chrono::Duration::days(1));
    })
    .await;
    let (mut rt, calls) = (c.w.texting("direct").await, c.w.calls());
    rt.appointment_caller_changes = true;
    let o = c.w.owner(&rt, &calls);
    let before = told(&c).await;
    let asked = c.w.cal.lock().unwrap().seen.len();
    o.finish_left(&Client::new(), at_hour(7)).await;
    assert_eq!((c.prior().await.1.left_to_do.what.as_str(), told(&c).await - before), ("cancel", 0), "night waits");
    assert_eq!(c.w.cal.lock().unwrap().seen.len(), asked, "nothing is tried");
    o.finish_left(&Client::new(), at_hour(8)).await;
    let a = c.prior().await.1;
    assert!(a.cancel_asked && a.cancel_why == "waited" && a.left_to_do.is_empty(), "{a:?}");
    assert_eq!((c.w.events().len(), told(&c).await - before), (1, 1));
}

/// The new time a restart leaves to the owner is one nobody has been told anything of:
/// only what it is about and who asked comes from the appointment it changes.
#[tokio::test]
async fn a_new_time_after_a_restart_has_no_history_of_the_old_one() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let c = Call::again(&old, Lang::ZhTw).await;
    agrees_to(&c, "move", &old, &new, false).await;
    c.hung_up().await;
    patched(&c, |a| {
        a.left_to_do.judged_by = "the run before".into();
        a.details = vec![Detail { key: "people".into(), label: String::new(), value: "2".into() }];
        a.call_lang = "ja".into();
        a.replaced = vec![Earlier::of(a)];
        (a.reply, a.sms, a.sms_no, a.sms_key) = ("sms".into(), "sent".into(), 3, "key".into());
        (a.sms_tries, a.sms_next_at, a.sent_at) = (2, 5, vec![unix_now()]);
        (a.call, a.call_since) = ("dialing".into(), 7);
        (a.resent_sms, a.resent_call, a.resent_at) = (1, 1, 9);
        a.notice = Some(Notice { kind: "accepted".into(), way: "sms".into(), result: "sent".into(), other: String::new() });
        a.tg_card = Some(TgCard { chat_id: "1".into(), message_id: 2 });
        (a.auto_error, a.write_error, a.unsure_event) = ("offline".into(), "offline".into(), "dev:77".into());
        (a.reminded_for, a.reminder) = (a.start.clone(), "sent".into());
        (a.unheard, a.told_done, a.hung_up, a.owner_changed, a.held_busy) = (true, true, true, true, true);
        a.beside = vec![a.start.clone()];
    })
    .await;
    let (rt, calls) = (usual("direct"), c.w.calls());
    c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
    let made = new_times(&c).await;
    assert_eq!(made.len(), 1, "{made:?}");
    let (neu, was) = (&made[0], c.prior().await.1);
    let want = Appointment {
        start: new.clone(),
        end: new.replace("T11", "T12"),
        status: PENDING.into(),
        replaces: was.tag.clone(),
        change_from: old.clone(),
        title: was.title.clone(),
        caller_name: was.caller_name.clone(),
        details: was.details.clone(),
        mode: was.mode.clone(),
        sim_country: was.sim_country.clone(),
        sim_sub_id: was.sim_sub_id,
        call_lang: "ja".into(),
        // Its own.
        tag: neu.tag.clone(),
        zone: neu.zone.clone(),
        utc_offset: neu.utc_offset,
        ..Default::default()
    };
    assert_eq!(*neu, want);
    assert!(neu.tag != was.tag && neu.caller_name == "Alex" && was.sms == "sent" && was.start == old, "{was:?}");
}

/// The new time has passed by the time the program is there again: none is made of it,
/// and the appointment stays, with a word of what they wanted.
#[tokio::test]
async fn a_new_time_that_has_passed_is_not_put_to_the_owner() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let c = Call::again(&old, Lang::ZhTw).await;
    agrees_to(&c, "move", &old, &new, false).await;
    c.hung_up().await;
    patched(&c, |a| {
        a.left_to_do.judged_by = "the run before".into();
        (a.left_to_do.to_start, a.left_to_do.to_end) = (stamp(at_hour(11)), stamp(at_hour(12)));
    })
    .await;
    let (rt, calls) = (usual("direct"), c.w.calls());
    let before = told(&c).await;
    c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
    let a = c.prior().await.1;
    assert!(new_times(&c).await.is_empty() && a.left_to_do.is_empty(), "{a:?}");
    assert_eq!((a.start.as_str(), a.status.as_str(), c.w.events(), told(&c).await - before), (old.as_str(), BOOKED, vec![old.clone()], 0));
    assert!(a.caller_notes.iter().any(|n| n.contains("沒有")), "{:?}", a.caller_notes);
}

/// Started anew at night: what the last run left is the owner's in the morning, or at
/// once and without a sound where it starts before that.
#[tokio::test]
async fn what_a_restart_leaves_to_the_owner_does_not_ring_at_night() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for what in ["cancel", "move"] {
        for early in [false, true] {
            let c = Call::again(&old, Lang::ZhTw).await;
            agrees_to(&c, what, &old, &new, false).await;
            c.hung_up().await;
            patched(&c, |a| {
                a.left_to_do.judged_by = "the run before".into();
                let soon = (stamp(at_hour(7)), stamp(at_hour(8)));
                match what {
                    _ if !early => {}
                    "cancel" => (a.start, a.end) = soon,
                    _ => (a.left_to_do.to_start, a.left_to_do.to_end) = soon,
                }
            })
            .await;
            let (rt, calls) = (usual("direct"), c.w.calls());
            let o = c.w.owner(&rt, &calls);
            let before = told(&c).await;
            let handed = || async { c.prior().await.1.left_to_do.is_empty() && if what == "cancel" { c.prior().await.1.cancel_asked } else { new_times(&c).await.len() == 1 } };
            o.finish_left(&Client::new(), at_hour(2)).await;
            assert_eq!((handed().await, told(&c).await - before), (early, 0), "{what} early={early}: at night");
            o.finish_left(&Client::new(), at_hour(12)).await;
            assert_eq!((handed().await, told(&c).await - before), (true, usize::from(!early)), "{what} early={early}: by day");
        }
    }
}

/// Cancelled or started meanwhile, keeping it says so, as cancelling it does.
#[tokio::test]
async fn keeping_one_that_is_off_or_has_started_says_so() {
    let at = next(Weekday::Mon, 10);
    let (rt, off) = (usual("direct"), Call::again(&at, Lang::ZhTw).await);
    let calls = off.w.calls();
    let o = off.w.owner(&rt, &calls);
    let id = patched(&off, |a| a.cancel_asked = true).await;
    assert!(o.cancel(&id, "owner", Some(Reply::None)).await.unwrap().is_ok());
    assert!(o.keep(&id, Some(Reply::None)).await.unwrap().unwrap_err() == Refusal::AlreadyDecided);
    assert!(o.cancel(&id, "owner", Some(Reply::None)).await.unwrap().unwrap_err() == Refusal::AlreadyDecided);

    let begun = Call::again(&at, Lang::ZhTw).await;
    let calls = begun.w.calls();
    let o = begun.w.owner(&rt, &calls);
    let id = patched(&begun, |a| {
        a.cancel_asked = true;
        (a.start, a.end) = (on(-1, 10), on(-1, 11));
    })
    .await;
    assert!(o.keep(&id, Some(Reply::None)).await.unwrap().unwrap_err() == Refusal::Past);
    assert!(o.cancel(&id, "owner", Some(Reply::None)).await.unwrap().unwrap_err() == Refusal::Past);
    assert!(begun.prior().await.1.cancel_asked, "nothing is changed");
}

/// A call that is let go takes its own unjudged change with it and no other call's: the
/// owner reads what was asked for, and a restart makes nothing of it.
#[tokio::test]
async fn an_unjudged_change_goes_with_its_own_call_only() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for what in ["cancel", "move"] {
        let c = Call::again(&old, Lang::ZhTw).await;
        c.s.book.of_call("this-call");
        agrees_to(&c, what, &old, &new, false).await;
        c.hung_up().await;
        assert_eq!(c.prior().await.1.left_to_do.call_id, "this-call", "{what}");
        patched(&c, |a| a.left_to_do.judged_by = "the run before".into()).await;
        let (rt, calls) = (usual("direct"), c.w.calls());
        let o = c.w.owner(&rt, &calls);
        assert!(o.drop_unjudged("another-call").await.is_empty() && o.drop_unjudged("").await.is_empty());
        assert_eq!(c.prior().await.1.left_to_do.what, what);
        let todo = o.drop_unjudged("this-call").await;
        let a = c.prior().await.1;
        assert!(todo.len() == 1 && todo[0].contains(&a.caller_notes[0]), "{what}: {todo:?} {:?}", a.caller_notes);
        assert!(a.left_to_do.is_empty() && a.cancel_asked == (what == "cancel"), "{what}: {a:?}");
        let before = told(&c).await;
        o.finish_left(&Client::new(), at_hour(12)).await;
        assert_eq!((new_times(&c).await.len(), told(&c).await - before, c.w.events()), (0, 0, vec![old.clone()]), "{what}");
    }
}

/// Taken off, or given another time, only once they had hung up, and the program is
/// stopped right after that: the start finds it that way, not as it was at the hang-up.
#[tokio::test]
async fn a_stop_right_after_what_was_left_is_done_brings_nothing_back() {
    let (at, to) = (next(Weekday::Mon, 10), next(Weekday::Tue, 13));
    for moved in [false, true] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::ZhTw).await;
        c.caller("我想約時間。");
        c.books(&at).await;
        c.ai("訂好了。還有別的事嗎？");
        if moved {
            c.caller("我想把剛剛那個改時間。");
            check(&c.s, json!({ "start": to })).await;
            c.ai(&format!("要改到{}嗎？", say(&to, Lang::ZhTw)));
            c.caller("好，掰掰。");
        } else {
            c.caller("剛剛約的那個我要取消。");
            c.ai(&format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
            c.caller("對，取消。");
        }
        let calls = c.w.calls();
        let mut call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        call.set_appointments(c.s.book.clone());
        let record = calls.finalize(call, "ended").await;
        let mut early = EarlyTasks::default();
        early.keep(&c.w.store, &calls, &record, c.s.book.outcome().as_ref()).await;
        assert_eq!((c.w.store.list(0).await.len(), c.w.events()), (1, vec![at.clone()]), "moved={moved}");
        let said = c.text.lock().unwrap().clone();
        early.finish_agreed(&c.w.store, &calls, &record, &c.s.book, said).await;
        let want = if moved { vec![to.clone()] } else { vec![] };
        assert_eq!(c.w.events(), want, "moved={moved}");

        let (store, calls) = (TaskStore::new(c.w.store.root().to_path_buf()), c.w.calls());
        let tasks: Vec<String> = store.list(0).await.into_iter().filter_map(|t| t.appointment).map(|a| a.start).collect();
        let mut found = Vec::new();
        for (call, left, _) in calls.after_calls().await {
            let stands = as_tasked(&store, &call.id, &left.appointment, left.tasks.is_some()).await;
            found.extend(stands.iter().flat_map(|a| a.each()).map(|a| a.start));
        }
        assert_eq!((tasks, found), (want.clone(), want), "moved={moved}: (tasks, what the start reads)");
    }
}

// ---- The owner's deadline for cancelling or changing ----

/// Minutes from now until `at`: a deadline one minute longer makes a call of now
/// too late, one a minute shorter in time.
fn minutes_to(at: &str) -> u32 {
    u32::try_from((parse_local(at).unwrap() - chrono::Local::now().naive_local()).num_minutes()).unwrap()
}

/// Two over: the call may have begun in the minute before this one.
fn deadline(at: &str, late: bool) -> u32 {
    if late { minutes_to(at) + 2 } else { minutes_to(at) - 1 }
}

fn with_deadline(accept: &str, minutes: u32) -> RuntimeSettings {
    let mut rt = usual(accept);
    rt.appointment_cancel_notice_minutes = minutes;
    rt
}

/// Someone whose appointment is at `at` rings, with a deadline of `minutes`. They made it
/// a day ago: one just made is not held to the deadline.
async fn rings(at: &str, accept: &str, minutes: u32) -> Call {
    let w = world("rw").await;
    let had = w.had("direct", at, "Alex").await;
    w.store.made_ago(&had.id, 24 * 60).await;
    Call::new(w, &with_deadline(accept, minutes), Lang::ZhTw).await
}

fn change_notices(c: &Call) -> usize {
    CHANGE_NOTICES.lock().unwrap().iter().filter(|(tag, _, _)| *tag == c.s.tag).count()
}

/// The caller says they want it off, the AI asks, they say yes and are gone.
fn says_off_and_leaves(c: &Call, at: &str) {
    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(at, Lang::ZhTw)), "對，取消，掰掰"]);
}

/// What the owner was told on the call of `c`: title and text.
fn notices_of(c: &Call) -> Vec<(String, String)> {
    CHANGE_NOTICES.lock().unwrap().iter().filter(|(tag, _, _)| *tag == c.s.tag).map(|(_, title, body)| (title.clone(), body.clone())).collect()
}

/// The last thing the owner was told on the call of `c` is that the caller leaves it as it is.
fn told_it_stays(c: &Call) -> bool {
    notices_of(c).last().is_some_and(|(title, body)| title == "已保留預約" && body.contains("Alex") && body.ends_with("對方又說照舊。"))
}

/// The answer `v` says how long before it had to be, and has the AI promise no answer.
fn past_without_a_promise(c: &Call, v: &Value) {
    let tell = v["tell_caller"].as_str().unwrap();
    let said = super::super::check_back_said(&c.s.active(), c.s.reply);
    assert!(tell.contains("past the deadline") && tell.contains("Promise no answer") && tell.contains("not decided on this call") && !tell.contains("the owner"), "{tell}");
    assert!(!said.is_empty() && !tell.contains(&said) && !tell.contains('{'), "{tell}");
}

fn marked(a: &Appointment) -> (bool, &str) {
    (a.cancel_asked, a.cancel_why.as_str())
}

/// The settings of a later action for `c`: texts on, callers may change theirs.
async fn later_rt(c: &Call, minutes: u32) -> RuntimeSettings {
    let mut rt = c.w.texting("direct").await;
    rt.appointment_caller_changes = true;
    rt.appointment_cancel_notice_minutes = minutes;
    rt
}

async fn reconnect(c: &Call) -> FakePhone {
    let cal = c.w.cal.clone();
    FakePhone::connect(&c.w.reg, PHONE, Some("rw"), move |req| cal.lock().unwrap().answer(req)).await
}

#[test]
fn caller_timing_at_the_deadline_is_still_in_time_and_the_length_is_said() {
    let start = parse_local("2030-03-09T10:00").unwrap();
    let at = |minutes: i64| super::super::caller_timing(1440, start, start - chrono::Duration::minutes(minutes), None);
    assert_eq!((at(1441), at(1440), at(1439)), (super::super::Timing::Do, super::super::Timing::Do, super::super::Timing::LateNotice));
    // A clock that jumps makes no panic of a start before the call.
    assert_eq!(at(-90), super::super::Timing::LateNotice);
    // Daylight saving is not special-cased. A gap or a fold must not panic.
    let gap = chrono::NaiveDate::from_ymd_opt(2030, 3, 10).unwrap().and_hms_opt(2, 30, 0).unwrap();
    let fold = chrono::NaiveDate::from_ymd_opt(2030, 11, 3).unwrap().and_hms_opt(1, 30, 0).unwrap();
    for start in [gap, fold] {
        let _ = super::super::caller_timing(60, start, start - chrono::Duration::hours(25), Some((start + chrono::Duration::hours(1), start - chrono::Duration::minutes(30))));
    }
    assert_eq!(super::super::notice_length(1440), "1 day");
    assert_eq!(super::super::notice_length(2880), "2 days");
    assert_eq!(super::super::notice_length(180), "3 hours");
    assert_eq!(super::super::notice_length(90), "90 minutes");
}

/// Path 1: on the call it is told to the owner before the AI asks whether to cancel.
#[tokio::test]
async fn deadline_1_on_the_call() {
    let at = next(Weekday::Mon, 10);
    for late in [true, false] {
        let c = rings(&at, "direct", deadline(&at, late)).await;
        c.caller("我想取消預約。");
        let v = changes::manage(&c.s, "cancel", json!({})).await;
        let a = c.prior().await.1;
        if late {
            assert_eq!(v["status"], "owner_decides", "{v}");
            past_without_a_promise(&c, &v);
            assert_eq!(marked(&a), (true, "late"));
            assert_eq!(change_notices(&c), 1, "told at once");
            changes::manage(&c.s, "cancel", json!({ "confirmed_by_caller": true })).await;
            assert_eq!(change_notices(&c), 1, "and once");
        } else {
            assert_eq!(v["status"], "confirm_first", "{v}");
            assert_eq!((marked(&a), change_notices(&c)), ((false, ""), 0));
        }
        assert_eq!(c.w.events(), vec![at.clone()]);
    }
}

/// Path 1: left alone after all, on that call: said to the model, or only said. The owner,
/// told of the wish, is told of that too, once.
#[tokio::test]
async fn deadline_1_kept_after_all_on_the_call() {
    let at = next(Weekday::Mon, 10);
    for tool in [true, false] {
        let c = rings(&at, "direct", deadline(&at, true)).await;
        c.caller("我想取消預約。");
        changes::manage(&c.s, "cancel", json!({})).await;
        assert!(change_notices(&c) == 1 && !told_it_stays(&c));
        c.ai("這要由主人決定。");
        c.caller("那算了，不要取消。");
        if tool {
            changes::manage(&c.s, "keep", json!({})).await;
            assert_eq!(marked(&c.prior().await.1), (false, ""));
        }
        c.over().await;
        assert_eq!(marked(&c.prior().await.1), (false, ""), "tool={tool}");
        assert!(change_notices(&c) == 2 && told_it_stays(&c), "tool={tool}: {:?}", notices_of(&c));
    }
}

/// Wanted off too late on one call, left as it is on the next: nothing is left for the owner
/// to cancel by mistake, and they are told once. Another time they only ask about leaves the
/// wish; one they say yes to takes its place, and says so itself.
#[tokio::test]
async fn deadline_wish_of_an_earlier_call_is_taken_back() {
    let (at, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for unread in [false, true] {
        let c = rings(&at, "direct", deadline(&at, true)).await;
        says_off_and_leaves(&c, &at);
        c.over().await;
        patched(&c, |a| a.tell_by_day = unread).await;
        let a = c.prior().await.1;
        assert!(marked(&a) == (true, "late") && !a.caller_notes.is_empty(), "{a:?}");
        let again = Call::new(c.w, &with_deadline("direct", deadline(&at, true)), Lang::ZhTw).await;
        again.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw))]);
        changes::manage(&again.s, "reschedule", json!({ "new_start": new })).await;
        assert_eq!(marked(&again.prior().await.1), (true, "late"), "no yes yet");
        again.caller("不用了，照原本的就好。");
        for _ in 0..2 {
            changes::manage(&again.s, "keep", json!({})).await;
            let a = again.prior().await.1;
            assert!(marked(&a) == (false, "") && !a.tell_by_day && a.caller_notes.is_empty(), "{a:?}");
            // Never told that they wanted it off: nothing to take back.
            assert_eq!((change_notices(&again), told_it_stays(&again)), (usize::from(!unread), !unread), "{:?}", notices_of(&again));
        }
        assert_eq!(again.w.events(), vec![at.clone()]);
    }
    let c = rings(&at, "direct", deadline(&at, true)).await;
    says_off_and_leaves(&c, &at);
    c.over().await;
    let again = Call::new(c.w, &with_deadline("direct", deadline(&at, true)), Lang::ZhTw).await;
    again.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw)), "好，沒問題。"]);
    changes::manage(&again.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
    assert_eq!((marked(&again.prior().await.1), change_notices(&again)), ((false, ""), 0));
}

/// Path 2: said yes and gone before the model did anything.
#[tokio::test]
async fn deadline_2_after_hanging_up() {
    let at = next(Weekday::Mon, 10);
    for late in [true, false] {
        let c = rings(&at, "direct", deadline(&at, late)).await;
        says_off_and_leaves(&c, &at);
        c.over().await;
        let a = c.prior().await.1;
        if late {
            assert_eq!((marked(&a), c.w.events(), change_notices(&c)), ((true, "late"), vec![at.clone()], 1), "{a:?}");
        } else {
            assert_eq!((c.w.events(), a.cancel_why.as_str()), (vec![], ""), "{a:?}");
        }
    }
}

/// Path 3: only the summary shows that they wanted it off.
#[tokio::test]
async fn deadline_3_by_the_summary() {
    let at = next(Weekday::Mon, 10);
    for late in [true, false] {
        let c = rings(&at, "direct", deadline(&at, late)).await;
        let wish = crate::summary::BookingWish { wants: "unclear".into(), cancels: at.clone(), ..Default::default() };
        let check = crate::summary::BookingCheck { ended: chrono::Local::now().naive_local(), cancel: vec![at.clone()], ..Default::default() };
        assert!(c.s.book.settle_wish(&wish, &check).await, "something changed, to be saved");
        let a = c.prior().await.1;
        if late {
            assert_eq!((marked(&a), c.w.events()), ((true, "late"), vec![at.clone()]), "{a:?}");
        } else {
            assert_eq!(c.w.events(), Vec::<String>::new());
        }
    }
}

/// Path 4: a summary that comes hours later counts the deadline from the call. Asked in time
/// and too close by now, it is the owner's; with no deadline it is done all the same.
#[tokio::test]
async fn deadline_4_by_a_late_summary() {
    let at = next(Weekday::Mon, 10);
    for (late, close, limit) in [(true, false, true), (false, false, true), (false, true, true), (false, true, false)] {
        let c = rings(&at, "direct", 0).await;
        let (id, mut a) = c.prior().await;
        a.cancel_asked = true;
        if close {
            let soon = chrono::Local::now().naive_local() + chrono::Duration::hours(1);
            (a.start, a.end) = (stamp(soon), stamp(soon + chrono::Duration::hours(1)));
            c.w.cal.lock().unwrap().owner_moves(&a.start, &a.end);
        }
        let at = a.start.clone();
        c.w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
        // The call was three hours ago.
        let calls = c.w.calls();
        let record = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        let mut call = calls.finalize(record, "ended").await;
        let then = chrono::Utc::now() - chrono::Duration::hours(3);
        call.started_at = then.to_rfc3339();
        call.ended_at = Some(then.to_rfc3339());
        let notice = if close { 60 * u32::from(limit) } else { u32::try_from((parse_local(&at).unwrap() - (chrono::Local::now().naive_local() - chrono::Duration::hours(3))).num_minutes()).unwrap() };
        let notice = if close { notice } else if late { notice + 1 } else { notice - 1 };
        let rt = later_rt(&c, notice).await;
        let wish = crate::summary::BookingWish { wants: "unclear".into(), cancels: at.clone(), ..Default::default() };
        let check = crate::summary::BookingCheck { ended: chrono::Local::now().naive_local(), cancel: vec![at.clone()], ..Default::default() };
        let link = CalendarLink { phone: c.w.reg.calendar_capability(PHONE).await, port: c.w.reg.clone(), store: c.w.store.clone(), calls: c.w.calls(), http: Client::new() };
        c.w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", &wish, &check).await;
        let a = c.prior().await.1;
        match (late, close && limit) {
            (true, _) => assert_eq!(marked(&a), (true, "late"), "{a:?}"),
            (_, true) => assert_eq!((marked(&a), a.caller_notes.as_slice()), ((true, "waited"), &["對方在期限前就說了，等你決定。".to_string()][..]), "{a:?}"),
            _ => assert_eq!((a.status.as_str(), a.cancel_why.as_str(), c.w.events()), (DECLINED, "", vec![]), "asked in time: done all the same {a:?}"),
        }
    }
}

/// What a summary read at night leaves to the owner is kept at once and told in the morning,
/// once; not at all where it starts before that, or is not wanted any more by then.
#[tokio::test]
async fn deadline_late_summary_does_not_ring_at_night() {
    let at = next(Weekday::Mon, 10);
    let note = "對方在期限前就說了，等你決定。";
    for (why, note) in [("late", ""), ("waited", note)] {
        for (how, by_day) in [("open", 1), ("early", 0), ("kept", 0), ("seen", 1)] {
            let c = rings(&at, "direct", 60).await;
            let id = patched(&c, |a| {
                if how == "early" {
                    (a.start, a.end) = (stamp(at_hour(7)), stamp(at_hour(8)));
                }
            })
            .await;
            let (rt, calls) = (later_rt(&c, 60).await, c.w.calls());
            let (o, http, before) = (c.w.owner(&rt, &calls), Client::new(), told(&c).await);
            let name = format!("{why} {how}");
            let asked = if how == "seen" { 12 } else { 2 };
            o.leave_wish(&http, &id, why, note, at_hour(asked)).await;
            let a = c.prior().await.1;
            assert_eq!((marked(&a), told(&c).await - before), ((true, why), usize::from(how == "seen")), "{name}: {a:?}");
            assert_eq!(a.tell_by_day, matches!(how, "open" | "kept"), "{name}");
            if how == "kept" {
                patched(&c, |a| (a.cancel_asked, a.cancel_why) = (false, String::new())).await;
            }
            o.finish_left(&http, at_hour(3)).await;
            assert_eq!(told(&c).await - before, usize::from(how == "seen"), "{name}: still night");
            for hour in [8, 9, 12] {
                o.finish_left(&http, at_hour(hour)).await;
                assert_eq!(told(&c).await - before, by_day, "{name}: at {hour}");
            }
            assert!(!c.prior().await.1.tell_by_day, "{name}");
        }
    }
}

/// A new time asked for too late, and the program started anew before the call was read: it
/// still says why it waits. A record of an older version has no word of that.
#[tokio::test]
async fn deadline_move_after_a_restart_says_so() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for (late, older) in [(true, false), (false, false), (true, true)] {
        let c = rings(&old, "direct", deadline(&old, late)).await;
        agrees_to(&c, "move", &old, &new, false).await;
        c.hung_up().await;
        let (id, a) = c.prior().await;
        assert_eq!((a.left_to_do.what.as_str(), a.left_to_do.late), ("move", late), "{a:?}");
        let mut kept = json!(a);
        kept["left_to_do"]["judged_by"] = json!("the run before");
        if older {
            kept["left_to_do"].as_object_mut().unwrap().remove("late").unwrap();
        }
        c.w.store.patch(&id, TaskPatch { appointment: Some(serde_json::from_value(kept).unwrap()), ..Default::default() }).await.unwrap();
        let (rt, calls) = (later_rt(&c, 0).await, c.w.calls());
        c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
        let waits = new_times(&c).await;
        assert_eq!((waits.len(), waits[0].auto_error == "late_notice"), (1, late && !older), "{waits:?}");
    }
}

/// Path 5: agreed in time and the phone away. Done when it is back, whatever the
/// deadline says by then; not this close to it. Too late: nothing is left to do.
#[tokio::test]
async fn deadline_5_phone_away() {
    let at = next(Weekday::Mon, 10);
    let noon = at_hour(12);
    for late in [true, false] {
        let c = rings(&at, "direct", deadline(&at, late)).await;
        c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))]);
        c.w.unplug().await;
        c.caller("對，取消，掰掰");
        c.over().await;
        let a = c.prior().await.1;
        assert_eq!((a.left_to_do.is_empty(), a.cancel_why.as_str()), (late, if late { "late" } else { "" }), "{a:?}");
        let (rt, calls) = (later_rt(&c, 43_200).await, c.w.calls());
        let _phone = reconnect(&c).await;
        c.w.owner(&rt, &calls).finish_left(&Client::new(), noon).await;
        assert_eq!(c.w.events().is_empty(), !late, "{:?}", c.w.events());
    }
    for minutes in [0, 60] {
        let c = rings(&at, "direct", minutes).await;
        c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw))]);
        c.w.unplug().await;
        c.caller("對，取消，掰掰");
        c.over().await;
        let (rt, calls) = (later_rt(&c, minutes).await, c.w.calls());
        let o = c.w.owner(&rt, &calls);
        let _phone = reconnect(&c).await;
        let near = parse_local(&at).unwrap() - chrono::Duration::hours(1);
        o.finish_left(&Client::new(), near).await;
        let a = c.prior().await.1;
        let note = if minutes == 0 { "手機離線太久，等你決定。" } else { "對方在期限前就說了，等你決定。" };
        assert_eq!((marked(&a), c.w.events()), ((true, "waited"), vec![at.clone()]), "{a:?}");
        assert!(a.caller_notes.iter().any(|n| n == note), "{a:?}");
        assert!(o.keep(&c.prior().await.0, Some(Reply::Sms)).await.unwrap().is_ok());
        assert!(c.prior().await.1.caller_notes.is_empty());
    }
}

/// Path 6: restarted before the call was judged. Nothing is cancelled by itself,
/// and why it waits is kept.
#[tokio::test]
async fn deadline_6_restart() {
    let at = next(Weekday::Mon, 10);
    for late in [true, false] {
        let c = rings(&at, "direct", deadline(&at, late)).await;
        says_off_and_leaves(&c, &at);
        c.hung_up().await;
        let (id, a) = c.prior().await;
        if !late {
            let mut kept = json!(a);
            kept["left_to_do"]["judged_by"] = json!("the run before");
            c.w.store.patch(&id, TaskPatch { appointment: Some(serde_json::from_value(kept).unwrap()), ..Default::default() }).await.unwrap();
        }
        let (rt, calls) = (later_rt(&c, 0).await, c.w.calls());
        c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
        let a = c.prior().await.1;
        assert_eq!((marked(&a), c.w.events()), ((true, if late { "late" } else { "waited" }), vec![at.clone()]), "{a:?}");
    }
}

/// The new time asked for, as its task keeps it.
async fn new_time(c: &Call, at: &str) -> Appointment {
    c.w.tasks_of(&c.s, CALLER).await;
    c.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).find(|a| a.start == at).unwrap_or_else(|| panic!("no new time at {at}"))
}

/// Paths 7 and 11: a change on the call, whichever function the model takes, in
/// either way of taking bookings.
#[tokio::test]
async fn deadline_7_and_11_moved_on_the_call() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for (accept, late, wrong_tool) in [("direct", true, false), ("hold", true, false), ("direct", false, false), ("direct", true, true), ("direct", false, true)] {
        let c = rings(&old, accept, deadline(&old, late)).await;
        c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw)), "好，沒問題。"]);
        let v = if wrong_tool {
            propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": true })).await
        } else {
            changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await
        };
        if late {
            assert_eq!((v["status"].as_str(), c.w.events()), (Some("pending_owner_confirmation"), vec![old.clone()]), "{accept} {v}");
            past_without_a_promise(&c, &v);
            assert_eq!(new_time(&c, &new).await.auto_error, "late_notice", "{accept}");
            let lines = super::super::not_kept_line(&new_time(&c, &new).await);
            assert_eq!(lines.as_deref(), Some("已過取消期限，等你決定。"));
        } else {
            assert_eq!((v["status"].as_str(), c.w.events()), (Some("moved"), vec![new.clone()]), "{accept} {v}");
        }
    }
}

/// Paths 8, 9: yes and gone, with and without the phone.
#[tokio::test]
async fn deadline_8_and_9_moved_after_hanging_up() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for (late, away) in [(true, false), (false, false), (true, true)] {
        let c = rings(&old, "direct", deadline(&old, late)).await;
        c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw))]);
        changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await;
        if away {
            c.w.unplug().await;
        }
        c.caller("好，沒問題，掰掰");
        c.over().await;
        if !late {
            assert_eq!(c.w.events(), vec![new.clone()]);
            continue;
        }
        assert_eq!(c.w.events(), vec![old.clone()], "away={away}");
        let waits = new_time(&c, &new).await;
        assert_eq!((waits.auto_error.as_str(), waits.left_to_do.is_empty()), ("late_notice", true), "{waits:?}");
        if away {
            let (rt, calls) = (later_rt(&c, 0).await, c.w.calls());
            let _phone = reconnect(&c).await;
            c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
            assert_eq!(c.w.events(), vec![old.clone()], "not moved once the phone is back");
        }
    }
}

/// Path 10: a change only the summary shows waits, and says why.
#[tokio::test]
async fn deadline_10_moved_by_the_summary() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for late in [true, false] {
        let c = rings(&old, "direct", deadline(&old, late)).await;
        let wish = crate::summary::BookingWish { wants: "yes".into(), start: new.clone(), weekday: parse_local(&new).unwrap().weekday().to_string(), moves: old.clone(), ..Default::default() };
        let check = crate::summary::BookingCheck { ended: chrono::Local::now().naive_local(), change: vec![old.clone()], ..Default::default() };
        assert!(c.s.book.settle_wish(&wish, &check).await);
        assert_eq!(c.w.events(), vec![old.clone()], "never moved by it");
        assert_eq!(new_time(&c, &new).await.auto_error == "late_notice", late);
    }
}

/// Path 12: a new time that waits can still be dropped; it is not the booking.
#[tokio::test]
async fn deadline_12_a_waiting_change_is_still_dropped() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for late in [true, false] {
        let c = rings(&old, "hold", 0).await;
        c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw)), "好，沒問題。"]);
        changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
        new_time(&c, &new).await;
        c.s.book.close();
        let again = Call::new(c.w, &with_deadline("hold", deadline(&old, late)), Lang::ZhTw).await;
        again.caller("剛剛要改的不用了，照原本的就好。");
        changes::manage(&again.s, "keep", json!({})).await;
        let waits = again.w.store.list(0).await.into_iter().filter(|t| t.appointment.as_ref().is_some_and(|a| a.start == new && a.status == PENDING)).count();
        assert_eq!((waits, again.w.events()), (0, vec![old.clone()]), "late={late}");
    }
}

/// Path 13: one set on this call is taken off again, however close it is.
#[tokio::test]
async fn deadline_13_set_and_dropped_on_one_call() {
    let at = next(Weekday::Mon, 10);
    for away in [false, true] {
        let c = Call::new(world("rw").await, &with_deadline("direct", 43_200), Lang::ZhTw).await;
        // No booking yet when the call began, so manage is not declared. The same
        // words as with no deadline take it off after the hang-up.
        c.caller("...");
        c.books(&at).await;
        assert_eq!(c.w.events(), vec![at.clone()], "away={away}");
        c.ai("...");
        if away {
            c.w.unplug().await;
            c.caller("對，取消，掰掰");
        } else {
            c.caller("不好意思，幫我取消剛剛那個預約。");
            c.ai("...");
            c.caller("好，謝謝。");
        }
        c.over().await;
        if away {
            c.w.tasks_of(&c.s, CALLER).await;
            let (rt, calls) = (later_rt(&c, 43_200).await, c.w.calls());
            let _phone = reconnect(&c).await;
            c.w.owner(&rt, &calls).finish_left(&Client::new(), at_hour(12)).await;
        }
        assert_eq!(c.w.events(), Vec::<String>::new(), "away={away}");
    }
}

/// Path 14: a time nobody confirmed is let go.
#[tokio::test]
async fn deadline_14_an_unconfirmed_time_is_let_go() {
    let at = next(Weekday::Mon, 10);
    let w = world("rw").await;
    let t = w.had("hold", &at, "Alex").await;
    let (rt, calls) = (with_deadline("direct", 43_200), w.calls());
    assert!(w.owner(&rt, &calls).let_go_tentative(&Client::new(), &t.id, true).await);
    assert_eq!(w.appt(&t.id).await.status, DECLINED);
}

/// Path 15: too late, nothing is sent to the phone, so no late answer can move it.
#[tokio::test]
async fn deadline_15_nothing_is_written_to_the_calendar() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    let c = rings(&old, "direct", deadline(&old, true)).await;
    let before = c.w.cal.lock().unwrap().asked("move");
    c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw)), "好，沒問題。"]);
    changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
    c.over().await;
    // The guard must not outlive this: events locks the same calendar.
    let moved = c.w.cal.lock().unwrap().asked("move") - before;
    assert_eq!((moved, c.w.events()), (0, vec![old.clone()]));
}

/// Made nine minutes before they ring again, it can be taken off and moved; eleven minutes
/// before, the deadline holds it. Accepted by the owner meanwhile, it is as just made.
#[tokio::test]
async fn deadline_not_for_one_just_made() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for made in ["direct", "hold", "accepted"] {
        for (minutes, late) in [(9, false), (11, true)] {
            for what in ["cancel", "move"] {
                let name = format!("{made} {minutes} {what}");
                let w = world("rw").await;
                let had = w.had(if made == "direct" { "direct" } else { "hold" }, &old, "Alex").await;
                if made == "accepted" {
                    let (rt, calls) = (usual("hold"), w.calls());
                    w.owner(&rt, &calls).decide(&had.id, true, Some(Reply::None), None).await.unwrap();
                }
                w.store.made_ago(&had.id, minutes).await;
                let c = Call::new(w, &with_deadline("direct", deadline(&old, true)), Lang::ZhTw).await;
                if what == "cancel" {
                    c.goes(&["我想取消預約。", &format!("要取消{}的預約嗎？", say(&old, Lang::ZhTw)), "對，取消。"]);
                    let v = changes::manage(&c.s, "cancel", json!({ "confirmed_by_caller": true })).await;
                    let a = c.w.appt(&had.id).await;
                    assert_eq!(v["status"], if late { "owner_decides" } else { "cancelled" }, "{name}: {v}");
                    assert_eq!((a.status == DECLINED, marked(&a)), if late { (false, (true, "late")) } else { (true, (false, "")) }, "{name}: {a:?}");
                } else {
                    c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(&new, Lang::ZhTw)), "好，沒問題。"]);
                    let v = changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await;
                    let past = v["tell_caller"].as_str().unwrap().contains("deadline");
                    assert_eq!(past, late, "{name}: {v}");
                    // One the owner has not accepted yet waits for them at any time.
                    let moved = if made == "hold" { None } else { Some(if late { &old } else { &new }) };
                    if let Some(at) = moved {
                        assert_eq!(c.w.events(), vec![at.clone()], "{name}: {v}");
                    }
                }
            }
        }
    }
}

/// The same where only a summary that comes later shows that they wanted it off.
#[tokio::test]
async fn deadline_not_for_one_just_made_by_a_late_summary() {
    let at = next(Weekday::Mon, 10);
    for (minutes, late) in [(9, false), (11, true)] {
        let c = rings(&at, "direct", 0).await;
        let id = patched(&c, |a| a.cancel_asked = true).await;
        c.w.store.made_ago(&id, minutes).await;
        let calls = c.w.calls();
        let call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        let call = calls.finalize(call, "ended").await;
        let rt = later_rt(&c, deadline(&at, true)).await;
        let wish = crate::summary::BookingWish { wants: "unclear".into(), cancels: at.clone(), ..Default::default() };
        let check = crate::summary::BookingCheck { ended: chrono::Local::now().naive_local(), cancel: vec![at.clone()], ..Default::default() };
        let link = CalendarLink { phone: c.w.reg.calendar_capability(PHONE).await, port: c.w.reg.clone(), store: c.w.store.clone(), calls: c.w.calls(), http: Client::new() };
        c.w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", &wish, &check).await;
        assert_eq!((c.w.events().is_empty(), c.prior().await.1.cancel_why == "late"), (!late, late), "{minutes}");
    }
}

/// Once the owner has moved it, here or in the calendar, brought it back, or accepted a new
/// time for an older one, it is not one the caller has just made.
#[tokio::test]
async fn deadline_holds_one_the_owner_has_set_since() {
    let (first, second) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for how in ["moved", "moved in the calendar", "and the caller told", "restored", "a new time accepted"] {
        let w = world("rw").await;
        let had = w.had("direct", &first, "Alex").await;
        let (rt, calls) = (w.texting("direct").await, w.calls());
        let o = w.owner(&rt, &calls);
        match how {
            "moved" => assert!(o.move_to(&had.id, &second, Some(Reply::None), false).await.unwrap().is_ok()),
            "moved in the calendar" | "and the caller told" => {
                w.cal.lock().unwrap().owner_moves(&second, &second.replace("T11", "T12"));
                o.follow_calendar().await;
                if how == "and the caller told" {
                    assert!(o.notify(&had.id, Reply::Sms).await.unwrap().is_ok());
                    assert!(!w.appt(&had.id).await.owner_changed);
                }
            }
            "restored" => {
                assert!(o.cancel(&had.id, "owner", Some(Reply::None)).await.unwrap().is_ok());
                assert!(o.restore(&had.id, Some(Reply::None), false).await.unwrap().is_ok());
            }
            _ => {
                w.store.made_ago(&had.id, 24 * 60).await;
                let s = w.call_again("hold").await;
                agree_move(&s, &first, &second).await;
                let new = w.tasks_of(&s, CALLER).await.remove(0);
                s.book.close();
                o.decide(&new.id, true, Some(Reply::None), None).await.unwrap();
            }
        }
        let at = if how == "restored" { &first } else { &second };
        assert_eq!(w.events(), vec![at.clone()], "{how}");
        let c = Call::new(w, &with_deadline("direct", deadline(at, true)), Lang::ZhTw).await;
        c.caller("我想取消預約。");
        let v = changes::manage(&c.s, "cancel", json!({})).await;
        assert_eq!((v["status"].as_str(), c.w.events()), (Some("owner_decides"), vec![at.clone()]), "{how}: {v}");
    }
}
/// The owner cancels and moves as before, whatever the deadline.
#[tokio::test]
async fn the_owner_is_not_held_to_the_deadline() {
    let at = next(Weekday::Mon, 10);
    let w = world("rw").await;
    let t = w.had("direct", &at, "Alex").await;
    let (rt, calls) = (with_deadline("direct", 43_200), w.calls());
    assert!(w.owner(&rt, &calls).cancel(&t.id, "owner", Some(Reply::None)).await.unwrap().is_ok());
    assert!(w.events().is_empty());
    // Time off cancels the same way, and is not held to the deadline.
    let later = next(Weekday::Tue, 11);
    let u = w.had("direct", &later, "Alex").await;
    assert!(w.owner(&rt, &calls).cancel_unasked(&u.id).await.unwrap().is_ok());
    assert!(w.events().is_empty(), "a day off still takes it off");
}

/// Every place where the program takes off or moves a booking for a caller is
/// listed here with why the deadline does or does not hold it. A new one fails
/// until it is looked at.
#[test]
fn every_cancel_or_move_for_a_caller_is_listed() {
    const CALLS: [&str; 7] = [".take_off(", ".cancel_for_caller(", ".cancel_as(", ".shift(", ".move_prior(", "\"caller\", Some(", ".book_left("];
    let text = include_str!("../../appointments.rs").replace("\r\n", "\n");
    let code = text.split("\n#[cfg(test)]\nmod tests {").next().unwrap();
    assert!(code.len() < text.len(), "the tests were found");
    let mut found = std::collections::BTreeMap::<(String, &str), usize>::new();
    let mut inside = String::new();
    for line in code.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some((_, rest)) = trimmed.split_once("fn ") {
            if line.ends_with('{') || line.ends_with('(') {
                inside = rest.split(['(', '<']).next().unwrap().to_string();
            }
        }
        for call in CALLS {
            let n = line.matches(call).count();
            if n > 0 {
                *found.entry((inside.clone(), call)).or_default() += n;
            }
        }
    }
    let listed: std::collections::BTreeMap<(String, &str), usize> = LISTED.iter().map(|(f, c, n, _)| ((f.to_string(), *c), *n)).collect();
    assert_eq!(found, listed);
}

/// (function, call, how often, what holds it)
const LISTED: [(&str, &str, usize, &str); 21] = [
    ("finish_changes", ".take_off(", 1, "take_off checks the deadline"),
    ("finish_changes", ".move_prior(", 1, "move_prior checks the deadline"),
    ("settle_time", ".take_off(", 1, "take_off checks the deadline"),
    ("of_earlier", ".move_prior(", 1, "move_prior checks the deadline"),
    ("manage", ".move_prior(", 1, "move_prior checks the deadline"),
    ("cancel_prior", ".take_off(", 1, "checked before it asks, and in take_off"),
    ("take_off", ".cancel_for_caller(", 1, "after the deadline check"),
    ("take_off", ".cancel_as(", 1, "after the deadline check"),
    ("take_off", "\"caller\", Some(", 1, "after the deadline check"),
    ("move_prior", ".shift(", 1, "only when the deadline lets it be direct"),
    ("do_left", ".cancel_for_caller(", 1, "agreed in time; finish_left holds back what is too close"),
    ("do_left", ".book_left(", 1, "agreed in time; finish_left holds back what is too close"),
    ("do_left", "\"caller\", Some(", 1, "a waiting new time, not the booking"),
    ("call_off_quietly", "\"caller\", Some(", 1, "waiting new times, not the booking"),
    ("cancel_for_caller", "\"caller\", Some(", 1, "reached from take_off and do_left"),
    ("let_go_tentative", "\"caller\", Some(", 1, "a time nobody confirmed"),
    ("cancel", ".cancel_as(", 1, "its caller argument is only for waiting new times"),
    ("cancel_unasked", ".cancel_as(", 1, "the owner"),
    ("cancel_untold", ".cancel_as(", 1, "the owner"),
    ("move_to", ".shift(", 1, "the owner"),
    ("settle_wish", ".take_off(", 1, "take_off checks the deadline"),
];

/// An appointment its caller wanted off (or took back), as one of each way leaves it.
fn wished(a: &mut Appointment, how: &str) {
    match how {
        "taken_back" => a.taken_back = "還是不要好了".into(),
        "left" => a.left_to_do = serde_json::from_value(json!({ "what": "cancel" })).unwrap(),
        why => (a.cancel_asked, a.cancel_why) = (true, why.into()),
    }
}

/// The owner presses "cancel" on one its caller wanted off: they hear that it is done as
/// they said, without an apology. One the owner cancels of their own is apologised for.
#[tokio::test]
async fn m277_a_cancelling_what_the_caller_asked_is_not_apologised_for() {
    let at = next(Weekday::Mon, 10);
    for how in ["", "late", "waited", "taken_back", "left", "own", "day off"] {
        let c = rings(&at, "direct", 0).await;
        let id = patched(&c, |a| match how {
            "own" => {}
            "day off" => wished(a, "late"),
            how => wished(a, how),
        })
        .await;
        let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
        let o = c.w.owner(&rt, &calls);
        if how == "day off" {
            assert!(o.cancel_unasked(&id).await.unwrap().is_ok());
        } else {
            assert!(o.cancel(&id, "owner", Some(Reply::Sms)).await.unwrap().is_ok());
        }
        let a = c.prior().await.1;
        let (text, call) = (sms_text(Lang::ZhTw, "", &a, Word::Cancelled), callback_prompt_for(&c.s.active(), Some(Lang::En), &a, Word::Cancelled, ""));
        let sorry = !matches!(how, "own" | "day off");
        assert_eq!((text.contains("不好意思"), text.contains("已取消")), (!sorry, sorry), "{how}: {text}");
        assert_eq!((call.contains("apologize politely"), call.contains("cannot keep it"), call.contains("as they asked")), (!sorry, !sorry, sorry), "{how}: {call}");
    }
}
/// Wanted off on one call, for whatever reason, and left as it is on the next: no mark is
/// left for the owner to cancel by, and they are told once. Words alone, with no function
/// called, leave the mark for the owner to decide.
#[tokio::test]
async fn m277_c_any_wish_of_an_earlier_call_is_taken_back_by_keep() {
    let at = next(Weekday::Mon, 10);
    for how in ["", "waited", "taken_back", "left", "none"] {
        for tool in [true, false] {
            let c = rings(&at, "direct", 0).await;
            patched(&c, |a| {
                if how != "none" {
                    wished(a, how);
                }
                if how == "" {
                    a.caller_notes.push(OWNER_CANCEL_NOT_DONE.for_owner());
                }
            })
            .await;
            let again = Call::new(c.w, &with_deadline("direct", 0), Lang::ZhTw).await;
            again.caller("那個不用取消了，照原本的就好。");
            if tool {
                for _ in 0..2 {
                    let v = changes::manage(&again.s, "keep", json!({})).await;
                    assert_eq!(v["status"], "unchanged", "{how}: {v}");
                }
            } else {
                again.ai("好的，預約照舊。");
            }
            again.over().await;
            let a = again.prior().await.1;
            let marked = a.cancel_asked || !a.taken_back.is_empty() || !a.left_to_do.is_empty();
            assert_eq!(marked, !tool && how != "none", "{how} tool={tool}: {a:?}");
            if tool {
                assert!(a.caller_notes.is_empty(), "{how}: {a:?}");
                assert_eq!(change_notices(&again), usize::from(how != "none"), "{how}: {:?}", notices_of(&again));
                assert!(how == "none" || told_it_stays(&again), "{how}: {:?}", notices_of(&again));
            }
            assert_eq!(again.w.events(), vec![at.clone()], "{how}");
        }
    }
}
/// Moves it on the call, after the AI asked and they said yes.
async fn moves_to(c: &Call, to: &str) -> Value {
    c.goes(&["我想改時間。", &format!("要改到{}嗎？", say(to, Lang::ZhTw)), "好，沒問題。"]);
    changes::manage(&c.s, "reschedule", json!({ "new_start": to, "confirmed_by_caller": true })).await
}

/// The last move of their appointment was `minutes` ago.
async fn moved_ago(c: &Call, minutes: i64) {
    let (id, a) = c.prior().await;
    let mut kept = json!(a);
    if kept["caller_moved"].is_object() {
        kept["caller_moved"]["at"] = json!(stamp(chrono::Local::now().naive_local() - chrono::Duration::minutes(minutes)));
    }
    c.w.store.patch(&id, TaskPatch { appointment: Some(serde_json::from_value(kept).unwrap()), ..Default::default() }).await.unwrap();
}

/// Just moved to a time within the deadline by its caller, it can be moved back or taken
/// off: the deadline is counted from where it was.
#[tokio::test]
async fn m277_g_a_move_just_made_can_be_undone() {
    let (old, soon) = (next(Weekday::Mon, 10), on(1, 11));
    for redial in [false, true] {
        for what in ["back", "cancel"] {
            let c = rings(&old, "direct", deadline(&old, false)).await;
            let v = moves_to(&c, &soon).await;
            assert_eq!(v["status"], "moved", "{v}");
            let c = if redial {
                c.over().await;
                Call::new(c.w, &with_deadline("direct", deadline(&old, false)), Lang::ZhTw).await
            } else {
                c.ai("改好了。");
                c
            };
            if what == "back" {
                let v = moves_to(&c, &old).await;
                assert_eq!((v["status"].as_str(), c.w.events()), (Some("moved"), vec![old.clone()]), "redial={redial}: {v}");
            } else {
                c.goes(&["那幫我取消。", &format!("要取消{}的預約嗎？", say(&soon, Lang::ZhTw)), "對，取消。"]);
                let v = changes::manage(&c.s, "cancel", json!({ "confirmed_by_caller": true })).await;
                assert_eq!((v["status"].as_str(), c.w.events()), (Some("cancelled"), vec![]), "redial={redial}: {v}");
            }
        }
    }
}

/// Moves one after another do not get round the deadline: it is counted from where it was
/// before the first. Not for long after, nor after the owner has moved it.
#[tokio::test]
async fn m277_g_moves_do_not_get_round_the_deadline() {
    let (old, soon, sooner) = (next(Weekday::Mon, 10), on(1, 12), on(1, 11));
    for how in ["chain", "first one late by now", "long after", "owner moved"] {
        let c = rings(&old, "direct", deadline(&old, false)).await;
        assert_eq!(moves_to(&c, &soon).await["status"], "moved");
        c.over().await;
        if how == "owner moved" {
            let (rt, calls) = (usual("direct"), c.w.calls());
            assert!(c.w.owner(&rt, &calls).move_to(&c.prior().await.0, &sooner, Some(Reply::None), false).await.unwrap().is_ok());
        }
        if how == "long after" {
            moved_ago(&c, 11).await;
        }
        let notice = deadline(&old, how == "first one late by now");
        let c = Call::new(c.w, &with_deadline("direct", notice), Lang::ZhTw).await;
        if how == "chain" {
            assert_eq!(moves_to(&c, &sooner).await["status"], "moved");
            assert_eq!(c.w.events(), vec![sooner.clone()]);
            c.over().await;
            // Now where it was at first is within the deadline: the owner's, however often it moved.
            let c = Call::new(c.w, &with_deadline("direct", deadline(&old, true)), Lang::ZhTw).await;
            c.caller("我想取消預約。");
            let v = changes::manage(&c.s, "cancel", json!({})).await;
            assert_eq!((v["status"].as_str(), c.w.events()), (Some("owner_decides"), vec![sooner.clone()]), "{v}");
        } else {
            let at = c.prior().await.1.start;
            c.caller("我想取消預約。");
            let v = changes::manage(&c.s, "cancel", json!({})).await;
            assert_eq!((v["status"].as_str(), c.w.events()), (Some("owner_decides"), vec![at]), "{how}: {v}");
        }
    }
}