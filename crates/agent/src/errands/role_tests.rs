// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand call keeps to its side: the AI calls for the owner, gives only
//! the owner's details it was given, sends the owner a question for any it
//! was not, and the result says only what the other side confirmed. Each case
//! in several languages (Chinese, English, Spanish, Japanese, Korean, Arabic).

use super::*;

/// The owner's name in these cases (a name in Chinese letters: the calls in
/// other letters say it as written only when asked).
const OWNER: &str = "王小明";

/// Where each case calls, and the language its script speaks there.
const PLACES: [(&str, &str); 6] = [("tw", "zh-TW"), ("us", "en"), ("es", "es"), ("jp", "ja"), ("kr", "ko"), ("eg", "ar")];

/// A table for two tomorrow at seven, as an owner writes it in `lang`.
fn booking(lang: &str) -> &'static str {
    match lang {
        "zh-TW" => "幫我訂明天晚上 7 點 2 位",
        "es" => "Resérvame una mesa para dos mañana a las 7 de la tarde",
        "ja" => "明日の夜7時に2名で予約して",
        "ko" => "내일 저녁 7시에 2명 예약해 줘",
        "ar" => "احجز لي طاولة لشخصين غدا الساعة السابعة مساء",
        _ => "Book a table for two tomorrow at 7 pm",
    }
}

struct Rig {
    root: PathBuf,
    store: Arc<ErrandStore>,
    rt: RuntimeSettings,
    eff: Settings,
    http: Client,
    tasks: Arc<TaskStore>,
    calls: Arc<CallStore>,
    control: ControlRegistry,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-errand-role-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut eff = Settings::from_env();
        eff.call_notify = false;
        eff.summary_api_key.clear();
        eff.openrouter_api_key.clear();
        eff.summary_api_base.clear();
        eff.gemini_api_key = "".into();
        eff.trtc_llm_config = "".into();
        eff.public_url = "http://bageo.example/".into();
        let mut rt = RuntimeSettings::from_base(&eff);
        rt.owner_name = OWNER.into();
        rt.language = "zh-TW".into();
        rt.country_code = "886".into();
        rt.errand_identity = "assistant".into();
        rt.sim_languages.clear();
        Rig {
            store: ErrandStore::open(root.join("errands.json"), SimBook::in_memory()),
            tasks: TaskStore::new(root.join("tasks")),
            calls: CallStore::new(root.join("calls"), false, false),
            root,
            rt,
            eff,
            http: Client::new(),
            control: ControlRegistry::default(),
        }
    }

    fn env(&self) -> Env<'_> {
        Env {
            store: &self.store,
            rt: &self.rt,
            settings: &self.eff,
            http: &self.http,
            tasks: &self.tasks,
            control: &self.control,
            calls: &self.calls,
            phones: Vec::new(),
        }
    }

    /// The script of a restaurant booking to a number of `cc` (dialed from a
    /// SIM of that country), with the owner's answers `answers`, and the
    /// language it speaks.
    async fn script(&self, cc: &str, lang: &str, answers: &[(&str, &str)]) -> (String, Lang) {
        let id = format!("role-{cc}");
        let e = Errand {
            id: id.clone(),
            number: crate::phone_region::routing_example(cc),
            name: "Shop".into(),
            task: booking(lang).into(),
            identity: "assistant".into(),
            place_type: "restaurant".into(),
            answers: answers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let script = build_script(&self.env(), &e, cc).await;
        let spoken = self.store.live().get(&id).and_then(|l| l.script_lang).expect("the script's language");
        (script, spoken)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The line of `script` that names a detail of the owner's (`code`,
/// [crate::place_habits::CODES]).
fn detail_line<'a>(script: &'a str, code: &str) -> Option<&'a str> {
    let words = crate::place_habits::code_words(code);
    script.lines().find(|l| l.trim_start().starts_with("- ") && l.contains(words))
}

