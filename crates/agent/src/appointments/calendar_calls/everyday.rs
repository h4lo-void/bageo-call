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
        turn(&self.s);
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

/// Told when grandma's birthday dinner is: a message, nothing to accept. Where
/// the AI took it down for the owner all the same it stays, theirs to dismiss.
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
            if looked {
                c.sets(&at, json!({ "confirmed_by_caller": true, "title": "Dinner" })).await;
                c.says(line);
            }
            let end = c.ends(Some(tells(&at))).await;
            c.nothing_is_set(name);
            let left = if looked { vec![at.clone()] } else { vec![] };
            assert_eq!((end.starts(), end.todo.is_empty()), (left, !looked), "{name} {looked}: {:?}", end.left);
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

/// A model that comes with one of the times the caller only listed: none is
/// picked. The one they then name is, and the others are over.
#[tokio::test]
async fn one_of_several_times_is_only_set_once_they_name_it() {
    for accept in ["direct", "hold"] {
        let (mon, tue) = (next(Weekday::Mon, 10), next(Weekday::Tue, 14));
        let mut c = Talked::new(&everyday(accept)).await;
        c.says("Would Monday at ten or Tuesday at two be better for him?");
        for at in [&mon, &tue] {
            c.checks(json!({ "start": at })).await;
        }
        c.says("Good, thanks. Let him choose.");
        for yes in [true, false] {
            let v = c.sets(&mon, json!({ "confirmed_by_caller": yes, "title": "Interview" })).await;
            assert!(v["status"] == "pending_owner_confirmation" && v.get("held").is_none() && v["times"].as_array().unwrap().len() == 2, "{accept}: {v}");
        }
        c.nothing_is_set(accept);
        let left = c.s.book.outcomes();
        assert!(left.len() == 2 && left.iter().all(|a| a.title == "Interview" && a.one_of.len() == 1), "{left:?}");
        c.says("Actually, Tuesday at two would be perfect.");
        let v = c.sets(&tue, json!({ "confirmed_by_caller": true, "title": "Interview" })).await;
        assert_eq!(v["status"], if accept == "direct" { "booked" } else { "pending_owner_confirmation" }, "{v}");
        let left = c.s.book.outcomes();
        assert!(left.len() == 1 && left[0].start == tue && left[0].one_of.is_empty() && !left[0].time_unconfirmed, "{left:?}");
    }
}

/// The owner takes one of the times: it is written, the other goes, and the
/// caller hears of the one only.
#[tokio::test]
async fn accepting_one_of_several_times_takes_the_others_off() {
    let (mon, tue) = (next(Weekday::Mon, 10), next(Weekday::Tue, 16));
    let mut c = Talked::new(&everyday("hold")).await;
    c.says("Monday at ten or Tuesday at four, whatever suits him. Bye.");
    let end = c.ends(Some(asks_which(&[&mon, &tue]))).await;
    assert!(end.todo.contains("對方給了幾個時間讓你選"), "{}", end.todo);
    let tasks = c.w.tasks_of(&c.s, CALLER).await;
    let take = tasks.iter().find(|t| t.appointment.as_ref().unwrap().start == tue).unwrap();
    let (rt, calls) = (c.w.texting("hold").await, c.w.calls());
    let o = c.w.owner(&rt, &calls);
    let (_, text, _) = o.decide(&take.id, true, Some(Reply::Sms), None).await.unwrap();
    assert!(!text.contains(&when_text(Lang::ZhTw, &parse_local(&mon).unwrap())), "nothing is said to wait: {text}");
    assert_eq!((c.w.events(), c.w.texts().len()), (vec![tue], 1));
    let other = tasks.iter().find(|t| t.id != take.id).unwrap();
    let a = c.w.appt(&other.id).await;
    assert_eq!((a.status.as_str(), a.cancelled.as_str(), a.sms.as_str()), (DECLINED, "owner", ""));
}

/// Gone in the middle of a sentence: that, and only that, is hanging up half way.
#[tokio::test]
async fn half_way_is_said_only_of_a_caller_who_was_cut_off() {
    let noon = next(Weekday::Mon, 12);
    for (line, cut) in [("禮拜一中午十二點，那我就", true), ("禮拜一中午十二點，好，掰掰", false), ("Monday at 12, and could you", true), ("Monday at 12, see you then. Bye!", false)] {
        let mut c = Talked::new(&everyday("hold")).await;
        c.says("...");
        c.checks(json!({ "start": noon })).await;
        c.says(line);
        let end = c.ends(None).await;
        assert_eq!((end.starts(), end.todo.contains(HALF_WAY)), (vec![noon.clone()], cut), "{line}: {}", end.todo);
    }
}

