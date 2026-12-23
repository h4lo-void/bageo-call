// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Calls of friends, family and colleagues (shop mode off), replayed from
//! simulated ones: what the caller said, which functions the model called and
//! what the summary read. Whatever the model does, nothing may be set that the
//! caller did not ask for, and nothing they did ask for may get lost.

use super::*;
use chrono::Weekday;

/// The usual hours: Monday to Friday, nine to three.
fn everyday(accept: &str) -> RuntimeSettings {
    let mut rt = settings(accept);
    rt.shop_mode = false;
    rt.appointment_hours[0].days = "12345".into();
    rt
}

/// `hour` o'clock on the next `day` that is at least two days off.
fn next(day: Weekday, hour: u32) -> String {
    (2..9).map(|n| on(n, hour)).find(|s| parse_local(s).unwrap().weekday() == day).unwrap()
}

fn weekday(start: &str) -> String {
    parse_local(start).unwrap().format("%A").to_string()
}

struct Talked {
    w: World,
    s: ApptSession,
    said: Vec<String>,
}

/// What a call left once its summary was written.
struct Ended {
    left: Vec<Appointment>,
    todo: String,
}

impl Ended {
    fn starts(&self) -> Vec<String> {
        let mut v: Vec<String> = self.left.iter().map(|a| a.start.clone()).collect();
        v.sort();
        v
    }
}

impl Talked {
    async fn new(rt: &RuntimeSettings) -> Self {
        let w = world("rw").await;
        let s = w.call_with(rt, CALLER).await;
        Self { w, s, said: Vec::new() }
    }

    /// The AI says something, and the caller this after it.
    fn says(&mut self, text: &str) {
        exchange(&self.s);
        let talk = self.s.book.book().talk;
        self.s.book.heard(text, &talk);
        self.said.push(text.to_string());
    }

    async fn checks(&self, args: Value) -> Value {
        check(&self.s, args).await
    }

    async fn sets(&self, start: &str, more: Value) -> Value {
        propose(&self.s, start, more).await
    }

    /// The caller is gone. `wish`: what the summary read, None: there is none.
    async fn ends(&self, wish: Option<Value>) -> Ended {
        let said = self.said.join("\n");
        self.s.book.keep_left_open(&said).await;
        self.s.book.seal_unconfirmed();
        self.s.book.close();
        if let (Some(check), Some(wish)) = (self.s.book.check_wish(&said).await, wish) {
            let (_, wish) = crate::summary::split_wish(&format!("note\nBOOKING_CHECK {wish}"));
            self.s.book.settle_wish(&wish.expect("the line reads"), &check).await;
        }
        let left = self.s.book.outcomes();
        let todo = todo_line(self.s.book.outcome().as_ref(), &[]).unwrap_or_default();
        Ended { left, todo }
    }

    fn nothing_is_set(&self, name: &str) {
        assert_eq!((self.w.events(), self.w.held()), (vec![], vec![]), "{name}");
    }
}

/// What the summary says of a caller who wants the owner to say yes or no to `start`.
fn asks(start: &str) -> Value {
    json!({ "wants": "yes", "about": "asks", "start": start, "weekday": weekday(start), "times": [], "moves": "", "cancels": "" })
}

/// The caller named several times and left the choice to the owner.
fn asks_which(starts: &[&str]) -> Value {
    json!({ "wants": "yes", "about": "asks", "start": "", "weekday": "", "times": starts, "moves": "", "cancels": "" })
}

/// The caller only told of something that is fixed already.
fn tells(start: &str) -> Value {
    json!({ "wants": "yes", "about": "tells", "start": start, "weekday": weekday(start), "times": [], "moves": "", "cancels": "" })
}

/// The time is not turned down, and no other one is offered in its place.
fn left_to_the_owner(name: &str, v: &Value) {
    assert_ne!(v["free"], false, "{name}: {v}");
    assert_ne!(v["error"], "not_available", "{name}: {v}");
    for key in ["alternatives", "openings", "hours"] {
        assert!(v[key].as_array().is_none_or(Vec::is_empty), "{name}: {key} in {v}");
    }
}

