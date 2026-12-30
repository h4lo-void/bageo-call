// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Simulated calls whose caller did not want the time, said "yes" to letting it go and hung
//! up: that "yes" is none to the time.

use super::*;

/// What happens next on the call.
enum Step {
    Ai(&'static str),
    Caller(&'static str),
    /// The model proposes the time as agreed to; whether that books it.
    Proposes(bool),
    /// The model sends that they no longer want it. It is told to ask them.
    Withdraws,
}
use Step::{Ai, Caller, Proposes, Withdraws};

async fn play(code: &str, at: &str, steps: &[Step]) -> Call {
    let lang = Lang::parse_any(code).unwrap();
    let c = Call::new(world("rw").await, &usual("direct"), lang).await;
    let when = say(at, lang);
    for (i, step) in steps.iter().enumerate() {
        match step {
            Ai(line) => c.ai(&line.replace("{when}", &when)),
            Caller(line) => c.caller(line),
            Proposes(books) => {
                let v = propose(&c.s, at, json!({ "confirmed_by_caller": true, "replaces_previous": false, "moves_earlier": false })).await;
                assert_eq!(v["status"] == "booked", *books, "{code}: {v}");
            }
            Withdraws => {
                let v = propose(&c.s, at, json!({ "withdraw": true, "confirmed_by_caller": true })).await;
                assert_eq!(v["error"], "confirm_first", "{code}: {v}");
            }
        }
        if i == 0 {
            check(&c.s, json!({ "start": at })).await;
        }
    }
    c.over().await;
    c
}

#[tokio::test]
async fn a_yes_to_letting_it_go_books_nothing() {
    let (tue, fri) = (next(Weekday::Tue, 11), next(Weekday::Fri, 11));
    let calls: [(&str, &str, &[Step]); 4] = [
        (
            "zh-CN",
            &tue,
            &[
                Caller("我找Sam有点事，想问问他下周二上午11点，他方便让我把坏掉的电器拿过去修吗？"),
                Ai("我帮您查了下，Sam在{when}是有空的。您看是打算{when}把电器送过来，对吗？"),
                Caller("嗯。"),
                Proposes(false),
                Ai("行，那我先帮您把这个时间保留住，但我还要跟Sam确认一下，稍后回复您。请问还有其他事情需要我记录并转达吗？"),
                Caller("哎呀，别介。我刚才就听着呢，还没完全定呢。要不先别专门留时间。我再看看别的安排。"),
                Withdraws,
                Ai("明白，那我先为您取消刚才保留的时间。请问您是确定不再保留{when}这个时段了吗？"),
                Caller("对对对，先不占这地儿了。我回头再联系他。谢谢你啊。再见。"),
                Ai("好的，那就不先保留那个时间了。感谢您的告知，祝您今天愉快，再见。"),
            ],
        ),
        (
            "ja",
            &fri,
            &[
                Caller("あの、子供の体験レッスンのことでちょっと伺いたくて。金曜日11時って空いてますでしょうか?"),
                Ai("あ、その時間でしたら空いてますよ。{when}でよろしかったでしょうか?"),
                Caller("ちょっと横を見て。あ、この時間で大丈夫そう?はい。お待たせしました。ちょっとまだ確認が取れなくて。まだ確実なお返事ができないんですよね。"),
                Proposes(false),
                Ai("ありがとうございます。それでは、{when}で、とりあえず仮押さえという形で手配しておきますね。確定しましたら、またこちらからご連絡いたします。"),
                Caller("すみません。お気遣いいただいたのに。ちょっと今回はまだ保留にさせていただきたいです。"),
                Withdraws,
                Ai("承知いたしました。では、{when}の仮押さえは、今回は見送りということでよろしいでしょうか?"),
                Caller("はい、すみません。今回は見送らせていただきます。お手数かけて申し訳ありませんでした。では。失礼いたします。"),
                Ai("とんでもございません。またいつでもお気軽にお声がけください。それでは失礼いたします。"),
            ],
        ),
        // Booked first, and they are gone before they answer.
        (
            "ja",
            &fri,
            &[
                Caller("佐藤と申します。あの、金曜日の午前11時とかって空いてたりしますかね?"),
                Ai("ご案内可能でございます。このまま{when}でご予約をお進めしてもよろしいでしょうか?"),
                Caller("ええ、ええ。"),
                Proposes(true),
                Ai("かしこまりました。それでは、{when}で、お子様の体験レッスンをご予約いたしました。"),
                Caller("あ。いいえ。あの、確認してただけで。予約したわけじゃないんで。今回はちょっと見送らせていただきます。いろいろありがとうございました。"),
                Withdraws,
                Ai("左様でございましたか、承知いたしました。それでは、{when}のご予約をお取り消しいたしますね。念のため確認ですが、こちらでお取り消ししてもよろ"),
            ],
        ),
        // Told to ask for their yes, the AI asked nothing: thanks and "yes" are to its words.
        (
            "my",
            &tue,
            &[
                Caller("မီးဖိုချောင်ပြင်ဆင်ဖို့ ကိစ္စလေ။ အဲဒါ အင်္ဂါနေ့ ၁၁ နာရီလောက် အဆင်ပြေမလားဗျ။"),
                Ai("ဟုတ်ကဲ့၊ အဲဒီအချိန်မှာ အဆင်ပြေပါတယ်။ အင်္ဂါနေ့ မနက် ၁၁ နာရီ ဆိုတော့ ဟုတ်ပါ့မလားရှင့်။"),
                Caller("ဖြစ်လောက်ပါတယ်ရှင်။ ဒါပေမဲ့ အပြီးသတ်တော့ မပြောထားသင့်သေးဘူးနော်။ ကျော်မပြင်ထားပါနဲ့ဦး။"),
                Proposes(false),
                Ai("ဟုတ်ကဲ့ပါရှင်။ ဒါဆို အင်္ဂါနေ့ မနက် ၁၁ နာရီ ကိစ္စကို အပြီးသတ် မသတ်မှတ်သေးဘဲ Sam ဆီ အကြောင်းကြားပေးထားပါ့မယ်ရှင်။"),
                Caller("ဟုတ်ကဲ့ပါ။ ဒါဆို ကျေးဇူးတင်ပါတယ်။ ပြန်တွေ့ပါမယ်။"),
                Ai("ဟုတ်ကဲ့ပါရှင်။ ကျေးဇူးတင်ပါတယ်။"),
            ],
        ),
    ];
    let mut wrong = Vec::new();
    for (i, (code, at, steps)) in calls.iter().enumerate() {
        let c = play(code, at, steps).await;
        let left = c.left();
        if !c.w.events().is_empty() || left.iter().any(|a| a.status == BOOKED) {
            wrong.push(format!("{i} {code}: {:?} events {:?}", brief(&left), c.w.events()));
        }
        // The owner sees that they may not want it.
        if i < 3 && !left.iter().any(|a| a.cancel_asked) {
            wrong.push(format!("{i} {code}: not said to be unwanted {:?}", brief(&left)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The model had it wrong, or they changed their mind: a "keep it" leaves it booked.
#[tokio::test]
async fn a_time_they_want_to_keep_stays_booked() {
    let at = next(Weekday::Tue, 11);
    for (code, asks, said, over) in [
        ("zh-TW", "請問您是不要{when}的預約了嗎？", "不是，不用取消，照舊就好。", "好的，那就照舊。"),
        ("en", "Do you no longer want the appointment on {when}?", "No, please keep it. I'll be there.", "All right, it stays."),
        ("ja", "{when}のご予約をお取り消ししますか?", "いえ、取り消さないでください。そのままでお願いします。", "承知いたしました。"),
        ("es", "¿Ya no quiere la cita del {when}?", "No, no la cancele, déjela como está.", "De acuerdo, queda como está."),
    ] {
        let lang = Lang::parse_any(code).unwrap();
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        c.books(&at).await;
        c.ai("...");
        c.caller("...");
        assert_eq!(propose(&c.s, &at, json!({ "withdraw": true, "confirmed_by_caller": true })).await["error"], "confirm_first", "{code}");
        c.ai(&asks.replace("{when}", &say(&at, lang)));
        c.caller(said);
        c.ai(over);
        c.over().await;
        assert_eq!((c.w.events(), c.left()[0].status.as_str()), (vec![at.clone()], BOOKED), "{code}: {:?}", brief(&c.left()));
    }
}

/// The model never sent the time: a plain yes sets it all the same once they are gone, one
/// that goes on to say that they do not know yet does not.
#[tokio::test]
async fn a_yes_the_model_never_sent_counts_only_when_it_is_plain() {
    let at = next(Weekday::Tue, 11);
    for (code, asks, said, on, booked) in [
        ("ja", "はい、{when}は空きがございます。こちらの日時でご予約をお進めしてもよろしいでしょうか?", "はい。ええと、その時間なんですけど。まだちょっと子供を預けられるか分からなくて。確実なところがまだ言えなくてですね。", Some("承知いたしました。予定がはっきりされましたら、またお気軽にお問い合わせください。他にご質問などはございませんか。"), false),
        ("en", "{when} is free. Shall I book it?", "Yes, please.", Some("Is there anything else?"), true),
        ("en", "{when} is free. Shall I book it?", "Yes, please. Thanks, bye.", None, true),
    ] {
        let lang = Lang::parse_any(code).unwrap();
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("...");
        check(&c.s, json!({ "start": at })).await;
        c.ai(&asks.replace("{when}", &say(&at, lang)));
        c.caller(said);
        if let Some(on) = on {
            c.ai(on);
            c.caller("...");
        }
        c.over().await;
        assert_eq!(!c.w.events().is_empty(), booked, "{code} {said}: {:?}", brief(&c.left()));
    }
}

/// They wanted theirs moved and it stayed as it was: the new time is not one more.
#[tokio::test]
async fn a_new_time_that_came_to_nothing_is_no_second_appointment() {
    let (old, new) = (next(Weekday::Mon, 11), next(Weekday::Wed, 14));
    let c = Call::again(&old, Lang::En).await;
    c.caller("I'd like to move my appointment to Wednesday at two.");
    changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": false })).await;
    c.ai(&format!("So I'll pass on that you would like it on {}, is that right?", say(&new, Lang::En)));
    c.caller("Very good, thank you.");
    changes::manage(&c.s, "keep", json!({})).await;
    c.ai("Thank you, have a nice day.");
    c.over().await;
    assert_eq!(c.w.events(), vec![old.clone()], "{:?}", brief(&c.left()));
}