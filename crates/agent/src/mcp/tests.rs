// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The MCP interface end to end: off and silent by default, the token and
//! the browser origin, the protocol's methods, which tools each mode offers,
//! and that results carry no key or token.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use serde_json::{json, Value};

use super::*;
use crate::calls_http::{CallsState, PhoneDevices};
use crate::config::Settings;
use crate::settings_store::SettingsStore;

const TOKEN: &str = "mcp-test-token-0123456789";

struct Rig {
    root: PathBuf,
    state: CallsState,
}

impl Rig {
    /// MCP on with a token, calls off, no phones.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-mcp-{}", uuid::Uuid::new_v4().simple()));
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
        rig.set(json!({"gemini_api_key_clear": true, "mcp_enabled": true, "mcp_token": TOKEN, "mcp_calls": "off"}));
        rig
    }

    fn set(&self, patch: Value) {
        self.state.settings_store.apply_patch(&patch).unwrap();
    }

    fn controller(&self) -> Arc<Controller> {
        Controller::new(self.state.clone())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn headers(token: Option<&str>, origin: Option<&str>) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(t) = token {
        h.insert("authorization", HeaderValue::from_str(&format!("Bearer {t}")).unwrap());
    }
    if let Some(o) = origin {
        h.insert("origin", HeaderValue::from_str(o).unwrap());
    }
    h
}

fn rpc(method: &str, params: Value) -> Vec<u8> {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string().into_bytes()
}

async fn ask(c: &Controller, method: &str, params: Value) -> Value {
    let (status, body) = answer(c, &headers(Some(TOKEN), None), &rpc(method, params)).await;
    assert_eq!(status, StatusCode::OK);
    body.unwrap()
}

