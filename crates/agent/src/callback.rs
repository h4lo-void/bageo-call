// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Outbound callback routing: idle control WS → `place_call` → session tracking.
//!
//! Phone idle control client (`AgentControlClient`) sends hello with `mode=CONTROL_IDLE`.
//! Fulfillment (`ReplyMethod::Phone`) pushes `callback_requested`, then dispatches
//! `place_call` only when: user confirmed + number on `callback_whitelist` and
//! callable from the SIM's country ([`callback_check`]) + idle control client
//! connected (never auto-dials; empty whitelist = fail-closed).
//!
//! The same connection carries text messages to callers (appointments):
//! `send_sms` out, `send_sms_result` and `send_sms_delivered` back, only to
//! apps whose hello says `supports_sms` ([`ControlRegistry::send_sms_on`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::ws::{Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::SinkExt;
use serde_json::{json, Value};
use tokio::sync::{oneshot, Mutex};
use tracing::{info, warn};
use uuid::Uuid;

use crate::phone_calendar::{
    self, BookRequest, Busy, CalendarError, CalendarPort, Capability, EventRef, EventStatus, LateWrite,
    MoveRequest, Op, Reply, Span, Written,
};
use crate::tasks::TaskStore;

pub type WsSink = Arc<Mutex<SplitSink<WebSocket, Message>>>;

/// Outbound callback session phases (agent-side state machine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackPhase {
    /// Task queued; `place_call` not yet sent.
    Queued,
    /// `place_call` sent; waiting for phone dial / OFFHOOK.
    Dialing,
    /// OFFHOOK + uplink path ready (`outbound_ready` from phone).
    Connected,
    /// Dial or bridge failed.
    Failed,
    /// Call ended normally.
    Done,
}

#[derive(Debug, Clone)]
pub struct CallbackSession {
    pub task_id: String,
    pub number: String,
    pub call_id: String,
    pub serial: String,
    pub phase: CallbackPhase,
    /// The SIM (Android subscription id) of the call the task came from, when the
    /// call-back goes out on that same phone.
    pub sub_id: Option<i64>,
}

impl CallbackSession {
    pub fn new(task_id: impl Into<String>, number: impl Into<String>) -> Self {
        Self {
            task_id: task_id.into(),
            number: number.into(),
            call_id: String::new(),
            serial: String::new(),
            phase: CallbackPhase::Queued,
            sub_id: None,
        }
    }

    pub fn advance(&mut self, phase: CallbackPhase) {
        self.phase = phase;
    }
}

/// Build the WS JSON command payload for the phone to place an outbound callback.
///
/// Returns `{"type":"place_call","number":"…","call_id":"…","task_id":"…"}`, plus
/// `"sub_id"` when the SIM the call came in on is known (older apps ignore it and
/// dial on their default SIM).
pub fn start_callback_request(session: &mut CallbackSession, call_id: Option<&str>) -> Value {
    let call_id = call_id
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    session.call_id = call_id.clone();
    session.advance(CallbackPhase::Dialing);
    let mut payload = json!({
        "type": "place_call",
        "number": session.number,
        "call_id": call_id,
        "task_id": session.task_id,
    });
    if let Some(sub) = session.sub_id {
        payload["sub_id"] = json!(sub);
    }
    payload
}

/// Phone acknowledged dial intent (`place_call_ack` or `place_call_failed`).
pub fn on_place_call_result(session: &mut CallbackSession, ok: bool) {
    session.advance(if ok {
        CallbackPhase::Dialing
    } else {
        CallbackPhase::Failed
    });
}

/// Phone reached OFFHOOK and reused the uplink inject path (`outbound_ready`).
pub fn on_outbound_ready(session: &mut CallbackSession) {
    session.advance(CallbackPhase::Connected);
}

/// Cellular session ended (`call_end` or WS drop while Connected).
pub fn on_call_end(session: &mut CallbackSession, failed: bool) {
    session.advance(if failed {
        CallbackPhase::Failed
    } else {
        CallbackPhase::Done
    });
}

/// What became of a text message the agent asked a phone to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmsOutcome {
    Sent,
    /// No control connection from that phone (or it dropped before answering).
    Offline,
    /// The app's hello did not say `supports_sms` (an older app).
    Unsupported,
    /// No `send_sms_result` in time.
    Timeout,
    /// A message with this id is already waiting for its result (not sent twice).
    Busy,
    /// The phone's error code (one of [`SMS_ERROR_CODES`]).
    Failed(String),
}

/// Error codes a phone may answer `send_sms` with; anything else reads as `generic_failure`.
pub const SMS_ERROR_CODES: [&str; 8] = [
    "no_permission",
    "bad_request",
    "no_service",
    "radio_off",
    "sim_not_found",
    "generic_failure",
    "timeout",
    "exception",
];
/// How long the agent waits for `send_sms_result` (the phone gives up after 60 s).
pub const SMS_RESULT_WAIT: Duration = Duration::from_secs(90);
const SMS_ID_MAX: usize = 64;
/// Texts whose result is remembered ([`ControlRegistry::sms_outcome`]), and
/// tasks whose call's SIM is remembered for a call-back: the newest this many.
const RECENT_MAX: usize = 256;

/// `{"type":"send_sms","id":…,"to":…,"text":…}` for the phone, with `"sub_id"`
/// (the SIM to send from) when given; an app that does not know it uses its default SIM.
pub fn send_sms_payload(id: &str, to: &str, text: &str, sub_id: Option<i64>) -> Value {
    let mut payload = json!({ "type": "send_sms", "id": id, "to": to, "text": text });
    if let Some(sub) = sub_id {
        payload["sub_id"] = json!(sub);
    }
    payload
}

/// Digits only, with an optional leading `+`.
fn sms_to_ok(to: &str) -> bool {
    let digits = to.strip_prefix('+').unwrap_or(to);
    (3..=20).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit())
}

/// A phone's `send_sms_result`: the message id and what happened.
pub fn parse_sms_result(msg: &Value) -> Option<(String, SmsOutcome)> {
    if msg.get("type")?.as_str()? != "send_sms_result" {
        return None;
    }
    let id = msg.get("id")?.as_str()?.to_string();
    if msg.get("ok").and_then(Value::as_bool) == Some(true) {
        return Some((id, SmsOutcome::Sent));
    }
    let code = msg.get("error").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let code = if SMS_ERROR_CODES.contains(&code) {
        code
    } else {
        "generic_failure"
    };
    Some((id, SmsOutcome::Failed(code.to_string())))
}

/// A phone's `send_sms_delivered` (the carrier's delivery report): message id and
/// whether it reached the recipient.
pub fn parse_sms_delivered(msg: &Value) -> Option<(String, bool)> {
    if msg.get("type")?.as_str()? != "send_sms_delivered" {
        return None;
    }
    let id = msg.get("id")?.as_str()?.to_string();
    Some((id, msg.get("ok").and_then(Value::as_bool) == Some(true)))
}

/// A map that keeps only its newest [`RECENT_MAX`] keys.
#[derive(Debug)]
struct Recent<V> {
    entries: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V> Default for Recent<V> {
    fn default() -> Self {
        Self { entries: HashMap::new(), order: VecDeque::new() }
    }
}

impl<V> Recent<V> {
    fn get(&self, key: &str) -> Option<&V> {
        self.entries.get(key)
    }

    fn insert(&mut self, key: &str, value: V) {
        if self.entries.insert(key.to_string(), value).is_none() {
            self.order.push_back(key.to_string());
        }
        while self.order.len() > RECENT_MAX {
            if let Some(old) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
    }

    fn remove(&mut self, key: &str) {
        if self.entries.remove(key).is_some() {
            self.order.retain(|k| k != key);
        }
    }

    fn get_or_insert(&mut self, key: &str) -> &mut V
    where
        V: Default,
    {
        if !self.entries.contains_key(key) {
            self.insert(key, V::default());
        }
        self.entries.get_mut(key).expect("just inserted")
    }
}

/// What one text came to, as the phone reported it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SmsReport {
    /// `send_sms_result`; None = no result yet.
    result: Option<SmsOutcome>,
    /// `send_sms_delivered`: false once any report says not delivered.
    delivered: Option<bool>,
}

/// The phone gave up waiting for the radio after 60 s (`timeout`): not final —
/// the real result can still come, under the same id.
fn is_phone_timeout(out: &SmsOutcome) -> bool {
    matches!(out, SmsOutcome::Failed(code) if code == "timeout")
}

/// What a `send_sms_result` adds to what is known about its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultNews {
    /// The first result, or the real one after the phone's own `timeout`.
    New,
    /// The same result again (the phone resends its recent ones after reconnecting).
    Repeat,
    /// A different result for a text already settled: it stays as it was.
    Settled,
}

fn weigh_result(known: Option<&SmsOutcome>, new: &SmsOutcome) -> ResultNews {
    match known {
        None => ResultNews::New,
        Some(k) if k == new => ResultNews::Repeat,
        Some(k) if is_phone_timeout(k) => ResultNews::New,
        Some(_) => ResultNews::Settled,
    }
}

/// The control serials a call's phone may be registered under: its own, and the
/// main app's for a work-profile twin copy (`pixel-101NNNN` → `pixel-1NNNN`).
fn control_serials(serial: &str) -> Vec<String> {
    let s = serial.trim();
    let mut out = vec![s.to_string()];
    if crate::calls::is_twin_serial(s) {
        if let Some(app) = s.strip_prefix("pixel-").and_then(|r| r.get(2..)) {
            out.push(format!("pixel-{app}"));
        }
    }
    out
}

type SmsWaiters = HashMap<String, (String, oneshot::Sender<SmsOutcome>)>;

/// `calendar_request` sent, waiting for its result: id → (serial, op, answer).
type CalendarWaiters = HashMap<String, (String, Op, oneshot::Sender<Result<Reply, CalendarError>>)>;

/// A `book`, `move` or `cancel` sent, kept so a result that comes after the
/// wait is still known for what it was.
#[derive(Clone)]
struct CalendarWrite {
    /// `result` is filled in by the phone's answer.
    write: LateWrite,
    /// Answered: the phone resends its recent results after reconnecting.
    settled: bool,
}

const CALLBACK_SESSIONS_MAX: usize = 512;

/// Connected idle-control WebSocket clients and in-flight callback sessions.
#[derive(Clone, Default)]
pub struct ControlRegistry {
    clients: Arc<Mutex<HashMap<String, WsSink>>>,
    sessions: Arc<Mutex<HashMap<String, CallbackSession>>>,
    call_index: Arc<Mutex<HashMap<String, String>>>,
    session_order: Arc<Mutex<VecDeque<String>>>,
    /// Phones switched to "normal phone" (their owner answers): call-backs skip them.
    normal_mode: Arc<Mutex<HashSet<String>>>,
    /// Phones whose connection never proved itself (an app without the link
    /// check, `crate::phone_link`): they are told nothing to dial or text.
    untrusted: Arc<Mutex<HashSet<String>>>,
    /// Phones whose app sends text messages (`supports_sms` in the control hello).
    sms_capable: Arc<Mutex<HashSet<String>>>,
    /// Phones whose app can refuse a ringing call (`supports_reject` in the
    /// control hello); older apps pick up whatever `answer_plan` says.
    reject_capable: Arc<Mutex<HashSet<String>>>,
    /// `send_sms` sent, waiting for its result: message id → (serial, answer).
    sms_waiters: Arc<Mutex<SmsWaiters>>,
    /// What each recent text came to, also when its answer came after the wait
    /// ended (the phone resends its last result after reconnecting).
    sms_reports: Arc<Mutex<Recent<SmsReport>>>,
    /// What each phone's app may do with its calendar (`calendar` in hello and status).
    calendar_caps: Arc<Mutex<HashMap<String, Capability>>>,
    /// No phone is asked about its calendar ([`Self::leave_calendars`]).
    calendars_left: Arc<std::sync::atomic::AtomicBool>,
    calendar_waiters: Arc<Mutex<CalendarWaiters>>,
    /// Recent calendar writes by request id. Locked after `calendar_waiters`.
    calendar_writes: Arc<Mutex<Recent<CalendarWrite>>>,
    /// Results no request was waiting for, oldest first, until taken.
    calendar_late: Arc<std::sync::Mutex<VecDeque<LateWrite>>>,
    calendar_late_added: Arc<tokio::sync::Notify>,
    /// The phone and SIM (subscription id) of the call each recent task came
    /// from, so its call-back dials out on the SIM the caller called.
    task_sims: Arc<Mutex<Recent<(String, i64)>>>,
    /// SIM book (from `errands`) so call-back phone selection knows each phone's
    /// SIM countries.
    sim_book: Arc<std::sync::Mutex<Option<Arc<crate::errands::SimBook>>>>,
    /// Per-phone SIM countries (ISO 3166 alpha-2) registered directly (e.g. tests).
    phone_sims: Arc<Mutex<HashMap<String, Vec<String>>>>,
}

