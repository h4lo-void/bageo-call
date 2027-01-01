// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The phone app's own text forwarding (`sms_forward`, off unless the owner turns
//! it on): a received text goes to the notification channels and is not kept.
//! The phone holds it in its queue until the answer here says `ok`. Only the ids
//! of texts already sent are kept, so a resend is not passed on twice.

use std::path::PathBuf;

use serde_json::{json, Value};
use tracing::info;

use crate::config::Settings;
use crate::embedded::format_incoming_sms_notification;
use crate::notify;
use crate::settings_store::SettingsStore;

const SENT_FILE: &str = "sms_forwarded.json";
const SENT_MAX: usize = 500;

/// One at a time: two copies of the same text must not both go out.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn ack(id: &str, ok: bool, notified: bool, error: &str) -> Value {
    let mut out = json!({
        "type": "incoming_sms_ack",
        "id": id,
        "ok": ok,
        "stored": false,
        "notified": notified,
    });
    if !error.is_empty() {
        out["error"] = json!(error);
    }
    out
}

fn sent_ids(path: &PathBuf) -> Vec<String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// `ok` tells the phone to drop the text from its queue: sent, sent before, or
/// nothing to send it to (switched off, no channel). `ok: false` keeps it for later.
pub(crate) async fn forward(
    store: &SettingsStore,
    base: &Settings,
    http: &reqwest::Client,
    msg: &Value,
) -> Value {
    let id = msg.get("id").and_then(Value::as_str).unwrap_or("").trim();
    let rt = store.snapshot();
    if !rt.sms_forward {
        return ack(id, true, false, "");
    }
    if id.is_empty() {
        return ack("", false, false, "missing_id");
    }
    let _one = SENDING.lock().await;
    let path = PathBuf::from(&base.calls_data_dir).join(SENT_FILE);
    let mut sent = sent_ids(&path);
    if sent.iter().any(|s| s == id) {
        return ack(id, true, false, "duplicate");
    }
    let eff = rt.effective(base);
    if !notify::notify_configured(&eff) {
        info!("sms forward: no notification channel is on");
        return ack(id, true, false, "no_channel");
    }
    let field = |k: &str| msg.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let (title, body) = format_incoming_sms_notification(
        field("from"),
        field("to"),
        field("device"),
        msg.get("text").and_then(Value::as_str).unwrap_or(""),
    );
    let notified = notify::notify_event(http, &eff, &title, &body).await;
    if notified {
        sent.push(id.to_string());
        let excess = sent.len().saturating_sub(SENT_MAX);
        sent.drain(..excess);
        if let Err(e) = crate::errands::write_atomic(&path, &serde_json::to_vec(&sent).unwrap_or_default()) {
            tracing::warn!("sms forward: sent ids not saved: {e}");
        }
    }
    info!("sms forward: notified={notified}");
    ack(id, notified, notified, if notified { "" } else { "send_failed" })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::http::StatusCode;
    use axum::routing::post;
    use axum::Router;

    use super::*;
    use crate::health_access_tests::make_test_app_state;

    /// A webhook channel on loopback that answers `status` and keeps what it got.
    async fn hook(status: StatusCode) -> (String, Arc<Mutex<Vec<String>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let seen = got.clone();
        let app = Router::new().route(
            "/",
            post(move |body: String| {
                seen.lock().unwrap().push(body);
                async move { status }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, got)
    }

    fn sms(id: &str, text: &str) -> Value {
        json!({"type": "incoming_sms", "id": id, "from": "+10000000000", "to": "SIM 1", "text": text, "sub_id": 1})
    }

    #[tokio::test]
    async fn off_by_default_and_sends_nothing() {
        let (mut state, root) = make_test_app_state("sms-relay-off");
        let (url, got) = hook(StatusCode::OK).await;
        state.settings.notify_webhook_url = url;
        state.sms = crate::sms_store::SmsStore::off();
        assert!(!state.settings_store.snapshot().sms_forward);
        let a = crate::embedded::handle_incoming_sms(&state, "phone", &sms("a", "Code 123456")).await;
        assert_eq!((a["ok"].as_bool(), a["notified"].as_bool()), (Some(true), Some(false)));
        assert!(got.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn on_sends_once_keeps_no_text_and_takes_any_script() {
        let (mut state, root) = make_test_app_state("sms-relay-on");
        let (url, got) = hook(StatusCode::OK).await;
        state.settings.notify_webhook_url = url;
        state.sms = crate::sms_store::SmsStore::off();
        state.settings_store.apply_patch(&json!({"sms_forward": true})).unwrap();
        let text = "line one\nline two \u{1F600} \u{0631}\u{0645}\u{0632} \u{0E23}\u{0E2B}\u{0E31}\u{0E2A} \u{8A8D}\u{8A3C}\u{30B3}\u{30FC}\u{30C9}";
        for _ in 0..2 {
            let a = crate::embedded::handle_incoming_sms(&state, "phone", &sms("a", text)).await;
            assert_eq!((a["ok"].as_bool(), a["stored"].as_bool()), (Some(true), Some(false)));
        }
        let got = got.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        for part in ["line one", "line two", "\u{1F600}", "\u{0631}\u{0645}\u{0632}", "\u{0E23}\u{0E2B}\u{0E31}\u{0E2A}", "\u{30B3}\u{30FC}\u{30C9}"] {
            assert!(got[0].contains(part), "{part} missing");
        }
        assert_eq!(std::fs::read_to_string(root.join(SENT_FILE)).ok().filter(|s| s.contains("line")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_failed_send_is_not_taken_and_can_go_again() {
        let (mut state, root) = make_test_app_state("sms-relay-fail");
        let (url, got) = hook(StatusCode::INTERNAL_SERVER_ERROR).await;
        state.settings.notify_webhook_url = url;
        state.settings_store.apply_patch(&json!({"sms_forward": true})).unwrap();
        for _ in 0..2 {
            let a = forward(&state.settings_store, &state.settings, &state.http, &sms("f", "x")).await;
            assert_eq!((a["ok"].as_bool(), a["error"].as_str()), (Some(false), Some("send_failed")));
        }
        assert!(got.lock().unwrap().len() >= 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn with_no_channel_the_phone_lets_the_text_go() {
        let (mut state, root) = make_test_app_state("sms-relay-none");
        state.settings.notify_webhook_url = String::new();
        state.settings.notify_gateway_url = String::new();
        state.settings.telegram_bot_token = String::new();
        state.settings_store.apply_patch(&json!({"sms_forward": true})).unwrap();
        let a = forward(&state.settings_store, &state.settings, &state.http, &sms("n", "x")).await;
        assert_eq!((a["ok"].as_bool(), a["error"].as_str()), (Some(true), Some("no_channel")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