/// Past the last day the AI may book, or on a day off: still not turned down.
/// Something in the calendar at that very time is another matter, and only it.
#[tokio::test]
async fn only_what_is_in_the_calendar_makes_a_time_impossible() {
    let mut rt = everyday("direct");
    rt.appointment_horizon_days = 3;
    let far = next(Weekday::Mon, 10);
    let far = stamp(parse_local(&far).unwrap() + Span::days(7));
    let mut c = Talked::new(&rt).await;
    c.says("Monday next week at ten?");
    left_to_the_owner("far", &c.checks(json!({ "start": far })).await);
    assert_eq!(c.w.cal.lock().unwrap().asked("busy"), 0, "nothing is looked up for it");
    let rt = everyday("direct");
    let mon = next(Weekday::Mon, 10);
    let mut c = Talked::new(&rt).await;
    c.w.taken(&mon, &next(Weekday::Mon, 11));
    c.says("Monday at ten?");
    let v = c.checks(json!({ "start": mon })).await;
    assert_eq!((&v["free"], v["reason"].as_str()), (&json!(false), Some("not_available")), "{v}");
    // The evening, on a day with something on in the morning.
    left_to_the_owner("evening", &c.checks(json!({ "start": next(Weekday::Mon, 19) })).await);
    left_to_the_owner("evening", &c.checks(json!({ "date": mon[..10], "period": "evening" })).await);
}

/// One they have is to be moved to the evening: asked of the owner, and it
/// stays until then.
#[tokio::test]
async fn a_move_out_of_the_hours_waits_for_the_owner() {
    let (mon, evening) = (next(Weekday::Mon, 10), next(Weekday::Tue, 19));
    let w = world("rw").await;
    let t = w.had("direct", &mon, "Alex").await;
    let mut rt = everyday("direct");
    rt.appointment_caller_changes = true;
    let s = w.call_with(&rt, CALLER).await;
    turn(&s);
    let talk = s.book.book().talk;
    s.book.heard("我禮拜一的預約想改到禮拜二晚上七點", &talk);
    let v = s.run_tool(&call_of(MANAGE, json!({ "action": "reschedule", "new_start": evening }))).await;
    left_to_the_owner("move", &v);
    assert_eq!((v["status"].as_str(), v["unchanged"].as_str(), v.get("held")), (Some("pending_owner_confirmation"), Some(mon.as_str()), None), "{v}");
    assert_eq!((w.events(), w.appt(&t.id).await.start), (vec![mon.clone()], mon.clone()));
    let left = s.book.outcomes();
    assert!(left.len() == 1 && left[0].start == evening && left[0].change_from == mon && left[0].hold_until.is_empty(), "{left:?}");
}

/// The caller was told that the owner gets to hear of a time out of the hours. A
/// summary that reads the call wrong, at once or later, does not take that back;
/// the caller's own no does.
#[tokio::test]
async fn what_was_passed_on_is_not_lost_to_a_wrong_summary() {
    let (sat, sun) = (next(Weekday::Sat, 10), next(Weekday::Sun, 18));
    let no = json!({ "wants": "no", "about": "asks" });
    for later in [false, true] {
        for (last, wish, want) in [
            ("好，謝謝，掰掰。", no.clone(), vec![&sat]),
            ("好，謝謝，掰掰。", asks(&sun), vec![&sat, &sun]),
            ("好，謝謝，掰掰。", asks_which(&[&sat, &sun]), vec![&sat, &sun]),
            ("好，謝謝，掰掰。", tells(&sat), vec![&sat]),
            ("算了，禮拜六不要了，謝謝，掰掰。", no.clone(), vec![]),
        ] {
            let name = format!("later={later} {last} {wish}");
            let mut c = Talked::new(&everyday("hold")).await;
            c.says("禮拜六早上十點可以載我去醫院嗎？");
            left_to_the_owner(&name, &c.checks(json!({ "start": sat })).await);
            c.says("對，禮拜六十點。");
            assert_eq!(c.sets(&sat, json!({ "confirmed_by_caller": true, "title": "Hospital" })).await["status"], "pending_owner_confirmation");
            c.says(last);
            let mut left: Vec<String> = c.ends((!later).then(|| wish.clone())).await.starts();
            if later {
                let check = c.s.book.check_wish("").await.unwrap();
                c.w.tasks_of(&c.s, CALLER).await;
                let (rt, calls) = (everyday("hold"), c.w.calls());
                let call = calls.get(&c.w.store.list(0).await[0].call_id).await.unwrap();
                let link = CalendarLink { phone: c.w.reg.calendar_capability(PHONE).await, port: c.w.reg.clone(), store: c.w.store.clone(), calls: c.w.calls(), http: Client::new() };
                let (_, wish) = crate::summary::split_wish(&format!("note\nBOOKING_CHECK {wish}"));
                for _ in 0..2 {
                    c.w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", wish.as_ref().unwrap(), &check).await;
                }
                left = c.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status == PENDING).map(|a| a.start).collect();
            }
            left.sort();
            let mut want: Vec<String> = want.into_iter().cloned().collect();
            want.sort();
            assert_eq!(left, want, "{name}");
        }
    }
}