impl ControlRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Attach the shared [`crate::errands::SimBook`] so call-backs can prefer a
    /// phone with a SIM in the destination number's country.
    pub fn set_sim_book(&self, book: Arc<crate::errands::SimBook>) {
        *self.sim_book.lock().unwrap_or_else(|e| e.into_inner()) = Some(book);
    }

    /// Record the SIM countries (`iso` codes) available on `serial` (used when
    /// no [`crate::errands::SimBook`] entry exists yet).
    pub async fn set_phone_sim_countries(&self, serial: &str, countries: Vec<String>) {
        let mut clean: Vec<String> = countries
            .into_iter()
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()))
            .collect();
        clean.sort();
        clean.dedup();
        self.phone_sims
            .lock()
            .await
            .insert(serial.trim().to_string(), clean);
    }

    async fn sim_countries_for(&self, serial: &str) -> Vec<String> {
        let canonical = crate::canonical_device_serial(serial);
        let mut out: Vec<String> = Vec::new();
        if let Some(book) = self.sim_book.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            for (_, c) in book.of(&canonical) {
                let c = c.trim().to_ascii_lowercase();
                if !c.is_empty() && !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        if out.is_empty() {
            let map = self.phone_sims.lock().await;
            for key in [serial.trim(), canonical.as_str()] {
                if let Some(list) = map.get(key) {
                    for c in list {
                        if !c.is_empty() && !out.contains(c) {
                            out.push(c.clone());
                        }
                    }
                }
            }
        }
        if out.is_empty() {
            if let Some(last) = crate::phone_region::last_sim(&canonical) {
                out.push(last);
            }
        }
        out
    }

    /// The SIMs (subscription id, country) the SIM book has for `serial`.
    fn sim_subs_for(&self, serial: &str) -> Vec<(i64, String)> {
        let book = self.sim_book.lock().unwrap_or_else(|e| e.into_inner()).clone();
        book.map(|b| b.of(&crate::canonical_device_serial(serial)))
            .unwrap_or_default()
            .into_iter()
            .map(|(sub, c)| (sub, c.trim().to_ascii_lowercase()))
            .collect()
    }

    /// Record whether `serial` is a normal phone (from its control hello and status).
    pub async fn set_normal_mode(&self, serial: &str, normal: bool) {
        let mut set = self.normal_mode.lock().await;
        if normal {
            set.insert(serial.to_string());
        } else {
            set.remove(serial);
        }
    }

    pub async fn register_client(&self, serial: String, sink: WsSink) {
        self.register_phone(serial, sink, true).await;
    }

    /// [`Self::register_client`]; `trusted`: the connection proved itself
    /// (the link check, the pairing key or `DEVICE_TOKEN`). One that did not
    /// stays connected but is never sent `place_call` or `send_sms`.
    pub async fn register_phone(&self, serial: String, sink: WsSink, trusted: bool) {
        let mut clients = self.clients.lock().await;
        {
            let mut untrusted = self.untrusted.lock().await;
            if trusted {
                untrusted.remove(&serial);
            } else {
                untrusted.insert(serial.clone());
            }
        }
        if let Some(prev) = clients.insert(serial.clone(), sink) {
            // Drop stale sink for same serial (reconnect).
            let _ = prev;
        }
        info!(
            serial,
            count = clients.len(),
            "control_idle client registered"
        );
    }

    pub async fn unregister_client(&self, serial: &str) {
        let mut clients = self.clients.lock().await;
        clients.remove(serial);
        info!(
            serial,
            count = clients.len(),
            "control_idle client unregistered"
        );
        // Still holding `clients`. A reconnect takes that lock first
        // ([`Self::register_phone`]), so it cannot land until the old
        // connection's abilities are forgotten.
        self.forget_phone_if_gone(&clients, serial).await;
    }

    /// Remove `serial` only if it still maps to `sink` (reconnect-safe).
    pub async fn unregister_client_sink(&self, serial: &str, sink: &WsSink) {
        let mut clients = self.clients.lock().await;
        let ours = clients
            .get(serial)
            .map(|cur| Arc::ptr_eq(cur, sink))
            .unwrap_or(false);
        if ours {
            clients.remove(serial);
            info!(serial, count = clients.len(), "control_idle client unregistered");
            // Do not drop `clients` before forgetting. A reconnect in that gap
            // would write `untrusted` and abilities, and this close would delete
            // them — an unchecked phone would then look trusted.
            self.forget_phone_if_gone(&clients, serial).await;
        } else {
            info!(
                serial,
                count = clients.len(),
                "control_idle stale socket closed (newer client kept)"
            );
        }
    }

    /// Record whether the phone's app sends text messages (from its control hello).
    pub async fn set_supports_sms(&self, serial: &str, on: bool) {
        let mut set = self.sms_capable.lock().await;
        if on {
            set.insert(serial.to_string());
        } else {
            set.remove(serial);
        }
    }

    /// Whether a text can go out on serial now: its app is connected (under
    /// its own serial or its main app's) and said it sends text messages.
    pub async fn can_send_sms(&self, serial: &str) -> bool {
        let picked = {
            let clients = self.clients.lock().await;
            let untrusted = self.untrusted.lock().await;
            control_serials(serial)
                .into_iter()
                .find(|s| clients.contains_key(s))
                .filter(|s| !untrusted.contains(s))
        };
        match picked {
            Some(s) => self.sms_capable.lock().await.contains(&s),
            None => false,
        }
    }

    /// Record whether the phone's app can refuse a ringing call (from its control hello).
    pub async fn set_supports_reject(&self, serial: &str, on: bool) {
        let mut set = self.reject_capable.lock().await;
        if on {
            set.insert(serial.to_string());
        } else {
            set.remove(serial);
        }
    }

    /// The phone's app said it can refuse a ringing call (`answer_plan` `reject`).
    pub async fn supports_reject(&self, serial: &str) -> bool {
        let set = self.reject_capable.lock().await;
        control_serials(serial).iter().any(|s| set.contains(s))
    }

    /// Forget `serial` only while `clients` is held and it has no live connection.
    /// Lock order matches [`Self::register_phone`]: `clients`, then these sets.
    async fn forget_phone_if_gone(
        &self,
        clients: &tokio::sync::MutexGuard<'_, HashMap<String, WsSink>>,
        serial: &str,
    ) {
        if clients.contains_key(serial) {
            return;
        }
        self.forget_phone(serial).await;
    }

    /// A phone went away: it sends no more texts (messages still waiting for its
    /// answer end as [`SmsOutcome::Offline`]) and its abilities are forgotten
    /// until its next hello. Call only while `clients` is held and `serial` is
    /// already gone from it ([`Self::forget_phone_if_gone`]).
    async fn forget_phone(&self, serial: &str) {
        self.untrusted.lock().await.remove(serial);
        self.sms_capable.lock().await.remove(serial);
        self.reject_capable.lock().await.remove(serial);
        // Dropping the senders wakes the waiters.
        self.sms_waiters.lock().await.retain(|_, (s, _)| s != serial);
        self.calendar_caps.lock().await.remove(serial);
        self.calendar_waiters.lock().await.retain(|_, (s, _, _)| s != serial);
    }

    /// Record what the phone's app may do with its calendar (from its control
    /// hello and status); None = it does not say, so it is sent no requests.
    pub async fn set_calendar(&self, serial: &str, cap: Option<Capability>) {
        let mut caps = self.calendar_caps.lock().await;
        match cap {
            Some(cap) => caps.insert(serial.to_string(), cap),
            None => caps.remove(serial),
        };
    }

    /// Leave the phones' calendars alone, whatever their apps can do: Bageo keeps its own
    /// ([`crate::appointments::keep_calendar_here`]).
    pub fn leave_calendars(&self, leave: bool) {
        self.calendars_left.store(leave, std::sync::atomic::Ordering::SeqCst);
    }

    fn leaves_calendars(&self) -> bool {
        self.calendars_left.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What the phone connected for `serial` may do with its calendar; None =
    /// not connected, connection not checked, or an app without the calendar.
    pub async fn calendar_capability(&self, serial: &str) -> Option<Capability> {
        if self.leaves_calendars() {
            return None;
        }
        let picked = {
            let clients = self.clients.lock().await;
            let untrusted = self.untrusted.lock().await;
            control_serials(serial)
                .into_iter()
                .find(|s| clients.contains_key(s))
                .filter(|s| !untrusted.contains(s))
        };
        self.calendar_caps.lock().await.get(&picked?).copied()
    }

    /// The phone for `serial` is connected (under its own serial or its main app's).
    pub async fn is_connected(&self, serial: &str) -> bool {
        let clients = self.clients.lock().await;
        control_serials(serial).iter().any(|s| clients.contains_key(s))
    }

    /// The connected phones whose app has the calendar, and what each may do
    /// with it, by serial.
    pub async fn calendar_phones(&self) -> Vec<(String, Capability)> {
        let mut out = Vec::new();
        for serial in self.connected_serials().await {
            if let Some(cap) = self.calendar_capability(&serial).await {
                out.push((serial, cap));
            }
        }
        out
    }

    /// Send `request` (no `id` yet) to the phone for `serial` and wait for its
    /// answer. `write`: what to remember of a `book`, `move` or `cancel`.
    async fn calendar_call(
        &self,
        serial: &str,
        op: Op,
        mut request: Value,
        write: Option<(String, Option<String>, Span)>,
    ) -> Result<Reply, CalendarError> {
        let id = Uuid::new_v4().to_string();
        let started = tokio::time::Instant::now();
        let deadline = started + op.wait();
        let failed = |e: CalendarError| {
            info!(op = op.as_str(), id, ms = started.elapsed().as_millis() as u64, error = e.code(), "calendar_request failed");
            e
        };
        if self.leaves_calendars() {
            return Err(CalendarError::Unsupported);
        }
        let picked = {
            let clients = self.clients.lock().await;
            let untrusted = self.untrusted.lock().await;
            control_serials(serial)
                .into_iter()
                .find_map(|s| clients.get(&s).map(|sink| (untrusted.contains(&s), s, sink.clone())))
        };
        let Some((untrusted, serial, sink)) = picked else {
            return Err(failed(CalendarError::Offline));
        };
        if untrusted || !self.calendar_caps.lock().await.contains_key(&serial) {
            return Err(failed(CalendarError::Unsupported));
        }
        request["id"] = json!(id);
        let (tx, mut rx) = oneshot::channel();
        {
            let mut waiters = self.calendar_waiters.lock().await;
            waiters.retain(|_, (_, _, tx)| !tx.is_closed());
            waiters.insert(id.clone(), (serial.clone(), op, tx));
            if let Some((tag, event_id, span)) = write {
                let write = LateWrite { serial, op, tag, event_id, span, result: Ok(()) };
                self.calendar_writes.lock().await.insert(&id, CalendarWrite { write, settled: false });
            }
        }
        info!(op = op.as_str(), id, "calendar_request");
        match tokio::time::timeout_at(deadline, send_ws_json(&sink, request)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                self.calendar_waiters.lock().await.remove(&id);
                return Err(failed(CalendarError::Offline));
            }
            Err(_) => {
                self.calendar_waiters.lock().await.remove(&id);
                return Err(failed(CalendarError::Timeout));
            }
        }
        let out = match tokio::time::timeout_at(deadline, &mut rx).await {
            Ok(Ok(out)) => out,
            Ok(Err(_)) => Err(CalendarError::Offline),
            Err(_) => {
                // Gone already: the answer was handed over (under this lock) just now.
                match self.calendar_waiters.lock().await.remove(&id) {
                    Some(_) => Err(CalendarError::Timeout),
                    None => rx.try_recv().unwrap_or(Err(CalendarError::Timeout)),
                }
            }
        };
        out.map_err(failed).inspect(|reply| {
            let count = match reply {
                Reply::Busy(b) => b.busy.len(),
                Reply::Status(items) => items.len(),
                Reply::Written(_) | Reply::Cancelled | Reply::Described => 1,
            };
            info!(op = op.as_str(), id, count, ms = started.elapsed().as_millis() as u64, "calendar_result");
        })
    }

    /// A `calendar_result` from the phone `serial`; true when a waiting request
    /// took it. Only the phone that was asked is heard. A write's result that
    /// nobody waits for is kept for [`Self::next_late_calendar_write`], once.
    pub async fn handle_calendar_result(&self, serial: &str, msg: &Value) -> bool {
        if msg.get("type").and_then(Value::as_str) != Some("calendar_result") {
            return false;
        }
        let Some(id) = msg.get("id").and_then(Value::as_str) else {
            return false;
        };
        let mut waiters = self.calendar_waiters.lock().await;
        let mut writes = self.calendar_writes.lock().await;
        let asked = waiters
            .get(id)
            .map(|(s, op, _)| (s.clone(), *op))
            .or_else(|| writes.get(id).map(|w| (w.write.serial.clone(), w.write.op)));
        // The id is not logged until it is known to be one of ours.
        let Some((asked, op)) = asked else {
            info!("calendar_result ignored: nothing waits for it");
            return false;
        };
        if asked != serial {
            warn!(op = op.as_str(), id, "calendar_result ignored: not the phone that was asked");
            return false;
        }
        if writes.get(id).is_some_and(|w| w.settled) && !waiters.contains_key(id) {
            info!(op = op.as_str(), id, "calendar_result repeated: already counted");
            return false;
        }
        let parsed = phone_calendar::parse_reply(op, msg);
        let readable = parsed.is_ok();
        let out = parsed.unwrap_or_else(|_| {
            warn!(op = op.as_str(), id, error = "provider_error", "calendar_result unreadable");
            Err(CalendarError::ProviderError)
        });
        let write = writes.get(id).cloned();
        if let (true, Some(mut w)) = (readable, write.clone()) {
            w.settled = true;
            writes.insert(id, w);
        }
        let out = match waiters.remove(id) {
            Some((_, _, tx)) => match tx.send(out) {
                Ok(()) => return true,
                Err(out) => out,
            },
            None => out,
        };
        if let (true, Some(CalendarWrite { mut write, .. })) = (readable, write) {
            if let Ok(Reply::Written(w)) = &out {
                write.event_id = Some(w.event_id.clone());
            }
            write.result = out.map(|_| ());
            info!(
                op = op.as_str(),
                id,
                error = write.result.err().map(CalendarError::code),
                "calendar_result after the wait ended: kept"
            );
            let mut late = self.calendar_late.lock().unwrap_or_else(|e| e.into_inner());
            late.push_back(write);
            while late.len() > RECENT_MAX {
                late.pop_front();
            }
            self.calendar_late_added.notify_one();
        }
        false
    }

    /// The oldest calendar write result that came after its request gave up,
    /// waiting until there is one. Meant for one consumer.
    pub async fn next_late_calendar_write(&self) -> LateWrite {
        loop {
            let next = self.calendar_late.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            if let Some(write) = next {
                return write;
            }
            self.calendar_late_added.notified().await;
        }
    }

    /// Have the phone that took a call (`serial`) text `to` and wait up to
    /// `wait` for its `send_sms_result`. `id`: up to 64 characters (a task id);
    /// `text` is cut at 500 letters as written. A message whose id is already waiting
    /// is not sent again ([`SmsOutcome::Busy`]); the waiting one is left alone.
    pub async fn send_sms(&self, serial: &str, id: &str, to: &str, text: &str, wait: Duration) -> SmsOutcome {
        self.send_sms_on(serial, None, id, to, text, wait).await
    }

    /// [`Self::send_sms`] from the SIM `sub_id` (Android subscription id; None =
    /// the phone's default SIM). What the phone reports later, also after `wait`,
    /// is kept for [`Self::sms_outcome`].
    pub async fn send_sms_on(
        &self,
        serial: &str,
        sub_id: Option<i64>,
        id: &str,
        to: &str,
        text: &str,
        wait: Duration,
    ) -> SmsOutcome {
        let id: String = id.chars().take(SMS_ID_MAX).collect();
        if self.sms_waiters.lock().await.contains_key(&id) {
            warn!(serial, id, "send_sms: a message with this id is already waiting");
            return SmsOutcome::Busy;
        }
        let picked = {
            let clients = self.clients.lock().await;
            let untrusted = self.untrusted.lock().await;
            control_serials(serial)
                .into_iter()
                .find_map(|s| clients.get(&s).map(|sink| (untrusted.contains(&s), s, sink.clone())))
        };
        let Some((untrusted, serial, sink)) = picked else {
            info!(serial, "send_sms: phone not connected");
            return SmsOutcome::Offline;
        };
        if untrusted {
            warn!(serial, "send_sms: not sent, the phone's connection skipped the link check");
            return SmsOutcome::Unsupported;
        }
        if !self.sms_capable.lock().await.contains(&serial) {
            info!(serial, "send_sms: the phone's app does not send texts");
            return SmsOutcome::Unsupported;
        }
        let text = crate::errands::take_graphemes(text, crate::sms_store::SEND_MAX_LETTERS);
        if id.is_empty() || text.trim().is_empty() || !sms_to_ok(to) {
            return SmsOutcome::Failed("bad_request".to_string());
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut waiters = self.sms_waiters.lock().await;
            if waiters.contains_key(&id) {
                return SmsOutcome::Busy;
            }
            waiters.insert(id.clone(), (serial.clone(), tx));
        }
        // A new send under this id: what an earlier one reported no longer applies.
        self.sms_reports.lock().await.remove(&id);
        if let Err(e) = send_ws_json(&sink, send_sms_payload(&id, to, &text, sub_id)).await {
            self.sms_waiters.lock().await.remove(&id);
            warn!(serial, "send_sms write failed: {e:#}");
            return SmsOutcome::Offline;
        }
        info!(
            serial,
            id,
            sub_id = ?sub_id,
            to_len = to.len(),
            text_chars = text.chars().count(),
            "send_sms dispatched"
        );
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(out)) => out,
            Ok(Err(_)) => SmsOutcome::Offline,
            Err(_) => {
                self.sms_waiters.lock().await.remove(&id);
                warn!(
                    serial,
                    id,
                    "send_sms: no result in {}s (a later one is still recorded)",
                    wait.as_secs()
                );
                SmsOutcome::Timeout
            }
        }
    }

    /// A phone's `send_sms_result`; true when a waiting send took it. Recorded
    /// also after the wait ended. The phone's own `timeout` is not final: the
    /// real result may follow under the same id and replaces it, and a waiting
    /// send keeps waiting for it (up to its own limit). The same result again
    /// (the phone resends its recent ones after reconnecting) changes nothing,
    /// nor does a different one for a text already settled.
    pub async fn handle_sms_result(&self, msg: &Value) -> bool {
        let Some((id, out)) = parse_sms_result(msg) else {
            return false;
        };
        {
            let mut reports = self.sms_reports.lock().await;
            let report = reports.get_or_insert(&id);
            match weigh_result(report.result.as_ref(), &out) {
                ResultNews::New => report.result = Some(out.clone()),
                ResultNews::Repeat => {
                    info!(id, "send_sms_result repeated: already counted");
                    return false;
                }
                ResultNews::Settled => {
                    info!(id, outcome = ?out, known = ?report.result, "send_sms_result ignored: already settled");
                    return false;
                }
            }
        }
        if is_phone_timeout(&out) && self.sms_waiters.lock().await.contains_key(&id) {
            info!(id, "send_sms_result timeout from the phone: still waiting for its real result");
            return false;
        }
        let Some((serial, tx)) = self.sms_waiters.lock().await.remove(&id) else {
            info!(id, outcome = ?out, "send_sms_result after the wait ended: recorded");
            return false;
        };
        info!(serial, id, outcome = ?out, "send_sms_result");
        let _ = tx.send(out);
        true
    }

    /// A phone's `send_sms_delivered`: recorded for [`Self::sms_outcome`]; false
    /// when the message is not one.
    pub async fn handle_sms_delivered(&self, msg: &Value) -> bool {
        let Some((id, ok)) = parse_sms_delivered(msg) else {
            return false;
        };
        let mut reports = self.sms_reports.lock().await;
        let report = reports.get_or_insert(&id);
        // A long text is several parts, each reported: one lost part is not delivered.
        report.delivered = Some(report.delivered.unwrap_or(true) && ok);
        info!(id, ok, "send_sms_delivered");
        true
    }

    /// What became of the text `id` (one of the newest few hundred): `(sent,
    /// delivered)`; `delivered` is None until the phone reports it. None = no
    /// report from the phone yet.
    pub async fn sms_outcome(&self, id: &str) -> Option<(bool, Option<bool>)> {
        let id: String = id.chars().take(SMS_ID_MAX).collect();
        let reports = self.sms_reports.lock().await;
        let r = reports.get(&id)?;
        if r.result.is_none() && r.delivered.is_none() {
            return None;
        }
        // A delivery report only exists for a text that went out.
        let sent = r.result == Some(SmsOutcome::Sent) || r.delivered.is_some();
        Some((sent, r.delivered))
    }

    /// The call task `task_id` came from was taken by `serial` on the SIM
    /// `sub_id`: a call-back from that phone dials out on that SIM.
    pub async fn remember_task_sim(&self, task_id: &str, serial: &str, sub_id: i64) {
        if task_id.trim().is_empty() {
            return;
        }
        self.task_sims
            .lock()
            .await
            .insert(task_id, (serial.trim().to_string(), sub_id));
    }

    /// The SIM for `task_id`'s call-back on `dialing_serial`: the one its call came
    /// in on, when the call-back goes out on that same phone.
    async fn task_sim_on(&self, task_id: &str, dialing_serial: &str) -> Option<i64> {
        let sims = self.task_sims.lock().await;
        let (serial, sub) = sims.get(task_id)?;
        control_serials(serial)
            .iter()
            .any(|s| s.eq_ignore_ascii_case(dialing_serial.trim()))
            .then_some(*sub)
    }

    /// The country (ISO 3166 alpha-2, lowercase) a call-back for `task_id`
    /// calls in ([`callback_check`]): the SIM its call came in on, else the
    /// SIM phone `serial` reported last, else that phone's only SIM country,
    /// else the owner's country. A number without a country code reads as
    /// dialled there.
    pub async fn callback_region(&self, task_id: &str, serial: &str) -> Option<String> {
        let known = |c: &str| {
            let c = c.trim().to_ascii_lowercase();
            crate::phone_region::calling_code(&c).is_some().then_some(c)
        };
        let task_sim = self.task_sims.lock().await.get(task_id).cloned();
        if let Some((phone, sub)) = task_sim {
            let book = self.sim_book.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let country = book.and_then(|b| {
                b.of(&crate::canonical_device_serial(&phone))
                    .into_iter()
                    .find(|(s, _)| *s == sub)
                    .and_then(|(_, c)| known(&c))
            });
            if country.is_some() {
                return country;
            }
        }
        if let Some(last) = crate::phone_region::last_sim(&crate::canonical_device_serial(serial)).and_then(|c| known(&c)) {
            return Some(last);
        }
        if let [only] = self.sim_countries_for(serial).await.as_slice() {
            if let Some(c) = known(only) {
                return Some(c);
            }
        }
        crate::phone_region::country_of_code(&crate::locale::country_code()).map(str::to_string)
    }

    /// Idle phones the owner actually has (work-profile twin copies excluded), sorted.
    pub async fn connected_serials(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .clients
            .lock()
            .await
            .keys()
            .filter(|s| !crate::calls::is_twin_serial(s))
            .cloned()
            .collect();
        v.sort();
        v
    }

    /// Push current blocklist to one idle control client (after hello or reconnect).
    pub async fn send_blocklist_sync(&self, serial: &str, numbers: &[String]) -> Result<()> {
        let clients = self.clients.lock().await;
        let Some(sink) = clients.get(serial) else {
            return Ok(());
        };
        let sink = sink.clone();
        drop(clients);
        send_blocklist_payload(&sink, numbers).await
    }

    /// Push blocklist to all connected idle control clients. Returns send count.
    pub async fn broadcast_blocklist_sync(&self, numbers: &[String]) -> usize {
        let payload = blocklist_sync_payload(numbers);
        let sent = self.broadcast_control_json(&payload).await;
        if sent > 0 {
            info!(
                sent,
                numbers_len = numbers.len(),
                "blocklist_sync broadcast"
            );
        }
        sent
    }

    /// Push a JSON notification/command object to all connected idle control clients.
    pub async fn broadcast_control_json(&self, payload: &Value) -> usize {
        let clients = self.clients.lock().await;
        if clients.is_empty() {
            return 0;
        }
        let sinks: Vec<(String, WsSink)> = clients
            .iter()
            .map(|(s, sink)| (s.clone(), sink.clone()))
            .collect();
        drop(clients);

        let text = match serde_json::to_string(payload) {
            Ok(t) => t,
            Err(e) => {
                warn!("control broadcast serialize failed: {e}");
                return 0;
            }
        };
        let kind = payload.get("type").and_then(Value::as_str).unwrap_or("json");
        let mut sent = 0usize;
        for (serial, sink) in sinks {
            if sink
                .lock()
                .await
                .send(Message::Text(text.clone().into()))
                .await
                .is_ok()
            {
                sent += 1;
            } else {
                warn!(serial, kind, "control broadcast send failed");
            }
        }
        sent
    }

    /// Push a JSON object to one phone's idle control connection only
    /// (`serial`), when it is connected and proved itself: what goes on in its
    /// call is for that phone. False when it is not there or the send failed.
    pub async fn send_control_json_to(&self, serial: &str, payload: &Value) -> bool {
        // Same lock order as `register_phone`: the connection and its trust are
        // read together, so a phone swapped in meanwhile is not sent to unproved.
        let sink = {
            let clients = self.clients.lock().await;
            if self.untrusted.lock().await.contains(serial) {
                return false;
            }
            let Some(sink) = clients.get(serial).cloned() else {
                return false;
            };
            sink
        };
        let text = match serde_json::to_string(payload) {
            Ok(t) => t,
            Err(e) => {
                warn!("control send serialize failed: {e}");
                return false;
            }
        };
        let ok = sink.lock().await.send(Message::Text(text.into())).await.is_ok();
        if !ok {
            let kind = payload.get("type").and_then(Value::as_str).unwrap_or("json");
            warn!(serial, kind, "control send failed");
        }
        ok
    }

    pub async fn session_count(&self) -> usize {
        self.sessions.lock().await.len()
    }

    /// The call-back session of `task_id` (empty: the task of `call_id`, the
    /// call the agent asked a phone to place), as it stands now. Read-only.
    pub async fn callback_session_for(&self, task_id: &str, call_id: &str) -> Option<CallbackSession> {
        let task_id = match task_id.trim() {
            "" => self.call_index.lock().await.get(call_id.trim())?.clone(),
            t => t.to_string(),
        };
        self.sessions.lock().await.get(&task_id).cloned()
    }

    /// Dispatch `place_call` to a connected control client. Returns `true` when sent.
    ///
    /// Gates (fail-closed):
    /// - `number` non-empty
    /// - [`callback_check`] in [`Self::callback_region`]: on `whitelist`
    ///   (empty list denies), no emergency, short, premium-rate or
    ///   abroad-by-prefix number, and a number of that country unless the
    ///   whitelist has it in full with its country code
    /// - at least one `CONTROL_IDLE` client (`Ok(false)` when none), with a SIM
    ///   of the number's country when its SIMs are known
    ///
    /// Prefers `prefer_serial` when that phone is connected; otherwise first available.
    /// The phone gets the number in international form, with a SIM of its
    /// country ([`callback_sim`]).
    pub async fn try_dispatch_phone_callback(
        &self,
        task_id: &str,
        number: &str,
        prefer_serial: &str,
        whitelist: &[String],
    ) -> Result<bool> {
        self.dispatch_phone_callback(task_id, number, prefer_serial, whitelist, true).await
    }

    /// [`Self::try_dispatch_phone_callback`] for a number the owner's whitelist
    /// is not asked about again (an appointment's answer to its caller, a
    /// call-back dialled again after an incoming call held it): the SIM's
    /// country only, another one only with `abroad_ok` (the whitelist allowed
    /// it when it was first dialled). How the number is written never allows it.
    pub async fn try_redial_phone_callback(&self, task_id: &str, number: &str, prefer_serial: &str, abroad_ok: bool) -> Result<bool> {
        let only_this_number = [number.trim().to_string()];
        self.dispatch_phone_callback(task_id, number, prefer_serial, &only_this_number, abroad_ok).await
    }

    async fn dispatch_phone_callback(
        &self,
        task_id: &str,
        number: &str,
        prefer_serial: &str,
        whitelist: &[String],
        allow_abroad: bool,
    ) -> Result<bool> {
        let number = number.trim();
        if number.is_empty() {
            anyhow::bail!("callback number empty");
        }
        let region = self.callback_region(task_id, prefer_serial).await;
        let allowed = match callback_check_in(number, whitelist, region.as_deref(), allow_abroad) {
            Ok(a) => a,
            Err(CallbackRefusal::NotListed) => anyhow::bail!("callback number not on whitelist"),
            Err(CallbackRefusal::NotAllowed) => anyhow::bail!("callback number not allowed"),
        };

        let serials: Vec<String> = {
            let clients = self.clients.lock().await;
            if clients.is_empty() {
                return Ok(false);
            }
            clients.keys().cloned().collect()
        };
        let mut sim_map: HashMap<String, Vec<String>> = HashMap::with_capacity(serials.len());
        for s in &serials {
            sim_map.insert(s.clone(), self.sim_countries_for(s).await);
        }
        let target_country = allowed.country.as_str();
        let normal = self.normal_mode.lock().await.clone();
        let clients = self.clients.lock().await;
        if clients.is_empty() {
            return Ok(false);
        }
        // Normal phones, and connections that never proved themselves, are skipped alike.
        let mut skipped = normal;
        skipped.extend(self.untrusted.lock().await.iter().cloned());
        let picked = pick_callback_phone(
            clients.keys(),
            prefer_serial,
            &skipped,
            Some(target_country),
            |serial, target| {
                sim_map
                    .get(serial)
                    .is_some_and(|list| list.iter().any(|c| c.eq_ignore_ascii_case(target)))
            },
        )
        .and_then(|serial| clients.get(&serial).map(|sink| (serial, sink.clone())));
        let Some((serial, sink)) = picked else {
            info!(task_id, "callback: every connected phone is a normal phone");
            return Ok(false);
        };
        drop(clients);
        // A call-back calls the country of the phone's SIM only (unless the
        // whitelist has the number in full with its country code).
        let sims = sim_map.get(&serial).map(Vec::as_slice).unwrap_or(&[]);
        if !allowed.abroad_ok && !sims.is_empty() && !sims.iter().any(|c| c.eq_ignore_ascii_case(target_country)) {
            info!(task_id, serial, "callback: no connected phone has a SIM of the number's country");
            return Ok(false);
        }

        let task_sub = self.task_sim_on(task_id, &serial).await;
        let Some(sub_id) = callback_sim(&self.sim_subs_for(&serial), task_sub, target_country, allowed.abroad_ok) else {
            info!(task_id, serial, "callback: the phone has no SIM of the number's country");
            return Ok(false);
        };

        // What was checked is what is dialled.
        let mut session = CallbackSession::new(task_id, allowed.e164.as_str());
        session.serial = serial.clone();
        session.sub_id = sub_id;
        let mut payload = start_callback_request(&mut session, None);
        if allowed.abroad_ok {
            payload["abroad_ok"] = json!(true);
        }
        // A call Bageo places while it closes for its update calls the update
        // off; in the moment it ends none is placed.
        if !crate::update_program::call_arrives() {
            info!(task_id, serial, "callback: not placed, Bageo is ending for its update");
            return Ok(false);
        }

        let call_id = session.call_id.clone();
        // Before the phone can answer. On loopback, place_call_failed / ack /
        // outbound_ready otherwise arrives first and is dropped ("no session"),
        // and the dial stays Dialing until it times out.
        self.register_callback_session(task_id, call_id.clone(), session).await;
        if let Err(e) = send_ws_json(&sink, payload).await {
            self.forget_callback_session_if(task_id, &call_id).await;
            return Err(e).with_context(|| format!("send place_call serial={serial} task_id={task_id}"));
        }

        info!(
            task_id,
            serial,
            sub_id = ?sub_id,
            number_len = number.len(),
            "callback place_call dispatched"
        );
        Ok(true)
    }

    /// Dispatch `place_call` to exactly the phone `serial` (from the SIM
    /// `sub_id`; None: its default), never another one: an errand's phone and
    /// SIM were picked for the number's country. `abroad_ok`: the owner
    /// confirmed a call to another country than the SIM's, which the phone may
    /// then dial. `Ok(false)` when that phone is not connected or is a normal
    /// phone.
    pub async fn try_dispatch_on(&self, task_id: &str, number: &str, serial: &str, sub_id: Option<i64>, abroad_ok: bool) -> Result<bool> {
        let number = number.trim();
        if number.is_empty() {
            anyhow::bail!("number empty");
        }
        let sink = {
            let clients = self.clients.lock().await;
            if self.normal_mode.lock().await.contains(serial) {
                info!(task_id, serial, "place_call: the phone is a normal phone");
                return Ok(false);
            }
            if self.untrusted.lock().await.contains(serial) {
                warn!(task_id, serial, "place_call: not sent, the phone's connection skipped the link check");
                return Ok(false);
            }
            match clients.get(serial) {
                Some(sink) => sink.clone(),
                None => {
                    info!(task_id, serial, "place_call: the phone is not connected");
                    return Ok(false);
                }
            }
        };
        let mut session = CallbackSession::new(task_id, number);
        session.serial = serial.to_string();
        session.sub_id = sub_id;
        let mut payload = start_callback_request(&mut session, None);
        // The errand's number and SIM were checked when they were picked; the
        // phone checks them again, and dials another country than the SIM's
        // only when the owner confirmed it.
        if abroad_ok {
            payload["abroad_ok"] = json!(true);
        }
        // As in try_dispatch: a call placed while Bageo closes calls the
        // update off; in the moment it ends none is placed.
        if !crate::update_program::call_arrives() {
            info!(task_id, serial, "place_call: not sent, Bageo is ending for its update");
            return Ok(false);
        }
        let call_id = session.call_id.clone();
        // Same as dispatch_phone_callback: the session exists before the phone
        // can answer, and a failed send drops only this call_id.
        self.register_callback_session(task_id, call_id.clone(), session).await;
        if let Err(e) = send_ws_json(&sink, payload).await {
            self.forget_callback_session_if(task_id, &call_id).await;
            return Err(e).with_context(|| format!("send place_call serial={serial} task_id={task_id}"));
        }
        info!(task_id, serial, sub_id = ?sub_id, number_len = number.len(), "place_call dispatched on its phone");
        Ok(true)
    }

    /// Drop `task_id`'s session only when it is still this `call_id`. A send that
    /// failed must not remove a newer dial that replaced it.
    async fn forget_callback_session_if(&self, task_id: &str, call_id: &str) {
        let mut sessions = self.sessions.lock().await;
        let same = sessions.get(task_id).is_some_and(|s| s.call_id == call_id);
        if !same {
            return;
        }
        let Some(old) = sessions.remove(task_id) else {
            return;
        };
        drop(sessions);
        if !old.call_id.is_empty() {
            self.call_index.lock().await.remove(&old.call_id);
        }
        self.session_order.lock().await.retain(|id| id != task_id);
    }

    async fn register_callback_session(&self, task_id: &str, call_id: String, session: CallbackSession) {
        let mut sessions = self.sessions.lock().await;
        let mut call_index = self.call_index.lock().await;
        let mut order = self.session_order.lock().await;
        if let Some(prev) = sessions.insert(task_id.to_string(), session) {
            if !prev.call_id.is_empty() && prev.call_id != call_id {
                call_index.remove(&prev.call_id);
            }
            order.retain(|id| id != task_id);
        }
        order.push_back(task_id.to_string());
        call_index.insert(call_id, task_id.to_string());
        // Bound in-memory callback history by pruning the oldest finished sessions.
        if sessions.len() > CALLBACK_SESSIONS_MAX {
            let mut keep = VecDeque::with_capacity(order.len());
            while let Some(id) = order.pop_front() {
                let over = sessions.len() > CALLBACK_SESSIONS_MAX;
                let done = sessions
                    .get(&id)
                    .is_some_and(|s| matches!(s.phase, CallbackPhase::Done | CallbackPhase::Failed));
                if over && done {
                    if let Some(old) = sessions.remove(&id) {
                        if !old.call_id.is_empty() {
                            call_index.remove(&old.call_id);
                        }
                    }
                } else if sessions.contains_key(&id) {
                    keep.push_back(id);
                }
            }
            *order = keep;
        }
    }

    /// Advance session from phone → agent control WS telemetry.
    pub async fn handle_phone_event(&self, msg: &Value, store: &TaskStore) {
        let mtype = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let call_id = msg.get("call_id").and_then(|v| v.as_str()).unwrap_or("").trim();
        let task_id = msg
            .get("task_id")
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let task_id = if let Some(tid) = task_id {
            tid
        } else if !call_id.is_empty() {
            match self.call_index.lock().await.get(call_id) {
                Some(tid) => tid.clone(),
                None => {
                    info!(mtype, call_id, "callback event: unknown call_id");
                    return;
                }
            }
        } else {
            info!(mtype, "callback event: missing task_id/call_id");
            return;
        };

        let mut sessions = self.sessions.lock().await;
        let Some(session) = sessions.get_mut(&task_id) else {
            info!(mtype, task_id, "callback event: no session");
            return;
        };
        if !call_id.is_empty() && !session.call_id.is_empty() && session.call_id != call_id {
            info!(mtype, task_id, call_id, "callback event: stale call_id ignored");
            return;
        }
        let write_task = !task_id.starts_with("errand-");

        match mtype {
            "place_call_ack" => {
                on_place_call_result(session, true);
                drop(sessions);
                if write_task {
                    let _ = store.push_event(&task_id, "callback_place_call_ack").await;
                    let _ = store
                        .patch(
                            &task_id,
                            crate::tasks::TaskPatch {
                                fulfill_error: Some(None),
                                ..Default::default()
                            },
                        )
                        .await;
                }
                info!(task_id, "callback place_call_ack");
            }
            "place_call_failed" => {
                on_place_call_result(session, false);
                let reason = msg
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("dial failed");
                // The old place_call id must not match a later hello. The dial
                // itself is queued again by the appointment book, not failed here.
                // A to-do call-back is in that book too, and the owner sees the wait.
                let deferred = reason == "incoming_call";
                // The hour after the owner's emergency call, not a ringing call.
                let paused = deferred && crate::emergency_pause::until_in(msg).is_some();
                drop(sessions);
                // Still held in the call-back queue (up to its ten minutes), even once the
                // script book's own five minutes are over.
                let voicemail = deferred
                    && (crate::appointments::voicemail_callback_tracked(&task_id) || crate::fulfill::voicemail_callback_known(&task_id));
                if write_task && deferred && voicemail {
                    let (event, why) = if paused {
                        ("callback_place_call_paused", "callback: emergency_pause")
                    } else {
                        ("callback_place_call_deferred", "callback: incoming_call")
                    };
                    let _ = store.push_event(&task_id, event).await;
                    let _ = store
                        .patch(
                            &task_id,
                            crate::tasks::TaskPatch {
                                fulfill_error: Some(Some(why.to_string())),
                                ..Default::default()
                            },
                        )
                        .await;
                } else if write_task && !deferred {
                    let _ = store
                        .push_event(&task_id, "callback_place_call_failed")
                        .await;
                    let _ = store
                        .patch(
                            &task_id,
                            crate::tasks::TaskPatch {
                                fulfill_error: Some(Some(format!("callback: {reason}"))),
                                ..Default::default()
                            },
                        )
                        .await;
                }
                if paused {
                    info!(task_id, "callback place_call deferred: emergency pause on the phone");
                } else if deferred {
                    info!(task_id, "callback place_call deferred: an incoming call");
                } else {
                    warn!(task_id, reason, "callback place_call_failed");
                }
            }
            "outbound_ready" => {
                on_outbound_ready(session);
                drop(sessions);
                if write_task {
                    let _ = store.push_event(&task_id, "callback_outbound_ready").await;
                }
                info!(task_id, "callback outbound_ready");
            }
            "call_end" => {
                let failed = msg
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .is_some_and(|r| !r.is_empty() && r != "normal");
                on_call_end(session, failed);
                drop(sessions);
                if write_task {
                    let evt = if failed {
                        "callback_failed"
                    } else {
                        "callback_done"
                    };
                    let _ = store.push_event(&task_id, evt).await;
                }
                info!(task_id, failed, "callback call_end");
            }
            _ => {}
        }
    }
}