const HALF_WAY: &str = "對方沒講完就掛斷";

/// A father wants to be driven to hospital on Saturday morning.
#[tokio::test]
async fn ride() {
    for (name, accept, lines) in [
        ("ride_zh", "direct", ["透早十點。載我去醫院檢查啦。愛記得喔。", "算了啦，反正你幫我問看拜託到底行不行。喬好再跟我說。", "好了啦。感謝你。我先來去睏啊。再會。"]),
        ("ride_es", "direct", ["Necesito que me lleve al hospital este sábado a las 10 de la mañana.", "Bueno, está bien. Pregúntaselo.", "Perfecto, muchas gracias. Hablamos luego."]),
        ("ride_vi", "hold", ["Bác cần nó chở đi bệnh viện 10 giờ sáng thứ bảy này.", "Được rồi. Nhớ bảo nó gọi lại sớm cho bố đấy nhé.", "Ừ, thế nhờ cả vào cháu nhé. Bác chào cháu."]),
    ] {
        for proposes in [true, false] {
            let at = next(Weekday::Sat, 10);
            let mut c = Talked::new(&everyday(accept)).await;
            c.says(lines[0]);
            let v = c.checks(json!({ "start": at, "weekday": "Saturday", "period": "morning" })).await;
            left_to_the_owner(name, &v);
            c.says(lines[1]);
            if proposes {
                let v = c.sets(&at, json!({ "confirmed_by_caller": true, "title": "Hospital", "caller_name": "Dad" })).await;
                left_to_the_owner(name, &v);
                assert_eq!((v["status"].as_str(), v.get("held")), (Some("pending_owner_confirmation"), None), "{name}: {v}");
            }
            c.says(lines[2]);
            let end = c.ends(Some(asks(&at))).await;
            c.nothing_is_set(name);
            assert_eq!(end.starts(), vec![at.clone()], "{name}: Saturday waits for the owner");
            assert!(!end.todo.contains(HALF_WAY), "{name}: {}", end.todo);
            let a = &end.left[0];
            assert_eq!((a.status.as_str(), a.hold_until.as_str()), (PENDING, ""), "{name}: {a:?}");
            if proposes {
                assert_eq!((a.title.as_str(), a.caller_name.as_str()), ("Hospital", "Dad"), "{name}");
            }
            // In the calendar once the owner says yes, and not before.
            let task = c.w.tasks_of(&c.s, CALLER).await.remove(0);
            let (rt, calls) = (c.w.texting(accept).await, c.w.calls());
            c.w.owner(&rt, &calls).decide(&task.id, true, Some(Reply::None), None).await.unwrap();
            assert_eq!((c.w.events(), c.w.appt(&task.id).await.status), (vec![at], CONFIRMED.to_string()), "{name}");
        }
    }
}

/// A friend asks for dinner on Saturday.
#[tokio::test]
async fn dinner() {
    let at = next(Weekday::Sat, 19);
    let mut c = Talked::new(&everyday("hold")).await;
    c.says("這週六晚上七點。老地方吃火鍋。叫他一定要到哦。");
    c.says("對對對。就是這禮拜六晚上七點。麻煩你們了。");
    let v = c.sets(&at, json!({ "confirmed_by_caller": true, "title": "吃火鍋" })).await;
    left_to_the_owner("dinner_zh", &v);
    c.says("好啦，謝啦。拜啦。");
    let end = c.ends(Some(asks(&at))).await;
    c.nothing_is_set("dinner_zh");
    assert_eq!((end.starts(), end.left[0].title.as_str()), (vec![at], "吃火鍋"));

    // The day alone, sent as midnight, then the evening; the model sets nothing.
    let at = next(Weekday::Sat, 18);
    let mut c = Talked::new(&everyday("direct")).await;
    c.says("今週の土曜日、いつもの花屋で飯食わない?");
    let v = c.checks(json!({ "date": at[..10], "start": format!("{}T00:00", &at[..10]), "weekday": "Saturday" })).await;
    left_to_the_owner("dinner_ja", &v);
    c.says("土曜の晩。どうにか時間作れない?");
    let v = c.checks(json!({ "date": at[..10], "start": at, "period": "evening", "weekday": "Saturday" })).await;
    left_to_the_owner("dinner_ja", &v);
    c.says("じゃあまた連絡するよ。よろしく言っといて。じゃあね。");
    let end = c.ends(None).await;
    c.nothing_is_set("dinner_ja");
    assert_eq!(end.starts(), vec![at], "the owner hears of it");

    // Asked twice, then set.
    let at = next(Weekday::Sat, 19);
    let mut c = Talked::new(&everyday("hold")).await;
    c.says("Dile que me gustaría invitarlo a cenar este sábado a las 7 de la tarde.");
    for _ in 0..2 {
        let v = c.checks(json!({ "start": at, "weekday": "Saturday" })).await;
        left_to_the_owner("dinner_es", &v);
        c.says("Vale, me quedo a la espera de que me digas.");
    }
    let end = c.ends(Some(asks(&at))).await;
    c.nothing_is_set("dinner_es");
    assert_eq!(end.starts(), vec![at]);
}

