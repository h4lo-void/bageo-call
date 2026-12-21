// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The chat commands end to end: who gets an answer, the confirmation, the
//! limits, what the replies say, and the Telegram bot against a stand-in.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::calls_http::PhoneDevices;
use crate::config::Settings;
use crate::locale::Lang;
use crate::settings_store::SettingsStore;
use crate::tg_inbound::fake_api;

/// An agent's worth of stores for the controller, in a folder of its own: no
/// phones, no Gemini key, no Telegram until a test sets one.
struct Rig {
    root: PathBuf,
    state: CallsState,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-control-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut base = Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.telegram_bot_token = String::new();
        base.telegram_chat_id = String::new();
        base.gemini_api_key = "".into();
        base.calls_ui_token = "console-secret-token".into();
        let state = CallsState {
            settings: base.clone(),
            store: crate::calls::CallStore::new(root.join("calls"), true, false),
            settings_store: SettingsStore::load(base),
            task_store: crate::tasks::TaskStore::new(root.join("tasks")),
            http: reqwest::Client::new(),
            control: crate::callback::ControlRegistry::new(),
            ambience: Arc::new(crate::ambience::AmbienceLibrary::load(&root, 16000)),
            previews: Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
            phones: PhoneDevices::new(),
            contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
            errands: crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory()),
            sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
        };
        let rig = Rig { root, state };
        // The key may come from the environment of the machine running the tests.
        rig.set(json!({"gemini_api_key_clear": true}));
        rig
    }

    /// The environment's bot with commands on in chat 42.
    fn with_env_bot() -> Self {
        let rig = Self::new();
        rig.set(json!({"telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true}));
        rig
    }

    fn set(&self, patch: Value) {
        self.state.settings_store.apply_patch(&patch).unwrap();
    }

    fn controller(&self) -> Arc<Controller> {
        Controller::with(self.state.clone(), CONFIRM_TTL, &crate::preflight::echo_kind_base())
    }

    async fn task(&self, id: &str, summary: &str) -> String {
        let task: crate::tasks::TaskRecord = serde_json::from_value(json!({
            "id": id,
            "created_at": "2026-11-15T10:00:00+08:00",
            "updated_at": "2026-11-15T10:00:00+08:00",
            "call_id": "",
            "serial": "pixel-test",
            "caller_id": "0912345678",
            "status": "pending",
            "intent": "message",
            "summary": summary,
            "transcript": "",
            "reply_method": "other"
        }))
        .unwrap();
        self.state.task_store.create(task).await.unwrap().id
    }

    async fn task_status(&self, id: &str) -> TaskStatus {
        self.state.task_store.get(id).await.unwrap().status
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn from(channel: &str, chat: &str, sender: &str, body: Body) -> Inbound {
    Inbound {
        channel_id: channel.to_string(),
        platform: "telegram".to_string(),
        chat_id: chat.to_string(),
        sender_id: sender.to_string(),
        body,
        message_id: "77".to_string(),
        reply_to_bot: false,
        direct: false,
    }
}

/// The owner (42) writing in chat 42 of the environment's bot.
fn owner(text: &str) -> Inbound {
    from(ENV_TELEGRAM, "42", "42", Body::Text(text.to_string()))
}

fn press(data: &str) -> Inbound {
    from(ENV_TELEGRAM, "42", "42", Body::Button(data.to_string()))
}

/// The text is the same in some language (other tests may switch the notification language).
fn reads_as(text: &str, pick: impl Fn(&'static Words) -> String) -> bool {
    crate::locale::ALL.iter().any(|l| text == crate::locale::for_owner_in(*l, &pick(words(*l))))
}

#[tokio::test]
async fn nothing_is_answered_until_commands_are_on_for_that_very_chat() {
    let rig = Rig::new();
    rig.set(json!({"telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42"}));
    let c = rig.controller();
    assert_eq!(c.handle(&owner("/help")).await, None, "switched off by default");

    rig.set(json!({"telegram_control": true}));
    let help = c.handle(&owner("/help")).await.unwrap();
    assert!(help.text.contains("/errand") && help.text.contains("/calls"), "{}", help.text);

    // Another chat, another platform, a channel that does not exist: silence.
    assert_eq!(c.handle(&from(ENV_TELEGRAM, "43", "43", Body::Text("/help".into()))).await, None);
    let mut discord = owner("/help");
    discord.platform = "discord".into();
    assert_eq!(c.handle(&discord).await, None);
    assert_eq!(c.handle(&from("no-such-channel", "42", "42", Body::Text("/help".into()))).await, None);

    // A sender list narrows the chat down.
    rig.set(json!({"telegram_control_users": ["42", "x/y", "王小明", "42"]}));
    // Entries that are no id are kept as written (they match nobody), so a
    // list of names alone still narrows the chat; repeats go.
    assert_eq!(rig.state.settings_store.snapshot().telegram_control_users, vec!["42".to_string(), "x/y".to_string(), "王小明".to_string()]);
    assert_eq!(c.handle(&from(ENV_TELEGRAM, "42", "99", Body::Text("/help".into()))).await, None);
    assert!(c.handle(&owner("/status")).await.is_some());
}

#[tokio::test]
async fn a_settings_page_channel_takes_commands_only_from_its_own_chat_and_senders() {
    let rig = Rig::new();
    rig.set(json!({"notify_channels": [
        {"kind": "telegram", "name": "Family", "enabled": true, "token": "456:CHANNELTOKEN", "target": "-1001", "control": true, "control_users": ["7", "8"]},
        {"kind": "ntfy", "enabled": true, "target": "calls", "control": true},
    ]}));
    let rt = rig.state.settings_store.snapshot();
    let tg = rt.notify_channels[0].clone();
    assert!(tg.control);
    assert!(!rt.notify_channels[1].control, "no adapter for that kind yet");
    let c = rig.controller();
    assert!(c.handle(&from(&tg.id, "-1001", "7", Body::Text("/help".into()))).await.is_some());
    assert_eq!(c.handle(&from(&tg.id, "-1001", "9", Body::Text("/help".into()))).await, None);
    assert_eq!(c.handle(&from(&tg.id, "-1002", "7", Body::Text("/help".into()))).await, None);
    // Off for notifications: off for commands too.
    let mut off = rt.notify_channels.iter().map(|ch| serde_json::to_value(ch).unwrap()).collect::<Vec<_>>();
    off[0]["enabled"] = json!(false);
    rig.set(json!({ "notify_channels": off }));
    assert_eq!(c.handle(&from(&tg.id, "-1001", "7", Body::Text("/help".into()))).await, None);

    let bots = access::telegram_bots(&rig.state.settings_store.snapshot());
    assert!(bots.is_empty(), "nothing to poll: {bots:?}");
}

#[test]
fn each_bot_is_polled_once_and_a_chat_with_commands_comes_first() {
    let base = Settings::from_env();
    let mut rt = crate::settings_store::RuntimeSettings::from_base(&base);
    rt.telegram_bot_token = "123:ENV".into();
    rt.telegram_chat_id = "42".into();
    rt.telegram_control = false;
    rt.notify_channels = vec![
        crate::notify::Channel { id: "c1".into(), kind: "telegram".into(), enabled: true, token: "123:ENV".into(), target: "42".into(), control: true, ..Default::default() },
        crate::notify::Channel { id: "c2".into(), kind: "telegram".into(), enabled: true, token: "456:OTHER".into(), target: "-5".into(), control: true, ..Default::default() },
        crate::notify::Channel { id: "c3".into(), kind: "telegram".into(), enabled: true, token: "789:QUIET".into(), target: "-6".into(), control: false, ..Default::default() },
    ];
    let bots = access::telegram_bots(&rt);
    assert_eq!(bots.len(), 2, "{bots:?}");
    let env = bots.iter().find(|b| b.token == "123:ENV").unwrap();
    assert!(env.env && env.commands);
    assert_eq!(env.chats[0], ("c1".to_string(), "42".to_string()));
    assert_eq!(env.chats[1], (ENV_TELEGRAM.to_string(), "42".to_string()));
    // The same chat through the same bot gets a question once.
    rt.telegram_control = true;
    let chats = access::command_chats(&rt);
    assert_eq!(chats, vec![(ENV_TELEGRAM.to_string(), "42".to_string()), ("c2".to_string(), "-5".to_string())]);
}

#[tokio::test]
async fn a_flood_of_messages_goes_unanswered_past_the_limit() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"control_commands_per_minute": 3}));
    let c = rig.controller();
    for _ in 0..3 {
        assert!(c.handle(&owner("/help")).await.is_some());
    }
    assert_eq!(c.handle(&owner("/help")).await, None);
    // Another chat has its own count.
    rig.set(json!({"notify_channels": [{"kind": "telegram", "enabled": true, "token": "456:CHANNELTOKEN", "target": "-1001", "control": true}]}));
    let id = rig.state.settings_store.snapshot().notify_channels[0].id.clone();
    assert!(c.handle(&from(&id, "-1001", "7", Body::Text("/help".into()))).await.is_some());
}

#[test]
fn the_limits_count_per_chat_over_their_window() {
    let l = access::Limits::default();
    assert!(l.errand_room("a", 2));
    l.note_errand("a");
    l.note_errand("a");
    assert!(!l.errand_room("a", 2));
    assert!(l.errand_room("b", 2));
    assert!(!l.errand_room("b", 0), "0 = no calls from chats");
    assert!(l.allow_message("a", 1));
    assert!(!l.allow_message("a", 1));
    assert!(l.allow_message("b", 1));
}

#[tokio::test]
async fn a_call_is_checked_before_it_is_offered_and_counts_against_the_hourly_limit() {
    let rig = Rig::with_env_bot();
    // The owner in Taiwan, whatever SIMs other tests have reported: 0912… is a Taiwan mobile number.
    rig.set(json!({"call_notify": false, "country_code": "886"}));
    let c = rig.controller();
    // No phone connected: said at once, nothing to confirm.
    let out = c.handle(&owner("/errand 0912345678 訂明天晚上七點兩位")).await.unwrap();
    assert!(out.buttons.is_empty() && reads_as(&out.text, |w| w.e_no_phone.to_string()), "{}", out.text);
    // Emergency and premium-rate numbers never get that far.
    let out = c.handle(&owner("/errand 110 hello")).await.unwrap();
    assert!(reads_as(&out.text, |w| w.e_not_allowed.to_string()), "{}", out.text);
    // A name that is no contact.
    let out = c.handle(&owner("/errand 王小明 約週六吃飯")).await.unwrap();
    assert!(reads_as(&out.text, |w| words::fmt(w.no_contact, &["王小明"])), "{}", out.text);
    // No calls from chats at all.
    rig.set(json!({"control_errands_per_hour": 0}));
    let out = c.handle(&owner("/errand 0912345678 訂位")).await.unwrap();
    assert!(reads_as(&out.text, |w| words::fmt(w.too_many, &["0"])), "{}", out.text);
    assert!(out.buttons.is_empty());
}

/// "/errand <date time> …": the confirmation says the day (with its weekday),
/// the time and the line picked for it; a yes schedules it; with every line
/// held then, the reply names the errand holding it.
#[tokio::test]
async fn a_call_can_be_scheduled_from_a_chat_on_a_line_free_at_that_time() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886"}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-chat-plan".into(), sink).await;
    rig.state.errands.sims.note("pixel-chat-plan", 1, "tw");
    rig.state.errands.sims.note("pixel-chat-plan", 2, "tw");
    let c = rig.controller();
    let day = chrono::Local::now().date_naive() + chrono::Duration::days(3);
    let at = day.and_hms_opt(8, 0, 0).unwrap();
    let label = crate::errand_plan::when_label(crate::locale::notify_lang(), at, chrono::Local::now().naive_local());
    let ask = c.handle(&owner(&format!("/errand {} 08:00 0223459801 訂4位", day.format("%Y-%m-%d")))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
    assert!(ask.text.contains(&label), "{label}: {}", ask.text);
    assert!(ask.text.contains(&crate::notify::device_label("pixel-chat-plan")), "{}", ask.text);
    let done = c.handle(&press(&ask.buttons[0].data)).await.unwrap();
    let e = rig.state.errands.list().into_iter().find(|e| e.number == "0223459801").unwrap_or_else(|| panic!("{}", done.text));
    assert_eq!((e.status.as_str(), e.redial, e.sub_id_asked), (crate::errands::SCHEDULED, true, Some(1)));
    assert_eq!(e.scheduled().map(|t| t.with_timezone(&chrono::Local).naive_local()), Some(at));
    assert!(done.text.contains(&label), "{}", done.text);
    // The whole phone is held then, its other SIM too: the reply names the errand holding it.
    let held = c.handle(&owner(&format!("/errand {} 08:10 0223459803 訂4位", day.format("%Y-%m-%d")))).await.unwrap();
    assert!(held.buttons.is_empty(), "{}", held.text);
    assert!(held.text.contains("0223459801"), "{}", held.text);
    // A time already past is said at once.
    let past = c.handle(&owner("/errand 2020-01-01 08:00 0223459804 訂位")).await.unwrap();
    assert!(past.buttons.is_empty(), "{}", past.text);
}

/// The chat model's time to call stands; a time is read from the message
/// itself only when the model gave none and the message says it plainly.
#[test]
fn the_models_time_to_call_stands_and_a_plain_one_fills_in() {
    let errand = |when: &str| Action::Errand { target: "0223456789".into(), task: "訂4位".into(), when: when.into(), grab_min: None };
    let read = |a: Action| match a {
        Action::Errand { when, .. } => when,
        other => panic!("{other:?}"),
    };
    // The model's reading wins over the words.
    assert_eq!(read(with_call_time(errand("2026-12-05T09:00"), "12/1 8點幫我打給 0223456789 訂4位")), "2026-12-05T09:00");
    // None from the model: a plain date and time before the call is used…
    let year = chrono::Datelike::year(&chrono::Local::now()) + 1;
    assert_eq!(read(with_call_time(errand(""), &format!("{year}-12-01 08:00 打給 0223456789 訂4位"))), format!("{year}-12-01T08:00"));
    // …but not a weekday, a booking's own time, or a day in words.
    for text in [
        "Next Saturday at 8am call 0223456789",
        "下週六晚上8點打給 0223456789",
        "Book a table for 4 at 7pm tomorrow, call 0223456789",
        "幫我訂明天晚上七點兩位，打給鼎泰豐",
        "El sábado a las 8 llama al 0223456789",
    ] {
        assert_eq!(read(with_call_time(errand(""), text)), "", "{text}");
    }
}

/// A scheduled call asked for through MCP waits for the owner's yes even
/// with `direct`: nothing is set without it.
#[tokio::test]
async fn a_scheduled_call_from_mcp_always_waits_for_the_owner() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886"}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-mcp-plan".into(), sink).await;
    rig.state.errands.sims.note("pixel-mcp-plan", 1, "tw");
    let c = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    let when = (chrono::Local::now() + chrono::Duration::days(2)).format("%Y-%m-%dT%H:%M").to_string();
    let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, "0223459861", "訂4位", &when, None, true, 10).await;
    assert!(!matches!(o, Outcome::ErrandStarted { .. }), "{o:?}");
    assert!(rig.state.errands.list().is_empty(), "nothing set without the owner's yes");
}