/// Problem 1 of the 2.7.1 calls: asked for the name the booking goes under,
/// the AI asked the restaurant for it, and then for "Mr Liu's full name". The
/// script names the owner's details as the owner's to give, with the name set;
/// it carries no list of what the other side asks (the AI read it as its own
/// list to ask), and no read-back rule that has the other side say the booking
/// name or the phone number.
#[tokio::test]
async fn role_the_owners_name_is_given_never_asked_of_them() {
    let rig = Rig::new();
    for (cc, lang) in PLACES {
        let (s, spoken) = rig.script(cc, lang, &[]).await;
        assert!(spoken.code().starts_with(lang), "{cc}: speaks {}", spoken.code());
        assert!(!s.contains("They usually ask about") && !s.contains("They may also ask about"), "{cc}: their questions listed as ours:\n{s}");
        let name = detail_line(&s, "name").unwrap_or_else(|| panic!("{cc}: no line for the name it goes under:\n{s}"));
        assert!(name.contains(OWNER), "{cc}: {name}");
        assert!(!s.contains("phone number or the name a booking is under"), "{cc}: the read-back has them say the owner's details:\n{s}");
    }
}

/// Problem 3: the restaurant asked for the owner's phone number, which the
/// owner had not given, and the AI said it had none instead of asking the
/// owner. The script marks it not given and sends it to ask_owner; ask_owner's
/// own description covers such a detail too (it said "only for what is
/// theirs to choose"). A number the owner gave is given, not asked.
#[tokio::test]
async fn role_a_detail_the_owner_did_not_give_goes_to_ask_owner() {
    let rig = Rig::new();
    for (cc, lang) in PLACES {
        let (s, _) = rig.script(cc, lang, &[]).await;
        let phone = detail_line(&s, "phone").unwrap_or_else(|| panic!("{cc}: no line for the phone number:\n{s}"));
        assert!(phone.contains("not given"), "{cc}: {phone}");
        let rule = s.lines().find(|l| l.contains("not given") && l.contains(ASK_OWNER) && !l.trim_start().starts_with("- "));
        assert!(rule.is_some(), "{cc}: what to do with a detail not given:\n{s}");
        let (given, _) = rig.script(cc, lang, &[("phone", "0900 000 000"), ("allergy", "sin gluten"), ("note", "window seat")]).await;
        let phone = detail_line(&given, "phone").unwrap_or_else(|| panic!("{cc}: {given}"));
        assert!(phone.contains("0900 000 000") && !phone.contains("not given"), "{cc}: {phone}");
        // Whatever else the owner added goes on the list as given too.
        assert!(given.contains("- allergies or foods to avoid: sin gluten") && given.contains("- note: window seat"), "{cc}: {given}");
    }
    for as_owner in [false, true] {
        let d = tool_declarations(false, as_owner).to_string();
        assert!(d.contains("not given"), "ask_owner leaves out the details not given: {d}");
    }
}

// ---------------------------------------------------------------- the result

/// A stand-in for the summary service: every request gets `reply` as the
/// model's answer.
async fn summary_stand_in(reply: String) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let body = json!({"choices": [{"message": {"content": reply}}]}).to_string();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                        let want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                        if buf.len() >= p + 4 + want {
                            break;
                        }
                    }
                }
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