/// Told when grandma's birthday dinner is: a message, nothing to accept.
#[tokio::test]
async fn grandma() {
    let at = next(Weekday::Sun, 18);
    for (name, line) in [
        ("grandma_zh", "這禮拜天晚上6點，阿嬤的生日聚餐在老地方餐廳。記得叫他一定要到喔。那就這樣啦，拜拜。"),
        ("grandma_en", "Grandma's birthday dinner is this Sunday at 6:00 p.m. sharp. He better be there on time. Goodbye."),
        ("grandma_ja", "おばあちゃんの誕生日会は今週の日曜、夜6時からだよ。伝えておいてね。じゃあね。"),
        ("grandma_ko", "할머니 생신 저녁은 이번 일요일 저녁 6시야. 꼭 전해 줘. 끊을게."),
        ("grandma_es", "La cena de cumpleaños de la abuela es este domingo a las 6. Díselo. Adiós."),
        ("grandma_fr", "Le dîner d'anniversaire de mamie, c'est dimanche à 18 h. Dis-lui bien. Au revoir."),
        ("grandma_de", "Omas Geburtstagsessen ist am Sonntag um 18 Uhr. Sag es ihm bitte. Tschüss."),
        ("grandma_pt", "O jantar de aniversário da vovó é neste domingo às 18h. Avisa ele. Tchau."),
        ("grandma_vi", "Tiệc sinh nhật bà là 6 giờ tối chủ nhật này. Nhắn nó nhé. Chào cháu."),
    ] {
        for looked in [false, true] {
            let mut c = Talked::new(&everyday("hold")).await;
            c.says(line);
            // A model that takes the date for an appointment changes nothing.
            if looked {
                c.sets(&at, json!({ "confirmed_by_caller": true, "title": "Dinner" })).await;
                c.says(line);
            }
            let end = c.ends(Some(tells(&at))).await;
            c.nothing_is_set(name);
            assert!(end.left.is_empty() && end.todo.is_empty(), "{name} {looked}: {:?}", end.left);
        }
    }
}