/// What an MCP client is told of a scheduled call names the phone only: the
/// number of the owner's SIM is on the owner's card, never in the answer.
#[tokio::test]
async fn an_mcp_client_is_never_told_the_number_of_the_owners_sim() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886"}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-mcp-line".into(), sink).await;
    rig.state.errands.sims.note_list("pixel-mcp-line", &json!([{"sub_id": 1, "country": "tw", "number": "0912345678"}]));
    let c = rig.controller();
    let mut cards = c.subscribe();
    let rt = rig.state.settings_store.snapshot();
    let when = (chrono::Local::now() + chrono::Duration::days(2)).format("%Y-%m-%dT%H:%M").to_string();
    let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, "0223459884", "問營業時間", &when, None, false, 10).await;
    let Outcome::Confirm { summary, .. } = &o else { panic!("{o:?}") };
    assert!(!summary.contains("0912345678"), "{summary}");
    assert!(summary.contains(&crate::notify::device_label("pixel-mcp-line")), "{summary}");
    let told = crate::mcp::call_tool(&c, &rt, "request_call", &json!({"target": "0223459884", "task": "問營業時間", "at": when})).await;
    assert!(!told.to_string().contains("0912345678"), "{told}");
    // The owner's card still names the line with its number.
    let card = cards.try_recv().expect("the owner's card");
    assert!(card.out.text.contains("0912345678"), "{}", card.out.text);
}

/// A reply to the questions on a scheduled call's card never sets it, "yes"
/// in it or not, in any language: the card comes again with the answer under
/// the task, and only a yes there sets it.
#[tokio::test]
async fn a_reply_to_a_scheduled_cards_questions_brings_the_card_again_for_a_yes() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "control_errands_per_hour": 10}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-chat-gaps".into(), sink).await;
    rig.state.errands.sims.note("pixel-chat-gaps", 1, "tw");
    let c = rig.controller();
    let day = (chrono::Local::now().date_naive() + chrono::Duration::days(3)).format("%Y-%m-%d").to_string();
    let reply = |text: &str| {
        let mut m = owner(text);
        m.reply_to_bot = true;
        m
    };
    let answers = [
        ("08:00", "0223459881", "Yes, 2 adults, phone 0912345678"),
        ("10:00", "0223459882", "はい、2名です。電話は0912345678"),
        ("12:00", "0223459883", "Sí, somos 2, teléfono 0912345678"),
    ];
    for (at, number, answer) in answers {
        let set = |rig: &Rig| rig.state.errands.list().into_iter().find(|e| e.number == number);
        let ask = c.handle(&owner(&format!("/errand {day} {at} {number} 訂餐廳 7 點半，不行就 8 點半"))).await.unwrap();
        assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
        let again = c.handle(&reply(answer)).await.unwrap();
        assert!(set(&rig).is_none(), "{answer}: set on a reply");
        assert_eq!(again.buttons.len(), 2, "{answer}: {}", again.text);
        assert_ne!(again.buttons[0].data, ask.buttons[0].data, "{answer}: a new card");
        let shown = again.text.contains(answer) || again.text.contains(&crate::locale::for_owner_in(Lang::ZhTw, answer));
        assert!(shown && again.text.contains("訂餐廳"), "{answer}: {}", again.text);
        // The old card's button is gone; another reply sets nothing either.
        let stale = c.handle(&press(&ask.buttons[0].data)).await.unwrap();
        assert!(reads_as(&stale.text, |w| w.expired.to_string()), "{}", stale.text);
        c.handle(&reply("OK")).await;
        assert!(set(&rig).is_none(), "{answer}: set on a second reply");
        // The yes on the new card sets it, the answer with it.
        let done = c.handle(&press(&again.buttons[0].data)).await.unwrap();
        let e = set(&rig).unwrap_or_else(|| panic!("{answer}: {}", done.text));
        assert_eq!(e.status, crate::errands::SCHEDULED);
        assert!(e.answers.get("note").is_some_and(|n| n.contains("0912345678")), "{answer}: {:?}", e.answers);
    }
}

/// The text holds `pick`'s words in some language (other tests may switch the notification language).
fn says(text: &str, pick: impl Fn(Lang) -> String) -> bool {
    crate::locale::ALL.iter().any(|l| text.contains(&crate::locale::for_owner_in(*l, &pick(*l))))
}

fn grab_line(min: u32) -> impl Fn(Lang) -> String {
    move |l| crate::errand_plan::fill_grab(crate::errand_plan::words(l).grab, min)
}

/// A scheduled call from a chat redials for the minutes the owner wrote
/// ("打 10 分鐘", "keep calling for 45 minutes"), else 30: the card says
/// them, and only the yes sets them. Minutes out of range are said at once.
/// Its questions' card says a reply brings it back for a yes.
#[tokio::test]
async fn a_scheduled_call_from_a_chat_redials_for_the_minutes_the_owner_wrote_once_confirmed() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "control_errands_per_hour": 10}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-chat-grab".into(), sink).await;
    rig.state.errands.sims.note("pixel-chat-grab", 1, "tw");
    let c = rig.controller();
    let day = (chrono::Local::now().date_naive() + chrono::Duration::days(4)).format("%Y-%m-%d").to_string();
    for (at, number, words, min) in [
        ("08:00", "0223459971", "問營業時間，打 10 分鐘", 10),
        ("10:00", "0223459972", "ask the opening hours, keep calling for 45 minutes", 45),
        ("12:00", "0223459973", "問營業時間", 30),
    ] {
        let set = |rig: &Rig| rig.state.errands.list().into_iter().find(|e| e.number == number);
        let ask = c.handle(&owner(&format!("/errand {day} {at} {number} {words}"))).await.unwrap();
        assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
        assert!(says(&ask.text, grab_line(min)), "{min}: {}", ask.text);
        assert!(set(&rig).is_none(), "{min}: nothing set before the yes");
        let done = c.handle(&press(&ask.buttons[0].data)).await.unwrap();
        let e = set(&rig).unwrap_or_else(|| panic!("{min}: {}", done.text));
        assert_eq!((e.status.as_str(), e.redial, e.grab_min), (crate::errands::SCHEDULED, true, min));
    }
    // Minutes out of range: said at once, no card.
    let out = c.handle(&owner(&format!("/errand {day} 14:00 0223459974 問營業時間，打 200 分鐘"))).await.unwrap();
    assert!(out.buttons.is_empty(), "{}", out.text);
    assert!(says(&out.text, |l| crate::errand_plan::error_text(l, "bad_grab_min").unwrap()), "{}", out.text);
    // A scheduled call with questions: its card says the reply comes back for a yes.
    let gaps = c.handle(&owner(&format!("/errand {day} 16:00 0223459975 訂餐廳 7 點半，打 15 分鐘"))).await.unwrap();
    assert_eq!(gaps.buttons.len(), 2, "{}", gaps.text);
    let tail = |l: Lang| crate::preflight::card_text_for(l, &[], true).lines().last().unwrap().to_string();
    assert!(says(&gaps.text, tail), "{}", gaps.text);
    assert!(says(&gaps.text, grab_line(15)), "{}", gaps.text);
    // A call now's card with questions says the reply sends it.
    let now_tail = |l: Lang| crate::preflight::card_text_for(l, &[], false).lines().last().unwrap().to_string();
    let now = c.handle(&owner("/errand 0223459976 訂餐廳 7 點半")).await.unwrap();
    assert!(says(&now.text, now_tail) && !says(&now.text, tail), "{}", now.text);
}

/// MCP's request_call takes `grab_minutes` with `at`: a whole number from 1
/// to 120 (else `bad_grab_min`), never without a time (`grab_needs_time`);
/// the owner's card says them and the yes sets them.
#[tokio::test]
async fn mcp_grab_minutes_are_checked_shown_on_the_card_and_set_on_the_yes() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "mcp_calls": "confirm", "mcp_errands_per_hour": 20, "control_errands_per_hour": 10}));
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-mcp-grab".into(), sink).await;
    rig.state.errands.sims.note("pixel-mcp-grab", 1, "tw");
    let c = rig.controller();
    let mut cards = c.subscribe();
    let rt = rig.state.settings_store.snapshot();
    let when = (chrono::Local::now() + chrono::Duration::days(5)).format("%Y-%m-%dT%H:%M").to_string();
    let call = |args: Value| {
        let (c, rt) = (c.clone(), rt.clone());
        async move { crate::mcp::call_tool(&c, &rt, "request_call", &args).await }
    };
    for bad in [json!(0), json!(121), json!(10.5), json!("30"), json!(-5)] {
        let r = call(json!({"target": "0223459981", "task": "問營業時間", "at": when, "grab_minutes": bad})).await;
        assert_eq!((r["isError"].clone(), r["structuredContent"]["code"].clone()), (json!(true), json!("bad_grab_min")), "{bad}");
    }
    let r = call(json!({"target": "0223459981", "task": "問營業時間", "grab_minutes": 30})).await;
    assert_eq!(r["structuredContent"]["code"], "grab_needs_time");
    assert!(cards.try_recv().is_err(), "no card for a refused request");
    let r = call(json!({"target": "0223459981", "task": "問營業時間", "at": when, "grab_minutes": 45})).await;
    assert_eq!(r["structuredContent"]["kind"], "confirm", "{r}");
    assert!(says(r["structuredContent"]["summary"].as_str().unwrap_or(""), grab_line(45)), "{r}");
    let card = cards.try_recv().expect("the owner's card");
    assert!(says(&card.out.text, grab_line(45)), "{}", card.out.text);
    assert!(rig.state.errands.list().is_empty(), "nothing set before the yes");
    c.handle(&press(&card.out.buttons[0].data)).await.unwrap();
    let e = rig.state.errands.list().into_iter().find(|e| e.number == "0223459981").expect("set on the yes");
    assert_eq!((e.status.as_str(), e.grab_min), (crate::errands::SCHEDULED, 45));
    // The tool says what it takes.
    let tools = crate::mcp::tools(&rt);
    let rc = tools.iter().find(|t| t["name"] == "request_call").unwrap();
    assert_eq!(rc["inputSchema"]["properties"]["grab_minutes"]["maximum"], 120);
}

#[tokio::test]
async fn a_to_do_is_decided_only_after_one_yes_from_the_one_who_asked() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let id = rig.task("task-chat-1", "王小明想改約時間").await;

    // Asked, then dropped with 2: nothing happens.
    let ask = c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
    assert!(ask.text.contains("王小明想改約時間"), "{}", ask.text);
    let dropped = c.handle(&owner("2")).await.unwrap();
    assert!(reads_as(&dropped.text, |w| w.dropped.to_string()), "{}", dropped.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));

    // The list number works too; an old button and another member do nothing.
    let listed = c.handle(&owner("/tasks")).await.unwrap();
    assert!(listed.text.contains("1. "), "{}", listed.text);
    let ask = c.handle(&owner("/ignore 1")).await.unwrap();
    let yes = ask.buttons[0].data.clone();
    assert!(yes.starts_with("k:") && yes.ends_with(":y") && yes.len() <= BUTTON_DATA_MAX, "{yes}");
    let stale = c.handle(&press("k:ZZZZZZ:y")).await.unwrap();
    assert!(reads_as(&stale.text, |w| w.expired.to_string()), "{}", stale.text);
    let other = c.handle(&from(ENV_TELEGRAM, "42", "43", Body::Button(yes.clone()))).await.unwrap();
    assert!(reads_as(&other.text, |w| w.expired.to_string()));
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));

    // The owner's yes: done once, the question message edited.
    let done = c.handle(&press(&yes)).await.unwrap();
    assert_eq!(done.edit.as_deref(), Some("77"));
    assert!(done.buttons.is_empty());
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Ignored));
    let again = c.handle(&press(&yes)).await.unwrap();
    assert!(reads_as(&again.text, |w| w.expired.to_string()), "{}", again.text);
}

#[tokio::test]
async fn a_confirmation_left_too_long_does_nothing() {
    let rig = Rig::with_env_bot();
    let c = Controller::with(rig.state.clone(), Duration::ZERO, nlu::GEMINI_BASE);
    let id = rig.task("task-chat-2", "回電給王小明").await;
    let ask = c.handle(&owner(&format!("/confirm {id}"))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2);
    tokio::time::sleep(Duration::from_millis(5)).await;
    let late = c.handle(&owner("1")).await.unwrap();
    assert!(reads_as(&late.text, |w| w.expired.to_string()), "{}", late.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));
}

#[tokio::test]
async fn free_text_without_a_gemini_key_gets_the_short_hint() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let out = c.handle(&owner("昨天有誰打來")).await.unwrap();
    assert!(reads_as(&out.text, |w| w.hint.to_string()), "{}", out.text);
    let out = c.handle(&owner("/weather")).await.unwrap();
    assert!(reads_as(&out.text, |w| w.hint.to_string()), "{}", out.text);
    let out = c.handle(&owner("/call")).await.unwrap();
    assert!(reads_as(&out.text, |w| words::fmt(w.usage, &[&words::usage_line(w, "call")])), "{}", out.text);
}

#[tokio::test]
async fn free_text_goes_through_the_model_and_still_waits_for_the_owners_yes() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"gemini_api_key": "test-gemini-key"}));
    let id = rig.task("task-chat-3", "王小明想改約時間").await;
    let model = json!({"candidates": [{"content": {"parts": [{"text": json!({"action": "ignore", "ref": id}).to_string()}]}}]});
    let (base, seen) = fake_api::serve(vec![("gemini-flash-lite-latest:generateContent", model.to_string())]).await;
    let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &base);
    let out = c.handle(&owner("把王小明那件待辦忽略掉")).await.unwrap();
    assert_eq!(out.buttons.len(), 2, "{}", out.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));
    let sent = fake_api::sent(&seen, "gemini-flash-lite-latest:generateContent");
    let user = sent[0]["contents"][0]["parts"][0]["text"].as_str().unwrap().to_string();
    assert!(user.ends_with("把王小明那件待辦忽略掉"), "{user}");
}

#[test]
fn replies_never_carry_a_key_or_a_token() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"gemini_api_key": "AIzaTESTKEY123", "notify_channels": [{"kind": "telegram", "enabled": true, "token": "456:CHANNELTOKEN", "target": "-1001"}]}));
    let c = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    let out = c.scrub(
        &rt,
        Outbound {
            text: "123:TESTTOKEN AIzaTESTKEY123 456:CHANNELTOKEN console-secret-token ok".into(),
            buttons: vec![Button { label: "AIzaTESTKEY123".into(), data: "x".into() }],
            edit: None,
        },
    );
    assert_eq!(out.text, "••• ••• ••• ••• ok");
    assert_eq!(out.buttons[0].label, "•••");
}