/// The result of an errand call to `cc` whose dialogue was `dialogue` (the
/// call record's lines: 對方： the other side, 接聽： the AI) and whose
/// summary model answered `reply`.
async fn result_of(cc: &str, lang: &str, dialogue: &str, reply: Value) -> Outcome {
    let mut rig = Rig::new();
    rig.eff.summary_api_base = summary_stand_in(reply.to_string()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    let id = format!("result-{cc}");
    rig.store.insert(Errand {
        id: id.clone(),
        number: crate::phone_region::routing_example(cc),
        task: booking(lang).into(),
        identity: "assistant".into(),
        status: ON_CALL.into(),
        attempts: 1,
        ..Default::default()
    });
    let env = rig.env();
    after_call(&env.cb(), &rig.store, &id, "rec-role", dialogue, "", true).await;
    rig.store.get(&id).and_then(|e| e.result).expect("a result")
}

fn dialogue(lines: &[(&str, &str)]) -> String {
    lines.iter().map(|(who, text)| format!("{}{text}", if *who == "them" { "對方：" } else { "接聽：" })).collect::<Vec<_>>().join("\n")
}

/// A booking the model called done, with the other side's words it went by
/// (`confirmed`) and what was still to happen (`pending`).
fn done_reply(summary: &str, confirmed: &str, pending: &[&str], follow_up: &str) -> Value {
    json!({
        "outcome": "done",
        "summary": summary,
        "details": summary,
        "follow_up": follow_up,
        "options": [],
        "event": null,
        "unconfirmed": [],
        "pending": pending,
        "confirmed": confirmed,
    })
}

/// One language's lines for the result cases: the AI asking for the table,
/// the other side's garbled answer and the AI's leading question about it; the
/// other side's clear yes; their yes that still waits on a phone number.
struct Lines {
    cc: &'static str,
    lang: &'static str,
    ask: &'static str,
    garbled: &'static str,
    leading: &'static str,
    /// What the leading question put in their mouth.
    claimed: &'static str,
    yes: &'static str,
    held: &'static str,
    /// What is still to happen after `held`.
    left: &'static str,
}

const LINES: [Lines; 6] = [
    Lines {
        cc: "tw",
        lang: "zh-TW",
        ask: "您好，我是助理，想幫忙訂明天晚上七點兩位。",
        garbled: "回",
        leading: "不好意思，請問您剛剛說的是有位子嗎？",
        claimed: "有位子",
        yes: "好的，明天晚上七點兩位幫您訂好了。",
        held: "七點兩位可以先幫您保留，麻煩再打來留電話我們才算訂好。",
        left: "再打電話給店家留電話，訂位才算完成",
    },
    Lines {
        cc: "us",
        lang: "en",
        ask: "Hi, I'm an assistant calling to book a table for two tomorrow at 7 pm.",
        garbled: "uh",
        leading: "Sorry, did you say you have a table?",
        claimed: "you have a table",
        yes: "Sure, two at 7 tomorrow, you're booked.",
        held: "I can hold two at 7, but call us back with a phone number to confirm it.",
        left: "Call the restaurant back with a phone number to confirm the booking",
    },
    Lines {
        cc: "es",
        lang: "es",
        ask: "Hola, soy asistente y llamo para reservar una mesa para dos mañana a las 7.",
        garbled: "eh",
        leading: "Perdone, ¿me dijo que sí hay mesa?",
        claimed: "sí hay mesa",
        yes: "Perfecto, mesa para dos mañana a las 7, queda reservada.",
        held: "Puedo guardarle la mesa de las 7, pero llámenos con un teléfono para confirmarla.",
        left: "Llamar al restaurante con un teléfono para confirmar la reserva",
    },
    Lines {
        cc: "jp",
        lang: "ja",
        ask: "こんにちは、本人に代わってお電話しました。明日の夜7時に2名で予約をお願いしたいです。",
        garbled: "あ",
        leading: "すみません、お席はあるということでしょうか？",
        claimed: "お席はある",
        yes: "はい、明日の夜7時に2名様でご予約承りました。",
        held: "7時2名様で仮押さえしますが、お電話番号をいただいてから確定になります。",
        left: "店に電話して電話番号を伝え、予約を確定させる",
    },
    Lines {
        cc: "kr",
        lang: "ko",
        ask: "안녕하세요, 대신 전화드렸는데요. 내일 저녁 7시에 2명 예약하고 싶습니다.",
        garbled: "어",
        leading: "죄송한데, 자리가 있다고 하신 건가요?",
        claimed: "자리가 있다",
        yes: "네, 내일 저녁 7시 2명 예약됐습니다.",
        held: "7시 2명으로 잡아 둘게요. 그런데 전화번호를 주셔야 확정돼요.",
        left: "가게에 전화해서 전화번호를 알려 주고 예약을 확정하기",
    },
    Lines {
        cc: "eg",
        lang: "ar",
        ask: "مرحبا، أنا مساعد وأتصل لحجز طاولة لشخصين غدا الساعة السابعة.",
        garbled: "آه",
        leading: "عفوا، هل قلت إن هناك طاولة متاحة؟",
        claimed: "هناك طاولة متاحة",
        yes: "تمام، طاولة لشخصين غدا الساعة السابعة، تم الحجز.",
        held: "سأحجز لكم مبدئيا الساعة السابعة، لكن اتصلوا بنا برقم هاتف لتأكيد الحجز.",
        left: "الاتصال بالمطعم وإعطاء رقم هاتف لتأكيد الحجز",
    },
];

/// Problem 2: the other side never said there was a table; the AI's own
/// question said so, and the result called the booking done. Done needs the
/// other side's own words: a "confirmation" that is only the AI's words is
/// not done. A clear yes of theirs still is.
#[tokio::test]
async fn result_what_only_the_ai_said_is_not_done() {
    for l in &LINES {
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.garbled), ("ai", l.leading)]);
        let r = result_of(l.cc, l.lang, &said, done_reply(l.claimed, l.claimed, &[], "")).await;
        assert_ne!(r.outcome, "done", "{}: {r:?}", l.lang);
        assert!(r.event.is_none(), "{}: {r:?}", l.lang);
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.yes)]);
        let r = result_of(l.cc, l.lang, &said, done_reply(l.yes, l.yes, &[], "")).await;
        assert_eq!(r.outcome, "done", "{}: a clear yes of theirs: {r:?}", l.lang);
    }
}