/// The phone for a call-back: skips normal-mode phones, prefers connected AI-mode
/// phones whose SIM country matches `target_country` (preferring `prefer` among
/// matching phones, else first by serial), and falls back to `prefer` / first by
/// serial when none is known to match. None: no phone can call.
fn pick_callback_phone<'a>(
    connected: impl Iterator<Item = &'a String>,
    prefer: &str,
    normal: &HashSet<String>,
    target_country: Option<&str>,
    has_sim: impl Fn(&str, &str) -> bool,
) -> Option<String> {
    let mut usable: Vec<&String> = connected.filter(|s| !normal.contains(s.as_str())).collect();
    if let Some(target) = target_country.map(str::trim).filter(|t| !t.is_empty()) {
        let mut matching: Vec<&String> = usable
            .iter()
            .copied()
            .filter(|s| has_sim(s.as_str(), target))
            .collect();
        if !matching.is_empty() {
            if matching.iter().any(|s| s.as_str() == prefer) {
                return Some(prefer.to_string());
            }
            matching.sort();
            return matching.first().map(|s| (*s).clone());
        }
    }
    if usable.iter().any(|s| s.as_str() == prefer) {
        return Some(prefer.to_string());
    }
    usable.sort();
    usable.first().map(|s| (*s).clone())
}