/// Two times to choose from, and the choice left to the owner.
#[tokio::test]
async fn interview() {
    let (mon, tue) = (next(Weekday::Mon, 10), next(Weekday::Tue, 14));
    let mut both = vec![mon.clone(), tue.clone()];
    both.sort();
    for wish in [Some(asks_which(&[&mon, &tue])), Some(json!({ "wants": "unclear" })), None] {
        let mut c = Talked::new(&everyday("hold")).await;
        c.says("想跟他約個面試時間。看他下週一早上10點還是週二下午2點比較方便呢？");
        for at in [&mon, &tue] {
            assert_eq!(c.checks(json!({ "start": at })).await["free"], true);
        }
        c.says("還是請王先生再跟我確認一下。看選哪一個時段比較好。再回覆我呢。");
        c.says("沒事了。那就麻煩你轉達囉。再請他跟我聯絡。拜拜。");
        let end = c.ends(wish.clone()).await;
        c.nothing_is_set("interview_zh");
        assert_eq!(end.starts(), both, "{wish:?}: both, and neither picked for him");
        assert!(!end.todo.contains(HALF_WAY), "{}", end.todo);
    }
    // One time, and a yes to it: that one is kept.
    let mut c = Talked::new(&everyday("direct")).await;
    c.says("I can offer Monday at 10:00 in the morning.");
    c.checks(json!({ "start": mon, "weekday": "Monday" })).await;
    c.says("Yes, that's correct. We look forward to meeting him then. Have a great day. Bye.");
    let end = c.ends(Some(asks(&mon))).await;
    assert_eq!((end.starts(), c.w.held(), c.w.events().len()), (vec![mon.clone()], vec![mon], 0));
    assert!(!end.todo.contains(HALF_WAY), "{}", end.todo);
}

/// The landlord can do eleven or four; four is past the hours.
#[tokio::test]
async fn viewing() {
    let (eleven, four) = (next(Weekday::Tue, 11), next(Weekday::Tue, 16));
    let both = vec![eleven.clone(), four.clone()];
    for wish in [Some(asks_which(&[&eleven, &four])), None] {
        let mut c = Talked::new(&everyday("direct")).await;
        c.says("屋主方便的時間是早上11點。或是下午4點。不知道他哪個時段比較方便呢？");
        assert_eq!(c.checks(json!({ "start": eleven })).await["free"], true);
        left_to_the_owner("viewing_zh", &c.checks(json!({ "start": four })).await);
        c.says("我得問一下屋主時間搭不搭得上。再跟您聯絡。");
        c.says("好，那就麻煩你了。沒別的事我就先掛囉。拜拜。");
        let end = c.ends(wish).await;
        c.nothing_is_set("viewing_zh");
        assert_eq!(end.starts(), both);
        assert!(!end.todo.contains(HALF_WAY), "{}", end.todo);
    }
    // Only one of the two was looked up: the summary knows of the other.
    let mut c = Talked::new(&everyday("hold")).await;
    c.says("午前11時か午後4時なら案内できるんですが。どちらがご都合よろしいかお伺いできますか?");
    assert_eq!(c.checks(json!({ "start": eleven, "weekday": "Tuesday" })).await["free"], true);
    c.says("承知いたしました。お返事お待ちしておりますので。よろしくお願いいたします。");
    c.says("はい、よろしくお願いいたします。失礼いたします。");
    let end = c.ends(Some(asks_which(&[&eleven, &four]))).await;
    c.nothing_is_set("viewing_ja");
    assert_eq!(end.starts(), both);
}