#[test]
fn every_result_reads_in_traditional_chinese_and_english() {
    let call = CallLine { id: "c1".into(), when: "11/14 20:31".into(), who: "王小明".into(), number: "0912345678".into(), summary: "問明天的訂位".into() };
    let errand = ErrandLine { id: "e1".into(), who: String::new(), number: "0223456789".into(), status: "dialing".into(), state: "撥號中".into() };
    let cases: Vec<(Outcome, &str, &str)> = vec![
        (Outcome::Calls { calls: vec![call.clone()] }, "通話紀錄\n1. 11/14 20:31 · 王小明 (0912345678) · 問明天的訂位", "Calls\n1. 11/14 20:31 · 王小明 (0912345678) · 問明天的訂位"),
        (Outcome::Calls { calls: vec![] }, "沒有符合的通話。", "No calls match."),
        (
            Outcome::Call { call: CallDetail { id: "c1".into(), when: "11/14 20:31".into(), who: String::new(), number: String::new(), summary: "推銷貸款".into(), transcript: "對方：您好".into(), link: "http://bageo.example/calls/#call=c1".into() } },
            "11/14 20:31 · 未顯示號碼\n\n摘要\n推銷貸款\n\n逐字稿節錄\n對方：您好\n\n在控制台打開: http://bageo.example/calls/#call=c1",
            "11/14 20:31 · Hidden number\n\nSummary\n推銷貸款\n\nTranscript (excerpt)\n對方：您好\n\nOpen in the console: http://bageo.example/calls/#call=c1",
        ),
        (
            Outcome::Status { version: "1.0.0".into(), phones: vec![PhoneLine { serial: "p1".into(), label: "Pixel 9".into(), connected: true, mode: "normal".into(), in_call: true }], live_calls: 1 },
            "Bageo 1.0.0\n進行中的通話：1\n\n手機\n1. Pixel 9 — 一般手機 · 通話中",
            "Bageo 1.0.0\nCalls in progress: 1\n\nPhones\n1. Pixel 9 — normal phone · in a call",
        ),
        (Outcome::ErrandStarted { errand: errand.clone() }, "AI 代打 0223456789：撥號中", "AI call to 0223456789: 撥號中"),
        (Outcome::Errands { errands: vec![] }, "還沒有 AI 代打的電話。", "No AI calls yet."),
        (Outcome::ModeFailed { phone: "Pixel 7a".into(), reason: "in_call".into() }, "Pixel 7a 沒有切換：手機通話中", "Pixel 7a was not switched: it is in a call"),
        (Outcome::ModeSet { phone: "Pixel 7a".into(), mode: "ai".into() }, "Pixel 7a：AI 接聽", "Pixel 7a: AI answers"),
        (Outcome::TooMany { limit: 5 }, "每小時上限 5 通，請稍後再試或改用控制台。", "Hourly limit (5 calls) reached. Try later or use the console."),
        (Outcome::Failed { code: "not_allowed".into() }, "緊急、短碼和加值付費號碼一律不撥。", "Emergency, short and premium-rate numbers are never dialed."),
        (Outcome::Failed { code: "weird".into() }, "沒有成功（weird）。", "That didn't work (weird)."),
        (Outcome::Contacts { contacts: vec![ContactLine { name: "王小明".into(), phones: vec!["0912345678".into()] }] }, "聯絡人\n1. 王小明 — 0912345678", "Contacts\n1. 王小明 — 0912345678"),
        (Outcome::Confirm { code: "AB12CD".into(), summary: "把 Pixel 9 切到「一般手機」？".into() }, "把 Pixel 9 切到「一般手機」？\n\n2 分鐘內回 1 執行、2 取消（AB12CD）。", "把 Pixel 9 切到「一般手機」？\n\nReply 1 to go ahead, 2 to drop (AB12CD, 2 min)."),
    ];
    for (o, zh, en) in cases {
        assert_eq!(words::render(&o, words(Lang::ZhTw)), zh, "{o:?}");
        assert_eq!(words::render(&o, words(Lang::En)), en, "{o:?}");
    }
    assert_eq!(words::ask_errand(words(Lang::ZhTw), "", "0912345678", "訂位"), "讓 AI 打給 0912345678：\n訂位");
    assert_eq!(words::ask_errand(words(Lang::En), "王小明", "0912345678", "book"), "Have the AI call 王小明 (0912345678) to:\n book".replace("\n ", "\n"));
    assert_eq!(words::ask_mode(words(Lang::En), "Pixel 9", "normal"), "Switch Pixel 9 to “normal phone”?");
    let help = words::render(&Outcome::Help, words(Lang::En));
    assert!(help.contains("/errand <number or contact> <what to get done> — Have the AI make a call for you"), "{help}");
    assert!(help.contains("CHAT_COMMANDS.md"), "{help}");
    assert!(!help.contains("\n/block "), "{help}");
}

/// A store name that itself says `{when}` is written as it is. Two
/// `.replace` calls would turn the name into the time.
#[test]
fn a_store_name_that_contains_a_placeholder_is_left_as_written() {
    let o = Outcome::LineHeld { code: "line_taken".into(), who: "店家 {when}".into(), when: "2027-01-04 08:00".into() };
    let text = words::render(&o, words(Lang::ZhTw));
    assert!(text.contains("店家 {when}"), "{text}");
    assert_eq!(text.matches("2027-01-04 08:00").count(), 1, "{text}");
}

#[test]
fn every_language_has_a_menu_telegram_takes() {
    for lang in crate::locale::ALL {
        let w = words(lang);
        for (command, what) in words::menu(w) {
            assert!(command.len() <= 32 && command.chars().all(|c| c.is_ascii_lowercase()), "{command}");
            assert!(!what.trim().is_empty() && what.chars().count() <= 256, "{lang:?} {command}");
        }
        for t in [w.usage, w.live, w.started, w.cancelled, w.mode_done, w.mode_failed, w.confirm_how, w.too_many, w.not_found, w.no_contact, w.many_contacts, w.failed, w.question_how] {
            assert!(t.contains("{1}"), "{lang:?}: {t}");
        }
        assert!(!w.untranslated.trim().is_empty() && !w.untranslated.contains('{'), "{lang:?}: {}", w.untranslated);
        let more = format!("{}{}", w.help_more, w.help_url);
        assert!(!more.trim().is_empty() && w.help_url.contains("CHAT_COMMANDS.md") && !w.help_more.contains("http"), "{lang:?}: {more}");
        assert!(w.ask_errand.contains("{2}") && w.question.contains("{2}"), "{lang:?}");
        assert!(w.confirm_how.contains('1') && w.confirm_how.contains('2'), "{lang:?}: the typed 1 and 2 stay digits: {}", w.confirm_how);
    }
}

#[tokio::test]
async fn the_ais_question_reaches_the_command_chat_and_a_late_press_is_too_late() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let q = crate::errands::OwnerQuestion {
        errand_id: "e0123456789abcdef".into(),
        question_id: "q1".into(),
        who: "王小明".into(),
        text: "對方問七點還是八點？".into(),
        options: vec!["七點".into(), "八點".into()],
        original: String::new(),
        untranslated: false,
        wait: Duration::from_secs(40),
    };
    let hook = c.question_hook();
    assert!(!hook(&q), "nobody listens: the AI does not wait");
    let mut rx = c.subscribe();
    assert!(hook(&q));
    let push = rx.try_recv().unwrap();
    assert_eq!((push.channel_id.as_str(), push.chat_id.as_str()), (ENV_TELEGRAM, "42"));
    assert!(push.out.text.contains("對方問七點還是八點？") && push.out.text.contains("40"), "{}", push.out.text);
    assert_eq!(push.out.buttons[1].data, "q:e0123456789abcdef:q1:1");
    // Its translation comes once more, the words as the AI asked under it, the
    // same buttons for the same question.
    let translated = crate::errands::OwnerQuestion { original: "7時と8時、どちらがよろしいですか？".into(), wait: Duration::from_secs(31), ..q.clone() };
    assert!(hook(&translated));
    let again = rx.try_recv().unwrap();
    assert!(again.out.text.contains("對方問七點還是八點？") && again.out.text.contains("7時と8時、どちらがよろしいですか？") && again.out.text.contains("31"), "{}", again.out.text);
    assert!(!push.out.text.contains("7時と8時"), "{}", push.out.text);
    assert_eq!(again.out.buttons.iter().map(|b| b.data.as_str()).collect::<Vec<_>>(), ["q:e0123456789abcdef:q1:0", "q:e0123456789abcdef:q1:1"]);
    // Not translated: the mark is its own first line, in the owner's language, not inside the question.
    let marked = crate::errands::OwnerQuestion {
        untranslated: true,
        text: "個室は追加料金がかかりますが、よろしいですか？".into(),
        original: String::new(),
        options: vec![],
        ..q.clone()
    };
    assert!(hook(&marked));
    let raw = rx.try_recv().unwrap();
    let mark = words(crate::locale::notify_lang()).untranslated;
    assert_eq!(raw.out.text.lines().next(), Some(mark), "{}", raw.out.text);
    assert!(raw.out.text.contains("個室は追加料金がかかりますが、よろしいですか？"), "{}", raw.out.text);
    assert!(!push.out.text.contains(mark), "{}", push.out.text);
    // The errand is gone (or its question closed): the press says so.
    let late = c.handle(&press("q:e0123456789abcdef:q1:1")).await.unwrap();
    assert!(!late.text.is_empty());
    let wrong = c.handle(&press("q:e0123456789abcdef:q9:0")).await.unwrap();
    assert!(reads_as(&wrong.text, |w| w.closed.to_string()), "{}", wrong.text);
    // Commands off: no question goes out.
    rig.set(json!({"telegram_control": false}));
    assert!(!hook(&q));
}

#[test]
fn old_settings_files_load_with_commands_off_and_the_page_never_sees_a_token() {
    let rig = Rig::new();
    let file = rig.root.join("config").join("settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        r#"{"notify_channels":[{"id":"a1","kind":"telegram","name":"Me","enabled":true,"url":"","token":"456:OLDTOKEN","target":"42"}],"errand_identity":"owner"}"#,
    )
    .unwrap();
    let store = SettingsStore::load(rig.state.settings.clone());
    let rt = store.snapshot();
    assert_eq!(rt.errand_identity, "owner");
    assert!(!rt.notify_channels[0].control && rt.notify_channels[0].control_users.is_empty());
    assert!(!rt.telegram_control);
    assert_eq!((rt.control_errands_per_hour, rt.control_commands_per_minute), (5, 20));
    let page = store.masked_json();
    assert_eq!(page["notify_channels"][0]["control"], false);
    assert!(!page.to_string().contains("456:OLDTOKEN"));
    // A row coming back from the page keeps its token and takes the switch.
    let saved = store
        .apply_patch(&json!({"notify_channels": [{"id": "a1", "kind": "telegram", "enabled": true, "token": "", "target": "42", "control": true, "control_users": ["42"]}], "control_errands_per_hour": 99}))
        .unwrap();
    assert_eq!(saved.notify_channels[0].token, "456:OLDTOKEN");
    assert!(saved.notify_channels[0].control);
    assert_eq!(saved.control_errands_per_hour, 30);
}

#[tokio::test]
async fn the_telegram_bot_answers_its_chat_and_hands_card_presses_on() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let updates = json!({"ok": true, "result": [
        {"update_id": 1, "message": {"message_id": 5, "from": {"id": 42}, "chat": {"id": 42, "type": "private"}, "text": "/help"}},
        {"update_id": 2, "message": {"message_id": 6, "from": {"id": 66}, "chat": {"id": 66, "type": "private"}, "text": "/help"}},
        {"update_id": 3, "callback_query": {"id": "cb", "from": {"id": 42}, "data": "t:task-9:i", "message": {"message_id": 8, "chat": {"id": 42}}}},
    ]});
    let me = json!({"ok": true, "result": {"id": 123, "is_bot": true, "username": "bageo_test_bot"}});
    let (api, seen) = fake_api::serve(vec![("getMe", me.to_string()), ("getUpdates", updates.to_string())]).await;
    let bot = access::telegram_bots(&rig.state.settings_store.snapshot()).remove(0);
    let (cards, mut card_rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(telegram::run_bot(c, reqwest::Client::new(), api, bot, cards));
    let card = tokio::time::timeout(Duration::from_secs(5), card_rx.recv()).await.unwrap().unwrap();
    assert_eq!((card.task_id.as_str(), card.confirm), ("task-9", false));
    let mut replies = Vec::new();
    for _ in 0..50 {
        replies = fake_api::sent(&seen, "sendMessage");
        if !replies.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    task.abort();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0]["chat_id"], "42");
    assert!(replies[0]["text"].as_str().unwrap().contains("/errand"));
    assert_eq!(fake_api::sent(&seen, "setMyCommands")[0]["commands"].as_array().unwrap().len(), command::COMMANDS.len());
}
// ---- Acceptance review (correctness): edge cases of the confirmation and the questions.

#[tokio::test]
async fn review_a_yes_after_the_web_decided_the_to_do_does_not_undo_it() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let id = rig.task("task-review-1", "王小明想改約時間").await;
    let ask = c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
    // Meanwhile the owner accepts it on the web console (it now waits for the phone).
    rig.state.task_store.update_status(&id, TaskStatus::Confirmed).await.unwrap();
    let late = c.handle(&owner("1")).await.unwrap();
    assert!(
        matches!(rig.task_status(&id).await, TaskStatus::Confirmed),
        "the chat's yes to a pending to-do overrode the web console's decision: {}",
        late.text
    );
}

#[tokio::test]
async fn review_a_typed_1_from_another_member_leaves_the_owners_confirmation_waiting() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let id = rig.task("task-review-2", "回電給王小明").await;
    let ask = c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
    let other = c.handle(&from(ENV_TELEGRAM, "42", "43", Body::Text("1".into()))).await.unwrap();
    assert!(reads_as(&other.text, |w| w.expired.to_string()), "{}", other.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));
    // The owner's typed 1 works like the button (a new message, no edit).
    let done = c.handle(&owner("1")).await.unwrap();
    assert!(done.edit.is_none());
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Ignored), "{}", done.text);
}

#[test]
fn review_a_long_reply_is_cut_to_4000_characters() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    let out = c.scrub(&rt, Outbound { text: "字".repeat(5000), buttons: vec![], edit: None });
    assert_eq!(out.text.chars().count(), 4000);
    assert!(out.text.ends_with('…'));
}