/// The SIM a call-back to a number of country `target` goes out on, from the
/// phone's SIMs in the SIM book (`subs`: subscription id, country) and the one
/// its task's call came in on there (`task_sub`): one of `target`'s country,
/// that one first. None (no dial) when the phone's SIMs are known and none is
/// of that country, unless the call may go abroad (`abroad_ok`: then the
/// call's own SIM, or the phone's default). SIMs not known: the call's own
/// SIM; the phone checks the number against it.
fn callback_sim(subs: &[(i64, String)], task_sub: Option<i64>, target: &str, abroad_ok: bool) -> Option<Option<i64>> {
    let of_target: Vec<i64> = subs
        .iter()
        .filter(|(_, c)| c.eq_ignore_ascii_case(target))
        .map(|(sub, _)| *sub)
        .collect();
    if let Some(sub) = task_sub.filter(|s| of_target.contains(s)) {
        return Some(Some(sub));
    }
    if let Some(&sub) = of_target.first() {
        return Some(Some(sub));
    }
    (abroad_ok || subs.is_empty()).then_some(task_sub)
}

impl CalendarPort for ControlRegistry {
    async fn busy(&self, serial: &str, range: Span, exclude: Option<&str>) -> Result<Busy, CalendarError> {
        let request = phone_calendar::busy_request(range, exclude)?;
        match self.calendar_call(serial, Op::Busy, request, None).await? {
            Reply::Busy(busy) => phone_calendar::check_clock(busy, chrono::Local::now().naive_local())
                .inspect_err(|e| warn!(op = "busy", error = e.code(), "calendar_result: the phone's clock is off")),
            _ => Err(CalendarError::ProviderError),
        }
    }

    async fn book(&self, serial: &str, req: &BookRequest) -> Result<Written, CalendarError> {
        let request = phone_calendar::book_request(req)?;
        let write = Some((req.tag.clone(), None, req.span));
        match self.calendar_call(serial, Op::Book, request, write).await? {
            Reply::Written(w) => Ok(w),
            _ => Err(CalendarError::ProviderError),
        }
    }

    async fn move_event(&self, serial: &str, req: &MoveRequest) -> Result<Written, CalendarError> {
        let request = phone_calendar::move_request(req)?;
        let write = Some((req.tag.clone(), Some(req.event_id.clone()), req.new));
        match self.calendar_call(serial, Op::Move, request, write).await? {
            Reply::Written(w) => Ok(w),
            _ => Err(CalendarError::ProviderError),
        }
    }

    async fn cancel(&self, serial: &str, event: &EventRef) -> Result<(), CalendarError> {
        let request = phone_calendar::cancel_request(event)?;
        let write = Some((event.tag.clone(), Some(event.event_id.clone()), event.span));
        self.calendar_call(serial, Op::Cancel, request, write).await.map(|_| ())
    }

    async fn describe(&self, serial: &str, event: &EventRef, description: &str) -> Result<(), CalendarError> {
        let request = phone_calendar::describe_request(event, description)?;
        self.calendar_call(serial, Op::Describe, request, None).await.map(|_| ())
    }

    async fn status(&self, serial: &str, events: &[EventRef]) -> Result<Vec<EventStatus>, CalendarError> {
        let request = phone_calendar::status_request(events)?;
        match self.calendar_call(serial, Op::Status, request, None).await? {
            Reply::Status(items) => phone_calendar::match_status(events, items),
            _ => Err(CalendarError::ProviderError),
        }
    }
}

pub async fn send_ws_json(sink: &WsSink, payload: Value) -> Result<()> {
    let text = serde_json::to_string(&payload)?;
    sink.lock()
        .await
        .send(Message::Text(text.into()))
        .await
        .context("ws send")?;
    Ok(())
}

/// A real control connection for tests: the agent's end ([`WsSink`], as a
/// phone's hello registers it) and the phone's end, which reads what the agent sends.
#[cfg(test)]
pub(crate) mod test_socket {
    use super::*;
    use futures_util::StreamExt;

    pub(crate) type PhoneEnd =
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    pub(crate) async fn phone_socket() -> (WsSink, PhoneEnd) {
        use axum::extract::ws::WebSocketUpgrade;
        let (tx, rx) = oneshot::channel::<WsSink>();
        let tx = Arc::new(std::sync::Mutex::new(Some(tx)));
        let app = axum::Router::new().route(
            "/",
            axum::routing::get(move |ws: WebSocketUpgrade| {
                let tx = tx.clone();
                async move {
                    ws.on_upgrade(move |socket| async move {
                        let (sink, mut stream) = socket.split();
                        if let Some(tx) = tx.lock().unwrap().take() {
                            let _ = tx.send(Arc::new(Mutex::new(sink)));
                        }
                        while let Some(Ok(_)) = stream.next().await {}
                    })
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let (phone, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        (sink_of(rx).await, phone)
    }

    async fn sink_of(rx: oneshot::Receiver<WsSink>) -> WsSink {
        tokio::time::timeout(Duration::from_secs(5), rx).await.unwrap().unwrap()
    }

    /// The next JSON message the phone gets, or None when nothing comes within `wait`.
    pub(crate) async fn next_json(phone: &mut PhoneEnd, wait: Duration) -> Option<Value> {
        use tokio_tungstenite::tungstenite::Message as WsMessage;
        loop {
            match tokio::time::timeout(wait, phone.next()).await {
                Ok(Some(Ok(WsMessage::Text(t)))) => return serde_json::from_str(t.as_str()).ok(),
                Ok(Some(Ok(_))) => continue,
                _ => return None,
            }
        }
    }
}

fn blocklist_sync_payload(numbers: &[String]) -> Value {
    json!({
        "type": "blocklist_sync",
        "numbers": numbers,
    })
}

async fn send_blocklist_payload(sink: &WsSink, numbers: &[String]) -> Result<()> {
    send_ws_json(sink, blocklist_sync_payload(numbers)).await
}

/// Resolve E.164 / caller-id number for outbound callback.
pub fn callback_number(reply_contact: Option<&str>, caller_id: &str) -> String {
    reply_contact
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let c = caller_id.trim();
            if c.is_empty() {
                None
            } else {
                Some(c)
            }
        })
        .unwrap_or("")
        .to_string()
}

/// A call-back number the whitelist and the number rules allow
/// ([`callback_check`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackOk {
    /// International form (`+886912345678`).
    pub e164: String,
    /// Its country (ISO 3166 alpha-2, lowercase).
    pub country: String,
    /// The whitelist has this very number in full with its country code: it
    /// may be called from a SIM of another country.
    pub abroad_ok: bool,
}

/// Why [`callback_check`] refuses a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackRefusal {
    /// Not on the whitelist (an empty whitelist has nothing on it), or no
    /// phone number.
    NotListed,
    /// On it, but an emergency, short, premium-rate or abroad-by-prefix
    /// number, or one of another country than the SIM's.
    NotAllowed,
}

/// A whitelist entry as compared: one number in international form, or for
/// a prefix (`…*`) the international form the numbers start with.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WhitelistEntry {
    /// `intl`: written with its own country code (`+…` or `00…`).
    Number { e164: String, intl: bool },
    /// The international form the prefix reads as (one reading).
    Prefix(Vec<String>),
}