async fn tool_names(c: &Controller) -> Vec<String> {
    ask(c, "tools/list", json!({})).await["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn it_is_silent_until_enabled_with_a_token_and_needs_that_token() {
    let rig = Rig::new();
    let c = rig.controller();
    let body = rpc("ping", json!({}));
    rig.set(json!({"mcp_enabled": false}));
    assert_eq!(answer(&c, &headers(Some(TOKEN), None), &body).await, (StatusCode::NOT_FOUND, None));
    rig.set(json!({"mcp_enabled": true, "mcp_token_clear": true}));
    assert_eq!(answer(&c, &headers(Some(""), None), &body).await, (StatusCode::NOT_FOUND, None));
    rig.set(json!({"mcp_token": TOKEN}));
    assert_eq!(answer(&c, &headers(None, None), &body).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(answer(&c, &headers(Some("mcp-test-token-012345678"), None), &body).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(answer(&c, &headers(Some(TOKEN), None), &body).await.0, StatusCode::OK);
    // The settings page never sees the token.
    let page = rig.state.settings_store.masked_json();
    assert!(!page.to_string().contains(TOKEN));
    assert_eq!(page["mcp_token_set"], true);
}

#[tokio::test]
async fn a_browser_must_come_from_an_allowed_origin() {
    let rig = Rig::new();
    let c = rig.controller();
    let body = rpc("ping", json!({}));
    assert_eq!(answer(&c, &headers(Some(TOKEN), Some("https://evil.example")), &body).await.0, StatusCode::FORBIDDEN);
    rig.set(json!({"mcp_allowed_origins": ["https://App.Example/", "not a url", "ftp://x"]}));
    assert_eq!(rig.state.settings_store.snapshot().mcp_allowed_origins, vec!["https://app.example".to_string()]);
    assert_eq!(answer(&c, &headers(Some(TOKEN), Some("https://app.example")), &body).await.0, StatusCode::OK);
    assert_eq!(answer(&c, &headers(Some(TOKEN), Some("https://app.example.evil")), &body).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn it_speaks_the_protocol() {
    let rig = Rig::new();
    let c = rig.controller();
    let init = ask(&c, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}})).await;
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "bageo");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    let newer = ask(&c, "initialize", json!({"protocolVersion": "2099-01-01"})).await;
    assert_eq!(newer["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    assert_eq!(ask(&c, "ping", json!({})).await["result"], json!({}));
    assert_eq!(ask(&c, "resources/list", json!({})).await["error"]["code"], -32601);
    // A notification: accepted, nothing to answer.
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string();
    assert_eq!(answer(&c, &headers(Some(TOKEN), None), note.as_bytes()).await, (StatusCode::ACCEPTED, None));
    // Not JSON, a batch, an unknown protocol version.
    let (status, body) = answer(&c, &headers(Some(TOKEN), None), b"{oops").await;
    assert_eq!((status, body.unwrap()["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!(-32700)));
    let batch = format!("[{}]", String::from_utf8(rpc("ping", json!({}))).unwrap());
    assert_eq!(answer(&c, &headers(Some(TOKEN), None), batch.as_bytes()).await.0, StatusCode::BAD_REQUEST);
    let mut old = headers(Some(TOKEN), None);
    old.insert("mcp-protocol-version", HeaderValue::from_static("2024-01-01"));
    assert_eq!(answer(&c, &old, &rpc("ping", json!({}))).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_call_tools_follow_the_setting() {
    let rig = Rig::new();
    let c = rig.controller();
    let looks = ["get_status", "list_calls", "get_call", "list_tasks", "list_errands", "find_contacts"];
    assert_eq!(tool_names(&c).await, looks);
    // Off: asking for a call anyway is an unknown tool.
    let r = ask(&c, "tools/call", json!({"name": "request_call", "arguments": {"target": "0912345678", "task": "x"}})).await;
    assert_eq!(r["error"]["code"], -32602);
    rig.set(json!({"mcp_calls": "confirm"}));
    let names = tool_names(&c).await;
    assert!(names.contains(&"request_call".to_string()) && names.contains(&"cancel_call".to_string()));
    assert!(!names.contains(&"say_to_call".to_string()));
    rig.set(json!({"mcp_calls": "direct"}));
    assert!(tool_names(&c).await.contains(&"say_to_call".to_string()));
    rig.set(json!({"mcp_calls": "anything else"}));
    assert_eq!(rig.state.settings_store.snapshot().mcp_calls, "off");
}

/// Timeout, HTTP 500, a dropped connection, and a garbled reply: MCP says so and does not dial.
#[tokio::test]
async fn request_call_says_when_the_model_cannot_be_reached() {
    for mode in ["hang", "500", "drop", "garbage"] {
        let base = crate::preflight::failing_model(mode).await;
        let rig = Rig::new();
        rig.set(json!({"mcp_calls": "direct", "errand_checklist": "restaurant.book", "gemini_api_key": "test-kind-key", "country_code": "886", "call_notify": false}));
        let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
        rig.state.control.register_client("pixel-mcp-off".into(), sink).await;
        rig.state.errands.sims.note("pixel-mcp-off", 1, "tw");
        let c = Controller::with(rig.state.clone(), std::time::Duration::from_secs(120), &base);
        let rt = rig.state.settings_store.snapshot();
        let v = crate::preflight::with_model_base(&base, async {
            call_tool(&c, &rt, "request_call", &json!({"target": "0223456789", "task": "訂餐廳 明晚七點 兩位"})).await
        })
        .await;
        let want = crate::control::owner_fail_line("model_unreachable").unwrap_or_default();
        let text = v["content"][0]["text"].as_str().unwrap_or("");
        assert!(text.contains(want.trim()) && !text.contains("model_unreachable"), "{mode}: {text}");
        assert_eq!(v["isError"], json!(true), "{mode}");
        assert_eq!(v["structuredContent"]["message"], json!(want), "{mode}");
        assert!(rig.state.errands.list().is_empty(), "{mode} created an errand");
    }
}

/// Only model_unreachable is an owner-language sentence. The other checklist
/// refusals keep the original JSON result.
#[test]
fn mcp_keeps_the_original_refusal_except_model_unreachable() {
        let rig = Rig::new();
        let c = rig.controller();
        let rt = c.settings();
        for code in ["bad_spec", "spec_mismatch", "need_reference"] {
            let v = result(&c, &rt, &Outcome::Failed { code: code.into() });
            assert!(v.get("structuredContent").and_then(|s| s.get("message")).is_none(), "{code} {v}");
            let text = v["content"][0]["text"].as_str().unwrap_or("");
            assert!(text.contains(code), "{code}: {text}");
            assert_eq!(v["structuredContent"]["code"], code);
            assert_eq!(v["isError"], true);
        }
        let v = result(&c, &rt, &Outcome::Failed { code: "model_unreachable".into() });
        let want = crate::control::owner_fail_line("model_unreachable").unwrap_or_default();
        assert_eq!(v["content"][0]["text"], want);
        assert_eq!(v["structuredContent"]["message"], want);
        assert!(!v["content"][0]["text"].as_str().unwrap_or("").contains("model_unreachable"));
}

#[tokio::test]
async fn a_call_request_is_checked_and_counted() {
    let rig = Rig::new();
    let c = rig.controller();
    rig.set(json!({"mcp_calls": "confirm", "mcp_errands_per_hour": 2}));
    let call = |target: &str| json!({"name": "request_call", "arguments": {"target": target, "task": "訂今天下午四點半兩份雞排"}});
    // Emergency numbers never get that far; no phone is said at once.
    let r = ask(&c, "tools/call", call("110")).await;
    assert_eq!((r["result"]["isError"].clone(), r["result"]["structuredContent"]["code"].clone()), (json!(true), json!("not_allowed")));
    let r = ask(&c, "tools/call", call("0912345678")).await;
    assert_eq!(r["result"]["structuredContent"]["code"], "no_phone");
    let r = ask(&c, "tools/call", json!({"name": "request_call", "arguments": {"target": "0912345678", "task": "  "}})).await;
    assert_eq!(r["result"]["structuredContent"]["code"], "no_task");
    rig.set(json!({"mcp_errands_per_hour": 0}));
    let r = ask(&c, "tools/call", call("0912345678")).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "too_many");
}

#[tokio::test]
async fn the_look_tools_answer_and_check_their_arguments() {
    let rig = Rig::new();
    let c = rig.controller();
    let r = ask(&c, "tools/call", json!({"name": "get_status", "arguments": {}})).await;
    assert_eq!(r["result"]["isError"], false);
    assert_eq!(r["result"]["structuredContent"]["kind"], "status");
    assert_eq!(r["result"]["content"][0]["type"], "text");
    let r = ask(&c, "tools/call", json!({"name": "list_calls", "arguments": {"day": "today", "only": "missed", "limit": 3}})).await;
    assert_eq!(r["result"]["structuredContent"], json!({"kind": "calls", "calls": []}));
    let r = ask(&c, "tools/call", json!({"name": "list_calls", "arguments": {"day": "someday"}})).await;
    assert_eq!((r["result"]["isError"].clone(), r["result"]["structuredContent"]["code"].clone()), (json!(true), json!("bad_day")));
    let r = ask(&c, "tools/call", json!({"name": "get_call", "arguments": {"id": "c-missing"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "not_found");
    let r = ask(&c, "tools/call", json!({"name": "get_call", "arguments": {"id": "../x"}})).await;
    assert_eq!(r["result"]["structuredContent"]["code"], "bad_ref");
}

#[test]
fn results_carry_no_key_or_token() {
    let rig = Rig::new();
    let c = rig.controller();
    let rt = c.settings();
    let o = Outcome::Failed { code: format!("boom {TOKEN} console-secret-token") };
    let v = c.outcome_json(&rt, &o);
    let s = v.to_string();
    assert!(!s.contains(TOKEN) && !s.contains("console-secret-token"), "{s}");
    assert_eq!(v["kind"], "failed");
}

#[tokio::test]
async fn oversized_body_and_url_encoded_secrets_are_handled() {
    let rig = Rig::new();
    rig.set(json!({"openclaw_token": "sec/ret?tok=123456"}));
    let c = rig.controller();
    let big = vec![b'a'; 64 * 1024 + 1];
    assert_eq!(answer(&c, &headers(Some(TOKEN), None), &big).await, (StatusCode::PAYLOAD_TOO_LARGE, None));
    let mut upper_bearer = HeaderMap::new();
    upper_bearer.insert("authorization", HeaderValue::from_str(&format!("BEARER {TOKEN}")).unwrap());
    assert_eq!(answer(&c, &upper_bearer, &rpc("ping", json!({}))).await.0, StatusCode::OK);
    let rt = c.settings();
    let o = Outcome::Failed {
        code: "raw=sec/ret?tok=123456 up=sec%2Fret%3Ftok%3D123456 low=sec%2fret%3ftok%3d123456".into(),
    };
    let s = c.outcome_json(&rt, &o).to_string();
    assert!(!s.contains("123456"), "{s}");
}

#[tokio::test]
async fn tool_argument_and_cancel_validation_errors_are_reported() {
    let rig = Rig::new();
    rig.set(json!({"mcp_calls": "confirm"}));
    let c = rig.controller();
    let r = ask(&c, "tools/call", json!({"name": "cancel_call", "arguments": {"id": "   "}})).await;
    assert_eq!((r["result"]["isError"].clone(), r["result"]["structuredContent"]["code"].clone()), (json!(true), json!("no_ref")));
    let r = ask(&c, "tools/call", json!({"name": "get_status", "arguments": ["not-an-object"]})).await;
    assert_eq!((r["result"]["isError"].clone(), r["result"]["structuredContent"]["code"].clone()), (json!(true), json!("bad_arguments")));
    let r = ask(&c, "tools/call", json!({"name": "no_such_tool", "arguments": {}})).await;
    assert_eq!(r["error"]["code"], -32602);
}

/// The inbound command API as an MCP client reaches it: the MCP token works only
/// while MCP is on, and then only for what MCP allows.
async fn inbound(c: &Arc<Controller>, token: &str, channel: &str, sender: &str, text: &str) -> (StatusCode, Value) {
    let mut h = HeaderMap::new();
    h.insert("authorization", HeaderValue::from_str(&format!("Bearer {token}")).unwrap());
    let req = InboundCommandReq { text: text.into(), channel_id: channel.into(), sender_id: sender.into(), reply: false, token: String::new() };
    let r = post_control_inbound(axum::extract::State(c.clone()), h, axum::Json(req)).await;
    let status = r.status();
    let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_mcp_token_cannot_change_anything_through_the_command_api_when_mcp_may_only_look() {
    let rig = Rig::new();
    let c = rig.controller();
    // Looking is fine.
    let (s, v) = inbound(&c, TOKEN, "home-assistant", "ha", "/status").await;
    assert_eq!((s, v["ok"].clone()), (StatusCode::OK, json!(true)), "{v}");
    // Lists, calls, the phone's mode and to-dos are not for it.
    for cmd in ["/block 0912000555 推銷", "/white 0912000556", "/errand 0912000557 問營業時間", "/mode 1 normal", "/ignore 1", "1"] {
        let (s, v) = inbound(&c, TOKEN, "home-assistant", "ha", cmd).await;
        assert_eq!(s, StatusCode::OK, "{cmd}: {v}");
        assert!(v["buttons"].as_array().map_or(true, |b| b.is_empty()), "{cmd} asked to confirm: {v}");
    }
    assert!(rig.state.contacts.lookup("0912000555", None).is_none(), "the MCP token changed the blacklist");
    assert!(rig.state.contacts.lookup("0912000556", None).is_none(), "the MCP token changed the whitelist");
    assert!(rig.state.errands.list().is_empty(), "the MCP token made a call");
    // MCP switched off: the token opens nothing.
    rig.set(json!({"mcp_enabled": false}));
    let (s, _) = inbound(&c, TOKEN, "home-assistant", "ha", "/status").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_command_api_keeps_a_chats_sender_list() {
    let rig = Rig::new();
    rig.set(json!({"notify_channels": [
        {"kind": "telegram", "name": "Family", "enabled": true, "token": "456:CHANNELTOKEN", "target": "-1001", "control": true, "control_users": ["7"]},
    ]}));
    let c = rig.controller();
    let (s, _) = inbound(&c, TOKEN, "Family", "9", "/status").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a sender not on the list");
    let (s, _) = inbound(&c, TOKEN, "Family", "7", "/status").await;
    assert_eq!(s, StatusCode::OK);
}

#[test]
fn who_an_inbound_request_is_from() {
    let rig = Rig::new();
    let mut rt = (*rig.state.settings_store.snapshot()).clone();
    use crate::control::ApiCaller;
    assert_eq!(inbound_caller(&rt, "pw-test", "pw-test"), Some(ApiCaller::Owner));
    assert_eq!(inbound_caller(&rt, "pw-test", TOKEN), Some(ApiCaller::Mcp));
    assert_eq!(inbound_caller(&rt, "pw-test", "nope"), None);
    assert_eq!(inbound_caller(&rt, "", ""), None, "an MCP token is set: no token, no entry");
    rt.mcp_enabled = false;
    assert_eq!(inbound_caller(&rt, "pw-test", TOKEN), None, "MCP off: its token opens nothing");
    rt.mcp_token = String::new();
    assert_eq!(inbound_caller(&rt, "", ""), Some(ApiCaller::Owner), "no password and no token: as open as the console");
}

#[tokio::test]
async fn inbound_reply_push_skips_ambiguous_kind_and_matches_id_or_unique_name() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        }
    });
    let url = format!("http://{addr}/hook");
    let rig = Rig::new();
    rig.set(json!({"notify_channels": [
        {"id": "wh-1", "kind": "webhook", "name": "Ops", "enabled": true, "url": url},
        {"id": "wh-2", "kind": "webhook", "name": "Alerts", "enabled": true, "url": url},
    ]}));
    let c = rig.controller();
    let call_reply = |ch: &str| {
        let mut h = HeaderMap::new();
        h.insert("authorization", HeaderValue::from_str(&format!("Bearer {TOKEN}")).unwrap());
        let req = InboundCommandReq { text: "/status".into(), channel_id: ch.into(), sender_id: "".into(), reply: true, token: String::new() };
        post_control_inbound(axum::extract::State(c.clone()), h, axum::Json(req))
    };
    let body_of = |r: axum::response::Response| async move {
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice::<Value>(&b).unwrap()
    };

    // Ambiguous kind across 2 enabled webhooks must not push blindly.
    assert_eq!(body_of(call_reply("webhook").await).await["pushed"], false);
    // Unique name and exact id both push cleanly.
    assert_eq!(body_of(call_reply("Alerts").await).await["pushed"], true);
    assert_eq!(body_of(call_reply("wh-1").await).await["pushed"], true);
}

const ACTION_TOOLS: [&str; 4] = ["decide_task", "answer_ai_question", "set_phone_mode", "set_contact_list"];

fn code_of(r: &Value) -> String {
    r["result"]["structuredContent"]["code"].as_str().unwrap_or("").to_string()
}

impl Rig {
    async fn task(&self, id: &str) {
        let task: crate::tasks::TaskRecord = serde_json::from_value(json!({
            "id": id,
            "created_at": "2026-11-15T10:00:00+08:00",
            "updated_at": "2026-11-15T10:00:00+08:00",
            "call_id": "",
            "serial": "pixel-test",
            "caller_id": "0912345678",
            "status": "pending",
            "intent": "message",
            "summary": "王小明想改約時間",
            "transcript": "",
            "reply_method": "other"
        }))
        .unwrap();
        self.state.task_store.create(task).await.unwrap();
    }

    /// A command chat the confirmation card can reach, and a subscriber so the
    /// push is not dropped.
    fn owner_chat(&self, c: &Controller) -> tokio::sync::broadcast::Receiver<crate::control::Push> {
        self.set(json!({"telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true}));
        c.subscribe()
    }
}

#[tokio::test]
async fn owner_action_tools_are_hidden_until_allowed_and_reject_bad_arguments() {
    let rig = Rig::new();
    let c = rig.controller();
    let looks = ["get_status", "list_calls", "get_call", "list_tasks", "list_errands", "find_contacts"];
    assert_eq!(tool_names(&c).await, looks);
    for name in ACTION_TOOLS {
        let r = ask(&c, "tools/call", json!({"name": name, "arguments": {}})).await;
        assert_eq!(r["error"]["code"], -32602, "{name} offered while off");
    }
    rig.set(json!({"mcp_actions": "nope"}));
    assert_eq!(rig.state.settings_store.snapshot().mcp_actions, "off");
    rig.set(json!({"mcp_actions": "confirm"}));
    let names = tool_names(&c).await;
    for name in ACTION_TOOLS {
        assert!(names.contains(&name.to_string()), "{name} missing");
    }
    for look in looks {
        assert!(names.contains(&look.to_string()), "{look} dropped");
    }
    assert!(!names.contains(&"request_call".to_string()), "calls permission is separate");
    let listed = ask(&c, "tools/list", json!({})).await;
    for t in listed["result"]["tools"].as_array().unwrap() {
        if ACTION_TOOLS.contains(&t["name"].as_str().unwrap()) {
            assert_eq!(t["annotations"]["readOnlyHint"], false, "{}", t["name"]);
        }
    }
    // Existing look tools still answer.
    let r = ask(&c, "tools/call", json!({"name": "get_status", "arguments": {}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "status");

    rig.task("task-mcp-bad").await;
    let r = ask(&c, "tools/call", json!({"name": "decide_task", "arguments": {"id": "task-mcp-bad", "approve": "yes"}})).await;
    assert_eq!(code_of(&r), "bad_arguments");
    let r = ask(&c, "tools/call", json!({"name": "decide_task", "arguments": {"id": "", "approve": true}})).await;
    assert_eq!(code_of(&r), "no_ref");
    let r = ask(&c, "tools/call", json!({"name": "decide_task", "arguments": {"id": "../x", "approve": false}})).await;
    assert_eq!(code_of(&r), "bad_ref");
    assert_eq!(rig.state.task_store.get("task-mcp-bad").await.unwrap().status, crate::tasks::TaskStatus::Pending);

    let r = ask(&c, "tools/call", json!({"name": "answer_ai_question", "arguments": {"text": "  "}})).await;
    assert_eq!(code_of(&r), "empty_text");
    let r = ask(&c, "tools/call", json!({"name": "set_phone_mode", "arguments": {"mode": "carrier"}})).await;
    assert_eq!(code_of(&r), "bad_mode");
    let r = ask(&c, "tools/call", json!({"name": "set_phone_mode", "arguments": {"mode": "ai"}})).await;
    assert_eq!(code_of(&r), "bad_phone", "no phone, and not exactly one");
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "vip", "number": "0912345678"}})).await;
    assert_eq!(code_of(&r), "bad_kind");
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "blacklist", "number": "12"}})).await;
    assert_eq!(code_of(&r), "bad_number");
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "黑名單", "number": "0912345678", "name": "王"}})).await;
    assert_ne!(code_of(&r), "bad_kind", "the list name in Chinese is the same list");
    assert!(rig.state.contacts.lookup("0912345678", None).is_none(), "confirm was not set up: nothing saved");
}

#[tokio::test]
async fn confirm_asks_in_the_chat_and_changes_nothing_until_yes() {
    let rig = Rig::new();
    rig.set(json!({"mcp_actions": "confirm"}));
    rig.task("task-mcp-ask").await;
    let (sink, mut phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.phones.connected_as("pixel-mcp-ask", sink, &json!({"phone_mode": "ai"}), true);
    let c = rig.controller();
    let mut cards = rig.owner_chat(&c);
    let r = ask(&c, "tools/call", json!({"name": "decide_task", "arguments": {"id": "task-mcp-ask", "approve": false}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "confirm", "{r}");
    assert_eq!(rig.state.task_store.get("task-mcp-ask").await.unwrap().status, crate::tasks::TaskStatus::Pending);
    let card = cards.try_recv().expect("the owner's card");
    assert!(card.out.text.starts_with("MCP · "), "{}", card.out.text);
    assert_eq!(card.out.buttons.len(), 2);

    let r = ask(&c, "tools/call", json!({"name": "set_phone_mode", "arguments": {"mode": "normal"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "confirm", "{r}");
    assert_eq!(rig.state.phones.mode_of("pixel-mcp-ask"), Some(crate::calls_http::PhoneMode::Ai));
    assert!(
        crate::callback::test_socket::next_json(&mut phone, std::time::Duration::from_millis(200)).await.is_none(),
        "confirm must not send set_mode"
    );
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "whitelist", "number": "0912000111", "name": "王小明"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "confirm", "{r}");
    assert!(rig.state.contacts.lookup("0912000111", None).is_none());
    let r = ask(&c, "tools/call", json!({"name": "answer_ai_question", "arguments": {"text": "兩位，姓王"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "confirm", "{r}");

    // The yes on the to-do card is what changes the status.
    let yes = card.out.buttons[0].data.clone();
    let pressed = c
        .handle(&crate::control::Inbound {
            channel_id: crate::control::ENV_TELEGRAM.into(),
            platform: "telegram".into(),
            chat_id: "42".into(),
            sender_id: "42".into(),
            body: crate::control::Body::Button(yes),
            message_id: "77".into(),
            reply_to_bot: false,
            direct: false,
        })
        .await
        .unwrap();
    assert!(!pressed.text.is_empty());
    assert_eq!(rig.state.task_store.get("task-mcp-ask").await.unwrap().status, crate::tasks::TaskStatus::Ignored);
}

#[tokio::test]
async fn direct_changes_the_to_do_the_phone_and_the_list() {
    let rig = Rig::new();
    rig.set(json!({"mcp_actions": "direct"}));
    rig.task("task-mcp-do").await;
    let (sink, mut phone) = crate::callback::test_socket::phone_socket().await;
    rig.state.phones.connected_as("pixel-mcp-do", sink, &json!({"phone_mode": "ai"}), true);
    let c = rig.controller();
    let r = ask(&c, "tools/call", json!({"name": "decide_task", "arguments": {"id": "task-mcp-do", "approve": false}})).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["kind"], "decided", "{r}");
    assert_eq!(rig.state.task_store.get("task-mcp-do").await.unwrap().status, crate::tasks::TaskStatus::Ignored);

    let c2 = c.clone();
    let switched = tokio::spawn(async move {
        ask(&c2, "tools/call", json!({"name": "set_phone_mode", "arguments": {"mode": "normal"}})).await
    });
    let msg = crate::callback::test_socket::next_json(&mut phone, std::time::Duration::from_secs(5)).await.expect("set_mode request");
    assert_eq!((msg["type"].as_str(), msg["mode"].as_str()), (Some("set_mode"), Some("normal")), "{msg}");
    rig.state.phones.on_mode_reply(
        "pixel-mcp-do",
        &json!({"type": "set_mode_result", "id": msg["id"], "ok": true, "mode": "normal", "error": ""}),
    );
    let r = switched.await.unwrap();
    assert_eq!(r["result"]["structuredContent"]["kind"], "mode_set", "{r}");
    assert_eq!(rig.state.phones.mode_of("pixel-mcp-do"), Some(crate::calls_http::PhoneMode::Normal));

    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "stall", "number": "0912000222", "name": "李"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "contact_kind_set", "{r}");
    let saved = rig.state.contacts.lookup("0912000222", None).expect("list changed");
    assert_eq!(saved.kind, "stall");
    // A name in another script, and a joined emoji, stay a label.
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "blacklist", "number": "0912000333", "name": "山田👨‍👩‍👧‍👦"}})).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(rig.state.contacts.lookup("0912000333", None).unwrap().name, "山田👨‍👩‍👧‍👦");

    let r = ask(&c, "tools/call", json!({"name": "answer_ai_question", "arguments": {"text": "沒有問題要答"}})).await;
    assert_eq!(code_of(&r), "nothing_to_answer");
    // Look tools are unchanged.
    let r = ask(&c, "tools/call", json!({"name": "list_tasks", "arguments": {}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "tasks");

    // Two phones and an empty name: refused, no request to either.
    let (sink2, mut phone2) = crate::callback::test_socket::phone_socket().await;
    rig.state.phones.connected_as("pixel-mcp-two", sink2, &json!({"phone_mode": "ai"}), true);
    let r = ask(&c, "tools/call", json!({"name": "set_phone_mode", "arguments": {"phone": "", "mode": "ai"}})).await;
    assert_eq!(code_of(&r), "bad_phone", "{r}");
    assert!(crate::callback::test_socket::next_json(&mut phone, std::time::Duration::from_millis(200)).await.is_none());
    assert!(crate::callback::test_socket::next_json(&mut phone2, std::time::Duration::from_millis(200)).await.is_none());
}

#[tokio::test]
async fn owner_actions_share_an_hourly_cap() {
    let rig = Rig::new();
    rig.set(json!({"mcp_actions": "direct"}));
    let c = rig.controller();
    for i in 0..ACTIONS_PER_HOUR {
        let number = format!("09124{i:05}");
        let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "whitelist", "number": number}})).await;
        assert_eq!(r["result"]["structuredContent"]["kind"], "contact_kind_set", "{i}: {r}");
    }
    let r = ask(&c, "tools/call", json!({"name": "set_contact_list", "arguments": {"kind": "whitelist", "number": "0912499999"}})).await;
    assert_eq!(r["result"]["structuredContent"]["kind"], "too_many", "{r}");
    assert_eq!(r["result"]["structuredContent"]["limit"], ACTIONS_PER_HOUR);
    assert!(rig.state.contacts.lookup("0912499999", None).is_none());
}