#[tokio::test]
async fn review_a_question_is_not_counted_as_sent_to_a_chat_no_bot_can_reach() {
    let rig = Rig::new();
    rig.set(json!({
        "telegram_bot_token": "123:TESTTOKEN",
        "telegram_chat_id": "42",
        "notify_channels": [{"kind": "telegram", "enabled": true, "token": "", "target": "-1001", "control": true}],
    }));
    let rt = rig.state.settings_store.snapshot();
    assert!(rt.notify_channels[0].control, "{:?}", rt.notify_channels);
    let bots = access::telegram_bots(&rt);
    assert!(bots.iter().all(|b| b.chats.iter().all(|(_, chat)| chat != "-1001")), "no bot serves that chat: {bots:?}");
    let c = rig.controller();
    // The environment's bot is polled for its to-do cards, so a receiver exists.
    let _env_bot = c.subscribe();
    let q = crate::errands::OwnerQuestion {
        errand_id: "e0123456789abcdef".into(),
        question_id: "q1".into(),
        who: "王小明".into(),
        text: "七點還是八點？".into(),
        options: vec![],
        original: String::new(),
        untranslated: false,
        wait: Duration::from_secs(40),
    };
    assert!(!(c.question_hook())(&q), "the AI would wait 40 s on the phone for an answer no chat can give");
}

/// The fixed word is Bageo (UI_TEXT_RULES), in every language.
#[test]
fn the_status_texts_say_bageo_and_not_the_agent() {
    for lang in crate::locale::ALL {
        let w = words(lang);
        for t in w.menu.iter().map(|(_, what)| *what).chain([w.no_phones]) {
            let low = t.to_lowercase();
            assert!(!low.contains("agent") && !t.contains("エージェント") && !t.contains("에이전트"), "{lang:?}: {t}");
        }
        assert!(w.no_phones.contains("Bageo"), "{lang:?}: {}", w.no_phones);
        let status = w.menu.iter().map(|(_, what)| *what).find(|what| what.contains("Bageo"));
        assert!(status.is_some(), "{lang:?}: the status line names Bageo");
    }
}

#[test]
fn words_fmt_does_not_reexpand_placeholders_inside_earlier_arguments() {
    assert_eq!(words::fmt("{1}: {2}", &["literal {2}", "real"]), "literal {2}: real");
}

/// Nine languages, each in its own words, and none of them a longer sentence.
#[test]
fn every_language_asks_for_the_button_and_yes_no_are_whole_words() {
    let mut seen = std::collections::HashSet::new();
    for lang in crate::locale::ALL {
        let w = words(lang);
        assert!(!w.use_button.trim().is_empty() && w.use_button.chars().count() <= 80, "{lang:?}: {}", w.use_button);
        assert!(!w.finish_first.trim().is_empty() && w.finish_first.chars().count() <= 80, "{lang:?}: {}", w.finish_first);
        let low = format!("{} {}", w.use_button, w.finish_first).to_lowercase();
        assert!(!low.contains("mcp"), "{lang:?}: {low}");
        assert!(seen.insert(w.use_button), "same words twice: {}", w.use_button);
        assert!(seen.insert(w.finish_first), "same words twice: {}", w.finish_first);
    }
    assert_eq!(words::typed_yes_no("1"), Some(true));
    assert_eq!(words::typed_yes_no("２"), Some(false));
    assert_eq!(words::typed_yes_no("是"), Some(true));
    assert_eq!(words::typed_yes_no("否"), Some(false));
    assert_eq!(words::typed_yes_no("はい"), Some(true));
    assert_eq!(words::typed_yes_no("Sí"), Some(true));
    assert_eq!(words::typed_yes_no("Nein"), Some(false));
    assert_eq!(words::typed_yes_no("Oui"), Some(true));
    assert_eq!(words::typed_yes_no("não"), Some(false));
    assert_eq!(words::typed_yes_no("Go ahead"), Some(true));
    assert_eq!(words::typed_yes_no("是的，兩位"), None);
    assert_eq!(words::typed_yes_no("Yes, 2 adults"), None);
}

/// 是／否, and the same kind of word in Japanese and Spanish, settle the one
/// card the owner asked for. A longer sentence does not.
#[tokio::test]
async fn a_typed_yes_or_no_in_chinese_japanese_and_spanish_settles_the_only_owners_card() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    for (id, word, goes) in [
        ("task-yes-zh", "是", true),
        ("task-yes-ja", "はい", true),
        ("task-yes-es", "sí", true),
        ("task-no-zh", "否", false),
        ("task-no-de", "nein", false),
    ] {
        let id = rig.task(id, "王小明想改約時間").await;
        let ask = c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
        assert_eq!(ask.buttons.len(), 2, "{word}: {}", ask.text);
        let out = c.handle(&owner(word)).await.unwrap();
        let status = rig.task_status(&id).await;
        if goes {
            assert!(matches!(status, TaskStatus::Ignored), "{word}: {} ({out:?})", out.text);
        } else {
            assert!(reads_as(&out.text, |w| w.dropped.to_string()), "{word}: {}", out.text);
            assert!(matches!(status, TaskStatus::Pending), "{word}");
        }
    }
    let id = rig.task("task-not-a-yes", "回電給王小明").await;
    c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
    let sentence = c.handle(&owner("是的，兩位")).await.unwrap();
    assert!(reads_as(&sentence.text, |w| w.hint.to_string()), "{}", sentence.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));
    let done = c.handle(&owner("1")).await.unwrap();
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Ignored), "{}", done.text);
}

/// Two cards in one chat: typing 1 asks for the button and leaves both.
/// Each button, carrying the whole code, settles only its own card.
/// Discord and Slack still put that whole code on the button.
#[tokio::test]
async fn typing_one_next_to_an_mcp_card_asks_for_the_button_and_each_button_still_works() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let owner_id = rig.task("task-owner-card", "回電給王小明").await;
    let mcp_id = rig.task("task-mcp-card", "王小明想改約時間").await;
    let ask = c.handle(&owner(&format!("/ignore {owner_id}"))).await.unwrap();
    let owner_yes = ask.buttons[0].data.clone();
    assert!(owner_yes.starts_with("k:") && owner_yes.ends_with(":y") && owner_yes.len() == 36, "{owner_yes}");
    let chat = access::chat_key(ENV_TELEGRAM, "42");
    let mcp_code = c.confirms.ask(&chat, confirm::ANY_SENDER, Job::Decide { task_id: mcp_id.clone(), confirm: false }).unwrap();
    let typed = c.handle(&owner("1")).await.unwrap();
    assert!(reads_as(&typed.text, |w| w.use_button.to_string()), "{}", typed.text);
    assert!(typed.buttons.is_empty());
    assert!(matches!(rig.task_status(&owner_id).await, TaskStatus::Pending));
    assert!(matches!(rig.task_status(&mcp_id).await, TaskStatus::Pending));
    let done = c.handle(&press(&owner_yes)).await.unwrap();
    assert!(matches!(rig.task_status(&owner_id).await, TaskStatus::Ignored), "{}", done.text);
    assert!(matches!(rig.task_status(&mcp_id).await, TaskStatus::Pending));
    let mcp_yes = format!("k:{mcp_code}:y");
    assert!(mcp_yes.len() <= BUTTON_DATA_MAX);
    let mcp_done = c.handle(&press(&mcp_yes)).await.unwrap();
    assert!(matches!(rig.task_status(&mcp_id).await, TaskStatus::Ignored), "{}", mcp_done.text);
    let buttons = [
        Button { label: "執行".into(), data: owner_yes },
        Button { label: "執行".into(), data: mcp_yes.clone() },
    ];
    assert!(discord::components(&buttons).to_string().contains(&mcp_yes));
    assert!(slack::actions(&buttons).expect("slack keeps the button").to_string().contains(&mcp_yes));
}

/// A reply to a scheduled card that asked questions brings that card back
/// for a yes, and does not take or replace an MCP card waiting beside it.
#[tokio::test]
async fn a_scheduled_cards_reply_brings_it_back_and_leaves_the_mcp_card() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let chat = access::chat_key(ENV_TELEGRAM, "42");
    c.confirms
        .ask(
            &chat,
            "42",
            Job::Errand {
                body: json!({
                    "number": "0912345678",
                    "task": "訂餐廳",
                    "preflight_gaps": true,
                    "scheduled_at": "2026-12-01T19:30:00+08:00",
                    "card": ["讓 AI 打給 0912345678：\n訂餐廳", ""]
                }),
            },
        )
        .unwrap();
    let mcp = c.confirms.ask(&chat, confirm::ANY_SENDER, Job::Decide { task_id: "mcp-stay".into(), confirm: true }).unwrap();
    let mut reply_msg = owner("兩位，七點半可以");
    reply_msg.reply_to_bot = true;
    let again = c.handle(&reply_msg).await.unwrap();
    assert_eq!(again.buttons.len(), 2, "{}", again.text);
    assert!(again.text.contains("兩位，七點半可以"), "{}", again.text);
    assert_ne!(&again.buttons[0].data, &format!("k:{mcp}:y"));
    assert_eq!(c.confirms.take(&chat, "7", Some(&mcp)).map(|j| matches!(j, Job::Decide { .. })), Some(true));
    assert!(c.confirms.waiting(&chat), "the card brought back is still waiting");
}

/// 取消 / 不要 / no, and the same whole word in the other languages, drop the
/// one card the owner asked for. Someone else in the chat saying no does not.
#[tokio::test]
async fn a_whole_no_in_every_language_drops_only_the_card_its_owner_asked_for() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"control_commands_per_minute": 80}));
    let c = rig.controller();
    let id = rig.task("task-other-no", "回電給王小明").await;
    c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
    let other = c.handle(&from(ENV_TELEGRAM, "42", "43", Body::Text("no".into()))).await.unwrap();
    assert!(reads_as(&other.text, |w| w.expired.to_string()), "{}", other.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));
    let owner_no = c.handle(&owner("no")).await.unwrap();
    assert!(reads_as(&owner_no.text, |w| w.dropped.to_string()), "{}", owner_no.text);
    assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending));

    for (n, word) in [
        "drop", "取消", "不要", "否", "取り消し", "いいえ", "취소", "아니요", "descartar", "abandonner", "non", "verwerfen", "nein", "não", "nao",
    ]
    .into_iter()
    .enumerate()
    {
        let id = rig.task(&format!("task-no-{n}"), "王小明想改約時間").await;
        let ask = c.handle(&owner(&format!("/ignore {id}"))).await.unwrap();
        assert_eq!(ask.buttons.len(), 2, "{word}");
        let out = c.handle(&owner(word)).await.unwrap();
        assert!(reads_as(&out.text, |w| w.dropped.to_string()), "{word}: {}", out.text);
        assert!(matches!(rig.task_status(&id).await, TaskStatus::Pending), "{word}");
    }
}

fn matrix_in(channel: &str, text: &str) -> Inbound {
    let mut m = from(channel, "!room:example.org", "@lee:example.org", Body::Text(text.to_string()));
    m.platform = "matrix".into();
    m.direct = true;
    m
}

/// Matrix has no buttons. A second card is not opened; 1 still settles the one
/// already waiting. An MCP card is not pushed there, and with only that chat
/// the call is refused.
#[tokio::test]
async fn a_matrix_chat_finishes_the_open_card_and_an_mcp_card_is_not_pushed_there() {
    let rig = Rig::new();
    rig.set(json!({
        "call_notify": false,
        "country_code": "886",
        "notify_channels": [{
            "kind": "matrix",
            "enabled": true,
            "url": "https://matrix.example.org",
            "token": "test-token-matrix",
            "target": "!room:example.org",
            "control": true
        }]
    }));
    let channel = rig.state.settings_store.snapshot().notify_channels[0].id.clone();
    let c = rig.controller();
    let first = rig.task("task-matrix-1", "回電給王小明").await;
    let ask = c.handle(&matrix_in(&channel, &format!("/ignore {first}"))).await.unwrap();
    assert_eq!(ask.buttons.len(), 2, "{}", ask.text);
    let second = rig.task("task-matrix-2", "王小明想改約時間").await;
    let blocked = c.handle(&matrix_in(&channel, &format!("/ignore {second}"))).await.unwrap();
    assert!(reads_as(&blocked.text, |w| w.finish_first.to_string()), "{}", blocked.text);
    assert!(blocked.buttons.is_empty());
    assert!(matches!(rig.task_status(&second).await, TaskStatus::Pending));
    let done = c.handle(&matrix_in(&channel, "1")).await.unwrap();
    assert!(matches!(rig.task_status(&first).await, TaskStatus::Ignored), "{}", done.text);
    assert!(matches!(rig.task_status(&second).await, TaskStatus::Pending));

    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client("pixel-mcp-matrix".into(), sink).await;
    rig.state.errands.sims.note("pixel-mcp-matrix", 1, "tw");
    let mut cards = c.subscribe();
    let rt = rig.state.settings_store.snapshot();
    let refused = c.request_errand(&rt, crate::mcp::MCP_CHAT, "0223459891", "問營業時間", "", None, false, 10).await;
    assert!(matches!(refused, Outcome::Failed { ref code } if code == "no_button_chat"), "{refused:?}");
    assert!(cards.try_recv().is_err(), "nothing was pushed");
    let matrix_key = access::chat_key(&channel, "!room:example.org");
    assert!(!c.confirms.waiting(&matrix_key));

    rig.set(json!({"telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true}));
    let rt = rig.state.settings_store.snapshot();
    let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, "0223459892", "問營業時間", "", None, false, 10).await;
    assert!(matches!(o, Outcome::Confirm { .. }), "{o:?}");
    let push = cards.try_recv().expect("the card goes to the chat that has buttons");
    assert_eq!((push.channel_id.as_str(), push.chat_id.as_str()), (ENV_TELEGRAM, "42"));
    assert!(cards.try_recv().is_err(), "the Matrix room was not offered the card");
    assert!(!c.confirms.waiting(&matrix_key));
    assert!(c.confirms.waiting(&access::chat_key(ENV_TELEGRAM, "42")));
}

fn reply_owner(text: &str) -> Inbound {
    let mut m = owner(text);
    m.reply_to_bot = true;
    m
}

async fn phone_for(rig: &Rig, serial: &str) {
    let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client(serial.into(), sink).await;
    rig.state.errands.sims.note(serial, 1, "tw");
}

fn chat_head(key: &str) -> String {
    let lang = crate::locale::notify_lang();
    crate::locales_store::texts(crate::locales_store::TextFile::Chat, lang).get(key).unwrap_or("").split("{1}").next().unwrap_or("").to_string()
}

fn shows_redacted_set(text: &str) -> bool {
    text.contains("{\"set\"") || text.contains("{set") || text.contains("\"set\": true") || text.contains("\"set\":true")
}

#[tokio::test]
async fn checklist_reply_error_codes_are_chat_text() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book,restaurant.cancel"}));
    phone_for(&rig, "pixel-ck-err").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let cases = [
        ("bad_spec", "ck_bad_spec", "0223459821", "訂餐廳", "not.a.spec"),
        ("spec_mismatch", "ck_spec_mismatch", "0223459822", "訂餐廳 明晚七點 兩位", "restaurant.cancel"),
        ("need_reference", "ck_need_reference", "0223459823", "cancel my restaurant booking", "restaurant.cancel"),
    ];
    for (code, key, number, task, spec) in cases {
        let body = json!({"number": number, "task": task, "spec": spec});
        let token = c.confirms.ask(&chat_key, "42", Job::Errand { body }).expect(code);
        let out = c.handle(&press(&format!("k:{token}:y"))).await.unwrap();
        assert!(!out.text.contains(code), "{code}: {}", out.text);
        assert!(!out.text.contains("bad_spec") && !out.text.contains("spec_mismatch") && !out.text.contains("need_reference"), "{}", out.text);
        assert!(out.text.contains(chat_head(key).trim()), "{code}: {}", out.text);
        assert!(rig.state.errands.list().iter().all(|e| e.number != number), "{code} must not dial");
    }
    for lang in [Lang::En, Lang::ZhTw, Lang::ZhCn, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt] {
        let texts = crate::locales_store::texts(crate::locales_store::TextFile::Chat, lang);
        for key in ["ck_bad_spec", "ck_spec_mismatch", "ck_need_reference", "ck_model_unreachable"] {
            let line = texts.get(key).unwrap_or("");
            assert!(!line.is_empty(), "{lang:?} {key}");
            assert!(!line.contains("bad_spec") && !line.contains("spec_mismatch") && !line.contains("need_reference") && !line.contains("model_unreachable"), "{lang:?} {key}: {line}");
        }
    }
}

/// Timeout, HTTP 500, a dropped connection, and a garbled reply: the chat says so and does not dial.
#[tokio::test]
async fn checklist_reply_says_when_the_model_cannot_be_reached() {
    for (i, mode) in ["hang", "500", "drop", "garbage"].into_iter().enumerate() {
        let base = crate::preflight::failing_model(mode).await;
        let rig = Rig::with_env_bot();
        rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
        phone_for(&rig, &format!("pixel-ck-down-{i}")).await;
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &base);
        let out = c.handle(&owner("/errand 0223459899 訂餐廳")).await.unwrap();
        let line = crate::locales_store::texts(crate::locales_store::TextFile::Chat, crate::locale::notify_lang()).get("ck_model_unreachable").unwrap_or("").to_string();
        assert!(out.text.contains(line.trim()), "{mode}: {}", out.text);
        assert!(!out.text.contains("model_unreachable"), "{mode}: {}", out.text);
        assert!(rig.state.errands.list().is_empty(), "{mode} created an errand");
    }
}

