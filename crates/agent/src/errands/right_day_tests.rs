// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A day is put right only where the model can have counted it from another day than
//! theirs; one that is right already, and a word that is no day, stay as they are. And
//! which question the owner sees, and where their answer goes, once the other side has
//! gone on talking.

use super::call_days::{right_days, CallPlace, DayRead};
use super::*;

fn date(m: u32, d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(if m == 1 { 2027 } else { 2026 }, m, d).unwrap()
}

/// It is Thursday the 31st there, and still the 30th in UTC.
fn eve() -> CallPlace {
    CallPlace { now: date(12, 31).and_hms_opt(3, 0, 0), sure: true, bases: vec![date(12, 31), date(12, 30)], asked_on: Some(date(12, 31)), ..Default::default() }
}

/// It is Wednesday the 30th there, and the owner has the 31st already.
fn behind() -> CallPlace {
    CallPlace { now: date(12, 30).and_hms_opt(20, 0, 0), sure: true, bases: vec![date(12, 31)], asked_on: Some(date(12, 31)), ..Default::default() }
}

/// "Friday is full, the day after works": Saturday was turned into Friday, on the card the
/// owner said yes to and in the result.
#[test]
fn a_day_counted_from_another_day_said_day_stays() {
    let mut wrong = Vec::new();
    for (said, day) in [
        ("星期五都滿了，隔天下午三點可以。", date(1, 2)),
        ("周五满了，第二天下午三点可以。", date(1, 2)),
        ("Friday is full, the day after at three works.", date(1, 2)),
        ("We are closed on Friday, the next day at three is fine.", date(1, 2)),
        ("金曜日は満席です。翌日の15時でしたら空いております。", date(1, 2)),
        ("금요일은 꽉 찼고 다음 날 세 시는 됩니다.", date(1, 2)),
        ("El viernes está lleno, al día siguiente a las tres sí.", date(1, 2)),
        ("Vendredi c'est complet, le lendemain à quinze heures c'est possible.", date(1, 2)),
        ("Freitag ist voll, am nächsten Tag um drei geht es.", date(1, 2)),
        ("Sexta-feira está lotado, no dia seguinte às três dá.", date(1, 2)),
        ("วันศุกร์เต็มแล้วค่ะ วันถัดไปบ่ายสามโมงได้ค่ะ", date(1, 2)),
        ("يوم الجمعة محجوز، اليوم التالي الساعة ثلاثة ممكن.", date(1, 2)),
        ("Thứ sáu kín rồi, ngày hôm sau ba giờ được ạ.", date(1, 2)),
        ("В пятницу всё занято, на следующий день в три можно.", date(1, 2)),
        ("Venerdì è pieno, il giorno dopo alle tre va bene.", date(1, 2)),
        ("W piątek nie ma miejsc, następnego dnia o trzeciej jest wolne.", date(1, 2)),
        ("星期五不行，兩天後可以。", date(1, 3)),
        ("Friday is full, two days later is fine.", date(1, 3)),
        ("金曜日は無理ですが、二日後なら大丈夫です。", date(1, 3)),
        ("금요일은 안 되고 이틀 뒤는 됩니다.", date(1, 3)),
        ("El viernes no, dos días después sí.", date(1, 3)),
        ("Freitag geht nicht, zwei Tage später schon.", date(1, 3)),
        ("Vendredi non, deux jours plus tard oui.", date(1, 3)),
        ("วันศุกร์ไม่ได้ อีกสองวันได้ค่ะ", date(1, 3)),
        ("Thứ sáu không được, hai ngày sau thì được.", date(1, 3)),
        ("В пятницу нельзя, через два дня можно.", date(1, 3)),
    ] {
        for (at, place) in [("eve", eve()), ("behind", behind())] {
            let out = place.offer(&json!({"action": "come in", "time_local": format!("{day}T15:00")}), &[said], &[]);
            if out["time_local"] != format!("{day}T15:00") {
                wrong.push(format!("offer, {at}: {said}: {}", out["time_local"]));
            }
            let given = day.and_hms_opt(15, 0, 0).unwrap();
            let shifts = place.shifts(&[said], &[]);
            let read = place.day_agreed(given, said, &[said], &shifts);
            if read != DayRead::At(given) {
                wrong.push(format!("result, {at}: {said}: {read:?}"));
            }
        }
    }
    // Counted from tomorrow, where the owner's day is one ahead of theirs.
    for said in [
        "明天都滿了，隔天三點可以。", "Tomorrow is full, the next day at three works.", "Mañana está lleno, al día siguiente a las tres sí.", "明日は満席です。翌日の15時なら空いております。", "Demain c'est complet, le lendemain à quinze heures oui.",
        "พรุ่งนี้เต็มค่ะ วันถัดไปบ่ายสามโมงได้", "Ngày mai kín rồi, ngày hôm sau ba giờ được ạ.",
    ] {
        let out = behind().offer(&json!({"action": "x", "time_local": "2027-01-01T15:00"}), &[said], &[]);
        if out["time_local"] != "2027-01-01T15:00" {
            wrong.push(format!("tomorrow: {said}: {}", out["time_local"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A day beside the one they named, which counting from another day does not explain.
#[test]
fn only_a_day_counted_from_elsewhere_said_day_is_put_right() {
    // "Friday" for one that is Friday in UTC's count: the model was one day behind.
    for said in ["Freitag um drei passt.", "Friday at three works.", "星期五三點可以。", "El viernes a las tres.", "金曜日の15時でお願いします。", "Vendredi à quinze heures.", "วันศุกร์บ่ายสามโมงได้ค่ะ", "В пятницу в три."] {
        for (written, want) in [("2026-12-31", "2027-01-01"), ("2027-01-01", "2027-01-01"), ("2027-01-02", "2027-01-02"), ("2027-01-03", "2027-01-03")] {
            let out = eve().offer(&json!({"action": "x", "time_local": format!("{written}T15:00")}), &[said], &[]);
            assert_eq!(out["time_local"], format!("{want}T15:00"), "{said}: {written}");
        }
        // Where both count from one day there is nothing to put right.
        let same = CallPlace { bases: vec![date(12, 31)], ..eve() };
        let out = same.offer(&json!({"action": "x", "time_local": "2026-12-31T15:00"}), &[said], &[]);
        assert_eq!(out["time_local"], "2026-12-31T15:00", "{said}");
    }
}

/// "In two days" from the UTC day is tomorrow's date there.
#[test]
fn days_from_now_said_day_are_counted_from_theirs() {
    for said in ["兩天後三點可以。", "In two days at three works.", "二日後の15時でしたら空いております。", "이틀 뒤 세 시는 됩니다.", "Dentro de dos días a las tres.", "Dans deux jours à quinze heures.", "In zwei Tagen um drei passt es.", "Daqui a dois dias às três.", "อีกสองวันบ่ายสามโมงได้ค่ะ", "Hai ngày nữa ba giờ được ạ.", "Через два дня в три."] {
        let out = eve().offer(&json!({"action": "x", "time_local": "2027-01-01T15:00"}), &[said], &[]);
        assert_eq!(out["time_local"], "2027-01-02T15:00", "{said}");
        let out = eve().offer(&json!({"action": "x", "time_local": "2027-01-02T15:00"}), &[said], &[]);
        assert_eq!(out["time_local"], "2027-01-02T15:00", "{said}");
    }
}

/// "Once a week" came out as "twice a week": 週一 is in it.
#[test]
fn a_word_that_is_no_day_said_day_stays() {
    let (sun, mon, tue, thu, fri) = (date(1, 3), date(1, 4), date(1, 5), date(12, 31), date(1, 1));
    let mut wrong = Vec::new();
    for (text, shift, want) in [
        ("每週一次，一次 500 元。", (mon, tue), "每週一次，一次 500 元。"),
        ("每周一次的课程。", (mon, tue), "每周一次的课程。"),
        ("一週一次，週一開始。", (mon, tue), "一週一次，週二開始。"),
        ("一週五天，週五休息。", (fri, date(1, 2)), "一週五天，週六休息。"),
        ("每星期一次", (mon, tue), "每星期一次"),
        ("兩個星期一次", (mon, tue), "兩個星期一次"),
        ("這個星期一下午", (mon, tue), "這個星期二下午"),
        ("週五回診", (fri, date(1, 2)), "週六回診"),
        ("Black Friday sale, come on Friday", (fri, date(1, 2)), "Black Friday sale, come on Saturday"),
        ("Every Friday they close early.", (fri, date(1, 2)), "Every Friday they close early."),
        ("Cierran los lunes; ven el lunes.", (mon, tue), "Cierran los lunes; ven el martes."),
        ("Fermé les lundis, venez lundi.", (mon, tue), "Fermé les lundis, venez mardi."),
        ("Montags zu, komm am Montag.", (mon, tue), "Montags zu, komm am Dienstag."),
        ("Termin am Montagabend", (mon, tue), "Termin am Dienstagabend"),
        ("毎週月曜は休み、月曜の15時です。", (mon, tue), "毎週月曜は休み、火曜の15時です。"),
        ("매주 월요일은 휴무, 월요일 세 시입니다.", (mon, tue), "매주 월요일은 휴무, 화요일 세 시입니다."),
        ("Minggu depan buka, hari Minggu jam 3.", (sun, mon), "Minggu depan buka, hari Senin jam 3."),
        ("Đây là lần thứ hai, hẹn vào thứ hai.", (mon, tue), "Đây là lần thứ hai, hẹn vào thứ ba."),
        ("Tầng thứ năm, hẹn thứ năm.", (thu, fri), "Tầng thứ năm, hẹn thứ sáu."),
        ("ปิดทุกวันจันทร์ นัดวันจันทร์", (mon, tue), "ปิดทุกวันจันทร์ นัดวันอังคาร"),
        ("نحن الاثنين معا، الموعد يوم الاثنين", (mon, tue), "نحن الاثنين معا، الموعد يوم الثلاثاء"),
        ("Room 2026-12-311, on 2026-12-31.", (thu, fri), "Room 2026-12-311, on 2027-01-01."),
    ] {
        let out = right_days(text, &[shift]);
        if out != want {
            wrong.push(format!("{text}: {out}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn call_rig(id: &str) -> (PathBuf, Arc<ErrandStore>, Arc<CallHooks>) {
    let root = std::env::temp_dir().join(format!("bageo-errand-late-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let store = ErrandStore::open(root.join("errands.json"), SimBook::in_memory());
    store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
    let brief = universal::UniversalBrief { revision: 1, task: "x".into(), public_task: "x".into(), asks_first: true, ..Default::default() };
    store.insert(Errand { id: id.into(), task: "x".into(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
    let hooks = store.attach_call(id, "rec-late");
    (root, store, hooks)
}

/// The AI's question `text` with the owner, and the call waiting for it.
fn asks(hooks: &Arc<CallHooks>, text: &str, options: &[&str]) -> tokio::task::JoinHandle<Value> {
    let ticket = hooks.ask_send(&json!({"question": text, "options": options}), Duration::from_secs(40)).unwrap_or_else(|r| panic!("{r}"));
    let hooks = hooks.clone();
    tokio::spawn(async move { hooks.ask_wait(ticket).await })
}

/// They sounded as if they were leaving, went on, and the AI asked something new. The page
/// and the chats had the old question, and the answer to it was lost.
#[tokio::test]
async fn a_new_question_errands_ask_is_not_hidden_behind_the_one_they_left_on() {
    for (i, (first, second, answer)) in [
        ("要包廂嗎？", "生日是哪一天？", "五月三號"),
        ("Do you want a box for it?", "Which floor is it on?", "The third"),
        ("個室にしますか？", "アレルギーはありますか？", "えびです"),
        ("¿Quiere una caja?", "¿En qué piso vive?", "En el tercero"),
        ("Voulez-vous une boîte ?", "C'est à quel étage ?", "Au troisième"),
        ("Möchten Sie eine Schachtel?", "In welchem Stock ist es?", "Im dritten"),
        ("ต้องการกล่องไหมคะ", "อยู่ชั้นไหนคะ", "ชั้นสาม"),
        ("Có lấy hộp không ạ?", "Nhà ở tầng mấy ạ?", "Tầng ba"),
    ].into_iter().enumerate() {
        let id = format!("late-new-{i}");
        let (root, store, hooks) = call_rig(&id);
        let old = asks(&hooks, first, &[]);
        tokio::task::yield_now().await;
        assert!(hooks.close_question());
        old.await.unwrap();
        let shown = |store: &ErrandStore| store.live_view(&id, 0).unwrap()["question"]["id"].clone();
        assert_eq!(shown(&store), "q1", "still theirs to answer");
        let new = asks(&hooks, second, &[]);
        tokio::task::yield_now().await;
        let view = store.live_view(&id, 0).unwrap()["question"].clone();
        assert_eq!((view["id"].as_str(), view["text"].as_str()), (Some("q2"), Some(second)), "{view}");
        assert_eq!(open_question_id(&store, &id).as_deref(), Some("q2"), "{second}");
        assert_eq!(say(&store, &id, answer, open_question_id(&store, &id).as_deref()), Ok(()));
        let heard = new.await.unwrap();
        assert_eq!(heard["answer"], answer, "{second}: {heard}");
        let q = store.get(&id).unwrap().questions;
        // The AI heard it as it was said; what is kept of a date of birth is its mark.
        let kept = if i == 0 { "〔生日〕" } else { answer };
        assert_eq!((q[0].answer.as_deref(), q[1].answer.as_deref()), (None, Some(kept)), "{q:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The answer to the older question, from its button or a page that still shows it, while
/// the call goes on: the AI hears it with what was asked. The same question asked again is
/// answered by it. Neither is lost, nor said to be sent when it was not.
#[tokio::test]
async fn an_answer_to_the_errands_older_question_reaches_the_call() {
    for (i, (first, second, answer)) in [
        ("要包廂嗎？", "生日是哪一天？", "要，謝謝"),
        ("Do you want a box for it?", "Which floor is it on?", "Yes, a small one"),
        ("個室にしますか？", "アレルギーはありますか？", "はい、個室で"),
        ("¿Quiere una caja?", "¿En qué piso vive?", "Sí, una pequeña"),
        ("Voulez-vous une boîte ?", "C'est à quel étage ?", "Oui, une petite"),
        ("ต้องการกล่องไหมคะ", "อยู่ชั้นไหนคะ", "เอากล่องเล็ก"),
        ("Có lấy hộp không ạ?", "Nhà ở tầng mấy ạ?", "Có, hộp nhỏ"),
        ("請問送到哪個地址？", "要幾份？", "幸福路100號"),
    ].into_iter().enumerate() {
        let id = format!("late-old-{i}");
        let (root, store, hooks) = call_rig(&id);
        let _says = hooks.take_says().unwrap();
        let old = asks(&hooks, first, &[]);
        tokio::task::yield_now().await;
        assert!(hooks.close_question());
        old.await.unwrap();
        // Another question is waiting: this one's answer is not its answer.
        let new = asks(&hooks, second, &[]);
        tokio::task::yield_now().await;
        assert_eq!(say(&store, &id, answer, Some("q1")), Ok(()), "{first}");
        assert_eq!(store.live_view(&id, 0).unwrap()["question"]["id"], "q2", "{second}");
        let note = hooks.take_late_answer().expect("for the call");
        assert!(note.contains(answer) && note.contains(first) && !note.contains(second), "{note}");
        assert!(hooks.take_late_answer().is_none() && store.late_answer(&id).is_none(), "once, and heard on the call");
        assert_eq!(say(&store, &id, "3", Some("q2")), Ok(()));
        assert_eq!(new.await.unwrap()["answer"], "3");
        let q = store.get(&id).unwrap().questions;
        let kept = if answer == "幸福路100號" { "〔地址〕" } else { answer };
        assert!(q[0].answer.as_deref() == Some(kept) && !q[0].still_open, "{q:?}");
        // The same words again: one answer is enough, whichever card it is given on.
        let old = asks(&hooks, "OK?", &["A", "B"]);
        tokio::task::yield_now().await;
        assert!(hooks.close_question());
        old.await.unwrap();
        let new = asks(&hooks, "OK?", &["A", "B"]);
        tokio::task::yield_now().await;
        assert_eq!(say(&store, &id, "B", Some("q3")), Ok(()));
        assert_eq!(new.await.unwrap()["answer"], "B");
        assert!(store.live_view(&id, 0).unwrap()["question"].is_null() && hooks.take_late_answer().is_none());
        let q = store.get(&id).unwrap().questions;
        assert!(q[2].answered_by.as_deref() == Some(SUPERSEDED) && !q[2].still_open && q[3].answer.as_deref() == Some("B"), "{q:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// An offer's card from before: their yes approves it where it is still the offer on the
/// table, on the call or when the line has just gone; with another offer made since it is
/// out of date, and the page says so.
#[tokio::test]
async fn a_yes_on_the_errands_older_card_is_for_that_offer_only() {
    let offer = |total: i64| json!({"action": "order", "total": total, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    for case in ["on the call", "hung up", "another offer", "the same offer"] {
        let (root, store, hooks) = call_rig("late-card");
        let _says = hooks.take_says().unwrap();
        let card = |total: i64| {
            let hooks = hooks.clone();
            async move {
                let Some((universal::ProposalVerdict::AskOwner(ask), p)) = hooks.check_proposal(&offer(total)).await else { panic!("asked") };
                let q = hooks.proposal_question(&ask, &p).unwrap();
                let ticket = hooks.ask_send(&q.ask_args(), Duration::from_secs(40)).unwrap_or_else(|r| panic!("{r}"));
                hooks.note_offer(&ticket, &q, &p);
                let waits = hooks.clone();
                (q, p, tokio::spawn(async move { waits.ask_wait(ticket).await }))
            }
        };
        let (q, _, old) = card(51).await;
        tokio::task::yield_now().await;
        assert!(hooks.close_question());
        old.await.unwrap();
        let approved = || store.get("late-card").unwrap().brief.unwrap().commit_guard.owner_approved;
        match case {
            "on the call" => {
                assert_eq!(say(&store, "late-card", &q.accept, Some("q1")), Ok(()));
                let note = hooks.take_late_answer().unwrap();
                assert!(note.contains("agreed to this exact offer") && approved(), "{note}");
            }
            "hung up" => {
                assert_eq!(say(&store, "late-card", &q.accept, Some("q1")), Ok(()));
                store.end_live("late-card");
                assert!(approved() && store.late_answer("late-card").is_some());
            }
            "another offer" => {
                let (_, _, new) = card(60).await;
                tokio::task::yield_now().await;
                assert_eq!(say(&store, "late-card", &q.accept, Some("q1")), Err("question_closed"), "not said to be sent");
                assert!(!approved() && !store.get("late-card").unwrap().questions[0].still_open);
                assert_eq!(open_question_id(&store, "late-card").as_deref(), Some("q2"));
                new.abort();
            }
            _ => {
                let (q2, p2, new) = card(51).await;
                tokio::task::yield_now().await;
                assert_eq!(say(&store, "late-card", &q.accept, Some("q1")), Ok(()));
                let told = hooks.proposal_answer(&q2, &p2, &new.await.unwrap());
                assert_eq!(told["decision"], "owner_approved", "{told}");
                assert!(store.live_view("late-card", 0).unwrap()["question"].is_null());
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Two were open when the line went: both are still the owner's to answer.
#[tokio::test]
async fn both_errands_questions_left_open_can_be_answered() {
    let (root, store, hooks) = call_rig("late-both");
    for text in ["What is the child's birthday?", "Any allergies?"] {
        let waits = asks(&hooks, text, &[]);
        tokio::task::yield_now().await;
        assert!(hooks.close_question());
        waits.await.unwrap();
    }
    store.end_live("late-both");
    for (qid, answer) in [("q2", "None"), ("q1", "May third")] {
        assert_eq!(open_question_id(&store, "late-both").as_deref(), Some(qid));
        assert_eq!(say(&store, "late-both", answer, Some(qid)), Ok(()));
    }
    let q = store.get("late-both").unwrap().questions;
    assert!(q.iter().all(|q| q.answered_by.as_deref() == Some("owner") && !q.still_open), "{q:?}");
    let _ = std::fs::remove_dir_all(&root);
}