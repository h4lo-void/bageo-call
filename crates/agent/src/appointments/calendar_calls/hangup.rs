// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Callers who say yes and are gone, replayed line by line from simulated calls:
//! what they agreed to is done all the same, and nothing else is.

use super::*;
use chrono::Weekday;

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

    async fn over(&self) -> PriorOutcome {
        let said = self.text.lock().unwrap().lines().filter_map(|l| l.strip_prefix("對方：").map(str::to_string)).collect::<Vec<_>>().join("\n");
        self.s.book.finish_agreed().await;
        self.s.book.keep_left_open(&said).await;
        self.s.book.seal_unconfirmed();
        self.s.book.close();
        self.w.prior_outcome(&self.s.book).await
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

/// The AI had asked in full and they said yes: off, whether the model ever called
/// the function or was only on its first call for it.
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
                if v["status"] != "cancelled" {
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
            c.over().await;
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
            assert!(v["tell_caller"].as_str().unwrap().contains("action note"), "{v}");
            assert_eq!(changes::manage(&c.s, "note", json!({ "note": "晚 15 分鐘到" })).await["status"], "noted");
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
        agree(&c.s, &at).await;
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
    agree(&c.s, &at).await;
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
                    agree(&c.s, &new).await;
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
            let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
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
    let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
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