/// The summary came later (its quota had run out): the same on the tasks.
#[tokio::test]
async fn a_late_summary_settles_an_everyday_call_the_same_way() {
    let (mon, tue, sun) = (next(Weekday::Mon, 10), next(Weekday::Tue, 14), next(Weekday::Sun, 18));
    let which = || asks_which(&[&mon, &tue]);
    for (name, looked, wish, want) in [
        ("tells", vec![&sun], tells(&sun), vec![]),
        ("asks", vec![&sun], asks(&sun), vec![sun.clone()]),
        ("unclear", vec![], json!({ "wants": "yes", "about": "", "start": mon, "weekday": "Monday" }), vec![]),
        ("one", vec![&mon, &tue], asks(&mon), vec![mon.clone()]),
        ("which", vec![&mon], which(), vec![mon.clone(), tue.clone()]),
        ("which again", vec![&mon, &tue], which(), vec![mon.clone(), tue.clone()]),
    ] {
        let mut c = Talked::new(&everyday("hold")).await;
        c.says("...");
        for at in looked {
            c.checks(json!({ "start": at })).await;
        }
        c.says("Yes, thanks, tell him. Bye.");
        c.ends(None).await;
        let check = c.s.book.check_wish("").await.unwrap();
        c.w.tasks_of(&c.s, CALLER).await;
        let (rt, calls) = (everyday("hold"), c.w.calls());
        let call = match c.w.store.list(0).await.first() {
            Some(t) => calls.get(&t.call_id).await.unwrap(),
            None => {
                let call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
                calls.finalize(call, "ended").await
            }
        };
        let link = CalendarLink { phone: c.w.reg.calendar_capability(PHONE).await, port: c.w.reg.clone(), store: c.w.store.clone(), calls: c.w.calls(), http: Client::new() };
        let (_, wish) = crate::summary::split_wish(&format!("note\nBOOKING_CHECK {wish}"));
        for _ in 0..2 {
            c.w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", wish.as_ref().unwrap(), &check).await;
            let mut waits: Vec<Appointment> = c.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status == PENDING).collect();
            waits.sort_by(|a, b| a.start.cmp(&b.start));
            let mut want = want.clone();
            want.sort();
            assert_eq!(waits.iter().map(|a| a.start.clone()).collect::<Vec<_>>(), want, "{name}");
            assert!(waits.iter().all(|a| a.one_of.len() + 1 == want.len()), "{name}: {waits:?}");
            assert!(waits.iter().all(|a| (a.hold_until.is_empty()) == (want.len() > 1 || a.start == sun)), "{name}: {waits:?}");
        }
        assert!(c.w.events().is_empty());
    }
}