/// The main key is limited; a backup key that names the kind still shows the card.
#[tokio::test]
async fn chat_uses_a_backup_key_when_the_main_key_is_limited() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let main = format!("test-chat-main-{id}");
        let backup = format!("test-chat-backup-{id}");
        let good = r#"{"candidates":[{"content":{"parts":[{"text":"{\"spec\":\"restaurant.book\"}"}]}}]}"#;
        let base = crate::preflight::keyed_model(&main, (429, r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED"}}"#), good).await;
        let rig = Rig::with_env_bot();
        rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": main, "gemini_api_keys_backup": [backup]}));
        phone_for(&rig, "pixel-ck-backup").await;
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &base);
        let out = c.handle(&owner("/errand 0223459898 訂餐廳")).await.unwrap();
        let down = crate::locales_store::texts(crate::locales_store::TextFile::Chat, crate::locale::notify_lang()).get("ck_model_unreachable").unwrap_or("").to_string();
        assert!(!out.text.contains(down.trim()), "backup key should not say the model is down: {}", out.text);
        assert!(out.text.contains(chat_head("ck_card_confirm").trim()), "checklist card: {}", out.text);
}

#[test]
fn checklist_reply_redacted_set_is_not_shown_as_a_value() {
    let marker = r#"{"set": true}"#;
    let view = json!({
        "spec": "restaurant.book",
        "label": "Book",
        "confirm": ["time"],
        "popup": [{"item": "address", "label": "Address"}],
        "time_choices": [{"item": "time", "candidates": [marker, "19:00"]}],
        "warn": [marker]
    });
    let offer = super::offer_of(Lang::En, &view, &[], &[]);
    assert!(!shows_redacted_set(&offer.text), "{}", offer.text);
    assert!(offer.text.contains("19:00"), "{}", offer.text);
    let mut answers = std::collections::BTreeMap::new();
    answers.insert("time".into(), marker.into());
    let filled = crate::errands::checklist::Filled { answers, left_over: marker.into(), ..Default::default() };
    let echo = super::filled_echo(&filled);
    assert!(echo.is_empty(), "a marker is nothing to echo: {echo}");
}

#[tokio::test]
async fn checklist_reply_redacted_set_is_not_stored_or_echoed() {
    let marker = r#"{"set": true}"#;
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let body = json!({
        "number": "0223459824",
        "task": "訂餐廳",
        "preflight_gaps": true,
        "ck_on": true,
        "ck_missing": ["time"],
        "ck_again": [],
        "ck_choices": [{"item": "time", "candidates": [marker, "19:00"]}],
        CARD_KEY: ["ask", ""]
    });
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let out = c.handle(&reply_owner(marker)).await.unwrap();
    assert!(!shows_redacted_set(&out.text), "{}", out.text);
    let code = confirm_code_of(&out).expect(&out.text);
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", out.text) };
    let answers = body.get("answers").cloned().unwrap_or_else(|| json!({}));
    assert!(!shows_redacted_set(&answers.to_string()), "{answers}");
    assert!(answers.get("address").is_none(), "{answers}");
    assert!(answers.get("time").is_none(), "{answers}");
}

/// The card as the chat shows it, without its short code.
fn card_without_code(out: &Outbound) -> String {
    let code = confirm_code_of(out).expect(&out.text);
    let shown: String = code.chars().take(confirm::CODE_SHOWN).collect();
    out.text.replace(&shown, "<CODE>")
}

/// What the integration branch (`cand/errand-checklist`) shows for these tasks,
/// written down so a later change to the old card is noticed here.
const BASE_CARD_BOOK_FLAG_OFF: &str = "讓 AI 打給 0223459811：\n訂餐廳\n\n撥出前還缺：\n- 哪一天、幾點？\n- 幾位用餐？（幾大幾小）\n- 留哪支聯絡電話？\n回覆這則訊息補上答案，就會帶著撥出。\n\n撥號前提醒： 許多排隊名店與連鎖店只收 inline 訂位或現場候位，大桌與高價餐廳常需綁卡或付訂金。\n\n2 分鐘內回 1 執行、2 取消（<CODE>）。";
const BASE_CARD_COMPLAINT: &str = "讓 AI 打給 0223459818：\n我要投訴店家服務很差\n\n2 分鐘內回 1 執行、2 取消（<CODE>）。";
const BASE_LIST_FLAG_OFF_HEAD: &str = "AI 代打\n1. 0223459816 — 排定 ";

#[tokio::test]
async fn checklist_reply_flag_off_card_and_note_match_the_old_bytes() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "", "gemini_api_key_clear": true}));
    phone_for(&rig, "pixel-ck-off").await;
    let c = rig.controller();
    let out = c.handle(&owner("/errand 0223459811 訂餐廳")).await.unwrap();
    assert_eq!(card_without_code(&out), BASE_CARD_BOOK_FLAG_OFF, "flag off must match the old card, byte for byte");
    c.handle(&press(&out.buttons[1].data)).await.unwrap();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let old = json!({"number": "0223459811", "task": "訂餐廳", "preflight_gaps": true, "scheduled_at": "2030-01-01T10:00:00+08:00", CARD_KEY: ["ask", ""]});
    c.confirms.ask(&chat_key, "42", Job::Errand { body: old }).unwrap();
    let again = c.handle(&reply_owner("4 位，靠窗")).await.unwrap();
    let kept = confirm_code_of(&again).expect(&again.text);
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&kept)) else { panic!("{}", again.text) };
    assert_eq!(body["answers"]["note"], json!("4 位，靠窗"));
    assert!(body.get("ck_on").is_none());
}

#[tokio::test]
async fn checklist_reply_note_does_not_clear_the_gate_and_asks_once() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-again").await;
    let c = rig.controller();
    let number = "0223459812";
    let card = c.handle(&owner(&format!("/errand {number} 訂餐廳"))).await.unwrap();
    assert!(card.text.contains(chat_head("ck_card_confirm").trim()), "{}", card.text);
    assert!(card.buttons.len() == 2, "{}", card.text);
    let first = c.handle(&reply_owner("靠窗")).await.unwrap();
    assert!(first.text.contains(chat_head("ck_card_again").trim()), "re-ask once: {}", first.text);
    assert!(rig.state.errands.list().iter().all(|e| e.number != number), "a note must not dial");
    let second = c.handle(&reply_owner("還是靠窗")).await.unwrap();
    assert!(!second.text.contains(chat_head("ck_card_again").trim()), "no third ask: {}", second.text);
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == number).unwrap_or_else(|| panic!("{}", second.text));
    assert!(!saved.answers.contains_key("time"), "note did not fill time: {:?}", saved.answers);
    assert!(saved.answers.get("note").is_some_and(|n| n.contains("靠窗")));
    assert!(saved.checklist.is_some(), "skipped items stay on the snapshot");
    let open = saved.checklist.unwrap().items.iter().any(|i| i.id == "time" && i.owner.is_none());
    assert!(open, "a skipped required item stays open");
}

#[tokio::test]
async fn checklist_reply_time_choices_take_one_or_two() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-time").await;
    let c = rig.controller();
    let card = c.handle(&owner("/errand 0223459813 訂餐廳 7點")).await.unwrap();
    assert!(card.text.contains("07:00") && card.text.contains("19:00"), "{}", card.text);
    let picked = c.handle(&reply_owner("1")).await.unwrap();
    assert!(rig.state.errands.list().iter().all(|e| e.number != "0223459813"), "1 picks a time, it is not yes: {}", picked.text);
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let code = confirm_code_of(&picked).expect(&picked.text);
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", picked.text) };
    assert_eq!(body["answers"]["time"], json!("07:00"));
}

fn ck_body(number: &str, missing: &[&str], more: Value) -> Value {
    let mut body = json!({
        "number": number,
        "task": "訂餐廳",
        "preflight_gaps": true,
        "ck_on": true,
        "ck_missing": missing,
        "ck_again": [],
        "ck_choices": [],
        CARD_KEY: ["ask", ""]
    });
    for (k, v) in more.as_object().into_iter().flatten() {
        body[k] = v.clone();
    }
    body
}

/// A word that is a program's name for something: lower case with an underscore.
fn shows_a_code(text: &str) -> Option<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|w| w.len() > 2 && w.contains('_') && w.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .map(str::to_string)
}

/// The answers an errand carries after a reply: the saved errand when the call
/// went ahead, else the card that came again.
fn answers_after(rig: &Rig, c: &Controller, number: &str, out: &Outbound) -> Value {
    if let Some(saved) = rig.state.errands.list().into_iter().find(|e| e.number == number) {
        return json!(saved.answers);
    }
    let code = confirm_code_of(out).unwrap_or_else(|| panic!("neither a saved call nor a card: {}", out.text));
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", out.text) };
    body.get("answers").cloned().unwrap_or_else(|| json!({}))
}

const PRIVATE_IDS: [&str; 3] = ["address", "birth_date", "id_number"];

#[tokio::test]
async fn checklist_reply_the_chat_takes_popup_items_and_shows_which_one() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "clinic.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-priv").await;
    let c = rig.controller();
    let number = "0223459861";
    let card = c.handle(&owner(&format!("/errand {number} 我想掛號看醫生 明天下午三點"))).await.unwrap();
    let lang = crate::locale::notify_lang();
    let hint = chat_phrase_tail("ck_card_optional");
    assert!(card.text.contains(hint.trim()), "the card says these can be replied: {}", card.text);
    assert!(card.text.contains(&item_label(lang, "birth_date")) && card.text.contains(&item_label(lang, "id_number")), "{}", card.text);
    assert_eq!(card.text.matches(hint.trim()).count(), 1, "{}", card.text);
    let secret = "SYNTH-ID-9K2";
    let sent = c.handle(&reply_owner(&format!("生日：1991-03-04\n證件號：{secret}\n地址：SYNTH-ADDR-1"))).await.unwrap();
    assert!(rig.state.errands.list().iter().all(|e| e.number != number), "missing questions stay: {}", sent.text);
    assert!(sent.text.contains(&format!("{}：1991-03-04", item_label(lang, "birth_date"))), "the card names the birthday: {}", sent.text);
    assert!(sent.text.contains(&format!("{}：{secret}", item_label(lang, "id_number"))), "the card names the id: {}", sent.text);
    assert!(!sent.text.contains("SYNTH-ADDR-1"), "an address is not a popup item on this card: {}", sent.text);
    assert!(sent.text.contains(chat_head("ck_private_not_taken").trim()), "the address is still not taken: {}", sent.text);
    let answers = answers_after(&rig, &c, number, &sent);
    assert_eq!(answers["birth_date"], json!("1991-03-04"), "{answers}");
    assert_eq!(answers["id_number"], json!(secret), "{answers}");
    assert!(answers.get("address").is_none(), "{answers}");
    assert!(!answers.get("note").and_then(|n| n.as_str()).unwrap_or("").contains("SYNTH-ADDR-1"), "{answers}");
    assert!(!answers.to_string().contains("SYNTH-ADDR-1"), "{answers}");
}

const SECRETS: [&str; 6] = ["SYNTH-ID-9K2", "SYNTH-ADDR-1", "1991-03-04", "SYNTH-ID-MCP1", "SYNTH-ADDR-MCP1", "A123456789"];

fn assert_no_secret(place: &str, text: &str) {
    for s in SECRETS {
        assert!(!text.contains(s), "{place} holds {s}: {text}");
    }
}

/// The call's script as the phone's own call gets it, after the dial the phone
/// was asked for (`serial`, errand `id`, `e164`), with the dial message itself.
async fn dialled_script(rig: &Rig, phone: &mut crate::callback::test_socket::PhoneEnd, serial: &str, id: &str, e164: &str) -> String {
    use crate::callback::test_socket::next_json;
    let mut dial = None;
    for _ in 0..5 {
        let Some(msg) = next_json(phone, Duration::from_secs(3)).await else { break };
        if msg["type"].as_str() == Some("place_call") {
            dial = Some(msg);
            break;
        }
    }
    let dial = dial.expect("the phone was asked to dial");
    let eff = rig.state.settings_store.snapshot().effective(&rig.state.settings);
    let ctx = crate::appointments::CallbackCtx {
        http: &rig.state.http,
        settings: &eff,
        tasks: rig.state.task_store.as_ref(),
        control: rig.state.control.as_ref(),
        errands: Some(rig.state.errands.as_ref()),
    };
    crate::appointments::on_callback_event(&ctx, serial, &json!({"type": "outbound_ready", "call_id": dial["call_id"], "task_id": id, "number": e164})).await;
    let call = crate::appointments::callback_for_call(serial, e164).await.expect("the errand's own call");
    assert!(call.errand && call.task_id == id);
    format!("{dial}\n{}", call.script)
}

