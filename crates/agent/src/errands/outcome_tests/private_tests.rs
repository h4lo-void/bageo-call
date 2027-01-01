// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner gives while the call goes on (an address, a date of birth, the
//! number of a document) is for that call alone, however it is given.

use super::*;

/// On the call, with the summary service answering `reply`.
async fn on_call(rig: &mut Rig, id: &str, reply: Value) -> (Arc<CallHooks>, Arc<StdMutex<Vec<String>>>) {
    let seen = Arc::new(StdMutex::new(Vec::new()));
    rig.eff.summary_api_base = stand_in(Replies { summary: reply, review: "{}".into(), review_after: Duration::ZERO, review_finish: "stop" }, seen.clone()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
    let brief = universal::UniversalBrief { revision: 1, task: "訂一份".into(), public_task: "訂一份".into(), ..Default::default() };
    rig.store.insert(Errand { id: id.into(), number: crate::phone_region::routing_example("tw"), task: "訂一份".into(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
    (rig.store.attach_call(id, &format!("rec-{id}")), seen)
}

/// Everywhere errand `id` can be read from while its call goes on.
fn everywhere(rig: &Rig, id: &str, said: &str) -> Vec<(&'static str, String)> {
    let e = rig.store.get(id).unwrap();
    let raw = serde_json::to_vec(&json!({"errands": [e]})).unwrap();
    vec![
        ("the list", errand_json(&e).to_string()),
        ("the record", for_record(&rig.store, Some(id), said)),
        ("a model", for_models(&rig.store, Some(id), "", true, said).unwrap()),
        ("a chat", for_chat(&rig.store, id, said)),
        ("a backup", String::from_utf8(backup_archive_copy(&raw).unwrap().bytes).unwrap()),
        ("the log", crate::log_text::logged(id, said)),
    ]
}

/// The question, the owner's answer, what the AI then says, what must be nowhere,
/// what stays.
const GIVEN: &[(&str, &str, &str, &[&str], &str)] = &[
    ("請問要送到哪裡？", "好，幸福路100號5樓，後門按電鈴，下午三點後都在", "請送到幸福路一百號五樓", &["幸福路", "後門按電鈴"], "下午三點後都在"),
    ("What is the delivery address?", "123 Main St, Apt 4, ring twice. Before 5 pm", "It is 123 Main Street, apartment 4.", &["Main St", "ring twice", "123"], "Before 5 pm"),
    ("お届け先のご住所は？", "さくら町1-2-3 さくらビル301号室です", "さくら町1-2-3です。", &["さくら町", "301"], ""),
    ("배달 주소가 어떻게 되나요?", "행복로 10, 101동 502호", "행복로 10, 101동 502호입니다", &["행복로", "502호"], ""),
    ("¿Cuál es la dirección de entrega?", "La casa azul detrás de la iglesia", "Es la casa azul detrás de la iglesia.", &["casa azul", "iglesia"], ""),
    ("Quelle est votre date de naissance ?", "4 mai 1990", "Il est né le 4 mai 1990.", &["4 mai", "1990"], ""),
    ("Wie ist das Geburtsdatum?", "Ja gern, 04.05.90", "Der 4. Mai 1990.", &["04.05.90", "4. Mai"], "Ja gern"),
    ("Qual é o endereço?", "rua das Palmeiras 30, portão verde", "Rua das Palmeiras 30.", &["Palmeiras", "portão"], ""),
    ("ที่อยู่จัดส่งคือที่ไหน", "25 ถนนสุขใจ", "25 ถนนสุขใจ ค่ะ", &["สุขใจ"], ""),
    ("Ngày sinh của anh ấy?", "ngày 4 tháng 5 năm 1990", "Anh ấy sinh ngày 4 tháng 5 năm 1990.", &["tháng 5", "1990"], ""),
    ("Куда доставить?", "улица Садовая, дом 5, квартира 12", "Улица Садовая, дом 5, квартира 12.", &["Садовая", "квартира 12"], ""),
    ("他們要身分證字號，可以給嗎？", "A123456789", "身分證字號是A123456789", &["A123456789"], ""),
    ("What is your Aadhaar number?", "1234 5678 9012", "It is 1234-5678-9012.", &["1234 5678 9012", "1234-5678-9012"], ""),
];

/// The AI on the call hears it as it was given; nothing else has it, while the call
/// goes on or after it.
#[tokio::test]
async fn an_answer_with_an_address_or_a_birthday_is_for_its_call_alone() {
    for (i, (question, answer, said, secrets, stays)) in GIVEN.iter().enumerate() {
        let mut rig = Rig::new();
        let id = format!("given-{i}");
        let (hooks, seen) = on_call(&mut rig, &id, json!({"outcome": "done", "summary": format!("OK: {said}"), "details": said, "confirmed": {"line": 2, "quote": "OK"}, "accepted": true})).await;
        let ticket = hooks.ask_send(&json!({"question": question}), Duration::from_secs(20)).unwrap_or_else(|r| panic!("{r}"));
        assert_eq!(say(&rig.store, &id, answer, Some(&ticket.qid)), Ok(()), "{question}");
        // Before the AI has said a word of it.
        for (place, text) in everywhere(&rig, &id, said) {
            assert!(secrets.iter().all(|s| !text.contains(s)), "{question}: {place}: {text}");
        }
        let heard = hooks.ask_wait(ticket).await;
        assert_eq!(heard["answer"].as_str(), Some(*answer), "the AI hears it whole");
        let e = rig.store.get(&id).unwrap();
        let kept = e.questions[0].answer.clone().unwrap();
        assert!(secrets.iter().all(|s| !kept.contains(s)) && kept.contains(stays), "{question}: {kept}");
        let id_number = secrets[0].chars().filter(char::is_ascii_digit).count() >= 9;
        assert_eq!(kept.contains('〔'), !id_number, "{kept}");
        for (place, text) in everywhere(&rig, &id, said) {
            assert!(secrets.iter().all(|s| !text.contains(s)), "{question}: {place}: {text}");
        }
        if !id_number {
            // Asked again on the same call, and on a fresh connection of it.
            assert_eq!(hooks.answer_so_far().unwrap()["answer"].as_str(), Some(*answer));
            assert_eq!(hooks.for_history(&format!("接聽：{said}")).unwrap(), format!("接聽：{said}"));
        }
        let dialogue = format!("接聽：{said}\n對方：OK");
        let env = rig.env();
        after_call(&env.cb(), &rig.store, &id, &format!("rec-{id}"), &dialogue, said, true).await;
        let asked = seen.lock().unwrap().join("\n");
        let e = rig.store.get(&id).unwrap();
        let shown_to_them = notice_body(Lang::En, &e, &rig.eff);
        let saved = std::fs::read_to_string(rig.store.path()).unwrap();
        let live = rig.store.live_view(&id, 0).unwrap().to_string();
        for (place, text) in [("the result's request", &asked), ("the notice", &shown_to_them), ("the file", &saved), ("the lines", &live)] {
            assert!(!text.is_empty() && secrets.iter().all(|s| !text.contains(s)), "{question}: {place}: {text}");
        }
        assert!(e.private.is_empty() && e.result.is_some(), "{e:?}");
        assert_eq!(crate::log_text::logged(&id, said), *said, "over: nothing is kept");
    }
}

/// The same where the owner types it by themselves, and where the other side had left.
#[tokio::test]
async fn words_of_their_own_and_a_late_answer_are_kept_apart_too() {
    for (i, (typed, said, secrets, stays)) in [
        ("跟他說送到和平街20號2樓，錢當場付", "請送到和平街二十號二樓", vec!["和平街"], "錢當場付"),
        ("Tell them to deliver to 123 Main St, Apt 4 and take cash", "To 123 Main St, please", vec!["Main St"], "take cash"),
        ("生年月日は平成2年5月4日と伝えて", "平成2年5月4日生まれです", vec!["5月4日"], "と伝えて"),
        ("Dile que nació el 4 de mayo de 1990", "Nació el 4 de mayo de 1990", vec!["4 de mayo"], "Dile"),
        ("Sag ihnen: Lindenweg 3, zweiter Hof", "In den Lindenweg 3", vec!["Lindenweg"], "Sag ihnen"),
        ("Bilang sa kanila, birthday 04/05/90", "May 4, 1990", vec!["04/05/90", "May 4"], "Bilang"),
        ("บอกเขาว่าส่งที่ 25 ถนนสุขใจ", "25 ถนนสุขใจ", vec!["สุขใจ"], "บอกเขา"),
        ("قل لهم العنوان شارع النخيل 12", "شارع النخيل 12", vec!["النخيل"], "قل لهم"),
    ].into_iter().enumerate() {
        let mut rig = Rig::new();
        let id = format!("typed-{i}");
        let (hooks, _) = on_call(&mut rig, &id, json!({"outcome": "done", "summary": "OK"})).await;
        let mut says = hooks.take_says().unwrap();
        assert_eq!(say(&rig.store, &id, typed, None), Ok(()));
        assert_eq!(says.try_recv().ok().as_deref(), Some(typed), "the AI hears it whole");
        let kept = rig.store.get(&id).unwrap().owner_instructions[0].clone();
        assert!(kept.contains(stays) && kept.contains('〔'), "{typed}: {kept}");
        for (place, text) in everywhere(&rig, &id, said) {
            assert!(secrets.iter().all(|s| !text.contains(s)), "{typed}: {place}: {text}");
        }
        // Typed on the phone, the same.
        let by_phone = format!("phone-{i}");
        let (hooks, _) = on_call(&mut rig, &by_phone, json!({"outcome": "done", "summary": "OK"})).await;
        hooks.keep_apart(typed);
        assert!(secrets.iter().all(|s| !for_record(&rig.store, Some(&by_phone), said).contains(s)), "{typed}");
        // Answered when the other side had left.
        let late = format!("late-{i}");
        let (hooks, _) = on_call(&mut rig, &late, json!({"outcome": "done", "summary": "OK"})).await;
        let ticket = hooks.ask_send(&json!({"question": "還有什麼要說的？"}), Duration::from_secs(20)).unwrap_or_else(|r| panic!("{r}"));
        let qid = ticket.qid.clone();
        let waiting = tokio::spawn({
            let hooks = hooks.clone();
            async move { hooks.ask_wait(ticket).await }
        });
        tokio::task::yield_now().await;
        hooks.end_questions();
        waiting.await.unwrap();
        assert_eq!(say(&rig.store, &late, typed, Some(&qid)), Ok(()), "{typed}");
        for (place, text) in everywhere(&rig, &late, said) {
            assert!(secrets.iter().all(|s| !text.contains(s)), "{typed}: late: {place}: {text}");
        }
    }
}

/// The owner cancels on the call and deletes the errand at once: what is then saved of
/// the call still has a mark. A backup in the middle of one leaves its log covered.
#[tokio::test]
async fn an_errand_deleted_on_its_call_and_a_backup_leave_nothing_open() {
    for (i, (question, answer, said, secrets, _)) in GIVEN.iter().enumerate().take(9) {
        let mut rig = Rig::new();
        let id = format!("gone-{i}");
        let (hooks, _) = on_call(&mut rig, &id, json!({"outcome": "done", "summary": "OK"})).await;
        let ticket = hooks.ask_send(&json!({"question": question}), Duration::from_secs(20)).unwrap_or_else(|r| panic!("{r}"));
        say(&rig.store, &id, answer, Some(&ticket.qid)).unwrap();
        hooks.ask_wait(ticket).await;
        rig.store.persist().await;
        backup_archive_copy(&std::fs::read(rig.store.path()).unwrap()).unwrap();
        assert!(secrets.iter().all(|s| !crate::log_text::logged(&id, said).contains(s)), "{question}: after a backup");
        assert!(!rig.store.get(&id).unwrap().private.is_empty());
        let env = rig.env();
        cancel(&env, &id).await.unwrap();
        delete(&env, &id).await.unwrap();
        assert!(rig.store.get(&id).is_none());
        for text in [for_record(&rig.store, Some(&id), said), crate::log_text::logged(&id, said)] {
            assert!(secrets.iter().all(|s| !text.contains(s)), "{question}: deleted: {text}");
        }
        after_call(&env.cb(), &rig.store, &id, &format!("rec-{id}"), said, "", true).await;
        assert!(rig.store.given_for(&id).is_empty() && crate::log_text::logged(&id, said) == *said, "the call is saved: nothing is kept");
    }
}

/// The owner answers after a good result is out and no model can read the call again:
/// the result stands, with their answer.
#[tokio::test]
async fn a_result_is_not_lost_to_a_read_that_failed() {
    // Each waits a while for the answer nobody gives yet: side by side.
    let cases = [
        ("要不要加購賀卡？", "好，加一張", false),
        ("Do you want a gift card with it?", "Yes, one please", false),
        ("カードを付けますか？", "いいえ、やめてください", true),
        ("¿Quiere una tarjeta?", "No, gracias", true),
        ("Möchten Sie eine Karte dazu?", "Ja, passt", false),
        ("ต้องการการ์ดไหม", "ได้เลย", false),
        ("Có cần thiệp không?", "Không cần", true),
    ].into_iter().enumerate().map(|(i, (question, answer, no))| async move {
        let mut rig = Rig::new();
        let id = format!("stands-{i}");
        let (hooks, _) = on_call(&mut rig, &id, json!({"outcome": "done", "summary": "明天十點開門", "details": "週一公休", "confirmed": {"line": 2, "quote": "十點開門"}})).await;
        rig.store.update(&id, |e| {
            let b = e.brief.as_mut().unwrap();
            (b.task, b.public_task, b.only_asks) = ("問幾點開門".into(), "問幾點開門".into(), true);
        });
        let ticket = hooks.ask_send(&json!({"question": question}), Duration::from_secs(40)).unwrap_or_else(|r| panic!("{r}"));
        let qid = ticket.qid.clone();
        let waiting = tokio::spawn({
            let hooks = hooks.clone();
            async move { hooks.ask_wait(ticket).await }
        });
        tokio::task::yield_now().await;
        hooks.end_questions();
        waiting.await.unwrap();
        let record = format!("rec-{id}");
        {
            let env = rig.env();
            after_call(&env.cb(), &rig.store, &id, &record, "接聽：請問明天幾點開門？\n對方：十點開門", "", true).await;
        }
        let first = rig.store.get(&id).unwrap().result.unwrap();
        assert!(!unread(&first) && first.summary.contains("十點開門"), "{first:?}");
        let garbage = Replies { summary: Value::String("quota".into()), review: "{}".into(), review_after: Duration::ZERO, review_finish: "stop" };
        rig.eff.summary_api_base = stand_in(garbage, Arc::default()).await;
        assert_eq!(say(&rig.store, &id, answer, Some(&qid)), Ok(()));
        due(&rig.env()).await;
        let r = rig.store.get(&id).unwrap().result.unwrap();
        assert_eq!((r.summary.as_str(), unread(&r)), (first.summary.as_str(), false), "{question}: {r:?}");
        assert!(r.details.contains("週一公休") && r.details.contains(question) && r.details.contains(answer), "{r:?}");
        assert!(!no || r.outcome != "done", "{answer}: {r:?}");
    });
    futures_util::future::join_all(cases).await;
}

/// The call says the address in other letters than the owner's: what is kept of it has
/// a mark, and the result's model is told to write none.
#[tokio::test]
async fn an_address_said_in_other_letters_is_not_kept() {
    for (i, (address, said, secret)) in [
        ("幸福路100號", "Please bring it to Xingfu Road number 100.", "Xingfu"),
        ("さくら町1-2-3", "Deliver to 3 Sakura Street, please.", "Sakura"),
        ("улица Садовая, дом 5", "Bitte in die Sadowaja Straße 5.", "Sadowaja"),
        ("شارع النخيل 12", "Es en la calle Nakhil 12.", "Nakhil"),
        ("25 ถนนสุขใจ", "It is 25 Sukjai Road.", "Sukjai"),
        ("행복로 10", "C'est au 10 rue Haengbok.", "Haengbok"),
    ].into_iter().enumerate() {
        let mut rig = Rig::new();
        let id = format!("letters-{i}");
        let (_hooks, seen) = on_call(&mut rig, &id, json!({"outcome": "done", "summary": format!("OK. {said}"), "confirmed": {"line": 2, "quote": "OK"}, "accepted": true})).await;
        rig.store.update(&id, |e| e.brief.as_mut().unwrap().task = "送到〔地址〕".into());
        rig.store.replay_address(&id, address);
        assert!(!for_record(&rig.store, Some(&id), said).contains(secret), "{said}");
        let env = rig.env();
        after_call(&env.cb(), &rig.store, &id, &format!("rec-{id}"), &format!("接聽：{said}\n對方：OK"), "", true).await;
        let asked = seen.lock().unwrap().join("\n");
        assert!(!asked.contains(secret) && asked.contains("Never write one out"), "{asked}");
        assert!(!serde_json::to_string(&rig.store.get(&id).unwrap()).unwrap().contains(secret), "{said}");
    }
    // A call that was given none keeps what the other side says of theirs.
    let rig = Rig::new();
    rig.store.insert(Errand { id: "theirs".into(), status: ON_CALL.into(), ..Default::default() });
    assert_eq!(for_record(&rig.store, Some("theirs"), "We are at 12 Elm Street."), "We are at 12 Elm Street.");
}