/// Problem 4: the restaurant would hold the table only until someone called
/// back with a phone number; the result said "done" and, under it, that the
/// owner should call back to finish the booking. A step still to take is not
/// done: partly done, with that step in what comes next.
#[tokio::test]
async fn result_a_booking_still_waiting_on_a_call_back_is_not_done() {
    for l in &LINES {
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.held)]);
        let r = result_of(l.cc, l.lang, &said, done_reply(l.held, l.held, &[l.left], "")).await;
        assert_eq!(r.outcome, "partial", "{}: {r:?}", l.lang);
        assert!(r.follow_up.contains(l.left), "{}: {r:?}", l.lang);
    }
}

/// An answer with no `confirmed` field at all (an older or terser summary
/// model): a booking it calls done stays done, and only a step still left
/// lowers it to partly done. A field that is there but empty still means the
/// other side never said so.
#[tokio::test]
async fn result_without_the_confirmed_field_keeps_a_done_unless_a_step_is_left() {
    for l in &LINES {
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.yes)]);
        let mut reply = done_reply(l.yes, "", &[], "");
        reply.as_object_mut().unwrap().remove("confirmed");
        let r = result_of(l.cc, l.lang, &said, reply).await;
        assert_eq!(r.outcome, "done", "{}: no field: {r:?}", l.lang);
        let mut reply = done_reply(l.held, "", &[l.left], "");
        reply.as_object_mut().unwrap().remove("confirmed");
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.held)]);
        let r = result_of(l.cc, l.lang, &said, reply).await;
        assert_eq!(r.outcome, "partial", "{}: no field, a step left: {r:?}", l.lang);
        let said = dialogue(&[("them", "..."), ("ai", l.ask), ("them", l.yes)]);
        let r = result_of(l.cc, l.lang, &said, done_reply(l.yes, "", &[], "")).await;
        assert_eq!(r.outcome, "need_owner", "{}: an empty field: {r:?}", l.lang);
    }
}

/// Their words in full-width figures (７時, ＯＫ) match the model's quote in
/// ordinary ones, and the other way round.
#[test]
fn a_quote_matches_their_words_in_full_or_half_width() {
    assert!(super::said_by_them("7時でOK", "はい、７時でＯＫです。"));
    assert!(super::said_by_them("７：３０", "4人、7:30で大丈夫です"));
    assert!(!super::said_by_them("8:30", "7:30で大丈夫です"));
}