/// What the model is told is another set than a shop's: in every language, within
/// the length of a mid-call note, and with the limits both share.
#[tokio::test]
async fn an_everyday_call_has_words_of_its_own() {
    let w = world("rw").await;
    w.had("direct", &on(20, 10), "Alex").await;
    let now = chrono::Local::now();
    let mut longest = 0;
    for changes in [false, true] {
        let mut rt = everyday("direct");
        rt.owner_name = "王先生".into();
        rt.appointment_caller_changes = changes;
        let mut s = w.call_with(&rt, CALLER).await;
        rt.shop_mode = true;
        let mut shop = w.call_with(&rt, CALLER).await;
        assert_eq!((s.changes_bookings(), shop.changes_bookings()), (changes, changes));
        for lang in locale::ALL {
            for reply in [Reply::Sms, Reply::Call, Reply::None] {
                for s in [&mut s, &mut shop] {
                    s.set_prompt_lang(Some(lang));
                    s.reply = reply;
                }
                let (note, stub, later) = (s.prompt_note(now), s.prompt_stub(), s.session_note(now));
                longest = longest.max(note.chars().count());
                for assistant in [false, true] {
                    let active = locale::Active { lang, assistant, owner: "王先生".into(), ..Default::default() };
                    for rule in [&EN_APPOINTMENTS_EVERYDAY_NOTE_RULE, &EN_APPOINTMENTS_EVERYDAY_CHANGE_NOTE_RULE] {
                        let named = note_of(&EN_APPOINTMENTS_EVERYDAY_NOTE_BODY, rule, reply, &active, now.naive_local(), "+08:00");
                        longest = longest.max(named.chars().count());
                    }
                }
                for text in [&note, &stub, &later] {
                    assert!(text.contains("is busy") && text.contains("Never ask them to wait") && text.contains("check_availability") && text.contains("propose_appointment"), "{text}");
                    assert!(!text.contains('{'), "{text}");
                }
                assert!(stub.contains("not customers") && stub.contains("take it as a message: ask for no time"), "{stub}");
                assert_eq!(note.contains("call manage_booking first"), changes, "{note}");
                assert!(note != shop.prompt_note(now) && stub != shop.prompt_stub() && later != shop.session_note(now));
            }
        }
        let (own, theirs) = (s.declarations(true, true), shop.declarations(true, true));
        assert!(own.to_string().contains("when_free") && !theirs.to_string().contains("when_free"));
        for i in [0, 1] {
            assert_ne!(own[0]["functionDeclarations"][i]["description"], theirs[0]["functionDeclarations"][i]["description"]);
            assert_eq!(own[0]["functionDeclarations"][i]["behavior"], "BLOCKING");
        }
    }
    println!("longest everyday mid-call note: {longest}");
    assert!(longest <= PROMPT_NOTE_MAX_CHARS, "{longest}");
    let builtin = crate::core_pack::builtin();
    for key in ["rule", "stub", "note_rule", "change_note_rule", "tell_taken", "tell_held", "ask_back", "ask_back_owner", "tell_pass_on", "tell_noted", "tell_several"] {
        assert!(crate::prompt_book::locked_for_test(builtin, &format!("en/appointments_everyday_{key}")), "{key}");
    }
}

/// Where the owner has the last word the question itself is to say so: people
/// answer "great, see you then" and are gone. Not where a yes books it.
#[tokio::test]
async fn the_question_says_that_the_owner_has_to_agree() {
    let at = next(Weekday::Mon, 10);
    for (accept, waits) in [("hold", true), ("direct", false), ("direct_contacts", true)] {
        let mut c = Talked::new(&everyday(accept)).await;
        c.says("Would Monday at ten work?");
        let free = c.checks(json!({ "start": at })).await;
        let asked = c.sets(&at, json!({})).await;
        assert!(free["free"] == true && asked["ask_first"] == true, "{accept}: {free} {asked}");
        for v in [&free, &asked] {
            assert_eq!(v["tell_caller"].as_str().unwrap().contains("only counts once"), waits, "{accept}: {v}");
            assert!(!v["tell_caller"].as_str().unwrap().contains('{'), "{v}");
        }
    }
}

/// Asked again twice, and still no clear yes: it is left at that.
#[tokio::test]
async fn nobody_is_asked_the_same_for_ever() {
    let at = next(Weekday::Mon, 10);
    let mut c = Talked::new(&everyday("direct")).await;
    c.says("Lunes a las diez?");
    c.checks(json!({ "start": at })).await;
    for again in [true, true, false] {
        c.says("Eeeh...");
        let v = c.sets(&at, YES()).await;
        assert_eq!((v["ask_first"] == true, v["status"].as_str()), (again, Some("pending_owner_confirmation")), "{v}");
    }
    assert!(c.w.events().is_empty() && c.s.book.outcomes()[0].time_unconfirmed);
}