/// A chat reply of a birthday and an id number is kept for this call only.
/// The owner's card shows the words. The task, the note, the script, the
/// backup copy and what a summary model would be sent do not. A seal clears them.
#[tokio::test]
async fn checklist_reply_popup_values_stay_on_this_call_and_are_masked_when_sent() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "clinic.book", "gemini_api_key": "test-kind-key", "gemini_live_enabled": true}));
    let serial = "pixel-ck-priv-all";
    let (sink, mut phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.control.register_client(serial.into(), sink).await;
    rig.state.errands.sims.note(serial, 1, "tw");
    let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &crate::preflight::echo_kind_base());
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let number = "0223459877";
    let card = c.handle(&owner(&format!("/errand {number} 我想掛號看醫生 明天下午三點"))).await.unwrap();
    let code = confirm_code_of(&card).expect(&card.text);
    let Some(Job::Errand { mut body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", card.text) };
    assert_eq!(body["ck_on"], json!(true), "{body}");
    assert!(body["ck_popup"].as_array().is_some_and(|a| !a.is_empty()), "the card lists its popup items: {body}");
    body["spec"] = json!("clinic.book");
    // Already asked once: the next reply can go ahead, with the popup values on it.
    body["ck_again"] = body["ck_missing"].clone();
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let sent = c.handle(&reply_owner("生日：1991-03-04\n證件號：SYNTH-ID-9K2\n請準時")).await.unwrap();
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == number).unwrap_or_else(|| panic!("{}", sent.text));
    assert!(sent.text.contains("1991-03-04") && sent.text.contains("SYNTH-ID-9K2"), "the owner's own reply shows what was taken: {}", sent.text);
    assert!(!saved.task.contains("1991-03-04") && !saved.task.contains("SYNTH-ID-9K2"), "not the task: {}", saved.task);
    assert!(!saved.answers.contains_key("birth_date") && !saved.answers.contains_key("id_number"), "taken off the script's map: {:?}", saved.answers);
    assert!(saved.answers.get("note").is_some_and(|n| n.contains("請準時") && !n.contains("1991-03-04")), "{:?}", saved.answers);
    let list = saved.checklist.as_ref().expect("snapshot");
    assert_eq!(list.item("birth_date").and_then(|i| i.owner.as_ref()).map(|v| v.text.as_str()), Some("1991-03-04"));
    assert_eq!(list.item("id_number").and_then(|i| i.owner.as_ref()).map(|v| v.text.as_str()), Some("SYNTH-ID-9K2"));
    let said = "生日 1991-03-04 證件 SYNTH-ID-9K2";
    let masked = crate::errands::for_models(&rig.state.errands, Some(&saved.id), "", false, said).expect("the values are still known");
    assert!(!masked.contains("1991-03-04") && !masked.contains("SYNTH-ID-9K2"), "summary text: {masked}");
    assert!(masked.contains("•••"), "{masked}");
    rig.state.errands.persist().await;
    let raw = std::fs::read(rig.root.join("errands.json")).unwrap();
    let sent_file = crate::errands::backup_copy(&raw).expect("errands");
    let sent_text = String::from_utf8(sent_file).unwrap();
    assert!(!sent_text.contains("1991-03-04") && !sent_text.contains("SYNTH-ID-9K2"), "sent errands.json: {sent_text}");
    let script = dialled_script(&rig, &mut phone, serial, &saved.id, "+886223459877").await;
    assert!(script.contains("請準時"), "this is the call's own script: {script}");
    // The live prompt names a birthday the owner gave, the same way the console popup does.
    // An id number stays out of that prompt until the other side asks.
    assert!(script.contains("1991-03-04"), "the birthday is on the call, as the popup path keeps it: {script}");
    assert!(!script.contains("SYNTH-ID-9K2"), "the id number is not in the prompt: {script}");
    let mut cleared = list.clone();
    cleared.seal();
    assert!(cleared.item("birth_date").unwrap().owner.is_none() && cleared.item("id_number").unwrap().owner.is_none(), "a seal clears them");
}

/// One popup item, an address: free text fills that item, not the task.
#[tokio::test]
async fn checklist_reply_one_address_popup_fills_the_address_and_not_the_task() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "home_service.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-addr").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let number = "0223459882";
    let body = ck_body(number, &[], json!({"ck_popup": ["address"], "spec": "home_service.book", "task": "找水電師傅", "ck_again": []}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let sent = c.handle(&reply_owner("台北市信義路一段1號")).await.unwrap();
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == number).unwrap_or_else(|| panic!("{}", sent.text));
    assert!(!saved.task.contains("信義路"), "not the task: {}", saved.task);
    assert!(!saved.answers.contains_key("address"), "taken off the script's map: {:?}", saved.answers);
    assert!(saved.answers.get("note").is_none_or(|n| !n.contains("信義路")), "{:?}", saved.answers);
    let text = saved.checklist.as_ref().and_then(|c| c.item("address")).and_then(|i| i.owner.as_ref()).map(|v| v.text.clone());
    assert_eq!(text.as_deref(), Some("台北市信義路一段1號"));
    assert!(sent.text.contains("地址：台北市信義路一段1號"), "{}", sent.text);
}

/// Two popup items: a date is the birthday, an id-shaped token is the id number,
/// and words that read as neither ask which one. A bad birthday is asked again.
#[tokio::test]
async fn checklist_reply_two_popup_items_are_told_apart_and_a_bad_birthday_is_asked_again() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "clinic.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-which").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let number = "0223459881";
    let popup = json!({"ck_popup": ["birth_date", "id_number"], "spec": "clinic.book"});
    c.confirms.ask(&chat_key, "42", Job::Errand { body: ck_body(number, &["time"], popup.clone()) }).unwrap();
    let dated = c.handle(&reply_owner("1990/1/2")).await.unwrap();
    let dated_answers = answers_after(&rig, &c, number, &dated);
    assert_eq!(dated_answers["birth_date"], json!("1990/1/2"), "{dated_answers}");
    assert!(dated_answers.get("id_number").is_none(), "{dated_answers}");
    assert!(dated.text.contains("生日：1990/1/2"), "{}", dated.text);
    c.confirms.ask(&chat_key, "42", Job::Errand { body: ck_body(number, &["time"], popup.clone()) }).unwrap();
    let id = c.handle(&reply_owner("A123456789")).await.unwrap();
    let id_answers = answers_after(&rig, &c, number, &id);
    assert_eq!(id_answers["id_number"], json!("A123456789"), "{id_answers}");
    assert!(id_answers.get("birth_date").is_none(), "{id_answers}");
    c.confirms.ask(&chat_key, "42", Job::Errand { body: ck_body(number, &["time"], popup.clone()) }).unwrap();
    let muddle = c.handle(&reply_owner("看不出來的補充")).await.unwrap();
    assert!(muddle.text.contains(chat_head("ck_which").trim()), "ask which item, do not guess: {}", muddle.text);
    let muddle_answers = answers_after(&rig, &c, number, &muddle);
    assert!(muddle_answers.get("birth_date").is_none() && muddle_answers.get("id_number").is_none(), "{muddle_answers}");
    assert!(muddle_answers.get("note").and_then(|n| n.as_str()).is_none_or(|n| !n.contains("看不出來")), "{muddle_answers}");
    c.confirms.ask(&chat_key, "42", Job::Errand { body: ck_body(number, &["time"], popup.clone()) }).unwrap();
    let labeled = c.handle(&reply_owner("生日 1990/1/2")).await.unwrap();
    assert_eq!(answers_after(&rig, &c, number, &labeled)["birth_date"], json!("1990/1/2"));
    c.confirms.ask(&chat_key, "42", Job::Errand { body: ck_body(number, &["time"], popup) }).unwrap();
    let bad = c.handle(&reply_owner("生日：不是日期")).await.unwrap();
    assert!(bad.text.contains(chat_phrase_tail("ck_refill").trim()), "ask to send the birthday again: {}", bad.text);
    let bad_answers = answers_after(&rig, &c, number, &bad);
    assert!(bad_answers.get("birth_date").is_none(), "{bad_answers}");
    assert!(bad_answers.get("note").and_then(|n| n.as_str()).is_none_or(|n| !n.contains("不是日期")), "{bad_answers}");
    assert!(rig.state.errands.list().iter().all(|e| e.number != number), "none of these dial");
}

/// PRIV_MCP: a reply to an MCP client's card keeps no private value either.
#[tokio::test]
async fn checklist_reply_an_mcp_card_keeps_no_private_value() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key", "telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true}));
    phone_for(&rig, "pixel-ck-priv-mcp").await;
    let c = rig.controller();
    let mut cards = c.subscribe();
    let rt = rig.state.settings_store.snapshot();
    let number = "0223459878";
    let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, number, "訂餐廳", "", None, false, 10).await;
    assert!(matches!(o, Outcome::Confirm { .. }), "{o:?}");
    let pushed = cards.try_recv().expect("the card goes to the chat");
    assert!(pushed.out.text.starts_with("MCP"), "{}", pushed.out.text);
    let out = c.handle(&reply_owner("證件號：SYNTH-ID-MCP1\n地址：SYNTH-ADDR-MCP1")).await.unwrap();
    assert!(out.text.starts_with("MCP"), "still the client's card: {}", out.text);
    assert!(out.text.contains(chat_head("ck_private_not_taken").trim()), "{}", out.text);
    assert_no_secret("the chat", &out.text);
    let answers = answers_after(&rig, &c, number, &out);
    assert_no_secret("PRIV_MCP answers", &answers.to_string());
    assert!(rig.state.errands.list().iter().all(|e| e.number != number), "only its button dials");
}

fn chat_phrase_tail(key: &str) -> String {
    let lang = crate::locale::notify_lang();
    let texts = crate::locales_store::texts(crate::locales_store::TextFile::Chat, lang);
    texts.get(key).unwrap_or("").rsplit("{1}").next().unwrap_or("").to_string()
}

#[tokio::test]
async fn checklist_reply_a_card_that_falls_back_to_the_old_path_keeps_no_private_value() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-legacy").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let number = "0223459863";
    // A checklist card whose popup is only an address takes the reply onto answers, not the task.
    let body = ck_body(number, &["time"], json!({"ck_popup": ["address"], "spec": "restaurant.book"}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let first = c.handle(&reply_owner("台北市信義路一段1號")).await.unwrap();
    assert!(first.text.contains("地址：台北市信義路一段1號"), "the owner's card names the item: {}", first.text);
    assert!(!first.text.contains("訂餐廳") || first.text.contains("地址："), "{}", first.text);
    let again = answers_after(&rig, &c, number, &first);
    assert_eq!(again["address"], json!("台北市信義路一段1號"), "{again}");
    assert!(again.get("note").and_then(|n| n.as_str()).is_none_or(|n| !n.contains("信義路")), "not the note: {again}");
    let mut body = ck_body(number, &["time"], json!({"ck_popup": ["address"], "ck_again": ["time"], "spec": "restaurant.book"}));
    body["answers"] = again;
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    c.handle(&reply_owner("好")).await.unwrap();
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == number).expect("the call went ahead");
    for id in PRIVATE_IDS {
        assert!(!saved.answers.contains_key(id), "{id}: {:?}", saved.answers);
    }
    assert!(!format!("{:?}", saved.answers).contains("SYNTH-ADDR-LEAK"), "LEGACY_FALLBACK note: {:?}", saved.answers);
    assert_eq!(saved.answers.get("note").map(String::as_str), Some("好"), "{:?}", saved.answers);
    // A card on the old path itself (no checklist fields), with the checklist on.
    let old = "0223459879";
    let body = json!({"number": old, "task": "訂餐廳", "preflight_gaps": true, CARD_KEY: ["ask", ""]});
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let only = c.handle(&reply_owner("地址：SYNTH-ADDR-OLD")).await.unwrap();
    assert!(!only.text.contains("SYNTH-ADDR-OLD") && only.text.contains(chat_head("ck_private_not_taken").trim()), "{}", only.text);
    assert!(rig.state.errands.list().iter().all(|e| e.number != old), "nothing else in it: the card waits again: {}", only.text);
    let left = c.handle(&reply_owner("4位 地址：SYNTH-ADDR-OLD")).await.unwrap();
    assert!(!left.text.contains("SYNTH-ADDR-OLD"), "{}", left.text);
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == old).unwrap_or_else(|| panic!("{}", left.text));
    assert_eq!(saved.answers.get("note").map(String::as_str), Some("4位"), "{:?}", saved.answers);
    let mut body = json!({"number": number});
    let filled = crate::errands::checklist::Filled {
        answers: [("address".to_string(), "SYNTH-ADDR-LEAK".to_string())].into(),
        extra: [("id_number".to_string(), "SYNTH-ID-1".to_string())].into(),
        ..Default::default()
    };
    super::merge_filled(&mut body, &filled);
    assert!(body["answers"].as_object().unwrap().is_empty(), "{body}");
}

fn how_line() -> String {
    chat_phrase_tail("ck_card_how")
}

#[tokio::test]
async fn checklist_reply_a_card_with_time_choices_does_not_say_1_is_yes_and_2_is_no() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-how").await;
    let c = rig.controller();
    let card = c.handle(&owner("/errand 0223459864 訂餐廳 7點")).await.unwrap();
    let w = for_lang(crate::locale::notify_lang());
    let shown: String = confirm_code_of(&card).unwrap().chars().take(confirm::CODE_SHOWN).collect();
    assert!(card.text.contains("07:00") && card.text.contains("19:00"), "{}", card.text);
    assert!(card.text.ends_with(&words::fmt(&chat_phrase(crate::locale::notify_lang(), "ck_card_how"), &[&shown])), "{}", card.text);
    assert!(!card.text.contains(&words::fmt(w.confirm_how, &[&shown])), "{}", card.text);
    assert_eq!(card.buttons.len(), 2, "the buttons still go ahead or drop");
    let plain = c.handle(&owner("/errand 0223459865 問營業時間")).await.unwrap();
    let shown: String = confirm_code_of(&plain).unwrap().chars().take(confirm::CODE_SHOWN).collect();
    assert!(plain.text.ends_with(&words::fmt(w.confirm_how, &[&shown])), "a card with nothing to answer keeps its 1 and 2: {}", plain.text);
    assert!(!how_line().is_empty());
}

#[tokio::test]
async fn checklist_reply_a_typed_2_without_replying_picks_the_time_and_does_not_cancel() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-typed").await;
    let c = rig.controller();
    let number = "0223459866";
    c.handle(&owner(&format!("/errand {number} 訂餐廳 7點"))).await.unwrap();
    let w = for_lang(crate::locale::notify_lang());
    let out = c.handle(&owner("2")).await.unwrap();
    assert_ne!(out.text, w.dropped, "TC_TYPED_2_NO_REPLY: {}", out.text);
    let answers = answers_after(&rig, &c, number, &out);
    assert_eq!(answers["time"], json!("19:00"), "{answers}");
}