/// `digits` written at home in `iso` (calling code `code`) without the trunk
/// prefix: `0` in most countries, `8` in Russia, Kazakhstan and Belarus, `06`
/// in Hungary, the `1` before a +1 area code; Italy keeps its `0`.
fn without_trunk<'a>(iso: &str, code: &str, digits: &'a str) -> &'a str {
    let trunk = match iso {
        "it" | "sm" | "va" => "",
        "ru" | "kz" | "by" => "8",
        "hu" => "06",
        _ if code == "1" => "1",
        _ => "0",
    };
    if trunk.is_empty() {
        digits
    } else {
        digits.strip_prefix(trunk).unwrap_or(digits)
    }
}

/// A whitelist entry read on a SIM of `region`. None when it is no number:
/// empty, too short, of an unknown country code, without a country code and
/// no `region` to read it in, or a prefix with nothing after its country code
/// (`+886*`, `0*`: every number of a country). A prefix written without `+`
/// or `00` reads only as dialled at home (`09*` on a Taiwanese SIM: `+8869…`;
/// `8869*` there is `+8868869…`): in countries whose home numbers need no
/// trunk `0` (Italy, Norway, Singapore…) a home prefix can begin with the
/// country code's digits, so reading it with the code as well would widen it.
fn whitelist_entry(entry: &str, region: Option<&str>) -> Option<WhitelistEntry> {
    // Full-width digits and signs (a Chinese or Japanese keyboard) as plain ones.
    let entry: String = entry
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '＋' => '+',
            '＊' => '*',
            other => other,
        })
        .collect();
    let e = entry.trim();
    let prefix = e.ends_with('*');
    let raw = e.trim_end_matches('*').trim();
    if raw.is_empty() || raw.contains('*') {
        return None;
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let plus = raw.chars().find(|c| c.is_ascii_digit() || *c == '+') == Some('+');
    let intl = if plus { Some(digits.as_str()) } else { digits.strip_prefix("00") };
    if !prefix {
        let e164 = crate::phone_region::canonical_e164(raw, region)?;
        return Some(WhitelistEntry::Number { e164, intl: intl.is_some() });
    }
    if raw.chars().any(char::is_alphabetic) {
        return None;
    }
    let full = |code: &str, national: &str| {
        let national = if code == "39" { national } else { national.trim_start_matches('0') };
        (!national.is_empty()).then(|| format!("+{code}{national}"))
    };
    if let Some(d) = intl {
        let code = (1..=3)
            .filter(|&n| d.len() >= n)
            .map(|n| &d[..n])
            .find(|c| crate::phone_region::country_of_code(c).is_some())?;
        return full(code, &d[code.len()..]).map(|p| WhitelistEntry::Prefix(vec![p]));
    }
    let iso = region?;
    let code = crate::phone_region::calling_code(iso)?;
    full(code, without_trunk(iso, code, &digits)).map(|p| WhitelistEntry::Prefix(vec![p]))
}

/// Whether a call-back may dial `number` from a SIM of country `region` (ISO
/// 3166 alpha-2; a number without a country code reads as dialled there).
/// **Fail-closed:** an empty `whitelist` denies every number, and so does an
/// unknown `region` for a number without a country code.
///
/// Numbers are compared in international form: an entry is one number
/// (`+886 912 345 678`, `0912 345 678`), equal only to that very number, or a
/// prefix ending in `*` (`+8869*`, `09*`) with at least one digit after the
/// country code. A listed number then follows the rules of every number the
/// agent dials ([`crate::errands::check_number`]: no emergency, short,
/// premium-rate or abroad-by-prefix number), and is one of the SIM's country;
/// another country's only when an entry has that very number in full with its
/// country code (`+…`). The number is read as it dials
/// ([`crate::errands::clean_number`]: full-width digits as digits; anything
/// but digits and the signs written around them refuses it).
pub fn callback_check(number: &str, whitelist: &[String], region: Option<&str>) -> Result<CallbackOk, CallbackRefusal> {
    callback_check_in(number, whitelist, region, true)
}

/// [`callback_check`]; a number of another country than the SIM's only with
/// `allow_abroad` too.
fn callback_check_in(number: &str, whitelist: &[String], region: Option<&str>, allow_abroad: bool) -> Result<CallbackOk, CallbackRefusal> {
    let region = region
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| crate::phone_region::calling_code(r).is_some());
    let region = region.as_deref();
    let number = crate::errands::clean_number(number).ok_or(CallbackRefusal::NotListed)?;
    let number = number.as_str();
    let e164 = crate::phone_region::canonical_e164(number, region).ok_or(CallbackRefusal::NotListed)?;
    let country = crate::phone_region::normalize(number, region)
        .map(|n| n.country)
        .ok_or(CallbackRefusal::NotListed)?;
    let mut listed = false;
    let mut abroad_ok = false;
    for entry in whitelist.iter().filter_map(|e| whitelist_entry(e, region)) {
        match entry {
            WhitelistEntry::Number { e164: ref n, intl } if *n == e164 => {
                listed = true;
                abroad_ok |= intl;
            }
            WhitelistEntry::Prefix(ref readings) if readings.iter().any(|p| e164.starts_with(p.as_str())) => listed = true,
            _ => {}
        }
    }
    if !listed {
        return Err(CallbackRefusal::NotListed);
    }
    let abroad_ok = abroad_ok && allow_abroad;
    let home = region == Some(country);
    if !home && !abroad_ok {
        return Err(CallbackRefusal::NotAllowed);
    }
    crate::errands::check_number(number, country).map_err(|_| CallbackRefusal::NotAllowed)?;
    Ok(CallbackOk { e164, country: country.to_string(), abroad_ok })
}