/// Only who asks when it would suit hears of times and hours; a day that is
/// taken up in the calendar is told apart from one the AI may not set.
#[tokio::test]
async fn times_are_named_to_who_asks_for_them() {
    let mon = next(Weekday::Mon, 10);
    let c = Talked::new(&everyday("hold")).await;
    let v = c.checks(json!({ "when_free": true })).await;
    assert!((1..=3).contains(&v["openings"].as_array().unwrap().len()) && v["hours"].is_array(), "{v}");
    let v = c.checks(json!({ "when_free": true, "date": next(Weekday::Sun, 0)[..10], "period": "afternoon" })).await;
    assert!(!v["openings"].as_array().unwrap().is_empty(), "the days after it: {v}");
    let v = c.checks(json!({ "date": mon[..10] })).await;
    assert!(starts(&v["openings"]).iter().all(|t| t[..10] == mon[..10]) && v.get("hours").is_none(), "{v}");
    c.w.taken(&on(0, 0), &on(9, 0));
    let v = c.checks(json!({ "date": mon[..10] })).await;
    assert!(v["openings"].as_array().unwrap().is_empty() && v["tell_caller"].as_str().unwrap().contains("in the calendar"), "{v}");
}

/// With shop mode on the hours are the hours, as they were.
#[tokio::test]
async fn a_shop_still_names_its_hours_and_other_times() {
    let mut rt = everyday("direct");
    rt.shop_mode = true;
    let c = Talked::new(&rt).await;
    let at = next(Weekday::Sat, 10);
    let v = c.checks(json!({ "start": at })).await;
    assert!(v["free"] == false && v["reason"] == "outside_hours" && !v["alternatives"].as_array().unwrap().is_empty() && v["hours"].is_array(), "{v}");
    assert_eq!(c.sets(&at, YES()).await["error"], "not_available");
    assert!(c.s.book.outcomes().is_empty() && c.s.listens());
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

/// Shop mode: nothing a calendar call is given (rules, notes, tool descriptions
/// and tool answers) names the owner.
#[tokio::test]
async fn shop_no_name_in_what_a_calendar_call_is_told() {
    let w = world("rw").await;
    w.had("direct", &on(20, 10), "Alex").await;
    let now = chrono::Local::now();
    let at = next(Weekday::Mon, 10);
    let mut said = Vec::new();
    for accept in ["hold", "direct"] {
        for style in ["persona", "assistant"] {
            for name in ["Sunny Cafe", ""] {
                let mut rt = everyday(accept);
                rt.owner_name = "王小明".into();
                rt.owner_aliases = vec!["小明哥".into()];
                rt.answer_style = style.into();
                rt.shop_mode = true;
                rt.shop_name = name.into();
                rt.appointment_caller_changes = true;
                let was = locale::set_thread_active(Some(rt.locale_active()));
                let mut s = w.call_with(&rt, CALLER).await;
                for lang in ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "th", "ar", "vi"] {
                    let lang = Lang::parse_any(lang).unwrap();
                    s.set_prompt_lang(Some(lang));
                    for reply in [Reply::Sms, Reply::Call, Reply::None] {
                        s.reply = reply;
                        said.extend([s.prompt_note(now), s.prompt_stub(), s.session_note(now)]);
                        let mut active = rt.locale_active();
                        active.lang = lang;
                        said.extend([prompt_block(reply, &active, now.naive_local(), "+08:00"), prompt_stub(reply, &active), check_back_said(&active, reply)]);
                    }
                }
                said.push(s.declarations(true, true).to_string());
                let mut c = Talked::new(&rt).await;
                c.says("Would Monday at ten work?");
                said.push(c.checks(json!({ "start": at })).await.to_string());
                said.push(c.sets(&at, json!({})).await.to_string());
                c.says("Yes.");
                said.push(c.sets(&at, json!({})).await.to_string());
                locale::set_thread_active(was);
            }
        }
    }
    let wrong: Vec<&String> = said.iter().filter(|s| s.contains("王小明") || s.contains("小明哥")).collect();
    assert!(wrong.is_empty(), "{} of {} name the owner, first: {:#?}", wrong.len(), said.len(), &wrong[..wrong.len().min(3)]);
}