#[tokio::test]
async fn checklist_reply_a_card_an_mcp_client_asked_takes_1_or_2_for_the_time() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key", "telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true}));
    phone_for(&rig, "pixel-ck-mcp").await;
    let c = rig.controller();
    let mut cards = c.subscribe();
    let rt = rig.state.settings_store.snapshot();
    let number = "0223459867";
    let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, number, "訂餐廳 7點", "", None, false, 10).await;
    assert!(matches!(o, Outcome::Confirm { .. }), "{o:?}");
    let pushed = cards.try_recv().expect("the card goes to the chat");
    assert!(pushed.out.text.contains("07:00") && pushed.out.text.contains("19:00"), "{}", pushed.out.text);
    assert!(pushed.out.text.contains(&chat_phrase_tail("ck_card_how").trim().to_string()), "{}", pushed.out.text);
    let w = for_lang(crate::locale::notify_lang());
    let out = c.handle(&reply_owner("1")).await.unwrap();
    assert_ne!(out.text, w.use_button, "MCP_TC_REPLY_1: {}", out.text);
    assert!(out.text.starts_with("MCP"), "it stays the client's card: {}", out.text);
    let answers = answers_after(&rig, &c, number, &out);
    assert_eq!(answers["time"], json!("07:00"), "{answers}");
}

#[tokio::test]
async fn checklist_reply_another_card_never_turns_a_2_into_a_note_that_dials() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-stale").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let w = for_lang(crate::locale::notify_lang());
    let a = "0223459868";
    let old = json!({"number": a, "task": "訂餐廳", "preflight_gaps": true, CARD_KEY: ["ask", ""]});
    c.confirms.ask(&chat_key, "42", Job::Errand { body: old }).unwrap();
    let b = ck_body("0223459869", &[], json!({"ck_choices": [{"item": "time", "candidates": ["07:00", "19:00"]}]}));
    let code_b = c.confirms.ask(&chat_key, "42", Job::Errand { body: b }).unwrap();
    // While both wait, a typed 2 to the older card is not a time and is not a note.
    let both = c.handle(&reply_owner("2")).await.unwrap();
    assert!(rig.state.errands.list().iter().all(|e| e.number != a), "STALE both open: {}", both.text);
    // B is dropped by its button. The older card's own 2 is a no, as its line says.
    c.handle(&press(&format!("k:{code_b}:n"))).await.unwrap();
    let out = c.handle(&reply_owner("2")).await.unwrap();
    assert_eq!(out.text, w.dropped, "STALE_TC_CARD_A_REPLY_2: {}", out.text);
    assert!(rig.state.errands.list().iter().all(|e| e.number != a), "the older card must not dial: {}", out.text);
}

#[tokio::test]
async fn checklist_reply_a_lone_number_answers_how_many_and_is_not_a_yes_or_a_no() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-party").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let w = for_lang(crate::locale::notify_lang());
    for (number, text, replied) in [("0223459870", "2", true), ("0223459872", "2", false), ("0223459874", "1", true)] {
        let body = ck_body(number, &["party"], json!({"ck_digits": ["party"]}));
        c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
        let msg = if replied { reply_owner(text) } else { owner(text) };
        let out = c.handle(&msg).await.unwrap();
        assert_ne!(out.text, w.dropped, "BARE2_PARTY {number}: {}", out.text);
        let saved = rig.state.errands.list().into_iter().find(|e| e.number == number).unwrap_or_else(|| panic!("{number}: {}", out.text));
        assert_eq!(saved.answers.get("party").map(String::as_str), Some(text), "{:?}", saved.answers);
    }
    // A card that asks something else keeps 1 and 2 as yes and no.
    let body = ck_body("0223459876", &["time"], json!({}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    let out = c.handle(&reply_owner("2")).await.unwrap();
    assert_eq!(out.text, w.dropped, "{}", out.text);
}

/// The card waiting in chat 42 now, and its answers.
fn waiting_answers(c: &Controller, out: &Outbound) -> Value {
    let code = confirm_code_of(out).unwrap_or_else(|| panic!("a card waits: {}", out.text));
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", out.text) };
    let answers = body.get("answers").cloned().unwrap_or_else(|| json!({}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    answers
}

/// CE_D1: a card that asks the time, how many and a phone. A lone 2, replied or
/// typed, twice, is no answer there: not how many, not a note, not a no, and
/// never a call. The card asks again.
#[tokio::test]
async fn checklist_reply_a_lone_number_on_a_card_with_several_questions_asks_again_and_never_dials() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-ced1").await;
    let c = rig.controller();
    let w = for_lang(crate::locale::notify_lang());
    let number = "0223459914";
    let card = c.handle(&owner(&format!("/errand {number} 訂餐廳"))).await.unwrap();
    assert!(card.text.contains(how_line().trim()), "a card that asks how many: {}", card.text);
    for msg in [reply_owner("2"), reply_owner("2"), owner("2"), owner("2")] {
        let out = c.handle(&msg).await.unwrap();
        assert_ne!(out.text, w.dropped, "CE_D1: {}", out.text);
        assert!(out.text.contains(chat_head("ck_card_again").trim()), "CE_D1 asks again: {}", out.text);
        assert!(rig.state.errands.list().iter().all(|e| e.number != number), "CE_D1 must not dial: {}", out.text);
        let answers = waiting_answers(&c, &out);
        assert!(answers.get("note").is_none() && answers.get("party").is_none(), "CE_D1 {answers}");
    }
    // The card's own words still settle it.
    let out = c.handle(&reply_owner(w.no)).await.unwrap();
    assert_eq!(out.text, w.dropped, "{}", out.text);
}

/// CE_D2: a card with no questions and a card that asks how many wait in the
/// same chat. A 1, replied or typed, names neither: the buttons choose.
#[tokio::test]
async fn checklist_reply_a_number_with_two_cards_waiting_asks_for_the_button() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-ced2").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let w = for_lang(crate::locale::notify_lang());
    let a = "0223459915";
    let plain = c.handle(&owner(&format!("/errand {a} 我要投訴店家服務很差"))).await.unwrap();
    assert_eq!(plain.buttons.len(), 2, "{}", plain.text);
    let b = "0223459916";
    let body = ck_body(b, &["party"], json!({"ck_digits": ["party"]}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    for msg in [reply_owner("1"), owner("1")] {
        let out = c.handle(&msg).await.unwrap();
        assert_eq!(out.text, w.use_button, "CE_D2: {}", out.text);
        assert!(rig.state.errands.list().iter().all(|e| e.number != a && e.number != b), "CE_D2 must not dial: {}", out.text);
    }
}

/// CE_D3: a card that only lists two clock readings. A typed 3 picks none and
/// is not a note: the card asks again with its two readings.
#[tokio::test]
async fn checklist_reply_a_number_that_is_no_choice_asks_again() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-ced3").await;
    let c = rig.controller();
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let number = "0223459917";
    let body = ck_body(number, &[], json!({"ck_choices": [{"item": "time", "candidates": ["07:00", "19:00"]}]}));
    c.confirms.ask(&chat_key, "42", Job::Errand { body }).unwrap();
    for text in ["3", "0"] {
        let out = c.handle(&owner(text)).await.unwrap();
        assert!(out.text.contains("1. 07:00") && out.text.contains("2. 19:00"), "CE_D3 {text}: {}", out.text);
        assert!(rig.state.errands.list().iter().all(|e| e.number != number), "CE_D3 must not dial: {}", out.text);
        let answers = waiting_answers(&c, &out);
        assert!(answers.as_object().is_none_or(|a| a.is_empty()), "CE_D3 {text}: {answers}");
    }
    let picked = c.handle(&owner("2")).await.unwrap();
    assert_eq!(answers_after(&rig, &c, number, &picked)["time"], json!("19:00"));
}

/// An errand for a contact has no number in its card's body: the reply still
/// reads dates on the called number's clock.
#[tokio::test]
async fn checklist_reply_a_contact_card_keeps_the_number_it_calls() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-contact").await;
    let body = json!({"contact_id": "c-1", "ck_number": "0223459918"});
    assert_eq!(super::errand_number(&body), "0223459918");
    assert_eq!(super::errand_number(&json!({"number": "0223459919", "ck_number": "0223459918"})), "0223459919");
    let c = rig.controller();
    let card = c.handle(&owner("/errand 0223459918 訂餐廳")).await.unwrap();
    let code = confirm_code_of(&card).expect(&card.text);
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", card.text) };
    assert_eq!(body["ck_number"], json!("0223459918"), "{body}");
}

#[test]
fn checklist_reply_the_list_of_more_details_has_no_internal_names_and_no_calls_for_the_other_side_to_decide() {
    use crate::errands::checklist::{asked, spec_of, OwnerFacts, Role};
    let owner_facts = OwnerFacts { name: "" };
    let number = "+886223459800";
    let clock = crate::errands::CallClock::for_number(number, "tw");
    let mut checked = 0;
    for (place, action) in bageo_packs::errand_spec::spec_ids() {
        let code = format!("{place}.{action}");
        let id = spec_of(&code).expect(&code);
        for lang in [Lang::En, Lang::ZhTw, Lang::ZhCn, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt] {
            let Some((missing, optional)) = asked(id, None, "task", &owner_facts, &clock, number, "tw", lang) else { continue };
            let offer = super::offer_of(lang, &json!({"spec": code, "sure": true}), &missing, &optional);
            assert!(shows_a_code(&offer.text).is_none(), "{code} {lang:?}: {}", offer.text);
            let items = crate::errands::checklist::spec(id).unwrap().items;
            for listed in &offer.optional {
                // The card lists only what the checklist offers; a choice made ahead
                // (a waiting list) is offered when it has a question, never one the
                // other side makes on the call.
                let row = optional.iter().find(|r| r.get("key").and_then(Value::as_str) == Some(listed.as_str()));
                let question = row.and_then(|r| r.get("question")).and_then(Value::as_str).unwrap_or("");
                assert!(!question.trim().is_empty(), "{code} {lang:?}: {listed} is not on the checklist's list, or has no question");
                assert!(!matches!(listed.as_str(), "alt_offer" | "extra_fee"), "{code} {lang:?}: {listed}");
                let item = items.iter().find(|i| &i.id == listed);
                assert!(item.is_none_or(|i| i.role != Role::Get), "{code} {listed}");
                assert!(super::known_label(lang, listed).is_some(), "{code} {listed} has no name in {lang:?}");
            }
            checked += 1;
        }
    }
    assert!(checked > 100, "every kind, every language: {checked}");
    let rows = asked(spec_of("restaurant.book").unwrap(), None, "task", &owner_facts, &clock, number, "tw", Lang::En).unwrap().1;
    let ids: Vec<&str> = rows.iter().filter_map(|r| r.get("key").and_then(Value::as_str)).collect();
    assert!(ids.contains(&"waitlist") && !ids.contains(&"alt_offer") && !ids.contains(&"extra_fee"), "{ids:?}");
    let offer = super::offer_of(Lang::En, &json!({"spec": "restaurant.book", "sure": true}), &[], &rows);
    assert!(offer.optional.contains(&"waitlist".to_string()), "a choice made ahead with a question is offered: {:?}", offer.optional);
    // Rows for their other offer and an extra fee (none come from the checklist,
    // and they have no name): the card still never shows one.
    let mut raw = rows.clone();
    raw.push(json!({"key": "alt_offer", "item": "alt_offer", "type": "text", "question": "alt_offer"}));
    raw.push(json!({"key": "extra_fee", "item": "extra_fee", "type": "text", "question": "extra_fee"}));
    let offer = super::offer_of(Lang::En, &json!({"spec": "restaurant.book", "sure": true}), &[], &raw);
    assert!(!offer.optional.contains(&"alt_offer".to_string()) && !offer.optional.contains(&"extra_fee".to_string()), "{:?}", offer.optional);
    assert!(!offer.text.contains("alt_offer") && !offer.text.contains("extra_fee"), "{}", offer.text);
    assert!(shows_a_code(&offer.text).is_none(), "{}", offer.text);
}

#[tokio::test]
async fn checklist_reply_the_real_cards_have_no_internal_names_and_no_second_note() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book,restaurant.cancel,clinic.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-real").await;
    let c = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    for (n, task) in ["訂餐廳", "我想掛號看醫生 明天下午三點", "取消餐廳訂位 單號 A123"].into_iter().enumerate() {
        let number = format!("022345990{n}");
        let card = c.handle(&owner(&format!("/errand {number} {task}"))).await.unwrap();
        assert!(shows_a_code(&card.text).is_none(), "{task}: {}", card.text);
        let known = crate::preflight::Known {
            owner_named: !rt.owner_name.trim().is_empty(),
            region: crate::place_habits::for_number(&number, &crate::errands::home_region(&rt)),
        };
        let note = crate::preflight::local_note(crate::locale::notify_lang(), task, &known);
        if card.text.contains(&chat_head("ck_card_confirm").trim().to_string()) && !note.is_empty() {
            assert!(!card.text.contains(note.trim()), "the card's own warning stands in for the fixed note: {}", card.text);
        }
    }
}

#[tokio::test]
async fn checklist_reply_list_adds_a_state_line_only_when_a_checklist_is_saved() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-list").await;
    let c = rig.controller();
    let day = chrono::Local::now().date_naive() + chrono::Duration::days(4);
    let ask = c.handle(&owner(&format!("/errand {} 09:00 0223459815 訂餐廳", day.format("%Y-%m-%d")))).await.unwrap();
    c.handle(&press(&ask.buttons[0].data)).await.unwrap();
    let listed = c.handle(&owner("/errands")).await.unwrap();
    let saved = rig.state.errands.list().into_iter().find(|e| e.number == "0223459815").expect(&listed.text);
    assert!(saved.checklist.is_some(), "the saved call keeps the checklist");
    assert!(listed.text.lines().count() >= 3, "a state line under the row: {}", listed.text);
    let head = chat_head("ck_list_open");
    let state = listed.text.lines().find(|l| l.starts_with(head.trim())).unwrap_or_else(|| panic!("a labelled line: {}", listed.text));
    assert!(state.trim_start_matches(head.trim()).trim().len() > 1, "it names what is missing: {state}");
    assert!(shows_a_code(&listed.text).is_none(), "{}", listed.text);
    let mut over = saved.clone();
    over.status = "cancelled".into();
    assert!(super::checklist_list_state(&saved).is_some());
    assert!(super::checklist_list_state(&over).is_none(), "a call that is over reports nothing missing");
    let off = Rig::with_env_bot();
    off.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "off"}));
    phone_for(&off, "pixel-ck-list-off").await;
    let c = off.controller();
    let ask = c.handle(&owner(&format!("/errand {} 09:00 0223459816 訂餐廳", day.format("%Y-%m-%d")))).await.unwrap();
    c.handle(&press(&ask.buttons[0].data)).await.unwrap();
    let listed = c.handle(&owner("/errands")).await.unwrap();
    let saved = off.state.errands.list().into_iter().find(|e| e.number == "0223459816").expect(&listed.text);
    assert!(saved.checklist.is_none());
    // The old list, byte for byte: the date and weekday are the only part that moves.
    let rest = listed.text.strip_prefix(BASE_LIST_FLAG_OFF_HEAD).unwrap_or_else(|| panic!("{}", listed.text));
    let when = rest.strip_suffix("09:00").unwrap_or_else(|| panic!("{}", listed.text));
    assert!(when.chars().count() == 9 && when.contains('/') && when.contains('（') && when.ends_with('）'), "{}", listed.text);
    assert_eq!(listed.text.lines().count(), 2, "heading plus one row, no extra state line: {}", listed.text);
}