/// [`callback_check`] passes.
pub fn callback_whitelist_allows(number: &str, whitelist: &[String], region: Option<&str>) -> bool {
    callback_check(number, whitelist, region).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_skips_normal_phones() {
        let phones = vec!["pixel-1".to_string(), "pixel-2".to_string(), "pixel-3".to_string()];
        let normal: HashSet<String> = ["pixel-2".to_string()].into_iter().collect();
        assert_eq!(pick_callback_phone(phones.iter(), "pixel-3", &normal, None, |_, _| false).as_deref(), Some("pixel-3"));
        // The preferred phone is a normal phone: another one calls.
        assert_eq!(pick_callback_phone(phones.iter(), "pixel-2", &normal, None, |_, _| false).as_deref(), Some("pixel-1"));
        let all: HashSet<String> = phones.iter().cloned().collect();
        assert_eq!(pick_callback_phone(phones.iter(), "pixel-1", &all, None, |_, _| false), None);
        assert_eq!(pick_callback_phone(std::iter::empty::<&String>(), "", &normal, None, |_, _| false), None);
    }

    #[test]
    fn pick_callback_phone_prefers_matching_sim_country() {
        let phones = vec![
            "pixel-1".to_string(),
            "pixel-2".to_string(),
            "pixel-3".to_string(),
            "pixel-4".to_string(),
        ];
        let normal: HashSet<String> = ["pixel-4".to_string()].into_iter().collect();
        let has_sim = |serial: &str, country: &str| match serial {
            "pixel-1" => country == "us",
            "pixel-2" => country == "tw",
            "pixel-3" => country == "jp",
            "pixel-4" => country == "tw", // normal phone must stay skipped
            _ => false,
        };
        // Even when prefer is pixel-1 (US), a TW destination prefers pixel-2 (TW).
        assert_eq!(
            pick_callback_phone(phones.iter(), "pixel-1", &normal, Some("tw"), has_sim).as_deref(),
            Some("pixel-2")
        );
        // JP destination picks pixel-3 (JP).
        assert_eq!(
            pick_callback_phone(phones.iter(), "pixel-1", &normal, Some("jp"), has_sim).as_deref(),
            Some("pixel-3")
        );
        // Unknown target country (or no matching SIM) falls back to prefer, then sorted usable.
        assert_eq!(
            pick_callback_phone(phones.iter(), "pixel-1", &normal, Some("de"), has_sim).as_deref(),
            Some("pixel-1")
        );
        assert_eq!(
            pick_callback_phone(phones.iter(), "pixel-4", &normal, Some("de"), has_sim).as_deref(),
            Some("pixel-1")
        );
    }

    /// A phone connection that never proved itself stays connected but is told
    /// nothing to dial or text; once its app proves itself, it is.
    #[tokio::test]
    async fn an_unchecked_connection_is_sent_no_call_and_no_text() {
        let reg = ControlRegistry::default();
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_phone("pixel-unchecked".into(), sink.clone(), false).await;
        reg.set_supports_sms("pixel-unchecked", true).await;
        assert_eq!(reg.connected_serials().await, vec!["pixel-unchecked".to_string()]);
        let wl = vec!["+886912345678".to_string()];
        assert!(!reg.try_dispatch_phone_callback("task-u1", "+886912345678", "pixel-unchecked", &wl).await.unwrap());
        assert!(!reg.try_dispatch_on("task-u2", "+886912345678", "pixel-unchecked", None, false).await.unwrap());
        assert!(!reg.can_send_sms("pixel-unchecked").await);
        for text in ["你好，我晚點回電", "こんにちは", "Привет", "مرحبا", "नमस्ते", "สวัสดีครับ"] {
            let out = reg.send_sms("pixel-unchecked", "sms-u", "+886912345678", text, Duration::from_millis(50)).await;
            assert!(matches!(out, SmsOutcome::Unsupported), "{text}: {out:?}");
        }
        assert!(test_socket::next_json(&mut phone, Duration::from_millis(80)).await.is_none(), "nothing reached it");
        // A checked phone among them is still the one that dials.
        let (good, mut good_phone) = test_socket::phone_socket().await;
        reg.register_phone("pixel-checked".into(), good, true).await;
        assert!(reg.try_dispatch_phone_callback("task-u3", "+886912345678", "pixel-unchecked", &wl).await.unwrap());
        let msg = test_socket::next_json(&mut good_phone, Duration::from_secs(2)).await.expect("place_call");
        assert_eq!(msg["type"], "place_call");
        assert!(test_socket::next_json(&mut phone, Duration::from_millis(80)).await.is_none());
        // The same phone back with the link check: trusted again.
        reg.register_phone("pixel-unchecked".into(), sink, true).await;
        assert!(reg.try_dispatch_on("task-u4", "+886912345678", "pixel-unchecked", None, false).await.unwrap());
        assert!(reg.can_send_sms("pixel-unchecked").await);
    }

    /// A call's live events go to that phone only, and never to a connection
    /// that did not prove itself.
    #[tokio::test]
    async fn a_live_event_goes_to_its_own_checked_phone_only() {
        let reg = ControlRegistry::default();
        let (mine, mut my_phone) = test_socket::phone_socket().await;
        let (other, mut other_phone) = test_socket::phone_socket().await;
        let (unchecked, mut unchecked_phone) = test_socket::phone_socket().await;
        reg.register_phone("pixel-live-a".into(), mine, true).await;
        reg.register_phone("pixel-live-b".into(), other, true).await;
        reg.register_phone("pixel-live-c".into(), unchecked, false).await;
        let ev = json!({"type": "live_event", "v": 1, "call": "lc_1", "seq": 1, "t": "line", "text": "مرحبا"});
        assert!(reg.send_control_json_to("pixel-live-a", &ev).await);
        let got = test_socket::next_json(&mut my_phone, Duration::from_secs(2)).await.expect("its event");
        assert_eq!(got, ev);
        assert!(test_socket::next_json(&mut other_phone, Duration::from_millis(80)).await.is_none());
        assert!(!reg.send_control_json_to("pixel-live-c", &ev).await);
        assert!(test_socket::next_json(&mut unchecked_phone, Duration::from_millis(80)).await.is_none());
        assert!(!reg.send_control_json_to("pixel-not-here", &ev).await);
    }

    #[tokio::test]
    async fn try_dispatch_switches_phone_by_sim_and_drops_old_sub_id() {
        let reg = ControlRegistry::default();
        let (s1, mut phone1) = test_socket::phone_socket().await;
        let (s2, mut phone2) = test_socket::phone_socket().await;
        reg.register_client("pixel-us-1".into(), s1).await;
        reg.register_client("pixel-tw-2".into(), s2).await;
        reg.set_phone_sim_countries("pixel-us-1", vec!["us".into()]).await;
        reg.set_phone_sim_countries("pixel-tw-2", vec!["tw".into()]).await;
        reg.remember_task_sim("task-tw", "pixel-us-1", 7).await;
        reg.remember_task_sim("task-us", "pixel-us-1", 7).await;

        let wl = vec!["+886912345678".to_string(), "+12025550143".to_string()];
        assert!(reg
            .try_dispatch_phone_callback("task-tw", "+886912345678", "pixel-us-1", &wl)
            .await
            .unwrap());
        let msg2 = test_socket::next_json(&mut phone2, Duration::from_secs(2))
            .await
            .expect("tw phone should receive place_call");
        assert_eq!(msg2["task_id"], "task-tw");
        assert!(msg2.get("sub_id").is_none(), "sub_id from pixel-us-1 must not be reused on pixel-tw-2");
        assert!(test_socket::next_json(&mut phone1, Duration::from_millis(80)).await.is_none());

        // Same phone as original: sub_id IS preserved.
        assert!(reg
            .try_dispatch_phone_callback("task-us", "+12025550143", "pixel-us-1", &wl)
            .await
            .unwrap());
        let msg1 = test_socket::next_json(&mut phone1, Duration::from_secs(2))
            .await
            .expect("us phone should receive place_call");
        assert_eq!(msg1["task_id"], "task-us");
        assert_eq!(msg1["sub_id"], 7);
    }

    fn wl(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn whitelist_numbers_match_only_the_same_full_number() {
        // Short entries and endings are no match.
        assert!(!callback_whitelist_allows("0912345123", &wl(&["123"]), Some("tw")));
        assert!(!callback_whitelist_allows("+886912345911", &wl(&["911"]), Some("tw")));
        assert!(!callback_whitelist_allows("0912123456", &wl(&["123456"]), Some("tw")));
        // The same number however written, read in the SIM's country.
        assert!(callback_whitelist_allows("0912345678", &wl(&["886912345678"]), Some("tw")));
        assert!(callback_whitelist_allows("+886 912 345 678", &wl(&["0912-345-678"]), Some("tw")));
        assert!(callback_whitelist_allows("2025550143", &wl(&["+1 202 555 0143"]), Some("us")));
        assert!(callback_whitelist_allows("03-1234-5678", &wl(&["+81 3 1234 5678"]), Some("jp")));
        assert!(callback_whitelist_allows("010-1234-5678", &wl(&["+82 10 1234 5678"]), Some("kr")));
        assert!(callback_whitelist_allows("8 912 345-67-89", &wl(&["+7 912 345 6789"]), Some("ru")));
        // A number ending like a listed one is another number.
        let tw = wl(&["+886 900 000 000"]);
        assert_eq!(callback_check("+882 16 900 000 000", &tw, Some("tw")), Err(CallbackRefusal::NotListed));
        assert_eq!(callback_check("+1 886900000000", &tw, Some("tw")), Err(CallbackRefusal::NotListed));
        // A local number is that country's: on a Japanese SIM it is no Taiwanese one.
        assert_eq!(callback_check("0912345678", &wl(&["+886912345678"]), Some("jp")), Err(CallbackRefusal::NotListed));
        // Without the SIM's country a local number reads as nothing.
        assert_eq!(callback_check("0912345678", &wl(&["0912345678"]), None), Err(CallbackRefusal::NotListed));
    }

    #[test]
    fn whitelist_prefixes_compare_in_full_and_need_a_digit_after_the_country_code() {
        let list = wl(&["+8869*"]);
        assert!(callback_whitelist_allows("0911222333", &list, Some("tw")));
        assert!(callback_whitelist_allows("+886 911 222 333", &list, Some("tw")));
        assert!(!callback_whitelist_allows("0212345678", &list, Some("tw")));
        // Numbers of other countries are not under a Taiwanese prefix.
        for foreign in ["+9600000000", "+9671234567", "+98 912 345 6789", "+91 98765 43210"] {
            assert!(!callback_whitelist_allows(foreign, &list, Some("tw")), "{foreign}");
        }
        // A prefix written as dialled at home is read in the SIM's country.
        assert!(callback_whitelist_allows("+886911222333", &wl(&["09*"]), Some("tw")));
        assert!(callback_whitelist_allows("090-1234-5678", &wl(&["+8190*"]), Some("jp")));
        assert!(callback_whitelist_allows("(212) 555-0143", &wl(&["1212*"]), Some("us")));
        assert!(callback_whitelist_allows("06 1234 5678", &wl(&["+3906*"]), Some("it")));
        // Nothing after the country code: every number of the country, refused.
        for broad in ["+886*", "0*", "00886*", "+*", "*", "+999*"] {
            assert!(!callback_whitelist_allows("0911222333", &wl(&[broad]), Some("tw")), "{broad}");
            assert!(!callback_whitelist_allows("+9600000000", &wl(&[broad]), Some("tw")), "{broad}");
        }
        // A prefix gives the SIM's country only.
        assert_eq!(callback_check("+12025550143", &wl(&["+1202*"]), Some("tw")), Err(CallbackRefusal::NotAllowed));
    }

    #[test]
    fn a_call_back_calls_the_sims_country_or_a_number_listed_in_full() {
        // Another country: only a number the whitelist has in full with its country code.
        let ok = callback_check("+81 3 1234 5678", &wl(&["+81312345678"]), Some("tw")).unwrap();
        assert_eq!((ok.e164.as_str(), ok.country.as_str(), ok.abroad_ok), ("+81312345678", "jp", true));
        let ok = callback_check("0912345678", &wl(&["0912345678"]), Some("tw")).unwrap();
        assert_eq!((ok.e164.as_str(), ok.country.as_str(), ok.abroad_ok), ("+886912345678", "tw", false));
        // An entry written with 00 has its country code too.
        assert_eq!(callback_check("+81312345678", &wl(&["0081312345678"]), Some("tw")).map(|o| o.abroad_ok), Ok(true));
        // Listed, but not for a call: emergency, short, premium-rate, abroad by prefix.
        for (n, sim) in [
            ("0204123456", "tw"),
            ("+886 204 123 456", "tw"),
            ("+1 900 555 0143", "us"),
            ("0990-123-456", "jp"),
            ("+44 909 876 5432", "gb"),
            ("019 813 1234", "tw"),
            ("00 81 3 1234 5678", "tw"),
        ] {
            assert_eq!(callback_check(n, &wl(&[n]), Some(sim)), Err(CallbackRefusal::NotAllowed), "{n} on {sim}");
        }
        for short in ["110", "119", "911", "112", "1999"] {
            assert!(callback_check(short, &wl(&[short]), Some("tw")).is_err(), "{short}");
        }
        // Another country listed only by a prefix, or written without its own code: refused.
        assert_eq!(callback_check("+66 81 234 5678", &wl(&["+6681*"]), Some("tw")), Err(CallbackRefusal::NotAllowed));
        assert_eq!(callback_check("4165550143", &wl(&["4165550143"]), Some("us")), Err(CallbackRefusal::NotAllowed));
    }

    #[test]
    fn start_callback_request_payload() {
        let mut s = CallbackSession::new("task-1", "+15551234567");
        let v = start_callback_request(&mut s, Some("call-abc"));
        assert_eq!(v["type"], "place_call");
        assert_eq!(v["number"], "+15551234567");
        assert_eq!(v["call_id"], "call-abc");
        assert_eq!(v["task_id"], "task-1");
        assert_eq!(s.phase, CallbackPhase::Dialing);
        assert!(v.get("sub_id").is_none());
        // The SIM of the call the task came from goes with the dial command.
        let mut s = CallbackSession::new("task-2", "0912345678");
        s.sub_id = Some(3);
        assert_eq!(start_callback_request(&mut s, None)["sub_id"], 3);
    }

    #[tokio::test]
    async fn call_back_uses_the_calls_sim_only_on_the_same_phone() {
        let reg = ControlRegistry::default();
        // The call came in on the work-profile twin; its control connection is the main app's.
        reg.remember_task_sim("task-1", "pixel-1010341", 4).await;
        assert_eq!(reg.task_sim_on("task-1", "pixel-10341").await, Some(4));
        assert_eq!(reg.task_sim_on("task-1", "pixel-10342").await, None);
        assert_eq!(reg.task_sim_on("task-2", "pixel-10341").await, None);
        // Only the newest tasks are kept.
        for i in 0..RECENT_MAX {
            reg.remember_task_sim(&format!("t{i}"), "pixel-10341", 1).await;
        }
        assert_eq!(reg.task_sim_on("task-1", "pixel-10341").await, None);
        assert_eq!(reg.task_sim_on("t0", "pixel-10341").await, Some(1));
    }

    #[test]
    fn callback_number_prefers_reply_contact() {
        assert_eq!(callback_number(Some("+886911"), "+886900"), "+886911");
        assert_eq!(callback_number(None, "+886900"), "+886900");
        assert_eq!(callback_number(Some(""), ""), "");
    }

    #[test]
    fn whitelist_fail_closed_empty() {
        assert!(!callback_whitelist_allows("+886911222333", &[], Some("tw")));
        assert!(!callback_whitelist_allows("0911222333", &[String::new()], Some("tw")));
    }

    #[test]
    fn whitelist_exact_and_tw_equiv() {
        let list = vec!["+886 911-222-333".to_string()];
        assert!(callback_whitelist_allows("0911222333", &list, Some("tw")));
        assert!(callback_whitelist_allows("+886911222333", &list, Some("tw")));
        assert!(!callback_whitelist_allows("0911222334", &list, Some("tw")));
    }

    /// A call-back calls the country of the SIM its call came in on: a phone
    /// whose SIMs are of another country does not dial it, unless the
    /// whitelist has that very number in full with its country code (then the
    /// phone is told it may call abroad).
    #[tokio::test]
    async fn a_call_back_goes_out_only_on_a_sim_of_its_country() {
        let reg = ControlRegistry::default();
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-cb-jp".into(), sink).await;
        reg.set_phone_sim_countries("pixel-cb-jp", vec!["jp".into()]).await;
        crate::phone_region::note_sim("pixel-cb-took-tw", "tw");
        assert_eq!(reg.callback_region("task-cb-1", "pixel-cb-took-tw").await.as_deref(), Some("tw"));
        // Taiwanese numbers by prefix: no connected phone has a Taiwanese SIM.
        assert!(!reg
            .try_dispatch_phone_callback("task-cb-1", "0912345678", "pixel-cb-took-tw", &wl(&["+8869*"]))
            .await
            .unwrap());
        assert!(test_socket::next_json(&mut phone, Duration::from_millis(80)).await.is_none());
        // Another country's number: refused.
        assert!(reg
            .try_dispatch_phone_callback("task-cb-2", "+9600000000", "pixel-cb-took-tw", &wl(&["+8869*"]))
            .await
            .is_err());
        // Listed in full with its country code: it goes, and the phone may call it abroad.
        assert!(reg
            .try_dispatch_phone_callback("task-cb-3", "+81 3 1234 5678", "pixel-cb-took-tw", &wl(&["+81312345678"]))
            .await
            .unwrap());
        let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
        assert_eq!((msg["number"].as_str(), msg["abroad_ok"].as_bool()), (Some("+81312345678"), Some(true)));
        // The SIM's own country: no word about abroad.
        assert!(reg
            .try_dispatch_phone_callback("task-cb-4", "03-1234-5678", "pixel-cb-jp", &wl(&["+8131*"]))
            .await
            .unwrap());
        let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
        assert!(msg.get("abroad_ok").is_none(), "{msg}");
        assert_eq!(msg["number"].as_str(), Some("+81312345678"), "the number as checked");
    }

    /// Dialled again (an appointment's answer, a call-back an incoming call
    /// held): how the number is written (`+…`) never lets it go abroad; the
    /// whitelist's word from its first dial does.
    #[tokio::test]
    async fn a_redial_calls_abroad_only_when_its_first_dial_could() {
        let reg = ControlRegistry::default();
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-rd-jp".into(), sink).await;
        reg.set_phone_sim_countries("pixel-rd-jp", vec!["jp".into()]).await;
        crate::phone_region::note_sim("pixel-rd-took-tw", "tw");
        // A Taiwanese number, the phone left has only a Japanese SIM: not dialled.
        for n in ["+886 912 000 111", "+886912000111", "0912-000-111", "＋８８６９１２０００１１１"] {
            assert!(!reg.try_redial_phone_callback("task-rd-1", n, "pixel-rd-took-tw", false).await.unwrap(), "{n}");
        }
        assert!(test_socket::next_json(&mut phone, Duration::from_millis(80)).await.is_none());
        // Another country's number: refused unless its first dial was allowed abroad.
        for n in ["+81 3 1234 5678", "+44 20 7946 0000", "+1 202 555 0143"] {
            assert!(reg.try_redial_phone_callback("task-rd-2", n, "pixel-rd-took-tw", false).await.is_err(), "{n}");
        }
        assert!(reg.try_redial_phone_callback("task-rd-3", "+886 912 000 111", "pixel-rd-took-tw", true).await.unwrap());
        let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
        assert_eq!((msg["number"].as_str(), msg["abroad_ok"].as_bool()), (Some("+886912000111"), Some(true)));
    }

    /// The SIM a call-back goes out on is one of the number's country: the
    /// phone's default SIM of another country never reads it as its own.
    #[tokio::test]
    async fn a_call_back_picks_a_sim_of_the_numbers_country() {
        let reg = ControlRegistry::default();
        let book = crate::errands::SimBook::in_memory();
        reg.set_sim_book(book.clone());
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-sim-2".into(), sink).await;
        book.note_list("pixel-sim-2", &json!([{"sub_id": 1, "country": "jp"}, {"sub_id": 2, "country": "tw"}]));
        crate::phone_region::note_sim("pixel-sim-2", "tw");
        for (i, n) in ["0912345678", "+886 912 345 678", "０９１２３４５６７８", "(09) 1234-5678"].into_iter().enumerate() {
            let task = format!("task-sim-{i}");
            assert!(reg.try_dispatch_phone_callback(&task, n, "pixel-sim-2", &wl(&["+8869*"])).await.unwrap(), "{n}");
            let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
            assert_eq!((msg["number"].as_str(), msg["sub_id"].as_i64()), (Some("+886912345678"), Some(2)), "{n}");
            assert!(msg.get("abroad_ok").is_none(), "{msg}");
        }
        // The call came in on the Japanese SIM and the whitelist has the
        // Taiwanese number in full: it still goes out on the Taiwanese SIM.
        reg.remember_task_sim("task-sim-jp", "pixel-sim-2", 1).await;
        assert!(reg
            .try_dispatch_phone_callback("task-sim-jp", "+886 912 345 678", "pixel-sim-2", &wl(&["+886912345678"]))
            .await
            .unwrap());
        let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
        assert_eq!((msg["number"].as_str(), msg["sub_id"].as_i64()), (Some("+886912345678"), Some(2)));
        // A Taiwanese number by prefix from that call (read on its Japanese SIM): refused.
        assert!(reg.try_dispatch_phone_callback("task-sim-jp", "0912345678", "pixel-sim-2", &wl(&["+8869*"])).await.is_err());
        // A phone whose SIMs are known and none of the number's country: not dialled.
        let (sink, mut other) = test_socket::phone_socket().await;
        reg.register_client("pixel-sim-3".into(), sink).await;
        book.note_list("pixel-sim-3", &json!([{"sub_id": 5, "country": "jp"}]));
        crate::phone_region::note_sim("pixel-sim-3", "tw");
        reg.set_normal_mode("pixel-sim-2", true).await;
        assert!(!reg.try_dispatch_phone_callback("task-sim-x", "0912345678", "pixel-sim-3", &wl(&["+8869*"])).await.unwrap());
        assert!(test_socket::next_json(&mut other, Duration::from_millis(80)).await.is_none());
    }

    /// An errand tells the phone it may call abroad only when the owner
    /// confirmed that call; otherwise the phone's own check stands.
    #[tokio::test]
    async fn an_errand_may_call_abroad_only_as_confirmed() {
        let reg = ControlRegistry::default();
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-errand-ab".into(), sink).await;
        for (n, confirmed) in [("+886223456789", false), ("+81312345678", true), ("+66812345678", false)] {
            assert!(reg.try_dispatch_on("errand-ab", n, "pixel-errand-ab", Some(1), confirmed).await.unwrap());
            let msg = test_socket::next_json(&mut phone, Duration::from_secs(2)).await.expect("place_call");
            assert_eq!((msg["number"].as_str(), msg["sub_id"].as_i64()), (Some(n), Some(1)));
            assert_eq!(msg.get("abroad_ok").and_then(Value::as_bool), confirmed.then_some(true), "{n}");
        }
    }

    #[test]
    fn a_call_backs_sim_is_of_its_numbers_country() {
        let subs = vec![(1, "jp".to_string()), (2, "tw".to_string()), (3, "tw".to_string())];
        // The call's own SIM when it is of that country, else the first one of it.
        assert_eq!(callback_sim(&subs, Some(3), "tw", false), Some(Some(3)));
        assert_eq!(callback_sim(&subs, Some(1), "tw", false), Some(Some(2)));
        assert_eq!(callback_sim(&subs, None, "TW", false), Some(Some(2)));
        // None of that country: not dialled, unless it may go abroad.
        assert_eq!(callback_sim(&subs, Some(1), "kr", false), None);
        assert_eq!(callback_sim(&subs, Some(1), "kr", true), Some(Some(1)));
        assert_eq!(callback_sim(&subs, None, "kr", true), Some(None));
        // SIMs not known: the call's own (the phone checks the number on it).
        assert_eq!(callback_sim(&[], Some(4), "tw", false), Some(Some(4)));
        assert_eq!(callback_sim(&[], None, "tw", false), Some(None));
    }

    /// The number is read the way it dials: a full-width digit is a digit, and
    /// anything else that is no part of a number refuses it.
    #[test]
    fn a_call_back_number_is_read_as_it_dials() {
        let list = wl(&["0912-345-678"]);
        assert!(callback_whitelist_allows("0912345678", &list, Some("tw")));
        assert!(callback_whitelist_allows("０９１２－３４５－６７８", &list, Some("tw")));
        assert!(callback_whitelist_allows("＋８８６ ９１２ ３４５ ６７８", &list, Some("tw")));
        assert!(callback_whitelist_allows("（０９１２）３４５６７８", &list, Some("tw")));
        // Entries written full-width read the same.
        assert!(callback_whitelist_allows("+886912345678", &wl(&["０９１２－３４５－６７８"]), Some("tw")));
        assert!(callback_whitelist_allows("0912345678", &wl(&["＋８８６９＊"]), Some("tw")));
        // One full-width digit more is another number, not the listed one.
        assert_eq!(callback_check("0912９345678", &list, Some("tw")), Err(CallbackRefusal::NotListed));
        assert_eq!(callback_check("09１2345678９", &list, Some("tw")), Err(CallbackRefusal::NotListed));
        // Digits of other scripts, letters and dial codes: no number to call.
        for odd in [
            "٠٩١٢٣٤٥٦٧٨",
            "۰۹۱۲۳۴۵۶۷۸",
            "०९१२३४५६७८",
            "0912-345-678#",
            "0912*345678",
            "0912,345678",
            "0912;345678",
            "tel:0912345678",
            "0912 345 678 ext 2",
            "0912 345 678 內線 2",
        ] {
            assert_eq!(callback_check(odd, &list, Some("tw")), Err(CallbackRefusal::NotListed), "{odd}");
        }
        let ok = callback_check("０９１２ ３４５ ６７８", &wl(&["+8869*"]), Some("tw")).unwrap();
        assert_eq!((ok.e164.as_str(), ok.abroad_ok), ("+886912345678", false));
    }

    /// A prefix written without `+` or `00` reads only as dialled at home;
    /// the country code goes in with `+` (or `00`).
    #[test]
    fn a_prefix_without_plus_reads_as_dialled_at_home() {
        for (n, entry, sim) in [
            ("0912345678", "+8869*", "tw"),
            ("0912345678", "09*", "tw"),
            ("０９１２３４５６７８", "０９＊", "tw"),
            ("0912345678", "＋８８６９＊", "tw"),
            ("090-1234-5678", "+8190*", "jp"),
            ("090-1234-5678", "090*", "jp"),
            ("010-1234-5678", "010*", "kr"),
            ("8 912 345-67-89", "89*", "ru"),
            ("(212) 555-0143", "1212*", "us"),
            ("06 1234 5678", "06*", "it"),
            ("081 234 5678", "081*", "th"),
            ("050 123 4567", "050*", "ae"),
        ] {
            assert!(callback_whitelist_allows(n, &wl(&[entry]), Some(sim)), "{n} under {entry} on {sim}");
        }
        // Written without `+`, the country code is not read as one.
        for (n, entry, sim) in [
            ("0912345678", "8869*", "tw"),
            ("0912345678", "８８６９＊", "tw"),
            ("090-1234-5678", "8190*", "jp"),
            // Home numbers that need no trunk 0 may begin with the code's digits:
            // these stay as narrow as written.
            ("347 000 0000", "393*", "it"),
            ("900 00 000", "479*", "no"),
            ("9000 0000", "659*", "sg"),
            ("20 00 00 00", "452*", "dk"),
        ] {
            assert!(!callback_whitelist_allows(n, &wl(&[entry]), Some(sim)), "{n} under {entry} on {sim}");
        }
        assert!(callback_whitelist_allows("393 000 0000", &wl(&["393*"]), Some("it")));
        assert!(callback_whitelist_allows("0988869123", &wl(&["09888*"]), Some("tw")));
        assert!(callback_whitelist_allows("+886 2 8869 1234", &wl(&["028869*"]), Some("tw")));
        // The code alone, or with only zeros after it: every number of the country, refused.
        for broad in ["886*", "8860*", "886 0*"] {
            assert!(!callback_whitelist_allows("0912345678", &wl(&[broad]), Some("tw")), "{broad}");
        }
        // Another country's code without `+` is no prefix of it.
        assert!(!callback_whitelist_allows("+81 90 1234 5678", &wl(&["8190*"]), Some("tw")));
        // A prefix gives the SIM's country only.
        assert_eq!(callback_check("+81 90 1234 5678", &wl(&["090*"]), Some("jp")).map(|o| o.abroad_ok), Ok(false));
    }

    #[test]
    fn send_sms_message_and_its_result() {
        assert_eq!(
            send_sms_payload("task-1", "+886912345678", "你好", None),
            json!({"type": "send_sms", "id": "task-1", "to": "+886912345678", "text": "你好"})
        );
        assert_eq!(
            send_sms_payload("task-1", "0912345678", "hi", Some(2)),
            json!({"type": "send_sms", "id": "task-1", "to": "0912345678", "text": "hi", "sub_id": 2})
        );
        let ok = json!({"type": "send_sms_result", "id": "task-1", "ok": true});
        assert_eq!(parse_sms_result(&ok), Some(("task-1".to_string(), SmsOutcome::Sent)));
        let failed = json!({"type": "send_sms_result", "id": "task-1", "ok": false, "error": "no_service"});
        assert_eq!(
            parse_sms_result(&failed),
            Some(("task-1".to_string(), SmsOutcome::Failed("no_service".into())))
        );
        let odd = json!({"type": "send_sms_result", "id": "x", "ok": false, "error": "<script>"});
        assert_eq!(parse_sms_result(&odd).unwrap().1, SmsOutcome::Failed("generic_failure".into()));
        assert_eq!(parse_sms_result(&json!({"type": "place_call_ack", "id": "x"})), None);
        assert_eq!(parse_sms_result(&json!({"type": "send_sms_result", "ok": true})), None);
        assert!(sms_to_ok("+886912345678") && sms_to_ok("0912345678"));
        assert!(!sms_to_ok("09-12") && !sms_to_ok("++886") && !sms_to_ok("") && !sms_to_ok("abc"));
        assert_eq!(control_serials("pixel-1010341"), vec!["pixel-1010341", "pixel-10341"]);
        assert_eq!(control_serials("pixel-10341"), vec!["pixel-10341"]);
    }

    #[tokio::test]
    async fn send_sms_needs_a_connected_phone_and_results_reach_their_waiter() {
        let reg = ControlRegistry::default();
        let out = reg
            .send_sms("pixel-1", "t1", "+886912345678", "hi", Duration::from_millis(50))
            .await;
        assert_eq!(out, SmsOutcome::Offline);
        // A result arrives for a message that is waiting.
        let (tx, rx) = oneshot::channel();
        reg.sms_waiters.lock().await.insert("t2".into(), ("pixel-1".into(), tx));
        let msg = json!({"type": "send_sms_result", "id": "t2", "ok": false, "error": "radio_off"});
        assert!(reg.handle_sms_result(&msg).await);
        assert_eq!(rx.await.unwrap(), SmsOutcome::Failed("radio_off".into()));
        assert!(!reg.handle_sms_result(&msg).await);
        // The same id while one waits: refused, and the waiting one still gets its answer.
        let (tx, rx) = oneshot::channel();
        reg.sms_waiters.lock().await.insert("t4".into(), ("pixel-1".into(), tx));
        let again = reg
            .send_sms("pixel-1", "t4", "+886912345678", "hi", Duration::from_millis(50))
            .await;
        assert_eq!(again, SmsOutcome::Busy);
        assert!(reg.handle_sms_result(&json!({"type": "send_sms_result", "id": "t4", "ok": true})).await);
        assert_eq!(rx.await.unwrap(), SmsOutcome::Sent);
        // The phone drops: its waiting messages end, its texting flag goes.
        let (tx, rx) = oneshot::channel();
        reg.sms_waiters.lock().await.insert("t3".into(), ("pixel-1".into(), tx));
        reg.set_supports_sms("pixel-1", true).await;
        reg.unregister_client("pixel-1").await;
        assert!(rx.await.is_err());
        assert!(!reg.sms_capable.lock().await.contains("pixel-1"));
    }

    #[tokio::test]
    async fn sms_results_count_once_and_late_ones_are_kept() {
        let reg = ControlRegistry::default();
        assert_eq!(reg.sms_outcome("t5").await, None);
        // The agent stopped waiting (90 s) before the phone answered: still recorded.
        let late = json!({"type": "send_sms_result", "id": "t5", "ok": true});
        assert!(!reg.handle_sms_result(&late).await);
        assert_eq!(reg.sms_outcome("t5").await, Some((true, None)));
        // The phone resends its recent results after reconnecting: counted once,
        // and a different one does not undo a settled text.
        assert!(!reg.handle_sms_result(&late).await);
        let replay = json!({"type": "send_sms_result", "id": "t5", "ok": false, "error": "no_service"});
        assert!(!reg.handle_sms_result(&replay).await);
        assert_eq!(reg.sms_outcome("t5").await, Some((true, None)));
        // The phone timed out (60 s), then its radio answered: the real result
        // replaces the timeout, a resent timeout does not come back.
        let timeout = json!({"type": "send_sms_result", "id": "t8", "ok": false, "error": "timeout"});
        let sent = json!({"type": "send_sms_result", "id": "t8", "ok": true});
        assert!(!reg.handle_sms_result(&timeout).await);
        assert_eq!(reg.sms_outcome("t8").await, Some((false, None)));
        assert!(!reg.handle_sms_result(&sent).await);
        assert_eq!(reg.sms_outcome("t8").await, Some((true, None)));
        assert!(!reg.handle_sms_result(&timeout).await);
        assert!(!reg.handle_sms_result(&sent).await);
        assert_eq!(reg.sms_outcome("t8").await, Some((true, None)));
        // A send still waiting is not ended by the phone's timeout; it gets the
        // real result that follows.
        let (tx, mut rx) = oneshot::channel();
        reg.sms_waiters.lock().await.insert("t9".into(), ("pixel-1".into(), tx));
        let t9_timeout = json!({"type": "send_sms_result", "id": "t9", "ok": false, "error": "timeout"});
        assert!(!reg.handle_sms_result(&t9_timeout).await);
        assert!(rx.try_recv().is_err());
        assert!(reg.handle_sms_result(&json!({"type": "send_sms_result", "id": "t9", "ok": true})).await);
        assert_eq!(rx.await.unwrap(), SmsOutcome::Sent);
        // A waiting send gets the first result; a repeat does not reach it twice.
        let (tx, rx) = oneshot::channel();
        reg.sms_waiters.lock().await.insert("t6".into(), ("pixel-1".into(), tx));
        let failed = json!({"type": "send_sms_result", "id": "t6", "ok": false, "error": "radio_off"});
        assert!(reg.handle_sms_result(&failed).await);
        assert_eq!(rx.await.unwrap(), SmsOutcome::Failed("radio_off".into()));
        assert!(!reg.handle_sms_result(&failed).await);
        assert_eq!(reg.sms_outcome("t6").await, Some((false, None)));
        // Delivery reports: every part has to arrive.
        let delivered = |ok: bool| json!({"type": "send_sms_delivered", "id": "t5", "ok": ok});
        assert!(reg.handle_sms_delivered(&delivered(true)).await);
        assert_eq!(reg.sms_outcome("t5").await, Some((true, Some(true))));
        assert!(reg.handle_sms_delivered(&delivered(false)).await);
        assert!(reg.handle_sms_delivered(&delivered(true)).await);
        assert_eq!(reg.sms_outcome("t5").await, Some((true, Some(false))));
        assert!(!reg.handle_sms_delivered(&json!({"type": "send_sms_result", "id": "t5"})).await);
        // A delivery report before the result: it went out.
        let early = json!({"type": "send_sms_delivered", "id": "t7", "ok": true});
        assert!(reg.handle_sms_delivered(&early).await);
        assert_eq!(reg.sms_outcome("t7").await, Some((true, Some(true))));
    }

    #[tokio::test]
    async fn only_apps_that_say_so_can_decline() {
        let reg = ControlRegistry::default();
        assert!(!reg.supports_reject("pixel-10341").await);
        reg.set_supports_reject("pixel-10341", true).await;
        assert!(reg.supports_reject("pixel-10341").await);
        // The work-profile twin's call rings on the main app's connection.
        assert!(reg.supports_reject("pixel-1010341").await);
        // A reconnect with an older app (no field) takes it back; so does a drop.
        reg.set_supports_reject("pixel-10341", false).await;
        assert!(!reg.supports_reject("pixel-10341").await);
        reg.set_supports_reject("pixel-10341", true).await;
        reg.unregister_client("pixel-10341").await;
        assert!(!reg.supports_reject("pixel-10341").await);
    }

    #[tokio::test]
    async fn stale_call_id_and_errand_events_do_not_clobber_session_or_tasks() {
        let reg = ControlRegistry::default();
        let root = std::env::temp_dir().join(format!("bageo-cb-stale-{}", Uuid::new_v4()));
        let tasks = TaskStore::new(root.clone());

        let mut s1 = CallbackSession::new("errand-1", "0912345678");
        s1.call_id = "call-old".into();
        s1.phase = CallbackPhase::Dialing;
        reg.register_callback_session("errand-1", "call-old".into(), s1).await;

        let mut s2 = CallbackSession::new("errand-1", "0912345678");
        s2.call_id = "call-new".into();
        s2.phase = CallbackPhase::Dialing;
        reg.register_callback_session("errand-1", "call-new".into(), s2).await;

        assert!(reg.call_index.lock().await.get("call-old").is_none());
        // Late call_end from call-old must NOT mark call-new Done/Failed.
        reg.handle_phone_event(&json!({"type": "call_end", "task_id": "errand-1", "call_id": "call-old"}), &tasks).await;
        assert_eq!(reg.callback_session_for("errand-1", "").await.unwrap().phase, CallbackPhase::Dialing);

        // sim_not_found parses as Failed("sim_not_found") rather than generic_failure.
        let parsed = parse_sms_result(&json!({"type": "send_sms_result", "id": "s1", "ok": false, "error": "sim_not_found"})).unwrap();
        assert_eq!(parsed.1, SmsOutcome::Failed("sim_not_found".into()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn an_incoming_call_marks_the_dial_failed_without_a_hard_failure() {
        let reg = ControlRegistry::default();
        let root = std::env::temp_dir().join(format!("bageo-cb-incoming-{}", Uuid::new_v4()));
        let tasks = TaskStore::new(root.clone());
        let task = tasks
            .create(crate::tasks::TaskRecord {
                id: "task-h6-defer".into(),
                created_at: String::new(),
                updated_at: String::new(),
                call_id: String::new(),
                serial: "phone-h6-defer".into(),
                caller_id: "0912000707".into(),
                status: crate::tasks::TaskStatus::Pending,
                intent: crate::tasks::TaskIntent::Callback,
                summary: String::new(),
                transcript: String::new(),
                datetime_hint: None,
                reply_method: crate::tasks::ReplyMethod::None,
                reply_contact: None,
                contact_verified: false,
                voicemail_path: None,
                calendar_event_id: None,
                fulfill_error: None,
                openclaw_ref: None,
                events: Vec::new(),
                appointment: None,
            })
            .await
            .unwrap();
        let mut session = CallbackSession::new(&task.id, "0912000707");
        session.call_id = "cid-h6-defer".into();
        session.serial = "phone-h6-defer".into();
        session.phase = CallbackPhase::Dialing;
        reg.register_callback_session("task-h6-defer", "cid-h6-defer".into(), session).await;
        reg.handle_phone_event(
            &json!({"type": "place_call_failed", "reason": "incoming_call", "call_id": "cid-h6-defer", "task_id": "task-h6-defer"}),
            &tasks,
        )
        .await;
        assert_eq!(reg.callback_session_for("task-h6-defer", "").await.unwrap().phase, CallbackPhase::Failed);
        let kept = tasks.get("task-h6-defer").await.unwrap();
        assert!(kept.fulfill_error.is_none());
        assert!(!kept.events.iter().any(|e| e == "callback_place_call_failed"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// The phone can answer before `send` returns. The session is registered
    /// first, so the answer is applied. A send that fails drops only that call.
    #[tokio::test]
    async fn a_phone_reply_during_place_call_is_applied_and_a_failed_send_is_rolled_back() {
        let reg = ControlRegistry::default();
        let root = std::env::temp_dir().join(format!("bageo-cb-race-{}", Uuid::new_v4()));
        let tasks = TaskStore::new(root.clone());
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-race".into(), sink).await;

        let reg2 = reg.clone();
        let tasks2 = tasks.clone();
        let reader = tokio::spawn(async move {
            let msg = test_socket::next_json(&mut phone, Duration::from_secs(3)).await.expect("place_call");
            let failed = json!({
                "type": "place_call_failed",
                "reason": "radio_off",
                "call_id": msg["call_id"],
                "task_id": msg["task_id"],
            });
            reg2.handle_phone_event(&failed, tasks2.as_ref()).await;
            msg
        });
        assert!(reg.try_dispatch_on("task-race", "+12025550199", "pixel-race", None, true).await.unwrap());
        let msg = reader.await.unwrap();
        let session = reg.callback_session_for("task-race", "").await.unwrap();
        assert_eq!(session.phase, CallbackPhase::Failed, "the failure arrived during send and must not be dropped");
        assert_eq!(session.call_id, msg["call_id"].as_str().unwrap());

        // The other route, and outbound_ready, the same way.
        let (sink, mut phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-race-ack".into(), sink).await;
        reg.set_phone_sim_countries("pixel-race-ack", vec!["us".into()]).await;
        let reg2 = reg.clone();
        let tasks2 = tasks.clone();
        let reader = tokio::spawn(async move {
            let msg = test_socket::next_json(&mut phone, Duration::from_secs(3)).await.expect("place_call");
            let ready = json!({
                "type": "outbound_ready",
                "call_id": msg["call_id"],
                "task_id": msg["task_id"],
            });
            reg2.handle_phone_event(&ready, tasks2.as_ref()).await;
            msg
        });
        let wl = vec!["+12025550198".to_string()];
        assert!(reg
            .try_dispatch_phone_callback("task-race-ready", "+12025550198", "pixel-race-ack", &wl)
            .await
            .unwrap());
        let msg = reader.await.unwrap();
        let session = reg.callback_session_for("task-race-ready", "").await.unwrap();
        assert_eq!(session.phase, CallbackPhase::Connected);
        assert_eq!(session.call_id, msg["call_id"].as_str().unwrap());

        // A failed send removes the session it just registered.
        let (dead, phone) = test_socket::phone_socket().await;
        reg.register_client("pixel-race-dead".into(), dead.clone()).await;
        drop(phone);
        let mut send_failed = false;
        for _ in 0..30 {
            if send_ws_json(&dead, json!({"type": "ping"})).await.is_err() {
                send_failed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(send_failed, "a closed control socket must reject a send");
        let err = reg.try_dispatch_on("task-race-dead", "+12025550197", "pixel-race-dead", None, true).await;
        assert!(err.is_err(), "place_call must fail when the phone is gone");
        assert!(reg.callback_session_for("task-race-dead", "").await.is_none(), "a failed send leaves no session");

        // A newer dial's call_id is not the one that failed: it stays.
        let mut kept = CallbackSession::new("task-race-dead", "+12025550197");
        kept.call_id = "cid-newer".into();
        kept.phase = CallbackPhase::Dialing;
        reg.register_callback_session("task-race-dead", "cid-newer".into(), kept).await;
        reg.forget_callback_session_if("task-race-dead", "cid-old").await;
        assert_eq!(reg.callback_session_for("task-race-dead", "").await.unwrap().call_id, "cid-newer");
        reg.forget_callback_session_if("task-race-dead", "cid-newer").await;
        assert!(reg.callback_session_for("task-race-dead", "").await.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    /// Closing the live socket forgets trust and abilities. Closing a stale
    /// socket, or reconnecting while the old one closes, must not.
    #[tokio::test]
    async fn a_reconnect_keeps_the_new_connections_trust_and_abilities() {
        let reg = ControlRegistry::default();
        let serial = "pixel-reconn";
        let (old, _) = test_socket::phone_socket().await;
        reg.register_phone(serial.into(), old.clone(), false).await;
        reg.set_supports_sms(serial, true).await;
        reg.set_supports_reject(serial, true).await;
        let (live, _) = test_socket::phone_socket().await;
        reg.register_phone(serial.into(), live.clone(), false).await;
        reg.set_supports_sms(serial, true).await;
        reg.set_supports_reject(serial, true).await;
        // The old socket closing must not wipe the new connection.
        // can_send_sms is false while untrusted; the sets themselves must stay.
        reg.unregister_client_sink(serial, &old).await;
        assert!(reg.supports_reject(serial).await);
        assert!(reg.sms_capable.lock().await.contains(serial));
        assert!(reg.untrusted.lock().await.contains(serial));
        assert!(!reg.try_dispatch_on("task-reconn-stale", "+12025550196", serial, None, true).await.unwrap(), "still untrusted");

        // The live socket closing does forget them.
        reg.unregister_client_sink(serial, &live).await;
        assert!(!reg.supports_reject(serial).await);
        assert!(!reg.can_send_sms(serial).await);

        // A reconnect that lands while the old close forgets must stay untrusted,
        // with the abilities its own hello set.
        for i in 0..4 {
            let (old, _) = test_socket::phone_socket().await;
            reg.register_phone(serial.into(), old.clone(), false).await;
            reg.set_supports_sms(serial, true).await;
            reg.set_supports_reject(serial, true).await;
            let reg2 = reg.clone();
            let old2 = old.clone();
            let closing = tokio::spawn(async move {
                reg2.unregister_client_sink(serial, &old2).await;
            });
            tokio::task::yield_now().await;
            let (new_sink, _) = test_socket::phone_socket().await;
            reg.register_phone(serial.into(), new_sink, false).await;
            reg.set_supports_sms(serial, true).await;
            reg.set_supports_reject(serial, true).await;
            closing.await.unwrap();
            assert!(reg.supports_reject(serial).await, "iter {i}: abilities wiped");
            assert!(reg.sms_capable.lock().await.contains(serial), "iter {i}: sms ability wiped");
            assert!(reg.untrusted.lock().await.contains(serial), "iter {i}: untrusted phone promoted");
            assert!(
                !reg.try_dispatch_on(&format!("task-reconn-{i}"), "+12025550196", serial, None, true).await.unwrap(),
                "iter {i}: untrusted phone was dialed"
            );
            reg.unregister_client(serial).await;
        }
    }

    /// A send reads the connection and its trust under one lock: an unproved
    /// phone that reconnects while the send waits is never sent to.
    #[tokio::test]
    async fn a_send_never_reaches_an_unproved_reconnect() {
        let reg = ControlRegistry::default();
        let serial = "pixel-send-toctou";
        let (proved, mut proved_phone) = test_socket::phone_socket().await;
        reg.register_phone(serial.into(), proved, true).await;
        assert!(reg.send_control_json_to(serial, &serde_json::json!({"type": "probe"})).await);
        assert_eq!(
            test_socket::next_json(&mut proved_phone, Duration::from_secs(2)).await.map(|v| v["type"].clone()),
            Some(Value::from("probe"))
        );

        let (unproved, mut unproved_phone) = test_socket::phone_socket().await;
        let mut clients = reg.clients.lock().await;
        let reg2 = reg.clone();
        let send = tokio::spawn(async move {
            reg2.send_control_json_to(serial, &serde_json::json!({"type": "probe"})).await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        // What `register_phone(.., false)` does while it holds `clients`.
        reg.untrusted.lock().await.insert(serial.to_string());
        clients.insert(serial.to_string(), unproved);
        drop(clients);
        assert!(!send.await.unwrap(), "sent to a phone that did not prove itself");
        assert!(test_socket::next_json(&mut unproved_phone, Duration::from_millis(200)).await.is_none());
        reg.unregister_client(serial).await;
    }

    use crate::phone_calendar::fake_phone::*;
    use crate::phone_calendar::EventState;

    const SEC: Duration = Duration::from_secs(1);

    #[tokio::test]
    async fn phone_calendar_every_request_gets_its_answer() {
        let reg = ControlRegistry::default();
        let _phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), |req| {
            Some(match req["op"].as_str()? {
                "busy" => busy_reply(),
                "book" | "move" => written(),
                "cancel" => json!({"ok": true}),
                _ => json!({"ok": true, "items": [{"tag": "tag-1", "event_id": "dev:41", "state": "moved",
                    "start": "2030-01-08T12:00", "end": "2030-01-08T13:00"}]}),
            })
        })
        .await;
        let busy = reg.busy("pixel-1", day(), None).await.unwrap();
        assert_eq!(busy.busy, vec![sp("2030-01-08T13:00", "2030-01-08T14:00")]);
        assert_eq!(reg.book("pixel-1", &book()).await.unwrap().event_id, "dev:41");
        let moved = MoveRequest {
            tag: "tag-1".into(),
            event_id: "dev:41".into(),
            old: event().span,
            new: sp("2030-01-08T12:00", "2030-01-08T13:00"),
            buffer: 0,
            force: false,
            zone: String::new(),
            new_zone: String::new(),
        };
        assert!(reg.move_event("pixel-1", &moved).await.is_ok());
        assert_eq!(reg.cancel("pixel-1", &event()).await, Ok(()));
        let status = reg.status("pixel-1", &[event()]).await.unwrap();
        assert_eq!(status[0].state, EventState::Moved(moved.new));
        // An answer for another event is not an answer.
        let other = EventRef { event_id: "dev:42".into(), ..event() };
        assert_eq!(reg.status("pixel-1", &[other]).await, Err(CalendarError::ProviderError));
    }

    #[tokio::test]
    async fn phone_calendar_errors_bad_answers_and_a_wrong_clock() {
        let reg = ControlRegistry::default();
        let mut n = 0;
        let _phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), move |_| {
            n += 1;
            Some(match n {
                1 => json!({"ok": false, "error": "no_calendar"}),
                2 => json!({"ok": true}),
                _ => json!({"ok": true, "busy": [], "now": "2001-01-01T00:00", "zone": "Etc/UTC"}),
            })
        })
        .await;
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::NoCalendar));
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::ProviderError));
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::ProviderError));
    }

    #[tokio::test]
    async fn phone_calendar_a_write_that_answers_after_the_wait_is_kept_once() {
        let reg = ControlRegistry::default();
        let mut phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), |_| None).await;
        assert_eq!(reg.book("pixel-1", &book()).await, Err(CalendarError::Timeout));
        let req = phone.next_request(SEC).await.unwrap();
        assert!(!phone.reply(&req, written()).await);
        // The phone resends it after reconnecting.
        assert!(!phone.reply(&req, written()).await);
        let late = reg.next_late_calendar_write().await;
        assert_eq!(
            late,
            LateWrite {
                serial: "pixel-1".into(),
                op: Op::Book,
                tag: "tag-1".into(),
                event_id: Some("dev:41".into()),
                span: book().span,
                result: Ok(()),
            }
        );
        assert!(tokio::time::timeout(Duration::from_millis(50), reg.next_late_calendar_write()).await.is_err());
    }

    #[tokio::test]
    async fn phone_calendar_a_read_that_times_out_leaves_nothing() {
        let reg = ControlRegistry::default();
        let mut phone = FakePhone::connect(&reg, "pixel-1", Some("r"), |_| None).await;
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::Timeout));
        let req = phone.next_request(SEC).await.unwrap();
        assert!(!phone.reply(&req, busy_reply()).await);
        assert!(tokio::time::timeout(Duration::from_millis(50), reg.next_late_calendar_write()).await.is_err());
    }

    #[tokio::test]
    async fn phone_calendar_only_the_asked_phone_answers_and_a_repeat_counts_once() {
        let reg = ControlRegistry::default();
        let mut phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), |_| None).await;
        let port = reg.clone();
        let call = tokio::spawn(async move { port.cancel("pixel-1", &event()).await });
        let req = phone.next_request(SEC).await.unwrap();
        let forged = json!({"type": "calendar_result", "id": req["id"], "ok": false, "error": "gone"});
        assert!(!reg.handle_calendar_result("pixel-2", &forged).await);
        assert!(phone.reply(&req, json!({"ok": true})).await);
        assert_eq!(call.await.unwrap(), Ok(()));
        assert!(!phone.reply(&req, json!({"ok": true})).await);
        assert!(!reg.handle_calendar_result("pixel-2", &forged).await);
        assert!(tokio::time::timeout(Duration::from_millis(50), reg.next_late_calendar_write()).await.is_err());
    }

    #[tokio::test]
    async fn phone_calendar_a_dropped_connection_ends_the_wait_and_the_replay_is_kept() {
        let reg = ControlRegistry::default();
        let mut phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), |_| None).await;
        let port = reg.clone();
        let call = tokio::spawn(async move { port.book("pixel-1", &book()).await });
        let req = phone.next_request(SEC).await.unwrap();
        reg.unregister_client_sink("pixel-1", &phone.sink).await;
        assert_eq!(call.await.unwrap(), Err(CalendarError::Offline));
        assert_eq!(reg.calendar_capability("pixel-1").await, None);
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::Offline));
        let _again = FakePhone::connect(&reg, "pixel-1", Some("rw"), |_| None).await;
        assert!(!phone.reply(&req, json!({"ok": false, "error": "taken"})).await);
        assert_eq!(reg.next_late_calendar_write().await.result, Err(CalendarError::Taken));
    }

    #[tokio::test]
    async fn phone_calendar_an_answer_after_the_caller_gave_up_is_kept() {
        let reg = ControlRegistry::default();
        let mut phone = FakePhone::connect(&reg, "pixel-1", Some("rw"), |_| None).await;
        let port = reg.clone();
        let call = tokio::spawn(async move { port.book("pixel-1", &book()).await });
        let req = phone.next_request(SEC).await.unwrap();
        call.abort();
        assert!(call.await.unwrap_err().is_cancelled());
        assert!(!phone.reply(&req, written()).await);
        assert_eq!(reg.next_late_calendar_write().await.result, Ok(()));
    }

    #[tokio::test]
    async fn phone_calendar_unchecked_and_older_phones_are_sent_nothing() {
        let reg = ControlRegistry::default();
        let mut old = FakePhone::connect(&reg, "pixel-1", None, |_| None).await;
        assert_eq!(reg.busy("pixel-1", day(), None).await, Err(CalendarError::Unsupported));
        assert_eq!(reg.book("pixel-1", &book()).await, Err(CalendarError::Unsupported));
        assert!(old.next_request(Duration::from_millis(100)).await.is_none());

        let mut unchecked = FakePhone::connect(&reg, "pixel-2", Some("rw"), |_| None).await;
        reg.register_phone("pixel-2".into(), unchecked.sink.clone(), false).await;
        assert_eq!(reg.calendar_capability("pixel-2").await, None);
        assert_eq!(reg.book("pixel-2", &book()).await, Err(CalendarError::Unsupported));
        assert!(unchecked.next_request(Duration::from_millis(100)).await.is_none());
    }

    #[tokio::test]
    async fn phone_calendar_the_capability_follows_hello_and_status() {
        let reg = ControlRegistry::default();
        let _phone = FakePhone::connect(&reg, "pixel-10341", Some("rw"), |_| None).await;
        assert_eq!(reg.calendar_capability("pixel-10341").await, Some(Capability::ReadWrite));
        // The work-profile copy goes by its main app's connection.
        assert_eq!(reg.calendar_capability("pixel-1010341").await, Some(Capability::ReadWrite));
        for (status, want) in [
            (json!({"calendar": "r"}), Some(Capability::ReadOnly)),
            (json!({"calendar": "none"}), Some(Capability::NoAccess)),
            (json!({"calendar": "yes"}), None),
            (json!({}), None),
        ] {
            reg.set_calendar("pixel-10341", Capability::from_msg(&status)).await;
            assert_eq!(reg.calendar_capability("pixel-10341").await, want);
        }
    }
}