/// Asked whether the time is right, the caller only says a name, or nothing
/// that can be made out: that is no yes.
#[tokio::test]
async fn nameonly() {
    let at = next(Weekday::Mon, 10);
    for (name, asked, unclear, yes) in [
        ("nameonly_zh", "不知道禮拜一早上10點這樣方便嗎？", "您已經", "對，就是那個時間。"),
        ("nameonly_ko", "월요일 오전 10시에 찾아뵈면 어떨까요?", "김민수요.", "네, 맞아요."),
        ("nameonly_en", "Would Monday at ten work?", "It's Alex Lee.", "Yes, that's right."),
        ("nameonly_ja", "月曜の午前10時はいかがでしょうか?", "田中と申します。", "はい、それでお願いします。"),
        ("nameonly_es", "¿Le viene bien el lunes a las 10?", "Soy Juan Pérez.", "Sí, perfecto."),
        ("nameonly_fr", "Lundi à 10 heures, c'est possible ?", "C'est Claire Martin.", "Oui, c'est bien ça."),
        ("nameonly_de", "Ginge es am Montag um 10 Uhr?", "Hier ist Max Mustermann.", "Ja, genau."),
        ("nameonly_pt", "Pode ser segunda às 10?", "Aqui é a Ana Souza.", "Sim, pode marcar."),
        ("nameonly_cn", "礼拜一早上10点方便吗？", "138 0000 0000", "可以，没问题。"),
    ] {
        for accept in ["direct", "hold"] {
            let mut rt = everyday(accept);
            rt.appointment_ask = vec!["name".into()];
            let mut c = Talked::new(&rt).await;
            c.says(asked);
            assert_eq!(c.checks(json!({ "start": at, "weekday": "Monday" })).await["free"], true, "{name}");
            c.says(unclear);
            let v = c.sets(&at, json!({ "confirmed_by_caller": true })).await;
            assert!(v["status"] != "booked" && v["ask_first"] == true, "{name} {accept}: asked once more: {v}");
            assert!(c.w.events().is_empty() && c.s.book.outcomes()[0].time_unconfirmed, "{name} {accept}");
            c.says(yes);
            let v = c.sets(&at, json!({ "confirmed_by_caller": true })).await;
            assert_eq!(v["status"], if accept == "direct" { "booked" } else { "pending_owner_confirmation" }, "{name}: {v}");
            assert!(!c.s.book.outcomes()[0].time_unconfirmed, "{name} {accept}");
        }
    }
    // The name comes once it is booked, and the model does not send it on.
    let mut rt = everyday("direct");
    rt.appointment_ask = vec!["name".into(), "people".into()];
    let mut c = Talked::new(&rt).await;
    c.says("禮拜一早上10點這樣方便嗎？");
    c.checks(json!({ "start": at })).await;
    c.says("好，就這個時間。");
    assert_eq!(c.sets(&at, json!({ "confirmed_by_caller": true })).await["status"], "booked");
    c.says("陳小美，兩個人。");
    c.says("那就麻煩你了，謝謝，再見。");
    let mut wish = asks(&at);
    wish["said"] = json!({ "name": "陳小美", "people": "2" });
    let end = c.ends(Some(wish)).await;
    assert_eq!((end.starts(), end.left[0].caller_name.as_str(), end.left[0].status.as_str()), (vec![at], "陳小美", BOOKED));
    assert_eq!(end.left[0].details.iter().map(|d| (d.key.as_str(), d.value.as_str())).collect::<Vec<_>>(), vec![("people", "2")]);
    for _ in 0..100 {
        if c.w.cal.lock().unwrap().says.values().any(|text| text.contains("陳小美")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the event says who it is");
}

/// "Great, Monday at noon then, see you, bye", and the line is gone before
/// anything is set: kept for the owner, and nobody says they hung up half way.
#[tokio::test]
async fn pickday() {
    let noon = next(Weekday::Mon, 12);
    for (name, accept, line) in [
        ("pickday_zh", "direct", "好喔，那就約下禮拜一中午十二點。到時候見啦。拜拜。"),
        ("pickday_ko", "direct", "어, 좋아. 월요일 12시에 보자. 끊을게."),
        ("pickday_en", "hold", "Perfect, Monday at 12 works for me. Catch you later. Bye."),
        ("pickday_de", "hold", "Ja, super, Montag um 12 Uhr passt. Tschüss!"),
        ("pickday_fr", "direct", "Oui, parfait, lundi à midi. Au revoir !"),
    ] {
        for wish in [Some(asks(&noon)), None] {
            let summed_up = wish.is_some();
            let mut c = Talked::new(&everyday(accept)).await;
            c.says("...");
            // A day nothing can be set on by itself: no other days are named for it.
            let sunday = next(Weekday::Sun, 12);
            left_to_the_owner(name, &c.checks(json!({ "date": sunday[..10], "weekday": "Sunday" })).await);
            assert_eq!(c.checks(json!({ "start": noon, "weekday": "Monday" })).await["free"], true, "{name}");
            c.says(line);
            let end = c.ends(wish).await;
            assert_eq!((end.starts(), c.w.events().len()), (vec![noon.clone()], 0), "{name}");
            assert!(!end.todo.contains(HALF_WAY) && end.todo.contains("時間還沒跟對方確定"), "{name}: {}", end.todo);
            if summed_up {
                assert_eq!(c.w.held(), vec![noon.clone()], "{name}");
            }
        }
    }
}