#[test]
fn checklist_reply_optional_is_one_line_and_never_a_question() {
    let view = json!({"spec": "restaurant.book", "sure": true, "label": "Book", "confirm": ["time"], "popup": [{"item": "address", "label": "Address"}]});
    let asked = [json!({"key": "time", "item": "time", "type": "datetime", "question": "What time?"})];
    let more = [
        json!({"key": "allergy", "item": "allergy", "type": "text", "question": "Any allergies?"}),
        json!({"key": "seating_pref", "item": "seating_pref", "type": "text", "question": "Where to sit?"}),
        json!({"key": "address", "item": "address", "type": "address", "question": "Address?"}),
    ];
    let offer = super::offer_of(Lang::En, &view, &asked, &more);
    assert!(offer.sure);
    assert_eq!(offer.missing, vec!["time".to_string()]);
    assert_eq!(offer.optional, vec!["allergy".to_string(), "seating_pref".to_string()], "the popup item is not in it");
    let texts = crate::locales_store::texts(crate::locales_store::TextFile::Chat, Lang::En);
    let head = texts.get("ck_card_more").unwrap_or("").split("{1}").next().unwrap_or("").to_string();
    assert!(!head.trim().is_empty());
    let lines: Vec<&str> = offer.text.lines().filter(|l| l.starts_with(head.trim())).collect();
    assert_eq!(lines.len(), 1, "{}", offer.text);
    assert!(!offer.text.contains("Any allergies?") && !offer.text.contains("Where to sit?"), "{}", offer.text);
    assert_eq!(offer.text.lines().filter(|l| l.starts_with("- ")).count(), 1, "one question for one missing item: {}", offer.text);
    let unsure = super::offer_of(Lang::En, &json!({"spec": "restaurant.cancel", "sure": false}), &[], &[]);
    assert!(!unsure.sure);
}

#[test]
fn checklist_reply_questions_follow_how_many_are_missing() {
    let view = json!({"spec": "restaurant.book", "sure": true});
    let keys = ["time", "party", "phone", "name", "reference_no"];
    let asked: Vec<Value> = keys.iter().map(|k| json!({"key": k, "item": k, "type": "text", "question": format!("Q {k}?")})).collect();
    for n in [1, 3, 5] {
        let offer = super::offer_of(Lang::En, &view, &asked[..n], &[]);
        assert_eq!(offer.missing.len(), n);
        assert_eq!(offer.text.lines().filter(|l| l.starts_with("- ")).count(), n, "{}", offer.text);
    }
}

#[tokio::test]
async fn checklist_reply_optional_detail_is_taken_and_does_not_hold_the_call() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-more").await;
    let c = rig.controller();
    let number = "0223459817";
    let card = c.handle(&owner(&format!("/errand {number} 訂餐廳"))).await.unwrap();
    let head = chat_head("ck_card_more");
    let line = card.text.lines().find(|l| l.starts_with(head.trim())).unwrap_or_else(|| panic!("{}", card.text));
    let labels = line.trim_start_matches(head.trim()).trim();
    let label = labels.split(['、', ',']).next().unwrap().trim().to_string();
    assert!(!label.is_empty(), "{line}");
    let sent = c.handle(&reply_owner(&format!("7點 2位\n{label}：SYNTH-OPT-1"))).await.unwrap();
    let (stored, note) = match rig.state.errands.list().into_iter().find(|e| e.number == number) {
        Some(saved) => (format!("{:?}", saved.answers), saved.answers.get("note").cloned().unwrap_or_default()),
        None => {
            let code = confirm_code_of(&sent).expect(&sent.text);
            let chat_key = access::chat_key(ENV_TELEGRAM, "42");
            let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", sent.text) };
            (body["answers"].to_string(), body["answers"]["note"].as_str().unwrap_or("").to_string())
        }
    };
    assert!(stored.contains("SYNTH-OPT-1"), "{stored}");
    assert!(!note.contains("SYNTH-OPT-1"), "not in the note: {note}");
}

#[tokio::test]
async fn checklist_reply_flag_on_without_a_spec_matches_the_old_bytes() {
    let rig = Rig::with_env_bot();
    rig.set(json!({"call_notify": false, "country_code": "886", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key"}));
    phone_for(&rig, "pixel-ck-nospec").await;
    let c = rig.controller();
    let out = c.handle(&owner("/errand 0223459818 我要投訴店家服務很差")).await.unwrap();
    assert_eq!(card_without_code(&out), BASE_CARD_COMPLAINT, "a task with no spec keeps the old card");
    let code = confirm_code_of(&out).expect(&out.text);
    let chat_key = access::chat_key(ENV_TELEGRAM, "42");
    let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", out.text) };
    assert!(body.get("ck_on").is_none() && body.get("spec").is_none() && body.get("ck_optional").is_none(), "{body}");
}

/// #390 review: a chat or MCP lookup of an errand call must not hand the
/// document number, birth date, address or phone to the outside service.
/// A call that is not an errand is unchanged.
#[tokio::test]
async fn privtr2_an_errand_call_transcript_sent_to_chat_hides_private_values() {
    let rig = Rig::new();
    let dialogue = "對方：番号は SYNTH-ID-9K2、誕生日は 1987-03-04、住所 SYNTH-ADDR-7Q4 Lane 9、電話 0900-123-987";
    let mut errand_call = rig.state.store.start("pixel-test", "0900000111", 16000, "active").await.unwrap();
    errand_call.write_uplink(&vec![42u8; 3200]);
    let errand_call = rig.state.store.finalize(errand_call, "ended").await;
    rig.state
        .store
        .save_notes(&errand_call.id, &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.into(), ..Default::default() })
        .await
        .unwrap();
    let spec = crate::errands::checklist::spec(crate::errands::checklist::SpecId { place: "clinic", action: "book" }).expect("clinic.book");
    let checklist = crate::errands::checklist::Checklist::from_spec(&spec);
    let mut v = serde_json::to_value(&checklist).unwrap();
    let items = v["items"].as_array_mut().unwrap();
    items.push(json!({"id": "address", "role": "give", "need": "if_asked", "share": "each_time", "ty": "address", "state": "open"}));
    let mut checklist: crate::errands::checklist::Checklist = serde_json::from_value(v).unwrap();
    let set = |c: &mut crate::errands::checklist::Checklist, id: &str, text: &str| {
        c.item_mut(id).unwrap().set_owner(crate::errands::checklist::Val { text: text.into(), norm: json!(text) }, "answers");
    };
    set(&mut checklist, "id_number", "SYNTH-ID-9K2");
    set(&mut checklist, "birth_date", "1987-03-04");
    set(&mut checklist, "address", "SYNTH-ADDR-7Q4 Lane 9");
    set(&mut checklist, "phone", "0900-123-987");
    rig.state.errands.insert(crate::errands::Errand {
        id: "ck-chat".into(),
        record_id: errand_call.id.clone(),
        number: "0223456789".into(),
        task: "診所預約".into(),
        status: crate::errands::ON_CALL.into(),
        attempts: 1,
        checklist: Some(checklist),
        ..Default::default()
    });

    let mut plain = rig.state.store.start("pixel-test", "0900000222", 16000, "active").await.unwrap();
    plain.write_uplink(&vec![42u8; 3200]);
    let plain = rig.state.store.finalize(plain, "ended").await;
    rig.state
        .store
        .save_notes(&plain.id, &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.into(), ..Default::default() })
        .await
        .unwrap();

    let ctrl = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    let errand = ctrl.call(&rt, "chat-priv", &errand_call.id).await;
    let Outcome::Call { call } = errand else { panic!("{errand:?}") };
    for secret in ["SYNTH-ID-9K2", "1987-03-04", "SYNTH-ADDR-7Q4", "0900-123-987"] {
        assert!(!call.transcript.contains(secret), "chat leaked {secret}: {}", call.transcript);
    }
    let other = ctrl.call(&rt, "chat-plain", &plain.id).await;
    let Outcome::Call { call: other } = other else { panic!("{other:?}") };
    assert!(other.transcript.contains("SYNTH-ID-9K2"), "a call that is not an errand stays as said: {}", other.transcript);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// #390 third review P1-1: an errand cancelled while its call is on (sealed
/// before the call's end) and an older record whose errand is sealed with no
/// masked copy: a chat or MCP lookup hands out none of its private values.
/// On 3a7b202b both leak.
#[tokio::test]
async fn privtr3_p1_1_a_cancelled_or_old_errand_call_sent_to_chat_hides_private_values() {
    let rig = Rig::new();
    let dialogue = "對方：番号は SYNTH-ID-9K2、誕生日は 1987-03-04、住所 SYNTH-ADDR-7Q4 Lane 9、電話 0900-123-987";
    let spec = crate::errands::checklist::spec(crate::errands::checklist::SpecId { place: "clinic", action: "book" }).expect("clinic.book");
    let mut v = serde_json::to_value(crate::errands::checklist::Checklist::from_spec(&spec)).unwrap();
    v["items"].as_array_mut().unwrap().push(json!({"id": "address", "role": "give", "need": "if_asked", "share": "each_time", "ty": "address", "state": "open"}));
    let mut checklist: crate::errands::checklist::Checklist = serde_json::from_value(v).unwrap();
    for (id, text) in [("id_number", "SYNTH-ID-9K2"), ("birth_date", "1987-03-04"), ("address", "SYNTH-ADDR-7Q4 Lane 9"), ("phone", "0900-123-987")] {
        checklist.item_mut(id).unwrap().set_owner(crate::errands::checklist::Val { text: text.into(), norm: json!(text) }, "answers");
    }
    let ctrl = rig.controller();
    let rt = rig.state.settings_store.snapshot();
    let mut seen = Vec::new();
    for (errand, legacy) in [("ck-chat-cancel", false), ("ck-chat-legacy", true)] {
        let mut call = rig.state.store.start("pixel-test", "0900000333", 16000, "active").await.unwrap();
        call.push_event(crate::errands::ERRAND_EVENT);
        call.write_uplink(&vec![42u8; 3200]);
        let call = rig.state.store.finalize(call, "ended").await;
        let mut c = checklist.clone();
        if legacy {
            c.seal();
        }
        rig.state.errands.insert(crate::errands::Errand {
            id: errand.into(),
            record_id: call.id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: if legacy { crate::errands::DONE.into() } else { crate::errands::ON_CALL.into() },
            attempts: 1,
            checklist: Some(c),
            ..Default::default()
        });
        let model_dialogue = if legacy {
            String::new()
        } else {
            rig.state.errands.testing_finish(errand);
            crate::errands::model_dialogue(&rig.state.errands, Some(errand), &call.id, dialogue)
        };
        rig.state
            .store
            .save_notes(&call.id, &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.into(), model_dialogue, ..Default::default() })
            .await
            .unwrap();
        let out = ctrl.call(&rt, "chat-priv3", &call.id).await;
        let Outcome::Call { call } = out else { panic!("{out:?}") };
        seen.push((errand, call.transcript));
    }
    let _ = std::fs::remove_dir_all(&rig.root);
    eprintln!("PRIVTR3 P1-1 chat transcripts={seen:?}");
    for (errand, transcript) in &seen {
        for secret in ["SYNTH-ID-9K2", "1987-03-04", "SYNTH-ADDR-7Q4", "0900-123-987"] {
            assert!(!transcript.contains(secret), "{errand}: chat leaked {secret}: {transcript}");
        }
    }
    assert!(seen[0].1.contains("番号は"), "the cancelled errand's masked words still go: {}", seen[0].1);
}

/// #390 third review P1-2: the AI's question reaches the command chat without
/// the document number in its text or the address on its buttons, and a
/// press still answers with the choice by its place, value and all. On
/// 3a7b202b the chat gets both values.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn privtr3_p1_2_a_chat_question_hides_private_values_and_its_button_answers_by_place() {
    let rig = Rig::with_env_bot();
    let c = rig.controller();
    rig.state.errands.set_question_hook(c.question_hook());
    let spec = crate::errands::checklist::spec(crate::errands::checklist::SpecId { place: "clinic", action: "book" }).expect("clinic.book");
    let mut v = serde_json::to_value(crate::errands::checklist::Checklist::from_spec(&spec)).unwrap();
    v["items"].as_array_mut().unwrap().push(json!({"id": "address", "role": "give", "need": "if_asked", "share": "each_time", "ty": "address", "state": "open"}));
    let mut checklist: crate::errands::checklist::Checklist = serde_json::from_value(v).unwrap();
    for (id, text) in [("id_number", "TEST-QX-719"), ("address", "SYNTH-ADDR-7Q4 Lane 9")] {
        checklist.item_mut(id).unwrap().set_owner(crate::errands::checklist::Val { text: text.into(), norm: json!(text) }, "answers");
    }
    let id = "e0123456789abcd3";
    rig.state.errands.insert(crate::errands::Errand {
        id: id.into(),
        number: "0223456789".into(),
        task: "診所預約".into(),
        status: crate::errands::ON_CALL.into(),
        attempts: 1,
        checklist: Some(checklist),
        ..Default::default()
    });
    let hooks = rig.state.errands.attach_call(id, "");
    let mut rx = c.subscribe();
    let ticket = hooks
        .ask_send(&json!({"question": "對方問證件號 TEST-QX-719 對嗎？送到哪裡？", "options": ["送到 SYNTH-ADDR-7Q4 Lane 9", "先不要"], "item": "other"}), Duration::from_secs(40))
        .unwrap();
    let push = rx.try_recv().unwrap();
    let labels: Vec<String> = push.out.buttons.iter().map(|b| b.label.clone()).collect();
    eprintln!("PRIVTR3 P1-2 chat text={:?} buttons={labels:?}", push.out.text);
    let pressed = c.handle(&press(&push.out.buttons[0].data)).await.unwrap();
    let answer = hooks.ask_wait(ticket).await;
    eprintln!("PRIVTR3 P1-2 pressed={:?} answer={answer}", pressed.text);
    for secret in ["TEST-QX-719", "SYNTH-ADDR-7Q4"] {
        assert!(!push.out.text.contains(secret), "{secret} in the chat: {}", push.out.text);
        assert!(!labels.iter().any(|l| l.contains(secret)), "{secret} on a button: {labels:?}");
    }
    assert!(answer["answer"].as_str().is_some_and(|a| a.contains("SYNTH-ADDR-7Q4 Lane 9")), "the press answers the choice as asked: {answer}");
}
