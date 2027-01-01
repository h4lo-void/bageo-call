// Copyright (C) 2026 h4lo-void (https://github.com/h4lo-void)
// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>
// See LICENSE, LICENSING.md (AGPL-3.0 Section 7 additional terms), and COMMERCIAL_LICENSE.md.

//! Bageo agent.
//!
//! Phones connect by WebSocket (`/` or `/ws`): JSON text frames and raw s16le
//! mono PCM in both directions (the messages are listed in `android/README.md`).
//! Each phone keeps one idle control connection and opens one media connection
//! per answered call.
//!
//! For a call the agent runs a Gemini Live session ([`gemini_live`]), records
//! it ([`calls`]), writes the summary and the calendar suggestion
//! ([`summary`], [`calendar`]) and sends the notifications ([`notify`]). The
//! web console and its API are in [`calls_http`], the settings in
//! [`settings_store`], languages in [`locale`] and [`prompts`], and the USB
//! link to the phones in [`usb_bridge`].
//!
//! Default: the AI answers directly (`AGENT_MODE=ivr` with persona mode on).
//! This file also still carries the older menu-based flows — recorded
//! greeting, DTMF, hold music, voicemail, a TRTC bridge and an
//! STT → LLM → TTS pipeline (`AGENT_MODE=llm`); see `docs/en/ARCHITECTURE.md`.

// The older menu-based call flows are still compiled in (docs/en/ARCHITECTURE.md,
// "Older code paths"); much of what only they use is unreachable by default.
#![allow(dead_code)]

mod android_jni;
mod dialogue_clip;
mod adpcm;
mod agreed;
mod ambience;
mod ambience_check;
mod ambience_user;
mod appointments;
mod audio_fit;
mod backup;
mod backup_crypt;
mod booking;
mod calendar;
mod call_snap;
mod callback;
mod caller_tail;
mod calls;
mod calls_http;
mod closing;
mod closures;
mod config;
mod console_i18n;
mod console_session;
mod contacts;
mod control;
mod core_pack;
mod country_profile;
mod debug_probe;
mod dialect;
pub mod embedded;
mod summary;
mod summary_retry;
mod model_plan;
mod dtmf;
mod end_call;
mod ended_by;
mod errand_plan;
mod errands;
mod tz_rules;
mod extract;
mod faq;
#[path = "faq_http.rs"]
mod book_http;
mod flac;
mod fulfill;
mod gemini_live;
mod gmail;
mod heard;
mod hold_music;
mod lan;
mod lang_lock;
mod live_feed;
mod live_text;
mod locale;
mod log_text;
mod mcp;
mod mdns;
mod notify;
mod openclaw;
mod own_events;
mod owner_note;
mod pack_docs;
mod pack_update;
mod packs_store;
mod locales_store;
mod pair_v2;
mod phone_calendar;
mod phone_link;
mod emergency_pause;
mod phone_region;
mod phone_wake;
mod reminders;
mod phone_wifi;
mod place_habits;
mod secret_seal;
mod wifi_tls;
mod preflight;
mod private_file;
mod prompt_book;
mod prompts;
mod recent_notices;
mod reply_latency;
mod said_at;
mod said_number;
mod services;
mod settings_store;
mod shop_claims;
mod sms_hook;
mod sms_relay;
mod sms_store;
mod spoken_clock;
mod scam_db;
mod scenario;
mod stall_review;
mod stall_script;
mod stt_echo;
mod tasks;
mod tg_inbound;
mod trtc;
mod trtc_api;
mod trtc_bridge;
mod urgent_call;
mod urgency;
mod update_pack;
mod update_program;
mod update_swap;
mod update_trust;
mod updates;
mod uplink_health;
mod usb_bridge;
mod used_links;
mod vad;
mod voice_preview;
mod extras;
mod voice_lines;
mod region_voices;
mod zh_convert;
mod zh_tw;
mod call_flow;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Timelike;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify, RwLock};
use tower_http::trace::TraceLayer;
use tracing::{error, info, warn};

use callback::{ControlRegistry, WsSink};
use calls::{ActiveCall, CallRecord, CallStore};
use calls_http::{router as calls_router, CallsState};
use config::{AgentMode, LlmProvider, Settings};
use debug_probe::agent_dbg;
use dtmf::DtmfDecoder;
use extract::{process_voicemail_file, SpokenContact};
use hold_music::{
    load_fail_wav_pcm, load_hold_music_pcm, load_ivr_segments, parse_wav_list,
    trim_leading_silence_s16le, IvrSegment,
};
use notify::{
    call_detail_line, listen_recording_line, notify_ai_request, notify_configured,
    notify_incoming_call, notify_outgoing_call, notify_primary_backend, notify_rejected_call, notify_voicemail,
};
use services::{chat, ensure_ollama_model, synthesize_piper, transcribe_pcm16, ChatMessage};
use settings_store::{RuntimeSettings, SettingsStore};
use tasks::{draft_from_voicemail, ReplyMethod, TaskIntent, TaskPatch, TaskStore};
use tg_inbound::send_task_card;
use vad::{EnergyVad, RemoteVoiceGate};
use call_flow::urgent::{
    finish_urgent_session_end, run_local_urgent_prompt, run_urgent_call, send_urgent_call_alert, UrgentCallCoord,
    UrgentEndAction, URGENT_END_MERGE_GRACE,
};
use call_flow::start::{
    enter_gemini_or_voicemail, session_system, start_ivr_prompt, start_reject_list_announce,
    start_unknown_caller_reject,
};
#[cfg(test)]
use call_flow::start::{SystemKind, SystemPick};
use call_flow::run_end::{run_gemini_session_to_end, send_hangup_with_retries, spawn_gemini_fresh_retry};
use call_flow::ivr::{claim_live_ai, start_ai_segment, start_ivr_stub_hangup, start_voicemail_intro};

type ActiveCallSlot = Arc<Mutex<Option<ActiveCall>>>;
type GeminiAudioOpenedAt = Arc<std::sync::Mutex<Option<tokio::time::Instant>>>;

/// Identifies the logical media call currently owning this WebSocket.
/// A new hello, reset, call_end, or disconnect invalidates every older clone.
#[derive(Clone)]
struct MediaCallGuard {
    generation: Arc<AtomicU64>,
    lease: Arc<RwLock<()>>,
    epoch: u64,
}

impl MediaCallGuard {
    fn inactive() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            lease: Arc::new(RwLock::new(())),
            epoch: 0,
        }
    }

    async fn next(&self) -> Self {
        let _write = self.lease.write().await;
        let epoch = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        Self {
            generation: self.generation.clone(),
            lease: self.lease.clone(),
            epoch,
        }
    }

    async fn invalidate(&self) {
        let _write = self.lease.write().await;
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn is_current(&self) -> bool {
        self.epoch != 0 && self.generation.load(Ordering::SeqCst) == self.epoch
    }

    async fn lease_current(&self) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        let lease = self.lease.clone().read_owned().await;
        if self.is_current() {
            Some(lease)
        } else {
            None
        }
    }
}

/// IVR session phases (`AGENT_MODE=ivr|transfer|ivr_transfer`).
/// Product: period greeting → auto Gemini AI; fail → voicemail. Optional DTMF 2 = VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IvrPhase {
    /// Period auto-transfer greeting (local inject or agent-side WAV).
    PlayPrompt,
    /// Brief post-greeting gate before auto-AI arm (not a keypad menu).
    WaitDtmf,
    /// Voicemail intro + beep playing after DTMF 2 (recording starts after beep).
    VoicemailIntro,
    /// Recording the caller's message (ends on trailing silence / `#` / max length / hangup).
    VoicemailRecord,
    /// Spoken contact read-back prompt; waiting for `1` confirm / `2` reject.
    VoicemailContactReadback,
    /// Callback-confirm prompt after recording; waiting for `1` / end key / timeout.
    VoicemailConfirm,
    /// Legacy local AI (OpenRouter); product AI talk uses TrtcAi instead.
    LiveAi,
    /// Goodbye / fail WAV then WS `hangup`.
    Goodbye,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeadlineKind {
    /// No DTMF after the spoken-contact read-back prompt.
    VmContactReadback,
    /// No DTMF after the voicemail callback-confirm prompt.
    VmConfirm,
}

#[derive(Clone)]
struct AppState {
    settings: Settings,
    /// Runtime-editable settings (web console); env stays the default source.
    settings_store: Arc<SettingsStore>,
    http: reqwest::Client,
    /// Pre-decoded hold music (16 kHz s16le mono), if available.
    hold_pcm: Option<Arc<Vec<u8>>>,
    /// IVR menu WAV segments in play order (01→02→03→04), each 16 kHz s16le mono.
    ivr_prompt_segments: Arc<Vec<IvrSegment>>,
    /// Fail / leave-message WAV PCM after hold or DTMF 2.
    ivr_fail_pcm: Option<Arc<Vec<u8>>>,
    /// Goodbye WAV after max menu plays / DTMF 0|#.
    ivr_goodbye_pcm: Option<Arc<Vec<u8>>>,
    /// Reject unknown/private/hidden caller (no greet / no Gemini).
    ivr_reject_unknown_pcm: Option<Arc<Vec<u8>>>,
    /// Optional DTMF1 wait / AI hello / nudge clone WAVs.
    ivr_dtmf1_wait_pcm: Option<Arc<Vec<u8>>>,
    ivr_ai_hello_pcm: Option<Arc<Vec<u8>>>,
    ivr_ai_nudge_pcm: Option<Arc<Vec<u8>>>,
    /// Voicemail intro WAV (after DTMF 2, before the beep), if present.
    ivr_vm_intro_pcm: Option<Arc<Vec<u8>>>,
    /// Voicemail callback-confirm WAV (after the message is recorded), if present.
    ivr_vm_confirm_pcm: Option<Arc<Vec<u8>>>,
    /// Pre-decoded period full greets (`ivr_menu_full_*.wav`) for zero disk I/O at answer.
    ivr_menu_full_pcm: Arc<Vec<(String, Arc<Vec<u8>>)>>,
    /// Synthesized beep tone that cues the caller to start speaking.
    vm_beep_pcm: Arc<Vec<u8>>,
    /// Binary marker so health/logs prove post-latency-fix agent is live.
    latency_build: &'static str,
    calls: Arc<CallStore>,
    /// Assistant tasks (voicemail → extract → fulfill).
    task_store: Arc<TaskStore>,
    /// Idle control WS clients (`mode=CONTROL_IDLE`) for outbound callbacks.
    control: Arc<ControlRegistry>,
    /// What each phone reported on its control connection (AI / normal phone mode,
    /// app version) and the web console's mode switch.
    phones: Arc<calls_http::PhoneDevices>,
    /// Rolling TRTC AI talk metrics (caller finished → AI audio back).
    trtc_talk: Arc<TrtcTalkMetrics>,
    /// Process-wide short-window dedup for incoming-call notifications. A bridge
    /// reconnect can create a new WS and replay `hello` for the same call.
    incoming_notify_dedup: Arc<IncomingNotifyDedup>,
    /// Process-wide live/parked media calls so a reconnect hello on a new WS
    /// reuses the same `call_id` instead of `CallStore::start()` (ghost rows).
    call_reattach: Arc<CallReattachRegistry>,
    /// Exclusive greet/reject per physical device (twins `pixel-1NNNN` + `pixel-101NNNN`).
    media_play: Arc<MediaPlayGate>,
    /// Gemini sessions started while a phone rings, waiting for its media hello.
    ring_prewarm: Arc<RingPrewarmRegistry>,
    /// Ringing calls from blocked numbers, waiting for their media hello to hang up.
    reject_pending: Arc<RejectPending>,
    /// Voice preview lines and the blocked-number announcement, cached on disk.
    previews: Arc<voice_preview::VoicePreviews>,
    /// Background sound beds (`ambience_<kind>.wav` in the assets dir).
    ambience: Arc<ambience::AmbienceLibrary>,
    /// Calls the owner has the AI make ([`errands`]).
    errands: Arc<errands::ErrandStore>,
    /// Stored SMS messages (forwarded from phones and replies sent from console).
    sms: Arc<sms_store::SmsStore>,
}

const INCOMING_NOTIFY_DEDUP_WINDOW: Duration = Duration::from_secs(30);
/// Park a dropped media call this long so a reconnect hello can attach.
const CALL_REATTACH_WINDOW: Duration = Duration::from_secs(20);
/// Empty media-hello CID is not proof of hidden (Android often late). Bound wait
/// for ringing/hello caller_id; then reject-only if still empty.
const EMPTY_CID_WAIT: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct IncomingNotifyDedup {
    entries: Mutex<HashMap<String, tokio::time::Instant>>,
}

impl IncomingNotifyDedup {
    async fn claim(&self, serial: &str, caller: &str) -> bool {
        let key = format!("{}\u{1}{}", serial.trim(), caller.trim());
        let now = tokio::time::Instant::now();
        let mut entries = self.entries.lock().await;
        entries.retain(|_, seen| now.duration_since(*seen) < INCOMING_NOTIFY_DEDUP_WINDOW);
        if entries.contains_key(&key) {
            return false;
        }
        entries.insert(key, now);
        true
    }

    async fn release(&self, serial: &str, caller: &str) {
        let key = format!("{}\u{1}{}", serial.trim(), caller.trim());
        self.entries.lock().await.remove(&key);
    }
}

/// An unanswered ring prewarm is dropped this long after the planned pickup.
const RING_PREWARM_GRACE: Duration = Duration::from_secs(12);

/// Ring once before answering, with the AI ready: the phone reports `incoming` on CONTROL_IDLE while it
/// rings; the call's Gemini session starts then (connect, setup, 「喂？」 generated
/// and held) and the same phone's media hello takes it over after pickup.
#[derive(Default)]
struct RingPrewarmRegistry {
    next_id: AtomicU64,
    entries: std::sync::Mutex<HashMap<String, RingPrewarm>>,
}

/// One ringing call's Gemini session (warmhold until UnmuteAfterGreet).
struct RingPrewarm {
    id: u64,
    caller_id: String,
    sample_rate: u32,
    started: tokio::time::Instant,
    core: GeminiSessionCore,
    up_tx: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    cancel: Arc<AtomicBool>,
    transcript: Arc<std::sync::Mutex<String>>,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: GeminiAudioOpenedAt,
    setup_ready: Arc<AtomicBool>,
    connect_failed: Arc<AtomicBool>,
    cfg: GeminiRetryCfg,
    /// What the session was set up for from the number and SIM seen while it rang.
    plan: CallerPlan,
    persona: bool,
    goodbye_hangup_delay_ms: u64,
    /// The data the call reads, taken when it started ringing ([call_snap]).
    snap: Arc<call_snap::CallSnap>,
}

impl RingPrewarmRegistry {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, RingPrewarm>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Store `entry` as this phone's ringing call (a previous one is stopped).
    fn insert(&self, serial: &str, mut entry: RingPrewarm) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        entry.id = id;
        if let Some(old) = self.entries().insert(serial.to_string(), entry) {
            old.cancel.store(true, Ordering::Relaxed);
            info!("Ring prewarm replaced serial={serial} old_id={}", old.id);
        }
        id
    }

    /// Stop and forget the phone's entry (only if it is still `id`, when given).
    fn cancel(&self, serial: &str, id: Option<u64>, why: &str) {
        let mut entries = self.entries();
        if !entries
            .get(serial)
            .is_some_and(|e| id.map_or(true, |id| e.id == id))
        {
            return;
        }
        if let Some(e) = entries.remove(serial) {
            e.cancel.store(true, Ordering::Relaxed);
            info!(
                "Ring prewarm dropped serial={serial} id={} why={why} age_ms={}",
                e.id,
                e.started.elapsed().as_millis()
            );
        }
    }

    /// Media hello after pickup: the ringing call's session, if still usable.
    /// `plan`: what the call needs, decided now with the number and SIM the hello
    /// reported — a session set up for something else (the number sent while ringing
    /// can be empty or the previous call's, the SIM guessed) is not handed over, so
    /// the pickup starts a fresh one.
    fn take(
        &self,
        serial: &str,
        caller_id: &str,
        sample_rate: u32,
        plan: &CallerPlan,
    ) -> Option<RingPrewarm> {
        let mut e = self.entries().remove(serial)?;
        let why = if e.cancel.load(Ordering::Relaxed) {
            "cancelled"
        } else if e.core.session.is_finished() {
            "session already ended"
        } else if e.sample_rate != sample_rate {
            "sample rate differs"
        } else if e.plan.lang != plan.lang {
            info!(
                "Ring prewarm languages serial={serial} id={} rang={:?} pickup={:?}",
                e.id, e.plan.lang, plan.lang
            );
            "languages differ at pickup"
        } else if e.plan.intl_hold != plan.intl_hold && has_digits(&e.caller_id) && has_digits(caller_id) {
            // (With no number on one side, the session reads the other one at
            // pickup: a hidden number waits for the carrier's warning, a local
            // one does not.)
            "international-call prompt differs at pickup"
        } else if e.plan.appointments != plan.appointments {
            "appointments differ at pickup"
        } else if e.plan.calendar != plan.calendar {
            // Its functions and prompt are those of the other way.
            "the phone's calendar differs at pickup"
        } else if e.plan.changes != plan.changes {
            "changing earlier appointments differs at pickup"
        } else if plan.appointments && e.caller_id.trim() != caller_id.trim() {
            // The session's appointments are bound to the number it rang with.
            "appointments bound to the ringing number"
        } else if e.plan.contact != plan.contact {
            // The prompt names the contact of the number it rang with (or none).
            "caller's contact differs at pickup"
        } else {
            // The number sent while ringing can be stale (call-log fallback before
            // Telecom publishes the CID): everything it decided is the same for the
            // hello's number, which the session takes over at adoption.
            if !same_ringing_caller(&e.caller_id, caller_id) {
                info!(
                    "Ring prewarm caller differs serial={serial} id={} rang_caller={} hello_caller={} — still the ringing call, adopt",
                    e.id,
                    urgent_call::masked(&e.caller_id),
                    urgent_call::masked(caller_id)
                );
            }
            return Some(e);
        };
        // It failed while the phone rang: nothing else saw why. The kind goes with
        // the call, and the session opened now may go on another model.
        if why == "session already ended" {
            if let Some(Ok(ended)) = futures_util::FutureExt::now_or_never(&mut e.core.session) {
                note_ended_ring_prewarm(serial, &e.cfg.model, &ended);
            }
        }
        e.cancel.store(true, Ordering::Relaxed);
        warn!(
            "Ring prewarm not used serial={serial} id={} why={why} rang_caller={} hello_caller={} age_ms={}",
            e.id,
            urgent_call::masked(&e.caller_id),
            urgent_call::masked(caller_id),
            e.started.elapsed().as_millis()
        );
        None
    }

    fn pending(&self) -> usize {
        self.entries().len()
    }

    /// While the phone rings: how this phone's session `id` is doing. One that
    /// already ended is dropped (as at pickup), and when it failed its kind is
    /// kept for the call ([`note_ended_ring_prewarm`]).
    fn watch(&self, serial: &str, id: u64) -> PrewarmWatch {
        let mut entries = self.entries();
        match entries.get(serial) {
            Some(e) if e.id == id && !e.cancel.load(Ordering::Relaxed) => {
                if !e.core.session.is_finished() {
                    return PrewarmWatch::Running;
                }
            }
            _ => return PrewarmWatch::Over,
        }
        let Some(mut e) = entries.remove(serial) else {
            return PrewarmWatch::Over;
        };
        drop(entries);
        e.cancel.store(true, Ordering::Relaxed);
        match futures_util::FutureExt::now_or_never(&mut e.core.session) {
            Some(Ok(ended)) => {
                note_ended_ring_prewarm(serial, &e.cfg.model, &ended);
                if ended.is_err() {
                    info!("Ring prewarm failed while ringing serial={serial} id={id}");
                    PrewarmWatch::Failed
                } else {
                    PrewarmWatch::Over
                }
            }
            _ => PrewarmWatch::Over,
        }
    }
}

/// [`RingPrewarmRegistry::watch`]: the session still runs, failed, or is no
/// longer this ring's (picked up, cancelled, replaced, or ended without an error).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrewarmWatch {
    Running,
    Failed,
    Over,
}

/// Pickup: the ringing call's prewarmed session (persona mode only — the prewarm
/// starts the persona opening).
fn take_ring_prewarm(
    state: &AppState,
    rt: &RuntimeSettings,
    serial: &str,
    caller_id: &str,
    sample_rate: u32,
    calendar: Option<phone_calendar::Capability>,
) -> Option<RingPrewarm> {
    if !rt.persona_flow_active() {
        state.ring_prewarm.cancel(serial, None, "persona mode off at pickup");
        return None;
    }
    // The number and SIM are known now (media hello); the ring may have had to guess.
    let mut plan = caller_plan(rt, caller_id, call_sim_country(serial).as_deref());
    plan.calendar = appointments::calendar_accept(rt, calendar);
    plan.changes = caller_may_change(state, rt, calendar, caller_id, serial);
    state.ring_prewarm.take(serial, caller_id, sample_rate, &plan)
}

/// What a call's Live session is set up for from the caller's number and the SIM
/// it came in on. A ring prewarm decides it with what the phone said while it
/// rang; the pickup decides again with the media hello's.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CallerPlan {
    /// Opening language and the caller's speech-to-text hints.
    lang: gemini_live::CallLangPlan,
    /// The opening waits for the carrier's international-call warning.
    intl_hold: bool,
    /// Appointments are on for this caller (the session is bound to the number).
    appointments: bool,
    /// What the call does with the phone's calendar
    /// ([`appointments::calendar_accept`]); [`caller_plan`] leaves it to who
    /// knows the phone.
    calendar: Option<appointments::Accept>,
    /// The caller may change appointments made before the call
    /// ([`caller_may_change`]), left as `calendar` is.
    changes: bool,
    /// The contact that has the caller's very number (its id,
    /// [`contacts::lookup_exact`], as [`contacts::with_caller`] reads it): the
    /// prompt names them.
    contact: Option<String>,
}

/// [`CallerPlan`] for `caller_id` on the SIM of country `sim` (None = unknown),
/// as a persona call's session decides each part.
fn caller_plan(rt: &RuntimeSettings, caller_id: &str, sim: Option<&str>) -> CallerPlan {
    CallerPlan {
        lang: call_lang_plan(rt, caller_id, sim),
        intl_hold: gemini_live::expects_carrier_intl_prompt(
            rt.lang() == locale::Lang::ZhTw,
            caller_id,
            sim,
        ),
        appointments: appointments::Mode::parse(&rt.appointment_mode) != appointments::Mode::Off,
        calendar: None,
        changes: false,
        contact: contacts::lookup_exact(caller_id, sim).map(|c| c.id),
    }
}

/// Whether an ordinary call from `caller_id` may change appointments made
/// before it ([`appointments::caller_may_change`]): not one that is stalled from
/// the start.
fn caller_may_change(state: &AppState, rt: &RuntimeSettings, calendar: Option<phone_calendar::Capability>, caller_id: &str, serial: &str) -> bool {
    let sim = call_sim_country(serial).or_else(|| phone_region::last_sim(&canonical_device_serial(serial)));
    appointments::caller_may_change(rt, calendar, caller_id, sim.as_deref(), &state.task_store.desk())
        && contacts::is_force_stall(caller_id, sim.as_deref()).is_none()
}

/// The number has at least one digit (a hidden number is empty or a word).
fn has_digits(number: &str) -> bool {
    number.chars().any(|c| c.is_ascii_digit())
}

/// Ring and hello report the same call (CID may still be empty on one side, or
/// carry +886 on one and 0 on the other).
fn same_ringing_caller(rang: &str, hello: &str) -> bool {
    let digits = |s: &str| -> String { s.chars().filter(char::is_ascii_digit).collect() };
    let (a, b) = (digits(rang), digits(hello));
    if a.is_empty() || b.is_empty() {
        return true;
    }
    if a.len() >= 8 && b.len() >= 8 {
        return a[a.len() - 8..] == b[b.len() - 8..];
    }
    a == b
}

#[derive(Default)]
struct CallReattachRegistry {
    entries: Mutex<HashMap<String, ReattachEntry>>,
}

struct ReattachEntry {
    parked: Option<ActiveCall>,
    live_slot: Option<ActiveCallSlot>,
    call_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnsureCall {
    Existing,
    Reattached,
    Started,
    Skipped,
}

impl CallReattachRegistry {
    fn key(serial: &str, caller: &str) -> String {
        format!("{}\u{1}{}", serial.trim(), caller.trim())
    }

    async fn steal(&self, serial: &str, caller: &str) -> Option<ActiveCall> {
        let key = Self::key(serial, caller);
        let live_slot = {
            let mut entries = self.entries.lock().await;
            let entry = entries.get_mut(&key)?;
            if let Some(call) = entry.parked.take() {
                return Some(call);
            }
            entry.live_slot.clone()
        };
        if let Some(slot) = live_slot {
            if let Some(call) = slot.lock().await.take() {
                return Some(call);
            }
        }
        let mut entries = self.entries.lock().await;
        entries.get_mut(&key).and_then(|e| e.parked.take())
    }

    async fn mark_live(&self, serial: &str, caller: &str, call_id: &str, slot: ActiveCallSlot) {
        let key = Self::key(serial, caller);
        let mut entries = self.entries.lock().await;
        entries.insert(
            key,
            ReattachEntry {
                parked: None,
                live_slot: Some(slot),
                call_id: call_id.to_string(),
            },
        );
    }

    /// The number of a call is known only now. The call before it that was still kept
    /// under that number, if any: nobody comes back to that one any more.
    async fn rekey(&self, serial: &str, old_caller: &str, new_caller: &str) -> Option<ActiveCall> {
        let new_caller = new_caller.trim();
        let old_caller = old_caller.trim();
        if new_caller.is_empty() || old_caller == new_caller {
            return None;
        }
        let old_key = Self::key(serial, old_caller);
        let new_key = Self::key(serial, new_caller);
        let before = {
            let mut entries = self.entries.lock().await;
            let entry = entries.remove(&old_key)?;
            entries.insert(new_key, entry)?
        };
        if before.parked.is_some() {
            return before.parked;
        }
        // Its connection is not known to be gone yet, or is the one of the new call.
        before.live_slot?.lock().await.take_if(|c| c.id == before.call_id)
    }

    async fn park(&self, serial: &str, caller: &str, call: ActiveCall) {
        let key = Self::key(serial, caller);
        let call_id = call.id.clone();
        let mut entries = self.entries.lock().await;
        entries.insert(
            key,
            ReattachEntry {
                parked: Some(call),
                live_slot: None,
                call_id,
            },
        );
    }

    async fn take_parked_by_id(&self, call_id: &str) -> Option<ActiveCall> {
        let mut entries = self.entries.lock().await;
        let key = entries
            .iter()
            .find(|(_, e)| e.call_id == call_id && e.parked.is_some())
            .map(|(k, _)| k.clone())?;
        let mut entry = entries.remove(&key)?;
        entry.parked.take()
    }

    /// Every call held, parked or on a connection: for a program that is stopping.
    async fn drain(&self) -> Vec<ActiveCall> {
        let entries: Vec<ReattachEntry> = self.entries.lock().await.drain().map(|(_, e)| e).collect();
        let mut calls = Vec::new();
        for entry in entries {
            if let Some(call) = entry.parked {
                calls.push(call);
            } else if let Some(slot) = entry.live_slot {
                calls.extend(slot.lock().await.take());
            }
        }
        calls
    }

    async fn forget(&self, serial: &str, caller: &str, call_id: &str) {
        let key = Self::key(serial, caller);
        let mut entries = self.entries.lock().await;
        if entries.get(&key).is_some_and(|e| e.call_id == call_id) {
            entries.remove(&key);
            return;
        }
        entries.retain(|_, e| e.call_id != call_id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaPlayKind {
    Greet,
    Reject,
}

struct DevicePlay {
    kind: MediaPlayKind,
    serial: String,
    cancel: Arc<AtomicBool>,
}

/// One greet or reject clip per canonical device. Twin serials from one phone
/// (`pixel-1NNNN` + isolated `pixel-101NNNN`) must not play reject on one WS
/// and period greet on the other.
#[derive(Default)]
struct MediaPlayGate {
    inner: Mutex<HashMap<String, DevicePlay>>,
}

impl MediaPlayGate {
    fn key(serial: &str) -> String {
        canonical_device_serial(serial)
    }

    async fn claim(
        &self,
        serial: &str,
        kind: MediaPlayKind,
        cancel: &Arc<AtomicBool>,
    ) -> bool {
        let key = Self::key(serial);
        let mut g = self.inner.lock().await;
        let snapshot = g.get(&key).map(|e| {
            (
                e.kind,
                e.serial.clone(),
                e.cancel.clone(),
            )
        });
        match snapshot {
            None => {
                g.insert(
                    key,
                    DevicePlay {
                        kind,
                        serial: serial.to_string(),
                        cancel: cancel.clone(),
                    },
                );
                true
            }
            Some((ekind, eserial, ecancel)) if eserial == serial => {
                if kind == MediaPlayKind::Reject {
                    ecancel.store(true, Ordering::Relaxed);
                    g.insert(
                        key,
                        DevicePlay {
                            kind: MediaPlayKind::Reject,
                            serial: serial.to_string(),
                            cancel: cancel.clone(),
                        },
                    );
                    true
                } else {
                    ekind != MediaPlayKind::Reject
                }
            }
            Some((ekind, _, _)) if ekind == MediaPlayKind::Reject => {
                kind == MediaPlayKind::Reject
            }
            Some((_, _, ecancel)) if kind == MediaPlayKind::Reject => {
                ecancel.store(true, Ordering::Relaxed);
                g.insert(
                    key,
                    DevicePlay {
                        kind: MediaPlayKind::Reject,
                        serial: serial.to_string(),
                        cancel: cancel.clone(),
                    },
                );
                true
            }
            Some(_) => false,
        }
    }

    async fn release(&self, serial: &str) {
        let key = Self::key(serial);
        let raw = serial.to_string();
        let mut g = self.inner.lock().await;
        if g.get(&key).is_some_and(|e| e.serial == raw) {
            g.remove(&key);
        }
    }
}

/// Hello CID decision. Empty waits; explicit hidden tokens reject immediately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CidRoute {
    Greet,
    Reject,
    /// On the blocked-numbers list: hang up at once, nothing played.
    RejectList,
    Wait,
    IgnoreIsolated,
}

/// `answer_unknown` = runtime setting `answer_unknown_callers`: hidden / private /
/// empty CID is answered like any caller. No CID wait then — both outcomes
/// greet, and a late CID still updates the call record on `ringing`.
/// `listed` = the caller is on the blocked-numbers list (or was when the phone rang).
fn cid_route_on_hello(serial: &str, caller: &str, answer_unknown: bool, listed: bool) -> CidRoute {
    if is_isolated_screening_serial(serial) {
        return CidRoute::IgnoreIsolated;
    }
    if listed {
        return CidRoute::RejectList;
    }
    if answer_unknown {
        return CidRoute::Greet;
    }
    if is_immediate_hidden_caller(caller) {
        return CidRoute::Reject;
    }
    if caller.trim().is_empty() {
        return CidRoute::Wait;
    }
    CidRoute::Greet
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HelloRoutePlan {
    outbound: bool,
    reject_listed: bool,
    route: CidRoute,
    allow_ring_prewarm: bool,
}

/// Decide media-hello routing while giving active outbound calls (appointments
/// callbacks, errands, to-do callbacks) priority over incoming-call blocking
/// and ring prewarm adoption.
fn plan_hello_routing(
    serial: &str,
    caller: &str,
    answer_unknown: bool,
    outbound: bool,
    is_reject_listed: impl FnOnce() -> bool,
) -> HelloRoutePlan {
    if is_isolated_screening_serial(serial) {
        return HelloRoutePlan {
            outbound,
            reject_listed: false,
            route: CidRoute::IgnoreIsolated,
            allow_ring_prewarm: false,
        };
    }
    if outbound {
        return HelloRoutePlan {
            outbound: true,
            reject_listed: false,
            route: CidRoute::Greet,
            allow_ring_prewarm: false,
        };
    }
    let reject_listed = is_reject_listed();
    let route = cid_route_on_hello(serial, caller, answer_unknown, reject_listed);
    HelloRoutePlan {
        outbound: false,
        reject_listed,
        route,
        allow_ring_prewarm: route == CidRoute::Greet,
    }
}

/// Whether this media `hello` / `ringing` matches an active outbound call
/// placed by the agent (appointment callback, errand, or to-do voicemail callback).
async fn hello_is_outbound(
    state: &AppState,
    serial: &str,
    caller_id: &str,
    parsed: &Value,
) -> bool {
    hello_is_outbound_with(state.control.as_ref(), state.errands.as_ref(), serial, caller_id, parsed).await
}

async fn hello_is_outbound_with(
    control: &callback::ControlRegistry,
    errands: &errands::ErrandStore,
    serial: &str,
    caller_id: &str,
    parsed: &Value,
) -> bool {
    let claim = appointments::hello_claim_of(parsed);
    // A hello that names direction or call_id, or this build's app with neither,
    // is one call: the script and the outbound route apply only when it says
    // this dial, and the id matches. This build without those fields is incoming.
    if claim.has_fields {
        if !claim.outbound {
            return false;
        }
        if let Some(session) = control.callback_session_for("", &claim.call_id).await {
            let same_phone = session.serial.eq_ignore_ascii_case(serial.trim())
                || canonical_device_serial(&session.serial)
                    .eq_ignore_ascii_case(&canonical_device_serial(serial));
            if same_phone
                && !matches!(
                    session.phase,
                    callback::CallbackPhase::Failed | callback::CallbackPhase::Done
                )
            {
                return true;
            }
        }
        return appointments::callback_matches_call(serial, &claim.call_id);
    }
    // An older app omits those fields. An empty number after it reported an
    // incoming call (and has not cancelled it) is that incoming call.
    if appointments::caller_has_no_digits(caller_id) && appointments::phone_incoming_open(serial) {
        return false;
    }
    let task_id = parsed
        .get("task_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let call_id = parsed
        .get("call_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !task_id.is_empty() || !call_id.is_empty() {
        if let Some(session) = control.callback_session_for(task_id, call_id).await {
            let same_phone = session.serial.eq_ignore_ascii_case(serial.trim())
                || canonical_device_serial(&session.serial)
                    .eq_ignore_ascii_case(&canonical_device_serial(serial));
            if same_phone
                && !matches!(
                    session.phase,
                    callback::CallbackPhase::Failed | callback::CallbackPhase::Done
                )
            {
                return true;
            }
        }
    }
    if appointments::outgoing_call_on(serial, caller_id).is_some() {
        return true;
    }
    if fulfill::voicemail_callback_dialing(control, serial, caller_id).await {
        return true;
    }
    if caller_id.trim().is_empty()
        && (appointments::callback_pending_on(serial) || fulfill::voicemail_callback_pending(serial))
    {
        return true;
    }
    errands.list().into_iter().any(|e| {
        e.status == "dialing"
            && e.serial.eq_ignore_ascii_case(serial.trim())
            && (caller_id.trim().is_empty()
                || contacts::same_number(
                    &e.number,
                    caller_id,
                    (!e.sim_country.is_empty()).then_some(e.sim_country.as_str()),
                ))
    })
}

fn cid_route_after_wait(caller: &str, answer_unknown: bool, listed: bool) -> CidRoute {
    if listed {
        CidRoute::RejectList
    } else if !answer_unknown && is_unknown_or_hidden_caller(caller) {
        CidRoute::Reject
    } else {
        CidRoute::Greet
    }
}

/// How long a blocked number seen while ringing still applies to the phone's next
/// media hello (pickup follows at once; the hello can come without a CID).
const REJECT_PENDING_TTL: Duration = Duration::from_secs(30);

/// A ringing call from a blocked number, waiting for the phone's media hello.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RejectRing {
    caller: String,
    /// Declined while ringing (`reject_mode` `decline`): its record and
    /// notification are done. A hello still coming means the phone app could not
    /// decline and picked up: the caller gets the announcement.
    declined: bool,
    /// The record written when it was declined.
    record_id: Option<String>,
}

/// Phones whose ringing call is from a blocked number (serial → that call, when).
#[derive(Default)]
struct RejectPending {
    inner: std::sync::Mutex<HashMap<String, (RejectRing, tokio::time::Instant)>>,
}

impl RejectPending {
    /// Picked up for the announcement (`reject_mode` `announce`).
    fn mark(&self, serial: &str, caller: &str) {
        self.mark_ring(
            serial,
            RejectRing {
                caller: caller.to_string(),
                declined: false,
                record_id: None,
            },
        );
    }

    fn mark_ring(&self, serial: &str, ring: RejectRing) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(serial.to_string(), (ring, tokio::time::Instant::now()));
    }

    /// The phone's ringing call from a blocked number, if still fresh.
    fn take(&self, serial: &str) -> Option<RejectRing> {
        let (ring, at) = self.inner.lock().unwrap_or_else(|e| e.into_inner()).remove(serial)?;
        (at.elapsed() <= REJECT_PENDING_TTL).then_some(ring)
    }

    /// The media hello's share: the phone's ringing blocked call, only when the
    /// hello is that call — its number is the same, or not known yet. A left-over
    /// entry (its `incoming_cancel` lost) never turns the next caller away.
    fn take_for_hello(&self, serial: &str, hello_caller: &str) -> Option<RejectRing> {
        let ring = self.take(serial)?;
        if hello_caller.trim().is_empty() || same_ringing_caller(&ring.caller, hello_caller) {
            Some(ring)
        } else {
            info!(
                "拒接號碼 ring left over serial={serial} rang={} hello={} — not this call",
                urgent_call::masked(&ring.caller),
                urgent_call::masked(hello_caller)
            );
            None
        }
    }
}

/// `reject_mode` `decline` applies to a phone whose app said it can refuse a
/// ringing call (`supports_reject` in its control hello). Any other phone picks
/// up whatever the plan says, so its blocked callers get the announcement — and
/// the notification says so.
async fn blocked_number_declined(rt: &RuntimeSettings, control: &ControlRegistry, serial: &str) -> bool {
    rt.reject_declines() && control.supports_reject(serial).await
}

/// Isolated / secondary-user extra uid serial (`pixel-101NNNN` vs `pixel-1NNNN`).
/// 7+ digit `pixel-101…` — not 5-digit app uids like `pixel-10103`.
fn is_isolated_screening_serial(serial: &str) -> bool {
    let Some(rest) = serial.trim().strip_prefix("pixel-") else {
        return false;
    };
    rest.len() >= 7 && rest.starts_with("101") && rest.chars().all(|c| c.is_ascii_digit())
}

/// Map isolated extra uid back to the main app uid serial for exclusive play.
fn canonical_device_serial(serial: &str) -> String {
    let s = serial.trim();
    if is_isolated_screening_serial(s) {
        if let Some(rest) = s.strip_prefix("pixel-") {
            if let Some(app) = rest.get(2..) {
                return format!("pixel-{app}");
            }
        }
    }
    s.to_string()
}

/// Process-wide stats for "how long until AI replies after caller stops speaking".
#[derive(Default)]
struct TrtcTalkMetrics {
    /// Last measured reply latency (ms). 0 = none yet.
    last_reply_latency_ms: AtomicU64,
    /// Sum of latencies for average.
    sum_reply_latency_ms: AtomicU64,
    /// Number of measured turns.
    reply_count: AtomicU32,
    /// Last serial that reported a latency (best-effort, truncated).
    last_serial: std::sync::Mutex<String>,
}

impl TrtcTalkMetrics {
    /// One measured reply (`reply_latency`, from the Gemini Live loop): feeds the
    /// latency fields of the status report. The serial is kept truncated.
    fn record_reply(&self, reply_ms: u64, serial: &str) {
        self.last_reply_latency_ms.store(reply_ms, Ordering::Relaxed);
        self.sum_reply_latency_ms.fetch_add(reply_ms, Ordering::Relaxed);
        self.reply_count.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut s) = self.last_serial.lock() {
            *s = serial.chars().take(8).collect();
        }
    }

    fn avg_ms(&self) -> u64 {
        let n = self.reply_count.load(Ordering::Relaxed);
        if n == 0 {
            return 0;
        }
        self.sum_reply_latency_ms.load(Ordering::Relaxed) / u64::from(n)
    }
}

/// Per-call turn tracker (shared between uplink WS loop and downlink pull).
#[derive(Default)]
struct TrtcTurnTracker {
    last_user_voice_ms: AtomicU64,
    user_turn_end_ms: AtomicU64,
    silence_after_voice_ms: AtomicU64,
    /// Avoid double-counting the same turn end.
    latched_end_ms: AtomicU64,
}

impl AppState {
    fn ivr_prompt_pcm_bytes(&self) -> usize {
        self.ivr_prompt_segments.iter().map(|s| s.pcm.len()).sum()
    }

    fn ivr_prompt_loaded(&self) -> bool {
        !self.ivr_prompt_segments.is_empty()
    }
}

/// CLI entrypoint for the desktop / server `agent` binary.
pub async fn cli_main() -> Result<()> {
    // rustls 0.23: required for tokio-tungstenite WSS (Gemini Live).
    let _ = rustls::crypto::ring::default_provider().install_default();
    tracing_subscriber::fmt()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                // The library's events are under `bageo_agent::…`, the binary's under `agent::…`.
                .unwrap_or_else(|_| "bageo_agent=info,agent=info".into()),
        )
        .init();
    log_text::announce();

    // `agent make-voice-samples [dir]`: record the bundled voice samples and exit.
    let args: Vec<String> = std::env::args().collect();
    // `agent apply-update …`: a copy of Bageo that puts its staged Windows
    // update in place once Bageo closed (crate::update_swap), then exits.
    if args.get(1).map(String::as_str) == Some(update_swap::APPLY_ARG) {
        std::process::exit(update_swap::apply_main(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("make-voice-samples") {
        let out = args.get(2).map(PathBuf::from).unwrap_or_else(|| config::assets_dir().join("voices"));
        return voice_preview::make_bundle(&out).await;
    }

    let (state, calls_state, remote) = bootstrap_runtime().await?;
    let settings = state.settings.clone();
    let settings_store = state.settings_store.clone();
    let control = state.control.clone();
    let addr: SocketAddr = format!("{}:{}", settings.host, settings.port).parse()?;

    // calls_router is Router<()> (own CallsState); nest_service avoids AppState mismatch.
    // Root /index land on the calls UI so LAN operators do not need to remember /calls/.
    // The phones' side: keep `adb reverse` up and the app's call service running.
    {
        let control = control.clone();
        let calls = state.calls.clone();
        usb_bridge::spawn(usb_bridge::Config::from_env(settings.port), move || {
            let control = control.clone();
            let calls = calls.clone();
            async move {
                (
                    control.connected_serials().await.len(),
                    calls.live_calls().await.len(),
                )
            }
        });
    }
    // No console password yet: nobody uses the console until one is set. The
    // first one is set from this computer with the setup code, which only this
    // computer can read (a reverse proxy here can look like this computer).
    let setup_file = config::data_dir().join(console_session::SETUP_FILE);
    if settings_store::active_ui_token(&settings.calls_ui_token).is_empty() {
        // The code goes to its file only, never to the log (a log can be read by more people).
        console_session::start_setup(Some(setup_file.clone()));
        if settings_store::in_container() {
            warn!("no console password yet: set CALLS_UI_TOKEN in .env (in a container the browser of the host counts as another device)");
        } else {
            warn!(
                "no console password yet: open http://localhost:{}/calls/ on this computer (or Bageo Status) to set one; the setup code it asks for is in {}",
                addr.port(),
                setup_file.display()
            );
        }
    } else {
        console_session::end_setup(Some(&setup_file));
    }
    // Links to an `.ics` that leave the console (notifications, Telegram) carry
    // a key made from the console token, never the token itself.
    calendar::set_link_secret(&settings_store::active_ui_token(&settings.calls_ui_token));
    if settings.host_auto {
        // AGENT_HOST not set: the console on this network (crate::lan). Other
        // devices get in once a console password is set.
        if settings_store::active_ui_token(&settings.calls_ui_token).is_empty() {
            info!("web console open on this network: other devices can use it once a console password is set");
        }
        // `http://bageo.local/`: the network name answers for the console.
        let store = settings_store.clone();
        mdns::spawn(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), settings.port, move || {
            store.snapshot().mdns_name.clone()
        });
    } else if !addr.ip().is_loopback() {
        if settings.device_token.trim().is_empty() {
            warn!("listening on {addr} without DEVICE_TOKEN: phones that are not on USB need a pairing code");
        }
        // `http://bageo.local:8787/`: answer the console's network name (setting
        // `mdns_name`, re-read while running; empty = off). Not in a container:
        // Docker's bridge network keeps the answers inside Docker.
        if settings_store::in_container() {
            info!("mDNS: not started inside a container (see docker-compose.yml)");
        } else {
            let store = settings_store.clone();
            mdns::spawn(addr.ip(), addr.port(), move || store.snapshot().mdns_name.clone());
        }
    } else if !settings_store::in_container() {
        // Listening on this computer only: the network name answers while
        // phones may connect over Wi-Fi, so `bageo.local` reaches the Wi-Fi entry.
        let store = settings_store.clone();
        mdns::spawn(addr.ip(), settings.phone_wifi_port, move || {
            let rt = store.snapshot();
            if rt.phone_wifi {
                rt.mdns_name.clone()
            } else {
                String::new()
            }
        });
    }
    spawn_phone_wifi(state.clone(), addr);

    let auto = settings.host_auto;
    let calls_at_exit = calls_state.clone();
    let at_stop = state.clone();
    // Every mode is behind the password check for other devices (lan::guard).
    let app = build_app(state, calls_state, remote, auto);
    // Automatic: every address.
    let listen = if auto {
        SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), addr.port())
    } else {
        addr
    };
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|e| anyhow::anyhow!("cannot listen on {listen}: {e} (is another copy running? AGENT_PORT picks another port)"))?;
    if auto {
        lan::set_auto(true);
        open_port_80(&app, addr.port()).await;
        let eff = settings_store.snapshot().effective(&settings);
        let on_lan = settings_store::console_url_for(&eff, false, true, lan::port_80(), true, mdns::answer_ip);
        info!("web console: http://localhost:{}/ on this computer, {on_lan} on this network (listening on {listen})", listen.port());
    } else {
        info!("web console: http://{}:{}/", if listen.ip().is_unspecified() { "localhost".to_string() } else { listen.ip().to_string() }, listen.port());
    }
    // Only now that this is the one copy running (the port is ours).
    recover_interrupted_calls(&at_stop);
    tokio::spawn(async move {
        stop_signal().await;
        info!("stopping: keeping the calls going on");
        // Kept alive until the exit: a call dropped here would take its spool with it.
        let keep = keep_calls_for_restart(&at_stop);
        tokio::pin!(keep);
        if tokio::time::timeout(STOP_WAIT, &mut keep).await.is_err() {
            warn!("stopping without all calls kept: it took too long");
        }
        std::process::exit(0);
    });
    // Bageo closing for its own update: every way in (the console, port 80,
    // the phones' Wi-Fi entry) keeps listening until the moment Bageo ends
    // (update_program::gone), so that a call that begins meanwhile reaches
    // it and calls the update off (update_program::leave). What Bageo keeps
    // is written as it changes; nothing is left to save.
    tokio::spawn(async move {
        loop {
            update_program::closed().await;
            if update_program::leave(&calls_at_exit).await {
                info!("closed for the update of Bageo itself");
                std::process::exit(0);
            }
        }
    });
    wifi_tls::serve_dual(listener, app, wifi_tls::current(), false, update_program::gone()).await?;
    // Bageo ends for its update: the program exits next (above).
    std::future::pending::<()>().await;
    Ok(())
}

/// How long stopping waits for the calls going on to be written to disk.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How often the words of a call going on are kept on disk.
const TRANSCRIPT_SAVE_EVERY: Duration = Duration::from_secs(5);
/// Waits before each try to tell the owner of an interrupted call (the network
/// may not be up yet right after the machine started).
const INTERRUPT_NOTICE_TRIES: [u64; 4] = if cfg!(test) { [0, 1, 1, 1] } else { [0, 30, 120, 600] };
/// The notice of a summary is sent this often at most, all starts together. Until then,
/// and for a day, one that no channel took is left to the next start.
const SUMMARY_NOTICE_TRIES: u32 = 8;

/// How long one try waits for the phone's app to connect (it comes back a
/// moment after the start), looking this often.
const INTERRUPT_PHONE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 20 });
const INTERRUPT_PHONE_LOOK: Duration = Duration::from_millis(200);

/// Ends when the program is asked to stop: SIGTERM or Ctrl+C; on Windows also
/// the console closing and the computer shutting down.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        let (Ok(mut c), Ok(mut brk), Ok(mut close), Ok(mut down)) =
            (windows::ctrl_c(), windows::ctrl_break(), windows::ctrl_close(), windows::ctrl_shutdown())
        else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = c.recv() => {}
            _ = brk.recv() => {}
            _ = close.recv() => {}
            _ = down.recv() => {}
        }
    }
    #[cfg(not(any(unix, windows)))]
    std::future::pending::<()>().await
}

/// The program is stopping: every call going on goes to disk, for
/// [`recover_interrupted_calls`] at the next start. What a call that has just ended
/// agreed to gets its tasks now; the next start reads the call.
async fn keep_calls_for_restart(state: &AppState) {
    let going_on = async {
        for call in state.call_reattach.drain().await {
            state.calls.keep_for_restart(call).await;
        }
    };
    let just_ended = async {
        for (call, left, words) in state.calls.after_calls().await {
            tasks_before_it_is_read(state, &call, &left, &words).await;
        }
    };
    tokio::join!(going_on, just_ended);
}

/// `call` has ended and is still to be read: what it agreed to gets its tasks now. Those
/// made, unless it has some already, gets none by what is known so far, or one got none
/// (its number has its limit, or it was not written): the reading still tells of that one.
async fn tasks_before_it_is_read(state: &AppState, call: &CallRecord, left: &calls::AfterCall, words: &str) -> Option<Vec<String>> {
    if left.read || left.tasks.is_some() || taken_for_scam(call, words).0 || ai_missed(call) {
        return None;
    }
    let made: Vec<String> = appointments::tasks_at_end(&state.task_store, call, &left.appointment).await.into_iter().map(|t| t.id).collect();
    if made.len() < left.appointment.each().len() {
        return None;
    }
    state.calls.after_call_tasks(&call.id, made.clone()).await;
    Some(made)
}

/// By what is known of `call` before it is read: stalled, judged sales / scam, or let go
/// again without being cleared. Let go and cleared, it is a call like any other.
fn taken_for_scam(call: &CallRecord, words: &str) -> (bool, ScamAtEnd) {
    let has = |ev: &str| call.events.iter().any(|e| e == ev);
    let sim = call.sim_country.clone().or_else(|| phone_region::last_sim(&canonical_device_serial(&call.serial)));
    let judged = scam_at_end(&call_snap::for_this_call(), &call.caller_id, sim.as_deref(), &call.events, call.scam.as_ref(), words);
    let stalled = has("persona_stall_spam") && !has("persona_stall_released");
    (stalled || judged.scam.is_some() || judged.uncleared.is_some(), judged)
}

/// The end of `call`, which the last run was stopped before it had seen to: read
/// and told of as any call that ended, with the tasks there are already. In the
/// background.
async fn see_to_after_call(state: AppState, mut call: CallRecord, mut left: calls::AfterCall, words: String) {
    let _wrap_up = state.calls.wrap_up();
    // The phone's app connects a moment after the start: its calendar and its
    // notices go through it.
    let on_calendar = !state.task_store.desk().is_here() && !appointments::all_events(&left.appointment).is_empty();
    let until = tokio::time::Instant::now() + INTERRUPT_PHONE_WAIT;
    while tokio::time::Instant::now() < until {
        let ready = if on_calendar { state.control.calendar_capability(&call.serial).await.is_some() } else { state.control.is_connected(&call.serial).await };
        if ready {
            break;
        }
        tokio::time::sleep(INTERRUPT_PHONE_LOOK).await;
    }
    // Deleted by the owner while the phone was waited for: like the others whose call
    // is deleted, the appointments still wanted stay, and nothing of the call does.
    let mut deleted = state.calls.get(&call.id).await.is_none();
    if deleted && !left.read {
        info!("the call of an end seen to after a restart was deleted call_id={}", call.id);
        call.appointment = appointments::as_tasked(&state.task_store, &call.id, &left.appointment, left.tasks.is_some()).await;
        left.tasks = Some(tasks_of_deleted_call(&state, &call, &words).await);
    } else if !left.read {
        info!("the end of a call is seen to after a restart call_id={}", call.id);
        call.appointment = appointments::as_tasked(&state.task_store, &call.id, &left.appointment, left.tasks.is_some()).await;
        if !words.trim().is_empty() {
            // The words are kept, so they reached the caller.
            call.tts_bytes = call.tts_bytes.max(1);
        }
        spawn_ai_talk_tg_summary(&state, &call, Arc::new(std::sync::Mutex::new(words)), None, call_snap::for_this_call());
        return;
    }
    let rt = state.settings_store.snapshot();
    let eff = rt.effective(&state.settings);
    let console = settings_store::effective_console_url(&eff);
    let owner = appointments::Owner { rt: &rt, console: &console, store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
    let mut untold = left.tasks.unwrap_or_default();
    let mut notice = left.notice.filter(|_| !deleted).unwrap_or_default();
    if !notice.is_told() {
        info!("the summary of a call is told of after a restart call_id={}", call.id);
    }
    for (n, wait) in INTERRUPT_NOTICE_TRIES.into_iter().enumerate() {
        if !notice.is_told() {
            // The network may not be up yet, nor the app.
            tokio::time::sleep(Duration::from_secs(wait)).await;
            deleted = state.calls.get(&call.id).await.is_none();
            if deleted {
                notice = calls::SummaryNotice::default();
            } else {
                let told = SummaryTold { calls: &state.calls, control: state.control.as_ref(), call: &call, appointment: &left.appointment, tasks: &untold };
                told.once_more(&state, &mut notice).await;
            }
        }
        // The cards come after the first try, not after the last.
        if n == 0 {
            // A deleted call has no page.
            let page = if deleted { String::new() } else { notify::call_detail_url(&eff, &call.id) };
            for id in untold.clone() {
                if let Some(task) = state.task_store.get(&id).await {
                    appointments::after_summary(&state.http, &owner, &task, &page).await;
                }
                untold.retain(|t| *t != id);
                if !deleted {
                    state.calls.after_call_to_tell(&call.id, &left.appointment, untold.clone(), notice.clone()).await;
                }
            }
        }
        if notice.is_told() {
            break;
        }
    }
    if notice.is_told() {
        state.calls.after_call_done(&call.id).await;
    } else {
        info!("the summary of a call is left to the next start call_id={} tries={}", call.id, notice.tries);
    }
}

/// The summary of a call that is read, being told of.
struct SummaryTold<'a> {
    calls: &'a CallStore,
    control: &'a callback::ControlRegistry,
    call: &'a CallRecord,
    appointment: &'a appointments::Appointment,
    /// The tasks the owner is still to be told of after it.
    tasks: &'a [String],
}

impl SummaryTold<'_> {
    /// What is still to be told is on disk until it got there: a stop leaves it to the
    /// next start.
    async fn keep(&self, notice: &calls::SummaryNotice) {
        self.calls.after_call_to_tell(&self.call.id, self.appointment, self.tasks.to_vec(), notice.clone()).await;
    }

    /// The part for the phone's own app, if that is connected.
    async fn on_the_phone(&self, notice: &mut calls::SummaryNotice) {
        let Some(local) = &notice.local else {
            return;
        };
        if self.control.broadcast_control_json(local).await > 0 {
            notice.local = None;
            self.keep(notice).await;
        }
    }

    /// `body`, the notice as it reads by now, to the owner's channels. False: none took it.
    async fn on_the_channels(&self, http: &reqwest::Client, eff: &config::Settings, notice: &mut calls::SummaryNotice, body: &str) -> bool {
        notice.tries += 1;
        self.keep(notice).await;
        let ok = send_summary(http, eff, &self.call.caller_id, &self.call.serial, body, notice.callback).await;
        if ok || notice.tries >= SUMMARY_NOTICE_TRIES {
            notice.body.clear();
        }
        self.keep(notice).await;
        ok
    }

    /// One more try after a start, by the settings of now.
    async fn once_more(&self, state: &AppState, notice: &mut calls::SummaryNotice) {
        self.on_the_phone(notice).await;
        if !notice.body.is_empty() {
            let eff = state.settings_store.snapshot().effective(&state.settings);
            if notify_configured(&eff) {
                let body = notice.body.clone();
                self.on_the_channels(&state.http, &eff, notice, &body).await;
            } else {
                notice.body.clear();
                self.keep(notice).await;
            }
        }
        let until = tokio::time::Instant::now() + INTERRUPT_PHONE_WAIT;
        while notice.local.is_some() && tokio::time::Instant::now() < until {
            tokio::time::sleep(INTERRUPT_PHONE_LOOK).await;
            self.on_the_phone(notice).await;
        }
    }
}

/// The summary of a call to the owner's channels. `callback`: of the AI's own call-back
/// with an appointment's answer.
async fn send_summary(http: &reqwest::Client, eff: &config::Settings, caller: &str, serial: &str, body: &str, callback: bool) -> bool {
    if callback {
        let title = appointments::callback_headline(locale::notify_lang(), caller);
        notify::notify_ai_callback(http, eff, caller, serial, &title, body).await
    } else {
        notify_ai_request(http, eff, caller, serial, body).await
    }
}

/// The tasks of what the deleted `call` had agreed to: of what waits for the owner or
/// is still to come. None for a sales / scam call or one the AI did not answer, by
/// what is known without a summary: what it had set is taken off.
async fn tasks_of_deleted_call(state: &AppState, call: &CallRecord, words: &str) -> Vec<String> {
    let Some(agreed) = &call.appointment else {
        return Vec::new();
    };
    let defence_off = call.events.iter().any(|e| e == SCAM_DEFENCE_OFF);
    let (taken, judged) = taken_for_scam(call, words);
    let said = gemini_live::merge_dialogue_fragments(words.trim());
    let sells = !defence_off && !judged.trusted && !gemini_live::dialogue_own_matter(&said) && gemini_live::dialogue_is_sales_for(&said, judged.owner_flagged);
    if taken || sells || ai_missed(call) {
        state.task_store.desk().stand_down(agreed);
        let events = appointments::events_without_task(&state.task_store, &call.id, agreed).await;
        let left = appointments::void_events(state.control.as_ref(), &call.serial, &events).await;
        info!("appointments of a deleted sales / scam call taken off call_id={} events={} not_deleted={}", call.id, events.len(), left.len());
        let rt = state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
        owner.call_off_sales(&state.http, &call.id).await;
        return Vec::new();
    }
    let now = chrono::Local::now().naive_local();
    let mut wanted = agreed.each().into_iter().filter(|a| TaskStore::still_wanted(a, now));
    let Some(mut first) = wanted.next() else {
        return Vec::new();
    };
    first.more = wanted.collect();
    let made = appointments::tasks_at_end(&state.task_store, call, &first).await;
    for task in &made {
        if let Some(sub) = call.sim_sub_id {
            state.control.remember_task_sim(&task.id, &call.serial, sub).await;
        }
    }
    made.into_iter().map(|t| t.id).collect()
}

/// The calls the last run was stopped in the middle of: their recordings are
/// sealed, and the owner is told of each once, with a summary of what was said.
/// In the background.
fn recover_interrupted_calls(state: &AppState) {
    recover_interrupted(state, crate::config::is_embedded());
}

/// [`recover_interrupted_calls`]; `phone`: this is the phone's built-in Bageo,
/// whose app shows its own notice.
fn recover_interrupted(state: &AppState, phone: bool) {
    let state = state.clone();
    tokio::spawn(async move {
        // What calls had set when the program stopped, before anything goes by it.
        let left = appointments::tasks_left_by_calls(&state.task_store, &state.calls).await;
        if !left.is_empty() {
            tokio::spawn(tell_of_left(state.clone(), left));
        }
        // The calls that had ended, with an end nobody had seen to: once, and not
        // when over a day old, like the ones cut off below.
        let ended = state.calls.after_calls().await;
        let seen_to: Vec<String> = ended.iter().map(|(call, ..)| call.id.clone()).collect();
        for (call, mut left, words) in ended {
            if calls::over_a_day_old(&call.started_at, chrono::Utc::now()) {
                state.calls.after_call_done(&call.id).await;
                continue;
            }
            state.task_store.desk().keep_again(&call, &left.appointment);
            // Before the phone is waited for: the call deleted by then and the program
            // stopped once more, nothing else would say what was agreed to.
            if let Some(made) = tasks_before_it_is_read(&state, &call, &left, &words).await {
                left.tasks = Some(made);
            }
            tokio::spawn(see_to_after_call(state.clone(), call, left, words));
        }
        for call in state.calls.interrupted().await {
            let mut words = state.calls.recover_recording(&call.id).await.filter(|_| !seen_to.contains(&call.id));
            // Read again: it has its recording now.
            let Some(call) = state.calls.get(&call.id).await else {
                continue;
            };
            let has = |ev: &str| call.events.iter().any(|e| e == ev);
            if has(calls::INTERRUPT_TOLD_EVENT) {
                continue;
            }
            // Never told (no phone connected, no channel took it) and old by now.
            let old = calls::over_a_day_old(&call.started_at, chrono::Utc::now());
            let send = !old && !has(calls::INTERRUPT_SENT_EVENT);
            let show = phone && !old && !has(calls::INTERRUPT_SHOWN_EVENT);
            if !send {
                state.calls.mark_interrupt(&call.id, calls::INTERRUPT_SENT_EVENT).await;
            }
            if !show {
                state.calls.mark_interrupt(&call.id, calls::INTERRUPT_SHOWN_EVENT).await;
            }
            if let Some(words) = words.take().filter(|w| !w.trim().is_empty()) {
                let mut heard = call.clone();
                // The words are kept, so they reached the caller.
                heard.tts_bytes = heard.tts_bytes.max(1);
                let words = Arc::new(std::sync::Mutex::new(words));
                spawn_ai_talk_tg_summary(&state, &heard, words, None, call_snap::for_this_call());
            }
            if show {
                tokio::spawn(show_interrupted_on_phone(state.clone(), call.clone()));
            }
            if !send {
                continue;
            }
            let state = state.clone();
            tokio::spawn(async move {
                for wait in INTERRUPT_NOTICE_TRIES {
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    let settings = state.settings_store.snapshot().effective(&state.settings);
                    if notify::notify_interrupted_call(&state.http, &settings, &call).await {
                        state.calls.mark_interrupt(&call.id, calls::INTERRUPT_SENT_EVENT).await;
                        break;
                    }
                }
            });
        }
    });
}

/// The owner reads of the appointments of calls that nothing else will tell of.
async fn tell_of_left(state: AppState, left: Vec<tasks::TaskRecord>) {
    let rt = state.settings_store.snapshot();
    let console = settings_store::effective_console_url(&rt.effective(&state.settings));
    let owner = appointments::Owner { rt: &rt, console: &console, store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
    for task in &left {
        // Read again and told of with its call, when there is one.
        if !state.calls.still_to_be_read(&task.call_id).await {
            appointments::after_summary(&state.http, &owner, task, "").await;
        }
    }
}

/// The notice of an interrupted call for the phone's app, once it is
/// connected: its summary notice (so the same switch), a tap opens the call.
async fn show_interrupted_on_phone(state: AppState, call: CallRecord) {
    for wait in INTERRUPT_NOTICE_TRIES {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let notice = interrupted_local_notice(&call);
        let until = tokio::time::Instant::now() + INTERRUPT_PHONE_WAIT;
        while tokio::time::Instant::now() < until {
            if state.control.broadcast_control_json(&notice).await > 0 {
                state.calls.mark_interrupt(&call.id, calls::INTERRUPT_SHOWN_EVENT).await;
                return;
            }
            tokio::time::sleep(INTERRUPT_PHONE_LOOK).await;
        }
    }
}

fn interrupted_local_notice(call: &CallRecord) -> Value {
    let words = locale::notify_words();
    let sep = locale::notify_kv_sep();
    let name = contacts::lookup(&call.caller_id, call.sim_country.as_deref()).map(|c| c.name);
    let caller = contacts::named_number(&display_caller_id(&call.caller_id), name.as_deref());
    let scam = call.scam.as_ref().is_some_and(|j| j.stands());
    let (kind, _, scam) = local_summary_notice(&caller, false, scam);
    json!({
        "type": "local_notice",
        "kind": kind,
        "call_id": call.id,
        "caller_id": call.caller_id,
        "caller_name": name.unwrap_or_default(),
        "title": words.n_interrupted,
        "body": format!(
            "{}{sep}{caller}\n{}{sep}{}",
            words.n_number,
            words.n_time,
            notify::started_stamp(&call.started_at)
        ),
        "scam": scam,
    })
}

/// Initialize shared Bageo stores, assets, background workers, and HTTP/WS state.
async fn bootstrap_runtime() -> Result<(AppState, CallsState, Arc<control::Controller>)> {

    let settings = Settings::from_env();
    // Runtime overrides (web console) persisted inside the calls_data volume.
    let settings_store = SettingsStore::load(settings.clone());
    settings_store.snapshot().apply_globals();
    settings_store.attach_faq(crate::config::is_embedded());
    let hold_pcm = load_hold_music_pcm(
        &settings.transfer_hold_music,
        settings.sample_rate,
        settings.transfer_use_hold_music,
    )
    .map(Arc::new);
    let ivr_prompt_segments = Arc::new(
        load_ivr_segments(
            &parse_wav_list(&settings.ivr_prompt_wavs),
            settings.sample_rate,
        )
        .unwrap_or_default(),
    );
    let ivr_fail_pcm =
        load_fail_wav_pcm(&settings.ivr_fail_wav, settings.sample_rate).map(Arc::new);
    let ivr_goodbye_pcm =
        load_fail_wav_pcm(&settings.ivr_goodbye_wav, settings.sample_rate).map(Arc::new);
    let ivr_reject_unknown_pcm =
        load_fail_wav_pcm(&settings.ivr_reject_unknown_wav, settings.sample_rate).map(|pcm| {
            let (trim, ms) = trim_leading_silence_s16le(&pcm, settings.sample_rate, 80.0, 20);
            if ms > 0 {
                info!(
                    "IVR reject-unknown lead silence trimmed_ms={ms} pcm_bytes={}→{}",
                    pcm.len(),
                    trim.len()
                );
            }
            Arc::new(trim)
        });
    if ivr_reject_unknown_pcm.is_some() {
        info!(
            "IVR reject-unknown WAV loaded path={} pcm_bytes={}",
            settings.ivr_reject_unknown_wav,
            ivr_reject_unknown_pcm
                .as_ref()
                .map(|p| p.len())
                .unwrap_or(0)
        );
    } else {
        tracing::debug!(
            "no refusal announcement at {} (hidden numbers are answered by the AI, or hung up on without one)",
            settings.ivr_reject_unknown_wav
        );
    }
    let ivr_dtmf1_wait_pcm =
        load_fail_wav_pcm(&settings.ivr_dtmf1_wait_wav, settings.sample_rate).map(Arc::new);
    let ivr_ai_hello_pcm =
        load_fail_wav_pcm(&settings.ivr_ai_hello_wav, settings.sample_rate).map(Arc::new);
    let ivr_ai_nudge_pcm =
        load_fail_wav_pcm(&settings.ivr_ai_nudge_wav, settings.sample_rate).map(Arc::new);
    // Optional voicemail prompt WAVs; Piper text fallback when missing.
    let ivr_vm_intro_pcm =
        load_fail_wav_pcm(&settings.ivr_vm_intro_wav, settings.sample_rate).map(Arc::new);
    let ivr_vm_confirm_pcm =
        load_fail_wav_pcm(&settings.ivr_vm_confirm_wav, settings.sample_rate).map(Arc::new);
    // Preload period greets so answer → first PCM never blocks on disk decode.
    let mut menu_full: Vec<(String, Arc<Vec<u8>>)> = Vec::new();
    for name in [
        "ivr_menu_full_morning.wav",
        "ivr_menu_full_noon.wav",
        "ivr_menu_full_afternoon.wav",
        "ivr_menu_full_evening.wav",
        "ivr_menu_full_hello.wav",
    ] {
        let path = config::asset_path(name);
        if let Some(pcm) = load_fail_wav_pcm(&path, settings.sample_rate) {
            let (trim, ms) = trim_leading_silence_s16le(&pcm, settings.sample_rate, 80.0, 20);
            if ms > 0 {
                info!(
                    "IVR period greet preloaded name={name} trimmed_lead_ms={ms} pcm_bytes={}→{}",
                    pcm.len(),
                    trim.len()
                );
            } else {
                info!(
                    "IVR period greet preloaded name={name} pcm_bytes={}",
                    trim.len()
                );
            }
            menu_full.push((name.to_string(), Arc::new(trim)));
        }
    }
    let ivr_menu_full_pcm = Arc::new(menu_full);
    let vm_beep_pcm = Arc::new(make_beep_pcm(settings.sample_rate, 1000.0, 700, 0.32));
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        // Keys go in request headers (Gemini's x-goog-api-key, Pushbullet's
        // Access-Token…): a redirect to another host must not take them along.
        .redirect(calls_http::same_host_redirects())
        .build()?;
    let calls = CallStore::new(
        PathBuf::from(&settings.calls_data_dir),
        settings.calls_record,
        settings.calls_record_tts,
    );
    {
        let calls = calls.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(TRANSCRIPT_SAVE_EVERY);
            loop {
                tick.tick().await;
                calls.save_transcripts().await;
            }
        });
    }
    let task_store = TaskStore::new_in(
        PathBuf::from(&settings.calls_data_dir).join("tasks"),
        Some(phone_region::home_region(&settings_store.snapshot())),
    );
    // Days callers cannot book, set on the bookings page.
    task_store.desk().set_closures(closures::path(task_store.root()));
    // The key phones use over Wi-Fi, kept next to the call records (phone_wifi).
    phone_wifi::init(std::path::Path::new(&settings.calls_data_dir));
    // The key a plugged-in phone and this agent check each other with (phone_link).
    phone_link::init(std::path::Path::new(&settings.calls_data_dir));
    wifi_tls::init(std::path::Path::new(&settings.calls_data_dir));
    // The owner's contacts (names for caller IDs), next to the call records.
    let contacts = contacts::ContactStore::open(PathBuf::from(&settings.calls_data_dir).join("contacts.json"));
    contacts::install(contacts.clone());
    // Blocked numbers older versions kept in the settings join the Blacklist.
    contacts::absorb_reject_numbers(&settings_store, &contacts).await;
    // The scam database's owner file and number book live next to the settings.
    scam_db::init(&PathBuf::from(&settings.calls_data_dir));
    // The data pack download: an installed one is checked and loaded now, and
    // a download a crash left unfinished is cleared.
    let _ = packs_store::current();
    // The data pack built into the program: unpacked and checked now, so one
    // that does not open stops the start, not the first call.
    let snap = call_snap::for_this_call();
    info!("built-in data pack: {} bytes, publish {}", snap.builtin.len(), snap.generation);
    // The prompt texts: an installed download is checked and used from the
    // first call, and one a crash left unfinished is cleared.
    prompt_book::load_at_start();
    // Voice packs an earlier version downloaded are no longer read: they go
    // (previews are made with the owner's key when asked). On-demand extras:
    // what an unfinished download or removal left goes.
    voice_preview::remove_downloaded_packs(&packs_store::data_dir().join("voices"), &config::assets_dir().join("voices"));
    extras::clear_unfinished(&extras::extras_root());
    // A program update: what an unfinished download or setup left goes, and
    // its note once this Bageo is the version it was for.
    if let Some(app_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)) {
        update_program::clear_at_start(std::path::Path::new(&settings.calls_data_dir), &app_dir);
    }
    // Calls the owner has the AI make (errands), and the SIMs each phone has
    // reported (an errand dials from a SIM of the number's country).
    let phone_sims = errands::SimBook::open(PathBuf::from(&settings.calls_data_dir).join("phone_sims.json"));
    errands::install_sims(phone_sims.clone());
    let errand_store = errands::ErrandStore::open(PathBuf::from(&settings.calls_data_dir).join("errands.json"), phone_sims.clone());
    // Text messages the SMS forwarder hands over, for the console's SMS page.
    // The phone app has none: the phone's own messages app keeps them.
    let sms_store = if crate::config::is_embedded() {
        sms_store::SmsStore::off()
    } else {
        sms_store::SmsStore::open(
            PathBuf::from(&settings.calls_data_dir).join("sms"),
            sms_store::now_ms(),
            settings_store.snapshot().retention_days,
        )
    };
    {
        let calls = calls.clone();
        let task_store = task_store.clone();
        let errands = errand_store.clone();
        let sms = sms_store.clone();
        let settings_store = settings_store.clone();
        tokio::spawn(async move {
            // Every hour (the first right away), with the days the settings say now.
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(3600));
            loop {
                ticker.tick().await;
                let days = settings_store.snapshot().retention_days;
                calls_http::purge_expired_records(&calls, &task_store, &errands, &sms, days).await;
            }
        });
    }
    let control = ControlRegistry::new();
    control.set_sim_book(phone_sims);
    // A computer that phones are linked to keeps the calendar itself; Bageo on the phone
    // goes by the phone's.
    appointments::keep_calendar_here(&task_store, &control, !crate::config::is_embedded());
    let phones = calls_http::PhoneDevices::open(PathBuf::from(&settings.calls_data_dir).join("audio_fit.json"));
    let state = AppState {
        settings: settings.clone(),
        settings_store: settings_store.clone(),
        http: http.clone(),
        hold_pcm,
        ivr_prompt_segments,
        ivr_fail_pcm,
        ivr_goodbye_pcm,
        ivr_reject_unknown_pcm,
        ivr_dtmf1_wait_pcm,
        ivr_ai_hello_pcm,
        ivr_ai_nudge_pcm,
        ivr_vm_intro_pcm,
        ivr_vm_confirm_pcm,
        ivr_menu_full_pcm,
        vm_beep_pcm,
        latency_build: env!("CARGO_PKG_VERSION"),
        calls: calls.clone(),
        task_store: task_store.clone(),
        control: control.clone(),
        phones: phones.clone(),
        trtc_talk: Arc::new(TrtcTalkMetrics::default()),
        incoming_notify_dedup: Arc::new(IncomingNotifyDedup::default()),
        call_reattach: Arc::new(CallReattachRegistry::default()),
        media_play: Arc::new(MediaPlayGate::default()),
        ring_prewarm: Arc::new(RingPrewarmRegistry::default()),
        reject_pending: Arc::new(RejectPending::default()),
        previews: Arc::new(voice_preview::VoicePreviews::new(
            calls.root().join("voice_preview"),
            config::assets_dir().join("voices"),
        )),
        ambience: Arc::new(ambience::AmbienceLibrary::load(
            &std::env::var("AMBIENCE_DIR")
                .ok()
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(config::assets_dir),
            settings.sample_rate,
        )
        .with_user_dir(ambience_user::user_dir())),
        errands: errand_store.clone(),
        sms: sms_store.clone(),
    };
    settings_store.attach_ambience(state.ambience.clone());
    ambience_user::settle_setting(&settings_store, &state.ambience);
    // Blocked numbers: have the announcement in the chosen voice ready before the first
    // such call (made once, then cached on disk). The network can be down for a
    // moment right after a restart, so wait and retry.
    {
        let state = state.clone();
        tokio::spawn(async move {
            for wait_s in [10u64, 60, 600] {
                tokio::time::sleep(Duration::from_secs(wait_s)).await;
                if prepare_reject_clip(&state).await {
                    break;
                }
            }
        });
    }
    // The phone app was closed while a call-back was under way: it is dialed
    // again, or the owner told (appointments::recover_callbacks). An emergency
    // pause the phone was in is kept over that (emergency_pause::keep_in).
    // The phone's built-in Bageo only.
    if crate::config::is_embedded() {
        emergency_pause::keep_in(&config::data_dir());
        let state = state.clone();
        tokio::spawn(async move {
            let rt = state.settings_store.snapshot();
            let eff = rt.effective(&state.settings);
            let ctx = appointments::CallbackCtx {
                http: &state.http,
                settings: &eff,
                tasks: state.task_store.as_ref(),
                control: state.control.as_ref(),
                errands: Some(state.errands.as_ref()),
            };
            let waiting = appointments::recover_callbacks_on_phone(crate::config::is_embedded(), &ctx, &rt).await;
            if let Some(waiting @ 1..) = waiting {
                info!("call-backs left under way by the last run: {waiting} dialed again once the phone is idle");
            }
        });
    }
    // Calendar writes the phone answered after the call had stopped waiting:
    // noted on the appointment they were for (the only reader of these).
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let late = state.control.next_late_calendar_write().await;
                let state = state.clone();
                tokio::spawn(async move {
                    let booked = appointments::on_late_write(&state.task_store, &state.calls, state.control.as_ref(), late).await;
                    if let Some(task) = booked {
                        appointments::tell_late_booking(&state.http, &state.settings_store.snapshot(), &task).await;
                    }
                });
            }
        });
    }
    // Times kept for callers: the owner is reminded before one ends. What time
    // off still has to cancel goes on here too, after a restart as well.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(appointments::HOLDS_EVERY);
            loop {
                tick.tick().await;
                let rt = state.settings_store.snapshot();
                let console = settings_store::effective_console_url(&rt.effective(&state.settings));
                let owner = appointments::Owner {
                    rt: &rt,
                    console: &console,
                    store: &state.task_store,
                    calls: &state.calls,
                    control: Some(state.control.as_ref()),
                };
                for task in appointments::tasks_left_by_calls(&state.task_store, &state.calls).await {
                    appointments::after_summary(&state.http, &owner, &task, "").await;
                }
                owner.tend_holds(&state.http, chrono::Local::now().naive_local()).await;
                owner.finish_left(&state.http, chrono::Local::now().naive_local()).await;
                owner.resend_texts(&state.http, chrono::Local::now().naive_local(), chrono::Utc::now().timestamp()).await;
                closures::run(&owner, &state.http).await;
            }
        });
    }
    // The reminder texts to callers, when the owner turned them on.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut plan = reminders::Plan::default();
            loop {
                let rt = state.settings_store.snapshot();
                let console = settings_store::effective_console_url(&rt.effective(&state.settings));
                let owner = appointments::Owner {
                    rt: &rt,
                    console: &console,
                    store: &state.task_store,
                    calls: &state.calls,
                    control: Some(state.control.as_ref()),
                };
                plan.tick(&owner, &state.http, &chrono::Local, chrono::Utc::now()).await;
                tokio::select! {
                    _ = tokio::time::sleep(reminders::LOOK_EVERY) => {}
                    _ = reminders::woken() => {}
                }
            }
        });
    }
    // Appointment call-backs a phone never reported on (the app drops a dial
    // that does not start without saying so): checked every 15 s.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            loop {
                tick.tick().await;
                appointment_callbacks(&state, "", None).await;
                errand_tick(&state).await;
                // The phone app wakes itself for the next of these (phone_wake);
                // the phone's built-in Bageo only.
                phone_wake::update(
                    crate::config::is_embedded(),
                    &config::data_dir(),
                    state.errands.next_due(),
                    appointments::callback_waiting(),
                    reminders::wake_at(),
                    chrono::Utc::now(),
                );
            }
        });
    }
    // Scheduled errands and next tries: woken at the moment one is due (to
    // the second), when one is added or changed, and at least every 30 s
    // (the clock may have been changed or the computer asleep).
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                // Something already due that could not go yet (its last call
                // not over, no phone): looked at again every second.
                let wait = state
                    .errands
                    .next_due()
                    .map(|at| (at - chrono::Utc::now()).to_std().unwrap_or(Duration::from_secs(1)))
                    .unwrap_or(ERRAND_TIMER_IDLE)
                    .min(ERRAND_TIMER_IDLE);
                tokio::select! {
                    _ = tokio::time::sleep(wait) => errand_due(&state).await,
                    _ = state.errands.woken() => {}
                }
            }
        });
    }
    // Summaries that waited for the summary service's quota: written once it
    // is back, one call at a time, a few seconds apart.
    {
        let waiting = summary_retry::Store::open(PathBuf::from(&settings.calls_data_dir).join("summary_retry.json"));
        summary_retry::install(waiting.clone());
        let redo = SummaryRedo { state: state.clone() };
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(summary_retry::wait_from(&waiting, chrono::Utc::now())) => {
                        while summary_retry::run_one(&waiting, &redo, chrono::Utc::now()).await.is_some() {
                            tokio::time::sleep(summary_retry::GAP).await;
                        }
                    }
                    _ = waiting.woken() => {}
                }
            }
        });
    }

    if settings.agent_mode == AgentMode::Llm
        && settings.llm_provider == LlmProvider::OpenRouter
        && settings.openrouter_api_key.trim().is_empty()
    {
        error!(
            "LLM_PROVIDER=openrouter but OPENROUTER_API_KEY is empty; /v1/turn and chat will fail until the key is set"
        );
    }

    {
        let http = http.clone();
        let settings = settings.clone();
        tokio::spawn(async move {
            ensure_ollama_model(&http, &settings).await;
        });
    }

    let hold_pcm_bytes = state.hold_pcm.as_ref().map(|p| p.len()).unwrap_or(0);
    let ivr_prompt_pcm_bytes = state.ivr_prompt_pcm_bytes();
    let ivr_seg_labels: Vec<String> = state
        .ivr_prompt_segments
        .iter()
        .map(|s| s.label.clone())
        .collect();
    let ivr_fail_pcm_bytes = state.ivr_fail_pcm.as_ref().map(|p| p.len()).unwrap_or(0);
    let ivr_goodbye_pcm_bytes = state.ivr_goodbye_pcm.as_ref().map(|p| p.len()).unwrap_or(0);
    let ivr_reject_unknown_pcm_bytes = state
        .ivr_reject_unknown_pcm
        .as_ref()
        .map(|p| p.len())
        .unwrap_or(0);
    let calls_state = CallsState {
        settings: settings.clone(),
        previews: state.previews.clone(),
        store: calls,
        settings_store: settings_store.clone(),
        task_store: task_store.clone(),
        http: http.clone(),
        control: control.clone(),
        ambience: state.ambience.clone(),
        phones: phones.clone(),
        contacts: contacts.clone(),
        errands: errand_store.clone(),
        sms: sms_store,
    };
    // Automatic backups (backup_schedule), checked every 10 minutes.
    backup::spawn(calls_state.clone());
    let mode = settings.agent_mode.as_str();
    let llm_desc = match settings.llm_provider {
        LlmProvider::Ollama => format!(
            "ollama={} model={}",
            settings.ollama_url, settings.ollama_model
        ),
        LlmProvider::OpenRouter => format!(
            "openrouter={} model={}",
            settings.openrouter_base_url, settings.openrouter_model
        ),
    };
    let listening = if crate::config::is_embedded() {
        // Android standalone: no console port; the app hands the console its requests itself.
        format!(
            "inside the app only (no console port; phone bridge ws://127.0.0.1:{}, app key required)",
            embedded::LOCAL_BRIDGE_PORT
        )
    } else if settings.host_auto {
        let name = mdns::parse_name_setting(&settings_store.snapshot().mdns_name);
        let lan = if name.is_empty() { String::new() } else { format!(", on this network http://{name}.local:{}/", settings.port) };
        format!("listening on http://0.0.0.0:{} (this computer http://localhost:{}/{lan})", settings.port, settings.port)
    } else {
        format!("listening on http://{}:{}", settings.host, settings.port)
    };
    info!(
        "pixel-agent {} (ws /ws, ui /calls/) mode={} ivr_prompt={:?} ivr_start_delay_ms={} ivr_segments={:?} ivr_prompt_pcm_bytes={} ivr_fail_pcm_bytes={} ivr_goodbye_pcm_bytes={} ivr_reject_unknown_pcm_bytes={} dtmf_hold={} dtmf_vm={} dtmf_end={:?} ivr_loop={} max_menu_plays={} reprompt_ms={} wait_remote_voice={} hold_music={} hold_pcm_bytes={} calls_dir={} calls_record={} llm={} whisper={} piper={}",
        listening,
        mode,
        settings.ivr_prompt_text,
        settings.ivr_start_delay_ms,
        ivr_seg_labels,
        ivr_prompt_pcm_bytes,
        ivr_fail_pcm_bytes,
        ivr_goodbye_pcm_bytes,
        ivr_reject_unknown_pcm_bytes,
        settings.transfer_dtmf_trigger,
        settings.ivr_dtmf_voicemail,
        settings.ivr_dtmf_end,
        settings.ivr_loop,
        settings.ivr_max_menu_plays,
        settings.ivr_reprompt_ms,
        settings.transfer_wait_for_remote_voice,
        settings.transfer_hold_music,
        hold_pcm_bytes,
        settings.calls_data_dir,
        settings.calls_record,
        llm_desc,
        settings.whisper_url,
        settings.piper_url
    );
    info!(
        "voicemail: intro_wav_loaded={} confirm_wav_loaded={} beep_bytes={} max_ms={} silence_ms={} silence_rms={} confirm_wait_ms={}",
        state.ivr_vm_intro_pcm.is_some(),
        state.ivr_vm_confirm_pcm.is_some(),
        state.vm_beep_pcm.len(),
        settings.vm_max_ms,
        settings.vm_silence_ms,
        settings.vm_silence_rms,
        settings.vm_confirm_wait_ms
    );
    {
        let rt = settings_store.snapshot();
        info!(
            "runtime settings: path={} ai_live={} shaming={} call_notify={} (spam deny/blocklist gating removed)",
            settings_store.storage_path().display(),
            rt.ai_live_enabled,
            rt.shaming_enabled,
            rt.call_notify
        );
    }

    // Chat commands (crate::control): the chats that may operate the agent;
    // the AI's questions during an errand call go there too.
    let remote = control::Controller::new(calls_state.clone());
    errand_store.set_question_hook(remote.question_hook());
    {
        let (http, settings_store, base) = (http.clone(), settings_store.clone(), calls_state.settings.clone());
        errand_store.set_question_notifier(Arc::new(move |question, sent| {
            let (http, eff) = (http.clone(), settings_store.snapshot().effective(&base));
            Box::pin(async move { notify::notify_errand_question(&http, &eff, &question, sent).await })
        }));
    }
    {
        let (remote, settings_store, base) = (remote.clone(), settings_store.clone(), calls_state.settings.clone());
        errand_store.set_owner_reach(Arc::new(move || {
            remote.takes_questions() || notify::notify_configured(&settings_store.snapshot().effective(&base))
        }));
    }
    // Telegram: every bot that serves a chat is long-polled
    // (control::telegram). The to-do card buttons of the environment's bot
    // come here and are handled as before. No spam-blocklist dependency.
    let (card_tx, mut card_rx) = tokio::sync::mpsc::unbounded_channel::<tg_inbound::TgAction>();
    control::telegram::spawn(remote.clone(), settings_store.clone(), http.clone(), card_tx);
    // Discord, Slack and Matrix: each channel switched on with "take commands"
    // connects (control::discord / slack / matrix); settings changes apply
    // within seconds, as for Telegram.
    control::discord::spawn(remote.clone(), settings_store.clone(), http.clone());
    control::slack::spawn(remote.clone(), settings_store.clone(), http.clone());
    control::matrix::spawn(remote.clone(), settings_store.clone(), http.clone());
    {
        let settings_store = settings_store.clone();
        let task_store = task_store.clone();
        let http = http.clone();
        let control = control.clone();
        let calls = state.calls.clone();
        let base = state.settings.clone();
        tokio::spawn(async move {
            while let Some(first) = card_rx.recv().await {
                let token = settings_store.snapshot().telegram_bot_token.trim().to_string();
                // Presses that came in one poll are handled in turn, as before.
                let mut actions = vec![first];
                while let Ok(more) = card_rx.try_recv() {
                    actions.push(more);
                }
                let mut pending_replies: Vec<(String, String, String)> = Vec::new();
                for action in actions {
                    let rt = settings_store.snapshot();
                    // Appointments: ✅ / ❌ on their card. On its own task — a text
                    // message to the caller may wait up to a minute and a half for the phone.
                    let is_appointment = task_store
                        .get(&action.task_id)
                        .await
                        .is_some_and(|t| t.appointment.is_some());
                    if is_appointment {
                        let (http, task_store, calls, control, token) = (
                            http.clone(),
                            task_store.clone(),
                            calls.clone(),
                            control.clone(),
                            token.clone(),
                        );
                        // The call's page for "Add to calendar" while no calendar is chosen.
                        let console = settings_store::effective_console_url(&rt.effective(&base));
                        tokio::spawn(async move {
                            let owner = appointments::Owner {
                                rt: &rt,
                                console: &console,
                                store: &task_store,
                                calls: &calls,
                                control: Some(control.as_ref()),
                            };
                            let press = if action.cancel {
                                appointments::Press::Cancel
                            } else if action.confirm {
                                appointments::Press::Accept
                            } else {
                                appointments::Press::Decline
                            };
                            let text = match appointments::press_on_card(&http, &owner, &action.task_id, press).await {
                                Ok(Some(text)) => text,
                                Ok(None) => return,
                                Err(e) => {
                                    warn!(
                                        "tg appointment decision failed task_id={}: {e:#}",
                                        action.task_id
                                    );
                                    let p = locale::notify_words();
                                    let head = if action.confirm {
                                        &p.tc_confirm_failed
                                    } else {
                                        &p.tc_ignore_failed
                                    };
                                    format!("{head}{}{e:#}", locale::notify_kv_sep())
                                }
                            };
                            if let Err(e) =
                                tg_inbound::send_plain_message(&http, &token, &action.chat_id, &text).await
                            {
                                warn!(
                                    "tg appointment result notify failed task_id={}: {e:#}",
                                    action.task_id
                                );
                            }
                        });
                        continue;
                    }
                    // An appointment's button, and the appointment is gone.
                    if action.cancel {
                        continue;
                    }
                    let result_text = if action.confirm {
                        match fulfill::on_confirm(
                            &http,
                            &rt,
                            &task_store,
                            &action.task_id,
                            Some(control.as_ref()),
                        )
                        .await
                        {
                            Ok(task) => fulfill::tg_result_text(&task, true),
                            Err(e) => {
                                warn!(
                                    "tg confirm fulfill failed task_id={}: {e:#}",
                                    action.task_id
                                );
                                format!(
                                    "{}{}{e:#}",
                                    locale::notify_words().tc_confirm_failed,
                                    locale::notify_kv_sep()
                                )
                            }
                        }
                    } else {
                        match fulfill::on_ignore(&task_store, &action.task_id).await {
                            Ok(task) => fulfill::tg_result_text(&task, false),
                            Err(e) => {
                                warn!("tg ignore fulfill failed task_id={}: {e:#}", action.task_id);
                                format!(
                                    "{}{}{e:#}",
                                    locale::notify_words().tc_ignore_failed,
                                    locale::notify_kv_sep()
                                )
                            }
                        }
                    };
                    pending_replies.push((action.chat_id, result_text, action.task_id));
                }
                if !pending_replies.is_empty() {
                    let http = http.clone();
                    tokio::spawn(async move {
                        let futs = pending_replies.into_iter().map(|(chat_id, text, task_id)| {
                            let http = http.clone();
                            let token = token.clone();
                            async move {
                                if let Err(e) =
                                    tg_inbound::send_plain_message(&http, &token, &chat_id, &text).await
                                {
                                    warn!("tg fulfill result notify failed task_id={task_id}: {e:#}");
                                }
                            }
                        });
                        futures_util::future::join_all(futs).await;
                    });
                }
            }
        });
    }

    Ok((state, calls_state, remote))
}

/// Automatic mode: the console at port 80 too, so `http://bageo.local/` opens
/// it; `CONSOLE_PORT_80=off` keeps the port closed. Port 80 in use or not
/// allowed: one line in the log, and the console stays at its own port.
async fn open_port_80(app: &Router, port: u16) {
    if port == 80 || !lan::port_80_wanted(std::env::var("CONSOLE_PORT_80").ok().as_deref()) {
        return;
    }
    match tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, 80)).await {
        Ok(listener) => {
            lan::set_port_80(true);
            info!("web console also at port 80");
            let app = app.clone();
            // Open until Bageo ends, also while it closes for its own update.
            tokio::spawn(async move {
                let serve = axum::serve(listener, app.into_make_service_with_connect_info::<lan::ConnAddrs>()).with_graceful_shutdown(update_program::gone());
                if let Err(e) = serve.await {
                    warn!("web console at port 80 stopped ({e})");
                }
                lan::set_port_80(false);
            });
        }
        Err(e) => info!("web console not at port 80 ({e}); it stays at port {port}"),
    }
}

/// The agent's HTTP routes: the phone and test routes with the agent's state,
/// and the web console (`/calls`) with its own, behind [`lan::guard`] (`auto`:
/// `AGENT_HOST` not set) whatever address is listened on.
fn build_app(state: AppState, calls_state: CallsState, remote: Arc<control::Controller>, auto: bool) -> Router {
    let settings = state.settings.clone();
    let guard_settings = state.settings.clone();
    let guard_store = state.settings_store.clone();
    let app = Router::new()
        .route("/", get(root))
        .route("/index", get(redirect_to_calls))
        .route("/favicon.ico", get(calls_http::favicon))
        .route("/health", get(health))
        // The console's copy of the full health JSON (it cannot read `/health`
        // from another computer, or through a proxy, when no password is set).
        .route("/calls/api/health", get(console_health))
        .route("/v1/turn", post(turn))
        .route("/v1/transfer", get(transfer_smoke).post(transfer_smoke))
        .route("/ws", get(ws_upgrade))
        // A phone proves the console's pairing code for the pairing key (no sign-in).
        .route(PAIRING_START_PATH, post(phone_pairing_start))
        .route(PAIRING_FINISH_PATH, post(phone_pairing_finish))
        .route(PAIRING_CLAIM_PATH, phone_pairing_old_route())
        // MCP tool interface (crate::mcp): off and silent until enabled with a token.
        .merge(mcp::router(remote))
        .nest_service("/calls", calls_router(calls_state))
        .layer(TraceLayer::new_for_http())
        .layer(axum::middleware::map_response(add_source_header))
        // Served with `lan::ConnAddrs`: the handlers still read the peer as a `SocketAddr`.
        .layer(axum::middleware::from_fn(lan::copy_peer))
        .with_state(state);
    // Wrong passwords from other devices: slower, then a minute's wait.
    let app = lan::throttle(app, settings);
    // Other devices: nothing without a console password, phones only with their key.
    lan::guard(app, guard_settings, guard_store, auto)
}

/// Authorship marker that stays in the compiled program (LICENSING.md, Section 7(b)).
#[used]
pub static BAGEO_SOURCE: &str = "bageo-call by h4lo-void https://github.com/h4lo-void/bageo-call";

/// Adds `X-Bageo-Source` to every HTTP response the agent sends.
async fn add_source_header(mut res: axum::response::Response) -> axum::response::Response {
    res.headers_mut().insert(
        "x-bageo-source",
        axum::http::HeaderValue::from_static("h4lo-void/bageo-call"),
    );
    res
}

/// `/`: a phone over the USB tunnel opens its WebSocket here (the app's default
/// address has no path); a browser is sent to the web console.
async fn root(
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    ext: axum::http::Extensions,
    Query(q): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> axum::response::Response {
    match ws {
        Ok(ws) => phone_ws(ws, peer, &headers, &ext, &q, state),
        Err(_) => Redirect::permanent("/calls/").into_response(),
    }
}

/// A phone may connect when it comes through this machine (the USB tunnel ends
/// on loopback), or carries `?token=` matching `DEVICE_TOKEN`. Without a token
/// set, nobody else may connect: a phone that is not on USB pairs with a code
/// instead. A connection through a reverse proxy on this machine (`proxied`:
/// it carries a forwarding header) is not this machine's own even from
/// loopback: it needs `DEVICE_TOKEN`. Neither is one that names a web page
/// (`from_page`: an `Origin` header): only a browser sends it, and the phone
/// app and `adb reverse` never do, so a page open on this computer cannot pose
/// as a phone on `ws://127.0.0.1`. The pairing key ([`phone_wifi`]) is checked
/// apart, in [`phone_ws`]. Coming in on loopback lets a phone in, but does not
/// make it trusted: that takes the link check ([`phone_link`]).
fn phone_allowed(peer: &SocketAddr, proxied: bool, from_page: bool, token: Option<&str>, required: &str) -> bool {
    let required = required.trim();
    let token_ok = !required.is_empty() && token.is_some_and(|t| crate::mcp::same(t, required));
    if proxied || from_page {
        return token_ok;
    }
    peer.ip().to_canonical().is_loopback() || token_ok
}

/// Whether a phone WebSocket on the main port may open, before the link check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhoneGate {
    Open,
    /// No pairing key, no `DEVICE_TOKEN`, and not this computer.
    NoToken,
    /// The pairing key, or `DEVICE_TOKEN` from another computer, over a
    /// connection without TLS (`PHONE_WIFI_ALLOW_PLAIN` off).
    PlainPairing,
    /// A phone on this computer that skipped the link check with `PHONE_LINK_AUTH=required`.
    NoLinkCheck,
}

/// [`PhoneGate`] for one request. `plain_ok`: the pairing key or `DEVICE_TOKEN`
/// may come without TLS ([`wifi_tls::plain_ok`]); the USB tunnel (loopback, no
/// proxy) never crosses the network, so `DEVICE_TOKEN` is taken there as before.
/// `checks_link`: it asked for the link check (or the standalone bridge already
/// insists on it).
#[allow(clippy::too_many_arguments)]
fn phone_gate(
    peer: &SocketAddr,
    proxied: bool,
    from_page: bool,
    token: Option<&str>,
    device_token: &str,
    paired: bool,
    via_tls: bool,
    plain_ok: bool,
    checks_link: bool,
    mode: phone_link::Mode,
) -> PhoneGate {
    let device_ok = device_token_ok(token, device_token);
    let usb = peer.ip().to_canonical().is_loopback() && !proxied;
    if (paired || (device_ok && !usb)) && !via_tls && !plain_ok {
        return PhoneGate::PlainPairing;
    }
    if !paired && !phone_allowed(peer, proxied, from_page, token, device_token) {
        return PhoneGate::NoToken;
    }
    if !paired && !device_ok && !checks_link && mode == phone_link::Mode::Required {
        return PhoneGate::NoLinkCheck;
    }
    PhoneGate::Open
}

/// A reverse proxy says the phone reached it over TLS.
fn forwarded_https(headers: &axum::http::HeaderMap) -> bool {
    let xfp = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"));
    let fwd = headers
        .get(axum::http::header::FORWARDED)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().replace(' ', "").contains("proto=https"));
    xfp || fwd
}

fn device_token_ok(token: Option<&str>, device_token: &str) -> bool {
    let device_token = device_token.trim();
    !device_token.is_empty() && token.is_some_and(|t| phone_wifi::same_token(t.trim(), device_token))
}

fn phone_ws(
    ws: WebSocketUpgrade,
    peer: SocketAddr,
    headers: &axum::http::HeaderMap,
    ext: &axum::http::Extensions,
    q: &HashMap<String, String>,
    state: AppState,
) -> axum::response::Response {
    let proxied = calls_http::came_through_proxy(headers);
    let from_page = headers.contains_key(axum::http::header::ORIGIN);
    let token = q.get("token").map(String::as_str);
    // A phone paired over USB that reaches this port over Wi-Fi (the agent is
    // open to the LAN): its pairing key counts while phone Wi-Fi is on.
    let paired = state.settings_store.snapshot().phone_wifi && phone_wifi::pairing().accepts(token);
    // TLS here, or ended by a reverse proxy on this computer that says so.
    let via_tls = ext.get::<wifi_tls::ViaTls>().is_some_and(|v| v.0)
        || (proxied && peer.ip().to_canonical().is_loopback() && forwarded_https(headers));
    let key_override = ext.get::<phone_link::KeyOverride>().map(|k| k.0.clone());
    let cnonce = phone_link::requested_cnonce(headers);
    match phone_gate(
        &peer,
        proxied,
        from_page,
        token,
        &state.settings.device_token,
        paired,
        via_tls,
        wifi_tls::plain_ok(),
        cnonce.is_some() || key_override.is_some(),
        phone_link::mode(),
    ) {
        PhoneGate::Open => {}
        PhoneGate::NoToken => {
            warn!("phone websocket refused from {peer} (through a proxy: {proxied}, from a web page: {from_page}): missing or wrong token");
            return (StatusCode::UNAUTHORIZED, "device token required").into_response();
        }
        PhoneGate::PlainPairing => {
            warn!("phone websocket refused from {peer}: the pairing key or DEVICE_TOKEN came without encryption (PHONE_WIFI_ALLOW_PLAIN is off)");
            return (StatusCode::FORBIDDEN, "encrypted connection required").into_response();
        }
        PhoneGate::NoLinkCheck => {
            warn!("phone websocket refused from {peer}: the app skipped the link check (PHONE_LINK_AUTH=required); update the Bageo app");
            return (StatusCode::UNAUTHORIZED, "link check required").into_response();
        }
    }
    let started = cnonce.map(|c| {
        let key = key_override.as_deref().map(str::to_string).unwrap_or_else(|| phone_link::link().key());
        phone_link::Handshake::start(&key, &c)
    });
    let link = PhoneLink::main_port(
        peer.ip().is_loopback(),
        proxied,
        paired,
        device_token_ok(token, &state.settings.device_token),
        started.as_ref().map(|(h, _)| *h),
    );
    let mut res = ws.on_upgrade(move |socket| handle_ws(socket, state, link));
    if let Some((_, answer)) = &started {
        phone_link::add_answer(&mut res, answer);
    }
    res
}

/// What a phone connection that never proved itself may send: its control
/// hello (it stays listed, and is told nothing to do) and pings. Not a call's
/// hello, its audio, text messages or call events.
fn unchecked_may_send(msg: &Message) -> bool {
    match msg {
        Message::Text(t) => serde_json::from_str::<Value>(t).ok().is_some_and(|v| {
            let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
            kind == "ping" || (kind == "hello" && v.get("mode").and_then(Value::as_str) == Some("CONTROL_IDLE"))
        }),
        Message::Ping(_) | Message::Pong(_) | Message::Close(_) => true,
        Message::Binary(_) => false,
    }
}

/// How long a phone that started the link check has to send its hello.
const HELLO_WITHIN: Duration = if cfg!(test) { Duration::from_secs(2) } else { Duration::from_secs(10) };

/// How a phone's WebSocket came in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PhoneLink {
    /// Over the network (shown as Wi-Fi), not the USB tunnel that ends on loopback.
    wifi: bool,
    /// Through a reverse proxy on this machine.
    proxied: bool,
    /// May be given the Wi-Fi addresses with the pairing key: a connection that
    /// passed the link check, or showed the pairing key or `DEVICE_TOKEN`.
    /// Coming in on loopback alone is not enough.
    trusted: bool,
    /// Dropped when the phones are paired again or phone Wi-Fi is turned off.
    on_pairing: bool,
    /// The link check started in the 101 answer; the hello finishes it.
    handshake: Option<phone_link::Handshake>,
    /// The hello's `link_proof` was right.
    verified: bool,
}

impl PhoneLink {
    /// A connection on the main port. `paired`: it showed the pairing key;
    /// `device_token`: it showed `DEVICE_TOKEN`.
    fn main_port(
        loopback: bool,
        proxied: bool,
        paired: bool,
        device_token: bool,
        handshake: Option<phone_link::Handshake>,
    ) -> Self {
        let usb = loopback && !proxied;
        Self {
            wifi: !usb,
            proxied,
            trusted: paired || device_token,
            on_pairing: paired,
            handshake,
            verified: false,
        }
    }

    /// A connection on the Wi-Fi entry (it showed the pairing key or `DEVICE_TOKEN`).
    fn wifi_entry(proxied: bool, on_pairing: bool, handshake: Option<phone_link::Handshake>) -> Self {
        Self {
            wifi: true,
            proxied,
            trusted: true,
            on_pairing,
            handshake,
            verified: false,
        }
    }

    /// The phone started the link check and has not finished it: nothing but
    /// its hello is taken (anything else closes the connection).
    fn awaiting_hello(&self) -> bool {
        self.handshake.is_some() && !self.verified
    }

    /// The hello: finish the link check. False when the phone started it and
    /// its `link_proof` is wrong or missing (the connection is then closed).
    fn finish_check(&mut self, link_proof: Option<&str>) -> bool {
        let Some(hs) = self.handshake else {
            return true;
        };
        if self.verified {
            return true;
        }
        if !hs.accepts(link_proof) {
            return false;
        }
        self.verified = true;
        self.trusted = true;
        true
    }
}

/// A phone message that begins a call (the hello of a call's media
/// connection, or its ringing): while Bageo closes for its own update it
/// calls the closing off ([update_program::call_arrives]). The hello of a
/// phone's control connection (`mode` CONTROL_IDLE, an idle phone
/// connecting again) begins none.
fn call_begins(parsed: &Value) -> bool {
    match parsed.get("type").and_then(Value::as_str) {
        Some("ringing") => true,
        Some("hello") => parsed.get("mode").and_then(Value::as_str) != Some("CONTROL_IDLE"),
        _ => false,
    }
}

/// What a phone connection reads: the WebSocket, ending early when a phone
/// on Wi-Fi must be dropped ([`until_dropped`]).
type PhoneStream = futures_util::stream::TakeUntil<
    futures_util::stream::SplitStream<WebSocket>,
    std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
>;

/// Finishes when the phones are paired again or phone Wi-Fi is turned off,
/// for a connection made over Wi-Fi with the pairing; never for the others.
fn until_dropped(link: PhoneLink) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    if !link.on_pairing {
        return Box::pin(std::future::pending());
    }
    let mut kicked = phone_wifi::pairing().kicked();
    Box::pin(async move {
        if kicked.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        info!("phone on Wi-Fi disconnected: paired again or phone Wi-Fi turned off");
    })
}

/// Where phones reach this agent over Wi-Fi: the address to announce from and
/// the port. None while phone Wi-Fi is off, in a container (its addresses are
/// Docker's), or while the Wi-Fi entry is not running.
fn wifi_entry(base: &Settings, rt: &RuntimeSettings) -> Option<(std::net::IpAddr, u16)> {
    wifi_entry_for(
        rt.phone_wifi,
        settings_store::in_container(),
        base.host.trim().parse().ok(),
        base.port,
        phone_wifi::entry_port(),
    )
}

/// [`wifi_entry`]: an agent open to the LAN (`AGENT_HOST` not loopback) takes
/// phones on its own port; one on this computer only, on the Wi-Fi entry.
fn wifi_entry_for(
    on: bool,
    in_container: bool,
    host: Option<std::net::IpAddr>,
    port: u16,
    entry_port: Option<u16>,
) -> Option<(std::net::IpAddr, u16)> {
    if !on || in_container {
        return None;
    }
    let host = host?;
    if !host.is_loopback() {
        return Some((host, port));
    }
    entry_port.map(|p| (host, p))
}

/// The `wifi.urls` of `agent_info` for the Wi-Fi `entry`; `lan_ip` finds the
/// address to give for the address listened on ([`mdns::answer_ip`]).
fn agent_info_wifi_urls(
    entry: Option<(std::net::IpAddr, u16)>,
    lan_ip: impl FnOnce(std::net::IpAddr) -> Option<std::net::Ipv4Addr>,
    mdns_host: &str,
    key: impl FnOnce() -> String,
) -> Vec<String> {
    agent_info_wifi_urls_pinned(entry, lan_ip, mdns_host, key, None, false)
}

fn agent_info_wifi_urls_pinned(
    entry: Option<(std::net::IpAddr, u16)>,
    lan_ip: impl FnOnce(std::net::IpAddr) -> Option<std::net::Ipv4Addr>,
    mdns_host: &str,
    key: impl FnOnce() -> String,
    tls_pin: Option<&str>,
    tls_only: bool,
) -> Vec<String> {
    match entry {
        Some((listen, port)) => match lan_ip(listen) {
            Some(ip) => phone_wifi::wifi_urls_pinned(Some(ip), port, mdns_host, &key(), tls_pin, tls_only),
            None => Vec::new(),
        },
        None => Vec::new(),
    }
}

/// The value of `?token=` in a query string.
fn token_param(query: Option<&str>) -> Option<String> {
    url::form_urlencoded::parse(query?.as_bytes())
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
}

/// The Wi-Fi entry lets in only a phone with the pairing key or
/// `DEVICE_TOKEN` (`device_token`): no exception for loopback or an unset token.
fn wifi_entry_gate(router: Router, device_token: String) -> Router {
    router.layer(axum::middleware::from_fn(
        move |req: axum::extract::Request, next: axum::middleware::Next| {
            let device_token = device_token.clone();
            async move {
                let token = token_param(req.uri().query());
                if !phone_wifi::entry_allows(token.as_deref(), &device_token, phone_wifi::pairing()) {
                    let peer = req
                        .extensions()
                        .get::<ConnectInfo<SocketAddr>>()
                        .map(|c| c.0.to_string())
                        .unwrap_or_default();
                    warn!("phone refused on the Wi-Fi entry from {peer}: missing or wrong pairing key");
                    return (StatusCode::UNAUTHORIZED, "pairing key required").into_response();
                }
                next.run(req).await
            }
        },
    ))
}

/// The Wi-Fi entry's only page: `/ws` for phones.
async fn wifi_entry_ws(
    ws: WebSocketUpgrade,
    headers: axum::http::HeaderMap,
    RawQuery(query): RawQuery,
    State(state): State<AppState>,
) -> axum::response::Response {
    let token = token_param(query.as_deref());
    let device_ok = device_token_ok(token.as_deref(), &state.settings.device_token);
    // A phone that got the link key over USB checks this agent here too.
    let started = phone_link::requested_cnonce(&headers).map(|c| phone_link::Handshake::start(&phone_link::link().key(), &c));
    let link = PhoneLink::wifi_entry(
        calls_http::came_through_proxy(&headers),
        !device_ok,
        started.as_ref().map(|(h, _)| *h),
    );
    let mut res = ws.on_upgrade(move |socket| handle_ws(socket, state, link));
    if let Some((_, answer)) = &started {
        phone_link::add_answer(&mut res, answer);
    }
    res
}

/// Where older apps traded the pairing code itself for the key: refused for
/// good ([`phone_pairing_old`]).
const PAIRING_CLAIM_PATH: &str = "/api/phone-pairing/claim";
/// Pairing by code, version 2 ([`pair_v2`], SPAKE2): the phone's pA, then its cA.
const PAIRING_START_PATH: &str = "/api/phone-pairing/v2/start";
const PAIRING_FINISH_PATH: &str = "/api/phone-pairing/v2/finish";

/// The largest request the old way of pairing reads (the apps sent a few
/// hundred bytes).
const PAIRING_CLAIM_BODY_MAX: usize = 4096;

/// [`phone_pairing_old`], reading at most [`PAIRING_CLAIM_BODY_MAX`].
fn phone_pairing_old_route() -> axum::routing::MethodRouter<AppState> {
    post(phone_pairing_old).layer(axum::extract::DefaultBodyLimit::max(PAIRING_CLAIM_BODY_MAX))
}

/// `POST /api/phone-pairing/claim`, the way older apps paired (no sign-in):
/// always `old_app` (HTTP 410), whatever was sent. Only when the request
/// carries the code in use (`{"code"}`, or `{"cnonce", "code_mac"}` made with
/// it) does that code stop working and the console tell the owner to update
/// the app ([`phone_wifi::PairCodes::note_old_app`]); any other request voids
/// nothing, so nobody without the code can end it this way. Only requests in
/// the form the apps sent are checked, at most
/// [`phone_wifi::OLD_APP_MAX_TRIES`] on a code, and none with phones over
/// Wi-Fi off.
async fn phone_pairing_old(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
    body: Result<axum::body::Bytes, axum::extract::rejection::BytesRejection>,
) -> axum::response::Response {
    let on = state.settings_store.snapshot().phone_wifi;
    let pin = wifi_tls::cert_pin_sha256();
    // Too large (past PAIRING_CLAIM_BODY_MAX) or unreadable: the same answer, nothing checked.
    let body = body.unwrap_or_default();
    phone_pairing_old_with(on, peer, &body, pin.as_deref(), phone_wifi::codes(), std::time::Instant::now())
}

fn phone_pairing_old_with(
    phone_wifi_on: bool,
    peer: SocketAddr,
    body: &[u8],
    cert_pin: Option<&str>,
    codes: &phone_wifi::PairCodes,
    now: std::time::Instant,
) -> axum::response::Response {
    let sent = (phone_wifi_on && body.len() <= PAIRING_CLAIM_BODY_MAX)
        .then(|| serde_json::from_slice::<Value>(body).ok())
        .flatten();
    let field = |name: &str| {
        sent.as_ref()
            .and_then(|v| v.get(name))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    // Checked for its form here, before the codes are touched.
    let tried = match (field("code"), field("cnonce"), field("code_mac"), cert_pin) {
        (Some(code), ..) => phone_wifi::OldTry::code(code),
        (None, Some(cnonce), Some(mac), Some(pin)) => phone_wifi::OldTry::mac(cnonce, mac, pin),
        _ => None,
    };
    let voided = tried.is_some_and(|t| codes.note_old_app(&t, now));
    warn!(
        "phone pairing: the app at {} is too old to pair; it needs an update{}",
        peer.ip(),
        if voided { " (the code it sent no longer works)" } else { "" }
    );
    old_app_answer()
}

fn old_app_answer() -> axum::response::Response {
    calls_http::api_error(
        StatusCode::GONE,
        "old_app",
        "this way of pairing is no longer taken; update the Bageo app and pair again",
    )
}

/// `POST /api/phone-pairing/v2/start` `{"pA": "<hex>"}`: a phone paired by IP
/// address starts SPAKE2 with the console's code. Answers
/// `{"ok": true, "session": "<hex>", "pB": "<hex>"}` and nothing else.
/// No sign-in: the code is the proof. On the main port and on the Wi-Fi entry.
async fn phone_pairing_start(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    ext: axum::http::Extensions,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let on = state.settings_store.snapshot().phone_wifi;
    // Wrong codes count per source (a proxy on this computer names its client).
    let from = lan::try_key(&ext, &headers).unwrap_or_else(|| peer.ip());
    let pin = wifi_tls::cert_pin_sha256();
    let via_tls = ext.get::<wifi_tls::ViaTls>().is_some_and(|v| v.0);
    let res = pairing_start_answer(on, &headers, &body, from, phone_wifi::codes(), pin.as_deref(), via_tls, std::time::Instant::now());
    if !res.status().is_success() {
        warn!("phone pairing: refused a pairing start from {} ({})", peer.ip(), res.status().as_u16());
    }
    res
}

/// `POST /api/phone-pairing/v2/finish` `{"session": "<hex>", "cA": "<hex>"}`:
/// only when cA is right, `{"ok": true, "cB", "token", "link_key", "path": "/ws", "wss": true}`
/// (and `ws_port` on the Wi-Fi entry); the phone checks cB before it keeps anything.
async fn phone_pairing_finish(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    ext: axum::http::Extensions,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let on = state.settings_store.snapshot().phone_wifi;
    let from = lan::try_key(&ext, &headers).unwrap_or_else(|| peer.ip());
    let pin = wifi_tls::cert_pin_sha256();
    let via_tls = ext.get::<wifi_tls::ViaTls>().is_some_and(|v| v.0);
    let res = pairing_finish_answer(
        on,
        &headers,
        &body,
        from,
        PairingParts {
            codes: phone_wifi::codes(),
            pairing: phone_wifi::pairing(),
            link: phone_link::link(),
            entry_port: phone_wifi::entry_port(),
        },
        pin.as_deref(),
        via_tls,
        std::time::Instant::now(),
    );
    if res.status().is_success() {
        info!("phone pairing: a phone at {} paired with a pairing code", peer.ip());
    } else {
        warn!("phone pairing: refused a pairing code from {} ({})", peer.ip(), res.status().as_u16());
    }
    res
}

/// What a finished pairing hands over.
struct PairingParts<'a> {
    codes: &'a phone_wifi::PairCodes,
    pairing: &'a phone_wifi::Pairing,
    link: &'a phone_link::LinkKey,
    entry_port: Option<u16>,
}

/// The checks both steps share: JSON, a certificate (`tls_unavailable`),
/// TLS (`tls_required`), phones over Wi-Fi on (`phone_wifi_off`). The body
/// and the certificate's SHA-256.
#[allow(clippy::result_large_err)]
fn pairing_request<'a>(
    phone_wifi_on: bool,
    headers: &axum::http::HeaderMap,
    body: &[u8],
    tls_pin: Option<&'a str>,
    via_tls: bool,
) -> Result<(Value, &'a str), axum::response::Response> {
    let json_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"));
    let Some(parsed) = serde_json::from_slice::<Value>(body).ok().filter(|v| json_type && v.is_object()) else {
        return Err(calls_http::api_error(StatusCode::BAD_REQUEST, "bad_request", "send JSON"));
    };
    // No certificate: nothing to bind the exchange to, and no plain way instead.
    let Some(pin) = tls_pin else {
        return Err(calls_http::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "tls_unavailable",
            "Bageo has no TLS certificate for phones; see its log",
        ));
    };
    if !via_tls {
        return Err(calls_http::api_error(StatusCode::BAD_REQUEST, "tls_required", "pair over https://"));
    }
    if !phone_wifi_on {
        return Err(calls_http::api_error(StatusCode::CONFLICT, "phone_wifi_off", "phones over Wi-Fi are turned off"));
    }
    Ok((parsed, pin))
}

/// A refused try: `too_many_tries` (HTTP 429), `no_code`, `wrong_code`,
/// `no_session` (HTTP 403), `unavailable` (HTTP 503).
fn pairing_error(e: phone_wifi::ClaimError) -> axum::response::Response {
    let (status, words) = match e {
        phone_wifi::ClaimError::TooMany => (StatusCode::TOO_MANY_REQUESTS, "too many wrong pairing codes; try again in a minute"),
        phone_wifi::ClaimError::NoCode => (StatusCode::FORBIDDEN, "no pairing code in use; make a new one in the console"),
        phone_wifi::ClaimError::Wrong => (StatusCode::FORBIDDEN, "wrong pairing code"),
        phone_wifi::ClaimError::NoSession => (StatusCode::FORBIDDEN, "this pairing try has ended; start again"),
        phone_wifi::ClaimError::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "no random numbers from the system; try again"),
    };
    calls_http::api_error(status, e.code(), words)
}

/// [`phone_pairing_start`]'s answer.
#[allow(clippy::too_many_arguments)]
fn pairing_start_answer(
    phone_wifi_on: bool,
    headers: &axum::http::HeaderMap,
    body: &[u8],
    from: std::net::IpAddr,
    codes: &phone_wifi::PairCodes,
    tls_pin: Option<&str>,
    via_tls: bool,
    now: std::time::Instant,
) -> axum::response::Response {
    let (parsed, pin) = match pairing_request(phone_wifi_on, headers, body, tls_pin, via_tls) {
        Ok(v) => v,
        Err(res) => return res,
    };
    // A point on the curve, not the point at infinity; anything else is refused before any work.
    let Some(pa) = parsed
        .get("pA")
        .and_then(Value::as_str)
        .and_then(pair_v2::hex_decode)
        .and_then(|b| pair_v2::decode_point(&b))
    else {
        return calls_http::api_error(StatusCode::BAD_REQUEST, "bad_request", "send JSON with pA, a P-256 point");
    };
    match codes.start(&pa, pin, from, now) {
        Ok((session, pb)) => Json(json!({"ok": true, "session": session, "pB": pair_v2::hex(&pb)})).into_response(),
        Err(e) => pairing_error(e),
    }
}

/// [`phone_pairing_finish`]'s answer.
#[allow(clippy::too_many_arguments)]
fn pairing_finish_answer(
    phone_wifi_on: bool,
    headers: &axum::http::HeaderMap,
    body: &[u8],
    from: std::net::IpAddr,
    parts: PairingParts<'_>,
    tls_pin: Option<&str>,
    via_tls: bool,
    now: std::time::Instant,
) -> axum::response::Response {
    let (parsed, pin) = match pairing_request(phone_wifi_on, headers, body, tls_pin, via_tls) {
        Ok(v) => v,
        Err(res) => return res,
    };
    let session = parsed
        .get("session")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let phone_confirm = parsed
        .get("cA")
        .and_then(Value::as_str)
        .and_then(pair_v2::hex_decode)
        .filter(|b| b.len() == pair_v2::MAC_LEN);
    let (Some(session), Some(phone_confirm)) = (session, phone_confirm) else {
        return calls_http::api_error(StatusCode::BAD_REQUEST, "bad_request", "send JSON with session and cA");
    };
    // Over the certificate the start came over (the one in the exchange), or a wrong try.
    match parts.codes.finish(session, &phone_confirm, pin, from, now) {
        Ok(paired) => {
            // The keys only now, after cA: the link key too, so the phone then
            // checks this agent on every connection, as one paired over USB.
            let mut body = json!({
                "ok": true,
                "cB": pair_v2::hex(&paired.host_confirm),
                "token": parts.pairing.key(),
                "link_key": parts.link.key(),
                "path": "/ws",
                "wss": true,
            });
            if let Some(port) = parts.entry_port {
                body["ws_port"] = json!(port);
            }
            Json(body).into_response()
        }
        Err(e) => pairing_error(e),
    }
}

/// Phone Wi-Fi (setting `phone_wifi`, re-read every 2 s): while the agent
/// listens on this computer only, a second listener on all addresses at
/// `PHONE_WIFI_PORT` that serves only `/ws` ([`wifi_entry_gate`]). Turning the
/// setting off closes it and drops the phones on Wi-Fi. Not in a container.
fn spawn_phone_wifi(state: AppState, main_addr: SocketAddr) {
    if settings_store::in_container() {
        info!("phone Wi-Fi: no Wi-Fi entry inside a container (see docker-compose.yml)");
        return;
    }
    let port = state.settings.phone_wifi_port;
    let own_entry = main_addr.ip().is_loopback() && port != 0 && port != main_addr.port();
    tokio::spawn(async move {
        let mut running: Option<(tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<()>)> = None;
        let mut was_on = state.settings_store.snapshot().phone_wifi;
        let mut retry_at: Option<tokio::time::Instant> = None;
        loop {
            let prev_port = phone_wifi::entry_port();
            let on = state.settings_store.snapshot().phone_wifi;
            let switched = was_on != on;
            if was_on && !on {
                info!("phone Wi-Fi: turned off");
                phone_wifi::pairing().kick();
            }
            was_on = on;
            if running.as_ref().is_some_and(|(_, task)| task.is_finished()) {
                running = None;
                phone_wifi::set_entry_port(0);
            }
            if own_entry && on && running.is_none() && retry_at.is_none_or(|t| tokio::time::Instant::now() >= t) {
                match tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).await {
                    Ok(listener) => {
                        let app = wifi_entry_gate(
                            Router::new().route("/ws", get(wifi_entry_ws)).with_state(state.clone()),
                            state.settings.device_token.clone(),
                        )
                        // Pairing codes need no key (they are how a phone gets one).
                        .merge(
                            Router::new()
                                .route(PAIRING_START_PATH, post(phone_pairing_start))
                                .route(PAIRING_FINISH_PATH, post(phone_pairing_finish))
                                .route(PAIRING_CLAIM_PATH, phone_pairing_old_route())
                                .with_state(state.clone()),
                        );
                        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
                        let tls = wifi_tls::current();
                        // Without a certificate plain ws:// is not offered instead:
                        // the entry then lets nobody in (unless PHONE_WIFI_ALLOW_PLAIN).
                        let require_tls = wifi_tls::tls_only();
                        if tls.is_none() && require_tls {
                            error!("phone Wi-Fi: no TLS certificate, so phones cannot connect over Wi-Fi (see the TLS error above)");
                        }
                        let task = tokio::spawn(async move {
                            // Open until Bageo ends, also while it closes for its own update.
                            let served = wifi_tls::serve_dual(listener, app, tls, require_tls, async {
                                tokio::select! {
                                    _ = stopped => {}
                                    _ = update_program::gone() => {}
                                }
                            })
                            .await;
                            if let Err(e) = served {
                                warn!("phone Wi-Fi: the Wi-Fi entry stopped ({e})");
                            }
                        });
                        phone_wifi::set_entry_port(port);
                        retry_at = None;
                        running = Some((stop, task));
                        info!("phone Wi-Fi: phones paired over USB can connect on port {port}");
                    }
                    Err(e) => {
                        warn!("phone Wi-Fi: cannot listen on port {port} ({e}); PHONE_WIFI_PORT picks another port. Trying again in 60 s");
                        retry_at = Some(tokio::time::Instant::now() + Duration::from_secs(60));
                    }
                }
            } else if !on {
                retry_at = None;
                if let Some((stop, _)) = running.take() {
                    let _ = stop.send(());
                    phone_wifi::set_entry_port(0);
                    info!("phone Wi-Fi: Wi-Fi entry closed");
                }
            }
            if switched || phone_wifi::entry_port() != prev_port {
                phone_wifi::pairing().notify_refresh();
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

/// Permanent redirect to the web console.
async fn redirect_to_calls() -> Redirect {
    Redirect::permanent("/calls/")
}

/// How long records are kept, for /health: retention_days, and the older
/// name calls_retention_days (same value) that other tools still read.
fn health_retention(rt: &settings_store::RuntimeSettings) -> [(&'static str, Value); 2] {
    [("retention_days", json!(rt.retention_days)), ("calls_retention_days", json!(rt.retention_days))]
}

/// What the console's "Ready?" list still asks for, for /health `setup_missing`.
/// Bageo Status shows yellow while this is not empty. Phones are not here:
/// /health already counts the connected ones.
fn setup_missing(rt: &RuntimeSettings, eff: &Settings) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !rt.gemini_live_enabled {
        out.push("ai_off");
    }
    if !rt.gemini_key_set() {
        out.push("gemini_key");
    }
    if rt.owner_name.trim().is_empty() {
        out.push("owner_name");
    }
    if !notify_configured(eff) {
        out.push("notify");
    }
    if summary::summary_endpoint(eff).is_none() {
        out.push("summary");
    }
    out
}

/// Which build this is: the short git commit (`-dirty` with uncommitted
/// changes), else the `BAGEO_BUILD_ID` given at build time, else `unknown`
/// (`build.rs`). The version number alone stays the same between releases.
const BUILD_ID: &str = env!("BAGEO_BUILD");

// The rules for the build id live in `build.rs`; its tests run with these.
#[cfg(test)]
#[path = "../build.rs"]
mod build_id_rules;

/// Who gets the full `/health` JSON (phone serials, caller numbers of calls in
/// progress, folder paths, prompts): with a console password set, a request that
/// carries it or a console sign-in; with none set, nobody but the phone app's
/// own console ([`lan::InApp`]). Everyone else gets only that the agent is up
/// and which build runs.
fn health_full_allowed(password_set: bool, token_ok: bool, in_app: bool) -> bool {
    if password_set {
        token_ok
    } else {
        in_app
    }
}

async fn health(
    State(state): State<AppState>,
    ext: axum::http::Extensions,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    // Anyone else only learns that the agent is up (enough for monitors), and
    // which build runs: the version and the build id are the same kind of fact
    // (the public source's release and commit), and a monitor needs them to
    // tell builds apart. Whether a call is going on, how many phones are
    // connected and the rest need the password. The web console reads the full
    // answer from `GET /calls/api/health`, which has the console's own check.
    let password_set = !settings_store::active_ui_token(&state.settings.calls_ui_token).is_empty();
    let token_ok = calls_http::token_ok_parts(&state.settings, &headers, q.get("token").map(String::as_str));
    if !health_full_allowed(password_set, token_ok, lan::in_app(&ext)) {
        return Json(json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "build": BUILD_ID,
        }));
    }
    Json(health_full(&state).await)
}

/// `GET /calls/api/health`: the full health JSON for the web console, behind
/// the console's password like its other API routes.
async fn console_health(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> axum::response::Response {
    if !calls_http::token_ok_parts(&state.settings, &headers, q.get("token").map(String::as_str)) {
        return calls_http::unauthorized();
    }
    Json(health_full(&state).await).into_response()
}

/// The full health JSON, shared by `/health` (for who may see it) and the
/// console's `/calls/api/health`.
async fn health_full(state: &AppState) -> Value {
    // Effective view: env base + runtime overrides, so the health JSON shows
    // what a call starting right now would actually use.
    let rt = state.settings_store.snapshot();
    let eff = rt.effective(&state.settings);
    let s = &eff;
    let mut body = serde_json::Map::new();
    body.insert("ok".into(), json!(true));
    body.insert("latency_build".into(), json!(state.latency_build));
    body.insert(
        "ivr_menu_full_preloaded".into(),
        json!(state.ivr_menu_full_pcm.len()),
    );
    body.insert("ai_live_enabled".into(), json!(rt.ai_live_enabled));
    body.insert(
        "ai_live_ready".into(),
        json!(rt.ai_live_enabled && !rt.openrouter_api_key.trim().is_empty()),
    );
    {
        // Effective TRTC (env + UI overrides), same as a call starting now.
        let t = s.trtc();
        body.insert("trtc_ai_enabled".into(), json!(t.ai_enabled));
        body.insert("trtc_configured".into(), json!(t.configured()));
        body.insert("trtc_transfer_ready".into(), json!(t.transfer_ready()));
        body.insert("trtc_cloud_api_ready".into(), json!(t.cloud_api_ready()));
        body.insert("trtc_bridge_enabled".into(), json!(t.bridge_enabled));
        body.insert(
            "trtc_sdk_app_id".into(),
            json!(if t.sdk_app_id > 0 { t.sdk_app_id } else { 0 }),
        );
        // Never expose secret_key / UserSig / LLM·TTS JSON.
        body.insert(
            "trtc_usersig_ok".into(),
            json!(t
                .configured()
                .then(|| t.gen_user_sig("healthcheck").is_ok())
                .unwrap_or(false)),
        );
        let bridge_probe = trtc_bridge::probe_bridge_health(&t, &state.http).await;
        body.insert("trtc_bridge_ready".into(), json!(bridge_probe.ready));
        // Sidecar chromium_join / joined_sessions — false until real enterRoom.
        body.insert("media_bridge_live".into(), json!(bridge_probe.media_live));
    }
    body.insert("shaming_enabled".into(), json!(rt.shaming_enabled));
    // Spam deny/blocklist gating removed from call path; fields kept for UI compat (always report inactive gate).
    body.insert("spam_deny_gating".into(), json!(false));
    body.insert("spam_blocklist_len".into(), json!(0));
    body.insert("spam_ai_filter_enabled".into(), json!(false));
    body.insert("spam_keywords_len".into(), json!(0));
    body.insert("spam_keywords_custom".into(), json!(false));
    // Outbound confirm→dial allow-list (not inbound spam).
    body.insert(
        "callback_whitelist_len".into(),
        json!(rt.callback_whitelist.len()),
    );
    body.insert("agent_mode".into(), json!(s.agent_mode.as_str()));
    body.insert("ivr_mode".into(), json!(s.agent_mode.is_transfer()));
    body.insert("ivr_loop".into(), json!(s.ivr_loop));
    body.insert("transfer_prompt".into(), json!(s.transfer_prompt));
    body.insert("ivr_prompt_text".into(), json!(s.ivr_prompt_text));
    body.insert("transfer_prompt_text".into(), json!(s.ivr_prompt_text));
    body.insert(
        "transfer_dtmf_trigger".into(),
        json!(s.transfer_dtmf_trigger.to_string()),
    );
    body.insert(
        "ivr_dtmf_voicemail".into(),
        json!(s.ivr_dtmf_voicemail.to_string()),
    );
    body.insert("ivr_dtmf_end".into(), json!(s.ivr_dtmf_end));
    body.insert("ivr_goodbye_text".into(), json!(s.ivr_goodbye_text));
    body.insert("ivr_dtmf1_wait_text".into(), json!(s.ivr_dtmf1_wait_text));
    body.insert(
        "ivr_voicemail_stub_text".into(),
        json!(s.ivr_voicemail_stub_text),
    );
    body.insert("ivr_reprompt_ms".into(), json!(s.ivr_reprompt_ms));
    body.insert("ivr_dtmf_wait_ms".into(), json!(s.ivr_reprompt_ms));
    body.insert("voicemail_enabled".into(), json!(true));
    body.insert("ivr_vm_intro_wav".into(), json!(s.ivr_vm_intro_wav));
    body.insert("ivr_vm_confirm_wav".into(), json!(s.ivr_vm_confirm_wav));
    body.insert(
        "ivr_vm_intro_wav_loaded".into(),
        json!(state.ivr_vm_intro_pcm.is_some()),
    );
    body.insert(
        "ivr_vm_confirm_wav_loaded".into(),
        json!(state.ivr_vm_confirm_pcm.is_some()),
    );
    body.insert(
        "ivr_vm_wavs_optional_piper".into(),
        json!(state.ivr_vm_intro_pcm.is_none() || state.ivr_vm_confirm_pcm.is_none()),
    );
    body.insert("vm_max_ms".into(), json!(s.vm_max_ms));
    body.insert("vm_silence_ms".into(), json!(s.vm_silence_ms));
    body.insert("vm_silence_rms".into(), json!(s.vm_silence_rms));
    body.insert("vm_confirm_wait_ms".into(), json!(s.vm_confirm_wait_ms));
    body.insert("ivr_max_menu_plays".into(), json!(s.ivr_max_menu_plays));
    body.insert("ivr_start_delay_ms".into(), json!(s.ivr_start_delay_ms));
    body.insert(
        "post_greet_ai_delay_ms".into(),
        json!(s.post_greet_ai_delay_ms),
    );
    body.insert(
        "goodbye_hangup_delay_ms".into(),
        json!(s.goodbye_hangup_delay_ms),
    );
    body.insert("ivr_prompt_wavs".into(), json!(s.ivr_prompt_wavs));
    body.insert("ivr_fail_wav".into(), json!(s.ivr_fail_wav));
    body.insert("ivr_goodbye_wav".into(), json!(s.ivr_goodbye_wav));
    body.insert(
        "ivr_reject_unknown_wav".into(),
        json!(s.ivr_reject_unknown_wav),
    );
    body.insert(
        "ivr_reject_unknown_text".into(),
        json!(s.ivr_reject_unknown_text),
    );
    body.insert(
        "ivr_prompt_wav_loaded".into(),
        json!(state.ivr_prompt_loaded()),
    );
    body.insert(
        "ivr_prompt_pcm_bytes".into(),
        json!(state.ivr_prompt_pcm_bytes()),
    );
    body.insert(
        "ivr_prompt_segments".into(),
        json!(state
            .ivr_prompt_segments
            .iter()
            .map(|s| json!({
                "label": s.label,
                "path": s.path.display().to_string(),
                "pcm_bytes": s.pcm.len(),
            }))
            .collect::<Vec<_>>()),
    );
    body.insert(
        "ivr_prompt_segment_count".into(),
        json!(state.ivr_prompt_segments.len()),
    );
    body.insert(
        "ivr_fail_wav_loaded".into(),
        json!(state.ivr_fail_pcm.is_some()),
    );
    body.insert(
        "ivr_fail_pcm_bytes".into(),
        json!(state.ivr_fail_pcm.as_ref().map(|p| p.len()).unwrap_or(0)),
    );
    body.insert(
        "ivr_goodbye_wav_loaded".into(),
        json!(state.ivr_goodbye_pcm.is_some()),
    );
    body.insert(
        "ivr_goodbye_pcm_bytes".into(),
        json!(state.ivr_goodbye_pcm.as_ref().map(|p| p.len()).unwrap_or(0)),
    );
    body.insert(
        "ivr_reject_unknown_wav_loaded".into(),
        json!(state.ivr_reject_unknown_pcm.is_some()),
    );
    body.insert(
        "ivr_reject_unknown_pcm_bytes".into(),
        json!(state
            .ivr_reject_unknown_pcm
            .as_ref()
            .map(|p| p.len())
            .unwrap_or(0)),
    );
    body.insert("ivr_dtmf1_wait_wav".into(), json!(s.ivr_dtmf1_wait_wav));
    body.insert(
        "ivr_dtmf1_wait_wav_loaded".into(),
        json!(state.ivr_dtmf1_wait_pcm.is_some()),
    );
    body.insert(
        "ivr_dtmf1_wait_pcm_bytes".into(),
        json!(state
            .ivr_dtmf1_wait_pcm
            .as_ref()
            .map(|p| p.len())
            .unwrap_or(0)),
    );
    body.insert("ivr_ai_hello_wav".into(), json!(s.ivr_ai_hello_wav));
    body.insert(
        "ivr_ai_hello_wav_loaded".into(),
        json!(state.ivr_ai_hello_pcm.is_some()),
    );
    body.insert("ivr_ai_nudge_wav".into(), json!(s.ivr_ai_nudge_wav));
    body.insert(
        "ivr_ai_nudge_wav_loaded".into(),
        json!(state.ivr_ai_nudge_pcm.is_some()),
    );
    body.insert("transfer_wait_for_remote_voice".into(), json!(false));
    body.insert("wait_for_remote".into(), json!(false));
    body.insert("transfer_voice_ms".into(), json!(s.transfer_voice_ms));
    body.insert(
        "transfer_voice_timeout_ms".into(),
        json!(s.transfer_voice_timeout_ms),
    );
    body.insert("vad_rms_threshold".into(), json!(s.vad_rms_threshold));
    body.insert(
        "transfer_use_hold_music".into(),
        json!(s.transfer_use_hold_music),
    );
    body.insert("transfer_hold_music".into(), json!(s.transfer_hold_music));
    body.insert("hold_music_loaded".into(), json!(state.hold_pcm.is_some()));
    body.insert(
        "hold_pcm_bytes".into(),
        json!(state.hold_pcm.as_ref().map(|p| p.len()).unwrap_or(0)),
    );
    body.insert("llm_provider".into(), json!(s.llm_provider.as_str()));
    body.insert("ollama_url".into(), json!(s.ollama_url));
    body.insert("ollama_model".into(), json!(s.ollama_model));
    body.insert("openrouter_model".into(), json!(s.openrouter_model));
    body.insert("openrouter_base_url".into(), json!(s.openrouter_base_url));
    body.insert(
        "openrouter_api_key_set".into(),
        json!(!s.openrouter_api_key.trim().is_empty()),
    );
    body.insert("piper_url".into(), json!(s.piper_url));
    body.insert("whisper_url".into(), json!(s.whisper_url));
    body.insert("whisper_model".into(), json!(s.whisper_model));
    body.insert("sample_rate".into(), json!(s.sample_rate));
    body.insert("calls_ui".into(), json!("/calls/"));
    body.insert(
        "calls_ui_url".into(),
        json!(settings_store::effective_console_url(s)),
    );
    // The same, under the name the console's own API uses.
    body.insert("console_url".into(), json!(settings_store::effective_console_url(s)));
    body.insert("version".into(), json!(env!("CARGO_PKG_VERSION")));
    body.insert("build".into(), json!(BUILD_ID));
    // The clock notifications and "today" use (set TZ when it is not yours).
    body.insert(
        "local_time".into(),
        json!(chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)),
    );
    body.insert("language".into(), json!(rt.language));
    body.insert("notify_language".into(), json!(rt.notify_lang().code()));
    body.insert("usb_bridge".into(), usb_bridge::status_json());
    // Phones over Wi-Fi: the setting, the port they use (null: none now) and
    // how many are connected so. Never the pairing key.
    body.insert(
        "phone_wifi".into(),
        json!({
            "on": rt.phone_wifi,
            "port": wifi_entry(s, &rt).map(|(_, port)| port),
            "wifi_phones": state.phones.wifi_count(),
        }),
    );
    body.insert("calls_data_dir".into(), json!(s.calls_data_dir));
    body.insert("calls_record".into(), json!(s.calls_record));
    body.insert("calls_record_tts".into(), json!(s.calls_record_tts));
    for (k, v) in health_retention(&rt) {
        body.insert(k.into(), v);
    }
    body.insert(
        "calls_ui_token_set".into(),
        json!(!settings_store::active_ui_token(&s.calls_ui_token).is_empty()),
    );
    body.insert("call_notify".into(), json!(s.call_notify));
    body.insert("call_notify_configured".into(), json!(notify_configured(s)));
    body.insert("setup_missing".into(), json!(setup_missing(&rt, s)));
    // The press-1 summary notification uses the same Apprise/webhook/bot chain as call/VM
    // (`notify_ai_request`). Bot token is NOT required when Apprise gateway is set.
    body.insert(
        "ai_request_notify_ready".into(),
        json!(notify_configured(s)),
    );
    body.insert(
        "notify_primary_backend".into(),
        json!(notify_primary_backend(s)),
    );
    body.insert(
        "notify_gateway_configured".into(),
        json!(!s.notify_gateway_url.trim().is_empty()),
    );
    body.insert(
        "notify_webhook_configured".into(),
        json!(!s.notify_webhook_url.trim().is_empty()),
    );
    // Task cards (confirm / ignore) + inbound poller only — not a gate for press-1 AI text.
    body.insert(
        "telegram_bot_configured".into(),
        json!(!s.telegram_bot_token.trim().is_empty() && !s.telegram_chat_id.trim().is_empty()),
    );
    let control_serials = state.control.connected_serials().await;
    body.insert("control_idle_clients".into(), json!(control_serials.len()));
    body.insert("control_idle_serials".into(), json!(control_serials));
    // Connected phones switched to "normal phone": still in control_idle_*, but the AI
    // does not answer their calls.
    body.insert(
        "normal_mode_serials".into(),
        json!(state.phones.normal_mode_serials()),
    );
    // TRTC AI: caller finished speaking → first AI audio (ms). 0 = no sample yet.
    let n = state.trtc_talk.reply_count.load(Ordering::Relaxed);
    body.insert(
        "ai_reply_latency_last_ms".into(),
        json!(state
            .trtc_talk
            .last_reply_latency_ms
            .load(Ordering::Relaxed)),
    );
    body.insert(
        "ai_reply_latency_avg_ms".into(),
        json!(state.trtc_talk.avg_ms()),
    );
    body.insert("ai_reply_latency_count".into(), json!(n));
    body.insert(
        "ai_reply_latency_last_serial".into(),
        json!(state
            .trtc_talk
            .last_serial
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()),
    );
    // Gemini Live / summary readiness (keys filled in /calls/ settings; never expose secrets).
    let rt = state.settings_store.snapshot();
    body.insert("gemini_live_enabled".into(), json!(rt.gemini_live_enabled));
    body.insert(
        "gemini_live_ready".into(),
        json!(rt.gemini_live_enabled && rt.gemini_key_set()),
    );
    body.insert(
        "gemini_live_model".into(),
        json!(if rt.gemini_live_model.trim().is_empty() {
            gemini_live::default_model().to_string()
        } else {
            rt.gemini_live_model.clone()
        }),
    );
    // The model the last call session really ran on (a per-call fallback may differ).
    if let Some(m) = gemini_live::live_model_effective() {
        body.insert("gemini_live_model_effective".into(), json!(m));
    }
    // Sent only to models that need it (gemini_live::live_thinking_level).
    body.insert(
        "gemini_thinking_level".into(),
        json!(gemini_live::live_thinking_level(&rt.gemini_live_model, &rt.gemini_thinking_level)),
    );
    body.insert("gemini_persona_mode".into(), json!(rt.gemini_persona_mode));
    body.insert(
        "answer_unknown_callers".into(),
        json!(rt.answer_unknown_callers),
    );
    body.insert("persona_stall_spam".into(), json!(rt.persona_stall_spam));
    body.insert("scam_review_without_keywords".into(), json!(rt.scam_review_without_keywords));
    body.insert(
        "persona_stall_max_min".into(),
        json!(rt.persona_stall_max_secs() / 60),
    );
    body.insert(
        "persona_normal_max_min".into(),
        json!(rt.persona_max_secs() / 60),
    );
    body.insert("gemini_stall_model".into(), json!(rt.gemini_stall_model));
    body.insert("gemini_server_vad".into(), json!(rt.gemini_server_vad));
    body.insert("gemini_barge_in".into(), json!(rt.gemini_barge_in));
    body.insert(
        "gemini_voice_name".into(),
        json!(if rt.gemini_voice_name.trim().is_empty() {
            gemini_live::default_voice_name()
        } else {
            rt.gemini_voice_name.trim()
        }),
    );
    body.insert("ambience_kind".into(), json!(rt.ambience_kind));
    body.insert("ambience_level".into(), json!(rt.ambience_level));
    body.insert("blacklist_len".into(), json!(contacts::blacklist_len()));
    body.insert("reject_mode".into(), json!(rt.reject_mode));
    body.insert("reject_voice".into(), json!(voice_preview::reject_voice(&rt)));
    body.insert(
        "reject_clip_ready".into(),
        json!(state
            .previews
            .cached_reject_clip(
                &rt.gemini_live_model,
                voice_preview::reject_voice(&rt),
                rt.lang(),
                state.settings.sample_rate,
            )
            .is_some()),
    );
    body.insert("ambience_beds".into(), json!(state.ambience.loaded()));
    body.insert("answer_ring_ms".into(), json!(rt.answer_ring_ms));
    body.insert("gemini_ring_prewarm".into(), json!(rt.gemini_ring_prewarm));
    body.insert(
        "ring_prewarm_pending".into(),
        json!(state.ring_prewarm.pending()),
    );
    body.insert(
        "device_labels".into(),
        json!(notify::known_devices()
            .into_iter()
            .map(|(id, l)| (id, json!(l)))
            .collect::<serde_json::Map<String, Value>>()),
    );
    let owner_note = rt.owner_status_note();
    body.insert(
        "owner_status_enabled".into(),
        json!(rt.owner_status_enabled),
    );
    body.insert(
        "owner_status_active".into(),
        json!(!owner_note.is_empty()),
    );
    body.insert("owner_status_text".into(), json!(owner_note));
    // Effective view (env SUMMARY_API_KEY + UI override) — same as post-call summarize.
    let summary_ready = summary::summary_endpoint(&eff).is_some();
    body.insert("summary_api_key_set".into(), json!(summary_ready));
    body.insert("summary_ready".into(), json!(summary_ready));
    body.insert(
        "callback_sessions".into(),
        json!(state.control.session_count().await),
    );
    let live = state.calls.live_calls().await;
    body.insert("active_call_count".into(), json!(live.len()));
    body.insert(
        "active_calls".into(),
        json!(live
            .iter()
            .map(|c| json!({
                "id": c.id,
                "status": c.status,
                "caller_id": urgent_call::masked(&c.caller_id),
                "serial": c.serial,
                "started_at": c.started_at,
            }))
            .collect::<Vec<_>>()),
    );
    body.insert("runtime".into(), json!("rust"));
    Value::Object(body)
}

#[derive(Deserialize)]
struct TurnBody {
    text: Option<String>,
}

async fn turn(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    Json(body): Json<TurnBody>,
) -> impl IntoResponse {
    // An old test route: the console password, like the console's own API.
    if !calls_http::token_ok_parts(&state.settings, &headers, q.get("token").map(String::as_str)) {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            Json(json!({"error": "unauthorized", "code": "unauthorized"})),
        );
    }
    if state.settings.agent_mode.is_transfer() {
        let reply = state.settings.ivr_prompt_text.clone();
        return (
            axum::http::StatusCode::OK,
            Json(json!({
                "mode": state.settings.agent_mode.as_str(),
                "transcript": body.text.unwrap_or_default(),
                "reply": reply,
            })),
        );
    }

    let text = body.text.unwrap_or_default().trim().to_string();
    if text.is_empty() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"error": "text required for /v1/turn in llm mode"})),
        );
    }
    match chat(&state.http, &state.settings, &text, &[]).await {
        Ok(reply) => (
            axum::http::StatusCode::OK,
            Json(json!({"mode": "llm", "transcript": text, "reply": reply})),
        ),
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({"error": format!("{e:#}")})),
        ),
    }
}

/// Smoke: IVR WAV (or Piper) prompt + hold-music PCM; confirms transfer/IVR audio path.
async fn transfer_smoke(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> axum::response::Response {
    if !calls_http::token_ok_parts(&state.settings, &headers, q.get("token").map(String::as_str)) {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            Json(json!({"error": "unauthorized", "code": "unauthorized"})),
        )
            .into_response();
    }
    let ivr = state.settings.ivr_prompt_text.clone();
    let (ivr_source, ivr_pcm_bytes) = if state.ivr_prompt_loaded() {
        ("ivr_wav_segments", state.ivr_prompt_pcm_bytes())
    } else {
        let pcm = synthesize_piper(&state.http, &state.settings, &ivr).await;
        ("piper_ivr_fallback", pcm.len())
    };
    let (hold_source, hold_bytes) = if let Some(hold) = state.hold_pcm.as_ref() {
        ("hold_music", hold.len())
    } else {
        let reply = state.settings.transfer_prompt.clone();
        let pcm = synthesize_piper(&state.http, &state.settings, &reply).await;
        ("piper_hold_fallback", pcm.len())
    };
    let fail_bytes = state.ivr_fail_pcm.as_ref().map(|p| p.len()).unwrap_or(0);
    let ok = ivr_pcm_bytes > 0 || hold_bytes > 0;
    let status = if ok {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::BAD_GATEWAY
    };
    (
        status,
        Json(json!({
            "ok": ok,
            "mode": state.settings.agent_mode.as_str(),
            "ivr_mode": state.settings.agent_mode.is_transfer(),
            "ivr_prompt_text": ivr,
            "ivr_prompt_source": ivr_source,
            "ivr_pcm_bytes": ivr_pcm_bytes,
            "ivr_prompt_pcm_bytes": ivr_pcm_bytes,
            "ivr_prompt_segment_count": state.ivr_prompt_segments.len(),
            "ivr_prompt_segments": state
                .ivr_prompt_segments
                .iter()
                .map(|s| s.label.clone())
                .collect::<Vec<_>>(),
            "ivr_fail_pcm_bytes": fail_bytes,
            "ivr_fail_wav_loaded": state.ivr_fail_pcm.is_some(),
            "ivr_goodbye_pcm_bytes": state.ivr_goodbye_pcm.as_ref().map(|p| p.len()).unwrap_or(0),
            "ivr_goodbye_wav_loaded": state.ivr_goodbye_pcm.is_some(),
            "ivr_reject_unknown_pcm_bytes": state.ivr_reject_unknown_pcm.as_ref().map(|p| p.len()).unwrap_or(0),
            "ivr_reject_unknown_wav_loaded": state.ivr_reject_unknown_pcm.is_some(),
            "ivr_max_menu_plays": state.settings.ivr_max_menu_plays,
            "ivr_start_delay_ms": state.settings.ivr_start_delay_ms,
            "post_greet_ai_delay_ms": state.settings.post_greet_ai_delay_ms,
            "goodbye_hangup_delay_ms": state.settings.goodbye_hangup_delay_ms,
            "source": hold_source,
            "pcm_bytes": hold_bytes,
            "sample_rate": state.settings.sample_rate,
            "transfer_hold_music": state.settings.transfer_hold_music,
            "hold_music_loaded": state.hold_pcm.is_some(),
            "transfer_dtmf_trigger": state.settings.transfer_dtmf_trigger.to_string(),
            "ivr_dtmf_end": state.settings.ivr_dtmf_end,
            "piper_url": state.settings.piper_url,
        })),
    )
        .into_response()
}

async fn handle_control_idle_ws(
    state: AppState,
    serial: String,
    sink: WsSink,
    mut stream: PhoneStream,
    link: PhoneLink,
) {
    let mut refreshed = phone_wifi::pairing().refreshed();
    loop {
        let next_msg = if link.trusted && !link.proxied {
            tokio::select! {
                msg = stream.next() => msg,
                changed = refreshed.changed() => {
                    if changed.is_ok() {
                        send_agent_info(&state, &sink, link).await;
                    }
                    continue;
                }
            }
        } else {
            stream.next().await
        };
        let Some(msg) = next_msg else {
            break;
        };
        let msg = match msg {
            Ok(m) => m,
            Err(e) => {
                error!("control ws read error serial={serial}: {e}");
                break;
            }
        };
        match msg {
            Message::Text(t) => {
                let parsed: Value = match serde_json::from_str(&t) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let mtype = parsed.get("type").and_then(|v| v.as_str()).unwrap_or("");
                // Without the link check: pings only (no text message, call event or status).
                if !link.trusted && mtype != "ping" {
                    continue;
                }
                state.phones.touch(&serial);
                match mtype {
                    "place_call_ack" | "place_call_failed" | "outbound_ready" | "call_end" => {
                        state
                            .control
                            .handle_phone_event(&parsed, &state.task_store)
                            .await;
                        // An appointment's call-back: its call on this phone, or its end.
                        appointment_callbacks(&state, &serial, Some(&parsed)).await;
                    }
                    // The standalone app posted a question notice. An old app never
                    // sends this; a mismatched or repeated id is ignored.
                    "local_notice_shown" => {
                        errands::note_phone_notice(&state.errands, &parsed);
                    }
                    // Answer to `send_sms` (appointments: a text to the caller).
                    "send_sms_result" => {
                        state.control.handle_sms_result(&parsed).await;
                    }
                    // The carrier's delivery report for such a text.
                    "send_sms_delivered" => {
                        state.control.handle_sms_delivered(&parsed).await;
                    }
                    // Answer to `calendar_request` (the phone's own calendar).
                    "calendar_result" => {
                        state.control.handle_calendar_result(&serial, &parsed).await;
                    }
                    // Incoming SMS pushed natively by the phone app (standalone or connected).
                    "incoming_sms" => {
                        let ack = embedded::handle_incoming_sms(&state, &serial, &parsed).await;
                        let _ = send_json(&sink, ack).await;
                    }
                    // A second call came in during a call and the phone turned it away.
                    "call_waiting_rejected" => {
                        on_call_waiting_rejected(&state, &serial, &parsed);
                    }
                    "ping" => {
                        let _ = send_json(&sink, json!({"type":"pong"})).await;
                    }
                    // The phone's mode (AI / normal phone) or call state changed.
                    "status" => {
                        // The phone has no call any more: a merged whitelist urgent call is over.
                        if urgent_call::status_ends_owner_call(&parsed)
                            && urgent_call::clear_owner_on_call(&canonical_device_serial(&serial))
                        {
                            info!("Whitelist urgent call: phone idle serial={serial} — owner-on-call mark cleared");
                        }
                        state.phones.on_status(&serial, &parsed);
                        // The hour after the owner's emergency call: the phone dials nothing
                        // for the AI. Ended early: what waited for it is dialed now.
                        if emergency_pause::note_status(&serial, &parsed) == emergency_pause::Change::Resumed {
                            appointment_retry_held(&state).await;
                            errand_tick(&state).await;
                        }
                        if let Some(in_call) = parsed.get("in_call").and_then(|v| v.as_bool()) {
                            appointments::note_phone_in_call(&serial, in_call);
                            if in_call {
                                // A phone on a call keeps Bageo from ending for its update.
                                let _ = update_program::call_arrives();
                            }
                            if !in_call {
                                appointments::clear_phone_incoming(&serial);
                                appointment_retry_held(&state).await;
                            }
                        }
                        sync_normal_mode(&state, &serial).await;
                        state.control.set_calendar(&serial, phone_calendar::Capability::from_msg(&parsed)).await;
                        errands::note_hello_sims(&canonical_device_serial(&serial), &parsed);
                    }
                    // Answer to a web console mode switch (`set_mode`).
                    "set_mode_result" => {
                        state.phones.on_mode_reply(&serial, &parsed);
                        sync_normal_mode(&state, &serial).await;
                    }
                    // After a call: how the track carrying the AI's voice behaved.
                    "uplink_health" => {
                        info!("{}", uplink_health::log_line(&serial, &parsed));
                        let notice = state.phones.on_audio_fit(&serial, &parsed);
                        tell_owner_about_call_audio(&state, &serial, notice);
                    }
                    // Answer to `uplink_fit` (the owner said the caller heard nothing).
                    "uplink_fit_result" => {
                        info!(
                            "uplink fit serial={serial} fit={}",
                            uplink_health::AudioFit::from_msg(&parsed).map_or("?", uplink_health::AudioFit::as_str)
                        );
                        let notice = state.phones.on_audio_fit(&serial, &parsed);
                        tell_owner_about_call_audio(&state, &serial, notice);
                    }
                    // Phone rings (not answered yet): how long to ring, and the AI gets
                    // ready meanwhile (ring once before answering).
                    "incoming" => {
                        // Bageo closing for its own update: this call calls that off and is
                        // answered as always (the phone answers a call it reported even
                        // without a plan). Only once Bageo ends is it left to the phone.
                        if !update_program::call_arrives() {
                            warn!("incoming serial={serial} as Bageo ends for its update: no answer plan");
                            continue;
                        }
                        // Whitelist urgent call dialing / merged on this phone: the merge adds
                        // calls; none of them is a new call for the AI.
                        if urgent_call::owner_on_call(&canonical_device_serial(&serial)) {
                            info!("incoming serial={serial} ignored, owner is on the call (whitelist urgent call) — no AI, no answer plan");
                            continue;
                        }
                        appointments::note_phone_incoming(&serial);
                        appointments::note_phone_in_call(&serial, true);
                        // A new call: what the last one failed with is not this one's. Cleared
                        // before this call's ring prewarm starts, so a failure the prewarm
                        // records while the phone rings is still there at the hangup.
                        forget_ai_fail(&serial);
                        forget_call_live_model(&serial);
                        let caller = extract_caller_id_from_msg(&parsed).unwrap_or_default();
                        note_call_sim_in(&state.settings_store, &serial, &parsed);
                        // A new call on this phone: a blocked call still waiting for its
                        // hello (declined, or its incoming_cancel lost) is over.
                        if let Some(old) = state.reject_pending.take(&serial) {
                            info!(
                                "incoming serial={serial} drops the earlier 拒接號碼 ring caller={}",
                                urgent_call::masked(&old.caller)
                            );
                        }
                        let sample_rate = parsed
                            .get("sample_rate")
                            .and_then(|v| v.as_u64())
                            .filter(|v| (8_000..=48_000).contains(v))
                            .map_or(state.settings.sample_rate, |v| v as u32);
                        let rt = state.settings_store.snapshot();
                        let embedded = crate::config::is_embedded();
                        if embedded || rt.whitelist_mode == "direct" {
                            let sim = call_sim_country(&serial);
                            // Who may be forwarded: the switches under the transfer menu. Our
                            // own calls going out are never declined.
                            let target = match urgent_call::transfer_target_in(&rt, &caller, sim.as_deref(), embedded) {
                                Some(t) if !errands::is_active_outbound_call(state.control.as_ref(), &serial, &caller).await => Some(t),
                                _ => None,
                            };
                            if let Some(t) = target {
                                // The phone's built-in Bageo goes by `standalone_whitelist_action`
                                // only; its forward_number is the urgent call to that number
                                // (the AI answers), never a decline.
                                let how = urgent_call::handling(&rt, t.who, embedded);
                                if how == Some(urgent_call::Handling::RingOwner) {
                                    let _ = send_json(&sink, owner_rings_plan(&caller, &t.name, "whitelist")).await;
                                    info!(
                                        "incoming serial={serial} caller={} ({:?}) standalone whitelist → owner_pickup=true",
                                        urgent_call::masked(&caller),
                                        t.who
                                    );
                                    continue;
                                } else if how == Some(urgent_call::Handling::Decline) {
                                    let decline = state.control.supports_reject(&serial).await;
                                    if whitelist_direct_ready(&rt.whitelist_forward_number, decline) {
                                        record_whitelist_direct_transfer(
                                            &state,
                                            &serial,
                                            &caller,
                                            &t.name,
                                            sample_rate,
                                            &rt,
                                        )
                                        .await;
                                        let _ = send_json(&sink, reject_answer_plan(true)).await;
                                        info!(
                                            "incoming serial={serial} caller={} may be forwarded ({:?}) whitelist_mode=direct → decline, transfer to '{}'",
                                            urgent_call::masked(&caller),
                                            t.who,
                                            urgent_call::masked(&rt.whitelist_forward_number)
                                        );
                                        continue;
                                    }
                                    // Never hang up on a caller to forward: without a number to
                                    // forward to, or a phone that can decline, the AI answers.
                                    warn!(
                                        "incoming serial={serial} caller={} may be forwarded ({:?}) whitelist_mode=direct but the transfer is not ready (number set={}, phone can decline={decline}) → the AI answers",
                                        urgent_call::masked(&caller),
                                        t.who,
                                        !rt.whitelist_forward_number.trim().is_empty()
                                    );
                                }
                            }
                        }
                        // A number without a country code reads as dialled on the SIM that rings.
                        if reject_listed_on_line(&rt, &caller, &serial) {
                            // Blocked number: no Gemini. Decline (`reject_mode` decline and
                            // an app that can): the phone refuses the ringing call, so the
                            // record and the notification are made now. Otherwise pick up at
                            // once: the media hello plays the announcement and notifies.
                            let decline =
                                blocked_number_declined(&rt, &state.control, &serial).await;
                            let record_id = if decline {
                                record_declined_call(&state, &serial, &caller, sample_rate, &rt).await
                            } else {
                                None
                            };
                            state.reject_pending.mark_ring(
                                &serial,
                                RejectRing {
                                    caller: caller.clone(),
                                    declined: decline,
                                    record_id,
                                },
                            );
                            let _ = send_json(&sink, reject_answer_plan(decline)).await;
                            info!(
                                "incoming serial={serial} caller={} on 拒接號碼 → {} (no AI)",
                                urgent_call::masked(&caller),
                                if decline { "decline while ringing" } else { "pick up, announce, hang up" }
                            );
                            continue;
                        }
                        // The phone's built-in Bageo with no AI to answer (no key, AI off):
                        // the phone rings for the owner instead of picking up and hanging up.
                        if embedded
                            && !ai_can_answer(&rt)
                            && cid_route_on_hello(&serial, &caller, rt.answer_unknown_callers, false) == CidRoute::Greet
                        {
                            let name = contacts::lookup(&caller, call_sim_country(&serial).as_deref())
                                .map(|c| c.name)
                                .unwrap_or_default();
                            let _ = send_json(&sink, owner_rings_plan(&caller, &name, AI_UNAVAILABLE)).await;
                            warn!(
                                "incoming serial={serial} caller={} AI cannot answer (on={} key_set={}) → owner_pickup=true",
                                urgent_call::masked(&caller),
                                rt.gemini_live_enabled,
                                rt.gemini_key_set()
                            );
                            continue;
                        }
                        let ring_ms = rt.answer_ring_ms;
                        let calendar = appointments::calendar_of(&state.task_store, &state.control, &serial).await;
                        let prewarm_id =
                            start_ring_prewarm(&state, &serial, &caller, sample_rate, &rt, ring_ms, calendar);
                        let prewarm = prewarm_id.is_some();
                        let _ = send_json(
                            &sink,
                            json!({"type": "answer_plan", "delay_ms": ring_ms, "prewarm": prewarm}),
                        )
                        .await;
                        info!(
                            "incoming serial={serial} caller={} answer_ring_ms={ring_ms} prewarm={prewarm}",
                            urgent_call::masked(&caller)
                        );
                        if let (true, Some(id)) = (embedded, prewarm_id) {
                            watch_ring_prewarm(&state, &sink, &serial, &caller, id, ring_ms);
                        }
                        // The phone's own screens: who rings, until the AI answers.
                        if embedded {
                            live_feed::ring(&serial, &caller, call_sim_country(&serial).as_deref(), u64::from(ring_ms), state.calls.clone());
                        }
                    }
                    "incoming_cancel" => {
                        appointments::clear_phone_incoming(&serial);
                        appointments::note_phone_in_call(&serial, false);
                        state
                            .ring_prewarm
                            .cancel(&serial, None, "call ended before pickup");
                        state.reject_pending.take(&serial);
                        appointment_retry_held(&state).await;
                        live_feed::ring_cancel(&serial, parsed.get("reason").and_then(Value::as_str));
                    }
                    // What the owner typed on the phone to tell the AI during its call.
                    "owner_note" => {
                        live_feed::owner_note(&serial, &parsed);
                    }
                    // The phone closed this call's short label. The web reads it
                    // on the next live poll; scam still shows once more.
                    "label_dismiss" => {
                        let id = parsed.get("call_id").and_then(Value::as_str).unwrap_or("");
                        let tag = parsed.get("tag").and_then(Value::as_str).unwrap_or("");
                        if live_feed::dismiss(id, tag) {
                            info!("label_dismiss serial={serial} tag={tag}");
                        }
                    }
                    other => {
                        info!("control_idle text serial={serial} type={other}");
                    }
                }
            }
            Message::Binary(_) => {}
            Message::Close(_) => break,
            _ => {}
        }
    }
    // Only drop our own sink: if the phone already reconnected, the registry holds
    // the new socket and removing by serial alone would hide a live idle phone.
    state.control.unregister_client_sink(&serial, &sink).await;
    state.phones.disconnected(&serial, &sink);
}

/// Call-backs skip phones in normal-phone mode: keep the dispatcher's list in line.
async fn sync_normal_mode(state: &AppState, serial: &str) {
    let normal = state.phones.mode_of(serial) == Some(calls_http::PhoneMode::Normal);
    state.control.set_normal_mode(serial, normal).await;
}

/// Tell a phone's app where the web console is, for its "Open the web console"
/// button: the address typed in the settings (`public_url`) or, when that is empty,
/// the LAN IP address (some Android phones cannot open `.local` names, so the
/// automatic `bageo.local` address is not used here); left out while it is unknown.
/// `wifi.urls`: where the phone connects once unplugged, with the pairing key
/// ([`phone_wifi`]); empty when phone Wi-Fi is off or there is no LAN address
/// (the phone then forgets the ones it kept). Only on a connection that may
/// have the key ([`PhoneLink::trusted`]) and not through a reverse proxy; the
/// phone keeps what it has when the field is missing. Older apps ignore the message.
async fn send_agent_info(state: &AppState, sink: &WsSink, link: PhoneLink) {
    let rt = state.settings_store.snapshot();
    let eff = rt.effective(&state.settings);
    let base = if eff.public_url.trim().is_empty() {
        settings_store::lan_console_url(&eff)
    } else {
        settings_store::effective_console_url(&eff)
    };
    let mut msg = serde_json::Map::new();
    msg.insert("type".into(), json!("agent_info"));
    msg.insert("agent_version".into(), json!(env!("CARGO_PKG_VERSION")));
    if let Some(url) = calls_http::phone_console_url(&base) {
        msg.insert("console_url".into(), json!(url));
    }
    if link.trusted && !link.proxied {
        let pin = wifi_tls::cert_pin_sha256();
        let urls = agent_info_wifi_urls_pinned(
            wifi_entry(&state.settings, &rt),
            mdns::answer_ip,
            &mdns::parse_name_setting(&rt.mdns_name),
            || phone_wifi::pairing().key(),
            pin.as_deref(),
            // With a certificate only wss:// (PHONE_WIFI_ALLOW_PLAIN adds ws://).
            wifi_tls::tls_only(),
        );
        msg.insert("wifi".into(), json!({ "urls": urls }));
    }
    if msg.len() > 1 {
        let _ = send_json(sink, Value::Object(msg)).await;
    }
}

async fn ws_upgrade(
    ws: WebSocketUpgrade,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    ext: axum::http::Extensions,
    Query(q): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> axum::response::Response {
    phone_ws(ws, peer, &headers, &ext, &q, state)
}

async fn handle_ws(socket: WebSocket, base_state: AppState, mut link: PhoneLink) {
    // Session view of runtime settings: snapshot here, refreshed at call start
    // (hello/ringing). `state.settings` carries the env+runtime merge so all
    // existing helpers keep reading `state.settings.*` unchanged.
    let mut rt: Arc<RuntimeSettings> = base_state.settings_store.snapshot();
    let mut state = base_state.clone();
    state.settings = rt.effective(&base_state.settings);

    let (sink, stream) = socket.split();
    let mut stream: PhoneStream = stream.take_until(until_dropped(link));
    let sink = Arc::new(Mutex::new(sink));

    let mut serial = "unknown".to_string();
    let mut caller_id = String::new();
    let mut sample_rate = state.settings.sample_rate;
    let mut history: Vec<ChatMessage> = Vec::new();
    let mut vad = EnergyVad::new(
        sample_rate,
        state.settings.vad_rms_threshold,
        state.settings.silence_ms,
        state.settings.min_utterance_ms,
        state.settings.max_utterance_ms,
    );
    let busy = Arc::new(Mutex::new(()));
    let mut uplink_bytes: u64 = 0;
    let mut hold_cancel: Option<Arc<AtomicBool>> = None;
    // Cancels in-flight menu/prompt PCM on DTMF barge-in (avoids overlap crackle).
    let prompt_cancel = Arc::new(AtomicBool::new(false));
    // Empty hello CID: wait for ringing/hello caller_id before reject-only.
    let cid_wait_pending = Arc::new(AtomicBool::new(false));
    let mut remote_gate = RemoteVoiceGate::new(
        sample_rate,
        state.settings.vad_rms_threshold,
        state.settings.transfer_voice_ms,
    );
    let mut dtmf = DtmfDecoder::new(sample_rate);
    let ivr_phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
    // After greeting ends → set true to start auto Gemini AI (or VM if Gemini unavailable).
    let arm_auto_ai = Arc::new(AtomicBool::new(false));
    // Wakes the session select so arm_auto_ai is handled without waiting for next PCM frame.
    let auto_ai_wake = Arc::new(Notify::new());
    // Completed greeting plays this session.
    let menu_plays = Arc::new(AtomicU32::new(0));
    let mut hold_started = false;
    let mut deadline: Option<(tokio::time::Instant, DeadlineKind)> = None;
    // After greeting ends, brief DTMF ignore (false keys from residual speech).
    let dtmf_ignore_until: Arc<std::sync::Mutex<Option<tokio::time::Instant>>> =
        Arc::new(std::sync::Mutex::new(None));
    let active_call: ActiveCallSlot = Arc::new(Mutex::new(None));
    let mut call_notified = false;
    // This call's number is on the blocked list (the notification card says so instead of "incoming call").
    let mut call_reject_listed = false;
    // Set when DTMF1 enters TrtcAi; uplink voice clears silence nudge/hangup.
    let mut trtc_ai_heard_voice: Option<Arc<AtomicBool>> = None;
    // Per-call turn timing for reply_latency_ms (caller stop → AI audio).
    let mut trtc_turn: Option<Arc<TrtcTurnTracker>> = None;
    // Gemini Live uplink PCM channel (set while DTMF1 Gemini session runs).
    let mut gemini_uplink_tx: Arc<
        std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>,
    > = Arc::new(std::sync::Mutex::new(None));
    // Live conversation text from Gemini input/output transcription (for the notification).
    let mut gemini_transcript: Arc<std::sync::Mutex<String>> =
        Arc::new(std::sync::Mutex::new(String::new()));
    // ConnectAtAnswer: false until UnmuteAfterGreet (full IVR greet done). Cold start leaves true.
    let mut gemini_audio_open = Arc::new(AtomicBool::new(true));
    // Exact dialogue-open instant used by the absolute first-delivery watchdog.
    let mut gemini_audio_opened_at: GeminiAudioOpenedAt = Arc::new(std::sync::Mutex::new(None));
    // setupComplete (or cold-open) for brief wait at greet end.
    let mut gemini_setup_ready = Arc::new(AtomicBool::new(false));
    // Warm connect failed before unmute → cold-start Gemini (VM only if that also fails).
    let mut gemini_connect_failed = Arc::new(AtomicBool::new(false));
    // True after start_gemini_connect_at_answer spawned a muted session for this call.
    let mut gemini_prewarmed = false;
    // Per-media-call ownership token for spawned Gemini tasks on this WS.
    let mut media_call_guard = MediaCallGuard::inactive();
    // Voicemail (DTMF 2) capture state — recording happens in this loop.
    let mut vm_buf: Vec<u8> = Vec::new();
    let mut vm_rec_started: Option<tokio::time::Instant> = None;
    let mut vm_last_voice: Option<tokio::time::Instant> = None;
    let mut vm_voiced = false;
    let mut vm_saved = false;
    let vm_notified = Arc::new(AtomicBool::new(false));
    // Parsed phone/email from live VM transcription awaiting DTMF 1/2.
    let vm_contact_candidate: Arc<std::sync::Mutex<Option<SpokenContact>>> =
        Arc::new(std::sync::Mutex::new(None));
    // Set by the confirm-prompt task once playback ends → arms the DTMF wait.
    let arm_vm_confirm = Arc::new(AtomicBool::new(false));
    let arm_vm_contact_readback = Arc::new(AtomicBool::new(false));
    // A phone that started the link check must finish it with its hello by then.
    let hello_by = tokio::time::Instant::now() + HELLO_WITHIN;
    // Said once in the log: an unchecked connection's messages are dropped.
    let mut unchecked_dropped = false;

    if send_json(
        &sink,
        json!({
            "type": "ready",
            "sample_rate": sample_rate,
            "agent_mode": state.settings.agent_mode.as_str(),
            "ivr_mode": state.settings.agent_mode.is_transfer(),
        }),
    )
    .await
    .is_err()
    {
        return;
    }

    loop {
        // Product: after period greeting finishes → auto Gemini (no DTMF 1 / no re-menu).
        if arm_auto_ai.swap(false, Ordering::Relaxed) {
            let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
            if phase == IvrPhase::WaitDtmf
                && state.settings.agent_mode.is_transfer()
                && !hold_started
            {
                deadline = None;
                remote_gate.reset();
                info!("IVR auto-AI arm serial={serial} (greeting done → Gemini or VM fallback)");
                enter_gemini_or_voicemail(
                    &sink,
                    &state,
                    &serial,
                    &ivr_phase,
                    &busy,
                    &mut hold_started,
                    &mut hold_cancel,
                    &active_call,
                    &rt,
                    &gemini_transcript,
                    &gemini_uplink_tx,
                    sample_rate,
                    false, // greeting already said "please hold" — skip connect-wait clip
                    &gemini_audio_open,
                    &gemini_audio_opened_at,
                    &gemini_setup_ready,
                    &gemini_connect_failed,
                    &mut gemini_prewarmed,
                    &media_call_guard,
                );
            }
        }
        if arm_vm_contact_readback.swap(false, Ordering::Relaxed) {
            let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
            if phase == IvrPhase::VoicemailContactReadback && state.settings.vm_confirm_wait_ms > 0
            {
                deadline = Some((
                    tokio::time::Instant::now()
                        + Duration::from_millis(state.settings.vm_confirm_wait_ms as u64),
                    DeadlineKind::VmContactReadback,
                ));
                info!(
                    "VM contact readback armed wait_ms={} serial={serial}",
                    state.settings.vm_confirm_wait_ms
                );
            }
        }
        if arm_vm_confirm.swap(false, Ordering::Relaxed) {
            let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
            if phase == IvrPhase::VoicemailConfirm && state.settings.vm_confirm_wait_ms > 0 {
                deadline = Some((
                    tokio::time::Instant::now()
                        + Duration::from_millis(state.settings.vm_confirm_wait_ms as u64),
                    DeadlineKind::VmConfirm,
                ));
                info!(
                    "VM confirm armed wait_ms={} serial={serial}",
                    state.settings.vm_confirm_wait_ms
                );
            }
        }

        let deadline_copy = deadline;
        let timeout_sleep = async move {
            if let Some((d, _)) = deadline_copy {
                tokio::time::sleep_until(d).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::pin!(timeout_sleep);
        let ai_woken = auto_ai_wake.notified();
        tokio::pin!(ai_woken);

        tokio::select! {
            _ = &mut ai_woken => {
                // arm_auto_ai is re-checked at top of next loop iteration.
                continue;
            }
            _ = tokio::time::sleep_until(hello_by), if link.awaiting_hello() => {
                warn!("phone connection closed: the link check was started but no hello came within {}s", HELLO_WITHIN.as_secs());
                break;
            }
            maybe_msg = stream.next() => {
                let Some(msg) = maybe_msg else { break };
                let msg = match msg {
                    Ok(m) => m,
                    Err(e) => {
                        error!("ws read error serial={serial}: {e}");
                        break;
                    }
                };
                // Until the hello finishes a started link check, nothing else is taken.
                if link.awaiting_hello() && !matches!(msg, Message::Text(_) | Message::Ping(_) | Message::Pong(_)) {
                    warn!("phone connection closed: a message before the hello finished the link check");
                    break;
                }
                // A connection that never proved itself (an app without the link
                // check, or anything else that reached this port) is heard on
                // nothing but its control hello and pings: no call, text message
                // or call event comes from it.
                if !link.trusted && !link.awaiting_hello() && !unchecked_may_send(&msg) {
                    if !unchecked_dropped {
                        warn!("phone connection without the link check: its messages other than the control hello and pings are dropped (update the Bageo app)");
                        unchecked_dropped = true;
                    }
                    continue;
                }
                match msg {
                    Message::Text(t) => {
                        let parsed: Value = match serde_json::from_str(&t) {
                            Ok(v) => v,
                            Err(_) if link.awaiting_hello() => {
                                warn!("phone connection closed: not a hello while the link check is open");
                                break;
                            }
                            Err(_) => {
                                let _ = send_json(&sink, json!({"type":"error","message":"invalid json"})).await;
                                continue;
                            }
                        };
                        let mtype = parsed.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        if link.awaiting_hello() && mtype != "hello" {
                            warn!("phone connection closed: {mtype:?} before the hello finished the link check");
                            break;
                        }
                        // While Bageo closes for its own update a call that
                        // begins calls the closing off and is taken as always
                        // (the phone already answered it); only once Bageo
                        // ends is it left to the phone.
                        if call_begins(&parsed) && !update_program::call_arrives() {
                            warn!("phone connection closed: {mtype:?} as Bageo ends for its update");
                            break;
                        }
                        match mtype {
                            "hello" => {
                                // The phone started the link check: its hello must finish it.
                                let checked = link.finish_check(parsed.get("link_proof").and_then(Value::as_str));
                                // A phone on the cable without a working key: hand it the key again.
                                if !link.wifi && !link.verified {
                                    if let Some(s) = parsed.get("serial").and_then(Value::as_str) {
                                        usb_bridge::link_check_missed(&canonical_device_serial(s));
                                    }
                                }
                                if !checked {
                                    warn!("phone hello refused: the link check failed; closing");
                                    break;
                                }
                                let ws_mode = parsed
                                    .get("mode")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let named = parsed
                                    .get("serial")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(&serial)
                                    .to_string();
                                // A phone that passed the check holds its serial: one that did not cannot take it.
                                if !phone_link::may_take(&canonical_device_serial(&named), link.verified, phone_link::holders()) {
                                    warn!("phone hello refused: a checked connection holds that serial and this one skipped the link check");
                                    break;
                                }
                                serial = named;
                                // What a hello says about the phone (its model, SIMs, a call
                                // in progress) is kept only from a trusted connection.
                                if let Some(model) = parsed.get("model").and_then(|v| v.as_str()).filter(|_| link.trusted) {
                                    notify::remember_device(&canonical_device_serial(&serial), model);
                                }
                                if ws_mode == "CONTROL_IDLE" {
                                    // Released when this connection ends.
                                    let _held = link
                                        .verified
                                        .then(|| phone_link::holders().hold(&canonical_device_serial(&serial)));
                                    // One that never proved itself (an app without the link
                                    // check) stays connected but is told nothing to dial, text
                                    // or switch.
                                    state
                                        .control
                                        .register_phone(serial.clone(), sink.clone(), link.trusted)
                                        .await;
                                    // The hello's in_call, when the app sends it, replaces a
                                    // mark that a dropped connection never cleared.
                                    if link.trusted && appointments::note_control_hello(&serial, &parsed) {
                                        appointment_retry_held(&state).await;
                                    }
                                    let fit_notice = state.phones.connected_as(&serial, sink.clone(), &parsed, link.trusted);
                                    tell_owner_about_call_audio(&state, &serial, fit_notice);
                                    state.phones.set_wifi(&serial, link.wifi);
                                    // A phone on this computer without the link check: the console asks for an app update.
                                    state.phones.set_link_checked(&serial, link.verified || link.wifi);
                                    sync_normal_mode(&state, &serial).await;
                                    // An app that lists its SIMs: errands dial from the right one.
                                    if link.trusted {
                                        errands::note_hello_sims(&canonical_device_serial(&serial), &parsed);
                                    }
                                    // Newer apps send texts for the agent (appointments).
                                    state
                                        .control
                                        .set_supports_sms(
                                            &serial,
                                            parsed.get("supports_sms").and_then(Value::as_bool)
                                                == Some(true),
                                        )
                                        .await;
                                    // Newer apps read and write the phone's calendar.
                                    state
                                        .control
                                        .set_calendar(&serial, phone_calendar::Capability::from_msg(&parsed))
                                        .await;
                                    // Newer apps can refuse a ringing call (blocked numbers).
                                    state
                                        .control
                                        .set_supports_reject(
                                            &serial,
                                            parsed.get("supports_reject").and_then(Value::as_bool)
                                                == Some(true),
                                        )
                                        .await;
                                    let _ = send_json(
                                        &sink,
                                        json!({
                                            "type": "hello_ack",
                                            "serial": serial,
                                            "mode": "CONTROL_IDLE",
                                        }),
                                    )
                                    .await;
                                    // Blacklist gating removed: push empty list so phones clear any cached deny list.
                                    if let Err(e) = state
                                        .control
                                        .send_blocklist_sync(&serial, &[])
                                        .await
                                    {
                                        warn!(
                                            "control_idle blocklist clear failed serial={serial}: {e:#}"
                                        );
                                    }
                                    send_agent_info(&state, &sink, link).await;
                                    // The built-in Bageo's live events go on this connection:
                                    // the screens' words, and where a call going on stands.
                                    if link.trusted {
                                        live_feed::bind(state.control.clone());
                                        live_feed::connected(&serial);
                                    }
                                    handle_control_idle_ws(state, serial, sink, stream, link).await;
                                    return;
                                }
                                // Whitelist urgent call dialing / merged on this phone: a new media
                                // connection is one of the calls the merge made. No Gemini, no
                                // speech, no hangup: read it until it closes.
                                if urgent_call::owner_on_call(&canonical_device_serial(&serial)) {
                                    info!(
                                        "session hello serial={serial} ignored, owner is on the call (whitelist urgent call) — no AI, no speech, no hangup"
                                    );
                                    while let Some(m) = stream.next().await {
                                        if m.is_err() {
                                            break;
                                        }
                                    }
                                    info!("ignored media connection closed serial={serial}");
                                    return;
                                }
                                media_call_guard = media_call_guard.next().await;
                                urgent_call::clear_takeover(&canonical_device_serial(&serial));
                                // New media call: reset DTMF1 latch. Only leave TRTC if a stale
                                // TaskId remains (do not thrash open_session on every hello).
                                hold_started = false;
                                trtc_ai_heard_voice = None;
                                trtc_turn = None;
                                stop_hold_loop(&mut hold_cancel);
                                // A media WS may carry another logical call. Replace every Gemini
                                // gate/channel so an old prewarm task cannot mark the new call ready,
                                // failed, open, or clear its uplink sender during rapid recall.
                                gemini_prewarmed = false;
                                gemini_audio_open = Arc::new(AtomicBool::new(true));
                                gemini_audio_opened_at = Arc::new(std::sync::Mutex::new(None));
                                gemini_setup_ready = Arc::new(AtomicBool::new(false));
                                gemini_connect_failed = Arc::new(AtomicBool::new(false));
                                gemini_uplink_tx = Arc::new(std::sync::Mutex::new(None));
                                gemini_transcript =
                                    Arc::new(std::sync::Mutex::new(String::new()));
                                if trtc_bridge::peek_ai_task_id(&serial).is_some() {
                                    warn!(
                                        "session hello cleanup serial={serial} (stale TRTC TaskId)"
                                    );
                                    trtc_bridge::make_bridge(
                                        &state.settings.trtc(),
                                        state.http.clone(),
                                    )
                                    .leave(&serial, "session_hello_cleanup");
                                }
                                *ivr_phase.lock().unwrap_or_else(|e| e.into_inner()) =
                                    IvrPhase::WaitDtmf;
                                if active_call.lock().await.is_none() {
                                    call_notified = false;
                                    call_reject_listed = false;
                                    vm_saved = false;
                                    vm_notified.store(false, Ordering::Relaxed);
                                    caller_id = extract_caller_id_from_msg(&parsed).unwrap_or_default();
                                } else if let Some(c) = extract_caller_id_from_msg(&parsed) {
                                    caller_id = c;
                                }
                                note_call_sim_in(&state.settings_store, &serial, &parsed);
                                if let Some(sr) = parsed.get("sample_rate").and_then(|v| v.as_u64()) {
                                    sample_rate = sr as u32;
                                    vad = EnergyVad::new(
                                        sample_rate,
                                        state.settings.vad_rms_threshold,
                                        state.settings.silence_ms,
                                        state.settings.min_utterance_ms,
                                        state.settings.max_utterance_ms,
                                    );
                                    remote_gate = RemoteVoiceGate::new(
                                        sample_rate,
                                        state.settings.vad_rms_threshold,
                                        state.settings.transfer_voice_ms,
                                    );
                                    dtmf.set_sample_rate(sample_rate);
                                }
                                // Hot-swap boundary: refresh runtime settings at call start.
                                rt = base_state.settings_store.snapshot();
                                state.settings = rt.effective(&base_state.settings);
                                // t0 for answer/OFFHOOK-equivalent (media hello). All
                                // hello_to_*_ms IVR logs share this wall reference.
                                let session_hello_t0_ms = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis())
                                    .unwrap_or(0);
                                info!(
                                    "session hello serial={serial} caller={} mode={} ivr_prompt={:?} ivr_loop={} t0_unix_ms={session_hello_t0_ms}",
                                    urgent_call::masked(&caller_id),
                                    state.settings.agent_mode.as_str(),
                                    state.settings.ivr_prompt_text,
                                    state.settings.ivr_loop
                                );
                                agent_dbg(
                                    "main.rs:hello",
                                    "session_hello",
                                    "A",
                                    json!({
                                        "serial": serial,
                                        "sample_rate": state.settings.sample_rate,
                                        "mode": state.settings.agent_mode.as_str(),
                                        "pcm_codec": "s16le_raw_no_opus",
                                    }),
                                );
                                // Active outbound calls (appointment callbacks, errands, to-do
                                // callbacks) must be recognized BEFORE incoming reject-list /
                                // ring-prewarm logic runs. The hello's direction is what the
                                // script hand-off reads.
                                appointments::note_hello_gate(&serial, &parsed);
                                let is_outbound =
                                    hello_is_outbound(&state, &serial, &caller_id, &parsed).await;
                                // Blocked numbers: this number, or the phone's ringing call was on
                                // it (the hello may come before Telecom publishes the CID).
                                let rang_listed = if is_outbound {
                                    let _ = state.reject_pending.take(&serial);
                                    None
                                } else {
                                    state.reject_pending.take_for_hello(&serial, &caller_id)
                                };
                                if !is_outbound && caller_id.trim().is_empty() {
                                    if let Some(c) = rang_listed
                                        .as_ref()
                                        .map(|r| r.caller.as_str())
                                        .filter(|c| !c.trim().is_empty())
                                    {
                                        caller_id = c.to_string();
                                    }
                                }
                                let hello_plan = plan_hello_routing(
                                    &serial,
                                    &caller_id,
                                    rt.answer_unknown_callers,
                                    is_outbound,
                                    || {
                                        rang_listed.is_some()
                                            || reject_listed_on_line(&rt, &caller_id, &serial)
                                    },
                                );
                                let reject_listed = hello_plan.reject_listed;
                                call_reject_listed = reject_listed;
                                // Declined while it rang, picked up anyway (the app said it
                                // can decline, then did not): the caller gets the
                                // announcement and the record written at the decline goes
                                // on. Its "declined" notification was wrong: the usual one
                                // below says what happened.
                                if let Some(ring) = rang_listed.as_ref().filter(|r| r.declined) {
                                    base_state
                                        .incoming_notify_dedup
                                        .release(&serial, &ring.caller)
                                        .await;
                                    info!(
                                        "declined 拒接號碼 picked up anyway serial={serial} caller={} record={:?} → announcement",
                                        urgent_call::masked(&caller_id),
                                        ring.record_id
                                    );
                                    if let Some(id) = ring.record_id.as_deref() {
                                        let free = active_call.lock().await.is_none();
                                        if free {
                                            if let Some(call) = state
                                                .calls
                                                .resume(id, &["reject_list_declined", "ended"])
                                                .await
                                            {
                                                *active_call.lock().await = Some(call);
                                                state
                                                    .call_reattach
                                                    .mark_live(&serial, &caller_id, id, active_call.clone())
                                                    .await;
                                            }
                                        }
                                    }
                                }
                                let ensured = ensure_active_call(
                                    &state,
                                    &active_call,
                                    &serial,
                                    &caller_id,
                                    sample_rate,
                                    "active",
                                )
                                .await;
                                if let Some(c) = active_call.lock().await.as_mut() {
                                    c.set_sim(call_sim_country(&serial), call_sim_sub_id(&serial));
                                }
                                if ensured == EnsureCall::Reattached {
                                    info!(
                                        "session hello reattached existing call_id serial={serial} caller={}",
                                        urgent_call::masked(&caller_id)
                                    );
                                }
                                if !call_notified {
                                    call_notified = true;
                                    let dedup = base_state.incoming_notify_dedup.clone();
                                    let caller = caller_id.clone();
                                    let ser = serial.clone();
                                    let notice = ring_notice(&state, call_reject_listed, &ser, &caller).await;
                                    if notice == errands::CallNotice::Silent {
                                        info!("call notify skipped (redial try after the first) serial={ser} caller={}", urgent_call::masked(&caller));
                                    } else if dedup.claim(&ser, &caller).await {
                                        let http = state.http.clone();
                                        // Fresh snapshot: honor hot-swapped call_notify + gateway URL.
                                        let settings = {
                                            let snap = base_state.settings_store.snapshot();
                                            snap.effective(&base_state.settings)
                                        };
                                        let dedup_for_task = dedup.clone();
                                        let rejected = call_reject_listed;
                                        let reject_note =
                                            reject_reason_on_line(&rt, &caller_id, &serial).unwrap_or_default();
                                        tokio::spawn(async move {
                                            let ok = if rejected {
                                                notify_rejected_call(
                                                    &http, &settings, &caller, &ser, &reject_note, false,
                                                )
                                                .await
                                            } else if notice == errands::CallNotice::Outgoing {
                                                notify_outgoing_call(&http, &settings, &caller, &ser)
                                                    .await
                                            } else {
                                                notify_incoming_call(&http, &settings, &caller, &ser)
                                                    .await
                                            };
                                            let what = if notice == errands::CallNotice::Outgoing { "outgoing" } else { "incoming" };
                                            if ok {
                                                info!(
                                                    "{what} call notify ok serial={ser} caller={}",
                                                    urgent_call::masked(&caller)
                                                );
                                            } else {
                                                dedup_for_task.release(&ser, &caller).await;
                                                warn!(
                                                    "{what} call notify FAILED serial={ser} caller={} call_notify={} gateway_set={}",
                                                    urgent_call::masked(&caller),
                                                    settings.call_notify,
                                                    !settings.notify_gateway_url.trim().is_empty()
                                                );
                                            }
                                        });
                                    } else {
                                        info!(
                                            "incoming call notify dedup serial={ser} caller={} window_s={}",
                                            urgent_call::masked(&caller),
                                            INCOMING_NOTIFY_DEDUP_WINDOW.as_secs()
                                        );
                                    }
                                }
                                let _ = send_json(
                                    &sink,
                                    json!({
                                        "type": "hello_ack",
                                        "serial": serial,
                                        "caller_id": caller_id,
                                        "sample_rate": sample_rate,
                                        "agent_mode": state.settings.agent_mode.as_str(),
                                        "ivr_mode": true,
                                        "ivr_loop": state.settings.ivr_loop,
                                        "ivr_prompt_text": state.settings.ivr_prompt_text,
                                        "transfer_dtmf_trigger": state.settings.transfer_dtmf_trigger.to_string(),
                                        "ivr_dtmf_voicemail": state.settings.ivr_dtmf_voicemail.to_string(),
                                        "ivr_dtmf_end": state.settings.ivr_dtmf_end,
                                        "ivr_reprompt_ms": state.settings.ivr_reprompt_ms,
                                        "ivr_max_menu_plays": state.settings.ivr_max_menu_plays,
                                        "ivr_start_delay_ms": state.settings.ivr_start_delay_ms,
                                        "post_greet_ai_delay_ms": state.settings.post_greet_ai_delay_ms,
                                        "goodbye_hangup_delay_ms": state.settings.goodbye_hangup_delay_ms,
                                        "ivr_prompt_wav_loaded": state.ivr_prompt_loaded(),
                                        "ivr_prompt_segment_count": state.ivr_prompt_segments.len(),
                                        "ivr_goodbye_wav_loaded": state.ivr_goodbye_pcm.is_some(),
                                        "ivr_reject_unknown_wav_loaded": state.ivr_reject_unknown_pcm.is_some(),
                                        "transfer_wait_for_remote_voice": false,
                                        "wait_for_remote": false,
                                    }),
                                )
                                .await;

                                // Product: always the agent's period greeting over WS binary
                                // (USB bridge → TYPE_TELEPHONY). Ignore phone local_menu —
                                // old APKs may still send it but MUST NOT skip the agent's stream.
                                if state.settings.agent_mode.is_transfer() {
                                    deadline = None;
                                    menu_plays.store(0, Ordering::Relaxed);
                                    prompt_cancel.store(false, Ordering::Relaxed);
                                    let claimed_local = parsed
                                        .get("local_menu")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(false);
                                    if claimed_local {
                                        info!(
                                            "IVR ignore phone local_menu=true serial={serial} — force agent greeting stream"
                                        );
                                    }
                                    // Hidden tokens: reject WAV only. Empty CID waits (Android late).
                                    // `answer_unknown_callers` on: both answered like a normal call.
                                    // Isolated extra uid (pixel-101xxxx) must not inject greet/reject.
                                    let answer_unknown = rt.answer_unknown_callers;
                                    if answer_unknown && is_unknown_or_hidden_caller(&caller_id) {
                                        info!(
                                            "unknown/hidden caller serial={serial} caller={:?} → answer like a normal call (answer_unknown_callers=on)",
                                            urgent_call::masked(&caller_id)
                                        );
                                    }
                                    match hello_plan.route {
                                        CidRoute::IgnoreIsolated => {
                                            // Park the twin as finished so no later path (DTMF decode of
                                            // overheard audio, legacy menu timeout, auto-AI) can start
                                            // voicemail/AI audio on top of the real session.
                                            cid_wait_pending.store(false, Ordering::SeqCst);
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            deadline = None;
                                            *ivr_phase.lock().unwrap_or_else(|e| e.into_inner()) =
                                                IvrPhase::Done;
                                            info!(
                                                "IVR skip isolated screening serial={serial} caller={:?} → phase Done (no greet/reject/VM/AI inject)",
                                                urgent_call::masked(&caller_id)
                                            );
                                        }
                                        CidRoute::Wait => {
                                            if cid_wait_pending
                                                .compare_exchange(
                                                    false,
                                                    true,
                                                    Ordering::SeqCst,
                                                    Ordering::SeqCst,
                                                )
                                                .is_ok()
                                            {
                                                info!(
                                                    "empty caller_id on hello serial={serial} — wait {}ms for ringing/hello CID before reject",
                                                    EMPTY_CID_WAIT.as_millis()
                                                );
                                                spawn_empty_cid_wait(
                                                    sink.clone(),
                                                    state.clone(),
                                                    serial.clone(),
                                                    ivr_phase.clone(),
                                                    busy.clone(),
                                                    hold_cancel.clone(),
                                                    active_call.clone(),
                                                    prompt_cancel.clone(),
                                                    cid_wait_pending.clone(),
                                                );
                                            }
                                        }
                                        CidRoute::Reject => {
                                            cid_wait_pending.store(false, Ordering::SeqCst);
                                            live_feed::ring_cancel(&serial, Some("rejected"));
                                            info!(
                                                "unknown/private caller serial={serial} caller={:?} → reject WAV + hangup (skip greet/AI)",
                                                urgent_call::masked(&caller_id)
                                            );
                                            if let Some(c) = active_call.lock().await.as_mut() {
                                                c.push_event("reject_unknown_caller");
                                            }
                                            start_unknown_caller_reject(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_cancel,
                                                &active_call,
                                                &prompt_cancel,
                                            )
                                            .await;
                                        }
                                        CidRoute::RejectList => {
                                            cid_wait_pending.store(false, Ordering::SeqCst);
                                            live_feed::ring_cancel(&serial, Some("rejected"));
                                            start_reject_list_announce(
                                                &sink,
                                                &state,
                                                &serial,
                                                &caller_id,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_cancel,
                                                &active_call,
                                                &prompt_cancel,
                                            )
                                            .await;
                                        }
                                        CidRoute::Greet => {
                                            cid_wait_pending.store(false, Ordering::SeqCst);
                                            // The AI answers: the phone's screens follow the call
                                            // (the built-in Bageo only).
                                            if crate::config::is_embedded() {
                                                let opened = active_call.lock().await.as_ref().map(|c| (c.id.clone(), c.started_at.clone()));
                                                if let Some((id, at)) = opened {
                                                    let mode = live_feed::mode_of(is_outbound, &serial, &caller_id);
                                                    live_feed::open(&serial, &id, &at, mode, &caller_id, call_sim_country(&serial).as_deref());
                                                }
                                            }
                                            start_ivr_prompt(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                                &arm_auto_ai,
                                                &auto_ai_wake,
                                                &menu_plays,
                                                &prompt_cancel,
                                                true, // IVR_START_DELAY_MS (hard-capped ≤400ms; not stacked on Android)
                                                Some(dtmf_ignore_until.clone()),
                                            )
                                            .await;
                                            // The session started while the phone rang (「喂？」
                                            // ready), else ConnectAtAnswer: warm Gemini now (silent).
                                            // Active outbound calls never adopt an incoming ring prewarm.
                                            let adopted = if !hello_plan.allow_ring_prewarm {
                                                state.ring_prewarm.cancel(
                                                    &serial,
                                                    None,
                                                    "outbound call",
                                                );
                                                false
                                            } else {
                                                match take_ring_prewarm(
                                                    &state,
                                                    &rt,
                                                    &serial,
                                                    &caller_id,
                                                    sample_rate,
                                                    appointments::calendar_of(&state.task_store, &state.control, &serial).await,
                                                ) {
                                                    Some(pw) => {
                                                        adopt_ring_prewarm(
                                                            pw,
                                                            &sink,
                                                            &state,
                                                            &serial,
                                                            &caller_id,
                                                            &ivr_phase,
                                                            &busy,
                                                            &mut hold_cancel,
                                                            &active_call,
                                                            &mut gemini_transcript,
                                                            &gemini_uplink_tx,
                                                            &mut gemini_audio_open,
                                                            &mut gemini_audio_opened_at,
                                                            &mut gemini_setup_ready,
                                                            &mut gemini_connect_failed,
                                                            &mut gemini_prewarmed,
                                                            &media_call_guard,
                                                        )
                                                        .await
                                                    }
                                                    None => false,
                                                }
                                            };
                                            if !adopted {
                                                start_gemini_connect_at_answer(
                                                    &sink,
                                                    &state,
                                                    &serial,
                                                    &ivr_phase,
                                                    &busy,
                                                    &mut hold_cancel,
                                                    &active_call,
                                                    &rt,
                                                    &gemini_transcript,
                                                    &gemini_uplink_tx,
                                                    sample_rate,
                                                    &gemini_audio_open,
                                                    &gemini_audio_opened_at,
                                                    &gemini_setup_ready,
                                                    &gemini_connect_failed,
                                                    &mut gemini_prewarmed,
                                                    &media_call_guard,
                                                    &caller_id,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            "local_menu_started" => {
                                // Legacy: the agent owns the greeting; ignore phone-local lifecycle.
                                info!(
                                    "IVR local_menu_started ignored serial={serial} (agent greeting path)"
                                );
                            }
                            "local_menu_done" => {
                                // Do not auto-AI here — the end of the agent's start_ivr_prompt arms that.
                                // Prevents double-AI if stale APK still plays local menu.
                                info!(
                                    "IVR local_menu_done ignored serial={serial} (agent greeting owns auto-AI)"
                                );
                            }
                            "local_menu_failed" => {
                                info!(
                                    "IVR local_menu_failed ignored serial={serial} (agent already streaming)"
                                );
                            }
                            "ringing" => {
                                if let Some(s) = parsed.get("serial").and_then(|v| v.as_str()) {
                                    if !s.is_empty() {
                                        // Same rule as the hello: no taking a checked phone's serial.
                                        if !phone_link::may_take(&canonical_device_serial(s), link.verified, phone_link::holders()) {
                                            warn!("phone ringing refused: a checked connection holds that serial and this one skipped the link check");
                                            break;
                                        }
                                        serial = s.to_string();
                                    }
                                }
                                // A blank CID here never wipes the number the hello (or the
                                // blocked number seen while ringing) already gave this call.
                                if let Some(c) = extract_caller_id_from_msg(&parsed)
                                    .filter(|c| !c.trim().is_empty() || caller_id.trim().is_empty())
                                {
                                    caller_id = c;
                                }
                                // Hot-swap boundary: refresh runtime settings at call start.
                                rt = base_state.settings_store.snapshot();
                                state.settings = rt.effective(&base_state.settings);
                                info!("session ringing serial={serial} caller={}", urgent_call::masked(&caller_id));
                                let is_outbound =
                                    hello_is_outbound(&state, &serial, &caller_id, &parsed).await;
                                if !is_outbound && reject_listed_on_line(&rt, &caller_id, &serial) {
                                    call_reject_listed = true;
                                }
                                // Late CID after empty media hello: resolve wait → greet or reject-only.
                                if !caller_id.trim().is_empty()
                                    && cid_wait_pending
                                        .compare_exchange(
                                            true,
                                            false,
                                            Ordering::SeqCst,
                                            Ordering::SeqCst,
                                        )
                                        .is_ok()
                                {
                                    let wait_route = if is_outbound {
                                        CidRoute::Greet
                                    } else {
                                        cid_route_after_wait(
                                            &caller_id,
                                            rt.answer_unknown_callers,
                                            call_reject_listed,
                                        )
                                    };
                                    match wait_route {
                                        CidRoute::Reject => {
                                            live_feed::ring_cancel(&serial, Some("rejected"));
                                            info!(
                                                "late hidden CID on ringing serial={serial} caller={:?} → reject-only",
                                                urgent_call::masked(&caller_id)
                                            );
                                            if let Some(c) = active_call.lock().await.as_mut() {
                                                c.push_event("reject_unknown_caller");
                                            }
                                            start_unknown_caller_reject(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_cancel,
                                                &active_call,
                                                &prompt_cancel,
                                            )
                                            .await;
                                        }
                                        CidRoute::RejectList => {
                                            live_feed::ring_cancel(&serial, Some("rejected"));
                                            info!(
                                                "late CID on ringing serial={serial} caller={:?} → 拒接號碼",
                                                urgent_call::masked(&caller_id)
                                            );
                                            start_reject_list_announce(
                                                &sink,
                                                &state,
                                                &serial,
                                                &caller_id,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_cancel,
                                                &active_call,
                                                &prompt_cancel,
                                            )
                                            .await;
                                        }
                                        CidRoute::Greet => {
                                            info!(
                                                "late visible CID on ringing serial={serial} caller={:?} → period greet",
                                                urgent_call::masked(&caller_id)
                                            );
                                            if crate::config::is_embedded() {
                                                let opened = active_call.lock().await.as_ref().map(|c| (c.id.clone(), c.started_at.clone()));
                                                if let Some((id, at)) = opened {
                                                    let mode = live_feed::mode_of(is_outbound, &serial, &caller_id);
                                                    live_feed::open(&serial, &id, &at, mode, &caller_id, call_sim_country(&serial).as_deref());
                                                }
                                            }
                                            start_ivr_prompt(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                                &arm_auto_ai,
                                                &auto_ai_wake,
                                                &menu_plays,
                                                &prompt_cancel,
                                                true,
                                                Some(dtmf_ignore_until.clone()),
                                            )
                                            .await;
                                            // Active outbound calls never adopt an incoming ring prewarm.
                                            let adopted = if is_outbound {
                                                state.ring_prewarm.cancel(
                                                    &serial,
                                                    None,
                                                    "outbound call",
                                                );
                                                false
                                            } else {
                                                match take_ring_prewarm(
                                                    &state,
                                                    &rt,
                                                    &serial,
                                                    &caller_id,
                                                    sample_rate,
                                                    appointments::calendar_of(&state.task_store, &state.control, &serial).await,
                                                ) {
                                                    Some(pw) => {
                                                        adopt_ring_prewarm(
                                                            pw,
                                                            &sink,
                                                            &state,
                                                            &serial,
                                                            &caller_id,
                                                            &ivr_phase,
                                                            &busy,
                                                            &mut hold_cancel,
                                                            &active_call,
                                                            &mut gemini_transcript,
                                                            &gemini_uplink_tx,
                                                            &mut gemini_audio_open,
                                                            &mut gemini_audio_opened_at,
                                                            &mut gemini_setup_ready,
                                                            &mut gemini_connect_failed,
                                                            &mut gemini_prewarmed,
                                                            &media_call_guard,
                                                        )
                                                        .await
                                                    }
                                                    None => false,
                                                }
                                            };
                                            if !adopted {
                                                start_gemini_connect_at_answer(
                                                    &sink,
                                                    &state,
                                                    &serial,
                                                    &ivr_phase,
                                                    &busy,
                                                    &mut hold_cancel,
                                                    &active_call,
                                                    &rt,
                                                    &gemini_transcript,
                                                    &gemini_uplink_tx,
                                                    sample_rate,
                                                    &gemini_audio_open,
                                                    &gemini_audio_opened_at,
                                                    &gemini_setup_ready,
                                                    &gemini_connect_failed,
                                                    &mut gemini_prewarmed,
                                                    &media_call_guard,
                                                    &caller_id,
                                                );
                                            }
                                        }
                                        other => {
                                            info!(
                                                "late CID ringing ignored serial={serial} route={other:?}"
                                            );
                                        }
                                    }
                                }
                                ensure_active_call(
                                    &state,
                                    &active_call,
                                    &serial,
                                    &caller_id,
                                    sample_rate,
                                    "ringing",
                                )
                                .await;
                                if let Some(c) = active_call.lock().await.as_mut() {
                                    c.set_caller_id(&caller_id);
                                    c.set_status("ringing");
                                    c.push_event("ringing");
                                }
                                if !call_notified {
                                    call_notified = true;
                                    let caller = caller_id.clone();
                                    let ser = serial.clone();
                                    let dedup = base_state.incoming_notify_dedup.clone();
                                    let notice = ring_notice(&state, call_reject_listed, &ser, &caller).await;
                                    if notice == errands::CallNotice::Silent {
                                        info!("call notify skipped (redial try after the first) serial={ser} caller={}", urgent_call::masked(&caller));
                                    } else if dedup.claim(&ser, &caller).await {
                                        let http = state.http.clone();
                                        let settings = {
                                            let snap = base_state.settings_store.snapshot();
                                            snap.effective(&base_state.settings)
                                        };
                                        let dedup_for_task = dedup.clone();
                                        let rejected = call_reject_listed;
                                        let reject_note =
                                            reject_reason_on_line(&rt, &caller_id, &serial).unwrap_or_default();
                                        tokio::spawn(async move {
                                            let ok = if rejected {
                                                notify_rejected_call(
                                                    &http, &settings, &caller, &ser, &reject_note, false,
                                                )
                                                .await
                                            } else if notice == errands::CallNotice::Outgoing {
                                                notify_outgoing_call(&http, &settings, &caller, &ser)
                                                    .await
                                            } else {
                                                notify_incoming_call(&http, &settings, &caller, &ser)
                                                    .await
                                            };
                                            let what = if notice == errands::CallNotice::Outgoing { "outgoing" } else { "incoming" };
                                            if ok {
                                                info!(
                                                    "{what} call notify ok serial={ser} caller={}",
                                                    urgent_call::masked(&caller)
                                                );
                                            } else {
                                                dedup_for_task.release(&ser, &caller).await;
                                                warn!(
                                                    "{what} call notify FAILED serial={ser} caller={} call_notify={} gateway_set={}",
                                                    urgent_call::masked(&caller),
                                                    settings.call_notify,
                                                    !settings.notify_gateway_url.trim().is_empty()
                                                );
                                            }
                                        });
                                    } else {
                                        info!(
                                            "incoming call notify dedup serial={ser} caller={} window_s={}",
                                            urgent_call::masked(&caller),
                                            INCOMING_NOTIFY_DEDUP_WINDOW.as_secs()
                                        );
                                    }
                                }
                                let _ = send_json(
                                    &sink,
                                    json!({"type":"ringing_ack","serial": serial, "caller_id": caller_id}),
                                )
                                .await;
                            }
                            "call_end" => {
                                media_call_guard.invalidate().await;
                                if let Some(c) = parsed.get("caller_id").and_then(|v| v.as_str()) {
                                    if !c.trim().is_empty() {
                                        caller_id = c.to_string();
                                    }
                                }
                                info!("session call_end serial={serial} caller={}", urgent_call::masked(&caller_id));
                                // Capture phase before Done — press-1 AI needs the summary notification.
                                let phase_at_end = *ivr_phase
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                let was_ai_talk = matches!(
                                    phase_at_end,
                                    IvrPhase::LiveAi
                                );
                                // Detect hangup → cut Gemini Live API **immediately** (no extra token burn).
                                if was_ai_talk {
                                    info!(
                                        "hangup detected → tear down Gemini Live API serial={serial} phase={phase_at_end:?}"
                                    );
                                }
                                stop_hold_loop(&mut hold_cancel);
                                prompt_cancel.store(true, Ordering::Relaxed);
                                if let Ok(mut g) = gemini_uplink_tx.lock() {
                                    *g = None; // drop uplink sender → session sees None + cancel
                                }
                                if let Some(c) = active_call.lock().await.as_mut() {
                                    c.set_ai_segment_active(false);
                                }
                                deadline = None;
                                hold_started = false;
                                gemini_prewarmed = false;
                                trtc_ai_heard_voice = None;
                                trtc_turn = None;
                                // Stop TRTC AI / Chromium immediately — do not wait for WS drop
                                // (leftover StartAIConversation burns Tencent voice minutes).
                                let trtc_cfg = state.settings.trtc();
                                if trtc_cfg.configured() || trtc_bridge::peek_ai_task_id(&serial).is_some() {
                                    trtc_bridge::make_bridge(&trtc_cfg, state.http.clone())
                                        .leave(&serial, "remote_call_end");
                                }
                                *ivr_phase.lock().unwrap_or_else(|e| e.into_inner()) =
                                    IvrPhase::Done;
                                if let Some(mut call) = active_call.lock().await.take() {
                                    call.set_caller_id(&caller_id);
                                    state
                                        .call_reattach
                                        .forget(&serial, &caller_id, &call.id)
                                        .await;
                                    if !vm_saved && !vm_buf.is_empty() {
                                        vm_saved = true;
                                        let pcm = std::mem::take(&mut vm_buf);
                                        if state.calls.save_voicemail_wav(&mut call, &pcm).is_some()
                                        {
                                            call.push_event("vm_end_hangup");
                                        }
                                    }
                                    maybe_notify_voicemail(&state, &call, &vm_notified);
                                    if let Some(cause) = disconnect_cause_of(&parsed) {
                                        ended_by::note_disconnect_cause(&serial, cause);
                                    }
                                    call.note_ended(ended_by::LineEnd::PhoneSaid);
                                    let appointment_book = call.appointment_book();
                                    let snap = call.snap();
                                    let _wrap_up = state.calls.wrap_up();
                                    let record = state.calls.finalize(call, "ended").await;
                                    if crate::config::is_embedded() {
                                        live_feed::end(
                                            &serial,
                                            &record.id,
                                            live_feed::end_reason(record.ended_by.as_deref(), &record.events),
                                            record.duration_ms,
                                        );
                                    }
                                    save_reject_list_notes(&state, &record);
                                    // Press-1 Gemini/TRTC: notification with full transcript (brief delay for last STT).
                                    // A persona-mode AI-fail hangup already set phase=Done, but the owner
                                    // still needs a card (else a silent few-second call leaves no notification).
                                    // AI callbacks also finalize state here even if dropped before unmute (400ms settle).
                                    if should_run_ai_call_summary(was_ai_talk, &record.events) || record.went_on {
                                        spawn_ai_talk_tg_summary(
                                            &state,
                                            &record,
                                            gemini_transcript.clone(),
                                            appointment_book,
                                            snap,
                                        );
                                    } else {
                                        state.calls.after_call_done(&record.id).await;
                                    }
                                }
                                // No record (or it was ended above): the phone's screens close the call all the same.
                                live_feed::end(&serial, "", "caller_hangup", 0);
                                clear_call_sim(&serial);
                                urgent_call::clear_takeover(&canonical_device_serial(&serial));
                                caller_id.clear();
                                call_notified = false;
                                call_reject_listed = false;
                                vm_saved = false;
                                vm_notified.store(false, Ordering::Relaxed);
                                vm_buf.clear();
                                let _ = send_json(
                                    &sink,
                                    json!({"type":"call_end_ack","serial": serial}),
                                )
                                .await;
                            }
                            "ping" => {
                                let _ = send_json(&sink, json!({"type":"pong"})).await;
                            }
                            "end_utterance" => {
                                if state.settings.agent_mode.is_transfer() {
                                    info!(
                                        "transfer mode end_utterance serial={serial} uplink_bytes={uplink_bytes} (no STT)"
                                    );
                                    continue;
                                }
                                let pcm = if vad.has_buffered_audio() {
                                    vad.flush()
                                } else {
                                    Vec::new()
                                };
                                if !pcm.is_empty() {
                                    if let Ok(_guard) = busy.try_lock() {
                                        if let Err(e) = handle_utterance(
                                            &sink,
                                            &state,
                                            &pcm,
                                            &mut history,
                                            sample_rate,
                                            &active_call,
                                        )
                                        .await
                                        {
                                            error!("utterance error: {e:#}");
                                            let _ = send_json(
                                                &sink,
                                                json!({"type":"error","message":"utterance error"}),
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }
                            "reset" => {
                                media_call_guard.invalidate().await;
                                urgent_call::clear_takeover(&canonical_device_serial(&serial));
                                history.clear();
                                vad.reset();
                                remote_gate.reset();
                                dtmf.reset();
                                stop_hold_loop(&mut hold_cancel);
                                prompt_cancel.store(true, Ordering::Relaxed);
                                hold_started = false;
                                gemini_prewarmed = false;
                                if let Ok(mut opened_at) = gemini_audio_opened_at.lock() {
                                    *opened_at = Some(tokio::time::Instant::now());
                                }
                                gemini_audio_open.store(true, Ordering::Relaxed);
                                gemini_setup_ready.store(false, Ordering::Relaxed);
                                gemini_connect_failed.store(false, Ordering::Relaxed);
                                arm_auto_ai.store(false, Ordering::Relaxed);
                                menu_plays.store(0, Ordering::Relaxed);
                                *ivr_phase.lock().unwrap_or_else(|e| e.into_inner()) =
                                    IvrPhase::WaitDtmf;
                                uplink_bytes = 0;
                                deadline = None;
                                vm_buf.clear();
                                vm_rec_started = None;
                                vm_last_voice = None;
                                vm_voiced = false;
                                vm_saved = false;
                                vm_notified.store(false, Ordering::Relaxed);
                                arm_vm_confirm.store(false, Ordering::Relaxed);
                                arm_vm_contact_readback.store(false, Ordering::Relaxed);
                                *vm_contact_candidate.lock().unwrap_or_else(|e| e.into_inner()) =
                                    None;
                                let _ = send_json(&sink, json!({"type":"reset_ack"})).await;
                            }
                            // The phone turned a second call away during this one.
                            "call_waiting_rejected" => {
                                on_call_waiting_rejected(&state, &serial, &parsed);
                            }
                            // Whitelist urgent call: how the phone's second call goes.
                            "add_call_result" => {
                                let waited = urgent_call::deliver(&parsed);
                                info!(
                                    "add_call_result serial={serial} id={} status={} reason={} waited={waited}",
                                    parsed.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                                    parsed.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                                    parsed.get("reason").and_then(|v| v.as_str()).unwrap_or("")
                                );
                            }
                            // Standalone phone mode: owner took over the live AI call on this device.
                            "owner_takeover" => {
                                urgent_call::mark_takeover(&canonical_device_serial(&serial));
                                if let Some(uid) = parsed.get("urgent_id").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                                    let _ = urgent_call::deliver(&json!({
                                        "type": "add_call_result",
                                        "id": uid,
                                        "status": "merged",
                                    }));
                                }
                                stop_hold_loop(&mut hold_cancel);
                                prompt_cancel.store(true, Ordering::Relaxed);
                                if let Ok(mut g) = gemini_uplink_tx.lock() {
                                    *g = None;
                                }
                                if let Some(c) = active_call.lock().await.as_mut() {
                                    c.push_event("owner_takeover");
                                }
                                live_feed::took_over(&serial);
                                errands::consent::took_over(&serial);
                                info!("owner_takeover serial={serial} — stopped AI without hangup");
                                let _ = send_json(
                                    &sink,
                                    json!({"type": "owner_takeover_ack", "ok": true, "serial": serial}),
                                )
                                .await;
                            }
                            other => {
                                let _ = send_json(
                                    &sink,
                                    json!({"type":"error","message": format!("unknown type {other}")}),
                                )
                                .await;
                            }
                        }
                    }
                    Message::Binary(bin) => {
                        uplink_bytes += bin.len() as u64;
                        if let Some(c) = active_call.lock().await.as_mut() {
                            c.write_uplink(&bin);
                        }
                        if state.settings.agent_mode.is_transfer() {
                            let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
                            match phase {
                                // Accept DTMF during menu (barge-in) and WaitDtmf.
                                // High-conf single-block emit covers short cellular tones.
                                IvrPhase::WaitDtmf | IvrPhase::PlayPrompt => {
                                    // When media bridge is live, push cellular uplink into TRTC room.
                                    if trtc_bridge::room_media_live(
                                        &trtc_bridge::SoftTrtcBridge::room_id_for(&serial),
                                    ) {
                                        let trtc = state.settings.trtc();
                                        let room =
                                            trtc_bridge::SoftTrtcBridge::room_id_for(&serial);
                                        let http = state.http.clone();
                                        let pcm = bin.clone();
                                        let sr = sample_rate;
                                        tokio::spawn(async move {
                                            let _ = trtc_bridge::push_uplink_http(
                                                &trtc, &http, &room, &pcm, sr,
                                            )
                                            .await;
                                        });
                                    }
                                    // NEVER accept DTMF during PlayPrompt — menu speech
                                    // ("press 1") falsely triggers wait/AI.
                                    if matches!(phase, IvrPhase::PlayPrompt) {
                                        dtmf.reset();
                                        continue;
                                    }
                                    // Post-menu grace: ignore residual echo of menu speech.
                                    {
                                        let mut guard = dtmf_ignore_until
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner());
                                        if let Some(until) = *guard {
                                            if tokio::time::Instant::now() < until {
                                                dtmf.reset();
                                                continue;
                                            }
                                            *guard = None;
                                        }
                                    }
                                    // WaitDtmf: remote keypad only (drop handset echo of leftover audio).
                                    let sidetone = {
                                        let g = active_call.lock().await;
                                        g.as_ref()
                                            .map(|c| c.uplink_is_sidetone(&bin))
                                            .unwrap_or(false)
                                    };
                                    if sidetone {
                                        continue;
                                    }
                                    if let Some(hit) = dtmf.feed(&bin) {
                                        if !hit.is_product_key() {
                                            info!(
                                                "IVR reject non-product DTMF digit={} conf={:.3} purity={:.3} serial={serial}",
                                                log_text::Said(&hit.digit.to_string()), hit.confidence, hit.purity
                                            );
                                            continue;
                                        }
                                        let accept = hit.menu_barge_in_ok();
                                        if !accept {
                                            info!(
                                                "IVR reject structure DTMF digit={} conf={:.3} purity={:.3} high_margin={:.2} phase={phase:?} serial={serial}",
                                                log_text::Said(&hit.digit.to_string()), hit.confidence, hit.purity, hit.high_margin
                                            );
                                            continue;
                                        }
                                        let hold_key = state.settings.transfer_dtmf_trigger;
                                        let vm_key = state.settings.ivr_dtmf_voicemail;
                                        let end_keys = state.settings.ivr_dtmf_end.as_str();
                                        let d = hit.digit.to_ascii_uppercase();
                                        // Product: 1=AI, 2=voicemail only. End keys off by default (empty).
                                        let is_action = d == hold_key.to_ascii_uppercase()
                                            || d == vm_key.to_ascii_uppercase()
                                            || d == '2'
                                            || (!end_keys.is_empty()
                                                && end_keys.to_ascii_uppercase().contains(d));
                                        if !is_action {
                                            info!(
                                                "IVR ignore non-action DTMF digit={} conf={:.3} serial={serial}",
                                                log_text::Said(&hit.digit.to_string()), hit.confidence
                                            );
                                            continue;
                                        }
                                        // Real remote press → stop prompt, then route.
                                        prompt_cancel.store(true, Ordering::Relaxed);
                                        deadline = None;
                                        info!(
                                            "IVR DTMF digit={} conf={:.3} purity={:.3} high_margin={:.2} phase={phase:?} remote_only serial={serial}",
                                            log_text::Said(&hit.digit.to_string()), hit.confidence, hit.purity, hit.high_margin
                                        );
                                        agent_dbg(
                                            "main.rs:dtmf", "dtmf_received", "H4",
                                            json!({
                                                "serial": serial,
                                                "digit": hit.digit.to_string(),
                                                "confidence": hit.confidence,
                                                "purity": hit.purity,
                                                "high_margin": hit.high_margin,
                                                "phase": format!("{phase:?}"),
                                            }),
                                        );
                                        let _ = send_json(
                                            &sink,
                                            json!({
                                                "type": "dtmf",
                                                "digit": hit.digit.to_string(),
                                                "confidence": hit.confidence,
                                                "purity": hit.purity,
                                                "high_margin": hit.high_margin,
                                            }),
                                        )
                                        .await;
                                        if d == hold_key.to_ascii_uppercase() {
                                            remote_gate.reset();
                                            // Manual DTMF 1 still starts AI (same as auto path).
                                            enter_gemini_or_voicemail(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_started,
                                                &mut hold_cancel,
                                                &active_call,
                                                &rt,
                                                &gemini_transcript,
                                                &gemini_uplink_tx,
                                                sample_rate,
                                                true, // optional connect-wait if user pressed 1
                                                &gemini_audio_open,
                                                &gemini_audio_opened_at,
                                                &gemini_setup_ready,
                                                &gemini_connect_failed,
                                                &mut gemini_prewarmed,
                                                &media_call_guard,
                                            );
                                        } else if d == vm_key.to_ascii_uppercase() || d == '2' {
                                            // Voicemail = 2 only (never 9 — false 9 stole press-1).
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            vm_buf.clear();
                                            vm_rec_started = None;
                                            vm_last_voice = None;
                                            vm_voiced = false;
                                            // Exit TRTC AI/menu path before local voicemail.
                                            stop_hold_loop(&mut hold_cancel);
                                            let trtc_cfg = state.settings.trtc();
                                            if trtc_cfg.configured() || trtc_bridge::peek_ai_task_id(&serial).is_some() {
                                                trtc_bridge::make_bridge(&trtc_cfg, state.http.clone())
                                                    .leave(&serial, "dtmf_voicemail");
                                            }
                                            start_voicemail_intro(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                            );
                                        } else if !end_keys.is_empty()
                                            && end_keys.to_ascii_uppercase().contains(d)
                                        {
                                            // Optional only if IVR_DTMF_END set (default empty).
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            start_ivr_stub_hangup(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &mut hold_cancel,
                                                &active_call,
                                                state.settings.ivr_goodbye_text.clone(),
                                                "ivr_dtmf_end",
                                                false,
                                                true,
                                                &rt,
                                            );
                                        } else {
                                            info!(
                                                "IVR ignore digit={} (hold={} vm={} end={:?}) serial={serial}",
                                                log_text::Said(&hit.digit.to_string()), hold_key, vm_key, end_keys
                                            );
                                        }
                                    }
                                }
                                IvrPhase::LiveAi => {
                                    // Live: remote uplink only. Wait/AI inject must not look like DTMF 0/#
                                    // (seen live: wait clip mid-play → false digit=0 → goodbye clip).
                                    let room =
                                        trtc_bridge::SoftTrtcBridge::room_id_for(&serial);
                                    let (tts_out, sidetone, echo, overlap) = {
                                        let mut g = active_call.lock().await;
                                        match g.as_mut() {
                                            Some(c) => (
                                                c.tts_outbound_active(),
                                                c.uplink_is_sidetone(&bin),
                                                c.uplink_is_echo(&bin),
                                                c.barge_in_on(),
                                            ),
                                            None => (false, false, false, false),
                                        }
                                    };
                                    // LiveAi: no DTMF end keys (0/#). Unwanted callers hang up the phone;
                                    // false 0 from wait/AI audio used to force a goodbye.
                                    let skip_uplink_to_trtc = sidetone;
                                    // Gemini: only remote speech. Never feed wait/AI inject echo
                                    // (was activityStart on wait playout → empty AI turns).
                                    // Echo of our own voice (incl. the tail after playout stops) is
                                    // replaced by silence, not dropped, so Gemini's local VAD keeps
                                    // counting end-of-turn silence and never hears itself. A line
                                    // proven echo-free (barge-in on) passes the caller while the AI
                                    // talks, so they can cut in.
                                    if matches!(phase, IvrPhase::LiveAi) {
                                        let frame = if sidetone || (!overlap && (tts_out || echo)) {
                                            vec![0u8; bin.len()]
                                        } else {
                                            bin.to_vec()
                                        };
                                        if let Ok(g) = gemini_uplink_tx.lock() {
                                            if let Some(tx) = g.as_ref() {
                                                let _ = tx.send(frame);
                                            }
                                        }
                                    }
                                    if trtc_bridge::room_media_live(&room) && !skip_uplink_to_trtc {
                                        let trtc = state.settings.trtc();
                                        let http = state.http.clone();
                                        let pcm = bin.clone();
                                        let sr = sample_rate;
                                        tokio::spawn(async move {
                                            let _ = trtc_bridge::push_uplink_http(
                                                &trtc, &http, &room, &pcm, sr,
                                            )
                                            .await;
                                        });
                                    } else if !skip_uplink_to_trtc
                                        && state.settings.trtc().configured()
                                        && uplink_bytes % 320_000 < bin.len() as u64
                                    {
                                        tracing::debug!(
                                            "IVR trtc uplink pending serial={serial} phase={phase:?} live=false bytes={uplink_bytes}"
                                        );
                                    }
                                }
                                // Intro/beep playing; recording starts when phase flips.
                                IvrPhase::VoicemailIntro => {}
                                IvrPhase::VoicemailRecord => {
                                    let now = tokio::time::Instant::now();
                                    if vm_rec_started.is_none() {
                                        vm_rec_started = Some(now);
                                        vm_last_voice = Some(now);
                                        vm_voiced = false;
                                        vm_buf.clear();
                                        dtmf.reset();
                                        info!(
                                            "VM record begin serial={serial} max_ms={} silence_ms={} rms_thr={}",
                                            state.settings.vm_max_ms,
                                            state.settings.vm_silence_ms,
                                            state.settings.vm_silence_rms
                                        );
                                    }
                                    // Never put system TTS/beep sidetone into _vm.wav
                                    // (that sounded like "my voice was replaced by another voice").
                                    let sidetone = {
                                        let g = active_call.lock().await;
                                        g.as_ref()
                                            .map(|c| c.uplink_is_sidetone(&bin))
                                            .unwrap_or(false)
                                    };
                                    let cap = state.settings.vm_max_ms as usize / 1000
                                        * sample_rate as usize
                                        * 2
                                        + sample_rate as usize * 2;
                                    if !sidetone && vm_buf.len() < cap {
                                        let room = cap - vm_buf.len();
                                        let take = room.min(bin.len()) & !1usize;
                                        vm_buf.extend_from_slice(&bin[..take]);
                                    }
                                    if frame_rms(&bin) >= state.settings.vm_silence_rms {
                                        vm_last_voice = Some(now);
                                        vm_voiced = true;
                                    }
                                    let mut end_reason: Option<&'static str> = None;
                                    if let Some(hit) = dtmf.feed(&bin) {
                                        if hit.digit == '#' {
                                            end_reason = Some("vm_end_hash");
                                        }
                                    }
                                    let started = vm_rec_started.unwrap_or(now);
                                    if end_reason.is_none()
                                        && now.duration_since(started).as_millis() as u64
                                            >= u64::from(state.settings.vm_max_ms)
                                    {
                                        end_reason = Some("vm_end_max");
                                    }
                                    if end_reason.is_none() {
                                        let last = vm_last_voice.unwrap_or(started);
                                        if now.duration_since(last).as_millis() as u64
                                            >= u64::from(state.settings.vm_silence_ms)
                                        {
                                            end_reason = Some("vm_end_silence");
                                        }
                                    }
                                    if let Some(reason) = end_reason {
                                        if reason == "vm_end_hash" {
                                            // Trim the trailing `#` tone from the message.
                                            let trim = (sample_rate as usize * 2 * 400 / 1000)
                                                & !1usize;
                                            let keep = vm_buf.len().saturating_sub(trim);
                                            vm_buf.truncate(keep);
                                        }
                                        let pcm = std::mem::take(&mut vm_buf);
                                        vm_saved = true;
                                        vm_rec_started = None;
                                        info!(
                                            "VM record end serial={serial} reason={reason} bytes={} voiced={vm_voiced}",
                                            pcm.len()
                                        );
                                        {
                                            let mut g = active_call.lock().await;
                                            if let Some(c) = g.as_mut() {
                                                if state
                                                    .calls
                                                    .save_voicemail_wav(c, &pcm)
                                                    .is_some()
                                                {
                                                    c.push_event("voicemail_saved");
                                                }
                                                c.push_event(reason);
                                            }
                                        }
                                        prompt_cancel.store(false, Ordering::Relaxed);
                                        // After # / silence / max: goodbye + hangup immediately.
                                        // (Old path waited on callback-confirm DTMF, so the line stayed open after the goodbye.)
                                        finish_voicemail(
                                            &sink,
                                            &state,
                                            &serial,
                                            &ivr_phase,
                                            &busy,
                                            &active_call,
                                            &vm_notified,
                                            &rt,
                                        );
                                    }
                                }
                                IvrPhase::VoicemailContactReadback => {
                                    if let Some(hit) = dtmf.feed(&bin) {
                                        let d = hit.digit.to_ascii_uppercase();
                                        if d == '1' {
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            let candidate = vm_contact_candidate
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner())
                                                .clone();
                                            if let Some(c) = candidate {
                                                info!(
                                                    "VM contact confirmed serial={serial} method={} contact={}",
                                                    c.method,
                                                    log_text::Said(&c.contact)
                                                );
                                                {
                                                    let mut g = active_call.lock().await;
                                                    if let Some(call) = g.as_mut() {
                                                        call.set_reply(&c.method, &c.contact, true);
                                                        call.push_event("vm_reply_contact_confirmed");
                                                    }
                                                }
                                                start_vm_goodbye(
                                                    &sink,
                                                    &state,
                                                    &serial,
                                                    &ivr_phase,
                                                    &busy,
                                                    &active_call,
                                                    &vm_notified,
                                                    true,
                                                    &rt,
                                                );
                                            } else {
                                                start_vm_caller_id_confirm(
                                                    &sink,
                                                    &state,
                                                    &serial,
                                                    &ivr_phase,
                                                    &busy,
                                                    &active_call,
                                                    &arm_vm_confirm,
                                                    &prompt_cancel,
                                                );
                                            }
                                        } else if d == '2' {
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            *vm_contact_candidate
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner()) = None;
                                            info!("VM contact rejected serial={serial} → caller-id confirm");
                                            {
                                                let mut g = active_call.lock().await;
                                                if let Some(call) = g.as_mut() {
                                                    call.push_event("vm_contact_rejected");
                                                }
                                            }
                                            start_vm_caller_id_confirm(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                                &arm_vm_confirm,
                                                &prompt_cancel,
                                            );
                                        }
                                    }
                                }
                                IvrPhase::VoicemailConfirm => {
                                    if let Some(hit) = dtmf.feed(&bin) {
                                        let d = hit.digit.to_ascii_uppercase();
                                        let end_keys =
                                            state.settings.ivr_dtmf_end.to_ascii_uppercase();
                                        if d == '1' {
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            info!(
                                                "VM callback confirmed serial={serial} caller={:?}",
                                                urgent_call::masked(&caller_id)
                                            );
                                            {
                                                let mut g = active_call.lock().await;
                                                if let Some(c) = g.as_mut() {
                                                    c.set_reply("phone", &caller_id, true);
                                                    c.push_event("vm_reply_phone_confirmed");
                                                }
                                            }
                                            start_vm_goodbye(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                                &vm_notified,
                                                true,
                                                &rt,
                                            );
                                        } else if end_keys.contains(d) {
                                            deadline = None;
                                            prompt_cancel.store(true, Ordering::Relaxed);
                                            {
                                                let mut g = active_call.lock().await;
                                                if let Some(c) = g.as_mut() {
                                                    c.set_reply("none", "", false);
                                                    c.push_event("vm_no_reply");
                                                }
                                            }
                                            start_vm_goodbye(
                                                &sink,
                                                &state,
                                                &serial,
                                                &ivr_phase,
                                                &busy,
                                                &active_call,
                                                &vm_notified,
                                                false,
                                                &rt,
                                            );
                                        }
                                    }
                                }
                                IvrPhase::Goodbye | IvrPhase::Done => {}
                            }
                            continue;
                        }
                        if let Some(utterance) = vad.feed(&bin) {
                            if let Ok(_guard) = busy.try_lock() {
                                if let Err(e) = handle_utterance(
                                    &sink,
                                    &state,
                                    &utterance,
                                    &mut history,
                                    sample_rate,
                                    &active_call,
                                )
                                .await
                                {
                                    error!("utterance error: {e:#}");
                                    let _ = send_json(
                                        &sink,
                                        json!({"type":"error","message":"utterance error"}),
                                    )
                                    .await;
                                }
                            }
                        }
                    }
                    Message::Close(_) => break,
                    Message::Ping(p) => {
                        let mut s = sink.lock().await;
                        let _ = s.send(Message::Pong(p)).await;
                    }
                    _ => {}
                }
            }
            _ = &mut timeout_sleep => {
                let kind = deadline.map(|(_, k)| k);
                deadline = None;
                match kind {
                    Some(DeadlineKind::VmContactReadback) => {
                        let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
                        if phase == IvrPhase::VoicemailContactReadback {
                            info!("VM contact readback timeout → caller-id confirm serial={serial}");
                            prompt_cancel.store(true, Ordering::Relaxed);
                            *vm_contact_candidate.lock().unwrap_or_else(|e| e.into_inner()) = None;
                            {
                                let mut g = active_call.lock().await;
                                if let Some(c) = g.as_mut() {
                                    c.push_event("vm_contact_readback_timeout");
                                }
                            }
                            start_vm_caller_id_confirm(
                                &sink,
                                &state,
                                &serial,
                                &ivr_phase,
                                &busy,
                                &active_call,
                                &arm_vm_confirm,
                                &prompt_cancel,
                            );
                        }
                    }
                    Some(DeadlineKind::VmConfirm) => {
                        let phase = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
                        if phase == IvrPhase::VoicemailConfirm {
                            info!("VM confirm timeout → goodbye serial={serial}");
                            prompt_cancel.store(true, Ordering::Relaxed);
                            {
                                let mut g = active_call.lock().await;
                                if let Some(c) = g.as_mut() {
                                    c.set_reply("none", "", false);
                                    c.push_event("vm_confirm_timeout");
                                }
                            }
                            start_vm_goodbye(
                                &sink,
                                &state,
                                &serial,
                                &ivr_phase,
                                &busy,
                                &active_call,
                                &vm_notified,
                                false,
                                &rt,
                            );
                        }
                    }
                    None => {}
                }
            }
        }
    }
    // WS drop / client gone — same as call_end: cancel Gemini Live ASAP.
    media_call_guard.invalidate().await;
    let phase_before_teardown = *ivr_phase.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(phase_before_teardown, IvrPhase::LiveAi) {
        info!(
            "client disconnect → tear down Gemini/Live API serial={serial} phase={phase_before_teardown:?}"
        );
    }
    stop_hold_loop(&mut hold_cancel);
    prompt_cancel.store(true, Ordering::Relaxed);
    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = None;
    }
    deadline = None;
    let phase = phase_before_teardown;
    let trtc_ai_ended = matches!(phase, IvrPhase::LiveAi);
    // Always tear down TRTC room/AI task on disconnect — menu may have opened a
    // sidecar session / StartAIConversation; skipping leave left a "task already exists" error
    // and stale room_media_live → silent ServerPush next call.
    let trtc_cfg = state.settings.trtc();
    if state.settings.agent_mode.is_transfer()
        && (trtc_cfg.configured() || trtc_bridge::peek_ai_task_id(&serial).is_some())
        && matches!(
            phase,
            IvrPhase::PlayPrompt
                | IvrPhase::WaitDtmf
                | IvrPhase::LiveAi
        )
    {
        trtc_bridge::make_bridge(&trtc_cfg, state.http.clone())
            .leave(&serial, "ivr_disconnect");
    } else if trtc_ai_ended && (trtc_cfg.configured() || trtc_bridge::peek_ai_task_id(&serial).is_some()) {
        trtc_bridge::make_bridge(&trtc_cfg, state.http.clone())
            .leave(&serial, "trtc_ai_disconnect");
    }
    if let Some(mut call) = active_call.lock().await.take() {
        if !vm_saved && !vm_buf.is_empty() {
            let pcm = std::mem::take(&mut vm_buf);
            if state.calls.save_voicemail_wav(&mut call, &pcm).is_some() {
                call.push_event("vm_end_hangup");
            }
        }
        // WS drop without call_end (Android reconnect / USB blip): park so the
        // next hello for this device+number reuses the same call_id.
        maybe_notify_voicemail(&state, &call, &vm_notified);
        let call_id = call.id.clone();
        let ser = serial.clone();
        let caller = caller_id.clone();
        call.left(gemini_transcript.clone(), trtc_ai_ended);
        state.call_reattach.park(&ser, &caller, call).await;
        let registry = state.call_reattach.clone();
        let notify_state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(CALL_REATTACH_WINDOW).await;
            if let Some(call) = registry.take_parked_by_id(&call_id).await {
                info!(
                    "call reattach window expired id={call_id} serial={ser} — finalize"
                );
                end_left_call(&notify_state, call).await;
            }
        });
    }
    if state.settings.agent_mode.is_transfer()
        && !matches!(
            phase,
            IvrPhase::Goodbye
                | IvrPhase::Done
                // Hanging up mid-message / mid-confirm is a normal voicemail end.
                | IvrPhase::VoicemailRecord
                | IvrPhase::VoicemailContactReadback
                | IvrPhase::VoicemailConfirm
                // Caller hanging up mid-conversation is a normal live-AI end.
                | IvrPhase::LiveAi
        )
    {
        warn!(
            "client disconnected before IVR complete serial={serial} phase={phase:?} uplink_bytes={}",
            uplink_bytes
        );
    }
    cid_wait_pending.store(false, Ordering::SeqCst);
    state.media_play.release(&serial).await;
    info!(
        "client disconnected serial={serial} caller={} uplink_bytes={uplink_bytes} phase={phase:?} hold_started={hold_started}",
        urgent_call::masked(&caller_id)
    );
    let pacing_started_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    agent_dbg(
        "main.rs:disconnect",
        "client_disconnected",
        "A",
        json!({
            "serial": serial,
            "uplink_bytes": uplink_bytes,
            "phase": format!("{phase:?}"),
            "hold_started": hold_started,
        }),
    );
}

/// Country of the SIM each phone's current call came in on (`sim_country` on
/// `incoming` / `hello`, phone app 0.2.5+; ISO 3166 alpha-2, lowercase). Decides
/// whether the AI waits for the carrier's international-call warning.
fn call_sim_countries() -> &'static std::sync::Mutex<HashMap<String, String>> {
    static M: std::sync::OnceLock<std::sync::Mutex<HashMap<String, String>>> =
        std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// The `sim_country` field as a lowercase ISO code; `None` when it is missing (older
/// app) or not two letters (the phone could not tell).
fn sim_country_from_msg(parsed: &Value) -> Option<String> {
    parsed
        .get("sim_country")?
        .as_str()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase()))
}

/// Every `incoming` / `hello` replaces what is known about the phone's SIM, so a
/// value never outlives its call (nor a downgrade to an app that does not send it).
/// The last SIM a phone reported is also kept apart ([`phone_region::last_sim`]).
fn is_incoming_sim_msg(parsed: &Value) -> bool {
    parsed.get("type").and_then(Value::as_str) == Some("incoming")
}

/// Records the SIM of this call. Does not refresh the process-wide country:
/// that happens only in [`note_call_sim_country_in`], which the two call
/// entries and the late-SIM test share.
fn note_call_sim_country(serial: &str, parsed: &Value) {
    let sim = sim_country_from_msg(parsed);
    let key = canonical_device_serial(serial);
    if let Some(iso) = sim.as_deref() {
        phone_region::note_sim(&key, iso);
    }
    let mut m = call_sim_countries().lock().unwrap_or_else(|e| e.into_inner());
    match sim {
        Some(iso) => {
            m.insert(key, iso);
        }
        None if is_incoming_sim_msg(parsed) => {
            m.remove(&key);
        }
        None => {}
    }
}

/// [`note_call_sim_country`] with the running settings, so a SIM that arrives
/// after start-up refreshes the country the call helpers read.
fn note_call_sim_country_in(store: &SettingsStore, serial: &str, parsed: &Value) {
    let before = phone_region::seen_sims();
    note_call_sim_country(serial, parsed);
    // A new country in the set is the only change `effective_country_code` can
    // see. Re-apply so `locale::country_code` (set only from `apply_globals`)
    // is not left on the country from before this SIM. Home country, then a
    // saved country code, keep the priority `effective_country_code` already has.
    if phone_region::seen_sims() != before {
        store.apply_current_globals();
    }
}

fn call_sim_country(serial: &str) -> Option<String> {
    call_sim_countries()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&canonical_device_serial(serial))
        .cloned()
}

/// Whitelist contacts are exempt from a Blacklist prefix while forwarding is on
/// (the phone's built-in Bageo: [`urgent_call::transfer_on`], never `whitelist_mode`).
fn whitelist_exempts_on(rt: &RuntimeSettings, embedded: bool) -> bool {
    if embedded {
        urgent_call::transfer_on(rt, true)
    } else {
        matches!(rt.whitelist_mode.as_str(), "direct" | "emergency" | "urgent")
    }
}

fn whitelist_exempts_reject(
    rt: &RuntimeSettings,
    caller: &str,
    sim: Option<&str>,
    contacts_store: Option<&contacts::ContactStore>,
) -> bool {
    if caller.trim().is_empty() || !whitelist_exempts_on(rt, crate::config::is_embedded()) {
        return false;
    }
    match contacts_store {
        Some(store) => store.is_whitelist(caller, sim).is_some(),
        None => contacts::is_whitelist(caller, sim).is_some(),
    }
}

fn reject_listed_on_sim(
    rt: &RuntimeSettings,
    caller: &str,
    sim: Option<&str>,
    contacts_store: Option<&contacts::ContactStore>,
) -> bool {
    if whitelist_exempts_reject(rt, caller, sim, contacts_store) {
        return false;
    }
    settings_store::reject_number_hit_on(rt.pending_rejects(), caller, sim)
}

fn reject_reason_on_sim(
    rt: &RuntimeSettings,
    caller: &str,
    sim: Option<&str>,
    contacts_store: Option<&contacts::ContactStore>,
) -> Option<String> {
    if whitelist_exempts_reject(rt, caller, sim, contacts_store) {
        return None;
    }
    settings_store::reject_reason_on(rt.pending_rejects(), caller, sim)
}

/// The caller is on the blocked-numbers list (or the Contacts Blacklist) as the
/// SIM of the phone's current call reads the number: one without a country code
/// is dialled in that SIM's country ([`settings_store::reject_number_hit_on`]).
fn reject_listed_on_line(rt: &RuntimeSettings, caller: &str, serial: &str) -> bool {
    reject_listed_on_sim(rt, caller, call_sim_country(serial).as_deref(), None)
}

/// Why the caller is blocked, read as in [`reject_listed_on_line`].
fn reject_reason_on_line(rt: &RuntimeSettings, caller: &str, serial: &str) -> Option<String> {
    reject_reason_on_sim(rt, caller, call_sim_country(serial).as_deref(), None)
}

/// Android subscription id of the SIM each phone's current call came in on
/// (`sim_sub_id` on `incoming` / `hello`, newer phone apps): texts and call-backs
/// for that call go out on the same SIM.
fn call_sim_sub_ids() -> &'static std::sync::Mutex<HashMap<String, i64>> {
    static M: std::sync::OnceLock<std::sync::Mutex<HashMap<String, i64>>> =
        std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// The `sim_sub_id` field; None when it is missing (older app) or not a valid id
/// (Android's "no subscription" is -1).
fn sim_sub_id_from_msg(parsed: &Value) -> Option<i64> {
    parsed.get("sim_sub_id")?.as_i64().filter(|id| *id >= 0)
}

/// Like [`note_call_sim_country`]: every `incoming` / `hello` replaces it, so it
/// never outlives its call.
fn note_call_sim_sub_id(serial: &str, parsed: &Value) {
    let key = canonical_device_serial(serial);
    let mut m = call_sim_sub_ids().lock().unwrap_or_else(|e| e.into_inner());
    match sim_sub_id_from_msg(parsed) {
        Some(id) => {
            m.insert(key, id);
        }
        None if is_incoming_sim_msg(parsed) => {
            m.remove(&key);
        }
        None => {}
    }
}

fn clear_call_sim(serial: &str) {
    let key = canonical_device_serial(serial);
    call_sim_countries()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    call_sim_sub_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
}

/// The SIM (subscription id) the phone's current call came in on.
pub(crate) fn call_sim_sub_id(serial: &str) -> Option<i64> {
    call_sim_sub_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&canonical_device_serial(serial))
        .copied()
}

/// The SIM fields of an `incoming` / `hello` (country and subscription id).
#[cfg(test)]
fn note_call_sim(serial: &str, parsed: &Value) {
    note_call_sim_country(serial, parsed);
    note_call_sim_sub_id(serial, parsed);
    errands::note_call_sim(
        &canonical_device_serial(serial),
        sim_sub_id_from_msg(parsed),
        sim_country_from_msg(parsed).as_deref(),
    );
}

fn note_call_sim_in(store: &SettingsStore, serial: &str, parsed: &Value) {
    note_call_sim_country_in(store, serial, parsed);
    note_call_sim_sub_id(serial, parsed);
    // Kept for errands: which SIM of this phone is of which country.
    errands::note_call_sim(
        &canonical_device_serial(serial),
        sim_sub_id_from_msg(parsed),
        sim_country_from_msg(parsed).as_deref(),
    );
}

/// How long a second report of the same turned-away call counts as that call.
const CALL_WAITING_DEDUP: Duration = Duration::from_secs(5);

/// First report of this phone turning this number away (the control and the
/// media connection may both carry it).
fn first_call_waiting_report(serial: &str, caller: &str) -> bool {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<HashMap<String, std::time::Instant>>> =
        std::sync::OnceLock::new();
    let key = format!("{}\u{1}{}", canonical_device_serial(serial), caller.trim());
    let now = std::time::Instant::now();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    seen.retain(|_, at| now.duration_since(*at) < CALL_WAITING_DEDUP);
    if seen.contains_key(&key) {
        return false;
    }
    seen.insert(key, now);
    true
}

/// The web record of a call turned away during another call: fixed text, no LLM.
fn call_waiting_summary(caller: &str, sim_country: Option<&str>) -> String {
    let p = locale::notify_words();
    let sep = p.sep.as_str();
    let number = display_caller_id(caller);
    let sim = sim_country
        .map(|c| format!(" (SIM {})", c.to_ascii_uppercase()))
        .unwrap_or_default();
    format!(
        "{}{sep}{number}\n{}{sep}{}\n{}{sep}{}",
        p.s_caller,
        p.s_matter,
        locale::notify_fill(&p.cw_matter, &[("sim", sim.as_str())]),
        p.s_todo,
        p.s_call_back_if_needed,
    )
}

/// Tell the owner about a phone's call audio ([`audio_fit::Notice`]) in the background.
fn tell_owner_about_call_audio(state: &AppState, serial: &str, notice: Option<audio_fit::Notice>) {
    let Some(notice) = notice else {
        return;
    };
    let state = state.clone();
    let serial = serial.to_string();
    tokio::spawn(async move {
        let settings = state.settings_store.snapshot().effective(&state.settings);
        // No channel to take "please test": not done, due again when the phone next reports
        // untested. The other messages are not repeated.
        if !notify::can_reach_owner(&settings) {
            if notice == audio_fit::Notice::AskTest {
                state.phones.fit_test_unsent(&serial);
            }
            info!("call audio notify serial={serial} notice={notice:?} no channel");
            return;
        }
        let ok = notify::notify_audio_fit(&state.http, &settings, &serial, notice).await;
        info!("call audio notify serial={serial} notice={notice:?} ok={ok}");
    });
}

/// `call_waiting_rejected`: a second call came in during a call and the phone
/// turned it away (busy). A call record and a notification — no AI, no LLM. The
/// call in progress keeps its own SIM ([`call_sim_country`]).
fn on_call_waiting_rejected(state: &AppState, conn_serial: &str, parsed: &Value) {
    let serial = parsed
        .get("serial")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(conn_serial)
        .to_string();
    let caller = extract_caller_id_from_msg(parsed).unwrap_or_default();
    let sim_country = sim_country_from_msg(parsed);
    let sim_sub = sim_sub_id_from_msg(parsed);
    if is_isolated_screening_serial(&serial) || !first_call_waiting_report(&serial, &caller) {
        return;
    }
    info!(
        "call waiting rejected serial={serial} caller={} sim_country={}",
        urgent_call::masked(&caller),
        sim_country.as_deref().unwrap_or("?")
    );
    let state = state.clone();
    tokio::spawn(async move {
        let sample_rate = state.settings.sample_rate;
        if let Some(mut call) = state
            .calls
            .start(&serial, &caller, sample_rate, "call_waiting_rejected")
            .await
        {
            call.set_sim(sim_country.clone(), sim_sub);
            call.note_turned_away();
            let record = state.calls.finalize(call, "ended").await;
            let notes = calls::CallNotes {
                summary: call_waiting_summary(&caller, sim_country.as_deref()),
                end_hint: locale::notify_words().cw_end_hint.clone(),
                source: "call_waiting".to_string(),
                updated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                ..Default::default()
            };
            if let Err(e) = state.calls.save_notes(&record.id, &notes).await {
                warn!("call notes save failed id={}: {e:#}", record.id);
            }
        }
        let settings = state.settings_store.snapshot().effective(&state.settings);
        let ok = notify::notify_call_waiting_rejected(
            &state.http,
            &settings,
            &caller,
            &serial,
            sim_country.as_deref(),
        )
        .await;
        info!("call waiting notify serial={serial} caller={} ok={ok}", urgent_call::masked(&caller));
    });
}

/// The call's languages ([`gemini_live::call_lang_plan`]): `caller_id` on the SIM
/// of country `sim` (`None` = unknown), with the settings `language`,
/// `country_code` and `sim_languages`, and Cantonese when the owner chose it
/// (the voice, the region: [`gemini_live::cantonese_chosen`]).
fn call_lang_plan(
    rt: &RuntimeSettings,
    caller_id: &str,
    sim: Option<&str>,
) -> gemini_live::CallLangPlan {
    gemini_live::call_lang_plan_chosen(
        caller_id,
        sim,
        rt.lang(),
        &rt.effective_country_code(),
        &rt.sim_languages,
        &rt.cantonese_choice(),
    )
}

/// An appointment's call-back in `spoken`, the language of the call it
/// answers: Cantonese when that was Chinese and the owner chose Cantonese for
/// the SIM it goes out on (`sim`) or by the voice.
pub(crate) fn callback_lang_plan(rt: &RuntimeSettings, spoken: locale::Lang, sim: Option<&str>) -> gemini_live::CallLangPlan {
    let sim_set = sim.map(|s| s.trim().to_ascii_lowercase()).and_then(|s| rt.sim_languages.get(&s));
    let cantonese = spoken.is_zh() && gemini_live::cantonese_chosen(sim_set, rt.lang(), &rt.cantonese_choice());
    gemini_live::callback_lang_plan(spoken, rt.lang()).speaking_cantonese(cantonese, rt.lang(), Some(spoken))
}

/// Prefer `caller_id`, then `from` (Android may send either). Empty omitted.
fn extract_caller_id_from_msg(parsed: &Value) -> Option<String> {
    for key in ["caller_id", "from"] {
        if let Some(c) = parsed.get(key).and_then(|v| v.as_str()) {
            let t = c.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

/// True when CID is empty / unknown / private / hidden / anonymous (case-insensitive).
/// Real dialable MSISDNs pass through (normal greet → AI path unchanged).
/// Empty is *not* immediate-reject (Android CID often late); see
/// [`is_immediate_hidden_caller`] + [`EMPTY_CID_WAIT`].
fn is_unknown_or_hidden_caller(caller: &str) -> bool {
    let s = caller.trim();
    if s.is_empty() {
        return true;
    }
    // Strip common wrappers / punctuation for token match.
    let stripped: String = s
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '<' | '>' | '"' | '\'' | '[' | ']' | '(' | ')' | '{' | '}'
            )
        })
        .collect();
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-' && *c != '_' && *c != '.')
        .collect();
    // ASCII placeholders (exact after compact).
    const EXACT: &[&str] = &[
        "unknown",
        "private",
        "hidden",
        "anonymous",
        "withheld",
        "restricted",
        "unavailable",
        "notavailable",
        "null",
        "none",
        "na",
        "n/a",
        "?",
        "??",
        "???",
        "cidunknown",
        "nocallerid",
        "nonumber",
    ];
    if EXACT.iter().any(|t| compact == *t || lower == *t) {
        return true;
    }
    // Multi-word phrases (lower contains).
    const PHRASES: &[&str] = &[
        "private number",
        "number withheld",
        "caller withheld",
        "caller unknown",
        "unknown caller",
        "no caller id",
        "cid withheld",
        "anonymous call",
        "number unavailable",
        "number restricted",
        "number blocked",
        "caller id withheld",
        "callerid withheld",
    ];
    if PHRASES.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // CJK placeholders (exact full string).
    const CJK: &[&str] = &[
        "未知",
        "保密",
        "匿名",
        "隱藏",
        "隐藏",
        "私人",
        "私人號碼",
        "私人号码",
        "無號碼",
        "无号码",
        "無法顯示",
        "无法显示",
        "不顯示",
        "不显示",
        "未知號碼",
        "未知号码",
        "禁顯示",
        "禁显示",
    ];
    if CJK.iter().any(|t| trimmed == *t) {
        return true;
    }
    // Only filler characters (* # x …).
    if trimmed
        .chars()
        .all(|c| matches!(c, '*' | '#' | 'x' | 'X' | '…' | '·' | '•'))
    {
        return true;
    }
    false
}

/// Explicit hidden/private tokens reject immediately. Blank CID waits.
fn is_immediate_hidden_caller(caller: &str) -> bool {
    !caller.trim().is_empty() && is_unknown_or_hidden_caller(caller)
}

fn spawn_empty_cid_wait(
    sink: WsSink,
    state: AppState,
    serial: String,
    phase: Arc<std::sync::Mutex<IvrPhase>>,
    busy: Arc<Mutex<()>>,
    hold_cancel: Option<Arc<AtomicBool>>,
    active_call: ActiveCallSlot,
    prompt_cancel: Arc<AtomicBool>,
    cid_wait_pending: Arc<AtomicBool>,
) {
    tokio::spawn(async move {
        tokio::time::sleep(EMPTY_CID_WAIT).await;
        if cid_wait_pending
            .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        if *phase.lock().unwrap_or_else(|e| e.into_inner()) != IvrPhase::WaitDtmf {
            info!(
                "empty caller_id wait elapsed but call already left WaitDtmf serial={serial} — skip reject"
            );
            return;
        }
        info!(
            "empty caller_id still empty after {}ms serial={serial} → reject-only (no greet)",
            EMPTY_CID_WAIT.as_millis()
        );
        if let Some(c) = active_call.lock().await.as_mut() {
            c.push_event("reject_unknown_caller");
        }
        let mut hold_cancel = hold_cancel;
        start_unknown_caller_reject(
            &sink,
            &state,
            &serial,
            &phase,
            &busy,
            &mut hold_cancel,
            &active_call,
            &prompt_cancel,
        )
        .await;
    });
}


/// [`voice_preview::prepare_reject_clip`] for the current settings.
async fn prepare_reject_clip(state: &AppState) -> bool {
    voice_preview::prepare_reject_clip(
        &state.previews,
        &state.settings_store.snapshot(),
        state.settings.sample_rate,
    )
    .await
}


/// `answer_plan` for a ringing blocked number: `decline` asks the phone to refuse
/// the call; without it (`announce`, and what an app that does not know `reject`
/// does anyway) the phone picks up at once for the announcement.
fn reject_answer_plan(decline: bool) -> Value {
    let mut plan = json!({"type": "answer_plan", "delay_ms": 0, "prewarm": false});
    if decline {
        plan["reject"] = json!(true);
    }
    plan
}

/// Why the phone's built-in Bageo rings for the owner when the AI cannot take
/// the call (`answer_plan` `reason`).
const AI_UNAVAILABLE: &str = "ai_unavailable";

/// A ring prewarm that failed this long or less before the planned pickup no
/// longer sends the owner the ring: the phone may be answering already, and a
/// late owner pickup would leave the owner with an answered call.
const PREWARM_WATCH_MARGIN: Duration = Duration::from_millis(700);

/// There is an AI to answer with: Gemini on, with a key (as the pickup checks).
fn ai_can_answer(rt: &RuntimeSettings) -> bool {
    rt.gemini_live_enabled && rt.gemini_key_set()
}

/// `answer_plan` that rings the owner on the phone: the AI does not answer.
fn owner_rings_plan(caller: &str, name: &str, reason: &str) -> Value {
    json!({
        "type": "answer_plan",
        "owner_pickup": true,
        "caller_id": caller,
        "caller_name": name,
        "reason": reason,
    })
}

/// The phone's built-in Bageo: while the phone rings, the AI's session started
/// for it (`id`) fails (no network, limit reached, key refused): the phone
/// rings for the owner instead of the AI picking up and hanging up. Only while
/// the pickup is still [`PREWARM_WATCH_MARGIN`] away.
fn watch_ring_prewarm(state: &AppState, sink: &WsSink, serial: &str, caller: &str, id: u64, ring_ms: u32) {
    let Some(window) = Duration::from_millis(u64::from(ring_ms)).checked_sub(PREWARM_WATCH_MARGIN) else {
        return;
    };
    let registry = state.ring_prewarm.clone();
    let sink = sink.clone();
    let serial = serial.to_string();
    let caller = caller.to_string();
    tokio::spawn(async move {
        let until = tokio::time::Instant::now() + window;
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if tokio::time::Instant::now() >= until {
                return;
            }
            match registry.watch(&serial, id) {
                PrewarmWatch::Running => {}
                PrewarmWatch::Over => return,
                PrewarmWatch::Failed => {
                    let name = contacts::lookup(&caller, call_sim_country(&serial).as_deref())
                        .map(|c| c.name)
                        .unwrap_or_default();
                    let _ = send_json(&sink, owner_rings_plan(&caller, &name, AI_UNAVAILABLE)).await;
                    warn!(
                        "incoming serial={serial} caller={} AI session failed while ringing → owner_pickup=true",
                        urgent_call::masked(&caller)
                    );
                    return;
                }
            }
        }
    });
}

/// `whitelist_mode` `direct` hands a whitelisted caller to the owner's own
/// number only when that can work: the number to forward to is filled in and
/// the phone's app can decline a ringing call (the carrier then forwards it).
/// Otherwise the AI answers as for any whitelisted caller: declining anyway
/// would hang up on them.
fn whitelist_direct_ready(forward_number: &str, phone_can_decline: bool) -> bool {
    phone_can_decline && forward_number.chars().filter(char::is_ascii_digit).count() >= 3
}

/// `reject_mode` `decline`: a declined call never gets a media hello, so its
/// record (events `reject_list`, `reject_list_declined`) and the "blocked
/// number" notification are made while it rings. Returns the record's id.
async fn record_declined_call(
    state: &AppState,
    serial: &str,
    caller: &str,
    sample_rate: u32,
    rt: &RuntimeSettings,
) -> Option<String> {
    // The work-profile twin's copy of the call is not the owner's.
    if is_isolated_screening_serial(serial) {
        return None;
    }
    let mut record_id = None;
    if let Some(mut call) = state
        .calls
        .start(serial, caller, sample_rate, "reject_list")
        .await
    {
        call.push_event("reject_list_declined");
        call.set_sim(call_sim_country(serial), call_sim_sub_id(serial));
        call.note_turned_away();
        let record = state.calls.finalize(call, "ended").await;
        save_reject_list_notes(state, &record);
        record_id = Some(record.id);
    }
    let dedup = state.incoming_notify_dedup.clone();
    if dedup.claim(serial, caller).await {
        let http = state.http.clone();
        let settings = state.settings_store.snapshot().effective(&state.settings);
        let reason = reject_reason_on_line(rt, caller, serial).unwrap_or_default();
        let (caller, serial) = (caller.to_string(), serial.to_string());
        tokio::spawn(async move {
            if notify_rejected_call(&http, &settings, &caller, &serial, &reason, true).await {
                info!("declined call notify ok serial={serial} caller={}", urgent_call::masked(&caller));
            } else {
                dedup.release(&serial, &caller).await;
                warn!(
                    "declined call notify FAILED serial={serial} caller={} call_notify={}",
                    urgent_call::masked(&caller),
                    settings.call_notify
                );
            }
        });
    }
    record_id
}

/// What a call that starts ringing tells the owner: a blocked number is always
/// told as such (the caller handles it); any other is an incoming call, or one
/// of our own going out ([`errands::call_notice`]), which is judged here, at the
/// first ring, from what was sent to the phone.
async fn ring_notice(state: &AppState, reject_listed: bool, serial: &str, caller: &str) -> errands::CallNotice {
    if reject_listed {
        return errands::CallNotice::Incoming;
    }
    errands::call_notice(state.control.as_ref(), state.errands.as_ref(), serial, caller).await
}

/// The words of a direct transfer's record and alert (`whitelist_mode` direct):
/// real number, matter, reply, to-do, end hint, alert title, status, forwarding number.
fn direct_transfer_words(lang: locale::Lang) -> [&'static str; 8] {
    match lang {
        locale::Lang::ZhTw => [
            "真實號碼",
            "來電直接轉到你的手機",
            "未經 AI 篩選，直接轉接至",
            "請留意真實電話來電或回電",
            "直接轉到你的手機（未經 AI 篩選）",
            "來電已轉到你的手機",
            "已觸發直接轉接（未由 AI 攔截）",
            "轉接號碼",
        ],
        locale::Lang::ZhCn => [
            "真实号码",
            "来电直接转到你的手机",
            "未经 AI 筛选，直接转接至",
            "请留意真实电话来电或回电",
            "直接转到你的手机（未经 AI 筛选）",
            "来电已转到你的手机",
            "已触发直接转接（未由 AI 拦截）",
            "转接号码",
        ],
        locale::Lang::Ja => [
            "本人の番号",
            "着信をあなたのスマホに直接転送",
            "AI を通さず直接転送：",
            "本人の電話への着信をご確認いただくか折り返してください",
            "あなたのスマホへ直接転送（AI 応答なし）",
            "着信をあなたのスマホに転送しました",
            "直接転送を実行しました（AI 応答なし）",
            "転送先",
        ],
        locale::Lang::Ko => [
            "실제 번호",
            "착신을 내 휴대폰으로 바로 전환",
            "AI 거치지 않고 직접 전환:",
            "실제 전화 착신을 확인하거나 회신하세요",
            "내 휴대폰으로 바로 전환 (AI 응답 없음)",
            "전화를 내 휴대폰으로 전환함",
            "직접 전환 실행됨 (AI 응답 없음)",
            "전환 번호",
        ],
        locale::Lang::Es => [
            "número real",
            "Llamada pasada directamente a tu teléfono",
            "Transferido directamente sin filtro de IA a",
            "Atiende tu teléfono real o devuelve la llamada",
            "Pasada directamente a tu teléfono (sin la IA)",
            "Llamada pasada a tu teléfono",
            "Transferencia directa activada (sin pasar por la IA)",
            "Número de desvío",
        ],
        locale::Lang::Fr => [
            "vrai numéro",
            "Appel transféré directement vers votre téléphone",
            "Transféré directement sans filtrage IA vers",
            "Surveillez votre vrai téléphone ou rappelez",
            "Transféré directement vers votre téléphone (sans l'IA)",
            "Appel transféré vers votre téléphone",
            "Transfert direct déclenché (sans interception IA)",
            "Numéro de transfert",
        ],
        locale::Lang::De => [
            "echte Nummer",
            "Anruf direkt an dein Telefon weitergeleitet",
            "Ohne KI-Filter direkt weitergeleitet an",
            "Bitte auf dem echten Telefon entgegennehmen oder zurückrufen",
            "Direkt an dein Telefon weitergeleitet (ohne KI)",
            "Anruf an dein Telefon weitergeleitet",
            "Direktweiterleitung ausgelöst (ohne KI)",
            "Weiterleitungsnummer",
        ],
        locale::Lang::Pt => [
            "número real",
            "Ligação passada direto para o seu celular",
            "Transferido diretamente sem triagem da IA para",
            "Acompanhe no seu telefone real ou retorne a ligação",
            "Passada direto para o seu celular (sem a IA)",
            "Ligação passada para o seu celular",
            "Transferência direta acionada (sem passar pela IA)",
            "Número de transferência",
        ],
        locale::Lang::En | locale::Lang::Ext(_) => [
            "real number",
            "Call forwarded straight to your phone",
            "Forwarded directly without AI screening to",
            "Check your real phone or call back",
            "Forwarded straight to your phone (no AI screening)",
            "Call Forwarded to Your Phone",
            "Direct transfer triggered (bypassed AI)",
            "Forwarding number",
        ],
    }
}

/// `whitelist_mode == "direct"`: when a caller who may be forwarded rings
/// ([`urgent_call::transfer_target`]), the phone
/// declines the call so carrier conditional forwarding (`**67*<number>#`)
/// transfers the caller directly to the owner's real phone number, while Bageo
/// records the transfer and alerts all notification channels immediately.
/// Only when it can: [`whitelist_direct_ready`].
async fn record_whitelist_direct_transfer(
    state: &AppState,
    serial: &str,
    caller: &str,
    contact_name: &str,
    sample_rate: u32,
    rt: &RuntimeSettings,
) {
    if is_isolated_screening_serial(serial) {
        return;
    }
    let forward_to = rt.whitelist_forward_number.trim().to_string();
    let lang = locale::notify_lang();
    let p = locale::words(lang);
    let [real_lbl, about_lbl, reply_prefix, todo_lbl, end_hint, alert_title, status_lbl, fwd_lbl] = direct_transfer_words(lang);
    if let Some(mut call) = state
        .calls
        .start(serial, caller, sample_rate, "whitelist_direct_transfer")
        .await
    {
        call.set_sim(call_sim_country(serial), call_sim_sub_id(serial));
        let record = state.calls.finalize(call, "ended").await;
        let target_label = if forward_to.is_empty() {
            real_lbl.to_string()
        } else {
            forward_to.clone()
        };
        let summary = format!(
            "{}: {}\n{}: {}\n{}: {} {}\n{}: {}",
            p.s_caller,
            contacts::named_number(&display_caller_id(caller), Some(contact_name)),
            p.s_matter,
            about_lbl,
            p.s_reply,
            reply_prefix,
            target_label,
            p.s_todo,
            todo_lbl
        );
        let notes = calls::CallNotes {
            summary,
            dialogue: String::new(),
            model_dialogue: String::new(),
            model_checked: false,
            dialogue_translations: Vec::new(),
            dialogue_unheard: Vec::new(),
            dialogue_starts_ms: Vec::new(),
            owner_notes: Vec::new(),
            recording_text: String::new(),
            end_hint: end_hint.to_string(),
            source: "whitelist_transfer".to_string(),
            summary_retry_at: None,
            updated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            calendar: None,
            appointment: None,
        };
        let calls = state.calls.clone();
        let id = record.id.clone();
        tokio::spawn(async move {
            let _ = calls.save_notes(&id, &notes).await;
        });
    }
    let http = state.http.clone();
    let settings = rt.effective(&state.settings);
    let caller_disp = contacts::named_number(&display_caller_id(caller), Some(contact_name));
    let dev = notify::device_label(serial);
    let fwd_line = if forward_to.is_empty() {
        String::new()
    } else {
        format!("\n{fwd_lbl}: {forward_to}")
    };
    let text = format!(
        "{alert_title}\n{}: {caller_disp}\n{}: {dev}{fwd_line}\n{status_lbl}",
        p.s_caller, p.n_phone
    );
    tokio::spawn(async move {
        let _ = notify::send_text_alert(&http, &settings, "whitelist_direct_transfer", alert_title, &text).await;
    });
}

/// The web record of a blocked-number call: fixed text, no LLM.
fn save_reject_list_notes(state: &AppState, record: &CallRecord) {
    if !record.events.iter().any(|e| e == "reject_list") {
        return;
    }
    // Refused while it rang (`reject_mode` `decline`): nothing was played.
    let declined = record.events.iter().any(|e| e == "reject_list_declined");
    let rt = state.settings_store.snapshot();
    let number = display_caller_id(&record.caller_id).to_string();
    // Number and reason on lines of their own.
    let reason = settings_store::reject_reason_on(rt.pending_rejects(), &record.caller_id, record.sim_country.as_deref());
    // The record is the owner's; the announcement quoted is what the caller heard.
    let lang = locale::notify_lang();
    let p = locale::words(lang);
    let announce = voice_preview::reject_spoken_text(&state.previews, &rt);
    let summary = if declined {
        let reason = reason
            .map(|r| format!("\n{}{}{r}", p.n_reason, p.sep))
            .unwrap_or_default();
        let sep = p.sep.as_str();
        format!(
            "{}{sep}{number}{reason}\n{}{sep}{}\n{}{sep}{}",
            p.s_caller,
            p.s_matter,
            p.n_blocked,
            p.s_reply,
            p.bl_declined_reply
        )
    } else if lang.is_zh() {
        // Chinese records keep their own wording of the matter and the reply.
        let reason = reason.map(|r| format!("\n原因：{r}")).unwrap_or_default();
        let text = format!(
            "對方：{number}{reason}\n事情：黑名單來電，播「{announce}」後掛斷\nAI 回覆：沒有接（沒用 AI）\n要處理：{}",
            p.s_call_back_if_needed
        );
        if lang == locale::Lang::ZhCn { zh_convert::to_cn(&text) } else { text }
    } else {
        let reason = reason
            .map(|r| format!("\n{}{}{r}", p.n_reason, p.sep))
            .unwrap_or_default();
        let sep = p.sep.as_str();
        format!(
            "{}{sep}{number}{reason}\n{}{sep}{}\n{}{sep}{}",
            p.s_caller,
            p.s_matter,
            p.n_blocked,
            p.s_reply,
            p.n_blocked_done.replace("{}", &announce)
        )
    };
    let notes = calls::CallNotes {
        summary,
        dialogue: String::new(),
        model_dialogue: String::new(),
        model_checked: false,
        dialogue_translations: Vec::new(),
        dialogue_unheard: Vec::new(),
        dialogue_starts_ms: Vec::new(),
        owner_notes: Vec::new(),
        recording_text: String::new(),
        end_hint: if declined {
            p.bl_declined_hint.clone()
        } else {
            p.bl_announced_hint.clone()
        },
        source: "reject_list".to_string(),
        summary_retry_at: None,
        updated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        calendar: None,
        appointment: None,
    };
    let calls = state.calls.clone();
    let id = record.id.clone();
    tokio::spawn(async move {
        match calls.save_notes(&id, &notes).await {
            Ok(()) => info!("call notes saved id={id} source=reject_list"),
            Err(e) => warn!("call notes save failed id={id}: {e:#}"),
        }
    });
}



/// Wait briefly for warm setup, then open Gemini speech to telephony (never mid-greet).
#[allow(clippy::too_many_arguments)]
fn unmute_gemini_after_greet(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_started: &mut bool,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    gemini_transcript: &Arc<std::sync::Mutex<String>>,
    gemini_uplink_tx: &Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    sample_rate: u32,
    gemini_audio_open: &Arc<AtomicBool>,
    gemini_audio_opened_at: &GeminiAudioOpenedAt,
    gemini_setup_ready: &Arc<AtomicBool>,
    gemini_connect_failed: &Arc<AtomicBool>,
    gemini_prewarmed: &mut bool,
    media_call_guard: &MediaCallGuard,
) {
    if !media_call_guard.is_current() {
        info!("IVR UnmuteAfterGreet skipped for stale media call serial={serial}");
        return;
    }
    if *hold_started {
        warn!("IVR UnmuteAfterGreet ignored serial={serial} (already hold_started)");
        return;
    }
    // Claim the AI arm so auto-AI cannot double-fire while we brief-wait.
    *hold_started = true;
    *gemini_prewarmed = false; // consumed

    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    let audio_open = gemini_audio_open.clone();
    let audio_opened_at = gemini_audio_opened_at.clone();
    let setup_ready = gemini_setup_ready.clone();
    let connect_failed = gemini_connect_failed.clone();
    let cancel = hold_cancel.clone();
    let media_call_guard = media_call_guard.clone();
    let gemini_transcript = gemini_transcript.clone();
    let gemini_uplink_tx = gemini_uplink_tx.clone();

    tokio::spawn(async move {
        // Brief wait only if warm setup lagged entire greet duration (normally 0).
        // Persona mode unmutes ~400ms after answer (no greeting to hide setup behind),
        // so allow the WS connect + setup more time before falling back to voicemail.
        let wait_ms: u64 = if state.settings_store.snapshot().persona_flow_active() {
            5_000
        } else {
            2_000
        };
        let wait_t0 = tokio::time::Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        while !setup_ready.load(Ordering::Relaxed)
            && !connect_failed.load(Ordering::Relaxed)
            && tokio::time::Instant::now() < deadline
        {
            if !media_call_guard.is_current() {
                info!("IVR UnmuteAfterGreet invalidated serial={serial}");
                return;
            }
            if cancel
                .as_ref()
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
            {
                info!("IVR UnmuteAfterGreet aborted (cancel) serial={serial}");
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        if !media_call_guard.is_current() {
            info!("IVR UnmuteAfterGreet invalidated after wait serial={serial}");
            return;
        }

        if connect_failed.load(Ordering::Relaxed) || !setup_ready.load(Ordering::Relaxed) {
            warn!(
                "IVR UnmuteAfterGreet serial={serial} Gemini not ready (failed={} ready={} waited_ms={}) → VM",
                connect_failed.load(Ordering::Relaxed),
                setup_ready.load(Ordering::Relaxed),
                wait_t0.elapsed().as_millis()
            );
            if cancel
                .as_ref()
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
            {
                return;
            }
            // It failed (not just slow): when it picked a model for this call's
            // next try (a fallback model, or 4 again without the 3.8 fallback), a
            // fresh session on it (same call, number and cancel flag) before
            // voicemail. Its own end goes to voicemail if that one fails too.
            if connect_failed.load(Ordering::Relaxed) {
                if let (Some(cfg), Some(c)) = (take_prewarm_cold_cfg(&serial), cancel.as_ref()) {
                    let go = {
                        let Some(_lease) = media_call_guard.lease_current().await else {
                            return;
                        };
                        claim_live_ai(&phase)
                    };
                    if go {
                        let rt = state.settings_store.snapshot();
                        let model = cfg.model.clone();
                        let snap = call_data(&active_call).await;
                        let started = call_snap::sync_scope(snap, || {
                            spawn_gemini_fresh_retry(
                                &sink,
                                &state,
                                &serial,
                                &active_call,
                                c,
                                &gemini_uplink_tx,
                                &gemini_transcript,
                                cfg,
                                sample_rate,
                                &audio_open,
                                &audio_opened_at,
                                &setup_ready,
                                &connect_failed,
                                Some((phase.clone(), busy.clone())),
                                u64::from(state.settings.goodbye_hangup_delay_ms),
                                &media_call_guard,
                                rt.persona_flow_active(),
                                "pickup session failed",
                                false,
                                false,
                            )
                        });
                        if started {
                            info!("IVR UnmuteAfterGreet serial={serial} pickup session failed → fallback session model={model}");
                            return;
                        }
                    }
                }
            }
            if let Some(c) = cancel.as_ref() {
                c.store(true, Ordering::Relaxed);
            }
            if !media_call_guard.is_current() {
                return;
            }
            start_voicemail_intro_for_gemini(
                &sink,
                &state,
                &serial,
                &phase,
                &busy,
                &active_call,
                &media_call_guard,
            );
            return;
        }

        let Some(phase_lease) = media_call_guard.lease_current().await else {
            return;
        };
        {
            let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(
                *p,
                IvrPhase::Done
                    | IvrPhase::Goodbye
                    | IvrPhase::VoicemailIntro
                    | IvrPhase::VoicemailRecord
            ) {
                info!("IVR UnmuteAfterGreet skipped serial={serial} phase={p:?}");
                return;
            }
            *p = IvrPhase::LiveAi;
        }
        drop(phase_lease);
        {
            let Some(_call_lease) = media_call_guard.lease_current().await else {
                return;
            };
            let mut slot = active_call.lock().await;
            if let Some(c) = slot.as_mut() {
                c.set_ai_segment_active(true);
                c.push_event("gemini_unmute_after_greet");
            }
        }
        // ★ Open dialogue: warm prebuf + greets already kicked; downlink may reach telephony.
        let Some(_open_lease) = media_call_guard.lease_current().await else {
            return;
        };
        if let Ok(mut opened_at) = audio_opened_at.lock() {
            *opened_at = Some(tokio::time::Instant::now());
        }
        audio_open.store(true, Ordering::Relaxed);
        info!(
            "IVR unmute serial={serial} audio_open=true waited_ms={} first_inject_gate_open (prebuf flush if any)",
            wait_t0.elapsed().as_millis()
        );
    });
}

/// `incoming` (phone still ringing): start the call's Gemini session now so its
/// 「喂？」 is generated and held when the media hello arrives after pickup. Same
/// gates as the hello path: persona mode, Gemini ready, caller ID route = answer.
fn start_ring_prewarm(
    state: &AppState,
    serial: &str,
    caller_id: &str,
    sample_rate: u32,
    rt: &RuntimeSettings,
    ring_ms: u32,
    calendar: Option<phone_calendar::Capability>,
) -> Option<u64> {
    // The call's data, before anything of it is read: pickup, reconnect and the
    // summary keep this one.
    let snap = call_snap::for_this_call();
    // `incoming` often comes before the phone has looked up the SIM: the SIM of the
    // phone's last call stands in, and the pickup checks the guess
    // (`RingPrewarmRegistry::take`).
    let sim = call_sim_country(serial)
        .or_else(|| phone_region::last_sim(&canonical_device_serial(serial)));
    if !rt.gemini_ring_prewarm
        || !rt.persona_flow_active()
        || !state.settings.agent_mode.is_transfer()
        || !rt.gemini_live_enabled
        || !rt.gemini_key_set()
        || cid_route_on_hello(
            serial,
            caller_id,
            rt.answer_unknown_callers,
            reject_listed_on_sim(rt, caller_id, sim.as_deref(), None),
        ) != CidRoute::Greet
    {
        return None;
    }
    // The prompts are read from the call's data (`call_snap::sync_scope`), and
    // the session reads it to its end (`start_gemini_session_core`).
    let mut plan = call_snap::sync_scope(snap.clone(), || caller_plan(rt, caller_id, sim.as_deref()));
    plan.calendar = appointments::calendar_accept(rt, calendar);
    plan.changes = caller_may_change(state, rt, calendar, caller_id, serial);
    let cfg = GeminiRetryCfg {
        api_key: rt.gemini_api_key.clone(),
        model: rt.gemini_live_model.clone(),
        // A SIM's own number in that SIM's language (setting `sim_languages`).
        system: call_snap::sync_scope(snap.clone(), || call_prompt(rt, plan.lang.prompt_lang, plan.calendar.is_some())),
        voice_name: if rt.gemini_voice_name.trim().is_empty() {
            gemini_live::default_voice_name().to_string()
        } else {
            rt.gemini_voice_name.clone()
        },
        lang: plan.lang.clone(),
        caller_id: caller_id.to_string(),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let transcript = Arc::new(std::sync::Mutex::new(String::new()));
    let audio_open = Arc::new(AtomicBool::new(false));
    let audio_opened_at: GeminiAudioOpenedAt = Arc::new(std::sync::Mutex::new(None));
    let setup_ready = Arc::new(AtomicBool::new(false));
    let (up_tx, up_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let goodbye_hangup_delay_ms = u64::from(rt.goodbye_hangup_delay_ms);
    info!(
        "Ring prewarm Gemini start serial={serial} caller={} model={} voice={} phone_sr={sample_rate} answer_ring_ms={ring_ms} (「喂？」 held until pickup)",
        urgent_call::masked(caller_id),
        if cfg.model.trim().is_empty() {
            gemini_live::default_model()
        } else {
            cfg.model.as_str()
        },
        cfg.voice_name,
    );
    let core = call_snap::sync_scope(snap.clone(), || {
        start_gemini_session_core(
            serial,
            rt,
            &cfg,
            sample_rate,
            true,
            cancel.clone(),
            up_rx,
            transcript.clone(),
            audio_open.clone(),
            audio_opened_at.clone(),
            setup_ready.clone(),
            goodbye_hangup_delay_ms,
            Arc::new(AtomicBool::new(false)),
            None,
            None,
            None,
            state.trtc_talk.clone(),
            calendar_link(state, calendar),
        )
    });
    let id = state.ring_prewarm.insert(
        serial,
        RingPrewarm {
            id: 0,
            caller_id: caller_id.to_string(),
            sample_rate,
            started: tokio::time::Instant::now(),
            core,
            up_tx,
            cancel,
            transcript,
            audio_open,
            audio_opened_at,
            setup_ready,
            connect_failed: Arc::new(AtomicBool::new(false)),
            cfg,
            plan,
            persona: true,
            goodbye_hangup_delay_ms,
            snap,
        },
    );
    let registry = state.ring_prewarm.clone();
    let serial = serial.to_string();
    let ttl = Duration::from_millis(u64::from(ring_ms)) + RING_PREWARM_GRACE;
    tokio::spawn(async move {
        tokio::time::sleep(ttl).await;
        registry.cancel(&serial, Some(id), "not answered");
    });
    Some(id)
}

/// Pickup of a call whose Gemini session started while it rang: this media call
/// takes the session over. Its 「喂？」 is already held, so UnmuteAfterGreet plays
/// it right after the answer settle. `caller_id`: the hello's number, which the
/// session reads from now on. False = not adopted (session stopped).
#[allow(clippy::too_many_arguments)]
async fn adopt_ring_prewarm(
    pw: RingPrewarm,
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    caller_id: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    gemini_transcript: &mut Arc<std::sync::Mutex<String>>,
    gemini_uplink_tx: &Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    gemini_audio_open: &mut Arc<AtomicBool>,
    gemini_audio_opened_at: &mut GeminiAudioOpenedAt,
    gemini_setup_ready: &mut Arc<AtomicBool>,
    gemini_connect_failed: &mut Arc<AtomicBool>,
    gemini_prewarmed: &mut bool,
    media_call_guard: &MediaCallGuard,
) -> bool {
    if !media_call_guard.is_current() || *gemini_prewarmed || hold_cancel.is_some() {
        pw.cancel.store(true, Ordering::Relaxed);
        warn!(
            "Ring prewarm not adopted serial={serial} id={} current={} prewarmed={} hold_cancel={}",
            pw.id,
            media_call_guard.is_current(),
            *gemini_prewarmed,
            hold_cancel.is_some()
        );
        return false;
    }
    let RingPrewarm {
        id,
        started,
        core,
        up_tx,
        cancel,
        transcript,
        audio_open,
        audio_opened_at,
        setup_ready,
        connect_failed,
        mut cfg,
        persona,
        goodbye_hangup_delay_ms,
        sample_rate,
        snap,
        ..
    } = pw;
    let _ = core.media_guard.set(media_call_guard.clone());
    let rang_caller = cfg.caller_id.clone();
    if take_hello_caller(&core, &mut cfg, caller_id) {
        info!(
            "Ring prewarm caller updated serial={serial} id={id} rang_caller={} hello_caller={}",
            urgent_call::masked(&rang_caller),
            urgent_call::masked(&cfg.caller_id)
        );
    }
    // The media hello says which SIM took the call: appointments text back from it.
    if let Some(book) = core.appointments.as_ref() {
        book.set_line(call_sim_country(serial), call_sim_sub_id(serial));
    }
    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = Some(up_tx);
    }
    *gemini_transcript = transcript.clone();
    live_text::started(serial, &transcript);
    *gemini_audio_open = audio_open.clone();
    *gemini_audio_opened_at = audio_opened_at.clone();
    *gemini_setup_ready = setup_ready.clone();
    *gemini_connect_failed = connect_failed.clone();
    *hold_cancel = Some(cancel.clone());
    *gemini_prewarmed = true;
    {
        let mut slot = active_call.lock().await;
        if let Some(c) = slot.as_mut() {
            c.share_barge_in_flag(core.barge_in.clone());
            if let Some(book) = core.appointments.as_ref() {
                book.on_record(&c.id);
            }
            // The call goes on with the data it started ringing with.
            c.adopt_snap(snap.clone());
            c.push_event("gemini_ring_prewarm");
        }
    }
    let opening_text = transcript
        .lock()
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    info!(
        "Ring prewarm adopted serial={serial} id={id} rang_ms={} setup_ready={} opening_stt={opening_text:?}",
        started.elapsed().as_millis(),
        setup_ready.load(Ordering::Relaxed),
        opening_text = log_text::Said(&opening_text)
    );
    // The rest of the call (its end, a fresh retry, the urgent call) reads the
    // data it started ringing with.
    tokio::spawn(call_snap::scope(
        snap,
        run_gemini_session_to_end(
            core,
            sink.clone(),
            state.clone(),
            serial.to_string(),
            active_call.clone(),
            cancel,
            gemini_uplink_tx.clone(),
            transcript,
            Some(cfg),
            sample_rate,
            audio_open,
            audio_opened_at,
            setup_ready,
            connect_failed,
            true,
            Some((phase.clone(), busy.clone())),
            goodbye_hangup_delay_ms,
            media_call_guard.clone(),
            persona,
        ),
    ));
    true
}

/// The media hello's number replaces the one a ring prewarm started with (empty
/// or the previous call's; [`RingPrewarmRegistry::take`] checked it leads to the
/// same set-up): the carrier-prompt check and a fresh retry read it from now on.
/// An empty hello number keeps the ringing one. True when it changed.
fn take_hello_caller(core: &GeminiSessionCore, cfg: &mut GeminiRetryCfg, hello: &str) -> bool {
    let hello = hello.trim();
    if hello.is_empty() || hello == cfg.caller_id.trim() {
        return false;
    }
    *core.caller.lock().unwrap_or_else(|e| e.into_inner()) = hello.to_string();
    cfg.caller_id = hello.to_string();
    true
}

/// ConnectAtAnswer: start Gemini WS + setup while period greeting plays.
/// Speech stays muted until UnmuteAfterGreet (full greet PCM). Silent to caller.
fn start_gemini_connect_at_answer(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    rt: &Arc<RuntimeSettings>,
    gemini_transcript: &Arc<std::sync::Mutex<String>>,
    gemini_uplink_tx: &Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    sample_rate: u32,
    gemini_audio_open: &Arc<AtomicBool>,
    gemini_audio_opened_at: &GeminiAudioOpenedAt,
    gemini_setup_ready: &Arc<AtomicBool>,
    gemini_connect_failed: &Arc<AtomicBool>,
    gemini_prewarmed: &mut bool,
    media_call_guard: &MediaCallGuard,
    caller_id: &str,
) {
    if !media_call_guard.is_current() {
        info!("ConnectAtAnswer skipped for stale media call serial={serial}");
        return;
    }
    let use_gemini = rt.gemini_live_enabled && rt.gemini_key_set();
    if !use_gemini {
        info!("ConnectAtAnswer skip serial={serial} (Gemini off or no key)");
        return;
    }
    if *gemini_prewarmed || hold_cancel.is_some() {
        warn!(
            "ConnectAtAnswer skip serial={serial} prewarmed={} hold_cancel={}",
            *gemini_prewarmed,
            hold_cancel.is_some()
        );
        return;
    }
    if let Ok(mut g) = gemini_transcript.lock() {
        g.clear();
    }
    live_text::started(serial, gemini_transcript);
    if let Ok(mut opened_at) = gemini_audio_opened_at.lock() {
        *opened_at = None;
    }
    gemini_audio_open.store(false, Ordering::Relaxed);
    gemini_setup_ready.store(false, Ordering::Relaxed);
    gemini_connect_failed.store(false, Ordering::Relaxed);
    *gemini_prewarmed = true;

    // Do NOT set hold_started / LiveAi here — greets gate + DTMF rules stay on PlayPrompt.
    let cancel = Arc::new(AtomicBool::new(false));
    *hold_cancel = Some(cancel.clone());
    let (up_tx, up_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = Some(up_tx);
    }

    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let active_call = active_call.clone();
    let phase = phase.clone();
    let busy = busy.clone();
    let api_key = rt.gemini_api_key.clone();
    // A ring prewarm of this call that failed may have picked another model for it.
    let model = call_live_model(&serial, &rt.gemini_live_model);
    let voice_name = if rt.gemini_voice_name.trim().is_empty() {
        gemini_live::default_voice_name().to_string()
    } else {
        rt.gemini_voice_name.clone()
    };
    let goodbye_hangup_delay_ms = u64::from(state.settings.goodbye_hangup_delay_ms);
    let gemini_uplink_tx = gemini_uplink_tx.clone();
    let gemini_transcript = gemini_transcript.clone();
    let audio_open = gemini_audio_open.clone();
    let audio_opened_at = gemini_audio_opened_at.clone();
    let setup_ready = gemini_setup_ready.clone();
    let connect_failed = gemini_connect_failed.clone();
    let media_call_guard = media_call_guard.clone();
    let persona = rt.persona_flow_active()
        || fulfill::voicemail_callback_pending(&serial)
        || appointments::callback_pending_on(&serial);
    let caller_id = caller_id.to_string();

    info!(
        "ConnectAtAnswer Gemini warm start serial={serial} persona={persona} model={} voice={} phone_sr={sample_rate} (mute until UnmuteAfterGreet)",
        if model.trim().is_empty() {
            gemini_live::default_model()
        } else {
            model.as_str()
        },
        voice_name,
    );

    tokio::spawn(async move {
        if !media_call_guard.is_current() {
            info!("ConnectAtAnswer spawn invalidated serial={serial}");
            return;
        }
        let snap = call_data(&active_call).await;
        call_snap::scope(snap, spawn_gemini_session_tasks(
            sink,
            state,
            serial,
            active_call,
            cancel,
            up_rx,
            gemini_uplink_tx,
            gemini_transcript,
            api_key,
            model,
            None, // the call's prompt, made from the call's data
            sample_rate,
            audio_open,
            audio_opened_at,
            setup_ready,
            connect_failed,
            true,                // prewarm: fail before unmute only marks failed flag
            Some((phase, busy)), // post-unmute fail → VM
            voice_name,
            goodbye_hangup_delay_ms,
            media_call_guard,
            persona,
            true, // 0 audio after unmute → one fresh Live session first
            caller_id,
        ))
        .await;
    });
}

/// The data the call in `active_call` reads ([call_snap]); the one published
/// last when the slot is empty.
async fn call_data(active_call: &ActiveCallSlot) -> Arc<call_snap::CallSnap> {
    match active_call.lock().await.as_ref() {
        Some(c) => c.snap(),
        None => call_snap::for_this_call(),
    }
}

/// Shared Gemini Live runtime (warm or cold): session + paced downlink player.
/// Runs inside the call's `call_snap::scope` (its callers set it): the
/// prompts, the session and the call's end read the call's data. `system`:
/// the prompt of a fresh retry (made from the same data); None makes it here.
async fn spawn_gemini_session_tasks(
    sink: WsSink,
    state: AppState,
    serial: String,
    active_call: ActiveCallSlot,
    cancel: Arc<AtomicBool>,
    up_rx: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    gemini_uplink_tx: Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    gemini_transcript: Arc<std::sync::Mutex<String>>,
    api_key: String,
    model: String,
    system: Option<String>,
    sample_rate: u32,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: GeminiAudioOpenedAt,
    setup_ready: Arc<AtomicBool>,
    connect_failed: Arc<AtomicBool>,
    prewarm: bool,
    fail_vm: Option<(Arc<std::sync::Mutex<IvrPhase>>, Arc<Mutex<()>>)>,
    voice_name: String,
    goodbye_hangup_delay_ms: u64,
    media_call_guard: MediaCallGuard,
    persona: bool,
    fresh_retry_left: bool,
    caller_id: String,
) {
    if !media_call_guard.is_current() {
        info!("Gemini session spawn skipped for stale media call serial={serial}");
        return;
    }
    let rt = state.settings_store.snapshot();
    // The AI's call-back with an appointment's answer: only the call this phone
    // reported dialing for it (`outbound_ready` with its task and number) —
    // never an incoming call or a ring prewarm (which starts elsewhere).
    // A to-do's phone call-back (a voicemail answered by phone) the same way.
    // Its script is handed out once; a session started again on the same call
    // (the first one never got through) follows the one that call has.
    let on_record = active_call.lock().await.as_ref().map(|c| c.id.clone()).unwrap_or_default();
    let again = appointments::callback_again(&serial, &on_record);
    if let Some(cb) = &again {
        info!("call-back session started again on its call serial={serial} task_id={} errand={}", cb.task_id, cb.errand);
    }
    let callback = match again {
        Some(cb) => Some(cb),
        None => match appointments::callback_for_call(&serial, &caller_id).await {
            Some(cb) => Some(cb),
            None => match voicemail_script_caller(state.control.as_ref(), &serial, &caller_id).await {
                Some(cid) => {
                    fulfill::voicemail_callback_for_call(state.control.as_ref(), &serial, &cid).await
                }
                None => None,
            },
        },
    };
    // A call we placed whose script is not to be had is hung up: the answering
    // prompt would tell the person we called that the owner cannot come to the phone.
    if callback.is_none() && appointments::is_our_own_call(&serial, &caller_id, &on_record) {
        warn!("our own call without its script serial={serial} — hang up, it is not answered as a call coming in");
        cancel.store(true, Ordering::Relaxed);
        connect_failed.store(true, Ordering::Relaxed);
        push_call_events(&active_call, &media_call_guard, &[appointments::AI_CALLBACK_EVENT.to_string()]).await;
        match fail_vm.as_ref() {
            Some((phase, _)) => persona_ai_unavailable_hangup(&sink, &state, &serial, phase, &active_call, &media_call_guard).await,
            None => send_hangup_with_retries(&sink, &serial, "persona_ai_unavailable", 3, Some(&media_call_guard)).await,
        }
        return;
    }
    let mut errand = None;
    let persona = persona || callback.is_some();
    if let Some(cb) = &callback {
        info!("appointment call-back session serial={serial} task_id={} errand={}", cb.task_id, cb.errand);
        let mut record_id = String::new();
        if let Some(c) = active_call.lock().await.as_mut() {
            c.push_event(appointments::AI_CALLBACK_EVENT);
            if cb.errand {
                c.push_event(errands::ERRAND_EVENT);
            }
            record_id = c.id.clone();
        }
        if cb.errand {
            // Only a call the errand still wants (not cancelled, deleted or over),
            // on the SIM it was given (the media hello says which one the phone
            // used): anything else is hung up at once, before the AI starts.
            let (sim_sub, sim_country) = (call_sim_sub_id(&serial), call_sim_country(&serial));
            let gate = state.errands.call_gate(&cb.task_id, sim_sub, sim_country.as_deref());
            if gate != errands::CallGate::Go {
                info!("errand call not wanted serial={serial} id={} gate={gate:?} — hang up", cb.task_id);
                cancel.store(true, Ordering::Relaxed);
                let why = if gate == errands::CallGate::WrongSim { "errand_wrong_sim" } else { "errand_cancelled" };
                send_hangup_with_retries(&sink, &serial, why, 3, Some(&media_call_guard)).await;
                // Its outbound call ends here: nothing of it may stay on the phone
                // for the phone's next call.
                let eff = rt.effective(&state.settings);
                let ctx = appointments::CallbackCtx {
                    http: &state.http,
                    settings: &eff,
                    tasks: state.task_store.as_ref(),
                    control: state.control.as_ref(),
                    errands: Some(state.errands.as_ref()),
                };
                errands::gated_call(&ctx, &state.errands, &cb.task_id, gate, sim_sub, sim_country.as_deref()).await;
                return;
            }
            errand = Some(state.errands.attach_call(&cb.task_id, &record_id));
        }
        // This call's summary ends this call-back (by the call's own record).
        appointments::note_call_task(&record_id, &cb.task_id);
        appointments::keep_call_script(&record_id, cb);
    }
    // Started at pickup: the media hello has reported the SIM (when the app does).
    // An appointment's call-back speaks the language its script is in (the call
    // it answers, else the setting's: appointments::callback_lang), whatever the
    // number and the SIM suggest. An errand's call plans its languages as any call.
    let lang = match callback.as_ref().filter(|c| !c.errand).and_then(|c| c.lang) {
        Some(spoken) => callback_lang_plan(&rt, spoken, call_sim_country(&serial).as_deref()),
        None => call_lang_plan(&rt, &caller_id, call_sim_country(&serial).as_deref()),
    };
    let calendar = appointments::calendar_of(&state.task_store, &state.control, &serial).await;
    let looks = persona && callback.is_none() && appointments::calendar_accept(&rt, calendar).is_some();
    // A SIM's own number in that SIM's language (setting `sim_languages`): the
    // call's prompt in it. A call-back follows its own script. Made here, from
    // the call's data (a fresh retry brings the one made for the call).
    let system = match (lang.prompt_lang, system) {
        (Some(l), _) if callback.is_none() => call_prompt(&rt, Some(l), looks),
        (_, Some(system)) => system,
        (_, None) => call_prompt(&rt, None, looks),
    };
    let cfg = GeminiRetryCfg {
        api_key,
        model,
        system,
        voice_name,
        lang,
        caller_id,
    };
    // Set by the call's echo check once the caller may talk over the AI.
    let barge_in = match active_call.lock().await.as_ref() {
        Some(c) => c.barge_in_flag(),
        None => Arc::new(AtomicBool::new(false)),
    };
    let core = start_gemini_session_core(
        &serial,
        &rt,
        &cfg,
        sample_rate,
        persona,
        cancel.clone(),
        up_rx,
        gemini_transcript.clone(),
        audio_open.clone(),
        audio_opened_at.clone(),
        setup_ready.clone(),
        goodbye_hangup_delay_ms,
        barge_in,
        Some(media_call_guard.clone()),
        callback.as_ref().map(|c| c.script.clone()),
        errand,
        state.trtc_talk.clone(),
        calendar_link(&state, calendar),
    );
    if let (Some(book), Some(c)) = (core.appointments.as_ref(), active_call.lock().await.as_ref()) {
        book.on_record(&c.id);
    }
    // Kept for one fresh-socket retry if this session never delivers audio
    // (not for a call-back: nobody may have answered). An errand's call only
    // when its session broke: one that ended without a word had nobody to talk to.
    let retry_cfg = (fresh_retry_left && callback.as_ref().is_none_or(|c| c.errand)).then_some(cfg);
    run_gemini_session_to_end(
        core,
        sink,
        state,
        serial,
        active_call,
        cancel,
        gemini_uplink_tx,
        gemini_transcript,
        retry_cfg,
        sample_rate,
        audio_open,
        audio_opened_at,
        setup_ready,
        connect_failed,
        prewarm,
        fail_vm,
        goodbye_hangup_delay_ms,
        media_call_guard,
        persona,
    )
    .await;
}

/// A Live session task plus what the player / completion side needs from it.
/// Started at pickup (media hello) or, ring prewarm, while the phone still rings.
struct GeminiSessionCore {
    session: tokio::task::JoinHandle<anyhow::Result<gemini_live::SessionEndReason>>,
    dl_rx: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    /// Media call allowed to receive the audio; a ring prewarm gets it at pickup.
    media_guard: Arc<std::sync::OnceLock<MediaCallGuard>>,
    force_hangup: Arc<AtomicBool>,
    delivered_bytes: Arc<AtomicU64>,
    play_head: Arc<gemini_live::DownlinkPlayHead>,
    stall_engaged: Arc<AtomicBool>,
    /// How the call was judged as sales / scam (for the call record).
    stall_judgement: Arc<std::sync::Mutex<Option<calls::ScamJudgement>>>,
    barge_in: Arc<AtomicBool>,
    /// What the caller agrees to on this call (appointments on), for the call record.
    appointments: Option<Arc<appointments::CallAppointments>>,
    /// The caller's number as the session reads it (the carrier-prompt check): a
    /// ring prewarm's is replaced by the media hello's at adoption.
    caller: Arc<std::sync::Mutex<String>>,
    /// Set once when a Whitelist caller (`whitelist_mode == "emergency"`) states an emergency.
    urgent_reason: Arc<std::sync::Mutex<Option<String>>>,
    /// Whitelist urgent call (`whitelist_mode` emergency with the owner's number set) on this call.
    urgent_call: Option<Arc<urgent_call::CallCtl>>,
    /// [`RuntimeSettings::scam_defence`] as the session was started with it.
    scam_defence: bool,
}

/// Record event of a call that was not defended against sales / scam (shop mode).
const SCAM_DEFENCE_OFF: &str = "scam_defence_off";

/// The base prompt of an answered call, in `lang` (None: the setting's).
/// `calendar`: the call looks at the phone's calendar
/// ([`appointments::calendar_accept`]), so what it says of the owner's time comes
/// from there: the one place that picks between the prompts for the two.
fn call_prompt(rt: &RuntimeSettings, lang: Option<locale::Lang>, calendar: bool) -> String {
    rt.gemini_system_prompt_for_call_with(lang, calendar)
}

/// What a call's appointments need to look at the phone's calendar.
fn calendar_link(state: &AppState, phone: Option<phone_calendar::Capability>) -> appointments::CalendarLink {
    appointments::CalendarLink {
        phone,
        port: state.control.as_ref().clone(),
        store: state.task_store.clone(),
        calls: state.calls.clone(),
        http: state.http.clone(),
    }
}

/// `c` for a call not defended against sales / scam: the caller reads as one the
/// owner marked safe, so nothing is checked, stalled, marked or remembered.
/// Stalling stays on for an answered call only for its hang-up on a recording or
/// voice menu: no verdict ever comes to stall on.
fn without_scam_defence(mut c: gemini_live::StallCfg, errand: bool) -> gemini_live::StallCfg {
    c.shop = true;
    c.play_along |= !errand;
    c.review_without_keywords = false;
    let known = c.caller_context.take();
    c.caller_context = Some(gemini_live::CallerContextFn(Arc::new(move || {
        let mut ctx = known.as_ref().map(|f| (f.0)()).unwrap_or_default();
        ctx.owner_safe = true;
        ctx
    })));
    c
}

#[allow(clippy::too_many_arguments)]
fn start_gemini_session_core(
    serial: &str,
    rt: &RuntimeSettings,
    cfg: &GeminiRetryCfg,
    sample_rate: u32,
    persona: bool,
    cancel: Arc<AtomicBool>,
    up_rx: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    transcript: Arc<std::sync::Mutex<String>>,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: GeminiAudioOpenedAt,
    setup_ready: Arc<AtomicBool>,
    goodbye_hangup_delay_ms: u64,
    barge_in: Arc<AtomicBool>,
    media_guard: Option<MediaCallGuard>,
    callback_script: Option<String>,
    errand: Option<Arc<errands::CallHooks>>,
    reply_metrics: Arc<TrtcTalkMetrics>,
    calendar: appointments::CalendarLink,
) -> GeminiSessionCore {
    // The AI's own call-back with an appointment's answer
    // (`appointments::callback_for_call`): its script instead of the answering
    // prompt, no opening while it rings, and no appointments, sales stalling
    // or international carrier-prompt wait on that call.
    let callback_cfg = callback_script.map(|system| GeminiRetryCfg { system, ..cfg.clone() });
    let is_callback = callback_cfg.is_some();
    let cfg = callback_cfg.as_ref().unwrap_or(cfg);
    // Persona mode has no fixed clock, only the call-length safety cap. Sales / scam
    // calls are judged on every persona call (not AI call-backs); stalling (setting
    // persona_stall_spam) swaps in its prompt once one is.
    let stall_engaged = Arc::new(AtomicBool::new(false));
    let stall_judgement: Arc<std::sync::Mutex<Option<calls::ScamJudgement>>> = Default::default();
    let urgent_reason: Arc<std::sync::Mutex<Option<String>>> = Default::default();
    let persona_max_secs = rt.persona_max_secs();
    let server_vad = rt.gemini_server_vad;
    let thinking_level = rt.gemini_thinking_level.clone();
    let caller_slot = Arc::new(std::sync::Mutex::new(cfg.caller_id.clone()));
    let sim_init = call_sim_country(serial)
        .or_else(|| phone_region::last_sim(&canonical_device_serial(serial)));
    let force_stall = contacts::is_force_stall(&cfg.caller_id, sim_init.as_deref()).is_some();
    let scam_defence = rt.scam_defence(force_stall);
    // A caller who may be forwarded (urgent_call::transfer_target) and whose call
    // the AI answers (urgent_call::handling: a computer's `whitelist_mode`
    // emergency, the phone's `urgent_prompt` / `forward_number`, and on the phone
    // a number not in the contacts with `ring_phone`): the urgent part of the
    // prompt, the alert and the call to the owner. Calls answered for the owner
    // only: not the AI's own call-backs and errands.
    let embedded = crate::config::is_embedded();
    let urgent_handled = (persona && !is_callback && errand.is_none())
        .then(|| urgent_call::transfer_target_in(rt, &cfg.caller_id, sim_init.as_deref(), embedded))
        .flatten()
        .and_then(|t| {
            let how = urgent_call::handling(rt, t.who, embedded)?;
            matches!(how, urgent_call::Handling::AiThenTakeover | urgent_call::Handling::AiThenDial).then_some((t, how))
        });
    let local_urgent_mode = urgent_handled
        .as_ref()
        .is_some_and(|(_, how)| *how == urgent_call::Handling::AiThenTakeover);
    let urgent_target = urgent_handled.map(|(t, _)| t);
    // A number not in the contacts: one call to the owner per STRANGER_DIAL_EVERY.
    let urgent_key = urgent_target
        .as_ref()
        .filter(|t| t.who == urgent_call::TransferWho::Stranger)
        .map(|_| urgent_call::stranger_key(&cfg.caller_id, sim_init.as_deref()));
    // Urgent call: decided when the session starts (with the prompt that tells the
    // AI to ask the caller to hold on, or that the owner will call back).
    let urgent_will_call = urgent_target.as_ref().is_some_and(|t| {
        if local_urgent_mode {
            urgent_call::will_dial_local(
                t,
                urgent_key.as_deref().unwrap_or_default(),
                urgent_call::stranger_dials(),
                std::time::Instant::now(),
            )
        } else if embedded {
            // The phone dials the number only when it reads as one.
            urgent_call::forward_number_for(rt, sim_init.as_deref()).is_some()
                && urgent_call::will_dial_local(
                    t,
                    urgent_key.as_deref().unwrap_or_default(),
                    urgent_call::stranger_dials(),
                    std::time::Instant::now(),
                )
        } else {
            urgent_call::will_dial(
                rt,
                t,
                urgent_key.as_deref().unwrap_or_default(),
                urgent_call::stranger_dials(),
                std::time::Instant::now(),
            )
        }
    });
    if let Some(t) = &urgent_target {
        info!(
            "urgent forwarding on this call serial={serial} who={:?} will_call={urgent_will_call}",
            t.who
        );
    }
    let urgent_prompt = urgent_target.as_ref().map(|t| (t.who, urgent_will_call));
    let urgent_ctl = urgent_will_call.then(|| {
        let ctl = match urgent_key.clone() {
            Some(key) => urgent_call::CallCtl::limited(key),
            None => urgent_call::CallCtl::default(),
        };
        let ctl = if scam_defence { ctl } else { ctl.without_scam_check() };
        Arc::new(if local_urgent_mode {
            ctl.taken_over_here()
        } else if urgent_call::forward_at_once(rt, embedded) {
            ctl.dialed_at_once()
        } else {
            ctl
        })
    });
    let stall_cfg = (persona && !is_callback).then(|| {
        let serial_for_ctx = serial.to_string();
        let caller_slot_for_ctx = caller_slot.clone();
        let urgent_slot = urgent_reason.clone();
        let number_withheld = !rt.gemini_caller_number;
        gemini_live::StallCfg {
            engaged: stall_engaged.clone(),
            force_start: force_stall,
            system_prompt: rt.persona_stall_system_prompt_in(cfg.lang.prompt_lang),
            model: rt.gemini_stall_model.clone(),
            max_secs: rt.persona_stall_max_secs(),
            play_along: rt.persona_stall_spam || force_stall,
            review_without_keywords: rt.scam_review_without_keywords,
            judgement: stall_judgement.clone(),
            caller_context: Some(gemini_live::CallerContextFn(Arc::new(move || {
                let caller = caller_slot_for_ctx
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let sim = call_sim_country(&serial_for_ctx)
                    .or_else(|| phone_region::last_sim(&canonical_device_serial(&serial_for_ctx)));
                let saved_contact = contacts::review_label(&caller, sim.as_deref());
                let saved_in_contacts = contacts::is_trusted_contact(&caller, sim.as_deref());
                // The owner's marks, earlier verdicts and number hints (scam database).
                let facts = scam_db::caller_facts(&caller, sim.as_deref());
                stall_review::CallerContext {
                    number: caller,
                    saved_contact,
                    saved_in_contacts,
                    number_notes: facts.notes,
                    owner_safe: facts.owner_safe,
                    flagged_before: facts.flagged_before,
                    owner_flagged: facts.owner_flagged,
                    number_withheld,
                }
            }))),
            urgent_transfer: urgent_target.is_some().then(|| {
                gemini_live::UrgentTransferFn(Arc::new(move |said: &str| {
                    if let Ok(mut g) = urgent_slot.lock() {
                        if g.is_none() {
                            *g = Some(said.trim().to_string());
                        }
                    }
                }))
            }),
            urgent_call: urgent_ctl.clone(),
            shop: rt.shop_mode,
        }
    });
    let stall_cfg = stall_cfg.map(|c| if scam_defence { c } else { without_scam_defence(c, errand.is_some()) });
    // Asked at pickup: by then the media hello has said which SIM took the call
    // (the ring prewarm starts before the phone knows) and which number calls.
    let intl_caller: gemini_live::IntlPromptCheck = {
        let serial = serial.to_string();
        let caller_slot = caller_slot.clone();
        let zh_tw = rt.lang() == locale::Lang::ZhTw;
        Box::new(move || {
            if !persona || is_callback {
                return false;
            }
            let caller = caller_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let sim = call_sim_country(&serial);
            let hold = gemini_live::expects_carrier_intl_prompt(zh_tw, &caller, sim.as_deref());
            if gemini_live::is_intl_caller(&caller) || hold {
                // How the check read the number on this SIM.
                let number = sim
                    .as_deref()
                    .and_then(|s| phone_region::normalize(&caller, Some(s)))
                    .map_or_else(|| "?".to_string(), |n| format!("{} ({})", urgent_call::masked(&n.e164), n.country));
                info!(
                    "intl caller serial={serial} caller={} number={number} sim_country={} → hold opening for carrier prompt={hold}",
                    urgent_call::masked(&caller),
                    sim.as_deref().unwrap_or("?")
                );
            }
            hold
        })
    };
    // Appointments (setting `appointment_mode`): normal persona calls only.
    let mut appointments = if persona && !is_callback {
        appointments::ApptSession::for_call(rt, &cfg.caller_id)
    } else {
        None
    };
    // A SIM's own number in that SIM's language: the appointment part in it too.
    if let Some(a) = appointments.as_mut() {
        a.set_prompt_lang(cfg.lang.prompt_lang);
    }
    // The SIM that took the call: a text back to the caller goes from it, and
    // its country reads a number without a country code. A ring prewarm sets it
    // again at pickup from the media hello.
    if let Some(a) = appointments.as_mut() {
        a.set_line(call_sim_country(serial), call_sim_sub_id(serial));
        a.use_calendar(rt, serial, &calendar);
        if force_stall {
            a.without_changes();
        }
    }
    // The opening language and the caller's speech-to-text hints, decided with the
    // call's config (a ring prewarm's is checked again at pickup).
    let lang_plan = cfg.lang.clone();
    if (persona && (lang_plan.opening.is_some() || lang_plan.local_hello.is_some())) || lang_plan.caller_stt.is_none() {
        info!(
            "caller languages serial={serial} caller={} opening={} caller_stt={}",
            urgent_call::masked(&cfg.caller_id),
            lang_plan
                .opening
                .map(|l| l.code())
                .or(lang_plan.local_hello.as_ref().map(|h| h.code.as_str()))
                .filter(|_| persona)
                .unwrap_or("-"),
            lang_plan
                .caller_stt
                .as_ref()
                .map_or_else(|| "auto".to_string(), |c| c.join(","))
        );
    }
    let appointment_book = appointments.as_ref().map(|a| a.book.clone());
    // For the `persona_prompt` log: how much of the prompt is the persona text
    // (the owner's or the built-in one; an errand's or a call-back's script has none).
    let user_prompt_chars = if persona && !is_callback && errand.is_none() {
        rt.persona_user_chars(cfg.lang.prompt_lang)
    } else {
        0
    };
    let force_hangup = Arc::new(AtomicBool::new(false));
    let delivered_bytes = Arc::new(AtomicU64::new(0));
    let play_head = gemini_live::DownlinkPlayHead::new();
    let guard_slot = Arc::new(std::sync::OnceLock::new());
    if let Some(g) = media_guard {
        let _ = guard_slot.set(g);
    }
    let (dl_tx, dl_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let session = {
        let cancel_for_run = cancel.clone();
        let cancel_for_cb = cancel;
        let audio_open_cb = audio_open.clone();
        let serial = serial.to_string();
        let GeminiRetryCfg {
            api_key,
            model,
            system,
            voice_name,
            ..
        } = cfg.clone();
        // A caller in the owner's contacts: the prompt says who it is. Normal calls
        // only: the sales / scam prompt the session may switch to has no such line.
        // The SIM as the ring prewarm reads it (the last one the phone reported while
        // the call rings), so the contact is the one its plan checks at pickup.
        // An errand's script names whom it calls itself.
        let system = session_system(
            rt,
            &serial,
            force_stall,
            persona,
            errand.is_some(),
            is_callback,
            &system,
            cfg.lang.prompt_lang,
            &cfg.caller_id,
            urgent_prompt,
        )
        .system;
        // The call's key first, then the backup keys it switches to at once.
        let api_keys = rt.gemini_key_pool(&api_key);
        let force_hangup = force_hangup.clone();
        let delivered_bytes = delivered_bytes.clone();
        let play_head = play_head.clone();
        let play_head_cb = play_head.clone();
        let guard_cb = guard_slot.clone();
        let barge_in = barge_in.clone();
        let urgent_cb = urgent_ctl.clone();
        // The session reads the data of the call it was started for (the
        // caller's `call_snap::scope` / `sync_scope`) to its end.
        call_snap::spawn_in_scope(async move {
            gemini_live::run_session(
                &api_keys,
                &model,
                &system,
                sample_rate,
                up_rx,
                move |pcm| {
                    // Double-gate: never inject before UnmuteAfterGreet.
                    // Whitelist urgent call: nothing from the AI while the phone dials
                    // the owner, or once the owner is on.
                    if cancel_for_cb.load(Ordering::Relaxed)
                        || pcm.is_empty()
                        || !audio_open_cb.load(Ordering::Relaxed)
                        || !guard_cb.get().is_some_and(MediaCallGuard::is_current)
                        || urgent_cb.as_ref().is_some_and(|c| c.ai_quiet())
                    {
                        return;
                    }
                    let n = pcm.len() as u64;
                    if dl_tx.send(pcm).is_err() {
                        cancel_for_cb.store(true, Ordering::Relaxed);
                    } else {
                        play_head_cb.enqueue(n);
                    }
                },
                cancel_for_run,
                &serial,
                Some(transcript),
                audio_open,
                audio_opened_at,
                setup_ready,
                &voice_name,
                goodbye_hangup_delay_ms,
                Some(force_hangup),
                delivered_bytes,
                play_head,
                persona,
                persona_max_secs,
                stall_cfg,
                server_vad,
                barge_in,
                &thinking_level,
                intl_caller,
                appointments,
                lang_plan,
                is_callback,
                errand,
                user_prompt_chars,
                reply_metrics,
            )
            .await
        })
    };
    GeminiSessionCore {
        session,
        dl_rx,
        media_guard: guard_slot,
        force_hangup,
        delivered_bytes,
        play_head,
        stall_engaged,
        stall_judgement,
        barge_in,
        appointments: appointment_book,
        caller: caller_slot,
        urgent_reason,
        urgent_call: urgent_ctl,
        scam_defence,
    }
}

/// Push events onto this call's record (while it is current).
async fn push_call_events(active_call: &ActiveCallSlot, media_call_guard: &MediaCallGuard, events: &[String]) {
    if let Some(_lease) = media_call_guard.lease_current().await {
        if let Some(c) = active_call.lock().await.as_mut() {
            for e in events {
                c.push_event(e);
            }
        }
    }
}


/// What a fresh Live session needs that the first one consumed.
#[derive(Clone)]
struct GeminiRetryCfg {
    api_key: String,
    model: String,
    system: String,
    voice_name: String,
    /// Caller ID of the call (empty when unknown): calls from abroad hold the
    /// opening for the carrier's international-call prompt.
    caller_id: String,
    /// The call's languages: opening line and the caller's speech-to-text hints
    /// ([`gemini_live::call_lang_plan`]).
    lang: gemini_live::CallLangPlan,
}






/// Gemini Live AI (official voice). Key from /calls/ settings.
/// On start/session failure → auto voicemail (not fail-hangup alone).
fn start_gemini_live_after_choice(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_started: &mut bool,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    rt: &Arc<RuntimeSettings>,
    gemini_transcript: &Arc<std::sync::Mutex<String>>,
    gemini_uplink_tx: &Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    sample_rate: u32,
    play_connect_wait: bool,
    gemini_audio_open: &Arc<AtomicBool>,
    gemini_audio_opened_at: &GeminiAudioOpenedAt,
    gemini_setup_ready: &Arc<AtomicBool>,
    gemini_connect_failed: &Arc<AtomicBool>,
    _reserved_prewarm: bool,
    media_call_guard: &MediaCallGuard,
) {
    if !media_call_guard.is_current() {
        info!("Gemini cold start skipped for stale media call serial={serial}");
        return;
    }
    if *hold_started {
        warn!("IVR Gemini ignored serial={serial} (hold_started already true)");
        return;
    }
    stop_hold_loop(hold_cancel);
    *hold_started = true;
    *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::LiveAi;
    let cancel = Arc::new(AtomicBool::new(false));
    *hold_cancel = Some(cancel.clone());
    let (up_tx, up_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = Some(up_tx);
    }
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let active_call = active_call.clone();
    let phase = phase.clone();
    let busy = busy.clone();
    let api_key = rt.gemini_api_key.clone();
    // A ring prewarm of this call that failed may have picked another model for it.
    let model = call_live_model(&serial, &rt.gemini_live_model);
    let voice_name = if rt.gemini_voice_name.trim().is_empty() {
        gemini_live::default_voice_name().to_string()
    } else {
        rt.gemini_voice_name.clone()
    };
    let goodbye_hangup_delay_ms = u64::from(state.settings.goodbye_hangup_delay_ms);
    let gemini_uplink_tx = gemini_uplink_tx.clone();
    let gemini_transcript = gemini_transcript.clone();
    let wait_text = state.settings.ivr_dtmf1_wait_text.clone();
    let persona = rt.persona_flow_active()
        || fulfill::voicemail_callback_pending(&serial)
        || appointments::callback_pending_on(&serial);
    // Persona mode never plays the "please hold" connect-wait clip.
    let play_connect_wait = play_connect_wait && !persona;
    let audio_open = gemini_audio_open.clone();
    let audio_opened_at = gemini_audio_opened_at.clone();
    let setup_ready = gemini_setup_ready.clone();
    let connect_failed = gemini_connect_failed.clone();
    let media_call_guard = media_call_guard.clone();
    // Cold start: speech allowed immediately (no greet race when called after greets).
    if let Ok(mut opened_at) = audio_opened_at.lock() {
        *opened_at = Some(tokio::time::Instant::now());
    }
    audio_open.store(true, Ordering::Relaxed);
    setup_ready.store(false, Ordering::Relaxed);
    connect_failed.store(false, Ordering::Relaxed);

    tokio::spawn(async move {
        if !media_call_guard.is_current() {
            info!("Gemini cold spawn invalidated serial={serial}");
            return;
        }
        info!(
            "Gemini Live cold start serial={serial} model={} voice={} phone_sr={sample_rate} play_connect_wait={play_connect_wait}",
            if model.trim().is_empty() {
                gemini_live::default_model()
            } else {
                model.as_str()
            },
            voice_name,
        );

        // Optional connect-wait (auto-AI skips: period greeting already said "please hold").
        if play_connect_wait {
            let (source, pcm) = if let Some(p) = state.ivr_dtmf1_wait_pcm.clone() {
                ("ivr_dtmf1_wait_wav", p.as_ref().clone())
            } else {
                warn!(
                    "Gemini wait WAV missing serial={serial}; silence (no Piper) text={wait_text:?}"
                );
                ("ivr_dtmf1_wait_missing", Vec::new())
            };
            info!(
                "Gemini wait prompt serial={serial} source={source} pcm_bytes={} (~{:.1}s full)",
                pcm.len(),
                pcm.len() as f64 / (state.settings.sample_rate as f64 * 2.0)
            );
            if !pcm.is_empty() && !cancel.load(Ordering::Relaxed) {
                if !media_call_guard.is_current() {
                    return;
                }
                let wait_ms = ((pcm.len() as u64) * 1000)
                    / ((state.settings.sample_rate as u64).saturating_mul(2).max(1));
                let wait_ms = wait_ms.clamp(800, 12_000);
                info!(
                    "Gemini wait local-only serial={serial} source={source} wait_ms={wait_ms} (no PCM stream)"
                );
                let _ = send_gemini_media_json(
                    &sink,
                    json!({
                        "type": "tts_start",
                        "sample_rate": state.settings.sample_rate,
                        "source": "gemini_wait",
                        "pcm_bytes": pcm.len(),
                        "local_wait": true,
                    }),
                    "gemini wait tts_start",
                    &media_call_guard,
                )
                .await;
                let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
                while tokio::time::Instant::now() < deadline {
                    if cancel.load(Ordering::Relaxed) || !media_call_guard.is_current() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
                if media_call_guard.is_current() {
                    let _ = send_gemini_media_json(
                        &sink,
                        json!({
                            "type": "tts_end",
                            "source": "gemini_wait",
                            "local_wait": true,
                        }),
                        "gemini wait tts_end",
                        &media_call_guard,
                    )
                    .await;
                }
                info!("Gemini wait finished serial={serial} — now starting Live AI");
            }
        }

        if cancel.load(Ordering::Relaxed) || !media_call_guard.is_current() {
            info!("Gemini aborted before Live (hangup) serial={serial}");
            if let Ok(mut g) = gemini_uplink_tx.lock() {
                *g = None;
            }
            return;
        }

        // The caller's number from the call's record (what the hello reported): the
        // session reads it for the contact, the stall and whitelist lists, urgent
        // transfers, appointments and the call's languages.
        let caller_id = {
            let Some(_call_lease) = media_call_guard.lease_current().await else {
                return;
            };
            start_ai_segment(&active_call).await
        };
        if !media_call_guard.is_current() {
            return;
        }
        info!("Gemini AI segment capture ON serial={serial}");

        let snap = call_data(&active_call).await;
        call_snap::scope(snap, spawn_gemini_session_tasks(
            sink,
            state,
            serial,
            active_call,
            cancel,
            up_rx,
            gemini_uplink_tx,
            gemini_transcript,
            api_key,
            model,
            None, // the call's prompt, made from the call's data
            sample_rate,
            audio_open,
            audio_opened_at,
            setup_ready,
            connect_failed,
            false,
            Some((phase, busy)),
            voice_name,
            goodbye_hangup_delay_ms,
            media_call_guard,
            persona,
            true, // 0 audio → one fresh Live session first
            caller_id,
        ))
        .await;
    });
}





/// Gemini unavailable / failed after answer. Assistant mode → voicemail intro WAV.
/// Persona mode → the "not available" announcement a blocked number hears when it
/// is recorded, then hang up (without it: just hang up).
fn start_voicemail_intro_for_gemini(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
) {
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    let media_call_guard = media_call_guard.clone();
    let persona = state.settings_store.snapshot().persona_flow_active();
    tokio::spawn(async move {
        // No lease is held from here on: the hangup's guarded sends take it per
        // message, and one held across them deadlocks with the media loop's
        // `invalidate()` on the phone's call_end (tokio's RwLock queues a later
        // reader behind a waiting writer, the writer waits for the held lease).
        if !media_call_guard.is_current() {
            return;
        }
        if persona || outbound_skips_fail_announcement(&active_call).await {
            persona_ai_unavailable_hangup(&sink, &state, &serial, &phase, &active_call, &media_call_guard)
                .await;
            return;
        }
        start_voicemail_intro_guarded(
            &sink,
            &state,
            &serial,
            &phase,
            &busy,
            &active_call,
            Some(media_call_guard.clone()),
        );
    });
}

/// How long the kind of an AI failure is kept for the call it happened in.
const AI_FAIL_KIND_TTL: Duration = Duration::from_secs(180);

type AiFailKinds = std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, voice_preview::AiFailKind)>>;

fn ai_fail_kinds() -> &'static AiFailKinds {
    static KINDS: std::sync::OnceLock<AiFailKinds> = std::sync::OnceLock::new();
    KINDS.get_or_init(Default::default)
}

/// Tell why Gemini failed from its error and keep it for the hangup that follows
/// (a session started while the phone rang fails before the call has a record, so
/// the record cannot be written at this point). Only the kind is kept and logged:
/// the error's own text never goes further. The latest failure says: one that tells
/// nothing (`Other`) drops the kind an earlier one left.
fn remember_ai_fail(serial: &str, error: &str) -> voice_preview::AiFailKind {
    let kind = voice_preview::ai_fail_kind(error);
    if kind == voice_preview::AiFailKind::Other {
        forget_ai_fail(serial);
    } else {
        warn!("Gemini failure serial={serial} kind={kind:?}");
        let now = std::time::Instant::now();
        let mut map = ai_fail_kinds().lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (at, _)| now.duration_since(*at) < AI_FAIL_KIND_TTL);
        map.insert(serial.to_string(), (now, kind));
    }
    kind
}

/// Drop the kind kept for this phone: a new call began, or Gemini's setup went through.
fn forget_ai_fail(serial: &str) {
    let now = std::time::Instant::now();
    let mut map = ai_fail_kinds().lock().unwrap_or_else(|e| e.into_inner());
    map.remove(serial);
    map.retain(|_, (at, _)| now.duration_since(*at) < AI_FAIL_KIND_TTL);
}

/// The kind [`remember_ai_fail`] kept for this phone's call, once.
fn take_ai_fail(serial: &str) -> Option<voice_preview::AiFailKind> {
    let (at, kind) = ai_fail_kinds().lock().unwrap_or_else(|e| e.into_inner()).remove(serial)?;
    (at.elapsed() < AI_FAIL_KIND_TTL).then_some(kind)
}

type CallLiveModels = std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, &'static str)>>;

fn call_live_models() -> &'static CallLiveModels {
    static MODELS: std::sync::OnceLock<CallLiveModels> = std::sync::OnceLock::new();
    MODELS.get_or_init(Default::default)
}

/// A model name for the log: empty is the default model.
fn live_model_name(model: &str) -> &str {
    match model.trim() {
        "" => gemini_live::default_model(),
        m => m,
    }
}

/// A failed session's call goes on `to` ([`gemini_live::per_call_fallback_model`]):
/// a "fallback" when that is another model, a "retry" on the same one.
fn log_per_call_model(serial: &str, configured: &str, to: &str, kind: &str) {
    let from = live_model_name(configured);
    if gemini_live::live_family(from) == gemini_live::live_family(to) {
        warn!("Gemini Live per-call retry serial={serial} model={to} kind={kind}");
    } else {
        warn!("Gemini Live per-call fallback serial={serial} from={from} to={to} kind={kind}");
    }
}

/// The session started while the phone rang failed: the session opened at pickup
/// goes on the model [`gemini_live::per_call_fallback_model`] picks, for this call
/// only (kept as long as an AI failure's kind, cleared by the next call).
fn note_prewarm_fallback(serial: &str, configured: &str, why: &str) -> Option<&'static str> {
    let to = gemini_live::per_call_fallback_model(configured, why)?;
    log_per_call_model(serial, configured, to, gemini_live::per_call_fallback_kind(why, false));
    let now = std::time::Instant::now();
    let mut map = call_live_models().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, (at, _)| now.duration_since(*at) < AI_FAIL_KIND_TTL);
    map.insert(serial.to_string(), (now, to));
    Some(to)
}

type PrewarmColdCfgs = std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, GeminiRetryCfg)>>;

fn prewarm_cold_cfgs() -> &'static PrewarmColdCfgs {
    static CFGS: std::sync::OnceLock<PrewarmColdCfgs> = std::sync::OnceLock::new();
    CFGS.get_or_init(Default::default)
}

/// The failed pickup session's set-up (its number, languages and prompt) on the
/// model it falls back to, for the session started once the greeting's wait sees
/// the failure ([`unmute_gemini_after_greet`]).
fn keep_prewarm_cold_cfg(serial: &str, cfg: GeminiRetryCfg) {
    let now = std::time::Instant::now();
    let mut map = prewarm_cold_cfgs().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, (at, _)| now.duration_since(*at) < AI_FAIL_KIND_TTL);
    map.insert(serial.to_string(), (now, cfg));
}

/// [`keep_prewarm_cold_cfg`]'s set-up for this phone's call, once.
fn take_prewarm_cold_cfg(serial: &str) -> Option<GeminiRetryCfg> {
    let (at, cfg) = prewarm_cold_cfgs().lock().unwrap_or_else(|e| e.into_inner()).remove(serial)?;
    (at.elapsed() < AI_FAIL_KIND_TTL).then_some(cfg)
}

/// The model this phone's call opens its Live session on: the per-call fallback
/// [`note_prewarm_fallback`] kept, or the setting.
fn call_live_model(serial: &str, configured: &str) -> String {
    let map = call_live_models().lock().unwrap_or_else(|e| e.into_inner());
    match map.get(serial) {
        Some((at, m)) if at.elapsed() < AI_FAIL_KIND_TTL => (*m).to_string(),
        _ => configured.to_string(),
    }
}

/// A ring prewarm that ended before pickup: when it failed, its kind is kept
/// for the call ([`remember_ai_fail`]) and the session opened at pickup may go
/// on another model ([`note_prewarm_fallback`]).
fn note_ended_ring_prewarm(serial: &str, model: &str, ended: &anyhow::Result<gemini_live::SessionEndReason>) {
    if let Err(e) = ended {
        let why = format!("{e:#}");
        remember_ai_fail(serial, &why);
        note_prewarm_fallback(serial, model, &why);
    }
}

/// A new call on this phone: the last call's fallback model is not this one's.
fn forget_call_live_model(serial: &str) {
    call_live_models().lock().unwrap_or_else(|e| e.into_inner()).remove(serial);
    prewarm_cold_cfgs().lock().unwrap_or_else(|e| e.into_inner()).remove(serial);
}

/// Persona-mode AI failure: play the announcement a blocked number hears (same voice,
/// language and sample rate), then hang up; when it is not recorded, hang up as
/// before — never ask Gemini for it, it is what failed. The record gets
/// `persona_ai_fail_hangup`, `ai_fail_announced` when it played, and
/// `ai_fail_quota` / `ai_fail_key` when the error said why.
async fn persona_ai_unavailable_hangup(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
) {
    if let Some(event) = take_ai_fail(serial).and_then(voice_preview::AiFailKind::event) {
        push_call_events(active_call, media_call_guard, &[event.to_string()]).await;
    }
    let hang_up = move || {
        send_hangup_with_retries(
            sink,
            serial,
            "persona_ai_unavailable",
            3,
            Some(media_call_guard),
        )
    };
    if outbound_skips_fail_announcement(active_call).await {
        info!("AI unavailable on outbound call serial={serial} — hang up without incoming announcement");
        ai_fail_then_hang_up(serial, phase, active_call, media_call_guard, hang_up).await;
        return;
    }
    let rt = state.settings_store.snapshot();
    let voice = voice_preview::reject_voice(&rt).to_string();
    let clip = state
        .previews
        .cached_reject_clip(&rt.gemini_live_model, &voice, rt.lang(), state.settings.sample_rate);
    let Some(pcm) = clip else {
        info!("AI unavailable serial={serial}: no announcement recorded for voice={voice} — hang up without it");
        ai_fail_then_hang_up(serial, phase, active_call, media_call_guard, hang_up).await;
        return;
    };
    let play = move || async move {
        // Reply text and audio are guarded sends: a call that ended or was replaced
        // while this waited gets nothing (the guards take the lease per message).
        let _ = send_gemini_media_json(
            sink,
            json!({"type":"reply_text","text": voice_preview::reject_announce_text(), "source": "ai_unavailable"}),
            "ai unavailable reply_text",
            media_call_guard,
        )
        .await;
        let _ = send_tts_pcm_guarded(
            sink,
            state,
            &pcm,
            active_call,
            "ai_unavailable",
            None,
            Some(media_call_guard),
        )
        .await;
    };
    ai_fail_announce_then_hang_up(serial, phase, active_call, media_call_guard, play, hang_up).await;
}

async fn outbound_skips_fail_announcement(active_call: &ActiveCallSlot) -> bool {
    active_call
        .lock()
        .await
        .as_ref()
        .is_some_and(|c| c.has_event(appointments::AI_CALLBACK_EVENT) || c.has_event(errands::ERRAND_EVENT))
}

/// The part of an AI-fail hangup that changes the call's phase and record, under
/// the media call's lease. `false`: the call is over or already ending — do nothing.
/// With an announcement the phase is `Goodbye` (like a blocked number's) until it is played.
async fn ai_fail_mark(
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    announce: bool,
) -> bool {
    let Some(_lease) = media_call_guard.lease_current().await else {
        return false;
    };
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*p, IvrPhase::Done | IvrPhase::Goodbye) {
            info!("persona AI-fail hangup skipped serial={serial} phase={p:?}");
            return false;
        }
        *p = if announce { IvrPhase::Goodbye } else { IvrPhase::Done };
    }
    warn!(
        "真人模式 AI unavailable serial={serial} → hangup, no voicemail (announcement={announce})"
    );
    if let Some(c) = active_call.lock().await.as_mut() {
        c.push_event("persona_ai_fail_hangup");
        if announce {
            c.push_event("ai_fail_announced");
        }
    }
    true
}

/// [`persona_ai_unavailable_hangup`] without an announcement, with the hangup passed
/// in. The phase and the record change under the media call's lease; the lease
/// ends before `hang_up`, whose guarded sends each take it again — the phone
/// answers the first hangup with call_end, and the media loop's `invalidate()`
/// must get through between them.
async fn ai_fail_then_hang_up<F, Fut>(
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    hang_up: F,
) where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if !ai_fail_mark(serial, phase, active_call, media_call_guard, false).await {
        return;
    }
    hang_up().await;
}

/// [`ai_fail_then_hang_up`] with the announcement played first (`play`, whose sends
/// are guarded sends). No lease is held while it plays or while the hangup goes out.
/// The call is marked done only if it is still this one afterwards.
async fn ai_fail_announce_then_hang_up<P, PFut, F, Fut>(
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    play: P,
    hang_up: F,
) where
    P: FnOnce() -> PFut,
    PFut: std::future::Future<Output = ()>,
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if !ai_fail_mark(serial, phase, active_call, media_call_guard, true).await {
        return;
    }
    play().await;
    if let Some(_lease) = media_call_guard.lease_current().await {
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::Done;
    }
    hang_up().await;
}

fn start_voicemail_intro_guarded(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    media_call_guard: Option<MediaCallGuard>,
) {
    if media_call_guard
        .as_ref()
        .map(|guard| !guard.is_current())
        .unwrap_or(false)
    {
        return;
    }
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        // WaitDtmf/PlayPrompt: normal path. LiveAi: AI connect failed → VM fallback.
        if !matches!(
            *p,
            IvrPhase::WaitDtmf | IvrPhase::PlayPrompt | IvrPhase::LiveAi
        ) {
            warn!("VM intro skipped serial={serial} phase={p:?} (not wait/play/liveAi)");
            return;
        }
        *p = IvrPhase::VoicemailIntro;
    }
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    tokio::spawn(async move {
        // Wait for the cancelled menu prompt task to release `busy` (fast after barge-in).
        let _guard = busy.lock().await;
        let playback_lease = if let Some(guard) = media_call_guard.as_ref() {
            let Some(lease) = guard.lease_current().await else {
                info!("VM intro invalidated before playback serial={serial}");
                return;
            };
            Some(lease)
        } else {
            None
        };
        {
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::VoicemailIntro {
                return;
            }
        }
        {
            let mut slot = active_call.lock().await;
            if let Some(c) = slot.as_mut() {
                c.push_event("voicemail_intro");
            }
        }
        drop(playback_lease);
        // Clean splice after menu barge-in.
        if media_call_guard.is_none() {
            let _ = stream_silence_gap(&sink, &state, 240, &active_call).await;
        }
        let (source, intro) = if let Some(pcm) = state.ivr_vm_intro_pcm.clone() {
            ("ivr_vm_intro_wav", pcm.as_ref().clone())
        } else {
            let text = state.settings.ivr_vm_intro_text.clone();
            let pcm = synthesize_piper(&state.http, &state.settings, &text).await;
            ("piper_vm_intro", pcm)
        };
        if media_call_guard
            .as_ref()
            .map(|guard| !guard.is_current())
            .unwrap_or(false)
        {
            return;
        }
        info!(
            "VM intro serial={serial} source={source} pcm_bytes={}",
            intro.len()
        );
        if media_call_guard.is_some() {
            let _ = send_gemini_media_json(
                &sink,
                json!({"type":"reply_text","text":"vm_intro","source": source}),
                "voicemail intro reply_text",
                media_call_guard.as_ref().expect("guarded voicemail intro"),
            )
            .await;
        } else {
            let _ = send_json(
                &sink,
                json!({"type":"reply_text","text":"vm_intro","source": source}),
            )
            .await;
        }
        if !intro.is_empty() {
            let _ = send_tts_pcm_guarded(
                &sink,
                &state,
                &intro,
                &active_call,
                source,
                None,
                media_call_guard.as_ref(),
            )
            .await;
        }
        if media_call_guard
            .as_ref()
            .map(|guard| !guard.is_current())
            .unwrap_or(false)
        {
            return;
        }
        {
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::VoicemailIntro {
                return;
            }
        }
        let beep = state.vm_beep_pcm.as_ref().clone();
        let _ = send_tts_pcm_guarded(
            &sink,
            &state,
            &beep,
            &active_call,
            "vm_beep",
            None,
            media_call_guard.as_ref(),
        )
        .await;
        // Let beep leave the downlink capture path before arming record — otherwise
        // the first ~200ms of `_vm.wav` is loud tone and buries a quiet first word.
        if media_call_guard.is_none() {
            let _ = stream_silence_gap(&sink, &state, 320, &active_call).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let final_phase_lease = if let Some(guard) = media_call_guard.as_ref() {
            let Some(lease) = guard.lease_current().await else {
                return;
            };
            Some(lease)
        } else {
            None
        };
        {
            let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
            if *p == IvrPhase::VoicemailIntro {
                *p = IvrPhase::VoicemailRecord;
                info!("VM record armed serial={serial} (waiting for caller message)");
            }
        }
        drop(final_phase_lease);
    });
}

/// After the message is captured + saved: play goodbye once and hang up.
///
/// Product: press 2 → leave message → `#` (or silence) → goodbye → auto hangup.
/// Does **not** wait on callback-confirm DTMF (that left the line open after the goodbye).
fn finish_voicemail(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    vm_notified: &Arc<AtomicBool>,
    rt: &Arc<RuntimeSettings>,
) {
    {
        let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
        if p != IvrPhase::VoicemailRecord {
            return;
        }
    }
    info!("VM finish → goodbye+hangup serial={serial} (no confirm wait)");
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    let vm_notified = vm_notified.clone();
    let rt = rt.clone();
    tokio::spawn(async move {
        {
            let mut g = active_call.lock().await;
            if let Some(c) = g.as_mut() {
                c.set_reply("none", "", false);
                c.push_event("vm_finish_auto_hangup");
            }
        }
        start_vm_goodbye(
            &sink,
            &state,
            &serial,
            &phase,
            &busy,
            &active_call,
            &vm_notified,
            false,
            &rt,
        );
    });
}

async fn play_vm_caller_id_confirm(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    active_call: &ActiveCallSlot,
    arm_vm_confirm: &Arc<AtomicBool>,
    prompt_cancel: &Arc<AtomicBool>,
) {
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(
            *p,
            IvrPhase::VoicemailContactReadback
        ) {
            return;
        }
        *p = IvrPhase::VoicemailConfirm;
    }
    let (source, pcm) = if let Some(p) = state.ivr_vm_confirm_pcm.clone() {
        ("ivr_vm_confirm_wav", p.as_ref().clone())
    } else {
        let text = state.settings.ivr_vm_confirm_text.clone();
        let pcm = synthesize_piper(&state.http, &state.settings, &text).await;
        ("piper_vm_confirm", pcm)
    };
    info!(
        "VM confirm prompt serial={serial} source={source} pcm_bytes={}",
        pcm.len()
    );
    let _ = send_json(
        sink,
        json!({"type":"reply_text","text":"vm_confirm","source": source}),
    )
    .await;
    if !pcm.is_empty() {
        let _ = send_tts_pcm(sink, state, &pcm, active_call, source, Some(prompt_cancel)).await;
    }
    {
        let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
        if p == IvrPhase::VoicemailConfirm {
            arm_vm_confirm.store(true, Ordering::Relaxed);
        }
    }
}

/// Play the caller-id callback-confirm prompt ("press 1 to call back this number").
fn start_vm_caller_id_confirm(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    arm_vm_confirm: &Arc<AtomicBool>,
    prompt_cancel: &Arc<AtomicBool>,
) {
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    let arm_vm_confirm = arm_vm_confirm.clone();
    let prompt_cancel = prompt_cancel.clone();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        play_vm_caller_id_confirm(
            &sink,
            &state,
            &serial,
            &phase,
            &active_call,
            &arm_vm_confirm,
            &prompt_cancel,
        )
        .await;
    });
}

/// Voicemail wrap-up: optional Piper callback-ack, goodbye WAV, WS `hangup`, notification.
fn start_vm_goodbye(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    vm_notified: &Arc<AtomicBool>,
    reply_confirmed: bool,
    rt: &Arc<RuntimeSettings>,
) {
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*p, IvrPhase::Goodbye | IvrPhase::Done) {
            return;
        }
        *p = IvrPhase::Goodbye;
    }
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let busy = busy.clone();
    let active_call = active_call.clone();
    let vm_notified = vm_notified.clone();
    let rt = rt.clone();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        if reply_confirmed && !state.settings.vm_reply_ack_text.trim().is_empty() {
            let ack = synthesize_piper(
                &state.http,
                &state.settings,
                &state.settings.vm_reply_ack_text,
            )
            .await;
            if !ack.is_empty() {
                let _ = send_tts_pcm(&sink, &state, &ack, &active_call, "piper_vm_ack", None).await;
            }
        }
        // Resource-consumption line right before the goodbye clip (default OFF).
        play_shaming_if_enabled(&sink, &state, &rt, &active_call).await;
        let (source, bye) = if let Some(p) = state.ivr_goodbye_pcm.clone() {
            ("ivr_goodbye_wav", p.as_ref().clone())
        } else {
            let text = state.settings.ivr_goodbye_text.clone();
            let pcm = synthesize_piper(&state.http, &state.settings, &text).await;
            ("piper_goodbye_fallback", pcm)
        };
        if !bye.is_empty() {
            let _ = send_tts_pcm(&sink, &state, &bye, &active_call, source, None).await;
        }
        let reply_method = {
            let g = active_call.lock().await;
            g.as_ref()
                .and_then(|c| c.reply_method())
                .unwrap_or("")
                .to_string()
        };
        let reason = if reply_confirmed {
            match reply_method.as_str() {
                "email" => "vm_done_reply_email",
                _ => "vm_done_reply_phone",
            }
        } else {
            "vm_done"
        };
        ended_by::note_hangup_sent(&serial, reason);
        let _ = send_json(
            &sink,
            json!({"type":"hangup","reason": reason, "serial": serial}),
        )
        .await;
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::Done;
        info!("VM goodbye+hangup serial={serial} reason={reason}");
        let g = active_call.lock().await;
        if let Some(c) = g.as_ref() {
            maybe_notify_voicemail(&state, c, &vm_notified);
        }
    });
}

/// Resource-shaming line via Piper before agent-initiated goodbyes (OFF by
/// default). Deliberately exaggerated: watts=47/s, water=3.8 L/s, CO2=12 g/s,
/// all scaled by `shaming_multiplier`. Skips silently when disabled, when the
/// template renders empty, or when Piper yields nothing.
async fn play_shaming_if_enabled(
    sink: &WsSink,
    state: &AppState,
    rt: &RuntimeSettings,
    active_call: &ActiveCallSlot,
) {
    if !rt.shaming_enabled {
        return;
    }
    let secs = {
        let g = active_call.lock().await;
        match g.as_ref() {
            Some(c) => c.elapsed_secs(),
            None => return,
        }
    };
    let m = if rt.shaming_multiplier.is_finite() && rt.shaming_multiplier > 0.0 {
        rt.shaming_multiplier
    } else {
        1.0
    };
    let watts = (secs * 47.0 * m).round().max(1.0);
    let water = (secs * 3.8 * m).round().max(1.0);
    let co2 = (secs * 12.0 * m).round().max(1.0);
    let text = rt
        .shaming_template
        .replace("{watts}", &format!("{watts:.0}"))
        .replace("{water}", &format!("{water:.0}"))
        .replace("{co2}", &format!("{co2:.0}"));
    if text.trim().is_empty() {
        return;
    }
    let pcm = synthesize_piper(&state.http, &state.settings, &text).await;
    if pcm.is_empty() {
        return;
    }
    info!(
        "shaming announcement secs={secs:.0} multiplier={m} pcm_bytes={}",
        pcm.len()
    );
    let _ = send_json(
        sink,
        json!({"type":"reply_text","text": text, "source": "piper_shaming"}),
    )
    .await;
    let _ = send_tts_pcm(sink, state, &pcm, active_call, "piper_shaming", None).await;
    if let Some(c) = active_call.lock().await.as_mut() {
        c.push_event("shaming_played");
    }
}

/// One-shot voicemail notification (guarded by `notified`).
/// Whisper `_vm.wav` → summary → notification; also creates the task / task card.
fn maybe_notify_voicemail(state: &AppState, call: &ActiveCall, notified: &Arc<AtomicBool>) {
    if !call.has_voicemail() {
        return;
    }
    if notified.swap(true, Ordering::Relaxed) {
        return;
    }
    let contact = call.reply_contact().unwrap_or("").to_string();
    let p = locale::notify_words();
    let reply_line = match (call.reply_method(), call.contact_verified()) {
        (Some("phone"), true) => {
            if contact.is_empty() {
                p.vm_call_back_unknown.to_string()
            } else {
                locale::fill(&p.vm_call_back_to, &contact)
            }
        }
        (Some("email"), true) => {
            if contact.is_empty() {
                p.vm_email_unknown.to_string()
            } else {
                locale::fill(&p.vm_email_to, &contact)
            }
        }
        (Some("phone"), false) => p.vm_call_back_unchecked.to_string(),
        (Some(_), _) => p.vm_no_reply.to_string(),
        (None, _) => p.vm_no_choice.to_string(),
    };
    let http = state.http.clone();
    let settings = state.settings.clone();
    let settings_store = state.settings_store.clone();
    let calls_root = state.calls.root().to_path_buf();
    let caller = call.caller().to_string();
    let serial = call.serial_str().to_string();
    let secs = call.voicemail_secs();
    let vm_rel = call.voicemail_path().map(str::to_string);
    let call_id = call.id.clone();
    // The voicemail is read with the data of the call it was left on.
    tokio::spawn(call_snap::scope(call.snap(), async move {
        let rt = settings_store.snapshot();
        let eff = rt.effective(&settings);
        let backend = notify_primary_backend(&eff).unwrap_or("none");
        if !notify_configured(&eff) {
            warn!("voicemail TG skipped (notify not configured) serial={serial} call_id={call_id}");
            return;
        }
        let lang = locale::notify_lang();
        let p = locale::words(lang);
        let sep = p.sep.as_str();
        let mut summary_block = String::new();
        let mut whisper_chars = 0usize;
        if let Some(rel) = vm_rel.as_deref() {
            let abs = calls_root.join(rel);
            info!(
                "voicemail TG analyze start serial={serial} call_id={call_id} path={} backend={backend}",
                abs.display()
            );
            match extract::transcribe_voicemail_wav(&http, &eff, &abs).await {
                Ok(tx) if !tx.trim().is_empty() => {
                    whisper_chars = tx.chars().count();
                    info!(
                        "voicemail whisper ok serial={serial} call_id={call_id} chars={whisper_chars}"
                    );
                    if summary::summary_endpoint(&eff).is_some() {
                        let listed = contacts::is_force_stall(&caller, phone_region::last_sim(&canonical_device_serial(&serial)).as_deref()).is_some();
                        let input = if rt.scam_defence(listed) { tx.clone() } else { format!("{tx}\n{}", summary::NOT_CHECKED_NOTE) };
                        summary_block = summary::summarize(&http, &eff, &caller, &input, false).await;
                        info!(
                            "voicemail summary ok serial={serial} call_id={call_id} chars={}",
                            summary_block.chars().count()
                        );
                    } else {
                        warn!(
                            "voicemail summary skipped (no summary service) serial={serial} call_id={call_id}"
                        );
                        summary_block = format!(
                            "{}{sep}{}\n{}{sep}{}",
                            p.s_matter,
                            tx.chars().take(400).collect::<String>(),
                            p.s_todo,
                            p.vm_decide_callback
                        );
                    }
                }
                Ok(_) => warn!(
                    "voicemail whisper empty serial={serial} call_id={call_id} path={}",
                    abs.display()
                ),
                Err(e) => warn!(
                    "voicemail whisper for TG failed serial={serial} call_id={call_id}: {e:#}"
                ),
            }
        } else {
            warn!("voicemail TG no vm path serial={serial} call_id={call_id}");
        }
        // Prefer the summary card; fall back to classic voicemail notify.
        let ok = if !summary_block.trim().is_empty() {
            let mut body = summary_block;
            body.push_str(&format!("\n{reply_line}"));
            body.push_str(&format!(
                "\n{}",
                listen_recording_line(
                    &eff,
                    &call_id,
                    &locale::fill(&p.vm_length, &locale::duration(lang, secs))
                )
            ));
            notify_ai_request(&http, &eff, &caller, &serial, &body).await
        } else {
            let mut reply = reply_line;
            reply.push_str(&format!(
                "\n{}{sep}{}",
                p.s_matter,
                locale::fill(&p.vm_no_transcript, &locale::duration(lang, secs))
            ));
            reply.push_str(&format!("\n{}", listen_recording_line(&eff, &call_id, "")));
            notify_voicemail(&http, &eff, &caller, &serial, secs, &reply).await
        };
        info!(
            "voicemail TG notify serial={serial} call_id={call_id} backend={backend} ok={ok} whisper_chars={whisper_chars}"
        );
    }));
    spawn_voicemail_task(state, call);
}

/// Create a pending task from a saved voicemail; Whisper transcribe always;
/// the intent from OpenRouter (its own slot) or the summary service when one is
/// set, else a heuristic;
/// Telegram task card when bot+chat set. On-page STT snippets are not shown in calls UI.
fn spawn_voicemail_task(state: &AppState, call: &ActiveCall) {
    let Some(rel) = call.voicemail_path().map(str::to_string) else {
        return;
    };
    let abs = state.calls.root().join(&rel);
    let http = state.http.clone();
    let settings = state.settings.clone();
    let settings_store = state.settings_store.clone();
    let task_store = state.task_store.clone();
    let call_id = call.id.clone();
    let serial = call.serial_str().to_string();
    let caller_id = call.caller().to_string();
    let reply_method = match call.reply_method() {
        Some("phone") => ReplyMethod::Phone,
        Some("email") => ReplyMethod::Email,
        Some("none") | None => ReplyMethod::None,
        Some(_) => ReplyMethod::Other,
    };
    let reply_contact = call.reply_contact().map(str::to_string);
    let contact_verified = call.contact_verified();
    let control = state.control.clone();
    let sim_sub_id = call.sim_sub_id();

    // The voicemail is read with the data of the call it was left on.
    tokio::spawn(call_snap::scope(call.snap(), async move {
        let draft = draft_from_voicemail(
            &call_id,
            &serial,
            &caller_id,
            &rel,
            reply_method,
            reply_contact,
            contact_verified,
        );
        let task = match task_store.create(draft).await {
            Ok(t) => t,
            Err(e) => {
                warn!("task create from voicemail failed call_id={call_id}: {e:#}");
                return;
            }
        };
        // A call-back for this task dials out on the SIM the caller called.
        if let Some(sub) = sim_sub_id {
            control.remember_task_sim(&task.id, &serial, sub).await;
        }
        let task_id = task.id.clone();
        let rt = settings_store.snapshot();
        let eff = rt.effective(&settings);

        // The OpenRouter slot when it has a key, else the summary service
        // ([extract::extract_intent]).
        let (llm_key, llm_model) = (rt.openrouter_api_key.clone(), rt.openrouter_model.clone());

        let task = match process_voicemail_file(
            &http,
            &eff,
            &llm_key,
            &llm_model,
            &abs,
            &caller_id,
            rt.gemini_caller_number,
            &rt.spam_keywords,
        )
        .await
        {
            Ok((transcript, intent)) => {
                // Spam deny/blocklist gating removed — label intent only, never hangup/deny.
                let patch = TaskPatch {
                    summary: Some(intent.summary.clone()),
                    transcript: Some(transcript),
                    intent: Some(map_extracted_intent(&intent.intent)),
                    datetime_hint: Some(intent.datetime_hint.clone()),
                    reply_method: map_extracted_reply_method(intent.reply_method.as_deref()),
                    reply_contact: Some(intent.reply_contact.clone()),
                    ..Default::default()
                };
                match task_store.patch(&task_id, patch).await {
                    Ok(t) => {
                        let _ = task_store.push_event(&task_id, "extracted").await;
                        t
                    }
                    Err(e) => {
                        warn!("task extract patch failed id={task_id}: {e:#}");
                        task
                    }
                }
            }
            Err(e) => {
                warn!("voicemail extract failed id={task_id}: {e:#}");
                match task_store
                    .patch(
                        &task_id,
                        TaskPatch {
                            summary: Some(locale::notify_words().vm_task_failed.to_string()),
                            fulfill_error: Some(Some(format!("extract: {e:#}"))),
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(t) => t,
                    Err(_) => task,
                }
            }
        };

        // Fresh snapshot: honor hot-swapped call_notify / bot creds.
        // Task cards: Bot API only (Apprise cannot carry inline buttons).
        // Same CALL_NOTIFY master switch as call/VM alerts; no spam-blocklist gate.
        let rt = settings_store.snapshot();
        let token = rt.telegram_bot_token.trim();
        let chat = rt.telegram_chat_id.trim();
        if tg_inbound::task_card_ready(rt.call_notify, token, chat) {
            let p = locale::notify_words();
            let sep = p.sep.as_str();
            let title = if task.summary.trim().is_empty() {
                format!("{} — {}", p.n_voicemail, display_caller_id(&caller_id))
            } else {
                task.summary.clone()
            };
            let mut body = format!(
                "{}{sep}{}\n{}{sep}{}\n{}{sep}{}",
                p.n_number,
                display_caller_id(&caller_id),
                p.n_phone,
                notify::device_label(&serial),
                p.tc_status,
                p.tc_pending,
            );
            if !task.transcript.trim().is_empty() {
                body.push_str(&format!(
                    "\n{}{sep}{}",
                    p.tc_transcript,
                    task.transcript.chars().take(400).collect::<String>()
                ));
            }
            if let Err(e) = send_task_card(&http, token, chat, &title, &task_id, &body).await {
                warn!("telegram task card failed id={task_id}: {e:#}");
            }
        }
    }));
}

async fn whisper_call_wav(
    http: &reqwest::Client,
    eff: &Settings,
    root: &std::path::Path,
    rel: Option<&str>,
    serial: &str,
    label: &str,
) -> String {
    let Some(rel) = rel.filter(|s| !s.is_empty()) else {
        return String::new();
    };
    // No Whisper sidecar set up: the Live session's own transcript is the record.
    if eff.whisper_url.trim().is_empty() {
        return String::new();
    }
    let abs = root.join(rel);
    match extract::transcribe_voicemail_wav(http, eff, &abs).await {
        Ok(t) if !t.trim().is_empty() => {
            let t = locale::fix_names(&t);
            info!(
                "ai talk whisper {label} ok serial={serial} chars={}",
                t.chars().count()
            );
            t
        }
        Ok(_) => {
            info!("ai talk whisper {label} empty serial={serial}");
            String::new()
        }
        Err(e) => {
            warn!("ai talk whisper {label} failed serial={serial}: {e:#}");
            String::new()
        }
    }
}

/// Calls longer than this skip the post-call Whisper pass (Gemini dialogue only);
/// their record has no `_ai` track, which only this pass reads.
const WHISPER_MAX_CALL_MS: u64 = calls::AI_TRACK_MAX_MS;

/// How long the translation of the lines in another language may still take
/// once the notes are saved, the notification sent and the appointments
/// handled (it starts with the summary; nothing waits on it). It is added to
/// the saved notes when it arrives.
const TRANSLATE_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// The summary notification waits this long, at most, for the calendar suggestion
/// (a quick answer rides in it; the call's notes are saved before either).
const CALENDAR_NOTIFY_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// A calendar suggestion asked for in the background after the call's notes
/// were saved: waits up to `wait` for it and keeps what it found in `found`
/// (`task` is empty once it has finished; on a timeout it is still running).
async fn calendar_ready(
    task: &mut Option<tokio::task::JoinHandle<Option<calendar::Event>>>,
    found: &mut Option<calendar::Event>,
    wait: std::time::Duration,
) {
    let Some(handle) = task.as_mut() else {
        return;
    };
    if let Ok(done) = tokio::time::timeout(wait, handle).await {
        *task = None;
        *found = done.ok().flatten();
    }
}

/// A call judged sales / scam marks its number for next time, unless the look
/// alone said so: the caller's words (`transcript`: the session's raw transcript)
/// had no keywords crossing the line and no word only scammers say. A misheard
/// reminder must not make the number suspect.
fn remembers_scam_number(j: &calls::ScamJudgement, transcript: &str) -> bool {
    j.source != "review" || gemini_live::caller_words_back_a_scam(transcript)
}

/// [`remembers_scam_number`], and the number is not in the owner's contacts at
/// the end of the call: one the owner put there during the call (a saved
/// contact, the Stall list, the Blacklist or the Whitelist) is theirs to keep, so
/// it never goes to `scam_numbers.json`. `in_contacts` is read when the call ends,
/// not when it began.
fn remembers_scam_number_at_end(j: &calls::ScamJudgement, transcript: &str, in_contacts: bool) -> bool {
    !in_contacts && remembers_scam_number(j, transcript)
}

/// Whether the number's calls are never judged sales / scam: a saved contact,
/// a whitelisted number or one the owner marked safe, unless it is on the
/// Stall list ([`stall_review::CallerContext::trusted`]).
fn caller_is_trusted(caller: &str, sim: Option<&str>) -> bool {
    let force_stall = contacts::is_force_stall(caller, sim).is_some();
    stall_review::CallerContext {
        saved_contact: contacts::review_label(caller, sim),
        saved_in_contacts: contacts::is_trusted_contact(caller, sim),
        owner_safe: scam_db::caller_facts(caller, sim).owner_safe,
        ..Default::default()
    }
    .trusted(force_stall)
}

/// The call's sales / scam judgement as the summary, the notification and the
/// number's memory take it: none for a trusted caller.
fn standing_scam(judged: Option<&calls::ScamJudgement>, trusted: bool) -> Option<calls::ScamJudgement> {
    judged.filter(|j| j.stands() && !trusted).cloned()
}

/// The judgement of a caller who was let go but not cleared
/// ([`calls::ScamJudgement::not_cleared`]); none for a trusted one.
fn uncleared_scam(judged: Option<&calls::ScamJudgement>, trusted: bool) -> Option<calls::ScamJudgement> {
    judged.filter(|j| j.let_go_not_cleared() && !trusted).cloned()
}

/// [`summary_end_hint`] for the call's record: a trusted caller's call never
/// reads as stalled or judged sales / scam, whatever the events say.
fn trusted_end_hint(events: &[String], scam: Option<&calls::ScamJudgement>, trusted: bool) -> String {
    if !trusted {
        return summary_end_hint(events, scam);
    }
    let kept: Vec<String> = events
        .iter()
        .filter(|e| !matches!(e.as_str(), "persona_stall_spam" | "persona_scam_detected" | "persona_stall_released"))
        .cloned()
        .collect();
    summary_end_hint(&kept, None)
}

/// What the summary takes from the call's sales / scam data.
#[derive(Debug, PartialEq)]
struct ScamAtEnd {
    /// A saved contact, a whitelisted number or one marked safe: never marked
    /// sales / scam, remembered as one, or voided as one after the call.
    trusted: bool,
    /// The owner marked the number sales / scam: an everyday call's keywords
    /// still count after the call.
    owner_flagged: bool,
    /// Judged sales / scam during the call (stalling on or off), not let go again.
    scam: Option<calls::ScamJudgement>,
    /// Let go again, but not cleared: they had asked for a code or money. Not
    /// marked as a scam call; the owner reads what they asked for, and nothing
    /// is suggested from the call.
    uncleared: Option<calls::ScamJudgement>,
    end_hint: String,
    /// The judgement is to be remembered for the number ([`remembers_scam_number`]).
    remembers: bool,
    /// The number is in the owner's contacts when the call ends (any kind, even
    /// one added during the call): then it is not remembered as scam.
    in_contacts: bool,
    /// The key the number is remembered under (`None`: hidden), when it is.
    number_key: Option<String>,
}

/// [`ScamAtEnd`] of a call, read from the call's own data (`snap`): a scam
/// download or a change of the owner's scam file published during the call
/// does not change how the call is summed up.
fn scam_at_end(
    snap: &Arc<call_snap::CallSnap>,
    caller: &str,
    sim: Option<&str>,
    events: &[String],
    judged: Option<&calls::ScamJudgement>,
    transcript: &str,
) -> ScamAtEnd {
    call_snap::sync_scope(snap.clone(), || {
        let trusted = caller_is_trusted(caller, sim);
        let owner_flagged = scam_db::caller_facts(caller, sim).owner_flagged;
        // The contacts as they are now: the owner may have added the number during the call.
        let in_contacts = contacts::lookup(caller, sim).is_some();
        let scam = standing_scam(judged, trusted);
        let uncleared = uncleared_scam(judged, trusted);
        let end_hint = trusted_end_hint(events, scam.as_ref().or(uncleared.as_ref()), trusted);
        let remembers = scam.as_ref().is_some_and(|j| remembers_scam_number_at_end(j, transcript, in_contacts));
        let number_key = if remembers { scam_db::number_key(caller, sim) } else { None };
        ScamAtEnd { trusted, owner_flagged, scam, uncleared, end_hint, remembers, in_contacts, number_key }
    })
}

/// The caller's own words so far, by the call's transcript.
fn caller_words(live_transcript: &Arc<std::sync::Mutex<String>>) -> String {
    let raw = live_transcript.lock().map(|g| g.clone()).unwrap_or_default();
    let merged = gemini_live::merge_dialogue_fragments(raw.trim());
    merged.lines().filter_map(|l| l.strip_prefix("對方：")).collect::<Vec<_>>().join("\n")
}

/// The other side's lines of the merged `dialogue`.
pub(crate) fn callee_lines(dialogue: &str) -> String {
    dialogue.lines().filter(|l| l.starts_with("對方：")).collect::<Vec<_>>().join("\n")
}

/// The call's transcript as it is now.
fn said_so_far(live_transcript: &Arc<std::sync::Mutex<String>>) -> String {
    live_transcript.lock().map(|g| g.clone()).unwrap_or_default()
}

/// Press-1 hangup: Gemini live STT (+ optional Whisper AI segment) → **summary** → notification.
/// The notification body is the summary only (not raw fragment dump). Hangup already stopped Live.
/// `snap`: the data the call read ([call_snap]); the summary keeps it to its end.
/// The caller hung up right after speaking: their last words may still be on
/// their way, and the Live session reads on a moment for them ([caller_tail]):
/// the record waits for it (at most `caller_tail::RECORD_WAIT`), in the background.
/// What they had said yes to has its tasks by then.
fn spawn_ai_talk_tg_summary(
    state: &AppState,
    record: &CallRecord,
    live_transcript: Arc<std::sync::Mutex<String>>,
    appointment_book: Option<Arc<appointments::CallAppointments>>,
    snap: Arc<call_snap::CallSnap>,
) {
    let live_transcript = last_words(appointment_book.as_ref(), &live_transcript);
    if !caller_tail::pending(&live_transcript) {
        ai_talk_tg_summary_now(state, record, live_transcript, appointment_book, snap);
        return;
    }
    let state = state.clone();
    let record = record.clone();
    let wrap_up = state.calls.wrap_up();
    tokio::spawn(async move {
        let _wrap_up = wrap_up;
        let mut early = appointments::EarlyTasks::default();
        if may_book(&record) {
            let agreed = appointment_book.as_ref().map_or_else(|| record.appointment.clone(), |b| b.outcome());
            early.keep(&state.task_store, &state.calls, &record, agreed.as_ref()).await;
        }
        let waited = caller_tail::settled(&live_transcript, caller_tail::RECORD_WAIT).await;
        info!(
            "ai talk summary waited for the caller's last words serial={} call_id={} waited_ms={}",
            record.serial,
            record.id,
            waited.as_millis()
        );
        ai_talk_tg_summary_with(&state, &record, live_transcript, appointment_book, snap, early);
    });
}

/// As far as the record of the call tells: not a sales / scam call, answered by the
/// AI, and none it made itself.
fn may_book(record: &CallRecord) -> bool {
    record.scam.is_none()
        && !record.events.iter().any(|e| e == "persona_stall_spam")
        && !ai_missed(record)
        && !appointments::is_ai_callback(&record.events)
        && !errands::is_errand_record(&record.events)
}

fn ai_talk_tg_summary_now(
    state: &AppState,
    record: &CallRecord,
    live_transcript: Arc<std::sync::Mutex<String>>,
    appointment_book: Option<Arc<appointments::CallAppointments>>,
    snap: Arc<call_snap::CallSnap>,
) {
    ai_talk_tg_summary_with(state, record, live_transcript, appointment_book, snap, appointments::EarlyTasks::default());
}

/// Where the last part of a call was written down ([`appointments::CallAppointments::parts`]),
/// `given` being the words its end came with.
fn last_words(book: Option<&Arc<appointments::CallAppointments>>, given: &Arc<std::sync::Mutex<String>>) -> Arc<std::sync::Mutex<String>> {
    book.and_then(|b| b.parts(given).pop()).unwrap_or_else(|| given.clone())
}

/// The words of one part of a call whose line dropped, and where they are on its recording.
struct EarlierWords {
    raw: String,
    said: said_at::Said,
}

/// [`said_at::Said::line_starts`] of a call in several parts, `lines` in all. A line that
/// goes on after the drop starts where it did before.
fn line_starts_of(parts: &[EarlierWords], lines: usize) -> Vec<Option<u64>> {
    let mut starts: Vec<Option<u64>> = Vec::new();
    let mut last: Option<bool> = None;
    for part in parts {
        let raw = part.raw.trim();
        let said = gemini_live::merge_dialogue_fragments(raw);
        let by_caller = |l: &str| l.starts_with("對方：");
        let (Some(first), Some(end)) = (said.lines().next().map(by_caller), said.lines().last().map(by_caller)) else {
            continue;
        };
        let count = said.lines().count();
        let mut of_part = part.said.line_starts(raw, count);
        of_part.resize(count, None);
        starts.extend(of_part.into_iter().skip(usize::from(last == Some(first))));
        last = Some(end);
    }
    if starts.len() != lines || starts.iter().all(Option::is_none) {
        return Vec::new();
    }
    starts
}

/// [`ai_talk_tg_summary_now`]; `early`: the tasks made of the call so far.
fn ai_talk_tg_summary_with(
    state: &AppState,
    record: &CallRecord,
    live_transcript: Arc<std::sync::Mutex<String>>,
    appointment_book: Option<Arc<appointments::CallAppointments>>,
    snap: Arc<call_snap::CallSnap>,
    mut early: appointments::EarlyTasks,
) {
    let http = state.http.clone();
    let settings = state.settings.clone();
    let settings_store = state.settings_store.clone();
    let calls = state.calls.clone();
    let calls_root = state.calls.root().to_path_buf();
    let caller = record.caller_id.clone();
    let serial = record.serial.clone();
    let call_id = record.id.clone();
    let ai_rel = record.ai_audio_path.clone();
    let remote_rel = record.remote_audio_path.clone();
    let duration_ms = record.duration_ms;
    // The AI's call-back with an appointment's answer: no appointment and no
    // calendar suggestion from it, its own title, its result for the task.
    let ai_callback = appointments::is_ai_callback(&record.events);
    // With the `place_call` id of the round this call was: a late summary must
    // not end the task's next round.
    let (callback_task, callback_round) = match ai_callback.then(|| appointments::take_call_round(&call_id)).flatten() {
        Some((task_id, round)) => (Some(task_id), round),
        None => (None, String::new()),
    };
    // An errand's call: its own result and notification ([`errands::after_call`]).
    let errand_call = errands::is_errand_record(&record.events);
    let errand_store = state.errands.clone();
    // A call-back nobody answered ends the AI's way too: no "AI failed".
    let ai_failed = record_had_ai_fail_hangup(&record.events) && !ai_callback;
    let ai_missed_errand = errand_call && ai_never_got_on(&record.events);
    // What was agreed to before the line dropped stands, whoever answered after that.
    let ai_missed = ai_failed && ai_missed(record);
    // The caller heard the not-available message first, and why the AI failed when
    // the error said (a reached limit, a key that does not work).
    let ai_fail_played = ai_failed && record.events.iter().any(|e| e == "ai_fail_announced");
    let ai_fail_kind = record.events.iter().find_map(|e| voice_preview::AiFailKind::from_event(e));
    // Stalled and not let go again by the later check.
    let stalled = record.events.iter().any(|e| e == "persona_stall_spam")
        && !record.events.iter().any(|e| e == "persona_stall_released");
    let scam_defence = !record.events.iter().any(|e| e == SCAM_DEFENCE_OFF);
    let sim = record.sim_country.clone().or_else(|| phone_region::last_sim(&canonical_device_serial(&serial)));
    // The words from before the line dropped are of this call too: read as one from here on.
    let words_of = |t: &Arc<std::sync::Mutex<String>>| t.lock().map(|g| g.clone()).unwrap_or_default();
    let last_transcript = last_words(appointment_book.as_ref(), &live_transcript);
    let texts = appointment_book.as_ref().map(|b| b.parts(&live_transcript)).filter(|t| t.len() > 1).unwrap_or_default();
    let parts: Vec<EarlierWords> = texts.iter().map(|t| EarlierWords { raw: words_of(t), said: said_at::take(t) }).collect();
    let live_transcript = if parts.is_empty() {
        live_transcript
    } else {
        let whole: Vec<&str> = parts.iter().map(|p| p.raw.trim()).filter(|raw| !raw.is_empty()).collect();
        Arc::new(std::sync::Mutex::new(whole.join("\n")))
    };
    let transcript_at_end = words_of(&live_transcript);
    // Where each line starts in the recording, noted while the call went on.
    let said = said_at::take(&live_transcript);
    let ScamAtEnd { trusted, owner_flagged, scam, uncleared, end_hint, remembers, in_contacts, number_key } =
        scam_at_end(&snap, &caller, sim.as_deref(), &record.events, record.scam.as_ref(), &transcript_at_end);
    let judged = scam.is_some();
    let uncleared = uncleared.filter(|_| !ai_callback && !errand_call);
    // Remembered for the number's next calls (hidden numbers are not): the owner's
    // own marks stand over this. Not when the look alone said so.
    match scam.as_ref() {
        Some(j) if remembers => {
            if let Some(key) = number_key {
                match scam_db::numbers().record_auto(&key, &j.kind, &j.typology) {
                    Some(e) => info!("scam number remembered call_id={call_id} kind={} typology={} times={}", j.kind, j.typology, e.count),
                    None => info!("scam number already marked by the owner call_id={call_id}"),
                }
            }
        }
        Some(_) if in_contacts => {
            info!("scam number not remembered call_id={call_id} — the number is in the owner's contacts");
        }
        Some(_) => {
            info!("scam number not remembered call_id={call_id} — only the look said so, no keywords crossed the line and no scam-only words");
        }
        None => {}
    }
    // Nothing from the AI reached the caller: Gemini's own transcript is text it
    // generated but never played (e.g. 「喂？你好。」 with 0 audio) — drop it.
    let ai_silent = record.tts_bytes == 0;
    // What the call's record says it agreed to (read again from the call's book below).
    let recorded_appointment = record.appointment.clone();
    let ended_by = record.ended_by.clone();
    let task_store = state.task_store.clone();
    let control = state.control.clone();
    let call_record = record.clone();
    let wrap_up = state.calls.wrap_up();

    // The summary reads the call's data to its end (`call_snap::scope`).
    tokio::spawn(call_snap::scope(snap, async move {
        let _wrap_up = wrap_up;
        let rt = settings_store.snapshot();
        let eff = rt.effective(&settings);
        // Judged sales / scam: stalled, marked, or let go without being cleared.
        let scam_call = stalled || judged || uncleared.is_some();
        // The appointment the caller agreed to. A proposal may still be writing
        // to the calendar: wait for it. Never one from a sales / scam call or a
        // call the AI did not answer — what such a call put in the calendar
        // (and what was voided during the call) is deleted.
        // What they had said yes to when they hung up has its tasks before anything else:
        // ringing again at once, they are asked about those and not given another.
        let books = !(scam_call || ai_missed || ai_callback || errand_call);
        if books {
            let agreed = appointment_book.as_ref().map_or_else(|| recorded_appointment.clone(), |b| b.outcome());
            early.keep(&task_store, &calls, &call_record, agreed.as_ref()).await;
        }
        let (agreed, mut voided) = match &appointment_book {
            Some(book) => {
                book.settled(appointments::TOOL_WAIT).await;
                // They said yes and were gone before the AI could set it.
                if !(scam_call || ai_missed || ai_silent) {
                    book.of_call(&call_id);
                    if books {
                        early.finish_agreed(&task_store, &calls, &call_record, book, said_so_far(&live_transcript)).await;
                    } else {
                        // No task before it is read, and none noted as made.
                        book.finish_agreed().await;
                        calls.keep_after_call(&call_id, book.outcome(), said_so_far(&live_transcript)).await;
                    }
                    book.keep_left_open(&caller_words(&live_transcript)).await;
                }
                // A time sent back for the caller's yes that they hung up on is kept, marked unconfirmed.
                book.seal_unconfirmed();
                book.close()
            }
            None => (recorded_appointment, Vec::new()),
        };
        // A stop from here on leaves this to the next start ([`see_to_after_call`]).
        if !errand_call {
            calls.keep_after_call(&call_id, agreed.clone(), said_so_far(&live_transcript)).await;
        }
        if books {
            early.keep(&task_store, &calls, &call_record, agreed.as_ref()).await;
        } else {
            early.take_back(&task_store, &call_record).await;
        }
        // Answered before the summary is there, the answer goes out from the same SIM.
        if let Some(sub) = call_record.sim_sub_id {
            for id in early.ids() {
                control.remember_task_sim(&id, &serial, sub).await;
            }
        }
        let mut appointment = match agreed {
            Some(a) if scam_call || ai_missed => {
                task_store.desk().stand_down(&a);
                voided.extend(appointments::events_without_task(&task_store, &call_id, &a).await);
                None
            }
            other => other,
        };
        let mut void_failed = appointments::void_events(control.as_ref(), &serial, &voided).await;
        if !voided.is_empty() {
            info!(
                "voided appointment events serial={serial} call_id={call_id} count={} not_deleted={}",
                voided.len(),
                void_failed.len()
            );
        }
        // How the times of a call that looked at the calendar really stand: the
        // summary goes by these, not by what was said of them.
        let mut booking_results = match &appointment_book {
            Some(book) if !(scam_call || ai_missed) => book.results(&void_failed),
            _ => Vec::new(),
        };
        // The appointments this number had before the call, and what the caller
        // had done with them.
        let console = settings_store::effective_console_url(&eff);
        let owner = appointments::Owner { rt: &rt, console: &console, store: &task_store, calls: &calls, control: Some(control.as_ref()) };
        if let Some(book) = appointment_book.as_ref().filter(|_| ai_missed && !scam_call) {
            Box::pin(book.requests_not_done()).await;
        }
        let mut prior = match &appointment_book {
            Some(book) => owner.settle_changes(book, &caller, &serial, sim.as_deref(), scam_call).await,
            None => appointments::PriorOutcome::default(),
        };
        let looked_up = !booking_results.is_empty();
        booking_results.append(&mut prior.results);
        // Nothing was set on the call itself: the summary is asked what the caller wanted.
        let wish_check = match &appointment_book {
            Some(book) if !(scam_call || ai_missed || ai_silent) => book.check_wish(&caller_words(&live_transcript)).await,
            _ => None,
        };
        let told = appointment_book.as_ref().filter(|_| !(scam_call || ai_missed || ai_silent)).and_then(|b| b.told());
        // The web record (summary + full dialogue) is kept even with notifications off.
        // An interrupted call has its own notice; the summary is only kept.
        let interrupted = call_record.events.iter().any(|e| e == calls::INTERRUPTED_EVENT);
        let notify_on = notify_configured(&eff) && !interrupted;
        let backend = notify_primary_backend(&eff).unwrap_or("none");

        // Caller-side Whisper first (Live STT can be empty / assistant-only, and the summary then misses the matter).
        let raw = live_transcript.lock().map(|g| g.clone()).unwrap_or_default();
        let live = if ai_silent {
            // What an errand's call heard is kept all the same: a voice menu says the opening
            // hours to an AI that never speaks.
            if errand_call { locale::fix_names(&callee_lines(&gemini_live::merge_dialogue_fragments(raw.trim()))) } else { String::new() }
        } else {
            // One line per speaker run, STT placeholders (<no speech detected>) dropped.
            // Names the transcription keeps getting wrong are put right once
            // the fragments are joined (a name can span two fragments).
            locale::fix_names(&gemini_live::merge_dialogue_fragments(raw.trim()))
        };
        // Where each of those lines starts in the recording (the console follows it).
        let starts = match live.lines().count() {
            0 => Vec::new(),
            _ if ai_silent => Vec::new(),
            lines if parts.is_empty() => said.line_starts(raw.trim(), lines),
            lines => line_starts_of(&parts, lines),
        };
        // Where the AI's voice was cut off, the words it did not get to say: kept
        // apart from `live` (all that reads it takes it as said) for the console
        // only, which shows them greyed.
        let unheard = if ai_silent {
            Vec::new()
        } else {
            let noted = live_text::take_unheard(&serial, &last_transcript);
            heard::unheard_for(&live, noted.iter().map(|u| locale::fix_names(&locale::for_owner(u))).collect())
        };
        // Lines said in another language are translated only when the owner asks on
        // the call's page (POST /api/call/{id}/translate): no request is spent on
        // calls nobody wants translated.
        let mut translation = tokio::spawn(async { Vec::<Option<String>>::new() });
        // A call-back: did the callee say anything (else nobody answered)?
        let callee_answered = ai_callback
            && appointments::callee_spoke(&gemini_live::merge_dialogue_fragments(
                live_transcript.lock().map(|g| g.clone()).unwrap_or_default().trim(),
            ));
        // A stalled sales / scam call — or any long call — may run up to 6 hours
        // (all of it recorded): Whisper on that would pin the agent
        // host's CPUs during other calls and time out, and Gemini's own dialogue is the
        // primary record anyway.
        let long_call = duration_ms > WHISPER_MAX_CALL_MS;
        let (whisper, remote_tx) = if stalled || long_call {
            info!(
                "ai talk whisper skipped (stall={stalled} long={long_call}) serial={serial} secs={}",
                duration_ms / 1000
            );
            (String::new(), String::new())
        } else {
            let whisper = whisper_call_wav(
                &http,
                &eff,
                &calls_root,
                ai_rel.as_deref(),
                &serial,
                "_ai.wav",
            )
            .await;
            let remote_tx = whisper_call_wav(
                &http,
                &eff,
                &calls_root,
                remote_rel.as_deref(),
                &serial,
                "_remote.wav",
            )
            .await;
            (whisper, remote_tx)
        };
        let live_full = live.clone();
        // The language the AI's call-back speaks: the one the caller spoke, when
        // that is known. When it is not, the language the call was held in, as
        // before. One the AI has no setting for: marked so, and the call-back
        // speaks the callee's language. Answering and errands are unchanged.
        if let Some(a) = appointment.as_mut() {
            appointments::note_callback_language(a, &live_full, locale::current());
        }
        let live = clip_dialogue_for_summary(&live);
        // A number (or e-mail) the caller said to reach them on, from their own
        // words only (the AI may repeat or make one up): kept on the record and
        // on the call's task. Not from a sales / scam call or one the AI missed.
        let spoken_contact = if stalled || uncleared.is_some() || ai_failed || ai_callback {
            None
        } else {
            let region = call_record
                .sim_country
                .clone()
                .or_else(|| phone_region::country_of_code(&rt.effective_country_code()).map(str::to_string))
                .unwrap_or_else(|| rt.default_region().to_string());
            extract::extract_spoken_contact_in(
                &caller_side_text(&live_full, &remote_tx),
                &caller,
                Some(&region),
            )
        };
        // All they said, for the owner, where one is not the caller ID or they corrected it.
        let numbers_said = if stalled || uncleared.is_some() || ai_failed || ai_callback || errand_call {
            Vec::new()
        } else {
            let region = call_record
                .sim_country
                .clone()
                .or_else(|| phone_region::country_of_code(&rt.effective_country_code()).map(str::to_string))
                .unwrap_or_else(|| rt.default_region().to_string());
            extract::numbers_to_show(&caller_side_text(&live_full, &remote_tx), &caller, Some(&region))
        };
        if let Some(c) = &spoken_contact {
            let kept = calls.set_reply_contact(&call_id, &c.method, &c.contact).await;
            info!(
                "spoken reply contact serial={serial} call_id={call_id} method={} kept_on_record={kept}",
                c.method
            );
        }

        // Gemini's own labelled dialogue is the primary source; Whisper backs it up
        // (noisy lines → garbage). Sections are explained to the summary model
        // in `TG_SUMMARY_SYSTEM_PROMPT`.
        // What the owner told the AI from the phone: kept on the record apart
        // from what was said, and the summary knows it as the owner's words.
        let owner_notes = live_feed::take_owner_notes(&call_id);
        let have_any = !live.is_empty() || !whisper.is_empty() || !remote_tx.is_empty();
        let transcript = if have_any {
            let input = if errand_call {
                summary::build_errand_summary_input(duration_ms, &live, &whisper, &remote_tx)
            } else {
                // The note is for the model only: the page shows `end_hint` itself.
                let facts = if scam_defence { end_hint.clone() } else { summary::not_checked_hint(&end_hint) };
                let input = summary::build_summary_input(&caller, duration_ms, &facts, &live, &whisper, &remote_tx);
                if rt.gemini_caller_number { input } else { summary::without_number(&input, &caller) }
            };
            let input = summary::add_owner_notes_with_delivery(&input, &owner_notes.iter().map(|n| (n.text.as_str(), n.passed_on)).collect::<Vec<_>>());
            let input = summary::add_booking_results(&input, &booking_results);
            let input = summary::add_caller_details(&input, told.as_deref());
            // Every model reads the call as this: the summary, a summary
            // written again later and a calendar suggestion. An errand's
            // errand brief keeps the owner's private values out of it.
            if errand_call {
                // Its values no longer known (gone before this end): nothing of it goes out.
                errands::for_models(&errand_store, callback_task.as_deref(), &call_id, true, &input).unwrap_or_else(|| {
                    info!("errand call serial={serial} call_id={call_id}: its private values are gone, the summary reads no words");
                    String::new()
                })
            } else {
                input
            }
        } else {
            String::new()
        };
        let mut source = match (!live.is_empty(), !whisper.is_empty() || !remote_tx.is_empty()) {
            (true, true) => "summary_input=gemini+whisper",
            (true, false) => "gemini_live_stt",
            (false, true) => "whisper_only",
            (false, false) => "none",
        };

        let caller_disp = if caller.trim().is_empty() {
            "unknown"
        } else {
            caller.trim()
        };
        let secs = duration_ms as f64 / 1000.0;
        let mut note_source = "model";
        // The summary service's quota ran out: when the summary is tried again
        // (not for a stalled sales / scam call, whose stand-in already says what it was).
        let mut quota_back: Option<chrono::DateTime<chrono::Utc>> = None;
        // Busy, too slow, or cut off: tried again, without saying the quota ran out.
        let mut retry_at: Option<chrono::DateTime<chrono::Utc>> = None;
        // A daily quota is still out until this. One try is kept for after it.
        let mut daily_until: Option<chrono::DateTime<chrono::Utc>> = None;
        // The question goes to the summary alone, now or later.
        let summary_input = match &wish_check {
            Some(check) if !transcript.trim().is_empty() => summary::add_booking_check(&transcript, check, looked_up),
            _ => transcript.clone(),
        };
        let mut wish: Option<summary::BookingWish> = None;

        let mut body = if !transcript.trim().is_empty() {
            if summary::summary_endpoint(&eff).is_some() {
                info!(
                    "ai talk summarize serial={serial} tx_chars={}",
                    transcript.chars().count()
                );
                source = "llm_summary";
                // Not written again later for a caller let go but not cleared either:
                // what they asked for goes on top of it below.
                let later = !stalled && uncleared.is_none();
                let s = summary::summarize_full(&http, &eff, &caller, &summary_input, trusted, later).await;
                if later {
                    quota_back = s.quota_back;
                    retry_at = s.retry_at;
                    daily_until = s.daily_until;
                }
                wish = s.wish;
                s.text
            } else {
                warn!("ai talk summary skipped serial={serial}: no summary service (set a Gemini key or another OpenAI-compatible service)");
                let _ = caller_disp;
                note_source = "no_key";
                let p = locale::notify_words();
                let sep = p.sep.as_str();
                format!(
                    "{}{sep}{}\n{}{sep}{}",
                    p.s_matter, p.s_no_service, p.s_todo, p.s_see_transcript
                )
            }
        } else if ai_failed {
            note_source = "ai_fail";
            ai_fail_summary_body(locale::notify_lang(), secs, ai_fail_played, ai_fail_kind)
        } else {
            note_source = "none";
            let lang = locale::notify_lang();
            let p = locale::words(lang);
            let sep = p.sep.as_str();
            format!(
                "{}{sep}{}\n{}{sep}{}",
                p.s_matter,
                locale::fill(&p.s_no_transcript, &locale::duration(lang, secs)),
                p.s_todo,
                p.s_listen_recording
            )
        };
        // The stand-in the summary written later takes the place of.
        let mut quota_stand_in = if quota_back.is_some() { body.clone() } else { String::new() };
        let mut retry_stand_in = if quota_back.is_none() && retry_at.is_some() { body.clone() } else { String::new() };
        if note_source == "model" && quota_back.is_some() {
            note_source = "quota";
        } else if note_source == "model" && summary::is_fallback_summary(&body) {
            note_source = "fallback";
            if stalled {
                // We know what it was without the summary model: say so instead of a quote.
                body = stall_fallback_summary(&live_full, secs, scam.as_ref());
            }
        }
        if let Some(j) = &uncleared {
            body = summary_with_what_they_asked(&body, &live_full, j);
        }
        if ai_failed {
            ensure_summary_says_ai_failed(&mut body, locale::notify_lang());
        }
        if ai_failed && note_source != "ai_fail" {
            // The summary of what was said does not name the cause: add it.
            if let Some((why, fix)) = ai_fail_why_fix(locale::notify_lang(), ai_fail_kind) {
                let p = locale::notify_words();
                let sep = p.sep.as_str();
                body.push_str(&format!("\n{}{sep}{why}\n{}{sep}{fix}", p.n_reason, p.s_todo));
            }
        }
        if ai_callback && !errand_call {
            let code = if callee_answered { "answered" } else { "no_answer" };
            body.insert_str(0, &format!("{}\n", appointments::callback_result_line(locale::notify_lang(), code, &caller)));
        }

        // An appointment from a sales / scam call the check during the call
        // missed: the summary marks the call so, in the words its prompt
        // prescribes (or, when no summary model answered, the caller's words
        // score as one — the model's judgement beats keywords: a bank booking
        // a visit about the owner's own loan is no pitch). A caller following
        // up on the owner's own matter never is. Like a call judged during the
        // call: no card, what it put in the calendar is deleted, and the
        // summary says so. Calls without an appointment are left as they were.
        let says_sales = scam_defence
            && !stalled
            && !trusted
            && !judged
            && (appointment.is_some() || wish.is_some() || appointment_book.as_ref().is_some_and(|b| b.touches_earlier()))
            && !gemini_live::dialogue_own_matter(&live_full)
            && (summary::summary_says_sales(locale::notify_lang(), &body)
                || (note_source != "model"
                    && !appointment_book.as_ref().is_some_and(|b| b.was_reviewed_normal())
                    && gemini_live::dialogue_is_sales_for(&live_full, owner_flagged)));
        let late_sales = says_sales && appointment.is_some();
        // What a call judged during the call had in the calendar is said too.
        let mut sales_voided = appointments::deleted_with_call(voided, &void_failed, scam_call || ai_missed);
        // As the summary was told it stood.
        let mut told_to_summary = appointment.clone();
        if late_sales {
            early.take_back(&task_store, &call_record).await;
            if let Some(a) = appointment.take() {
                task_store.desk().stand_down(&a);
                let events = appointments::events_without_task(&task_store, &call_id, &a).await;
                let failed = appointments::void_events(control.as_ref(), &serial, &events).await;
                info!(
                    "appointment voided after the call (sales / scam) serial={serial} call_id={call_id} events={} not_deleted={}",
                    events.len(),
                    failed.len()
                );
                sales_voided.extend(events.into_iter().filter(|e| !failed.contains(e)));
                void_failed.extend(failed);
            }
        }

        // The call is judged: what the caller had agreed to for an appointment from
        // before it and was gone is done now. Not for a sales / scam call: the owner
        // learns what it asked for, and what was changed on it and can be undone.
        if let Some(book) = appointment_book.as_ref().filter(|_| !(scam_call || ai_missed || ai_silent)) {
            if book.finish_changes(says_sales).await {
                let after = owner.settle_changes(book, &caller, &serial, sim.as_deref(), false).await;
                (prior.todo, prior.note) = (after.todo, after.note);
                if !late_sales {
                    appointment = book.outcome();
                    if let Some(a) = appointment.as_mut() {
                        appointments::note_callback_language(a, &live_full, locale::current());
                    }
                    told_to_summary = appointment.clone();
                }
            }
        }

        // One judged so only now, read again after a restart: nothing it left on an
        // earlier appointment is done or made a new time of either.
        let let_go = scam_call || ai_missed || ai_silent || says_sales || appointment_book.as_ref().is_some_and(|b| b.is_discarded());
        let not_done = if let_go { Box::pin(owner.drop_unjudged(&call_id)).await } else { Vec::new() };

        // What the caller wanted, for a call that set nothing: kept for them after
        // all, or what was kept when they hung up let go.
        if let (Some(book), Some(wish), Some(check), false) = (&appointment_book, &wish, &wish_check, says_sales) {
            if book.settle_wish(wish, check).await {
                // A new time for one from before the call: that one goes with it.
                let after = owner.settle_changes(book, &caller, &serial, sim.as_deref(), false).await;
                (prior.todo, prior.note) = (after.todo, after.note);
                appointment = book.outcome();
                if let Some(a) = appointment.as_mut() {
                    appointments::note_callback_language(a, &live_full, locale::current());
                }
            }
        }

        // The owner may have answered on it by now, or another call changed it.
        let stands = early.as_they_stand(&task_store, appointment.as_ref()).await;
        let open = appointments::open_only(stands.as_ref());

        // What is left to do is the program's to say, not read from the call: a
        // caller told "it is cancelled" with the event still there is no "nothing".
        if !booking_results.is_empty() || wish_check.is_some() || !not_done.is_empty() {
            let set = (!late_sales).then(|| appointments::todo_line(open.as_ref(), &void_failed)).flatten();
            let gone = appointments::taken_off(told_to_summary.as_ref(), appointment.as_ref());
            let todo: Vec<String> = set.into_iter().chain(prior.todo).chain(not_done).chain(gone).collect();
            let note = prior.note.filter(|_| !late_sales);
            let lang = locale::notify_lang();
            let told = |text: &str, by_model: bool| {
                let text = if todo.is_empty() { text.to_string() } else { summary::with_todo(lang, text, &todo.join(" / "), by_model) };
                match &note {
                    Some(note) => summary::note_in_todo(lang, &text, note),
                    None => text,
                }
            };
            if todo.is_empty() && note.is_none() {
                // As the model wrote it.
            } else if !quota_stand_in.is_empty() {
                let with = told(&quota_stand_in, false);
                body = body.replacen(&quota_stand_in, &with, 1);
                quota_stand_in = with;
            } else if !retry_stand_in.is_empty() {
                let with = told(&retry_stand_in, false);
                body = body.replacen(&retry_stand_in, &with, 1);
                retry_stand_in = with;
            } else {
                body = told(&body, note_source == "model");
            }
        }

        if !numbers_said.is_empty() && !says_sales {
            let p = locale::notify_words();
            let line = locale::fill(&p.s_numbers_said, &numbers_said.join(", "));
            body.push_str(&format!("\n{}", locale::fill(&line, &display_caller_id(&caller))));
        }

        // A date the call fixed (delivery, appointment, callback time) becomes a
        // calendar suggestion; sales calls and failed calls are not asked about.
        // An appointment the AI took is that date already (no second suggestion).
        // It is asked for in the background (the model may be overloaded: two
        // fallback models once took 2.5 minutes), so the notes below are saved at
        // once; the suggestion is added to them later, or dropped after
        // `calendar::SUGGEST_TOTAL`.
        let mut calendar_event: Option<calendar::Event> = None;
        let calendar_deadline = tokio::time::Instant::now() + calendar::SUGGEST_TOTAL + std::time::Duration::from_secs(2);
        let mut calendar_task = if rt.calendar_suggest
            && appointment.is_none()
            && !ai_callback
            && note_source == "model"
            && !stalled
            && !judged
            && uncleared.is_none()
            && !late_sales
            && !ai_failed
        {
            let http = http.clone();
            let eff = eff.clone();
            let transcript = transcript.clone();
            let serial = serial.clone();
            Some(call_snap::spawn_in_scope(async move {
                let ev = calendar::suggest(&http, &eff, &transcript).await;
                if let Some(ev) = &ev {
                    info!("calendar suggestion serial={serial} start={} all_day={}", ev.start, ev.all_day);
                }
                ev
            }))
        } else {
            None
        };

        // The web console keeps the details; the notification stays short.
        // Speaker labels in the owner's language ("Caller: …"). The masked copy
        // is taken now, before the errand clears its private values (plan §14.0).
        let dialogue = gemini_live::localize_dialogue(&live_full, locale::notify_lang());
        let (model_dialogue, model_checked) = match errand_call.then(|| errands::for_models(&errand_store, callback_task.as_deref(), &call_id, true, &dialogue)) {
            Some(Some(masked)) if masked == dialogue => (String::new(), true),
            Some(Some(masked)) => (masked, true),
            _ => (String::new(), false),
        };
        // An address given for an errand's call alone is in no record of it.
        let kept = |text: &str| if errand_call { errands::for_record(&errand_store, callback_task.as_deref(), text) } else { text.to_string() };
        let notes = calls::CallNotes {
            summary: kept(&body),
            dialogue: kept(&dialogue),
            model_dialogue,
            model_checked,
            // Added below when the translation arrives (the notes do not wait for it).
            dialogue_translations: Vec::new(),
            dialogue_unheard: unheard.iter().map(|t| kept(t)).collect(),
            dialogue_starts_ms: starts,
            owner_notes: owner_notes.into_iter().map(|n| live_feed::OwnerNote { text: kept(&n.text), ..n }).collect(),
            recording_text: kept(&remote_tx),
            end_hint: end_hint.clone(),
            source: note_source.to_string(),
            summary_retry_at: quota_back.map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            updated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            calendar: stands.as_ref().map(|a| a.calendar_event()),
            appointment: stands.clone(),
        };
        // The same kind and SIM the notice below uses. Kept on the queue so a
        // summary sent later (the quota came back) does not look the contact up
        // again with a SIM another call may have reported since.
        let notice_sim = notice_sim_from(
            call_record.sim_country.clone(),
            phone_region::last_sim(&canonical_device_serial(&serial)),
        );
        let notice_scam = judged || stalled || uncleared.is_some();
        match calls.save_notes(&call_id, &notes).await {
            Ok(()) => {
                info!(
                    "call notes saved id={call_id} source={note_source} summary_chars={} dialogue_chars={}",
                    notes.summary.chars().count(),
                    notes.dialogue.chars().count()
                );
                // Summarized again once the quota is back, or after a busy try, and sent then.
                let due = quota_back.or(retry_at);
                let stand_in = if !quota_stand_in.is_empty() { quota_stand_in } else { retry_stand_in };
                if let (Some(due), Some(waiting)) = (due, summary_retry::current()) {
                    waiting.add(summary_retry::Pending {
                        call_id: call_id.clone(),
                        caller: caller.clone(),
                        serial: serial.clone(),
                        input: summary_input.clone(),
                        trusted,
                        stand_in,
                        notify: !errand_call && !interrupted,
                        callback: ai_callback,
                        scam: notice_scam,
                        sim_country: notice_sim.clone(),
                        call_at: chrono::Utc::now(),
                        due,
                        tries: 0,
                        daily_until,
                    });
                }
            }
            Err(e) => warn!("call notes save failed id={call_id}: {e:#}"),
        }
        if let Some(book) = &appointment_book {
            owner.note_record(book, &call_id).await;
        }
        let local = (crate::config::is_embedded() && !errand_call && !interrupted).then(|| {
            let ct_name = contacts::lookup(&caller, notice_sim.as_deref()).map(|c| c.name);
            let caller_disp = contacts::named_number(&display_caller_id(&caller), ct_name.as_deref());
            let (kind, title, scam_flag) = local_summary_notice(&caller_disp, ai_callback, notice_scam);
            serde_json::json!({
                "type": "local_notice",
                "kind": kind,
                "call_id": call_id,
                "caller_id": caller,
                "caller_name": ct_name.unwrap_or_default(),
                "title": title,
                "body": notes.summary,
                "scam": scam_flag,
            })
        });
        // Appointment: its task now (the owner's buttons act on it), the card or
        // the text message after the summary.
        // A call can agree on several appointments: one task (and one card or
        // text) each.
        let mut appointment_tasks = early.finish(&task_store, &calls, &call_record, appointment.as_ref()).await;
        // It has some already where the program was stopped before the call was read.
        let called_off = if appointment.is_none() && (says_sales || scam_call || ai_missed) {
            owner.call_off_sales(&http, &call_id).await
        } else {
            Vec::new()
        };
        for task in appointment_tasks.iter_mut() {
            if let Some(sub) = call_record.sim_sub_id {
                control.remember_task_sim(&task.id, &serial, sub).await;
            }
            // Another number they left with the appointment is only for the owner to see.
            let left = |c: &str| task.appointment.as_ref().is_some_and(|a| appointments::is_left_number(a, c));
            if let Some(c) = spoken_contact.as_ref().filter(|c| !left(&c.contact)) {
                let patch = TaskPatch {
                    reply_contact: Some(Some(c.contact.clone())),
                    ..Default::default()
                };
                match task_store.patch(&task.id, patch).await {
                    Ok(t) => *task = t,
                    Err(e) => warn!("task reply contact patch failed id={}: {e:#}", task.id),
                }
            }
        }
        // The call's page in the web console, where a pending appointment is decided.
        let detail_url = notify::call_detail_url(&eff, &call_id);
        // What the notice says below the summary.
        let mut below = String::new();
        if let Some(a) = &open {
            below.push('\n');
            below.push_str(&appointments::summary_line(a, &detail_url));
        }
        for e in &void_failed {
            below.push('\n');
            below.push_str(&appointments::void_failed_line(e));
        }
        for e in &sales_voided {
            below.push('\n');
            below.push_str(&appointments::sales_void_line(e));
        }
        for line in &called_off {
            below.push('\n');
            below.push_str(line);
        }
        let link = call_detail_line(&eff, &call_id);
        if !link.is_empty() {
            below.push('\n');
            below.push_str(&link);
        }
        let sends = notify_on && !errand_call;
        // Only now: stopped before the tasks are complete, the next start reads the call again.
        let mut untold: Vec<String> = appointment_tasks.iter().map(|t| t.id.clone()).collect();
        let left = appointment.clone().unwrap_or_default();
        let to_tell = untold.clone();
        let telling = SummaryTold { calls: &calls, control: control.as_ref(), call: &call_record, appointment: &left, tasks: &to_tell };
        let mut notice = calls::SummaryNotice { body: if sends { format!("{body}{below}") } else { String::new() }, callback: ai_callback, local, tries: 0 };
        telling.keep(&notice).await;
        telling.on_the_phone(&mut notice).await;
        if sends {
            calendar_ready(&mut calendar_task, &mut calendar_event, CALENDAR_NOTIFY_GRACE).await;
            if let Some(ev) = &calendar_event {
                let label = &locale::notify_words().n_calendar;
                body.push_str(&format!("\n{label}{}{} ({})", locale::notify_kv_sep(), ev.title, ev.when()));
                // One tap adds it to the calendar the owner chose (setting
                // `calendar_app`): its form, or the call's `.ics` at the console's
                // address (no link for Apple / .ics without one). Not chosen
                // yet: no calendar is picked for them — the call's page (the
                // last line) asks which one on "Add to calendar".
                let ics = calendar::ics_url(&settings_store::effective_console_url(&eff), &format!("call/{call_id}"));
                let link = if calendar::sanitize_app(&rt.calendar_app).is_empty() {
                    String::new()
                } else {
                    ev.link_for(&rt.calendar_app, "", &ics)
                };
                if !link.is_empty() {
                    body.push_str(&format!("\n{link}"));
                }
            }
            body.push_str(&below);
            let ok = telling.on_the_channels(&http, &eff, &mut notice, &body).await;
            info!(
                "ai talk tg summary notify serial={serial} backend={backend} ok={ok} source={source} body_chars={} tx_chars={}",
                body.chars().count(),
                transcript.chars().count()
            );
        } else if errand_call {
            info!("errand call serial={serial}: no summary notice, the errand sends its own");
        } else {
            info!("ai talk tg summary skipped (notify not configured) serial={serial} — notes on web only");
        }
        let rt = settings_store.snapshot();
        let console = settings_store::effective_console_url(&rt.effective(&settings));
        let owner = appointments::Owner { rt: &rt, console: &console, store: &task_store, calls: &calls, control: Some(control.as_ref()) };
        for task in appointment_tasks {
            appointments::after_summary(&http, &owner, &task, &detail_url).await;
            untold.retain(|id| *id != task.id);
            calls.after_call_to_tell(&call_id, &left, untold.clone(), notice.clone()).await;
        }
        // Nobody is texted by itself after a sales / scam call, whether that was
        // decided during the call or only once it was read.
        if let Some(book) = appointment_book.as_ref().filter(|_| !(says_sales || scam_call)) {
            owner.text_changes(&http, book).await;
        }
        if let Some(task_id) = &callback_task {
            let ctx = appointments::CallbackCtx {
                http: &http,
                settings: &eff,
                tasks: task_store.as_ref(),
                control: control.as_ref(),
                errands: Some(errand_store.as_ref()),
            };
            if errand_call {
                errand_store.note_ended_by(task_id, ended_by.as_deref());
                errand_store.note_ai_missed(task_id, ai_missed_errand);
                errands::after_call(&ctx, &errand_store, task_id, &call_id, &live_full, &notes.summary, callee_answered).await;
                if let Some(summary) = errands::record_summary(&errand_store, task_id, &call_id, &notes.summary) {
                    let kept = calls
                        .update_notes(&call_id, |n| {
                            n.summary = summary;
                            true
                        })
                        .await;
                    match kept {
                        Ok(_) => info!("errand call id={call_id}: the summary follows the errand's result"),
                        Err(e) => warn!("errand call summary save failed id={call_id}: {e:#}"),
                    }
                }
            }
            appointments::callback_round_over(&ctx, task_id, &callback_round, callee_answered).await;
        }
        // Last, so a slow translation or calendar suggestion holds up nothing and
        // their one write comes after every other write to these notes (the
        // appointments' included). It reads the notes back and adds only these two.
        let calendar_left = calendar_deadline.saturating_duration_since(tokio::time::Instant::now());
        let (_, dialogue_translations) = tokio::join!(
            calendar_ready(&mut calendar_task, &mut calendar_event, calendar_left),
            async {
                match tokio::time::timeout(TRANSLATE_WAIT, &mut translation).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => {
                        warn!("dialogue translation task failed serial={serial}: {e}");
                        Vec::new()
                    }
                    Err(_) => {
                        translation.abort();
                        warn!("dialogue translation timed out serial={serial}");
                        Vec::new()
                    }
                }
            }
        );
        if let Some(task) = calendar_task.take() {
            task.abort();
            warn!("calendar suggestion dropped serial={serial}: no answer in time");
        }
        match calls.add_late_notes(&call_id, calendar_event.clone(), dialogue_translations).await {
            Ok(true) => info!(
                "call notes calendar/translations added id={call_id} calendar={}",
                calendar_event.is_some()
            ),
            Ok(false) => {}
            Err(e) => warn!("call notes late save failed id={call_id}: {e:#}"),
        }
    }));
}

/// The number a to-do call-back may be matched on. A hello that names a
/// direction only when it is this outbound dial; an older app's empty number
/// after an incoming call is not one.
async fn voicemail_script_caller(
    control: &callback::ControlRegistry,
    serial: &str,
    caller_id: &str,
) -> Option<String> {
    if let Some(claim) = appointments::hello_claim(serial) {
        if claim.has_fields {
            if !claim.outbound {
                return None;
            }
            let session = control.callback_session_for("", &claim.call_id).await?;
            let same_phone = session.serial.eq_ignore_ascii_case(serial.trim())
                || canonical_device_serial(&session.serial)
                    .eq_ignore_ascii_case(&canonical_device_serial(serial));
            if !same_phone
                || matches!(
                    session.phase,
                    callback::CallbackPhase::Failed | callback::CallbackPhase::Done
                )
            {
                return None;
            }
            let number = session.number.trim();
            if number.is_empty() {
                return None;
            }
            return Some(number.to_string());
        }
    }
    if appointments::caller_has_no_digits(caller_id) && appointments::phone_incoming_open(serial) {
        return None;
    }
    Some(caller_id.to_string())
}

/// SIM country the local summary notice looks the contact up with: this
/// call's `sim_country`, else the SIM the phone reported last. An empty
/// record field is kept (the call said so); it is not replaced by the last SIM.
fn notice_sim_from(record_sim: Option<String>, last_reported: Option<String>) -> Option<String> {
    record_sim.or(last_reported)
}

/// Kind, title and scam flag of the local summary notice. The notice at the
/// end of the call and the one sent when a quota summary arrives later share
/// this, so a judged call stays a scam summary and a call-back keeps its headline.
fn local_summary_notice(caller_disp: &str, callback: bool, scam: bool) -> (&'static str, String, bool) {
    local_summary_notice_in(locale::notify_lang(), caller_disp, callback, scam)
}

fn local_summary_notice_in(lang: locale::Lang, caller_disp: &str, callback: bool, scam: bool) -> (&'static str, String, bool) {
    let title = if callback {
        appointments::callback_headline(lang, caller_disp)
    } else {
        caller_disp.to_string()
    };
    (if scam { "scam_summary" } else { "call_summary" }, title, scam)
}

#[cfg(test)]
mod closing_for_update_tests {
    use super::*;

    /// While Bageo closes for its own update the hello of a call's media
    /// connection or its ringing is what begins a call (and calls the
    /// closing off); an idle phone's control connection coming back, audio
    /// and the rest of a call going on change nothing. Not closing: every
    /// call as always.
    #[test]
    fn only_what_begins_a_call_counts_while_closing() {
        for media in [json!({"type": "hello", "mode": "SILENT_LOCAL", "direction": "incoming"}), json!({"type": "hello"}), json!({"type": "ringing"})] {
            assert!(call_begins(&media), "{media}");
        }
        assert!(!call_begins(&json!({"type": "hello", "mode": "CONTROL_IDLE", "in_call": false})), "an idle phone connecting again");
        for other in ["pcm", "hangup", "call_state", "dtmf", "sms", ""] {
            assert!(!call_begins(&json!({ "type": other })), "{other}");
        }
        assert!(update_program::call_arrives());
    }
}

#[cfg(test)]
mod late_summary_notice_tests {
    use super::*;

    mod after_call;

    #[test]
    fn a_late_summary_keeps_the_judged_kind_and_the_callback_headline() {
        let number = "+15555550100";
        let disp = contacts::named_number(number, Some("Lee"));
        let (kind, title, scam) = local_summary_notice(&disp, true, true);
        assert_eq!(kind, "scam_summary");
        assert!(scam);
        assert_eq!(title, appointments::callback_headline(locale::notify_lang(), &disp));
        assert!(title.contains(number) && title.contains("Lee"), "{title}");

        let (kind, title, scam) = local_summary_notice(&disp, false, false);
        assert_eq!(kind, "call_summary");
        assert!(!scam);
        assert_eq!(title, disp);

        // The headline is the existing one in each core language, not a new string.
        for lang in locale::ALL {
            let expected = appointments::callback_headline(lang, &disp);
            let (kind, title, scam) = local_summary_notice_in(lang, &disp, true, true);
            assert_eq!((kind, scam), ("scam_summary", true), "{lang:?}");
            assert_eq!(title, expected, "{lang:?}");
            let (kind, plain, scam) = local_summary_notice_in(lang, &disp, false, false);
            assert_eq!((kind, scam), ("call_summary", false), "{lang:?}");
            assert_eq!(plain, disp, "{lang:?}");
        }
    }

    /// The AI told the caller it was cancelled and called nothing for it: the
    /// event is there, so the owner's summary does not say there is nothing to
    /// do. A call that does not look at the calendar: as the model wrote it.
    #[tokio::test]
    async fn the_to_do_of_a_summary_goes_by_the_calendar_not_by_the_words() {
        use crate::appointments::calendar_calls::{agree, on, settings, world, PHONE};
        const WRITTEN: &str = "對方：Alex\n事情：取消會議\nAI 回覆：確認取消\n要處理：不用";
        let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let seen = asked.clone();
        let app = axum::Router::new().fallback(move |body: String| {
            seen.lock().unwrap().push(body);
            async { axum::Json(json!({"choices": [{"message": {"content": WRITTEN}}]})) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        for calendar in [true, false] {
            let (state, root) = health_access_tests::make_test_app_state("todo-line");
            state.settings_store.apply_patch(&json!({"summary_api_base": url, "summary_model": "test-model"})).unwrap();
            let w = world("rw").await;
            let s = if calendar {
                w.call("direct").await
            } else {
                appointments::ApptSession::for_call(&settings("direct"), "0912000001").unwrap()
            };
            agree(&s, &on(2, 10)).await;
            let call = state.calls.start(PHONE, "0912000001", 16_000, "active").await.unwrap();
            let mut record = state.calls.finalize(call, "ended").await;
            record.tts_bytes = 1;
            let said = Arc::new(std::sync::Mutex::new("對方：不好意思，幫我取消\n接聽：好，已經幫您取消了\n".to_string()));
            ai_talk_tg_summary_now(&state, &record, said, Some(s.book.clone()), call_snap::for_this_call());
            let mut notes = None;
            for _ in 0..200 {
                notes = state.calls.load_notes(&record.id).await;
                if notes.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let summary = notes.expect("the notes are saved").summary;
            let input = asked.lock().unwrap().drain(..).next().unwrap();
            let last = summary.lines().last().unwrap();
            if calendar {
                assert!(last.starts_with("要處理：已排入預約：") && !summary.contains("不用"), "{summary}");
                assert!(input.contains("【預約結果】") && input.contains("已排入行事曆"), "{input}");
            } else {
                assert_eq!(summary, WRITTEN);
                assert!(!input.contains("【預約結果】"), "{input}");
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// The caller wants a booking from before the call off, and this call cannot
    /// do that: the owner's to-do says which booking it is.
    #[tokio::test]
    async fn an_earlier_booking_is_named_in_the_to_do() {
        use crate::appointments::calendar_calls::{on, settings, PHONE};
        const WRITTEN: &str = "對方：Alex\n事情：取消預約\nAI 回覆：說會轉達\n要處理：幫他取消";
        let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let seen = asked.clone();
        let app = axum::Router::new().fallback(move |body: String| {
            seen.lock().unwrap().push(body);
            async { axum::Json(json!({"choices": [{"message": {"content": WRITTEN}}]})) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        for calendar in [true, false] {
            let (state, root) = health_access_tests::make_test_app_state("prior-line");
            let patch = json!({"summary_api_base": url, "summary_model": "test-model", "country_code": "886", "appointment_mode": "confirm", "appointment_calendar": calendar});
            state.settings_store.apply_patch(&patch).unwrap();
            let call = state.calls.start(PHONE, "0912000001", 16_000, "active").await.unwrap();
            let earlier = state.calls.finalize(call, "ended").await;
            let booked = appointments::Appointment {
                start: on(2, 10),
                end: on(2, 11),
                title: "剪髮".into(),
                status: appointments::BOOKED.into(),
                tag: "earlier".into(),
                sim_country: Some("tw".into()),
                ..Default::default()
            };
            appointments::create_tasks(&state.task_store, &earlier, &booked).await;
            let s = appointments::ApptSession::for_call(&settings("direct"), "0912000001").unwrap();
            let call = state.calls.start(PHONE, "0912000001", 16_000, "active").await.unwrap();
            let mut record = state.calls.finalize(call, "ended").await;
            record.tts_bytes = 1;
            let said = Arc::new(std::sync::Mutex::new("對方：我要取消預約\n接聽：好，我會轉達\n".to_string()));
            ai_talk_tg_summary_now(&state, &record, said, Some(s.book.clone()), call_snap::for_this_call());
            let mut notes = None;
            for _ in 0..200 {
                notes = state.calls.load_notes(&record.id).await;
                if notes.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let summary = notes.expect("the notes are saved").summary;
            let input = asked.lock().unwrap().drain(..).next().unwrap();
            if calendar {
                let last = summary.lines().last().unwrap();
                assert!(last.starts_with("要處理：幫他取消（這個號碼原有的預約，沒有更動：") && last.contains("剪髮"), "{summary}");
                assert!(input.contains("【預約結果】") && input.contains("要寫出是哪一筆"), "{input}");
            } else {
                assert_eq!(summary, WRITTEN);
                assert!(!input.contains("【預約結果】"), "{input}");
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// A summary service that answers with each of `answers` in turn (`None`:
    /// its daily quota is used up), and what it was asked.
    async fn summary_service(answers: Vec<Option<String>>) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
        let asked: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
        let (seen, left) = (asked.clone(), Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(answers))));
        let app = axum::Router::new().fallback(move |body: String| {
            seen.lock().unwrap().push(serde_json::from_str(&body).unwrap());
            let answer = left.lock().unwrap().pop_front().flatten();
            async move {
                match answer {
                    Some(text) => (axum::http::StatusCode::OK, axum::Json(json!({"choices": [{"message": {"content": text}}]}))),
                    None => (
                        axum::http::StatusCode::TOO_MANY_REQUESTS,
                        axum::Json(json!({"error": {"code": 429, "details": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}})),
                    ),
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, asked)
    }

    /// This Bageo with the phone and the tasks of `w`.
    fn state_with(w: &crate::appointments::calendar_calls::World, url: &str) -> (AppState, std::path::PathBuf) {
        let (mut state, root) = health_access_tests::make_test_app_state("hang-up");
        state.control = Arc::new(w.reg.clone());
        state.task_store = w.store.clone();
        let patch = json!({
            "summary_api_base": url, "summary_model": "test-model", "calendar_suggest": false,
            "country_code": "886", "appointment_mode": "confirm", "appointment_calendar": true, "appointment_accept": "hold", "appointment_sms": false,
            "appointment_hours": [{"days": "1234567", "from": "09:00", "to": "15:00"}],
        });
        state.settings_store.apply_patch(&patch).unwrap();
        (state, root)
    }

    /// A call that ended after `said`, summed up: its notes.
    async fn summed_up(state: &AppState, s: &appointments::ApptSession, said: &str, events: &[&str]) -> (String, calls::CallNotes) {
        summed_up_judged(state, s, said, events, None).await
    }

    /// [`summed_up`] of a call with the sales / scam judgement `scam`.
    async fn summed_up_judged(state: &AppState, s: &appointments::ApptSession, said: &str, events: &[&str], scam: Option<calls::ScamJudgement>) -> (String, calls::CallNotes) {
        let call = state.calls.start(crate::appointments::calendar_calls::PHONE, "0912000001", 16_000, "active").await.unwrap();
        let mut record = state.calls.finalize(call, "ended").await;
        record.tts_bytes = 1;
        record.scam = scam;
        record.events.extend(events.iter().map(|e| e.to_string()));
        let said = Arc::new(std::sync::Mutex::new(said.to_string()));
        ai_talk_tg_summary_now(state, &record, said, Some(s.book.clone()), call_snap::for_this_call());
        for _ in 0..200 {
            if let Some(notes) = state.calls.load_notes(&record.id).await {
                // The tasks are made right after the notes are saved: until all is seen to.
                for _ in 0..200 {
                    if !state.calls.wrapping_up() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                return (record.id, notes);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("no notes");
    }

    fn check_line(wants: &str, start: &str) -> String {
        let day = chrono::NaiveDateTime::parse_from_str(start, "%Y-%m-%dT%H:%M").map(|t| t.format("%A").to_string()).unwrap_or_default();
        format!("BOOKING_CHECK {}", json!({"wants": wants, "start": start, "weekday": day}))
    }

    const ONESHOT: &str = "接聽：喂，你好\n對方：我是 Alex，後天早上十點想找王先生開會，就這樣，掰掰\n";
    const WRITTEN: &str = "對方：Alex\n事情：後天早上十點想開會\nAI 回覆：只接起來，還沒回答對方就掛斷\n要處理：不用";

    /// A call taken with shop mode on is not checked for sales / scam after it
    /// either: what it agreed to stands and the summary carries no such label.
    #[tokio::test]
    async fn shop_no_scam_after_the_call_keeps_the_booking_and_no_label() {
        use crate::appointments::calendar_calls::{agree_with, on, settings, world};
        const LABELLED: &str = "對方：Alex\n事情：推銷電話：後天早上十點想介紹投資方案\nAI 回覆：好\n要處理：不用";
        for events in [&["scam_defence_off"][..], &[]] {
            let shop = !events.is_empty();
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(LABELLED.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            let s = w.call_with(&settings("hold"), "0912000001").await;
            agree_with(&s, &on(2, 10), json!({})).await;
            let (_, notes) = summed_up(&state, &s, ONESHOT, events).await;
            assert_eq!(notes.appointment.is_some(), shop, "{}", notes.summary);
            assert_eq!(notes.summary.contains("推銷電話"), !shop, "{}", notes.summary);
            let sent = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            assert_eq!(sent.contains("not checked for sales or scams"), shop, "{sent}");
            assert!(!notes.end_hint.contains("sales or scams"), "{}", notes.end_hint);
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Judged sales / scam, stalled to the end or let go without being cleared:
    /// whether the time was only looked up, kept for the owner or written into
    /// the calendar, nothing of it is left.
    #[tokio::test]
    async fn a_judged_scam_call_leaves_no_time_in_any_booking_mode() {
        use crate::appointments::calendar_calls::{agree_with, on, told_free_and_answered, world};
        let let_go = calls::ScamJudgement { kind: "scam".into(), source: "hard_words".into(), released: true, not_cleared: true, ..Default::default() };
        for (mode, agreed) in [("hold", false), ("hold", true), ("direct", true)] {
            for (events, scam) in [(vec!["persona_stall_spam"], None), (vec!["persona_stall_spam", "persona_stall_released"], Some(let_go.clone()))] {
                let case = format!("{mode} agreed={agreed} {events:?}");
                let w = world("rw").await;
                let answer = format!("{WRITTEN}\n{}", check_line("yes", &on(2, 10)));
                let (url, asked) = summary_service(vec![Some(answer.clone()), Some(answer)]).await;
                let (state, root) = state_with(&w, &url);
                state.settings_store.apply_patch(&json!({ "calendar_suggest": true })).unwrap();
                let s = w.call(mode).await;
                if agreed {
                    agree_with(&s, &on(2, 10), json!({})).await;
                } else {
                    told_free_and_answered(&s, &on(2, 10)).await;
                }
                assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(mode == "direct"), "{case}");
                let (_, notes) = summed_up_judged(&state, &s, ONESHOT, &events, scam).await;
                assert!(notes.appointment.is_none() && notes.calendar.is_none(), "{case}: {notes:?}");
                assert!(w.store.list(0).await.is_empty(), "{case}");
                assert!(w.kept().is_empty(), "{case}");
                assert!(w.cal.lock().unwrap().events.is_empty(), "{case}");
                assert_eq!(asked.lock().unwrap().len(), 1, "{case}: no calendar suggestion is asked for");
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    /// The program stops in the middle of a booking: at the next start the time
    /// the caller had said yes to is the owner's to see, and the one still
    /// waiting for their yes is not.
    #[tokio::test]
    async fn a_booking_cut_off_by_a_stop_keeps_only_what_was_agreed() {
        use crate::appointments::calendar_calls::{agree_with, on, propose, world, PHONE};
        for mode in ["hold", "direct"] {
            let w = world("rw").await;
            let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
            let (mut state, root) = state_with(&w, &url);
            state.calls = CallStore::new(root.join("calls"), true, false);
            let s = w.call(mode).await;
            agree_with(&s, &on(2, 10), json!({})).await;
            assert_eq!(propose(&s, &on(3, 11), json!({})).await["ask_first"], true);
            let slot: ActiveCallSlot = Default::default();
            assert_eq!(ensure_active_call(&state, &slot, PHONE, "0912000001", 16_000, "active").await, EnsureCall::Started);
            slot.lock().await.as_mut().unwrap().set_appointments(s.book.clone());
            live_text::started(PHONE, &Arc::new(std::sync::Mutex::new(ONESHOT.to_string())));
            keep_calls_for_restart(&state).await;
            state.calls = CallStore::new(root.join("calls"), true, false);
            recover_interrupted_calls(&state);
            for _ in 0..200 {
                if !w.store.list(0).await.is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let times: Vec<_> = w.store.list(0).await.into_iter().filter_map(|t| t.appointment).map(|a| (a.start, a.more.len(), a.time_unconfirmed)).collect();
            assert_eq!(times, [(on(2, 10), 0, false)], "{mode}");
            assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(mode == "direct"), "{mode}");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Everything in one breath and gone (oneshot): the calendar is looked at
    /// after the call, the time kept, and the program's line never shows.
    #[tokio::test]
    async fn a_time_said_in_one_breath_is_kept_after_the_call() {
        use crate::appointments::calendar_calls::{on, world};
        for taken in [false, true] {
            let w = world("rw").await;
            if taken {
                w.cal.lock().unwrap().busy.push((on(2, 9), on(2, 12)));
            }
            let (url, asked) = summary_service(vec![Some(format!("{WRITTEN}\n{}", check_line("yes", &on(2, 10))))]).await;
            let (state, root) = state_with(&w, &url);
            let s = w.call("hold").await;
            let (_, notes) = summed_up(&state, &s, ONESHOT, &[]).await;
            let last = notes.summary.lines().last().unwrap().to_string();
            assert!(last.starts_with("要處理：預約待你確認：") && last.contains("對方沒講完就掛斷"), "{}", notes.summary);
            assert_eq!(last.contains("沒有保留：這個時段已經有安排"), taken, "{last}");
            assert!(!notes.summary.contains("BOOKING_CHECK"), "{}", notes.summary);
            let tasks = w.store.list(0).await;
            assert_eq!(tasks.len(), 1);
            let a = tasks[0].appointment.as_ref().unwrap();
            assert_eq!((a.start.clone(), a.hold_until.is_empty(), a.hung_up, a.time_unconfirmed), (on(2, 10), taken, true, true));
            assert!(w.cal.lock().unwrap().events.is_empty(), "never written into the calendar");
            let asked = asked.lock().unwrap()[0]["messages"].clone();
            let (system, user) = (asked[0]["content"].as_str().unwrap(), asked[1]["content"].as_str().unwrap());
            assert!(system.contains("[Appointment check]") && system.contains(&chrono::Local::now().format("%Y-%m-%d").to_string()), "{system}");
            assert!(user.contains("No time was looked up"), "{user}");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// The same words from someone selling, or on a call that was stalled:
    /// nothing is kept, whatever the model wrote of a time.
    #[tokio::test]
    async fn no_time_is_kept_for_a_sales_call() {
        use crate::appointments::calendar_calls::{on, world};
        const PITCH: &str = "對方：業務\n事情：推銷電話：客戶管理軟體\nAI 回覆：還沒回答\n要處理：不用";
        for (events, checked) in [(vec![], false), (vec![], true), (vec!["persona_stall_spam"], true)] {
            let w = world("rw").await;
            let (url, _) = summary_service(vec![Some(format!("{PITCH}\n{}", check_line("yes", &on(2, 10))))]).await;
            let (state, root) = state_with(&w, &url);
            let s = w.call("hold").await;
            if checked {
                crate::appointments::calendar_calls::told_free_and_answered(&s, &on(2, 10)).await;
            }
            let (_, notes) = summed_up(&state, &s, ONESHOT, &events).await;
            assert!(w.store.list(0).await.is_empty() && notes.appointment.is_none(), "{events:?} {checked}: {notes:?}");
            assert!(w.kept().is_empty(), "{events:?} {checked}");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// The quota is out at the end of the call. What was kept at the hang-up is
    /// a task at once; the summary written later goes the same way, and again
    /// if it is run twice, without a second task.
    #[tokio::test]
    async fn a_late_summary_settles_the_time_once() {
        use crate::appointments::calendar_calls::{on, told_free_and_answered, world};
        use crate::summary_retry::Redo as _;
        // (kept at the hang-up, wants, their time, what stands after it)
        for (kept, wants, hour, stands) in [
            (false, "yes", 10, Some(10)),
            (true, "yes", 10, Some(10)),
            (true, "yes", 13, Some(13)),
            (true, "no", 0, None),
            (true, "unclear", 0, Some(10)),
            // The model left the line out; a pitch all the same.
            (true, "", 0, Some(10)),
            (true, "sales", 0, None),
            // Shop mode: not checked for sales.
            (true, "shop sales", 0, Some(10)),
        ] {
            let w = world("rw").await;
            let start = if wants == "yes" { on(2, hour) } else { String::new() };
            let late = match wants {
                "" => WRITTEN.to_string(),
                "sales" | "shop sales" => WRITTEN.replace("事情：", "事情：推銷電話："),
                _ => format!("{WRITTEN}\n{}", check_line(wants, &start)),
            };
            let (url, asked) = summary_service(vec![None, Some(late)]).await;
            let (state, root) = state_with(&w, &url);
            let s = w.call("hold").await;
            if kept {
                told_free_and_answered(&s, &on(2, 10)).await;
            }
            let events: &[&str] = if wants == "shop sales" { &[SCAM_DEFENCE_OFF] } else { &[] };
            let (call_id, notes) = summed_up(&state, &s, ONESHOT, events).await;
            drop(s);
            assert_eq!((w.store.list(0).await.len(), w.kept().len()), (usize::from(kept), usize::from(kept)), "{wants} {hour}");
            let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            let p = summary_retry::Pending {
                call_id: call_id.clone(), caller: "0912000001".into(), serial: crate::appointments::calendar_calls::PHONE.into(), input, trusted: false,
                stand_in: notes.summary.clone(), notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
                call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
            };
            let redo = SummaryRedo { state: state.clone() };
            let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
            for _ in 0..2 {
                redo.finish(&p, &text).await;
                let live: Vec<String> = w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status == "pending").map(|a| a.start).collect();
                let want: Vec<String> = stands.iter().map(|h| on(2, *h)).collect();
                assert_eq!((live, w.kept()), (want.clone(), want), "{kept} {wants} {hour}");
            }
            let summary = state.calls.load_notes(&call_id).await.unwrap().summary;
            assert!(!summary.contains("BOOKING_CHECK") && summary.contains("對方：Alex"), "{summary}");
            assert_eq!(summary.contains("要處理：預約待你確認"), stands.is_some(), "{summary}");
            assert!(w.cal.lock().unwrap().texts.is_empty(), "the caller is told nothing");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// [`check_line`] for a new time of the appointment at `moves`.
    fn move_line(start: &str, moves: &str) -> String {
        check_line("yes", start).replace('}', &format!(",{}}}", json!({ "moves": moves }).to_string().trim_matches(['{', '}'])))
    }

    /// The one "to do" line of a summary.
    fn to_do(summary: &str) -> String {
        let lines: Vec<&str> = summary.lines().filter(|l| l.starts_with("要處理：")).collect();
        assert_eq!(lines.len(), 1, "{summary}");
        lines[0].to_string()
    }

    /// A caller who has an appointment already and hangs up half way: what the
    /// owner reads names each of them once, now and when the summary comes late,
    /// however often that is run.
    #[tokio::test]
    async fn an_earlier_booking_and_a_time_left_open_are_one_to_do() {
        use crate::appointments::calendar_calls::{check, on, told_free_and_answered, world, PHONE};
        use crate::summary_retry::Redo as _;
        const MOVE: &str = "接聽：喂，你好\n對方：我後天早上十點的預約要改到下午一點\n接聽：後天下午一點，對嗎？\n對方：好，掰掰\n";
        const CANCEL: &str = "接聽：喂，你好\n對方：後天早上十點的預約幫我取消，掰掰\n";
        let written = |matter: &str| format!("對方：Alex\n事情：{matter}\nAI 回覆：只問了時間，還沒回答完\n要處理：{matter}");
        let (old, new) = (on(2, 10), on(2, 13));
        for late in [false, true] {
            for (name, said, line) in [
                ("move", MOVE, move_line(&new, &old)),
                ("move, not said to be one", MOVE, check_line("yes", &new)),
                ("cancel, read as wanted", CANCEL, check_line("yes", &old)),
                ("cancel", CANCEL, check_line("unclear", "")),
            ] {
                let w = world("rw").await;
                let had = w.had("direct", &old, "Alex").await;
                let answer = format!("{}\n{line}", written(name));
                let (url, asked) = summary_service(if late { vec![None, Some(answer)] } else { vec![Some(answer)] }).await;
                let (state, root) = state_with(&w, &url);
                let s = w.call("hold").await;
                let moving = said == MOVE;
                if moving {
                    told_free_and_answered(&s, &new).await;
                } else {
                    check(&s, json!({ "start": on(3, 12) })).await;
                }
                let (call_id, notes) = summed_up(&state, &s, said, &[]).await;
                drop(s);
                let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
                assert!(input.contains("這通沒有取消也沒有改") && input.contains("[Appointment check]"), "{input}");
                assert_eq!(input.contains("通話中查過，當時有空"), !moving, "{input}");
                let mut summary = notes.summary;
                if late {
                    let p = summary_retry::Pending {
                        call_id: call_id.clone(), caller: "0912000001".into(), serial: PHONE.into(), input, trusted: false,
                        stand_in: summary.clone(), notify: true, callback: false, scam: false, sim_country: None,
                        call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
                    };
                    let redo = SummaryRedo { state: state.clone() };
                    let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                    redo.finish(&p, &text).await;
                    let once = state.calls.load_notes(&call_id).await.unwrap().summary;
                    redo.finish(&p, &text).await;
                    summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                    assert_eq!(once.matches("預約待你確認").count(), summary.matches("預約待你確認").count(), "{once}\n{summary}");
                }
                // The one they had is as it was, and at most its new time waits.
                let tasks = w.store.list(0).await;
                let of_call: Vec<_> = tasks.iter().filter(|t| t.call_id == call_id).filter_map(|t| t.appointment.clone()).collect();
                let kept = tasks.iter().find(|t| t.id == had.id).unwrap().appointment.clone().unwrap();
                assert_eq!((kept.status.as_str(), kept.start.as_str(), w.cal.lock().unwrap().events.len()), ("booked", old.as_str(), 1), "{name} {late}");
                assert_eq!(of_call.len(), usize::from(moving), "{name} {late}: {of_call:?}");
                let todo = to_do(&summary);
                if moving {
                    let a = &of_call[0];
                    assert_eq!((&a.start, &a.change_from, &a.replaces, a.hung_up), (&new, &old, &kept.tag, true), "{name} {late}");
                    assert_eq!((todo.matches("預約待你確認").count(), todo.matches("對方想改時間，原本約在").count()), (1, 1), "{todo}");
                    assert!(!todo.contains("沒有更動"), "{todo}");
                } else {
                    assert_eq!((todo.matches("這個號碼原有的預約，沒有更動").count(), todo.contains("預約待你確認")), (1, false), "{todo}");
                }
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    /// The summary was told of a time that is let go, or put at another time,
    /// by what the same summary says: the owner does not read that it is kept,
    /// at the end of the call or when the summary comes late, and one request is
    /// all it takes.
    #[tokio::test]
    async fn what_is_let_go_after_the_summary_is_not_said_to_be_kept() {
        use crate::appointments::calendar_calls::{on, told_free_and_answered, world, PHONE};
        use crate::summary_retry::Redo as _;
        const SAID: &str = "接聽：喂，你好\n對方：後天下午一點有空嗎\n接聽：有空\n對方：不用了，掰\n";
        const TOLD: &str = "對方：Alex\n事情：問後天下午一點，已替對方保留 13:00\nAI 回覆：說有空\n要處理：確認 13:00 的預約";
        let new = on(2, 13);
        for late in [false, true] {
            for (wants, start, had) in [("no", String::new(), false), ("yes", on(3, 11), false), ("yes", on(2, 10), true)] {
                let w = world("rw").await;
                if had {
                    w.had("direct", &on(2, 10), "Alex").await;
                }
                let answer = format!("{TOLD}\n{}", check_line(wants, &start));
                let (url, asked) = summary_service(if late { vec![None, Some(answer)] } else { vec![Some(answer)] }).await;
                let (state, root) = state_with(&w, &url);
                let s = w.call("hold").await;
                told_free_and_answered(&s, &new).await;
                let (call_id, notes) = summed_up(&state, &s, SAID, &[]).await;
                drop(s);
                let mut summary = notes.summary;
                if late {
                    let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
                    let p = summary_retry::Pending {
                        call_id: call_id.clone(), caller: "0912000001".into(), serial: PHONE.into(), input, trusted: false,
                        stand_in: summary.clone(), notify: true, callback: false, scam: false, sim_country: None,
                        call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
                    };
                    let redo = SummaryRedo { state: state.clone() };
                    let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                    for _ in 0..2 {
                        redo.finish(&p, &text).await;
                        summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                    }
                }
                let name = format!("late={late} {wants} {start}");
                assert!(!w.kept().contains(&new), "{name}");
                let todo = to_do(&summary);
                assert!(todo.contains("先前記下的") && todo.contains("已經拿掉，沒有保留") && !todo.contains("確認 13:00"), "{name}: {summary}");
                assert_eq!(todo.contains("預約待你確認"), wants == "yes" && !had, "{name}: {todo}");
                assert_eq!(todo.contains("原有的預約，沒有更動"), had, "{name}: {todo}");
                let asked = asked.lock().unwrap();
                assert_eq!(asked.len(), if late { 2 } else { 1 }, "{name}");
                let system = asked[0]["messages"][0]["content"].as_str().unwrap();
                assert!(system.contains("how it stood when the caller hung up"), "{system}");
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    /// Cancelled on the call, then judged sales / scam before it ended: the change
    /// stands, and nobody is texted about it afterwards.
    #[tokio::test]
    async fn a_cancel_that_succeeded_before_a_sales_judgement_is_not_texted() {
        use crate::appointments::calendar_calls::{on, world, PHONE};
        use crate::appointments::{ToolCall, MANAGE};
        let at = on(2, 10);
        let w = world("rw").await;
        w.reg.set_supports_sms(PHONE, true).await;
        let had = w.had("direct", &at, "Alex").await;
        let s = w.call_again("direct").await;
        let day = &at[..10];
        let hour = &at[11..];
        let first = s
            .run_tool(&ToolCall {
                id: "c1".into(),
                name: MANAGE.into(),
                args: json!({ "action": "cancel", "date": day, "time": hour }),
                seq: 1,
                after: 0,
            })
            .await;
        assert_eq!(first["status"], "confirm_first", "{first}");
        // The AI asks, they say yes: the same turn the existing cancel tests use.
        let talk = appointments::Talk { ai: 2, ai_at_caller: 2, caller: 1, lang: None };
        s.book.note_talk(talk);
        s.book.heard("好", &talk);
        let done = s
            .run_tool(&ToolCall {
                id: "c2".into(),
                name: MANAGE.into(),
                args: json!({ "action": "cancel", "date": day, "time": hour, "confirmed_by_caller": true }),
                seq: 2,
                after: 0,
            })
            .await;
        assert_eq!(done["status"], "cancelled", "{done}");
        let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
        let (state, root) = state_with(&w, &url);
        state.settings_store.apply_patch(&json!({ "appointment_sms": true, "appointment_accept": "direct" })).unwrap();
        let judged = calls::ScamJudgement { kind: "sales".into(), source: "review".into(), ..Default::default() };
        let (_, notes) = summed_up_judged(&state, &s, ONESHOT, &[], Some(judged)).await;
        let texts = w.cal.lock().unwrap().texts.clone();
        assert!(texts.is_empty(), "a sales call texted the caller anyway: {texts:?}");
        let kept = state.task_store.get(&had.id).await.unwrap().appointment.unwrap();
        assert_eq!(kept.cancelled.as_str(), "caller");
        assert_ne!(kept.sms.as_str(), "sent", "{kept:?}");
        let rt = state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
        let booking = owner.booking(&had.id).await;
        assert_eq!(booking["notice"]["way"], "none", "the owner cannot see that nobody was told: {booking}");
        assert!(notes.summary.contains("取消") || booking["state"] == "cancelled", "{}", notes.summary);
        let _ = std::fs::remove_dir_all(root);
    }

    /// The caller could not say which appointment they rang about: the "to do"
    /// says so and names the ones there are, now and when the summary comes late.
    #[tokio::test]
    async fn a_caller_who_cannot_say_which_is_in_the_to_do() {
        use crate::appointments::calendar_calls::{asked_without_the_day, on, world, PHONE};
        use crate::summary_retry::Redo as _;
        const SAID: &str = "接聽：喂，你好\n對方：我是 Alex，想取消預約，忘了是哪一天\n接聽：好，我會轉達\n";
        const TOLD: &str = "對方：Alex\n事情：想取消預約，不記得日期\nAI 回覆：說會轉達\n要處理：聯絡 Alex";
        let clear = |todo: &str| todo.matches("對方想查或更動預約，但沒說清楚是哪一筆").count() == 1 && todo.matches("原有的預約，沒有更動").count() == 1;
        for late in [false, true] {
            let w = world("rw").await;
            w.had("direct", &on(2, 10), "Alex").await;
            w.had("direct", &on(4, 10), "Alex").await;
            let (url, asked) = summary_service(if late { vec![None, Some(TOLD.into())] } else { vec![Some(TOLD.into())] }).await;
            let (state, root) = state_with(&w, &url);
            let s = w.call_again("direct").await;
            asked_without_the_day(&s).await;
            let (call_id, notes) = summed_up(&state, &s, SAID, &[]).await;
            drop(s);
            let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            assert!(input.contains("沒說清楚是哪一筆"), "{input}");
            assert!(clear(&to_do(&notes.summary)), "{}", notes.summary);
            if late {
                let p = summary_retry::Pending {
                    call_id: call_id.clone(), caller: "0912000001".into(), serial: PHONE.into(), input, trusted: false,
                    stand_in: notes.summary, notify: true, callback: false, scam: false, sim_country: None,
                    call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
                };
                let redo = SummaryRedo { state: state.clone() };
                let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                redo.finish(&p, &text).await;
                let summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                assert!(clear(&to_do(&summary)) && summary.contains("聯絡 Alex"), "{summary}");
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// "Shall I cancel it?" "Yes, bye": cancelled when the summary says so as well,
    /// now or when it comes late, once however often that is run. What the owner
    /// did with it since stays.
    #[tokio::test]
    async fn a_yes_to_cancelling_and_bye_is_done_after_the_call() {
        use crate::appointments::calendar_calls::{asked_to_cancel_and_answered, on, world, PHONE};
        use crate::summary_retry::Redo as _;
        const SAID: &str = "接聽：喂，你好\n對方：我要取消預約\n接聽：後天早上十點的，要取消嗎？\n對方：對，取消，掰掰\n";
        const TOLD: &str = "對方：Alex\n事情：取消後天早上十點的預約\nAI 回覆：問了要不要取消\n要處理：幫他取消";
        let old = on(2, 10);
        for late in [false, true] {
            for (sure, owner_first) in [(true, false), (false, false), (true, true)] {
                if owner_first && !late {
                    continue;
                }
                let name = format!("late={late} sure={sure} owner_first={owner_first}");
                let w = world("rw").await;
                let had = w.had("direct", &old, "Alex").await;
                let line = check_line("unclear", "").replace('}', &format!(",{}}}", json!({ "cancels": if sure { old.as_str() } else { "" } }).to_string().trim_matches(['{', '}'])));
                let answer = format!("{TOLD}\n{line}");
                let (url, asked) = summary_service(if late { vec![None, Some(answer)] } else { vec![Some(answer)] }).await;
                let (state, root) = state_with(&w, &url);
                let s = w.call_again("direct").await;
                asked_to_cancel_and_answered(&s, &old).await;
                let (call_id, notes) = summed_up(&state, &s, SAID, &[]).await;
                drop(s);
                let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
                assert!(input.contains(&format!("Asked on the call whether to cancel, and the caller answered: {old}")), "{input}");
                let mut summary = notes.summary;
                let events = || w.cal.lock().unwrap().events.len();
                let rt = state.settings_store.snapshot();
                let owner = appointments::Owner { rt: &rt, console: "", store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
                if late {
                    assert!(events() == 1 && to_do(&summary).contains("對方要求取消，但沒有執行"), "{name}: {summary}");
                    if owner_first {
                        assert!(owner.cancel(&had.id, "owner", Some(appointments::Reply::None)).await.unwrap().is_ok());
                        assert!(owner.restore(&had.id, Some(appointments::Reply::None), false).await.unwrap().is_ok());
                    }
                    let p = summary_retry::Pending {
                        call_id: call_id.clone(), caller: "0912000001".into(), serial: PHONE.into(), input, trusted: false,
                        stand_in: summary.clone(), notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
                        call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
                    };
                    let redo = SummaryRedo { state: state.clone() };
                    let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                    for _ in 0..2 {
                        redo.finish(&p, &text).await;
                        summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                    }
                    if sure && !owner_first {
                        assert!(to_do(&summary).contains("對方取消了預約"), "{name}: {summary}");
                        // Brought back by the owner, it stays.
                        assert!(owner.restore(&had.id, Some(appointments::Reply::None), false).await.unwrap().is_ok());
                        redo.finish(&p, &text).await;
                        assert_eq!(events(), 1, "{name}");
                    }
                    assert_eq!(w.cal.lock().unwrap().asked("cancel"), usize::from(sure), "{name}");
                } else {
                    assert_eq!(events(), usize::from(!sure), "{name}");
                    let todo = to_do(&summary);
                    assert_eq!((todo.contains("對方取消了預約"), todo.contains("沒有執行")), (sure, !sure), "{name}: {todo}");
                }
                assert_eq!(state.task_store.list(0).await.len(), 1, "{name}");
                assert!(!summary.contains("BOOKING_CHECK"), "{summary}");
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }

    /// The calendar off, or no appointments at all: a caller who has one and
    /// speaks of changing it makes no difference to what the model is sent.
    #[tokio::test]
    async fn without_the_calendar_an_earlier_booking_changes_no_word() {
        use crate::appointments::calendar_calls::{on, settings, world, PHONE};
        const SAID: &str = "接聽：喂，你好\n對方：我後天十點的預約要改到下午一點，掰掰";
        for with_book in [true, false] {
            let w = world("rw").await;
            w.had("direct", &on(2, 10), "Alex").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            state.settings_store.apply_patch(&json!({ "appointment_calendar": false })).unwrap();
            let mut off = settings("hold");
            off.appointment_calendar = false;
            let s = appointments::ApptSession::for_call(&off, "0912000001").unwrap();
            let call = state.calls.start(PHONE, "0912000001", 16_000, "active").await.unwrap();
            let mut record = state.calls.finalize(call, "ended").await;
            record.tts_bytes = 1;
            let said = Arc::new(std::sync::Mutex::new(SAID.to_string()));
            ai_talk_tg_summary_now(&state, &record, said, with_book.then(|| s.book.clone()), call_snap::for_this_call());
            let mut notes = None;
            for _ in 0..200 {
                notes = state.calls.load_notes(&record.id).await;
                if notes.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            assert_eq!(notes.expect("the notes are saved").summary, WRITTEN);
            let sent = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            let hint = trusted_end_hint(&record.events, None, false);
            assert_eq!(sent, summary::build_summary_input("0912000001", record.duration_ms, &hint, SAID, "", "").trim());
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Setting `gemini_caller_number`: on, the summary service reads the number the call
    /// came from; off, no digit of it, also when the switch went off only before a later try.
    #[tokio::test]
    async fn the_summary_service_reads_the_number_only_while_the_owner_lets_it() {
        use crate::appointments::calendar_calls::{world, PHONE};
        use summary_retry::Redo as _;
        const SAID: &str = "接聽：喂，你好\n對方：我是黑貓，包裹明天到，掰掰";
        for on in [true, false] {
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string()), Some(WRITTEN.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            state.settings_store.apply_patch(&json!({ "gemini_caller_number": on, "calendar_suggest": false })).unwrap();
            let call = state.calls.start(PHONE, "0912000001", 16_000, "active").await.unwrap();
            let mut record = state.calls.finalize(call, "ended").await;
            record.tts_bytes = 1;
            ai_talk_tg_summary_now(&state, &record, Arc::new(std::sync::Mutex::new(SAID.to_string())), None, call_snap::for_this_call());
            for _ in 0..200 {
                if state.calls.load_notes(&record.id).await.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let sent = |n: usize| asked.lock().unwrap()[n]["messages"].to_string();
            assert_eq!(said_number::gives_away(&sent(0), "0912000001"), on, "{}", sent(0));
            assert!(sent(0).contains("包裹明天到"), "{}", sent(0));
            state.settings_store.apply_patch(&json!({ "gemini_caller_number": false })).unwrap();
            let p = summary_retry::Pending {
                call_id: record.id.clone(), caller: "0912000001".into(), serial: PHONE.into(),
                input: summary::build_summary_input("0912000001", record.duration_ms, "", SAID, "", ""), trusted: false,
                stand_in: String::new(), notify: false, callback: false, scam: false, sim_country: None,
                call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
            };
            let redo = SummaryRedo { state: state.clone() };
            assert!(matches!(redo.summarize(&p).await, summary_retry::Attempt::Done(_)));
            assert!(!said_number::gives_away(&sent(1), "0912000001") && sent(1).contains("包裹明天到"), "{}", sent(1));
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// The other number a caller left goes to the summary and to the owner's
    /// page, and never becomes the one the task is answered on.
    #[tokio::test]
    async fn what_the_caller_left_reaches_the_summary_and_no_call_back() {
        use crate::appointments::calendar_calls::{agree_with, on, settings, world};
        for ticked in [true, false] {
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            let mut rt = settings("hold");
            if ticked {
                rt.appointment_ask = vec!["phone".into(), "people".into()];
            }
            let s = w.call_with(&rt, "0912000001").await;
            agree_with(&s, &on(2, 10), json!({ "details": { "phone": "0933000222", "people": "4" } })).await;
            summed_up(&state, &s, "接聽：請問大概幾位？\n對方：四位，請打另一支 0933000222\n", &[]).await;
            let sent = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            assert_eq!(sent.contains("【對方留的資料】"), ticked, "{sent}");
            let task = w.store.list(0).await.remove(0);
            assert_eq!(task.appointment.as_ref().unwrap().details.len(), if ticked { 2 } else { 0 });
            assert_eq!(task.reply_contact.as_deref(), Some(if ticked { "+886912000001" } else { "0933000222" }));
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Without the calendar the model is sent what it always was.
    #[tokio::test]
    async fn without_the_calendar_the_summary_is_asked_nothing_more() {
        use crate::appointments::calendar_calls::{settings, world};
        let w = world("rw").await;
        let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
        let (state, root) = state_with(&w, &url);
        let mut off = settings("hold");
        off.appointment_calendar = false;
        let s = appointments::ApptSession::for_call(&off, "0912000001").unwrap();
        let (_, notes) = summed_up(&state, &s, ONESHOT, &[]).await;
        assert_eq!(notes.summary, WRITTEN);
        let asked = asked.lock().unwrap()[0].clone();
        let active = locale::active();
        assert_eq!(asked["messages"][0]["content"], summary::summary_system_prompt(active.notify_lang, &active.owner, &active.owner_aliases));
        let user = asked["messages"][1]["content"].as_str().unwrap();
        assert!(!user.contains("[Appointment check]") && !user.contains("【預約結果】"), "{user}");
        assert_eq!(asked["max_tokens"], 400);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_notice_sim_is_this_calls_sim_else_the_phones_last() {
        assert_eq!(notice_sim_from(Some("us".into()), Some("tw".into())).as_deref(), Some("us"));
        assert_eq!(notice_sim_from(None, Some("tw".into())).as_deref(), Some("tw"));
        assert_eq!(notice_sim_from(None, None), None);
        // An empty record field is what the call said; it is not replaced.
        assert_eq!(notice_sim_from(Some(String::new()), Some("tw".into())).as_deref(), Some(""));
    }
}

/// A summary written later, with the "to do" of a call that looked at the
/// calendar as its appointments stand by then ([`appointments::todo_line`]), and
/// the ones its caller had before it (`prior`: [`SummaryRedo::prior_note`]).
/// `gone`: [`appointments::Owner::taken_off_since`].
fn retried_summary(p: &summary_retry::Pending, text: &str, appt: Option<&appointments::Appointment>, prior: Option<&str>, gone: Option<&str>, by_model: bool) -> String {
    let lang = locale::notify_lang();
    let on_calendar = summary::has_booking_results(&p.input) || summary::booking_check(&p.input).is_some();
    let todo: Vec<String> = appointments::todo_line(appt, &[]).into_iter().chain(gone.map(str::to_string)).collect();
    let text = if on_calendar && !todo.is_empty() {
        summary::with_todo(lang, text, &todo.join(" / "), by_model)
    } else {
        text.to_string()
    };
    match prior {
        Some(note) => summary::note_in_todo(lang, &text, note),
        None => text,
    }
}

/// What the caller of a call without an appointment wanted, as its late summary
/// (`text`) says: done on the call's tasks as at the end of a call
/// ([`appointments::Owner::settle_wish`]). A summary that calls it sales / scam
/// lets go of what was kept when they hung up.
async fn settle_late_wish(state: &AppState, p: &summary_retry::Pending, text: &str, wish: &summary::BookingWish) -> Option<tasks::TaskRecord> {
    let check = summary::booking_check(&p.input).filter(|_| !p.scam && !p.callback)?;
    let call = state.calls.get(&p.call_id).await?;
    let dialogue = summary::stored_labels(&p.input);
    let defended = !call.events.iter().any(|e| e == SCAM_DEFENCE_OFF);
    let sales = defended && !p.trusted && summary::summary_says_sales(locale::notify_lang(), text) && !gemini_live::dialogue_own_matter(&dialogue);
    let no = summary::BookingWish { wants: "no".into(), ..Default::default() };
    let rt = state.settings_store.snapshot();
    let console = settings_store::effective_console_url(&rt.effective(&state.settings));
    let owner = appointments::Owner { rt: &rt, console: &console, store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
    let link = calendar_link(state, appointments::calendar_of(&state.task_store, &state.control, &call.serial).await);
    let none = summary::BookingCheck { gone: Vec::new(), ..check.clone() };
    let (wish, check) = if sales { (&no, &none) } else { (wish, &check) };
    let task = owner.settle_wish(&state.http, &link, &call, &dialogue, wish, check).await?;
    if let Some(sub) = call.sim_sub_id {
        state.control.remember_task_sim(&task.id, &call.serial, sub).await;
    }
    let left = |c: &str| task.appointment.as_ref().is_some_and(|a| appointments::is_left_number(a, c));
    let Some(contact) = call.reply_contact.filter(|c| !c.trim().is_empty() && !left(c)) else {
        return Some(task);
    };
    match state.task_store.patch(&task.id, TaskPatch { reply_contact: Some(Some(contact)), ..Default::default() }).await {
        Ok(t) => Some(t),
        Err(e) => {
            warn!("task reply contact patch failed id={}: {e:#}", task.id);
            Some(task)
        }
    }
}

/// What [`summary_retry`] does with a call: summarize it again, put the
/// summary in its notes and send it.
struct SummaryRedo {
    state: AppState,
}

impl SummaryRedo {
    /// [`appointments::prior_note`] of a call whose summary has booking results.
    async fn prior_note(&self, p: &summary_retry::Pending) -> Option<String> {
        if !summary::has_booking_results(&p.input) {
            return None;
        }
        let rt = self.state.settings_store.snapshot();
        let note = appointments::prior_note(&rt, &self.state.task_store, &p.caller, &p.serial, p.contact_region(), &p.call_id).await?;
        // What the end of the call knew of it is on its stand-in.
        Some(if p.stand_in.contains(&appointments::unnamed_line()) { appointments::unnamed_note(&note) } else { note })
    }

    /// The late summary (`text`) calls it a sales / scam call, by the rules the end of
    /// a call goes by: what the call had set is called off
    /// ([`appointments::Owner::call_off_sales`]). The lines for the owner.
    async fn call_off_late_sales(&self, p: &summary_retry::Pending, text: &str) -> Vec<String> {
        let state = &self.state;
        if p.scam || p.callback || p.trusted || !summary::summary_says_sales(locale::notify_lang(), text) {
            return Vec::new();
        }
        let Some(call) = state.calls.get(&p.call_id).await.filter(|c| !c.events.iter().any(|e| e == SCAM_DEFENCE_OFF)) else {
            return Vec::new();
        };
        // Trusted by now, or about the owner's own matter.
        if caller_is_trusted(&p.caller, p.contact_region()) || gemini_live::dialogue_own_matter(&summary::stored_labels(&p.input)) {
            return Vec::new();
        }
        let rt = state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
        owner.call_off_sales(&state.http, &call.id).await
    }

    /// [`appointments::Owner::taken_off_since`], and what the late summary had
    /// cancelled ([`appointments::Owner::cancelled_since`]).
    async fn taken_off(&self, p: &summary_retry::Pending) -> Option<String> {
        let rt = self.state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &self.state.task_store, calls: &self.state.calls, control: None };
        let cancelled = match (summary::booking_check(&p.input), self.state.calls.get(&p.call_id).await) {
            (Some(check), Some(call)) => owner.cancelled_since(&call, &check).await,
            _ => None,
        };
        let gone: Vec<String> = cancelled.into_iter().chain(owner.taken_off_since(&p.call_id).await).collect();
        (!gone.is_empty()).then(|| gone.join(" / "))
    }
}

impl summary_retry::Redo for SummaryRedo {
    async fn exists(&self, call_id: &str) -> bool {
        self.state.calls.get(call_id).await.is_some()
    }

    async fn summarize(&self, p: &summary_retry::Pending) -> summary_retry::Attempt {
        let rt = self.state.settings_store.snapshot();
        let eff = rt.effective(&self.state.settings);
        if summary::summary_endpoint(&eff).is_none() {
            return summary_retry::Attempt::Failed;
        }
        // Turned off since the call: what was kept for the next try still has the number.
        let input = if rt.gemini_caller_number { p.input.clone() } else { summary::without_number(&p.input, &p.caller) };
        let s = summary::summarize_full(&self.state.http, &eff, &p.caller, &input, p.trusted, true).await;
        match (s.answered, s.quota_back) {
            (true, _) => summary_retry::Attempt::Done(summary::with_wish(&s.text, s.wish.as_ref())),
            (false, Some(at)) => summary_retry::Attempt::Quota(at),
            (false, None) => summary_retry::Attempt::Failed,
        }
    }

    async fn finish(&self, p: &summary_retry::Pending, text: &str) {
        let state = &self.state;
        let (text, wish) = summary::split_wish(text);
        let text = text.as_str();
        let task = settle_late_wish(state, p, text, &wish.unwrap_or_default()).await;
        let called_off = self.call_off_late_sales(p, text).await;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut written = String::new();
        let (prior, gone) = (self.prior_note(p).await.filter(|_| called_off.is_empty()), self.taken_off(p).await);
        let saved = state
            .calls
            .update_notes(&p.call_id, |n| {
                let old = std::mem::take(&mut n.summary);
                let text = retried_summary(p, text, n.appointment.as_ref(), prior.as_deref(), gone.as_deref(), true);
                let text = &std::iter::once(text).chain(called_off).collect::<Vec<_>>().join("\n");
                n.summary = if !p.stand_in.is_empty() && old.contains(&p.stand_in) { old.replacen(&p.stand_in, text, 1) } else { text.to_string() };
                n.source = "model".to_string();
                n.summary_retry_at = None;
                n.updated_at = now;
                written = n.summary.clone();
                true
            })
            .await;
        match saved {
            Ok(true) => info!("summary retry notes saved id={} summary_chars={}", p.call_id, written.chars().count()),
            Ok(false) => {
                info!("summary retry: no notes for call_id={}, nothing sent", p.call_id);
                return;
            }
            Err(e) => {
                warn!("summary retry notes save failed id={}: {e:#}", p.call_id);
                return;
            }
        }
        if !p.notify {
            return;
        }
        let rt = state.settings_store.snapshot();
        let eff = rt.effective(&state.settings);
        if let Some(task) = &task {
            let console = settings_store::effective_console_url(&eff);
            let owner = appointments::Owner { rt: &rt, console: &console, store: &state.task_store, calls: &state.calls, control: Some(state.control.as_ref()) };
            appointments::after_summary(&state.http, &owner, task, &notify::call_detail_url(&eff, &p.call_id)).await;
        }
        let lang = locale::notify_lang();
        let when = summary::local_stamp(lang, p.call_at);
        let mut body = locale::fill_in(lang, &locale::words(lang).s_late_summary, &[("time", &when)]);
        body.push('\n');
        body.push_str(&written);
        if crate::config::is_embedded() {
            let ct_name = contacts::lookup(&p.caller, p.contact_region()).map(|c| c.name);
            let caller_disp = contacts::named_number(&display_caller_id(&p.caller), ct_name.as_deref());
            let (kind, title, scam) = local_summary_notice(&caller_disp, p.callback, p.scam);
            let notice = serde_json::json!({
                "type": "local_notice",
                "kind": kind,
                "call_id": p.call_id,
                "caller_id": p.caller,
                "caller_name": ct_name.unwrap_or_default(),
                "title": title,
                "body": body,
                "scam": scam,
            });
            let _ = state.control.broadcast_control_json(&notice).await;
        }
        if !notify_configured(&eff) {
            info!("summary retry notify skipped (notify not configured) call_id={}", p.call_id);
            return;
        }
        let link = call_detail_line(&eff, &p.call_id);
        if !link.is_empty() {
            body.push('\n');
            body.push_str(&link);
        }
        let ok = if p.callback {
            let title = appointments::callback_headline(lang, &p.caller);
            notify::notify_ai_callback(&state.http, &eff, &p.caller, &p.serial, &title, &body).await
        } else {
            notify_ai_request(&state.http, &eff, &p.caller, &p.serial, &body).await
        };
        info!("summary retry notify call_id={} ok={ok} body_chars={}", p.call_id, body.chars().count());
    }

    async fn give_up(&self, p: &summary_retry::Pending) {
        let plain = summary::stand_in_summary(&p.caller, &p.input);
        let (prior, gone) = (self.prior_note(p).await, self.taken_off(p).await);
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let saved = self
            .state
            .calls
            .update_notes(&p.call_id, |n| {
                if !p.stand_in.is_empty() && n.summary.contains(&p.stand_in) {
                    n.summary = n.summary.replacen(&p.stand_in, &retried_summary(p, &plain, n.appointment.as_ref(), prior.as_deref(), gone.as_deref(), false), 1);
                }
                n.source = "fallback".to_string();
                n.summary_retry_at = None;
                n.updated_at = now;
                true
            })
            .await;
        if let Err(e) = saved {
            warn!("summary retry notes save failed id={}: {e:#}", p.call_id);
        }
    }
}

async fn appointment_retry_held(state: &AppState) {
    let eff = state.settings_store.snapshot().effective(&state.settings);
    let ctx = appointments::CallbackCtx {
        http: &state.http,
        settings: &eff,
        tasks: state.task_store.as_ref(),
        control: state.control.as_ref(),
        errands: Some(state.errands.as_ref()),
    };
    appointments::retry_held_callbacks(&ctx).await;
}

/// Appointment call-backs: a phone's report on a call it was asked to place
/// (`ev`, from `serial`), or None for the periodic check of ones never
/// reported on ([`appointments::on_callback_event`], [`appointments::sweep_callbacks`]).
async fn appointment_callbacks(state: &AppState, serial: &str, ev: Option<&Value>) {
    let eff = state.settings_store.snapshot().effective(&state.settings);
    let ctx = appointments::CallbackCtx {
        http: &state.http,
        settings: &eff,
        tasks: state.task_store.as_ref(),
        control: state.control.as_ref(),
        errands: Some(state.errands.as_ref()),
    };
    match ev {
        Some(msg) => appointments::on_callback_event(&ctx, serial, msg).await,
        None => appointments::sweep_callbacks(&ctx).await,
    }
}

/// The errand timer looks again at least this often.
const ERRAND_TIMER_IDLE: Duration = Duration::from_secs(30);

/// Errands waiting for a phone: dialed once it is free, failed after their
/// limit ([`errands::sweep`]). Every 15 s.
async fn errand_tick(state: &AppState) {
    errand_run(state, false).await;
}

/// Scheduled errands and next tries that are due ([`errands::due`]).
async fn errand_due(state: &AppState) {
    errand_run(state, true).await;
}

async fn errand_run(state: &AppState, due: bool) {
    let rt = state.settings_store.snapshot();
    let eff = rt.effective(&state.settings);
    let phones = errands::phone_view(&state.control, &state.phones, &state.calls, &state.errands.sims).await;
    let env = errands::Env {
        store: &state.errands,
        rt: &rt,
        settings: &eff,
        http: &state.http,
        tasks: &state.task_store,
        control: &state.control,
        calls: &state.calls,
        phones,
    };
    if due {
        errands::due(&env).await;
    } else {
        errands::sweep(&env).await;
    }
}

/// Persona mode gave up on the AI and hung up (`persona_ai_unavailable_hangup`).
fn record_had_ai_fail_hangup(events: &[String]) -> bool {
    events.iter().any(|e| e == "persona_ai_fail_hangup")
}

/// The AI gave the call up before it was on it. One that waited for somebody to pick up
/// and heard nobody ends the same way, but with "nothing of it was played" noted first.
fn ai_never_got_on(events: &[String]) -> bool {
    let at = |name: &str| events.iter().position(|e| e == name);
    at("persona_ai_fail_hangup").is_some_and(|failed| at("gemini_zero_delivery_to_voicemail").is_none_or(|waited| failed < waited))
}

/// Whether call teardown must invoke [`spawn_ai_talk_tg_summary`] (which also completes
/// active AI callback/errand state even if the call dropped during the 400ms settle wait).
fn should_run_ai_call_summary(was_ai_talk: bool, events: &[String]) -> bool {
    was_ai_talk || record_had_ai_fail_hangup(events) || appointments::is_ai_callback(events)
}

/// The AI failed on the call, and it had come to nothing before that: what it agreed to
/// before its line dropped stands ([`calls::CallRecord::went_on`]).
fn ai_missed(record: &CallRecord) -> bool {
    record_had_ai_fail_hangup(&record.events) && !record.went_on
}

/// What the caller said, without the AI's lines: the caller's lines of the
/// merged Live dialogue, else the speech-to-text of the caller's own track.
fn caller_side_text(dialogue: &str, caller_track: &str) -> String {
    let lines: Vec<&str> = dialogue
        .lines()
        .filter_map(|l| l.trim().strip_prefix("對方："))
        .collect();
    if lines.is_empty() {
        caller_track.trim().to_string()
    } else {
        lines.join("\n")
    }
}

/// The summary the owner reads when the AI did not connect. `body` is the one
/// the assembly already wrote (the stand-in, or a model summary). The
/// notification language's prefix goes above it only when that body does not
/// already say so, in that language's own words.
fn ensure_summary_says_ai_failed(body: &mut String, lang: locale::Lang) {
    let held = locale::words(lang);
    if !summary_already_says_ai_failed(body, &held.s_ai_failed, &held.s_ai_fail_prefix) {
        let prefix = held.s_ai_fail_prefix.as_str();
        body.insert_str(0, &format!("{prefix}\n"));
    }
}

/// The summary already says the AI did not connect, in that language's own
/// words: the full line, its first clause, or the prefix put above a summary.
/// Not a hardcoded phrase of one language.
fn summary_already_says_ai_failed(body: &str, failed: &str, prefix: &str) -> bool {
    let mark = failed.split([',', '，', ';', '；']).next().unwrap_or(failed).trim();
    (!mark.is_empty() && body.contains(mark)) || (!prefix.is_empty() && body.contains(prefix))
}

/// Why the AI failed and what to do about it, in `lang`: only when the error said
/// a limit was reached or the key does not work.
fn ai_fail_why_fix(lang: locale::Lang, kind: Option<voice_preview::AiFailKind>) -> Option<(String, String)> {
    let p = locale::words(lang);
    match kind? {
        voice_preview::AiFailKind::Quota => Some((p.s_ai_fail_why_quota.clone(), p.s_ai_fail_todo_quota.clone())),
        voice_preview::AiFailKind::Key => Some((p.s_ai_fail_why_key.clone(), p.s_ai_fail_todo_key.clone())),
        voice_preview::AiFailKind::Other => None,
    }
}

/// Notification body when the AI never spoke and nothing usable was transcribed:
/// what happened (the caller heard the not-available message, or nothing), why when
/// known, and what to do — fix the cause, and call back when the number is known.
fn ai_fail_summary_body(lang: locale::Lang, secs: f64, played: bool, kind: Option<voice_preview::AiFailKind>) -> String {
    let p = locale::words(lang);
    let sep = p.sep.as_str();
    let matter = if played { &p.s_ai_fail_matter_played } else { &p.s_ai_fail_matter };
    let why_fix = ai_fail_why_fix(lang, kind);
    let mut lines = vec![
        format!("{}{sep}{}", p.s_caller, p.s_unclear),
        format!("{}{sep}{}", p.s_matter, locale::fill(matter, &locale::duration(lang, secs))),
    ];
    if let Some((why, _)) = &why_fix {
        lines.push(format!("{}{sep}{why}", p.n_reason));
    }
    lines.push(format!("{}{sep}{}", p.s_reply, p.s_ai_failed));
    if let Some((_, fix)) = why_fix {
        lines.push(format!("{}{sep}{fix}", p.s_todo));
    }
    lines.push(format!("{}{sep}{}", p.s_todo, p.s_call_back_if_known));
    lines.join("\n")
}

/// Notification lines for a stalled sales / scam call when the summary model is unavailable
/// (e.g. repeated 503s): the kind of call it was judged ("疑似詐騙：假冒檢警要求監管帳戶"), or
/// the topic from the caller's own keywords; no transcript quote.
fn stall_fallback_summary(dialogue: &str, secs: f64, scam: Option<&calls::ScamJudgement>) -> String {
    let caller: String = dialogue
        .lines()
        .filter_map(|l| l.trim().strip_prefix("對方："))
        .collect::<Vec<_>>()
        .join("");
    let hits = gemini_live::stall_keyword_hits(&caller);
    let lang = locale::notify_lang();
    let p = locale::words(lang);
    let sep = p.sep.as_str();
    let named: String = hits.iter().take(4).cloned().collect::<Vec<_>>().join(&p.list_sep);
    let topic = if let Some(t) = scam.and_then(scam_topic) {
        t
    } else if named.is_empty() {
        p.s_stall_topic.to_string()
    } else {
        locale::fill(&p.s_stall_topic_kw, &named)
    };
    format!(
        "{}{sep}{topic}\n{}{sep}{}\n{}{sep}{}",
        p.s_matter,
        p.s_reply,
        locale::fill(&p.s_stall_reply, &locale::duration(lang, secs)),
        p.s_todo,
        // Nothing to do — unless the AI agreed to something or the caller gave
        // personal details: then the owner is pointed at the transcript.
        if dialogue_clip::owner_should_check(dialogue) { &p.s_see_transcript } else { &p.s_nothing }
    )
}

/// The summary of a caller who was let go but not cleared: its matter opens with
/// the kind of call it was judged and the words they used (「疑似詐騙：…（提到：
/// 驗證碼）」), and there is nothing to do but read the transcript.
fn summary_with_what_they_asked(body: &str, dialogue: &str, scam: &calls::ScamJudgement) -> String {
    let caller: String = dialogue.lines().filter_map(|l| l.trim().strip_prefix("對方：")).collect::<Vec<_>>().join("\n");
    let lang = locale::notify_lang();
    let p = locale::words(lang);
    let sep = p.sep.as_str();
    let named = gemini_live::stall_keyword_hits(&caller).into_iter().take(4).collect::<Vec<_>>().join(&p.list_sep);
    let asked = if named.is_empty() { p.s_stall_topic.to_string() } else { locale::fill(&p.s_stall_topic_kw, &named) };
    let asked = match scam_topic(scam) {
        Some(kind) if asked.contains(p.s_stall_topic.as_str()) => asked.replacen(p.s_stall_topic.as_str(), &kind, 1),
        _ => asked,
    };
    let todo = if dialogue_clip::owner_should_check(dialogue) { &p.s_see_transcript } else { &p.s_nothing };
    let value = |l: &str, label: &str| {
        l.trim().strip_prefix(label).map(|v| v.trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '：').to_string())
    };
    let mut told = false;
    let mut lines: Vec<String> = Vec::new();
    for l in body.lines() {
        if let Some(matter) = value(l, &p.s_matter).filter(|_| !told) {
            told = true;
            let joint = if matter.is_empty() { "" } else if lang.is_zh() { "；" } else { "; " };
            lines.push(format!("{}{sep}{asked}{joint}{matter}", p.s_matter));
        } else if value(l, &p.s_todo).is_some() {
            lines.push(format!("{}{sep}{todo}", p.s_todo));
        } else {
            lines.push(l.to_string());
        }
    }
    if !told {
        lines.insert(0, format!("{}{sep}{asked}", p.s_matter));
    }
    lines.join("\n")
}

/// Long dialogues: the opening, the ending and, from the whole call, the turns
/// with dates, amounts, numbers, requests and promises ([`dialogue_clip`]).
fn clip_dialogue_for_summary(dialogue: &str) -> String {
    dialogue_clip::clip(dialogue, &locale::notify_words().h_clip_mark)
}

/// The kind of call a sales / scam judgement names, in the notification
/// language and the summary's own words: 「疑似詐騙：假冒檢警要求監管帳戶」,
/// "Sales call: Insurance sales". None when it named no kind.
fn scam_topic(j: &calls::ScamJudgement) -> Option<String> {
    let lang = locale::notify_lang();
    let t = scam_db::typology(&j.typology)?;
    let (sales, scam) = summary::sales_labels(lang);
    let label = if t.category == scam_db::Category::Scam { scam } else { sales };
    Some(format!("{label}{}{}", locale::words(lang).sep, t.name(lang)))
}

/// The phone's `call_end` `disconnect_cause`, when it sent a non-empty string.
fn disconnect_cause_of(msg: &serde_json::Value) -> Option<&str> {
    msg.get("disconnect_cause").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

/// What the summary is told when the owner took the call over. The Chinese
/// sentence is the one the summary prompt names; other languages get English,
/// which that prompt also names.
fn owner_takeover_line(lang: locale::Lang) -> String {
    const ZH: &str = "AI 中途停止，主人接手（之後的話不在紀錄裡）";
    match lang {
        locale::Lang::ZhTw => ZH.to_string(),
        locale::Lang::ZhCn => crate::zh_convert::to_cn(ZH),
        _ => "The AI stopped midway and the owner took over (nothing said after that is in this record).".to_string(),
    }
}

/// One short line for the summary model about how the call ended, from the
/// record events and how the call was judged (in the owner's language, like the summary).
fn summary_end_hint(events: &[String], scam: Option<&calls::ScamJudgement>) -> String {
    let base = summary_end_hint_body(events, scam);
    if !events.iter().any(|e| e == "owner_takeover") {
        return base;
    }
    let line = owner_takeover_line(locale::notify_lang());
    if base.trim().is_empty() {
        line
    } else if base.contains(&line) {
        base
    } else {
        format!("{base} {line}")
    }
}

fn summary_end_hint_body(events: &[String], scam: Option<&calls::ScamJudgement>) -> String {
    let has = |e: &str| events.iter().any(|x| x == e);
    let topic = scam.and_then(scam_topic);
    let w = locale::notify_words();
    if has("persona_ai_fail_hangup") {
        if has("ai_fail_announced") {
            w.h_ai_fail_announced.clone()
        } else {
            w.h_ai_fail_hangup.clone()
        }
    } else if has("gemini_fail_to_voicemail") || has("gemini_zero_delivery_to_voicemail") {
        w.h_ai_fail_voicemail.clone()
    } else if has("reject_unknown_caller") {
        w.h_reject_hidden.clone()
    } else if has("reject_list") {
        w.h_reject_list.clone()
    } else if has("whitelist_urgent_call_merged") {
        w.h_urgent_merged.clone()
    } else if has(&format!("whitelist_urgent_call_failed:{}", urgent_call::SCAM_WORDS)) {
        w.h_urgent_scam_words.clone()
    } else if events.iter().any(|e| e.starts_with("whitelist_urgent_call_failed") || e == "whitelist_urgent_call_ai_ended") {
        w.h_urgent_failed.clone()
    } else if has("whitelist_urgent_transfer") {
        w.h_urgent_transfer.clone()
    } else if has("persona_stall_released") && !scam.is_some_and(|j| j.let_go_not_cleared()) {
        w.h_stall_released.clone()
    } else if has("persona_stall_spam") {
        match topic {
            Some(t) => locale::notify_fill(&w.h_stall_spam, &[("t", t.as_str())]),
            None => w.h_stall_spam_nokind.clone(),
        }
    } else if has("persona_scam_detected") {
        let t = topic.unwrap_or_else(|| w.s_stall_topic.to_string());
        locale::notify_fill(&w.h_scam_stalling_off, &[("t", t.as_str())])
    } else if has("ai_segment_end") || has("gemini_unmute_after_greet") {
        w.h_ai_ended.clone()
    } else {
        String::new()
    }
}

fn map_extracted_intent(raw: &str) -> TaskIntent {
    match raw.trim().to_ascii_lowercase().as_str() {
        "message" | "question" | "spam" => TaskIntent::Message,
        "appointment" | "schedule" => TaskIntent::Appointment,
        "callback" => TaskIntent::Callback,
        "email_reply" | "email" => TaskIntent::EmailReply,
        other => TaskIntent::Other(other.to_string()),
    }
}

fn map_extracted_reply_method(raw: Option<&str>) -> Option<ReplyMethod> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("phone") => Some(ReplyMethod::Phone),
        Some("email") => Some(ReplyMethod::Email),
        Some("none") => Some(ReplyMethod::None),
        Some(_) => Some(ReplyMethod::Other),
        None => None,
    }
}

fn display_caller_id(caller_id: &str) -> std::borrow::Cow<'_, str> {
    let t = caller_id.trim();
    if t.is_empty() {
        std::borrow::Cow::Owned(locale::notify_words().n_hidden.clone())
    } else {
        std::borrow::Cow::Borrowed(t)
    }
}

/// The phone's connection to `call` is gone and nobody comes back to it: it is over, and
/// its record is sealed, read and told of.
async fn end_left_call(state: &AppState, mut call: ActiveCall) {
    let _wrap_up = state.calls.wrap_up();
    call.note_ended(ended_by::LineEnd::ConnectionLost);
    let (transcript, in_talk) = call.at_end();
    let appointment_book = call.appointment_book();
    // The parked call kept its data: the summary reads that.
    let snap = call.snap();
    let record = state.calls.finalize(call, "ended").await;
    save_reject_list_notes(state, &record);
    if should_run_ai_call_summary(in_talk, &record.events) || record.went_on {
        spawn_ai_talk_tg_summary(state, &record, transcript, appointment_book, snap);
    } else {
        state.calls.after_call_done(&record.id).await;
    }
}

async fn ensure_active_call(
    state: &AppState,
    active_call: &ActiveCallSlot,
    serial: &str,
    caller_id: &str,
    sample_rate: u32,
    status: &str,
) -> EnsureCall {
    // Secondary-user twin (pixel-101xxxx) mirrors the real call: never record it
    // (it produced empty-CID duplicate rows next to every real call).
    if is_isolated_screening_serial(serial) {
        return EnsureCall::Skipped;
    }
    let old_caller = {
        let mut slot = active_call.lock().await;
        if let Some(c) = slot.as_mut() {
            let old = c.caller().to_string();
            c.set_caller_id(caller_id);
            if status == "active" {
                c.set_status("active");
                c.push_event("hello");
            }
            Some(old)
        } else {
            None
        }
    };
    // A call nobody comes back to is over.
    let end = |over: ActiveCall| {
        let (state, wrap_up) = (state.clone(), state.calls.wrap_up());
        tokio::spawn(async move {
            let _wrap_up = wrap_up;
            end_left_call(&state, over).await;
        });
    };
    if let Some(old) = old_caller {
        // Its number came late, and the call before had the same one.
        if let Some(over) = state.call_reattach.rekey(serial, &old, caller_id).await {
            info!("call is over id={} serial={serial}: its caller is on another one", over.id);
            end(over);
        }
        return EnsureCall::Existing;
    }

    let mut left = state.call_reattach.steal(serial, caller_id).await;
    // Without a number it may be somebody else. A phone has one call at a time, turns a
    // second away and hangs up when its connection stays gone: this is another call, and
    // the one before is over, also where its connection is not known to be gone yet.
    if let Some(over) = left.take_if(|c| !has_digits(caller_id) && c.was_answered()) {
        info!("call without a number is over id={} serial={serial}: the phone is on another one", over.id);
        end(over);
    }
    if let Some(mut stolen) = left {
        stolen.set_caller_id(caller_id);
        // Nor is anything agreed on carried over where the record does go on.
        if has_digits(caller_id) {
            stolen.line_back();
        }
        if status == "active" {
            stolen.set_status("active");
            stolen.push_event("hello_reattach");
        }
        let id = stolen.id.clone();
        *active_call.lock().await = Some(stolen);
        state
            .call_reattach
            .mark_live(serial, caller_id, &id, active_call.clone())
            .await;
        info!(
            "call reattach id={id} serial={serial} caller={} status={status}",
            urgent_call::masked(caller_id)
        );
        return EnsureCall::Reattached;
    }

    if let Some(mut call) = state
        .calls
        .start(serial, caller_id, sample_rate, status)
        .await
    {
        call.set_barge_in_allowed(state.settings_store.snapshot().gemini_barge_in);
        let id = call.id.clone();
        *active_call.lock().await = Some(call);
        state
            .call_reattach
            .mark_live(serial, caller_id, &id, active_call.clone())
            .await;
        return EnsureCall::Started;
    }
    EnsureCall::Skipped
}

fn stop_hold_loop(hold_cancel: &mut Option<Arc<AtomicBool>>) {
    if let Some(flag) = hold_cancel.take() {
        flag.store(true, Ordering::Relaxed);
    }
}

/// ~`gap_ms` of zero PCM at realtime pace (barge-in splice clean-up).
async fn stream_silence_gap(
    sink: &WsSink,
    state: &AppState,
    gap_ms: u32,
    active_call: &ActiveCallSlot,
) -> Result<()> {
    let gap_ms = gap_ms.clamp(40, 800);
    let frame = (state.settings.sample_rate as usize * 40 / 1000) * 2;
    let frame = frame.max(2);
    let frames = (gap_ms as usize + 39) / 40;
    let zeros = vec![0u8; frame];
    send_json(
        sink,
        json!({
            "type": "tts_start",
            "sample_rate": state.settings.sample_rate,
            "source": "barge_silence",
            "pcm_bytes": frame * frames,
        }),
    )
    .await?;
    if let Some(c) = active_call.lock().await.as_mut() {
        c.set_tts_outbound_active(true);
    }
    let mut interval = tokio::time::interval(Duration::from_millis(40));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval.tick().await;
    let mut send_err: Option<anyhow::Error> = None;
    for _ in 0..frames {
        interval.tick().await;
        if let Some(c) = active_call.lock().await.as_mut() {
            c.write_tts(&zeros);
        }
        let mut s = sink.lock().await;
        if let Err(e) = s.send(Message::Binary(zeros.clone().into())).await {
            send_err = Some(e.into());
            break;
        }
    }
    if let Some(c) = active_call.lock().await.as_mut() {
        c.set_tts_outbound_active(false);
    }
    if let Some(e) = send_err {
        return Err(e);
    }
    let _ = send_json(sink, json!({"type":"tts_end","source":"barge_silence"})).await;
    info!("IVR barge silence gap_ms={gap_ms} frames={frames}");
    Ok(())
}

/// Linear fade-out of one s16le mono frame (reduces barge-in click).
fn fade_out_s16le(pcm: &mut [u8]) {
    let n = pcm.len() / 2;
    if n == 0 {
        return;
    }
    for i in 0..n {
        let o = i * 2;
        let s = i16::from_le_bytes([pcm[o], pcm[o + 1]]) as f64;
        let g = 1.0 - (i as f64 + 1.0) / n as f64;
        let out = (s * g).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        let b = out.to_le_bytes();
        pcm[o] = b[0];
        pcm[o + 1] = b[1];
    }
}

/// RMS of one s16le mono frame (voicemail silence detection).
fn frame_rms(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut acc = 0f64;
    for i in 0..n {
        let s = i16::from_le_bytes([pcm[2 * i], pcm[2 * i + 1]]) as f64;
        acc += s * s;
    }
    ((acc / n as f64).sqrt()) as f32
}

/// Sine beep with 12 ms edge fades, s16le mono at `sample_rate` (voicemail cue).
fn make_beep_pcm(sample_rate: u32, hz: f64, ms: u32, amp: f64) -> Vec<u8> {
    let n = (sample_rate as usize).saturating_mul(ms as usize) / 1000;
    let fade = (sample_rate as usize * 12 / 1000).max(1);
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / sample_rate as f64;
        let mut g = 1.0;
        if i < fade {
            g = i as f64 / fade as f64;
        }
        if n - i <= fade {
            g = g.min((n - i) as f64 / fade as f64);
        }
        let s = (2.0 * std::f64::consts::PI * hz * t).sin() * amp * g * f64::from(i16::MAX);
        let v = s.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Stream PCM at ~realtime (40 ms frames). Blasting faster overflows the phone
/// uplink queue (128 frames) → garbled audio + agent finishes early → hangup.
/// When `cancel` flips, fade the current frame and stop (DTMF barge-in).
/// Continuous Gemini Live playout: coalesce many small PCM chunks into one paced stream.
/// Avoids per-chunk `tts_start`/`tts_end` which added multi-hundred-ms gaps between phrases.
#[derive(Debug, Default, Clone, Copy)]
struct GeminiDeliveryStats {
    bytes: u64,
    frames: u64,
    turns: u32,
}

const GEMINI_MEDIA_SEND_TIMEOUT: Duration = Duration::from_secs(2);

async fn send_gemini_media_json(
    sink: &WsSink,
    payload: Value,
    label: &str,
    media_call_guard: &MediaCallGuard,
) -> Result<()> {
    let Some(_lease) = media_call_guard.lease_current().await else {
        anyhow::bail!("gemini media ws {label} skipped for stale media call");
    };
    tokio::time::timeout(GEMINI_MEDIA_SEND_TIMEOUT, send_json(sink, payload))
        .await
        .map_err(|_| anyhow::anyhow!("gemini media ws {label} send timed out"))??;
    Ok(())
}

async fn deliver_gemini_media_binary(
    sink: &WsSink,
    active_call: &ActiveCallSlot,
    pcm: Vec<u8>,
    label: &str,
    media_call_guard: &MediaCallGuard,
) -> Result<()> {
    let Some(_lease) = media_call_guard.lease_current().await else {
        anyhow::bail!("gemini media ws {label} skipped for stale media call");
    };
    tokio::time::timeout(GEMINI_MEDIA_SEND_TIMEOUT, async {
        let mut s = sink.lock().await;
        s.send(Message::Binary(pcm.clone().into())).await
    })
    .await
    .map_err(|_| anyhow::anyhow!("gemini media ws {label} send timed out"))?
    .map_err(|e| anyhow::anyhow!("gemini media ws {label} send failed: {e}"))?;
    if let Some(call) = active_call.lock().await.as_mut() {
        call.write_tts(&pcm);
    }
    Ok(())
}

/// Background sound on an echo-free phone: in pauses the bed is kept this far ahead of the
/// phone's playout. 80 ms left no room for USB / bridge jitter (the phone ran
/// dry → room noise with holes); a reply still starts at once — the queued bed
/// is cut for it (`ambience_cut`).
const AMBIENCE_LEAD: Duration = Duration::from_millis(200);
/// A reply drops room noise still queued on the phone once the previous AI
/// audio has surely played out (the phone runs ~this far behind our estimate).
const AMBIENCE_CUT_AFTER: Duration = Duration::from_millis(150);
/// After a queue clear the phone's AudioTrack still plays about this much.
const AMBIENCE_PHONE_BUFFER: Duration = Duration::from_millis(200);
/// Head start for replies of a model that ran the phone dry mid-reply
/// (gemini-3.8-live-extended-thinking: lumps 40–120 ms ahead, some late).
const PLAYOUT_CUSHION: Duration = Duration::from_millis(120);

/// This call's background sound (setting `ambience_kind`, persona mode only), starting at a
/// random point of the loop.
fn ambience_mixer_for_call(
    state: &AppState,
    serial: &str,
    sample_rate: u32,
) -> Option<ambience::AmbienceMixer> {
    let rt = state.settings_store.snapshot();
    if !rt.persona_flow_active() || !ambience::valid_kind(&rt.ambience_kind) {
        return None;
    }
    let Some(bed) = state.ambience.get(&rt.ambience_kind) else {
        warn!(
            "Gemini ambience serial={serial} kind={} not loaded — off",
            rt.ambience_kind
        );
        return None;
    };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as usize)
        .unwrap_or(0);
    let start = seed % bed.len().max(1);
    info!(
        "Gemini ambience serial={serial} kind={} level={} start_s={}",
        rt.ambience_kind,
        rt.ambience_level,
        start / sample_rate.max(1) as usize
    );
    Some(ambience::AmbienceMixer::new(
        bed,
        ambience::level_gain(rt.ambience_level),
        start,
        sample_rate,
    ))
}

/// Background-only frame (ambience in a pause): to the phone, and to the call's own
/// room-noise track for the recording — not into the system track / echo
/// reference, not counted as delivered AI audio.
async fn deliver_gemini_media_bed(
    sink: &WsSink,
    active_call: &ActiveCallSlot,
    pcm: Vec<u8>,
    media_call_guard: &MediaCallGuard,
) -> Result<()> {
    let Some(_lease) = media_call_guard.lease_current().await else {
        anyhow::bail!("gemini media ws ambience skipped for stale media call");
    };
    tokio::time::timeout(GEMINI_MEDIA_SEND_TIMEOUT, async {
        let mut s = sink.lock().await;
        s.send(Message::Binary(pcm.clone().into())).await
    })
    .await
    .map_err(|_| anyhow::anyhow!("gemini media ws ambience send timed out"))?
    .map_err(|e| anyhow::anyhow!("gemini media ws ambience send failed: {e}"))?;
    if let Some(call) = active_call.lock().await.as_mut() {
        call.write_bed(&pcm);
    }
    Ok(())
}

/// The AI replies whose first audio is in what was just put on the call's AI
/// track (`replies`: id and how far into it), for where its lines start
/// ([`said_at`]).
async fn note_reply_starts(active_call: &ActiveCallSlot, replies: Vec<(u64, u64)>) {
    if replies.is_empty() {
        return;
    }
    if let Some(call) = active_call.lock().await.as_ref() {
        for (id, offset) in replies {
            call.ai_reply_started(id, offset);
        }
    }
}

/// The phone dropped its queue: unplayed audio leaves the call's recording.
async fn drop_unplayed_recording(
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    ahead: Duration,
    ai: bool,
) {
    let Some(_lease) = media_call_guard.lease_current().await else {
        return;
    };
    if let Some(call) = active_call.lock().await.as_mut() {
        call.drop_unplayed(ahead, ai);
    }
}

async fn set_gemini_tts_outbound(
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    active: bool,
) {
    let Some(_lease) = media_call_guard.lease_current().await else {
        return;
    };
    let mut slot = active_call.lock().await;
    if let Some(call) = slot.as_mut() {
        call.set_tts_outbound_active(active);
    }
}

async fn stream_gemini_downlink_pcm(
    sink: &Arc<Mutex<futures_util::stream::SplitSink<WebSocket, Message>>>,
    state: &AppState,
    mut dl_rx: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    active_call: &ActiveCallSlot,
    cancel: &AtomicBool,
    delivered_bytes: &AtomicU64,
    play_head: &gemini_live::DownlinkPlayHead,
    serial: &str,
    media_call_guard: &MediaCallGuard,
    urgent: Option<&urgent_call::CallCtl>,
) -> Result<GeminiDeliveryStats> {
    let sr = state.settings.sample_rate.max(8000);
    // Match send_tts_pcm: 40 ms frames + 1s head-burst per spoken segment for USB prebuffer.
    const FRAME_MS: u64 = 40;
    const BURST_MS: u64 = 1000;
    let frame = (sr as usize * FRAME_MS as usize / 1000) * 2;
    let frame = frame.max(2);
    let burst_cap = (sr as usize).saturating_mul(BURST_MS as usize) / 1000 * 2;
    let mut buf: Vec<u8> = Vec::with_capacity(frame * 50);
    let mut interval = tokio::time::interval(Duration::from_millis(FRAME_MS));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval.tick().await;

    let mut outbound_on = false;
    let mut total_played: u64 = 0;
    let mut delivered_frames: u64 = 0;
    let mut turns: u32 = 0;
    let mut burst_left = 0usize;
    // Idle frames after buffer empty before ending a playout segment.
    let mut empty_ticks: u32 = 0;
    const END_SEG_EMPTY_TICKS: u32 = 4; // ~160 ms quiet @ 40 ms → segment end
    /// …unless the model is still streaming the reply; then only after ~1.6 s.
    const MID_REPLY_MAX_EMPTY_TICKS: u32 = 40;

    info!(
        "Gemini continuous downlink player start serial={serial} frame_ms={FRAME_MS} burst_ms={BURST_MS}"
    );
    let mut flush_seen = play_head.flush_seq();
    // Background sound under the AI's voice (None = off / not persona mode / bed missing).
    let mut amb = ambience_mixer_for_call(state, serial, sr);
    // Echo-free phone (the call's echo check): the bed also runs through pauses.
    let mut amb_continuous = false;
    let mut amb_checked_at = tokio::time::Instant::now();
    // Whitelist urgent call: while the phone calls the owner and once the owner is
    // on, no room noise goes out (the phone's outgoing audio is the owner's call then).
    let mut amb_off_for_owner = false;
    let frame_dur = Duration::from_millis(FRAME_MS);
    // Estimated moment the phone has played everything sent / the last AI frame.
    let mut phone_tail = tokio::time::Instant::now();
    let mut speech_tail = tokio::time::Instant::now();
    let mut bed_since_speech = false;
    // This reply: AI audio sent, and how long the phone sat without any because
    // the model's next lump came late.
    let mut seg_bytes: u64 = 0;
    let mut seg_late_ms: u64 = 0;
    let mut ran_empty = false;
    // A model that ran the phone dry mid-reply streams barely ahead of real time:
    // from then on each reply starts PLAYOUT_CUSHION late so its lumps make it.
    let mut cushion = false;
    let mut reply_buffered_at: Option<tokio::time::Instant> = None;
    let cushion_enough = (sr as usize * 600 / 1000) * 2;

    loop {
        if cancel.load(Ordering::Relaxed) || !media_call_guard.is_current() {
            break;
        }
        if amb.is_some()
            && !amb_continuous
            && amb_checked_at.elapsed() >= Duration::from_millis(200)
        {
            amb_checked_at = tokio::time::Instant::now();
            if active_call.lock().await.as_ref().and_then(|c| c.echo_free()) == Some(true) {
                amb_continuous = true;
                info!("Gemini ambience serial={serial} continuous (echo-free line)");
            }
        }
        let owner_call = urgent.is_some_and(|c| c.ai_quiet());
        if owner_call != amb_off_for_owner {
            amb_off_for_owner = owner_call;
            if amb.is_some() {
                if owner_call {
                    info!("Gemini ambience serial={serial} off: the phone is calling the owner");
                } else {
                    info!("Gemini ambience serial={serial} back on: the AI talks to the caller again");
                }
            }
        }

        // Caller cut in (barge-in): drop what is left of this turn here and on the
        // phone (a non-Gemini tts_start clears its inject queue).
        let flush_now = play_head.flush_seq();
        if flush_now != flush_seen {
            flush_seen = flush_now;
            let mut dropped = buf.len() as u64;
            buf.clear();
            while let Ok(chunk) = dl_rx.try_recv() {
                dropped += chunk.len() as u64;
            }
            play_head.drop_unplayed(dropped);
            play_head.set_outbound(false);
            if outbound_on {
                set_gemini_tts_outbound(active_call, media_call_guard, false).await;
                let _ = send_gemini_media_json(
                    sink,
                    json!({"type":"tts_end","source":"gemini_live_tts"}),
                    "barge-in tts_end",
                    media_call_guard,
                )
                .await;
                outbound_on = false;
            }
            for t in ["tts_start", "tts_end"] {
                let _ = send_gemini_media_json(
                    sink,
                    json!({"type": t, "source": "barge_in"}),
                    "barge-in phone queue clear",
                    media_call_guard,
                )
                .await;
            }
            burst_left = 0;
            empty_ticks = 0;
            reply_buffered_at = None;
            // The phone dropped its queue; what its AudioTrack holds still plays.
            drop_unplayed_recording(active_call, media_call_guard, AMBIENCE_PHONE_BUFFER, true)
                .await;
            phone_tail = tokio::time::Instant::now() + AMBIENCE_PHONE_BUFFER;
            speech_tail = phone_tail;
            play_head.set_speech_tail(speech_tail);
            bed_since_speech = false;
            info!(
                "Gemini barge-in flush serial={serial} dropped_bytes={dropped} (~{} ms) played={total_played}",
                dropped * 1000 / (u64::from(sr) * 2).max(1)
            );
            continue;
        }

        // Pull all currently queued chunks without blocking.
        loop {
            match dl_rx.try_recv() {
                Ok(chunk) if !chunk.is_empty() => {
                    buf.extend_from_slice(&chunk);
                    empty_ticks = 0;
                }
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    // Drain remaining then exit after buffer plays out.
                    if buf.is_empty() {
                        play_head.set_outbound(false);
                        if outbound_on {
                            set_gemini_tts_outbound(active_call, media_call_guard, false).await;
                            let _ = send_gemini_media_json(
                                sink,
                                json!({"type":"tts_end","source":"gemini_live_tts"}),
                                "tts_end",
                                media_call_guard,
                            )
                            .await;
                            outbound_on = false;
                        }
                        info!(
                            "Gemini continuous downlink end serial={serial} played={total_played} turns={turns}"
                        );
                        return Ok(GeminiDeliveryStats {
                            bytes: total_played,
                            frames: delivered_frames,
                            turns,
                        });
                    }
                    break;
                }
            }
        }

        if buf.len() >= frame {
            if !outbound_on {
                if cushion && play_head.generating() && buf.len() < cushion_enough {
                    let since = *reply_buffered_at.get_or_insert_with(tokio::time::Instant::now);
                    if since.elapsed() < PLAYOUT_CUSHION {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        continue;
                    }
                }
                reply_buffered_at = None;
                outbound_on = true;
                turns += 1;
                burst_left = burst_cap;
                seg_bytes = 0;
                seg_late_ms = 0;
                info!(
                    "Gemini first_inject serial={serial} turn={turns} buf_bytes={}",
                    buf.len()
                );
                // Room noise still queued on the phone ahead of this reply: drop it
                // (a non-Gemini tts_start clears the phone queue) once the previous
                // AI audio has surely played out.
                if bed_since_speech
                    && tokio::time::Instant::now() > speech_tail + AMBIENCE_CUT_AFTER
                {
                    let queued_ms = phone_tail
                        .saturating_duration_since(tokio::time::Instant::now())
                        .as_millis();
                    let _ = send_gemini_media_json(
                        sink,
                        json!({"type": "tts_start", "source": "ambience_cut"}),
                        "ambience cut",
                        media_call_guard,
                    )
                    .await;
                    drop_unplayed_recording(active_call, media_call_guard, Duration::ZERO, false)
                        .await;
                    phone_tail = tokio::time::Instant::now();
                    info!(
                        "Gemini ambience serial={serial} cut queued room noise (~{queued_ms} ms) before turn={turns}"
                    );
                }
                bed_since_speech = false;
                if let Err(e) = send_gemini_media_json(
                    sink,
                    json!({
                        "type": "tts_start",
                        "sample_rate": sr,
                        "source": "gemini_live_tts",
                        "frame_ms": FRAME_MS,
                        "burst_ms": BURST_MS,
                    }),
                    "tts_start",
                    media_call_guard,
                )
                .await
                {
                    cancel.store(true, Ordering::Relaxed);
                    return Err(e.context("gemini media ws tts_start send"));
                }
                set_gemini_tts_outbound(active_call, media_call_guard, true).await;
            } else if ran_empty {
                seg_late_ms += tokio::time::Instant::now()
                    .saturating_duration_since(speech_tail)
                    .as_millis() as u64;
            }
            ran_empty = false;
            if burst_left == 0 {
                interval.tick().await;
            } else {
                burst_left = burst_left.saturating_sub(frame);
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut chunk: Vec<u8> = buf.drain(..frame).collect();
            if !media_call_guard.is_current() {
                break;
            }
            if let Some(a) = amb.as_mut() {
                a.mix_under(&mut chunk, amb_continuous);
            }
            let replies = play_head.replies_starting(frame as u64);
            if let Err(e) =
                deliver_gemini_media_binary(sink, active_call, chunk, "binary", media_call_guard)
                    .await
            {
                cancel.store(true, Ordering::Relaxed);
                return Err(e);
            }
            note_reply_starts(active_call, replies).await;
            phone_tail = phone_tail.max(tokio::time::Instant::now()) + frame_dur;
            speech_tail = phone_tail;
            play_head.set_speech_tail(speech_tail);
            play_head.dequeue(frame as u64);
            total_played += frame as u64;
            seg_bytes += frame as u64;
            delivered_frames += 1;
            let before = delivered_bytes.fetch_add(frame as u64, Ordering::Relaxed);
            if before == 0 {
                info!(
                    "Gemini first_delivery serial={serial} bytes={} frame={} turn={turns}",
                    frame, delivered_frames
                );
            }
            empty_ticks = 0;
        } else {
            ran_empty = true;
            // Not enough for a frame: wait briefly for more audio or end segment.
            tokio::select! {
                _ = interval.tick() => {
                    empty_ticks = empty_ticks.saturating_add(1);
                }
                chunk = dl_rx.recv() => {
                    match chunk {
                        Some(c) if !c.is_empty() => {
                            buf.extend_from_slice(&c);
                            empty_ticks = 0;
                        }
                        Some(_) => {}
                        None => {
                            // Channel closed — play remainder then exit.
                            if !buf.is_empty() {
                                // pad to even
                                if buf.len() % 2 == 1 {
                                    buf.push(0);
                                }
                                if !outbound_on {
                                    outbound_on = true;
                                    if let Err(e) = send_gemini_media_json(
                                        sink,
                                        json!({
                                            "type": "tts_start",
                                            "sample_rate": sr,
                                            "source": "gemini_live_tts",
                                        }),
                                        "tail tts_start",
                                        media_call_guard,
                                    )
                                    .await
                                    {
                                        cancel.store(true, Ordering::Relaxed);
                                        return Err(
                                            e.context("gemini media ws tail tts_start send")
                                        );
                                    }
                                    set_gemini_tts_outbound(
                                        active_call,
                                        media_call_guard,
                                        true,
                                    )
                                    .await;
                                }
                                while buf.len() >= frame {
                                    interval.tick().await;
                                    let mut chunk: Vec<u8> = buf.drain(..frame).collect();
                                    if !media_call_guard.is_current() {
                                        break;
                                    }
                                    if let Some(a) = amb.as_mut() {
                                        a.mix_under(&mut chunk, amb_continuous);
                                    }
                                    let replies = play_head.replies_starting(frame as u64);
                                    if let Err(e) = deliver_gemini_media_binary(
                                        sink,
                                        active_call,
                                        chunk.clone(),
                                        "tail binary",
                                        media_call_guard,
                                    )
                                    .await
                                    {
                                        cancel.store(true, Ordering::Relaxed);
                                        return Err(e);
                                    }
                                    note_reply_starts(active_call, replies).await;
                                    play_head.dequeue(frame as u64);
                                    total_played += frame as u64;
                                    delivered_frames += 1;
                                    let before = delivered_bytes
                                        .fetch_add(frame as u64, Ordering::Relaxed);
                                    if before == 0 {
                                        info!(
                                            "Gemini first_delivery serial={serial} bytes={} frame={} turn={turns}",
                                            frame, delivered_frames
                                        );
                                    }
                                }
                                if !buf.is_empty() {
                                    interval.tick().await;
                                    let mut last = std::mem::take(&mut buf);
                                    fade_out_s16le(&mut last);
                                    if !media_call_guard.is_current() {
                                        break;
                                    }
                                    if let Err(e) = deliver_gemini_media_binary(
                                        sink,
                                        active_call,
                                        last.clone(),
                                        "final partial binary",
                                        media_call_guard,
                                    )
                                    .await
                                    {
                                        cancel.store(true, Ordering::Relaxed);
                                        return Err(e);
                                    }
                                    play_head.dequeue(last.len() as u64);
                                    total_played += last.len() as u64;
                                    delivered_frames += 1;
                                    let before = delivered_bytes
                                        .fetch_add(last.len() as u64, Ordering::Relaxed);
                                    if before == 0 {
                                        info!(
                                            "Gemini first_delivery serial={serial} bytes={} frame={} turn={turns}",
                                            last.len(), delivered_frames
                                        );
                                    }
                                }
                            }
                            if outbound_on {
                                play_head.set_outbound(false);
                                set_gemini_tts_outbound(
                                    active_call,
                                    media_call_guard,
                                    false,
                                )
                                .await;
                                let _ = send_gemini_media_json(
                                    sink,
                                    json!({"type":"tts_end","source":"gemini_live_tts"}),
                                    "tail tts_end",
                                    media_call_guard,
                                )
                                .await;
                            }
                            info!(
                                "Gemini continuous downlink end serial={serial} played={total_played} turns={turns}"
                            );
                            return Ok(GeminiDeliveryStats {
                                bytes: total_played,
                                frames: delivered_frames,
                                turns,
                            });
                        }
                    }
                }
            }
            // The model is still streaming this reply: its audio comes in lumps
            // barely ahead of real time (gemini-3.8-live-extended-thinking), so a
            // quiet buffer here is a gap between lumps, not the end of the reply.
            let mid_reply = play_head.generating() && empty_ticks < MID_REPLY_MAX_EMPTY_TICKS;
            if outbound_on && buf.len() < frame && empty_ticks >= END_SEG_EMPTY_TICKS && mid_reply {
                // Same head burst for the next lump as a new segment would get.
                burst_left = burst_cap;
            } else if outbound_on && buf.len() < frame && empty_ticks >= END_SEG_EMPTY_TICKS {
                // Voice-following bed: let it fade out after the voice instead of
                // stopping dead (still inside the echo gate's window of our speech).
                if !amb_continuous {
                    if let Some(a) = amb.as_mut() {
                        while a.env() > 0.0 {
                            let pcm = a.bed_frame(frame, 0.0);
                            if deliver_gemini_media_binary(
                                sink,
                                active_call,
                                pcm,
                                "ambience fade",
                                media_call_guard,
                            )
                            .await
                            .is_err()
                            {
                                break;
                            }
                            phone_tail = phone_tail.max(tokio::time::Instant::now()) + frame_dur;
                        }
                    }
                }
                // End this spoken segment so phone uplink isn't treated as sidetone forever.
                play_head.set_outbound(false);
                set_gemini_tts_outbound(active_call, media_call_guard, false).await;
                let _ = send_gemini_media_json(
                    sink,
                    json!({"type":"tts_end","source":"gemini_live_tts"}),
                    "idle tts_end",
                    media_call_guard,
                )
                .await;
                outbound_on = false;
                empty_ticks = 0;
                // Keep tiny remainder for next segment (slack-drained).
                info!(
                    "Gemini reply played serial={serial} turn={turns} audio_ms={} late_ms={seg_late_ms} cushion={cushion}",
                    seg_bytes * 1000 / (u64::from(sr) * 2).max(1)
                );
                if seg_late_ms >= FRAME_MS && !cushion {
                    cushion = true;
                    info!(
                        "Gemini playout cushion on serial={serial} ({} ms): the model streams barely ahead of real time",
                        PLAYOUT_CUSHION.as_millis()
                    );
                }
            }
            // Echo-free phone: keep the room going through the pause, just ahead of
            // the phone's playout (a deeper cushion would delay the next reply).
            // Mid-reply only once the phone has run dry: room noise queued ahead
            // of the next lump would sit inside a word (every reply
            // of the thinking model had 40–80 ms holes on an echo-free phone).
            if amb_continuous && !amb_off_for_owner && buf.len() < frame {
                if let Some(a) = amb.as_mut() {
                    let lead = if mid_reply { Duration::ZERO } else { AMBIENCE_LEAD };
                    let mut sent = 0;
                    while sent < 4 && {
                        let ahead =
                            phone_tail.saturating_duration_since(tokio::time::Instant::now());
                        ahead.is_zero() || ahead < lead
                    } {
                        let pcm = a.bed_frame(frame, 1.0);
                        if deliver_gemini_media_bed(sink, active_call, pcm, media_call_guard)
                            .await
                            .is_err()
                        {
                            break;
                        }
                        phone_tail = phone_tail.max(tokio::time::Instant::now()) + frame_dur;
                        bed_since_speech = true;
                        sent += 1;
                    }
                }
            }
        }
    }

    if !buf.is_empty() {
        play_head.drop_unplayed(buf.len() as u64);
        info!(
            "Gemini continuous downlink cancel dropped serial={serial} unplayed={} played={total_played}"
        , buf.len());
        buf.clear();
    }
    play_head.set_outbound(false);
    if outbound_on {
        set_gemini_tts_outbound(active_call, media_call_guard, false).await;
        let _ = send_gemini_media_json(
            sink,
            json!({"type":"tts_end","source":"gemini_live_tts"}),
            "cancel tts_end",
            media_call_guard,
        )
        .await;
    }
    info!("Gemini continuous downlink cancel serial={serial} played={total_played} turns={turns}");
    Ok(GeminiDeliveryStats {
        bytes: total_played,
        frames: delivered_frames,
        turns,
    })
}

async fn send_tts_pcm(
    sink: &Arc<Mutex<futures_util::stream::SplitSink<WebSocket, Message>>>,
    state: &AppState,
    tts_pcm: &[u8],
    active_call: &ActiveCallSlot,
    source: &str,
    cancel: Option<&AtomicBool>,
) -> Result<()> {
    send_tts_pcm_guarded(sink, state, tts_pcm, active_call, source, cancel, None).await
}

async fn send_tts_pcm_guarded(
    sink: &Arc<Mutex<futures_util::stream::SplitSink<WebSocket, Message>>>,
    state: &AppState,
    tts_pcm: &[u8],
    active_call: &ActiveCallSlot,
    source: &str,
    cancel: Option<&AtomicBool>,
    media_call_guard: Option<&MediaCallGuard>,
) -> Result<()> {
    if media_call_guard
        .map(|guard| !guard.is_current())
        .unwrap_or(false)
    {
        return Ok(());
    }
    if tts_pcm.is_empty() {
        warn!("send_tts_pcm empty source={source}");
        return Ok(());
    }
    let pacing_started_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let t0 = tokio::time::Instant::now();
    // Stable reverse-USB: larger frames (fewer WS messages). 40 ms @ 16 kHz mono s16le = 1280 B.
    // Aggressive head-burst ~1s without per-frame wait so phone inject deeply prebuffers USB path.
    // Wall-clock pad after loop ensures return only after full playout duration (not early).
    const FRAME_MS: u64 = 40;
    const BURST_MS: u64 = 1000;
    let start = json!({
        "type": "tts_start",
        "sample_rate": state.settings.sample_rate,
        "source": source,
        "pcm_bytes": tts_pcm.len(),
        "frame_ms": FRAME_MS,
        "burst_ms": BURST_MS,
    });
    if let Some(guard) = media_call_guard {
        send_gemini_media_json(sink, start, "guarded tts_start", guard).await?;
    } else {
        send_json(sink, start).await?;
    }
    agent_dbg(
        "main.rs:send_tts_pcm",
        "tts_start",
        "F",
        json!({
            "source": source,
            "pcm_bytes": tts_pcm.len(),
            "sample_rate": state.settings.sample_rate,
            "frame_ms": FRAME_MS,
            "burst_ms": BURST_MS,
            "phase": "PlayPrompt",
            "pacing_started_ms": pacing_started_ms,
        }),
    );
    if let Some(guard) = media_call_guard {
        set_gemini_tts_outbound(active_call, guard, true).await;
    } else if let Some(c) = active_call.lock().await.as_mut() {
        c.set_tts_outbound_active(true);
    }
    let frame = (state.settings.sample_rate as usize * FRAME_MS as usize / 1000) * 2;
    let frame = frame.max(2);
    let burst_bytes =
        (state.settings.sample_rate as usize).saturating_mul(BURST_MS as usize) / 1000 * 2;
    let mut interval = tokio::time::interval(Duration::from_millis(FRAME_MS));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // First tick completes immediately for post-burst pacing.
    interval.tick().await;
    let mut sent = 0usize;
    let mut cancelled = false;
    let mut send_err: Option<anyhow::Error> = None;
    let mut burst_left = burst_bytes;
    let mut frame_i = 0usize;
    let mut logged_first_binary = false;
    for chunk in tts_pcm.chunks(frame) {
        if media_call_guard
            .map(|guard| !guard.is_current())
            .unwrap_or(false)
        {
            cancelled = true;
            break;
        }
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            cancelled = true;
            let mut faded = chunk.to_vec();
            fade_out_s16le(&mut faded);
            if burst_left == 0 {
                interval.tick().await;
            }
            if let Some(guard) = media_call_guard {
                if let Err(e) = deliver_gemini_media_binary(
                    sink,
                    active_call,
                    faded.clone(),
                    "guarded cancel fade",
                    guard,
                )
                .await
                {
                    send_err = Some(e);
                    break;
                }
            } else {
                let send_result = {
                    let mut s = sink.lock().await;
                    s.send(Message::Binary(faded.clone().into())).await
                };
                if let Err(e) = send_result {
                    send_err = Some(e.into());
                    break;
                }
            }
            if media_call_guard.is_none() {
                if let Some(c) = active_call.lock().await.as_mut() {
                    c.write_tts(&faded);
                }
            }
            sent += faded.len();
            break;
        }
        // Head burst: ship ASAP so inject queue prebuffers. Then realtime wall-clock.
        if burst_left == 0 {
            interval.tick().await;
        } else {
            burst_left = burst_left.saturating_sub(chunk.len());
            if frame_i > 0 && frame_i % 4 == 0 {
                tokio::task::yield_now().await;
            }
        }
        if media_call_guard
            .map(|guard| !guard.is_current())
            .unwrap_or(false)
        {
            cancelled = true;
            break;
        }
        if !logged_first_binary {
            info!(
                "first_ws_binary_to_device source={source} bytes={} send_tts_elapsed_ms={} (agent→client WS; bridge/phone after)",
                chunk.len(),
                t0.elapsed().as_millis()
            );
            logged_first_binary = true;
        }
        if let Some(guard) = media_call_guard {
            if let Err(e) = deliver_gemini_media_binary(
                sink,
                active_call,
                chunk.to_vec(),
                "guarded binary",
                guard,
            )
            .await
            {
                send_err = Some(e);
                break;
            }
        } else {
            let mut s = sink.lock().await;
            if let Err(e) = s.send(Message::Binary(chunk.to_vec().into())).await {
                send_err = Some(e.into());
                break;
            }
            drop(s);
        }
        if media_call_guard.is_none() {
            if let Some(c) = active_call.lock().await.as_mut() {
                c.write_tts(chunk);
            }
        }
        sent += chunk.len();
        frame_i += 1;
    }
    let still_current = if let Some(guard) = media_call_guard {
        set_gemini_tts_outbound(active_call, guard, false).await;
        guard.is_current()
    } else {
        if let Some(c) = active_call.lock().await.as_mut() {
            c.set_tts_outbound_active(false);
        }
        true
    };
    if let Some(e) = send_err {
        return Err(e);
    }
    if !still_current {
        return Ok(());
    }
    if let Some(guard) = media_call_guard {
        send_gemini_media_json(
            sink,
            json!({"type":"tts_end","source": source}),
            "guarded tts_end",
            guard,
        )
        .await?;
    } else {
        send_json(sink, json!({"type":"tts_end","source": source})).await?;
    }
    let secs = tts_pcm.len() as f64 / (state.settings.sample_rate as f64 * 2.0);
    if cancelled {
        info!(
            "TTS paced barge-in stop source={source} sent_bytes={sent}/{} (~{secs:.1}s full) frame_ms={FRAME_MS} burst_ms={BURST_MS}",
            tts_pcm.len()
        );
    } else {
        // Head burst finishes network-send ~BURST_MS early vs phone injector drain.
        // Sleep remaining wall-clock so callers (greet gate / hangup) never race mid-playout.
        let full_ms = (tts_pcm.len() as u64).saturating_mul(1000)
            / (state.settings.sample_rate.max(8000) as u64 * 2);
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        let pad_ms = full_ms.saturating_sub(elapsed_ms);
        if pad_ms > 0 {
            info!(
                "TTS wall-clock pad source={source} pad_ms={pad_ms} full_ms={full_ms} elapsed_ms={elapsed_ms} (phone still playing prebuf)"
            );
            tokio::time::sleep(Duration::from_millis(pad_ms)).await;
        }
        info!(
            "TTS paced done source={source} pcm_bytes={} (~{secs:.1}s) frame_ms={FRAME_MS} burst_ms={BURST_MS} wall_pad_ms={pad_ms}",
            tts_pcm.len()
        );
    }
    agent_dbg(
        "main.rs:send_tts_pcm",
        "tts_done",
        "D",
        json!({
            "source": source,
            "sent_bytes": sent,
            "total_bytes": tts_pcm.len(),
            "cancelled": cancelled,
            "frame_ms": FRAME_MS,
            "burst_ms": BURST_MS,
            "pacing_started_ms": pacing_started_ms,
            "pacing_elapsed_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0).saturating_sub(pacing_started_ms),
        }),
    );
    Ok(())
}

async fn handle_utterance(
    sink: &Arc<Mutex<futures_util::stream::SplitSink<WebSocket, Message>>>,
    state: &AppState,
    pcm: &[u8],
    history: &mut Vec<ChatMessage>,
    sample_rate: u32,
    active_call: &ActiveCallSlot,
) -> Result<()> {
    let transcript = transcribe_pcm16(&state.http, &state.settings, pcm, sample_rate).await?;
    send_json(sink, json!({"type":"transcript","text": transcript})).await?;
    if transcript.is_empty() {
        return Ok(());
    }
    let reply = chat(&state.http, &state.settings, &transcript, history).await?;
    history.push(ChatMessage {
        role: "user".into(),
        content: transcript,
    });
    history.push(ChatMessage {
        role: "assistant".into(),
        content: reply.clone(),
    });
    send_json(sink, json!({"type":"reply_text","text": reply})).await?;
    if reply.is_empty() {
        return Ok(());
    }
    let tts_pcm = synthesize_piper(&state.http, &state.settings, &reply).await;
    send_tts_pcm(sink, state, &tts_pcm, active_call, "piper_llm", None).await
}

async fn send_json(
    sink: &Arc<Mutex<futures_util::stream::SplitSink<WebSocket, Message>>>,
    payload: Value,
) -> Result<()> {
    let text = serde_json::to_string(&payload)?;
    let mut s = sink.lock().await;
    s.send(Message::Text(text.into())).await?;
    Ok(())
}

#[cfg(test)]
mod ring_prewarm_tests {
    use super::*;

    fn entry(
        caller: &str,
        session: tokio::task::JoinHandle<anyhow::Result<gemini_live::SessionEndReason>>,
    ) -> (RingPrewarm, Arc<AtomicBool>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (up_tx, _up_rx) = tokio::sync::mpsc::unbounded_channel();
        let (_dl_tx, dl_rx) = tokio::sync::mpsc::unbounded_channel();
        let pw = RingPrewarm {
            id: 0,
            caller_id: caller.to_string(),
            sample_rate: 16_000,
            started: tokio::time::Instant::now(),
            core: GeminiSessionCore {
                session,
                dl_rx,
                media_guard: Arc::new(std::sync::OnceLock::new()),
                force_hangup: Arc::new(AtomicBool::new(false)),
                delivered_bytes: Arc::new(AtomicU64::new(0)),
                play_head: gemini_live::DownlinkPlayHead::new(),
                stall_engaged: Arc::new(AtomicBool::new(false)),
                stall_judgement: Default::default(),
                urgent_reason: Default::default(),
                urgent_call: None,
                scam_defence: true,
                barge_in: Arc::new(AtomicBool::new(false)),
                appointments: None,
                caller: Arc::new(std::sync::Mutex::new(caller.to_string())),
            },
            up_tx,
            cancel: cancel.clone(),
            transcript: Arc::new(std::sync::Mutex::new(String::new())),
            audio_open: Arc::new(AtomicBool::new(false)),
            audio_opened_at: Arc::new(std::sync::Mutex::new(None)),
            setup_ready: Arc::new(AtomicBool::new(false)),
            connect_failed: Arc::new(AtomicBool::new(false)),
            cfg: GeminiRetryCfg {
                api_key: String::new(),
                model: String::new(),
                system: String::new(),
                voice_name: String::new(),
                caller_id: caller.to_string(),
                lang: usual(),
            },
            plan: plan_of(usual()),
            persona: true,
            goodbye_hangup_delay_ms: 1_000,
            snap: call_snap::for_this_call(),
        };
        (pw, cancel)
    }

    /// A Taiwanese call's languages: the setting's opening, the usual hints.
    fn usual() -> gemini_live::CallLangPlan {
        gemini_live::CallLangPlan {
            opening: None,
            caller_stt: Some(vec!["zh-TW", "en-US"]),
            ..Default::default()
        }
    }

    /// A set-up with these languages, no carrier-prompt hold, appointments off.
    fn plan_of(lang: gemini_live::CallLangPlan) -> CallerPlan {
        CallerPlan {
            lang,
            intl_hold: false,
            appointments: false,
            calendar: None,
            changes: false,
            contact: None,
        }
    }

    /// Traditional Chinese, Taiwan's calling code.
    fn tw_settings() -> RuntimeSettings {
        let mut rt = RuntimeSettings::from_base(&Settings::from_env());
        rt.language = "zh-TW".into();
        rt.country_code = "886".into();
        rt.sim_languages = Default::default();
        rt.appointment_mode = "off".into();
        rt
    }

    fn live() -> tokio::task::JoinHandle<anyhow::Result<gemini_live::SessionEndReason>> {
        tokio::spawn(std::future::pending())
    }

    #[test]
    fn ringing_caller_matches_across_formats() {
        assert!(same_ringing_caller("0900111222", "0900111222"));
        assert!(same_ringing_caller("+886900111222", "0900-111-222"));
        assert!(same_ringing_caller("", "0900111222"));
        assert!(same_ringing_caller("0900111222", ""));
        assert!(!same_ringing_caller("0912345678", "0900111222"));
        assert!(!same_ringing_caller("110", "119"));
    }

    #[tokio::test]
    async fn pickup_takes_the_ringing_call_only() {
        let reg = RingPrewarmRegistry::default();
        let (pw, cancel) = entry("+886900111222", live());
        reg.insert("pixel-1", pw);
        assert_eq!(reg.pending(), 1);
        let got = reg
            .take("pixel-1", "0900111222", 16_000, &plan_of(usual()))
            .expect("same call");
        assert!(!cancel.load(Ordering::Relaxed));
        assert_eq!(reg.pending(), 0);
        drop(got);

        // A stale number at ring time (call-log fallback) is still this phone's
        // ringing call; another sample rate is not usable.
        let (pw, cancel) = entry("0912345678", live());
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0900111222", 16_000, &plan_of(usual())).is_some());
        assert!(!cancel.load(Ordering::Relaxed));
        let (pw, cancel) = entry("0912345678", live());
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0912345678", 8_000, &plan_of(usual())).is_none());
        assert!(cancel.load(Ordering::Relaxed));

        // A session that already ended is never handed over.
        let done = tokio::spawn(async { Ok(gemini_live::SessionEndReason::Cancelled) });
        while !done.is_finished() {
            tokio::task::yield_now().await;
        }
        let (pw, _) = entry("0912345678", done);
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0912345678", 16_000, &plan_of(usual())).is_none());
    }

    #[tokio::test]
    async fn pickup_drops_a_session_set_up_for_other_languages() {
        // Rang without the SIM (guessed Taiwanese); the hello says a US SIM set to
        // English: the held 「喂？」 and its speech-to-text hints are the wrong ones.
        let reg = RingPrewarmRegistry::default();
        let (pw, cancel) = entry("2025550143", live());
        reg.insert("pixel-1", pw);
        let us = gemini_live::CallLangPlan {
            opening: Some(locale::Lang::En),
            caller_stt: Some(vec!["en-US", "zh-TW"]),
            ..Default::default()
        };
        assert!(reg.take("pixel-1", "2025550143", 16_000, &plan_of(us)).is_none());
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(reg.pending(), 0);
        // Same opening, other hints: not handed over either.
        let (pw, cancel) = entry("+12025550143", live());
        reg.insert("pixel-1", pw);
        let auto = gemini_live::CallLangPlan { opening: None, caller_stt: None, ..Default::default() };
        assert!(reg.take("pixel-1", "+12025550143", 16_000, &plan_of(auto)).is_none());
        assert!(cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn a_sims_own_number_gets_its_whole_prompt_in_the_sims_language() {
        // Taiwanese setup with a US SIM set to English (setting sim_languages).
        let mut rt = tw_settings();
        rt.gemini_persona_mode = true;
        rt.owner_name = "林先生".into();
        rt.sim_languages = [("us".to_string(), crate::settings_store::SimLang::main("en"))].into_iter().collect();
        let en_guard = crate::prompts::pack(locale::Lang::En).injection_guard.clone();
        let tw_guard = crate::prompts::pack(locale::Lang::ZhTw).injection_guard.clone();
        // A US number on the US SIM: English prompt, stalling prompt and guard.
        let us = caller_plan(&rt, "(202) 555-0143", Some("us"));
        assert_eq!(us.lang.prompt_lang, Some(locale::Lang::En));
        let p = rt.gemini_system_prompt_for_call_in(us.lang.prompt_lang);
        assert!(p.contains(en_guard.trim()) && !p.contains(tw_guard.trim()), "{p}");
        let stall = rt.persona_stall_system_prompt_in(us.lang.prompt_lang);
        assert!(stall.contains(en_guard.trim()) && !stall.contains(tw_guard.trim()), "{stall}");
        // A Taiwanese number on the Taiwan SIM: unchanged, Chinese throughout.
        let tw = caller_plan(&rt, "0912345678", Some("tw"));
        assert_eq!(tw.lang.prompt_lang, None);
        assert_eq!(rt.gemini_system_prompt_for_call_in(tw.lang.prompt_lang), rt.gemini_system_prompt_for_call());
        assert!(rt.gemini_system_prompt_for_call().contains(tw_guard.trim()));
        assert_eq!(rt.persona_stall_system_prompt_in(None), rt.persona_stall_system_prompt());
        // A Taiwanese number on the US SIM is not the SIM's own: the setting's prompt.
        assert_eq!(caller_plan(&rt, "+886912345678", Some("us")).lang.prompt_lang, None);
    }

    #[test]
    fn a_ring_without_the_sim_serves_the_local_call_it_picks_up() {
        // The SIM was not known while it rang (no earlier call): a local number plans
        // the same session either way, so the held 「喂？」 is used.
        let rt = tw_settings();
        let rang = caller_plan(&rt, "0912345678", None);
        let picked = caller_plan(&rt, "0912345678", Some("tw"));
        assert_eq!((rang.lang.sim_local, picked.lang.sim_local), (None, Some(true)));
        assert_eq!(rang.lang, picked.lang);
    }

    #[tokio::test]
    async fn a_hidden_number_keeps_the_ring_session() {
        let rt = tw_settings();
        let reg = RingPrewarmRegistry::default();
        // Rang and picked up with a hidden number: both wait for the carrier's
        // warning, so the ring's session is adopted.
        let hidden = caller_plan(&rt, "unknown", Some("tw"));
        assert!(hidden.intl_hold);
        let (mut pw, cancel) = entry("", live());
        pw.plan = caller_plan(&rt, "", Some("tw"));
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "unknown", 16_000, &hidden).is_some());
        assert!(!cancel.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn pickup_decides_again_with_the_hellos_number() {
        let rt = tw_settings();
        let reg = RingPrewarmRegistry::default();
        // It rang with the previous call's number (call-log fallback); the hello has
        // the real one, from abroad: the carrier's international-call warning and
        // the opening language were decided for the wrong number.
        let rang = caller_plan(&rt, "0912345678", Some("tw"));
        let picked = caller_plan(&rt, "+12025550143", Some("tw"));
        assert!(!rang.intl_hold && picked.intl_hold);
        assert_ne!(rang.lang, picked.lang);
        let (mut pw, cancel) = entry("0912345678", live());
        pw.plan = rang;
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "+12025550143", 16_000, &picked).is_none());
        assert!(cancel.load(Ordering::Relaxed));
        // Only the carrier prompt differs (both numbers foreign to the SIM, same
        // language): not handed over either.
        let mut held = caller_plan(&rt, "+12025550143", Some("tw"));
        held.intl_hold = false;
        let (mut pw, cancel) = entry("+12025550143", live());
        pw.plan = held;
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "+12025550143", 16_000, &picked).is_none());
        assert!(cancel.load(Ordering::Relaxed));

        // Rang without a number, picked up with a local one: the same set-up, so
        // the session is adopted and reads the hello's number from then on.
        let local = caller_plan(&rt, "0922222222", Some("tw"));
        let hidden = caller_plan(&rt, "", Some("tw"));
        // A hidden number waits for the carrier's warning, a local one does not;
        // the session decides again with the number it has at pickup.
        assert!(hidden.intl_hold && !local.intl_hold);
        assert_eq!(hidden.lang, local.lang);
        let (mut pw, cancel) = entry("", live());
        pw.plan = hidden.clone();
        reg.insert("pixel-1", pw);
        let mut got = reg
            .take("pixel-1", "0922222222", 16_000, &local)
            .expect("same set-up");
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(take_hello_caller(&got.core, &mut got.cfg, " 0922222222 "));
        assert_eq!(got.cfg.caller_id, "0922222222");
        assert_eq!(*got.core.caller.lock().unwrap(), "0922222222");
        // An empty hello number keeps the one it has.
        assert!(!take_hello_caller(&got.core, &mut got.cfg, ""));
        assert_eq!(got.cfg.caller_id, "0922222222");

        // Appointments on: the session is bound to the number it rang with, so
        // another number at pickup starts a fresh one; the same number does not.
        let mut rt = rt;
        rt.appointment_mode = "confirm".into();
        let booked = caller_plan(&rt, "0922222222", Some("tw"));
        assert!(booked.appointments);
        let (mut pw, cancel) = entry("0912345678", live());
        pw.plan = caller_plan(&rt, "0912345678", Some("tw"));
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0922222222", 16_000, &booked).is_none());
        assert!(cancel.load(Ordering::Relaxed));
        let (mut pw, _) = entry("0922222222", live());
        pw.plan = booked.clone();
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0922222222", 16_000, &booked).is_some());
    }

    #[tokio::test]
    async fn pickup_drops_a_session_set_up_for_another_contact() {
        let reg = RingPrewarmRegistry::default();
        let named = |id: Option<&str>| CallerPlan { contact: id.map(str::to_string), ..plan_of(usual()) };
        // Rang with one contact's number, picked up with another's, or one that is
        // no contact (or the other way round): the held prompt names the wrong person.
        for (rang, picked) in [(Some("a"), Some("b")), (Some("a"), None), (None, Some("b"))] {
            let (mut pw, cancel) = entry("0912345678", live());
            pw.plan = named(rang);
            reg.insert("pixel-1", pw);
            assert!(reg.take("pixel-1", "0922222222", 16_000, &named(picked)).is_none(), "{rang:?} {picked:?}");
            assert!(cancel.load(Ordering::Relaxed));
        }
        // The same contact (its number written another way): adopted.
        let (mut pw, cancel) = entry("+886912345678", live());
        pw.plan = named(Some("a"));
        reg.insert("pixel-1", pw);
        assert!(reg.take("pixel-1", "0912345678", 16_000, &named(Some("a"))).is_some());
        assert!(!cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn a_calendar_call_gets_the_calendar_prompt() {
        let rt = tw_settings();
        for lang in [locale::Lang::ZhTw, locale::Lang::En, locale::Lang::Ja, locale::Lang::De] {
            let off = call_prompt(&rt, Some(lang), false);
            assert_eq!(off, rt.gemini_system_prompt_for_call_in(Some(lang)), "{lang:?}");
            assert_ne!(off, call_prompt(&rt, Some(lang), true), "{lang:?}");
        }
        let on = call_prompt(&rt, Some(locale::Lang::En), true);
        assert!(!on.contains("You cannot look anything up"), "{on}");
    }

    #[tokio::test]
    async fn pickup_drops_a_session_set_up_for_another_way_with_the_calendar() {
        use appointments::Accept;
        use phone_calendar::Capability;
        let mut rt = tw_settings();
        rt.appointment_mode = "confirm".into();
        rt.appointment_calendar = true;
        rt.appointment_accept = "direct".into();
        let plan = |rt: &RuntimeSettings, phone| {
            let mut plan = caller_plan(rt, "0912345678", Some("tw"));
            plan.calendar = appointments::calendar_accept(rt, phone);
            plan
        };
        let rang = plan(&rt, Some(Capability::ReadWrite));
        assert_eq!(rang.calendar, Some(Accept::Direct));
        let mut off = rt.clone();
        off.appointment_calendar = false;
        let mut hold = rt.clone();
        hold.appointment_accept = "hold".into();
        let reg = RingPrewarmRegistry::default();
        for (picked, adopted) in [
            (plan(&rt, Some(Capability::ReadWrite)), true),
            (plan(&off, Some(Capability::ReadWrite)), false),
            (plan(&hold, Some(Capability::ReadWrite)), false),
            (plan(&rt, Some(Capability::ReadOnly)), false),
            (plan(&rt, Some(Capability::NoAccess)), false),
            (plan(&rt, None), false),
        ] {
            let (mut pw, cancel) = entry("0912345678", live());
            pw.plan = rang.clone();
            reg.insert("pixel-1", pw);
            assert_eq!(reg.take("pixel-1", "0912345678", 16_000, &picked).is_some(), adopted, "{:?}", picked.calendar);
            assert_eq!(cancel.load(Ordering::Relaxed), !adopted);
        }
    }

    /// The caller's appointment came or went, or the owner turned the switch,
    /// between the ring and the pickup: the session declared other functions.
    #[tokio::test]
    async fn pickup_drops_a_session_set_up_for_other_changes() {
        let may = |changes: bool| CallerPlan { changes, appointments: true, ..plan_of(usual()) };
        for (rang, picked) in [(true, true), (false, false), (true, false), (false, true)] {
            let reg = RingPrewarmRegistry::default();
            let (mut pw, cancel) = entry("0912345678", live());
            pw.plan = may(rang);
            reg.insert("pixel-1", pw);
            assert_eq!(reg.take("pixel-1", "0912345678", 16_000, &may(picked)).is_some(), rang == picked, "{rang} {picked}");
            assert_eq!(cancel.load(Ordering::Relaxed), rang != picked);
        }
    }

    #[tokio::test]
    async fn new_ring_replaces_and_expiry_only_drops_its_own_entry() {
        let reg = RingPrewarmRegistry::default();
        let (first, first_cancel) = entry("0912345678", live());
        let first_id = reg.insert("pixel-1", first);
        let (second, second_cancel) = entry("0900111222", live());
        let second_id = reg.insert("pixel-1", second);
        assert!(first_cancel.load(Ordering::Relaxed));
        assert_ne!(first_id, second_id);
        // The first ring's expiry timer must not drop the second ring.
        reg.cancel("pixel-1", Some(first_id), "not answered");
        assert_eq!(reg.pending(), 1);
        assert!(!second_cancel.load(Ordering::Relaxed));
        // incoming_cancel (caller hung up while it rang).
        reg.cancel("pixel-1", None, "call ended before pickup");
        assert_eq!(reg.pending(), 0);
        assert!(second_cancel.load(Ordering::Relaxed));
    }
}

#[cfg(test)]
mod unknown_caller_tests {
    use super::{
        canonical_device_serial, cid_route_after_wait, cid_route_on_hello,
        extract_caller_id_from_msg, is_immediate_hidden_caller, is_isolated_screening_serial,
        call_sim_country, is_unknown_or_hidden_caller, note_call_sim_country, note_call_sim_in,
        sim_country_from_msg, summary_end_hint, CidRoute, MediaCallGuard, MediaPlayGate,
        MediaPlayKind, RejectPending, EMPTY_CID_WAIT, GEMINI_MEDIA_SEND_TIMEOUT,
        REJECT_PENDING_TTL,
    };
    use serde_json::json;
    use std::time::Duration;

    #[tokio::test]
    async fn media_call_guard_invalidates_older_generations() {
        let inactive = MediaCallGuard::inactive();
        assert!(!inactive.is_current());

        let first = inactive.next().await;
        assert!(first.is_current());

        let second = first.next().await;
        assert!(!first.is_current());
        assert!(second.is_current());

        second.invalidate().await;
        assert!(!second.is_current());
    }

    #[tokio::test]
    async fn media_call_generation_waits_for_inflight_side_effect_lease() {
        let first = MediaCallGuard::inactive().next().await;
        let read_lease = first.lease_current().await.expect("current lease");
        let old = first.clone();
        let next = tokio::spawn(async move { old.next().await });

        tokio::task::yield_now().await;
        assert!(!next.is_finished());
        drop(read_lease);

        let second = tokio::time::timeout(Duration::from_secs(1), next)
            .await
            .expect("generation writer unblocked")
            .expect("generation task");
        assert!(!first.is_current());
        assert!(second.is_current());
    }

    #[test]
    fn gemini_media_send_timeout_is_bounded() {
        assert_eq!(GEMINI_MEDIA_SEND_TIMEOUT, Duration::from_secs(2));
    }

    #[test]
    fn unknown_cid_patterns() {
        assert!(is_unknown_or_hidden_caller(""));
        assert!(is_unknown_or_hidden_caller("   "));
        assert!(is_unknown_or_hidden_caller("unknown"));
        assert!(is_unknown_or_hidden_caller("Unknown"));
        assert!(is_unknown_or_hidden_caller("PRIVATE"));
        assert!(is_unknown_or_hidden_caller("hidden"));
        assert!(is_unknown_or_hidden_caller("anonymous"));
        assert!(is_unknown_or_hidden_caller("withheld"));
        assert!(is_unknown_or_hidden_caller("Private Number"));
        assert!(is_unknown_or_hidden_caller("number withheld"));
        assert!(is_unknown_or_hidden_caller("未知"));
        assert!(is_unknown_or_hidden_caller("保密"));
        assert!(is_unknown_or_hidden_caller("***"));
        assert!(!is_unknown_or_hidden_caller("+886912345678"));
        assert!(!is_unknown_or_hidden_caller("0912345678"));
        assert!(!is_unknown_or_hidden_caller("021234567"));
    }

    #[test]
    fn empty_cid_is_not_immediate_hidden() {
        assert!(!is_immediate_hidden_caller(""));
        assert!(!is_immediate_hidden_caller("   "));
        assert_eq!(cid_route_on_hello("pixel-10111", "", false, false), CidRoute::Wait);
        assert_eq!(cid_route_on_hello("pixel-10111", "   ", false, false), CidRoute::Wait);
        assert!(EMPTY_CID_WAIT >= Duration::from_millis(500));
        assert!(EMPTY_CID_WAIT <= Duration::from_secs(3));
    }

    #[test]
    fn visible_msisdn_never_hidden() {
        assert!(!is_unknown_or_hidden_caller("0912345678"));
        assert!(!is_immediate_hidden_caller("0912345678"));
        assert!(!is_unknown_or_hidden_caller("+886912345678"));
        for answer_unknown in [false, true] {
            assert_eq!(
                cid_route_on_hello("pixel-10111", "0912345678", answer_unknown, false),
                CidRoute::Greet
            );
            assert_eq!(
                cid_route_on_hello("pixel-10111", "+886912345678", answer_unknown, false),
                CidRoute::Greet
            );
            assert_eq!(
                cid_route_after_wait("0912345678", answer_unknown, false),
                CidRoute::Greet
            );
        }
    }

    #[test]
    fn reject_list_hangs_up_before_anything_else() {
        // A blocked number is hung up on at once, whatever the hidden-number setting.
        for answer_unknown in [false, true] {
            assert_eq!(
                cid_route_on_hello("pixel-10133", "0255501234", answer_unknown, true),
                CidRoute::RejectList
            );
            assert_eq!(
                cid_route_after_wait("0255501234", answer_unknown, true),
                CidRoute::RejectList
            );
        }
        // The work-profile twin never plays anything, listed or not.
        assert_eq!(
            cid_route_on_hello("pixel-1010111", "0255501234", false, true),
            CidRoute::IgnoreIsolated
        );
        // What rang on the list still counts at pickup, once and only for a while.
        let p = RejectPending::default();
        p.mark("pixel-10133", "0255501234");
        let ring = p.take("pixel-10133").expect("marked");
        assert_eq!(ring.caller, "0255501234");
        assert!(!ring.declined && ring.record_id.is_none());
        assert_eq!(p.take("pixel-10133"), None);
        assert_eq!(p.take("pixel-10111"), None);
        assert!(REJECT_PENDING_TTL >= Duration::from_secs(10));
        // The record says why there was no AI.
        assert!(summary_end_hint(&["reject_list".to_string()], None).contains("黑名單"));
        // An urgent call that went to the owner is never written up as a stalled sales call.
        let urgent = |evs: &[&str]| summary_end_hint(&evs.iter().map(|e| e.to_string()).collect::<Vec<_>>(), None);
        let missed = urgent(&["whitelist_urgent_transfer", "whitelist_urgent_call_failed", "whitelist_urgent_call_failed:no_answer"]);
        assert!(missed.contains("沒接通") && missed.contains("盡快回電") && !missed.contains("陪他聊"), "{missed}");
        // Not dialed for words only scammers say: never written up as the owner not answering.
        let scam = urgent(&["whitelist_urgent_transfer", "whitelist_urgent_call_failed", "whitelist_urgent_call_failed:scam_words"]);
        assert!(scam.contains("詐騙") && scam.contains("沒有打給主人") && !scam.contains("沒接通"), "{scam}");
        assert!(urgent(&["whitelist_urgent_transfer", "whitelist_urgent_call_merged"]).contains("直接跟來電者通話"));
        assert!(urgent(&["whitelist_urgent_transfer"]).contains("盡快回電"));
    }

    #[test]
    fn answer_unknown_setting_greets_hidden_and_empty_cid() {
        // Hidden numbers are answered like any other call.
        for caller in ["", "   ", "unknown", "PRIVATE", "hidden", "保密", "withheld", "***"] {
            assert_eq!(
                cid_route_on_hello("pixel-10111", caller, true, false),
                CidRoute::Greet,
                "caller={caller:?}"
            );
            assert_eq!(
                cid_route_after_wait(caller, true, false),
                CidRoute::Greet,
                "caller={caller:?}"
            );
        }
        // Work-profile twin stays parked even with the setting on.
        assert_eq!(
            cid_route_on_hello("pixel-1010111", "", true, false),
            CidRoute::IgnoreIsolated
        );
    }

    #[test]
    fn explicit_hidden_tokens_still_immediate_reject() {
        for token in ["unknown", "private", "hidden", "保密", "PRIVATE", "withheld"] {
            assert!(
                is_immediate_hidden_caller(token),
                "token={token} should reject immediately"
            );
            assert_eq!(
                cid_route_on_hello("pixel-10111", token, false, false),
                CidRoute::Reject,
                "token={token}"
            );
        }
    }

    #[test]
    fn after_wait_empty_rejects_without_greet() {
        assert_eq!(cid_route_after_wait("", false, false), CidRoute::Reject);
        assert_eq!(cid_route_after_wait("   ", false, false), CidRoute::Reject);
        assert_eq!(cid_route_after_wait("unknown", false, false), CidRoute::Reject);
        assert_ne!(cid_route_after_wait("", false, false), CidRoute::Greet);
    }

    #[test]
    fn isolated_screening_serial_is_ignored_for_ivr() {
        assert!(is_isolated_screening_serial("pixel-1010111"));
        assert!(is_isolated_screening_serial("pixel-1010122"));
        assert!(!is_isolated_screening_serial("pixel-10111"));
        assert!(!is_isolated_screening_serial("pixel-10122"));
        assert!(!is_isolated_screening_serial("pixel-10103"));
        assert_eq!(
            cid_route_on_hello("pixel-1010111", "0912345678", false, false),
            CidRoute::IgnoreIsolated
        );
        assert_eq!(
            cid_route_on_hello("pixel-1010111", "", false, false),
            CidRoute::IgnoreIsolated
        );
        assert_eq!(
            cid_route_on_hello("pixel-1010111", "hidden", false, false),
            CidRoute::IgnoreIsolated
        );
        assert_eq!(canonical_device_serial("pixel-1010111"), "pixel-10111");
        assert_eq!(canonical_device_serial("pixel-10111"), "pixel-10111");
    }

    #[tokio::test]
    async fn media_play_gate_reject_preempts_twin_greet() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let gate = MediaPlayGate::default();
        let greet_cancel = Arc::new(AtomicBool::new(false));
        let reject_cancel = Arc::new(AtomicBool::new(false));
        assert!(
            gate.claim("pixel-10111", MediaPlayKind::Greet, &greet_cancel)
                .await
        );
        assert!(
            !gate
                .claim("pixel-1010111", MediaPlayKind::Greet, &greet_cancel)
                .await,
            "twin serial must not start a second greet"
        );
        assert!(
            gate.claim("pixel-1010111", MediaPlayKind::Reject, &reject_cancel)
                .await
        );
        assert!(greet_cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn extract_from_json() {
        let v = json!({"type":"hello","caller_id":"unknown"});
        assert_eq!(extract_caller_id_from_msg(&v).as_deref(), Some("unknown"));
        let v2 = json!({"type":"hello","from":"+886900000000"});
        assert_eq!(
            extract_caller_id_from_msg(&v2).as_deref(),
            Some("+886900000000")
        );
        let v3 = json!({"type":"hello"});
        assert!(extract_caller_id_from_msg(&v3).is_none());
    }

    #[test]
    fn sim_country_field() {
        // Older phone app: no field, nothing known.
        assert_eq!(sim_country_from_msg(&json!({"type":"incoming"})), None);
        assert_eq!(
            sim_country_from_msg(&json!({"type":"incoming","sim_country":" US "})),
            Some("us".to_string())
        );
        // Sent but unreadable: the SIM is unknown for this call.
        assert_eq!(sim_country_from_msg(&json!({"type":"hello","sim_country":""})), None);
        assert_eq!(sim_country_from_msg(&json!({"type":"hello","sim_country":"usa"})), None);
        assert_eq!(sim_country_from_msg(&json!({"type":"hello","sim_country":7})), None);
    }

    #[test]
    fn sim_country_does_not_outlive_its_call() {
        let serial = "TESTSIM0001";
        note_call_sim_country(serial, &json!({"type":"incoming","sim_country":"us"}));
        assert_eq!(call_sim_country(serial).as_deref(), Some("us"));
        note_call_sim_country(serial, &json!({"type":"hello","sim_country":"tw"}));
        assert_eq!(call_sim_country(serial).as_deref(), Some("tw"));
        // The next call from an app that does not send the field: unknown again.
        note_call_sim_country(serial, &json!({"type":"incoming"}));
        assert_eq!(call_sim_country(serial), None);
        // The phone's last reported SIM stays known apart (the ring prewarm's guess).
        assert_eq!(crate::phone_region::last_sim(serial).as_deref(), Some("tw"));
    }

    #[test]
    fn a_blocked_number_reads_as_dialled_on_the_sim_that_rings() {
        use super::{reject_listed_on_line, reject_reason_on_line};
        let serial = "TESTSIMREJ01";
        let mut rt = crate::settings_store::RuntimeSettings::from_base(&crate::config::Settings::from_env());
        rt.country_code = "886".into();
        rt.reject_numbers = vec![crate::settings_store::RejectEntry {
            number: "+81 3 1234 5678".into(),
            reason: "営業".into(),
        }];
        // A Japanese SIM rings: the national form is that Japanese number.
        note_call_sim_country(serial, &json!({"type":"incoming","sim_country":"jp"}));
        assert!(reject_listed_on_line(&rt, "03-1234-5678", serial));
        assert_eq!(reject_reason_on_line(&rt, "0312345678", serial).as_deref(), Some("営業"));
        assert!(!reject_listed_on_line(&rt, "03-1234-5679", serial));
        // The same digits on the Taiwan SIM are a Taiwanese number: not blocked.
        note_call_sim_country(serial, &json!({"type":"incoming","sim_country":"tw"}));
        assert!(!reject_listed_on_line(&rt, "03-1234-5678", serial));
        assert_eq!(reject_reason_on_line(&rt, "0312345678", serial), None);
        // The full number is blocked on any SIM.
        assert!(reject_listed_on_line(&rt, "+81312345678", serial));
        note_call_sim_country(serial, &json!({"type":"incoming"}));
    }

    /// Settings store in its own directory, the same constructor the HTTP tests
    /// use (`SettingsStore::load`). Secret fields from the environment are
    /// cleared so loading cannot write them down.
    fn isolated_settings(
        root: &std::path::Path,
    ) -> std::sync::Arc<crate::settings_store::SettingsStore> {
        let mut base = crate::config::Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.telegram_bot_token.clear();
        base.telegram_chat_id.clear();
        base.summary_api_key.clear();
        base.summary_api_key_old_env = false;
        base.openrouter_api_key.clear();
        base.calls_ui_token.clear();
        base.notify_gateway_url.clear();
        base.notify_webhook_url.clear();
        base.device_token.clear();
        base.gemini_api_key = Default::default();
        base.trtc_secret_key = Default::default();
        base.trtc_secret_id = Default::default();
        base.trtc_cloud_secret_key = Default::default();
        base.trtc_llm_config = Default::default();
        base.trtc_tts_config = Default::default();
        crate::settings_store::SettingsStore::load(base)
    }

    /// A phone that reports its SIM only after start-up: the country the call
    /// helpers read (`locale::country_code`) must catch up through the same
    /// settings-store refresh the two call entries use. Traditional Chinese
    /// stays 886. A saved country code, then a home country, keep their priority.
    #[test]
    fn country_code_follows_a_late_sim() {
        const CHILD_ROOT: &str = "BAGEO_LATE_SIM_TEST_ROOT";
        let Some(root) = std::env::var_os(CHILD_ROOT) else {
            let root = std::env::temp_dir().join(format!("bageo-late-sim-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&root).expect("temp settings dir");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "unknown_caller_tests::country_code_follows_a_late_sim", "--nocapture"])
                .env(CHILD_ROOT, &root)
                .output();
            let _ = std::fs::remove_dir_all(&root);
            let result = result.expect("run the late-SIM test in an isolated process");
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr),
            );
            return;
        };
        let root = std::path::PathBuf::from(root);
        let phone = "p6-late-sim";
        let store = isolated_settings(&root);
        let langs = ["en", "ja", "es", "ar", "he", "zh-TW"];
        let sims = ["us", "jp", "mx", "eg", "il"];
        for lang in langs {
            for sim in sims {
                store
                    .apply_patch(&json!({
                        "language": lang,
                        "home_country": "",
                        "country_code": "",
                    }))
                    .expect("settings");
                // What start-up already did. A later SIM must go through
                // the call entry, not a second calculation.
                store.snapshot().apply_globals();
                note_call_sim_in(
                    &store,
                    phone,
                    &json!({"type": "incoming", "sim_country": sim}),
                );
                let locale_cc = crate::locale::country_code();
                let effective = store.snapshot().effective_country_code();
                assert_eq!(
                    locale_cc, effective,
                    "language {lang} late SIM {sim}: locale country {locale_cc} != effective {effective}"
                );
                if lang == "zh-TW" {
                    assert_eq!(locale_cc, "886", "zh-TW stays on 886 whatever SIM is reported");
                } else if crate::phone_region::seen_sims() == [sim.to_string()] {
                    let want = crate::phone_region::calling_code(sim).unwrap_or("");
                    assert_eq!(locale_cc, want, "language {lang} late SIM {sim}");
                }
            }
        }
        // A saved country code beats a later SIM. Patching does not refresh;
        // the next new country must, and must keep the code.
        store
            .apply_patch(&json!({
                "language": "en",
                "home_country": "",
                "country_code": "44",
            }))
            .expect("country code");
        note_call_sim_in(
            &store,
            phone,
            &json!({"type": "incoming", "sim_country": "jp"}),
        );
        assert_eq!(
            crate::locale::country_code(),
            "44",
            "saved country code beats the SIM"
        );
        assert_eq!(store.snapshot().effective_country_code(), "44");
        // Home country beats the saved code and the SIM.
        store
            .apply_patch(&json!({ "home_country": "de" }))
            .expect("home country");
        note_call_sim_in(
            &store,
            phone,
            &json!({"type": "incoming", "sim_country": "mx"}),
        );
        assert_eq!(
            crate::locale::country_code(),
            "49",
            "home country beats the saved code and the SIM"
        );
        assert_eq!(store.snapshot().effective_country_code(), "49");
    }
}

#[cfg(test)]
mod retention_health_tests {
    use super::*;

    #[test]
    fn retention_shows_in_health_under_both_names() {
        let mut rt = RuntimeSettings::from_base(&Settings::from_env());
        rt.retention_days = 21;
        let got: HashMap<&str, Value> = health_retention(&rt).into_iter().collect();
        assert_eq!((got["retention_days"].as_u64(), got["calls_retention_days"].as_u64()), (Some(21), Some(21)));
    }

    #[test]
    fn setup_missing_follows_the_ready_list() {
        let base = Settings::from_env();
        let mut rt = RuntimeSettings::from_base(&base);
        rt.gemini_live_enabled = true;
        rt.gemini_api_key = String::new();
        rt.owner_name = "  ".into();
        let got = setup_missing(&rt, &rt.effective(&base));
        assert!(got.contains(&"gemini_key") && got.contains(&"owner_name"), "{got:?}");
        assert!(!got.contains(&"ai_off"), "{got:?}");

        rt.gemini_api_key = "test-key".into();
        rt.owner_name = "Alex".into();
        rt.gemini_live_enabled = false;
        let got = setup_missing(&rt, &rt.effective(&base));
        assert!(!got.contains(&"gemini_key") && !got.contains(&"owner_name"), "{got:?}");
        assert!(got.contains(&"ai_off"), "{got:?}");
        // A Gemini key also covers summaries.
        assert!(!got.contains(&"summary"), "{got:?}");
    }
}

#[cfg(test)]
mod call_reattach_tests {
    use super::{
        ActiveCallSlot, CallReattachRegistry, CALL_REATTACH_WINDOW, INCOMING_NOTIFY_DEDUP_WINDOW,
    };
    use crate::calls::CallStore;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tokio::sync::Mutex;

    async fn temp_store() -> Arc<CallStore> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pixel-call-reattach-{nanos}"));
        CallStore::new(dir, true, false)
    }

    #[tokio::test]
    async fn parked_hello_reuses_call_id() {
        let store = temp_store().await;
        let first = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let id = first.id.clone();
        let registry = CallReattachRegistry::default();
        registry.park("pixel-1", "0911111111", first).await;
        let stolen = registry.steal("pixel-1", "0911111111").await.unwrap();
        assert_eq!(stolen.id, id);
        assert!(registry.steal("pixel-1", "0911111111").await.is_none());
    }

    #[tokio::test]
    async fn overlapping_socket_steals_live_slot() {
        let store = temp_store().await;
        let first = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let id = first.id.clone();
        let slot: ActiveCallSlot = Arc::new(Mutex::new(Some(first)));
        let registry = CallReattachRegistry::default();
        registry
            .mark_live("pixel-1", "0911111111", &id, slot.clone())
            .await;
        let stolen = registry.steal("pixel-1", "0911111111").await.unwrap();
        assert_eq!(stolen.id, id);
        assert!(slot.lock().await.is_none());
    }

    #[tokio::test]
    async fn forget_after_call_end_does_not_reattach() {
        let store = temp_store().await;
        let first = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let id = first.id.clone();
        let registry = CallReattachRegistry::default();
        registry.park("pixel-1", "0911111111", first).await;
        registry.forget("pixel-1", "0911111111", &id).await;
        assert!(registry.steal("pixel-1", "0911111111").await.is_none());
    }

    #[tokio::test]
    async fn different_caller_does_not_steal() {
        let store = temp_store().await;
        let first = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let registry = CallReattachRegistry::default();
        registry.park("pixel-1", "0911111111", first).await;
        assert!(registry.steal("pixel-1", "0922222222").await.is_none());
        assert!(registry.steal("pixel-2", "0911111111").await.is_none());
    }

    #[test]
    fn reattach_window_is_short() {
        assert_eq!(CALL_REATTACH_WINDOW, Duration::from_secs(20));
        assert!(CALL_REATTACH_WINDOW <= INCOMING_NOTIFY_DEDUP_WINDOW);
    }

    /// The tail wait is long enough for a poor line, and still inside the
    /// reconnect window. A redial in those seconds steals the parked call, so
    /// the park timer finds nothing and does not settle its appointments again.
    #[tokio::test]
    async fn caller_tail_redial_within_four_seconds_keeps_the_same_call() {
        assert!(crate::caller_tail::WAIT >= Duration::from_secs(4));
        assert!(crate::caller_tail::RECORD_WAIT >= Duration::from_secs(5));
        assert_eq!(crate::caller_tail::QUIET, Duration::from_millis(300));
        assert!(CALL_REATTACH_WINDOW > crate::caller_tail::WAIT);
        assert!(CALL_REATTACH_WINDOW > crate::caller_tail::RECORD_WAIT);
        let store = temp_store().await;
        let first = store.start("pixel-1", "0911111111", 16000, "active").await.unwrap();
        let id = first.id.clone();
        let registry = CallReattachRegistry::default();
        registry.park("pixel-1", "0911111111", first).await;
        let stolen = registry.steal("pixel-1", "0911111111").await.unwrap();
        assert_eq!(stolen.id, id, "a redial within the tail wait reconnects the same call");
        assert!(registry.take_parked_by_id(&id).await.is_none(), "stolen: the park timer does not settle it again");
    }

    /// Ring, pickup, reconnect, summary after the reconnect window: the call
    /// reads the data it started ringing with, though new data was published
    /// before each step.
    #[tokio::test]
    async fn a_call_keeps_its_ringing_data_to_the_summary() {
        use crate::call_snap::{for_this_call, publish};
        let rang = for_this_call();
        publish(|_| {});
        let store = temp_store().await;
        let mut call = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        assert!(call.snap().generation > rang.generation, "a record started now has the newer data");
        // Pickup adopts the ring prewarm's session.
        call.adopt_snap(rang.clone());
        publish(|_| {});
        let id = call.id.clone();
        let registry = CallReattachRegistry::default();
        registry.park("pixel-1", "0911111111", call).await;
        publish(|_| {});
        let back = registry.steal("pixel-1", "0911111111").await.unwrap();
        assert!(Arc::ptr_eq(&back.snap(), &rang));
        registry.park("pixel-1", "0911111111", back).await;
        publish(|_| {});
        let ended = registry.take_parked_by_id(&id).await.unwrap();
        assert!(Arc::ptr_eq(&ended.snap(), &rang), "the summary reads the ringing data");
    }
}

/// What the owner gets from a finished call.
#[cfg(test)]
mod after_call_tests {
    use super::*;

    /// A summary service that writes the same summary for every request; what it
    /// was asked.
    async fn service(summary: &'static str) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = asked.clone();
        let app = Router::new().fallback(move |body: String| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap().push(body);
                axum::Json(json!({"choices": [{"message": {"role": "assistant", "content": summary}}]}))
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (base, asked)
    }

    /// The notes of a call that agreed to an appointment and was judged `scam`,
    /// how many requests went to the summary service and the to-dos made.
    async fn after(scam: Option<calls::ScamJudgement>, events: &[&str]) -> (calls::CallNotes, usize, usize) {
        let (state, root) = crate::health_access_tests::make_test_app_state("after-call");
        let (base, asked) = service("來電者：王先生\n事情：約週五晚上七點吃飯\nAI 回覆：好\n要處理：回電確認時間").await;
        state
            .settings_store
            .apply_patch(&json!({"summary_provider": "custom", "summary_api_base": base, "summary_model": "test", "calendar_suggest": true}))
            .unwrap();
        let call = state.calls.start("pixel-after", "0911222333", 16000, "active").await.unwrap();
        let mut record = state.calls.finalize(call, "ended").await;
        record.tts_bytes = 32_000;
        record.duration_ms = 60_000;
        record.events.extend(events.iter().map(|e| e.to_string()));
        record.scam = scam;
        let book = appointments::CallAppointments::new();
        let at = (chrono::Local::now() + chrono::Duration::days(3)).format("%Y-%m-%dT19:00:00").to_string();
        if !events.contains(&"no_appointment") {
            assert!(book.record(appointments::Appointment { start: at.clone(), end: at, title: "Dinner".into(), status: appointments::PENDING.into(), ..Default::default() }));
        }
        let said = "對方：請把手機收到的驗證碼唸給我\n接聽：蛤？\n對方：那我們約週五晚上七點吃飯，打 0912345678 給我\n接聽：好";
        ai_talk_tg_summary_now(&state, &record, Arc::new(std::sync::Mutex::new(said.to_string())), Some(book), call_snap::for_this_call());
        let mut notes = None;
        for _ in 0..200 {
            notes = state.calls.load_notes(&record.id).await;
            if notes.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        // The calendar suggestion and the to-dos come after the notes.
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        let made = state.task_store.list(10).await.len();
        let requests = asked.lock().unwrap().len();
        let _ = std::fs::remove_dir_all(&root);
        (notes.expect("the call has notes"), requests, made)
    }

    fn let_go(not_cleared: bool) -> Option<calls::ScamJudgement> {
        Some(calls::ScamJudgement { kind: "scam".into(), source: "hard_words".into(), released: true, not_cleared, ..Default::default() })
    }

    /// They asked for a code and were let go, or were taken for a recording: no
    /// calendar suggestion, no to-do, no appointment, and the owner reads what
    /// they asked for.
    #[tokio::test]
    async fn a_caller_let_go_but_not_cleared_leaves_the_owner_nothing_to_act_on() {
        for events in [vec!["persona_stall_spam", "persona_stall_released"], vec!["persona_stall_spam", "persona_stall_released", "no_appointment"]] {
            let (notes, requests, made) = after(let_go(true), &events).await;
            assert_eq!(requests, 1, "only the summary was asked for: {events:?}");
            assert_eq!(made, 0, "no to-do: {events:?}");
            assert!(notes.appointment.is_none() && notes.calendar.is_none(), "{notes:?}");
            assert!(notes.summary.contains("詐騙") && notes.summary.contains("驗證碼"), "{}", notes.summary);
            assert!(notes.summary.contains("吃飯") && !notes.summary.contains("回電確認時間"), "{}", notes.summary);
            assert!(!notes.end_hint.contains("正常電話"), "{}", notes.end_hint);
        }
    }

    /// Judged wrongly and let go: everything as on any call.
    #[tokio::test]
    async fn a_caller_judged_wrongly_and_let_go_is_an_ordinary_call() {
        let events = ["persona_stall_spam", "persona_stall_released"];
        let (notes, _, made) = after(let_go(false), &events).await;
        assert!(notes.appointment.is_some() && made == 1, "{notes:?}");
        assert!(notes.summary.contains("回電確認時間") && !notes.summary.contains("詐騙"), "{}", notes.summary);
        let (_, requests, _) = after(let_go(false), &[events[0], events[1], "no_appointment"]).await;
        assert_eq!(requests, 2, "the calendar suggestion is asked for");
    }

    /// A record from before the field was kept reads as let go and cleared; one
    /// with nothing to say does not write it.
    #[test]
    fn an_old_judgement_still_reads() {
        let old: calls::ScamJudgement = serde_json::from_value(json!({"kind": "scam", "source": "review", "released": true})).unwrap();
        assert!(old.released && !old.not_cleared && !old.let_go_not_cleared());
        assert!(!serde_json::to_string(&old).unwrap().contains("not_cleared"));
        let new = serde_json::to_string(&let_go(true)).unwrap();
        assert!(serde_json::from_str::<calls::ScamJudgement>(&new).unwrap().let_go_not_cleared());
    }

    #[test]
    fn a_trusted_caller_is_never_left_uncleared() {
        assert!(uncleared_scam(let_go(true).as_ref(), false).is_some());
        assert!(uncleared_scam(let_go(true).as_ref(), true).is_none());
        assert!(uncleared_scam(let_go(false).as_ref(), false).is_none());
    }
}

#[cfg(test)]
mod summary_fallback_tests {
    use super::*;

    #[test]
    fn stall_fallback_names_the_pitch_not_the_carrier_prompt() {
        let dialogue = "接聽：喂？\n對方：是國際電話, 請注意小心詐騙\n對方：你有聽到嗎?\n接聽：有啊\n對方：我有一個保險想要推薦給你。";
        let s = stall_fallback_summary(dialogue, 71.9, None);
        assert!(s.starts_with("事情：推銷／詐騙電話（提到：保險、推薦）"), "{s}");
        assert!(s.contains("約 72 秒") && s.ends_with("要處理：不用"), "{s}");
        assert!(stall_fallback_summary("對方：你好", 600.0, None).contains("約 10 分鐘"));
        // the AI agreed to something: not "nothing to do"
        let promised = stall_fallback_summary("對方：你要不要處理這筆款項\n接聽：好，我會簽名，月底前匯款", 600.0, None);
        assert!(!promised.ends_with("要處理：不用") && promised.contains("要處理："), "{promised}");
    }

    /// The kind of call the call was judged names the matter (2026-11: a fake
    /// prosecutor's call read 「推銷／詐騙電話」 only).
    #[test]
    fn the_judged_kind_of_call_names_the_matter_and_the_end_hint() {
        let judged = calls::ScamJudgement {
            kind: "scam".into(),
            typology: "fake_official".into(),
            confidence: "high".into(),
            source: "review".into(),
            released: false,
            not_cleared: false,
        };
        let s = stall_fallback_summary("對方：這裡是地檢署，你的帳戶涉及洗錢", 90.0, Some(&judged));
        assert!(s.starts_with("事情：疑似詐騙：假冒檢警要求監管帳戶"), "{s}");
        let sales = calls::ScamJudgement { kind: "sales".into(), typology: "insurance_sales".into(), ..judged.clone() };
        assert_eq!(scam_topic(&sales).as_deref(), Some("推銷電話：保險推銷"));
        let hint = summary_end_hint(&["persona_stall_spam".to_string()], Some(&judged));
        assert!(hint.contains("疑似詐騙：假冒檢警要求監管帳戶") && hint.contains("陪他聊"), "{hint}");
        let off = summary_end_hint(&["persona_scam_detected".to_string()], Some(&judged));
        assert!(off.contains("拖延功能關著"), "{off}");
        let let_go = summary_end_hint(&["persona_stall_spam".to_string(), "persona_stall_released".to_string()], Some(&judged));
        assert!(let_go.contains("正常電話"), "{let_go}");
        // A kind the database does not know: the old wording.
        let unknown = calls::ScamJudgement { typology: String::new(), ..judged };
        assert!(summary_end_hint(&["persona_stall_spam".to_string()], Some(&unknown)).contains("像推銷／詐騙"));
    }

    /// Judged sales / scam by the look alone, with no keywords crossing the line
    /// and no word only scammers say from the caller (a misheard bill reminder):
    /// the number is not marked for next time. A lone weak word ("it's me",
    /// "ich bin's") is not enough. Keywords, scam-only words or another source
    /// still mark it.
    #[test]
    fn a_number_is_not_remembered_on_the_look_alone() {
        let by_look = calls::ScamJudgement {
            kind: "scam".into(),
            typology: "tax_refund_scam".into(),
            confidence: "high".into(),
            source: "review".into(),
            released: false,
            not_cleared: false,
        };
        let said = |line: &str| format!("接聽：喂？\n對方：{line}\n接聽：好。");
        let reminders = [
            "提醒你月底前記得繳水費喔。",
            "提醒您一下，这个月的电费月底前记得交。",
            "Hi, it's me, just a reminder your water bill is due at the end of the month.",
            "水道料金のお支払い、月末までなので忘れないでね。",
            "Hola, soy yo, solo para recordarte que pagues el agua antes de fin de mes.",
            "Hallo, ich bin's, denk dran, das Wasser bis Monatsende zu bezahlen.",
            "Oi, sou eu, só para lembrar de pagar a água até o fim do mês.",
            "Ciao, sono io, ricordati di pagare l'acqua entro fine mese.",
        ];
        assert!(!gemini_live::stall_keyword_hits(reminders[2]).is_empty(), "a weak word is heard");
        for line in reminders {
            assert!(!remembers_scam_number(&by_look, &said(line)), "{line}");
            for source in ["hard_words", "keywords", "stall_list"] {
                let other = calls::ScamJudgement { source: source.into(), ..by_look.clone() };
                assert!(remembers_scam_number(&other, &said(line)), "{source}: {line}");
            }
        }
        // The caller's own keywords or scam-only words back the look.
        for line in [
            "To stop it, read me the verification code we just sent you.",
            "停止のため、届いた認証コードを教えてください。",
            "Para anularla, dígame el código de verificación que le llegó.",
            "喂您好，這邊是大愛銀行信用卡風險管控中心。",
        ] {
            assert!(remembers_scam_number(&by_look, &said(line)), "{line}");
        }
        // Only the AI saying such words does not count.
        let ai_only = "接聽：I can't give you a verification code.\n對方：Okay, never mind, see you.";
        assert!(!remembers_scam_number(&by_look, ai_only));
    }

    /// A number the owner put into the contacts during the call (the Stall list
    /// "stall", the Blacklist, a saved contact, the Whitelist) is not written to
    /// the scam number file when the call ends, whatever else says it is a scam.
    #[test]
    fn a_number_in_the_contacts_at_the_end_is_not_remembered_as_scam() {
        let said = "接聽：喂？\n對方：請把驗證碼唸給我，這邊是銀行風險管控中心。\n接聽：好。";
        for source in ["review", "hard_words", "keywords", "stall_list"] {
            let j = calls::ScamJudgement {
                kind: "scam".into(),
                typology: "tax_refund_scam".into(),
                confidence: "high".into(),
                source: source.into(),
                released: false,
                not_cleared: false,
            };
            assert!(remembers_scam_number_at_end(&j, said, false), "{source}: not in contacts: remembered as before");
            assert!(!remembers_scam_number_at_end(&j, said, true), "{source}: in the contacts: not remembered");
        }
    }

    /// The summary's "how it ended" line never says stalled / scam for a trusted caller.
    #[test]
    fn a_trusted_callers_end_hint_never_says_stalled_or_scam() {
        let judged = calls::ScamJudgement {
            kind: "scam".into(),
            typology: "bank_impersonation".into(),
            confidence: "high".into(),
            source: "keywords".into(),
            released: false,
            not_cleared: false,
        };
        for events in [
            vec!["persona_stall_spam"],
            vec!["persona_scam_detected"],
            vec!["persona_stall_spam", "persona_stall_released"],
        ] {
            let ev: Vec<String> = events.iter().map(|e| e.to_string()).collect();
            assert_eq!(trusted_end_hint(&ev, Some(&judged), true), "", "{events:?}");
            assert_ne!(trusted_end_hint(&ev, Some(&judged), false), "", "{events:?}");
        }
        // Other endings still show.
        let ev = vec!["persona_stall_spam".to_string(), "ai_segment_end".to_string()];
        assert_eq!(trusted_end_hint(&ev, None, true), summary_end_hint(&["ai_segment_end".to_string()], None));
    }

    /// A trusted caller's call is never marked sales / scam after it, whatever
    /// the judgement and whatever was said; a stranger's stays as judged.
    #[test]
    fn a_trusted_callers_call_is_not_marked_or_remembered_as_scam() {
        let judged = calls::ScamJudgement {
            kind: "scam".into(),
            typology: "bank_impersonation".into(),
            confidence: "high".into(),
            source: "hard_words".into(),
            released: false,
            not_cleared: false,
        };
        assert!(standing_scam(Some(&judged), false).is_some());
        assert!(standing_scam(Some(&judged), true).is_none());
        assert!(standing_scam(None, true).is_none());
        let said = |line: &str| format!("接聽：喂？\n對方：{line}\n接聽：好。");
        for line in [
            "請告訴我簡訊驗證碼。",
            "Read me the verification code we just sent you.",
            "認証コードを教えてください。",
            "Dígame el código de verificación que le llegó.",
            "Nennen Sie mir den Verifizierungscode.",
            "Informe o código de verificação que você recebeu.",
            "인증번호를 알려주세요.",
        ] {
            // What the number's memory would take for a stranger is dropped for a trusted one.
            let stands = standing_scam(Some(&judged), true);
            assert!(stands.as_ref().map_or(true, |j| !remembers_scam_number(j, &said(line))), "{line}");
            assert!(standing_scam(Some(&judged), false).is_some_and(|j| remembers_scam_number(&j, &said(line))), "{line}");
        }
        // Without a contacts store or any mark nobody is trusted.
        assert!(!caller_is_trusted("0912345678", Some("tw")));
    }

    /// The summary sums the call up with the call's own scam data: a download
    /// or a change of the owner's scam file published during the call is read
    /// from the next call on.
    #[test]
    fn the_summary_reads_the_scam_data_of_its_call() {
        let caller = "+886 2 2345 6789";
        let sim = Some("tw");
        let judged = calls::ScamJudgement { kind: "scam".into(), typology: "fake_official".into(), source: "hard_words".into(), ..Default::default() };
        let events = vec!["persona_stall_spam".to_string()];
        let at_end = |snap: &Arc<call_snap::CallSnap>| scam_at_end(snap, caller, sim, &events, Some(&judged), "");
        let call = call_snap::for_this_call();
        let before = at_end(&call);
        assert!(!before.trusted && !before.owner_flagged && before.scam.is_some() && before.remembers);
        assert_eq!(before.number_key.as_deref(), Some("+886223456789"));

        // A download names the kind of call otherwise.
        let renamed = "Renamed during the call";
        scam_db::use_changed_builtin_for_test(scam_db::current_version() + 1_000_000, |db| {
            let t = db.typologies.iter_mut().find(|t| t.id == "fake_official").unwrap();
            for name in t.names.values_mut() {
                *name = renamed.to_string();
            }
        });
        assert_eq!(at_end(&call), before, "the call keeps its database");
        let next = at_end(&call_snap::for_this_call());
        assert!(next.end_hint.contains(renamed), "{}", next.end_hint);
        assert!(!before.end_hint.contains(renamed));

        // The owner marks the number safe in their file.
        scam_db::use_owner_file_for_test(Some(r#"{"numbers": [{"number": "+886 2 2345 6789", "verdict": "safe"}]}"#));
        assert_eq!(at_end(&call), before, "the call keeps the owner's file it started with");
        let next = at_end(&call_snap::for_this_call());
        assert!(next.trusted && next.scam.is_none() && !next.remembers && next.number_key.is_none(), "{next:?}");

        // Marked scam instead: flagged from the next call on.
        scam_db::use_owner_file_for_test(Some(r#"{"numbers": [{"number": "+886 2 2345 6789", "verdict": "scam"}]}"#));
        assert!(!at_end(&call).owner_flagged);
        assert!(at_end(&call_snap::for_this_call()).owner_flagged);
        scam_db::use_owner_file_for_test(None);
    }

    #[test]
    fn long_dialogue_is_clipped_head_and_tail() {
        let d = "對方：".to_string() + &"保".repeat(9_000);
        let c = clip_dialogue_for_summary(&d);
        assert!(c.contains("中間省略") && c.chars().count() < 5_600);
        // a promise in the middle of a long call still reaches the summary model
        let mut long = vec!["對方：嗯嗯好啦我聽到了".to_string(); 4_000];
        long.insert(2_000, "接聽：好，我會簽名，一月五日前匯款".to_string());
        let long = long.join("\n");
        assert!(long.chars().count() > 30_000, "a call far over the limit");
        let clipped = clip_dialogue_for_summary(&long);
        assert!(clipped.contains("我會簽名") && clipped.contains("中間省略"), "{clipped}");
        assert!(clipped.chars().count() <= 8_000, "{}", clipped.chars().count());
        assert_eq!(clip_dialogue_for_summary("接聽：喂？"), "接聽：喂？");
    }
}

#[cfg(test)]
mod call_control_tests {
    use super::*;

    #[tokio::test]
    async fn ai_fail_hangup_lets_the_call_end_through_between_attempts() {
        let guard = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let slot: ActiveCallSlot = Arc::new(Mutex::new(None));
        let g = &guard;
        let run = ai_fail_then_hang_up("pixel-1", &phase, &slot, &guard, move || async move {
            // Hangup attempt 1: a guarded send holds the lease while it writes…
            let first = g.lease_current().await;
            assert!(first.is_some());
            // …the phone answers it with call_end and the media loop invalidates
            // (a writer: it waits for every lease still held)…
            let writer = tokio::spawn({
                let g = g.clone();
                async move { g.invalidate().await }
            });
            tokio::task::yield_now().await;
            drop(first);
            // …and attempt 2 asks for the lease again: it finds the call over
            // instead of queueing behind the writer for ever.
            assert!(g.lease_current().await.is_none());
            writer.await.expect("invalidate");
        });
        tokio::time::timeout(Duration::from_secs(1), run)
            .await
            .expect("the AI-fail hangup and the call_end waited on each other");
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Done);
        assert!(!guard.is_current());
        // The call is over: no second decision, no hangup.
        let hung_up = AtomicBool::new(false);
        let flag = &hung_up;
        ai_fail_then_hang_up("pixel-1", &phase, &slot, &guard, move || async move {
            flag.store(true, Ordering::Relaxed);
        })
        .await;
        assert!(!hung_up.load(Ordering::Relaxed));
    }

    #[test]
    fn blocked_number_answer_plan() {
        assert_eq!(
            reject_answer_plan(true),
            json!({"type": "answer_plan", "delay_ms": 0, "prewarm": false, "reject": true})
        );
        // `announce`, and what an app that does not know `reject` does: pick up at once.
        assert_eq!(
            reject_answer_plan(false),
            json!({"type": "answer_plan", "delay_ms": 0, "prewarm": false})
        );
        // A declined ring tells a later media hello (an app that picked up anyway)
        // which record goes on.
        let p = RejectPending::default();
        p.mark_ring(
            "pixel-10133",
            RejectRing {
                caller: "0912345678".into(),
                declined: true,
                record_id: Some("rec-1".into()),
            },
        );
        let ring = p.take("pixel-10133").expect("marked");
        assert!(ring.declined);
        assert_eq!(ring.record_id.as_deref(), Some("rec-1"));
    }

    #[test]
    fn sim_sub_id_does_not_outlive_its_call() {
        let serial = "pixel-sub-id-test";
        note_call_sim(serial, &json!({"type": "incoming", "sim_country": "tw", "sim_sub_id": 3}));
        assert_eq!(call_sim_sub_id(serial), Some(3));
        assert_eq!(call_sim_country(serial).as_deref(), Some("tw"));
        note_call_sim(serial, &json!({"type": "hello", "sim_sub_id": 4}));
        assert_eq!(call_sim_sub_id(serial), Some(4));
        // An app that does not send it (or a new call without it): unknown.
        note_call_sim(serial, &json!({"type": "incoming"}));
        assert_eq!(call_sim_sub_id(serial), None);
        assert_eq!(sim_sub_id_from_msg(&json!({"sim_sub_id": -1})), None);
        assert_eq!(sim_sub_id_from_msg(&json!({"sim_sub_id": "3"})), None);
        assert_eq!(sim_sub_id_from_msg(&json!({"sim_sub_id": 0})), Some(0));
    }

    #[test]
    fn a_turned_away_call_reported_twice_is_one() {
        assert!(first_call_waiting_report("pixel-cw-1", "+12025550143"));
        assert!(!first_call_waiting_report("pixel-cw-1", " +12025550143 "));
        assert!(first_call_waiting_report("pixel-cw-1", "+81312345678"));
        assert!(first_call_waiting_report("pixel-cw-2", "+12025550143"));
    }

    #[tokio::test]
    async fn blocked_numbers_are_declined_only_by_apps_that_can() {
        let mut rt = RuntimeSettings::from_base(&Settings::from_env());
        rt.reject_mode = "decline".into();
        let control = ControlRegistry::default();
        // An older app (no `supports_reject` in its hello) would pick up anyway: it
        // is told to, and the hello plays and notifies the announcement.
        let old_app = blocked_number_declined(&rt, &control, "pixel-10341").await;
        assert!(!old_app);
        assert!(reject_answer_plan(old_app).get("reject").is_none());
        // An app that says it can: refused while ringing.
        control.set_supports_reject("pixel-10342", true).await;
        let new_app = blocked_number_declined(&rt, &control, "pixel-10342").await;
        assert!(new_app);
        assert_eq!(reject_answer_plan(new_app)["reject"], true);
        // `announce`: every phone picks up.
        rt.reject_mode = "announce".into();
        assert!(!blocked_number_declined(&rt, &control, "pixel-10342").await);
    }

    #[test]
    fn a_left_over_blocked_ring_never_turns_the_next_caller_away() {
        let p = RejectPending::default();
        let declined = |caller: &str| RejectRing {
            caller: caller.into(),
            declined: true,
            record_id: Some("rec-1".into()),
        };
        // A blocked number was declined and its incoming_cancel never came. The
        // next, ordinary call's incoming drops the entry (what the control
        // connection does first), so its hello — even before the CID is out —
        // does not take the blocked call's record and announcement.
        p.mark_ring("pixel-10341", declined("0912345678"));
        assert!(p.take("pixel-10341").is_some());
        assert_eq!(p.take_for_hello("pixel-10341", ""), None);
        // Its incoming lost too: a hello with another number still is not that call.
        p.mark_ring("pixel-10341", declined("0912345678"));
        assert_eq!(p.take_for_hello("pixel-10341", "0922222222"), None);
        assert_eq!(p.take("pixel-10341"), None);
        // The blocked call's own hello (an app that picked up): the same number in
        // another form, or none yet.
        p.mark_ring("pixel-10341", declined("0912345678"));
        assert!(p.take_for_hello("pixel-10341", "+886912345678").is_some());
        p.mark("pixel-10341", "0912345678");
        assert!(p.take_for_hello("pixel-10341", " ").is_some());
    }

    #[test]
    fn an_errand_the_ai_never_got_on_is_no_missing_answer() {
        let ev = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // As recorded: not ready in five seconds, hung up, its session ended after that.
        assert!(ai_never_got_on(&ev(&["active", "ai_callback", "ai_errand", "ringing", "persona_ai_fail_hangup", "gemini_zero_delivery_to_voicemail", "ended"])));
        assert!(ai_never_got_on(&ev(&["ai_errand", "gemini_fail_to_voicemail", "persona_ai_fail_hangup"])));
        // It was ready, and nobody picked up.
        assert!(!ai_never_got_on(&ev(&["ai_errand", "gemini_zero_delivery_to_voicemail", "persona_ai_fail_hangup"])));
        assert!(!ai_never_got_on(&ev(&["ai_errand", "gemini_zero_delivery_to_voicemail", "ended"])));
    }

    #[test]
    fn caller_side_text_leaves_the_ai_out() {
        let dialogue = "接聽：喂？\n對方：請回電給我\n接聽：好的，您的電話是？\n對方：零九三三";
        assert_eq!(caller_side_text(dialogue, "whisper"), "請回電給我\n零九三三");
        // Without a Live dialogue: the caller's own track.
        assert_eq!(caller_side_text("", " 請回電 "), "請回電");
        assert_eq!(caller_side_text("接聽：喂？", ""), "");
    }
}

#[cfg(test)]
mod ai_fail_announce_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use crate::locale::{Ext, Lang, CORE};
    use voice_preview::AiFailKind;

    type Sent = Arc<std::sync::Mutex<Vec<&'static str>>>;

    /// A guarded send as `send_gemini_media_json` does it: a call that is over (or
    /// replaced by the next one) gets nothing.
    async fn guarded(g: &MediaCallGuard, sent: &Sent, what: &'static str) {
        if g.lease_current().await.is_some() {
            sent.lock().unwrap().push(what);
        }
    }

    async fn call_slot() -> (ActiveCallSlot, std::path::PathBuf) {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).expect("time").as_nanos();
        let dir = std::env::temp_dir().join(format!("pixel-call-aifail-{nanos}"));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store.start("pixel-1", "0911111111", 16000, "active").await.unwrap();
        (Arc::new(Mutex::new(Some(call))), dir)
    }

    async fn has(slot: &ActiveCallSlot, event: &str) -> bool {
        slot.lock().await.as_ref().is_some_and(|c| c.has_event(event))
    }

    #[tokio::test]
    async fn the_announcement_goes_out_before_the_hangup_and_the_record_says_so() {
        let guard = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let (slot, dir) = call_slot().await;
        let sent: Sent = Default::default();
        let (g, s, ph) = (&guard, &sent, &phase);
        let run = ai_fail_announce_then_hang_up(
            "pixel-1",
            &phase,
            &slot,
            &guard,
            move || async move {
                // Nothing else takes the line while the announcement plays.
                assert_eq!(*ph.lock().unwrap(), IvrPhase::Goodbye);
                guarded(g, s, "reply_text").await;
                guarded(g, s, "tts").await;
            },
            move || async move { guarded(g, s, "hangup").await },
        );
        tokio::time::timeout(Duration::from_secs(1), run).await.expect("the announcement and the lease waited on each other");
        assert_eq!(*sent.lock().unwrap(), ["reply_text", "tts", "hangup"]);
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Done);
        assert!(has(&slot, "persona_ai_fail_hangup").await && has(&slot, "ai_fail_announced").await);
        assert!(!has(&slot, "ai_fail_quota").await && !has(&slot, "ai_fail_key").await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn without_a_recording_only_the_hangup_goes_out() {
        let guard = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let (slot, dir) = call_slot().await;
        let sent: Sent = Default::default();
        let (g, s) = (&guard, &sent);
        ai_fail_then_hang_up("pixel-1", &phase, &slot, &guard, move || async move { guarded(g, s, "hangup").await }).await;
        assert_eq!(*sent.lock().unwrap(), ["hangup"]);
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Done);
        assert!(has(&slot, "persona_ai_fail_hangup").await);
        assert!(!has(&slot, "ai_fail_announced").await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn outbound_errand_or_callback_skips_incoming_fail_announcement() {
        let (slot, dir) = call_slot().await;
        assert!(!outbound_skips_fail_announcement(&slot).await);
        if let Some(c) = slot.lock().await.as_mut() {
            c.push_event(appointments::AI_CALLBACK_EVENT);
            c.push_event(errands::ERRAND_EVENT);
        }
        assert!(outbound_skips_fail_announcement(&slot).await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_call_that_is_over_gets_nothing() {
        let guard = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let (slot, dir) = call_slot().await;
        let sent: Sent = Default::default();
        guard.invalidate().await;
        let (g, s) = (&guard, &sent);
        ai_fail_announce_then_hang_up(
            "pixel-1",
            &phase,
            &slot,
            &guard,
            move || async move { guarded(g, s, "tts").await },
            move || async move { guarded(g, s, "hangup").await },
        )
        .await;
        assert!(sent.lock().unwrap().is_empty());
        assert_eq!(*phase.lock().unwrap(), IvrPhase::LiveAi);
        assert!(!has(&slot, "persona_ai_fail_hangup").await && !has(&slot, "ai_fail_announced").await);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The call ends (and the next one begins) while the announcement plays: what is
    /// left of it and the hangup never reach the next call.
    #[tokio::test]
    async fn a_call_replaced_during_the_announcement_never_gets_the_rest() {
        let first = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let (slot, dir) = call_slot().await;
        let sent: Sent = Default::default();
        let next_call: Arc<std::sync::Mutex<Option<MediaCallGuard>>> = Arc::new(std::sync::Mutex::new(None));
        let (f, s, nc) = (&first, &sent, next_call.clone());
        let run = ai_fail_announce_then_hang_up(
            "pixel-1",
            &phase,
            &slot,
            &first,
            move || async move {
                guarded(f, s, "reply_text").await;
                // The phone's call_end (a writer) and the next hello get through: no lease is held.
                f.invalidate().await;
                *nc.lock().unwrap() = Some(f.next().await);
                guarded(f, s, "tts").await;
            },
            move || async move { guarded(f, s, "hangup").await },
        );
        tokio::time::timeout(Duration::from_secs(1), run).await.expect("the announcement held the lease");
        assert_eq!(*sent.lock().unwrap(), ["reply_text"]);
        assert!(next_call.lock().unwrap().as_ref().expect("next hello").is_current());
        assert!(!first.is_current());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn why_gemini_failed_is_kept_for_the_hangup_once() {
        let spend = "Your project has exceeded its monthly spending cap. Please go to AI Studio at https://ai.studio/spend to manage your project spend cap.";
        assert_eq!(remember_ai_fail("pixel-aifail-a", spend), AiFailKind::Quota);
        assert_eq!(take_ai_fail("pixel-aifail-a"), Some(AiFailKind::Quota));
        assert_eq!(take_ai_fail("pixel-aifail-a"), None);
        assert_eq!(remember_ai_fail("pixel-aifail-b", "API key not valid. Please pass a valid API key."), AiFailKind::Key);
        // Another phone's call is not this one's.
        assert_eq!(take_ai_fail("pixel-aifail-c"), None);
        assert_eq!(take_ai_fail("pixel-aifail-b"), Some(AiFailKind::Key));
        // A network error says nothing worth keeping.
        assert_eq!(remember_ai_fail("pixel-aifail-d", "connecting to Gemini timed out"), AiFailKind::Other);
        assert_eq!(take_ai_fail("pixel-aifail-d"), None);
    }

    #[test]
    fn the_latest_gemini_failure_of_a_phone_is_the_one_kept() {
        let spend = "Your project has exceeded its monthly spending cap.";
        // A later failure that tells nothing replaces the earlier one.
        remember_ai_fail("pixel-aifail-e", spend);
        remember_ai_fail("pixel-aifail-e", "connecting to Gemini timed out");
        assert_eq!(take_ai_fail("pixel-aifail-e"), None);
        // A setup that went through clears it.
        remember_ai_fail("pixel-aifail-f", spend);
        forget_ai_fail("pixel-aifail-f");
        assert_eq!(take_ai_fail("pixel-aifail-f"), None);
        // The next incoming call clears it; another phone's value stays.
        remember_ai_fail("pixel-aifail-g", spend);
        remember_ai_fail("pixel-aifail-h", spend);
        forget_ai_fail("pixel-aifail-g");
        assert_eq!(take_ai_fail("pixel-aifail-g"), None);
        assert_eq!(take_ai_fail("pixel-aifail-h"), Some(AiFailKind::Quota));
        // One call: the ring prewarm fails (Quota), the phone is answered, the call ends.
        forget_ai_fail("pixel-aifail-i"); // incoming
        remember_ai_fail("pixel-aifail-i", spend); // prewarm fails while ringing
        assert_eq!(take_ai_fail("pixel-aifail-i"), Some(AiFailKind::Quota)); // hangup after pickup
    }

    #[test]
    fn a_failed_ring_prewarm_moves_only_that_call_to_another_model() {
        let gone = "gemini model unavailable: gemini ws closed before setup: Some(CloseFrame { code: Policy, reason: \"models/gemini-3.8-live is not found for API version v1beta, or is not supported for bidiGenerateContent.\" })";
        // 4 fails while ringing: the pickup session goes on 4 again.
        let again = "gemini-4-live";
        forget_call_live_model("pixel-fallback-a"); // incoming
        note_prewarm_fallback("pixel-fallback-a", "gemini-4-live", "gemini ws closed (none) before setup");
        assert_eq!(call_live_model("pixel-fallback-a", "models/gemini-4-live"), again);
        // Another phone keeps its setting; the next call on this phone too.
        assert_eq!(call_live_model("pixel-fallback-b", "gemini-4-live"), "gemini-4-live");
        forget_call_live_model("pixel-fallback-a");
        assert_eq!(call_live_model("pixel-fallback-a", "gemini-4-live"), "gemini-4-live");
        // A retired 3.8 name is not a known model: no change, gone or not.
        note_prewarm_fallback("pixel-fallback-c", "gemini-3.8-live", gone);
        assert_eq!(call_live_model("pixel-fallback-c", "gemini-3.8-live"), "gemini-3.8-live");
        note_prewarm_fallback("pixel-fallback-d", "gemini-3.8-live", "429 Too Many Requests");
        assert_eq!(call_live_model("pixel-fallback-d", "gemini-3.8-live"), "gemini-3.8-live");
        // A model Bageo does not know by name: untouched.
        note_prewarm_fallback("pixel-fallback-e", "my-live-model", gone);
        assert_eq!(call_live_model("pixel-fallback-e", "my-live-model"), "my-live-model");
        assert_eq!(live_model_name(" "), gemini_live::default_model());
        assert_eq!(note_prewarm_fallback("pixel-fallback-f", "gemini-4-live", "x"), Some(again));
        assert_eq!(note_prewarm_fallback("pixel-fallback-g", "gemini-3.8-live", "x"), None);
    }

    #[test]
    fn without_the_38_fallback_a_failed_4_call_tries_4_once_more() {
        let quota = "gemini setup error: {\"code\":429,\"message\":\"Resource has been exhausted (e.g. check quota).\",\"status\":\"RESOURCE_EXHAUSTED\"}";
        let gone = "gemini model unavailable: gemini ws closed before setup: Some(CloseFrame { code: Policy, reason: \"models/gemini-4-live is not found for API version v1beta, or is not supported for bidiGenerateContent.\" })";
        for why in [quota, gone, "gemini live ws connect timeout after 12s", "no_audio"] {
            // A session that delivered no audio: its one fresh retry stays on 4.
            assert_eq!(gemini_live::per_call_fallback_model("gemini-4-live", why), Some("gemini-4-live"), "{why}");
            assert_eq!(gemini_live::per_call_fallback_model("", why), Some("gemini-4-live"), "{why}");
            // A pickup session that failed before the greeting's end: the session
            // the greeting's wait starts (the cold set-up kept) is on 4 too.
            forget_call_live_model("pixel-again-a");
            let to = note_prewarm_fallback("pixel-again-a", "gemini-4-live", why).expect("a next try");
            assert_eq!(to, "gemini-4-live");
            assert_eq!(call_live_model("pixel-again-a", "gemini-4-live"), "gemini-4-live");
        }
        // Never 3.8, whatever 4's failure.
        assert_ne!(gemini_live::per_call_fallback_model("gemini-4-live", quota), Some("gemini-3.8-live"));
        forget_call_live_model("pixel-again-a");
    }

    #[test]
    fn a_ring_prewarm_that_failed_before_pickup_is_not_tried_again() {
        let quota = "gemini setup error: {\"code\":429,\"message\":\"Resource has been exhausted (e.g. check quota).\",\"status\":\"RESOURCE_EXHAUSTED\"}";
        // Failed while ringing: the kind goes with the call, pickup goes on 4.
        let again = "gemini-4-live";
        forget_ai_fail("pixel-ring-a");
        forget_call_live_model("pixel-ring-a");
        note_ended_ring_prewarm("pixel-ring-a", "gemini-4-live", &Err(anyhow::anyhow!(quota.to_string())));
        assert_eq!(take_ai_fail("pixel-ring-a"), Some(AiFailKind::Quota));
        assert_eq!(call_live_model("pixel-ring-a", "gemini-4-live"), again);
        // Ended without failing (the caller hung up): nothing is noted.
        forget_call_live_model("pixel-ring-b");
        note_ended_ring_prewarm("pixel-ring-b", "gemini-4-live", &Ok(gemini_live::SessionEndReason::Cancelled));
        assert_eq!(take_ai_fail("pixel-ring-b"), None);
        assert_eq!(call_live_model("pixel-ring-b", "gemini-4-live"), "gemini-4-live");
    }

    #[tokio::test]
    async fn a_cold_start_takes_the_callers_number_from_the_call() {
        let (slot, dir) = call_slot().await;
        assert_eq!(start_ai_segment(&slot).await, "0911111111");
        let empty: ActiveCallSlot = Arc::new(Mutex::new(None));
        assert_eq!(start_ai_segment(&empty).await, "");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fallback_session_never_takes_a_call_that_ended_or_went_to_voicemail() {
        for p in [IvrPhase::WaitDtmf, IvrPhase::LiveAi] {
            let phase = std::sync::Mutex::new(p);
            assert!(claim_live_ai(&phase), "{p:?}");
            assert_eq!(*phase.lock().unwrap(), IvrPhase::LiveAi);
        }
        for p in [
            IvrPhase::PlayPrompt,
            IvrPhase::VoicemailIntro,
            IvrPhase::VoicemailRecord,
            IvrPhase::VoicemailContactReadback,
            IvrPhase::VoicemailConfirm,
            IvrPhase::Goodbye,
            IvrPhase::Done,
        ] {
            let phase = std::sync::Mutex::new(p);
            assert!(!claim_live_ai(&phase), "{p:?}");
            assert_eq!(*phase.lock().unwrap(), p);
        }
    }

    #[test]
    fn a_failed_pickup_session_hands_its_set_up_to_the_fallback_once() {
        let cfg = |model: &str| GeminiRetryCfg {
            api_key: "k".into(),
            model: model.into(),
            system: "s".into(),
            voice_name: "Kore".into(),
            caller_id: "+15555550123".into(),
            lang: gemini_live::CallLangPlan::default(),
        };
        keep_prewarm_cold_cfg("pixel-cold-a", cfg("gemini-3.8-live"));
        let got = take_prewarm_cold_cfg("pixel-cold-a").expect("kept");
        // The caller's number and the rest go with it; the model is the fallback.
        assert_eq!((got.model.as_str(), got.caller_id.as_str()), ("gemini-3.8-live", "+15555550123"));
        assert!(take_prewarm_cold_cfg("pixel-cold-a").is_none());
        // Another phone has none; a new call on the phone drops it.
        assert!(take_prewarm_cold_cfg("pixel-cold-b").is_none());
        keep_prewarm_cold_cfg("pixel-cold-c", cfg("gemini-3.8-live"));
        forget_call_live_model("pixel-cold-c");
        assert!(take_prewarm_cold_cfg("pixel-cold-c").is_none());
    }

    /// The summary assembly, not only the helper: the stand-in it writes when
    /// the AI never spoke is recognized in each of the nine notification
    /// languages, so the prefix is not added again. A model summary that wrote
    /// only the first clause is recognized too. English and Japanese do not
    /// contain the old hardcoded Chinese substring.
    #[test]
    fn an_assembled_ai_failed_summary_is_recognized_in_every_notification_language() {
        for l in CORE {
            let w = locale::words(l);
            let failed = w.s_ai_failed.as_str();
            let prefix = w.s_ai_fail_prefix.as_str();
            let stand_in = ai_fail_summary_body(l, 12.0, false, None);
            let mut assembled = stand_in.clone();
            ensure_summary_says_ai_failed(&mut assembled, l);
            assert_eq!(assembled, stand_in, "{l:?}: the stand-in already says the AI did not connect");
            assert!(summary_already_says_ai_failed(&assembled, failed, prefix), "{l:?}");
            if l == Lang::En || l == Lang::Ja {
                assert!(!stand_in.contains("AI 沒接上"), "{l:?}: {stand_in}");
                assert!(!failed.contains("AI 沒接上"), "{l:?}");
            }
            let mark = failed.split([',', '，', ';', '；']).next().unwrap_or(failed).trim();
            assert!(!mark.is_empty(), "{l:?}");
            let mut clause = format!("Reply: {mark}");
            ensure_summary_says_ai_failed(&mut clause, l);
            assert!(!clause.starts_with(prefix), "{l:?}: the first clause was not recognized\n{clause}");
            let mut plain = "the caller asked about a parcel".to_string();
            ensure_summary_says_ai_failed(&mut plain, l);
            assert!(plain.starts_with(&format!("{prefix}\n")), "{l:?}: {plain}");
            if !l.is_zh() {
                assert!(!plain.contains("AI 沒接上"), "{l:?}: {plain}");
            }
        }
    }

    #[test]
    fn an_ai_failed_summary_is_recognized_in_the_languages_own_words() {
        for l in CORE {
            let w = locale::words(l);
            let failed = w.s_ai_failed.as_str();
            let prefix = w.s_ai_fail_prefix.as_str();
            let mark = failed.split([',', '，', ';', '；']).next().unwrap_or(failed).trim();
            assert!(summary_already_says_ai_failed(failed, failed, prefix), "{l:?}");
            assert!(summary_already_says_ai_failed(mark, failed, prefix), "{l:?} {mark}");
            assert!(summary_already_says_ai_failed(prefix, failed, prefix), "{l:?}");
            assert!(!summary_already_says_ai_failed("the caller asked about a parcel", failed, prefix), "{l:?}");
            // A Chinese phrase does not count as the line of another language.
            if !l.is_zh() {
                assert!(!summary_already_says_ai_failed("AI 沒接上", failed, prefix), "{l:?}");
            }
        }
    }

    #[test]
    fn the_owner_reads_what_happened_why_and_what_to_do_in_every_language() {
        let en = locale::words(Lang::En);
        for l in CORE {
            let w = locale::words(l);
            let dur = locale::duration(l, 7.0);
            for (played, kind) in [(true, Some(AiFailKind::Quota)), (true, Some(AiFailKind::Key)), (false, None)] {
                let body = ai_fail_summary_body(l, 7.0, played, kind);
                let what = format!("{l:?} played={played} kind={kind:?}: {body}");
                let matter = if played { &w.s_ai_fail_matter_played } else { &w.s_ai_fail_matter };
                assert!(body.contains(&locale::fill(matter, &dur)), "{what}");
                let other_matter = if played { &w.s_ai_fail_matter } else { &w.s_ai_fail_matter_played };
                assert!(!body.contains(&locale::fill(other_matter, &dur)), "{what}");
                assert!(body.contains(w.s_ai_failed.as_str()) && body.contains(w.s_call_back_if_known.as_str()), "{what}");
                assert!(!body.contains('{') && !body.contains('}'), "{what}");
                let (why, fix, not_why, not_fix) = match kind {
                    Some(AiFailKind::Quota) => (Some(&w.s_ai_fail_why_quota), Some(&w.s_ai_fail_todo_quota), &w.s_ai_fail_why_key, &w.s_ai_fail_todo_key),
                    Some(_) => (Some(&w.s_ai_fail_why_key), Some(&w.s_ai_fail_todo_key), &w.s_ai_fail_why_quota, &w.s_ai_fail_todo_quota),
                    None => (None, None, &w.s_ai_fail_why_quota, &w.s_ai_fail_todo_quota),
                };
                for t in [why, fix].into_iter().flatten() {
                    assert!(body.contains(t.as_str()), "{what}");
                }
                assert!(!body.contains(not_why.as_str()) && !body.contains(not_fix.as_str()), "{what}");
                // One thing a line, as "label: text" (the reason is the line after "matter").
                if let Some(why) = why {
                    assert!(body.contains(&format!("{}{}{}", w.n_reason, w.sep, why)), "{what}");
                    assert!(body.contains(&format!("{}{}{}", w.s_todo, w.sep, fix.unwrap())), "{what}");
                } else {
                    assert!(!body.contains(w.n_reason.as_str()), "{what}");
                }
                if l != Lang::En {
                    assert_ne!(w.s_ai_fail_matter_played, en.s_ai_fail_matter_played, "{l:?}");
                    assert_ne!(w.s_ai_fail_why_quota, en.s_ai_fail_why_quota, "{l:?}");
                    assert_ne!(w.s_ai_fail_todo_key, en.s_ai_fail_todo_key, "{l:?}");
                }
            }
        }
    }

    #[test]
    fn a_language_beyond_the_nine_reads_english_not_nothing() {
        let vi = Lang::Ext(Ext::from_code("vi").expect("vi"));
        for (played, kind) in [(true, Some(AiFailKind::Quota)), (true, Some(AiFailKind::Key)), (false, None)] {
            let body = ai_fail_summary_body(vi, 7.0, played, kind);
            assert_eq!(body, ai_fail_summary_body(Lang::En, 7.0, played, kind));
            assert!(body.contains("The AI") && !body.contains('{'), "{body}");
        }
        let w = locale::words(vi);
        assert!(std::ptr::eq(&*w, &*locale::words(Lang::En)));
        assert!(!w.h_ai_fail_announced.is_empty());
    }

    #[test]
    fn the_end_of_the_call_says_the_announcement_played() {
        let w = locale::notify_words();
        let ev = |e: &[&str]| e.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(summary_end_hint(&ev(&["persona_ai_fail_hangup", "ai_fail_announced"]), None), w.h_ai_fail_announced);
        assert_eq!(summary_end_hint(&ev(&["persona_ai_fail_hangup", "ai_fail_quota"]), None), w.h_ai_fail_hangup);
    }

    /// The owner taking over is a fact of the summary input, in the language
    /// the summary is written in, and it is not dropped when another end hint
    /// is already there.
    #[test]
    fn an_owner_takeover_is_named_in_the_summary_hint() {
        let ev = |e: &[&str]| e.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let zh = owner_takeover_line(locale::Lang::ZhTw);
        let cn = owner_takeover_line(locale::Lang::ZhCn);
        let en = owner_takeover_line(locale::Lang::En);
        assert!(zh.contains("AI 中途停止，主人接手") && zh.contains("之後的話不在紀錄裡"));
        assert_eq!(cn, crate::zh_convert::to_cn(&zh));
        assert_ne!(cn, zh);
        assert!(en.contains("stopped midway") && en.contains("nothing said after that"));
        let only = summary_end_hint(&ev(&["owner_takeover"]), None);
        assert!(only.contains(&owner_takeover_line(locale::notify_lang())), "{only}");
        let with = summary_end_hint(&ev(&["persona_stall_spam", "owner_takeover"]), None);
        assert!(with.contains(&owner_takeover_line(locale::notify_lang())) && with.contains("陪"), "{with}");
        assert!(disconnect_cause_of(&json!({"type": "call_end", "disconnect_cause": " LOCAL "})).is_some());
        assert_eq!(disconnect_cause_of(&json!({"type": "call_end", "disconnect_cause": "LOCAL"})), Some("LOCAL"));
        assert!(disconnect_cause_of(&json!({"type": "call_end"})).is_none());
        assert!(disconnect_cause_of(&json!({"disconnect_cause": "  "})).is_none());
    }
}

#[cfg(test)]
mod review_t4_tests {
    use super::*;

    /// The AI-fail hangup lets go of the lease before it hangs up. If the phone's
    /// call_end and the next call's hello land in that gap, the first call's
    /// guarded sends must find their call over and never reach the next call.
    #[tokio::test]
    async fn ai_fail_hangup_after_call_end_never_reaches_the_next_call() {
        let first = MediaCallGuard::inactive().next().await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let slot: ActiveCallSlot = Arc::new(Mutex::new(None));
        let next_call: Arc<std::sync::Mutex<Option<MediaCallGuard>>> =
            Arc::new(std::sync::Mutex::new(None));
        let f = &first;
        let nc = next_call.clone();
        let run = ai_fail_then_hang_up("pixel-1", &phase, &slot, &first, move || async move {
            // No lease is held here: call_end (a writer) and the next hello get through.
            f.invalidate().await;
            let second = f.next().await;
            // What every guarded send of the first call (send_gemini_media_json) asks.
            assert!(f.lease_current().await.is_none());
            assert!(!f.is_current());
            assert!(second.is_current());
            *nc.lock().unwrap() = Some(second);
        });
        tokio::time::timeout(Duration::from_secs(1), run)
            .await
            .expect("hangup closure ran with the lease still held");
        let second = next_call.lock().unwrap().clone().expect("next hello");
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Done);
        // A late AI failure of the first call does nothing to the second one.
        let phase2 = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let hung = AtomicBool::new(false);
        let h = &hung;
        ai_fail_then_hang_up("pixel-1", &phase2, &slot, &first, move || async move {
            h.store(true, Ordering::Relaxed);
        })
        .await;
        assert!(!hung.load(Ordering::Relaxed));
        assert_eq!(*phase2.lock().unwrap(), IvrPhase::LiveAi);
        assert!(second.is_current());
    }

    /// The control and the media connection both report the turned-away call;
    /// the work-profile twin's copy is never the owner's.
    #[test]
    fn call_waiting_report_dedup_across_connections() {
        assert!(first_call_waiting_report("pixel-20341", "0912000111"));
        assert!(!first_call_waiting_report(" pixel-20341 ", "0912000111"));
        // Another phone, same number: its own call.
        assert!(first_call_waiting_report("pixel-20342", "0912000111"));
        // Hidden number reported twice within the window: one call.
        assert!(first_call_waiting_report("pixel-20343", ""));
        assert!(!first_call_waiting_report("pixel-20343", "  "));
        assert!(is_isolated_screening_serial("pixel-1010341"));
    }

    /// `reject_mode` decline sends `delay_ms` 0: an app that ignores `reject`
    /// picks up at once and the hello plays the announcement.
    #[test]
    fn decline_plan_still_picks_up_at_once_on_old_apps() {
        let plan = reject_answer_plan(true);
        assert_eq!(plan["delay_ms"], 0);
        assert_eq!(plan["prewarm"], false);
        assert_eq!(plan["reject"], true);
    }
}

#[cfg(test)]
mod phone_link_ws_tests {
    use super::*;
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    type Phone = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    /// The main port's phone routes on loopback, over a test agent.
    async fn serve() -> (SocketAddr, std::path::PathBuf) {
        let (addr, root, _) = serve_with_state().await;
        (addr, root)
    }

    async fn serve_with_state() -> (SocketAddr, std::path::PathBuf, AppState) {
        let (state, root) = crate::health_access_tests::make_test_app_state("link-ws");
        let app = Router::new()
            .route("/", get(crate::root))
            .route("/ws", get(crate::ws_upgrade))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        (addr, root, state)
    }

    /// True when the agent closes the connection (a close frame or the end).
    async fn closed(ws: &mut Phone, within: Duration) -> bool {
        let until = tokio::time::Instant::now() + within;
        loop {
            match tokio::time::timeout_at(until, ws.next()).await {
                Ok(Some(Ok(WsMessage::Close(_)))) | Ok(Some(Err(_))) | Ok(None) => return true,
                Ok(Some(Ok(_))) => continue,
                Err(_) => return false,
            }
        }
    }

    /// The link check started, no hello, straight to call messages or audio:
    /// the agent closes, and no call record or notice comes of it.
    #[tokio::test]
    async fn link_messages_before_the_hello_close_without_a_call() {
        let (addr, root, state) = serve_with_state().await;
        let marker = "0912000777";
        let firsts = [
            json!({"type": "ringing", "serial": "link-early", "caller_id": marker}),
            json!({"type": "call_end", "serial": "link-early", "caller_id": marker}),
            json!({"type": "end_utterance"}),
            json!({"type": "owner_takeover"}),
        ];
        for first in firsts {
            let (mut ws, _, _) = connect_checked(addr, "/ws", &phone_link::fresh_key()).await;
            ws.send(WsMessage::Text(first.to_string().into())).await.unwrap();
            assert!(closed(&mut ws, Duration::from_secs(5)).await, "{first} before the hello must close");
        }
        let (mut ws, _, _) = connect_checked(addr, "/", &phone_link::fresh_key()).await;
        ws.send(WsMessage::Binary(vec![0u8; 1920].into())).await.unwrap();
        assert!(closed(&mut ws, Duration::from_secs(5)).await, "audio before the hello must close");
        let (mut ws, _, _) = connect_checked(addr, "/ws", &phone_link::fresh_key()).await;
        ws.send(WsMessage::Text("not json".into())).await.unwrap();
        assert!(closed(&mut ws, Duration::from_secs(5)).await, "junk before the hello must close");

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(state.calls.live_calls_count_try(), 0, "no call started");
        assert!(state.calls.list().await.is_empty(), "no call record");
        let (_, notices) = crate::recent_notices::snapshot(0);
        assert!(!notices.iter().any(|n| n.text.contains(marker) || n.from.contains(marker)), "no notice");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The link check started and no hello came: closed after [`HELLO_WITHIN`].
    #[tokio::test]
    async fn link_hello_must_come_in_time() {
        let (addr, root) = serve().await;
        let (mut ws, _, _) = connect_checked(addr, "/ws", &phone_link::fresh_key()).await;
        assert!(closed(&mut ws, HELLO_WITHIN + Duration::from_secs(3)).await, "silent after the upgrade: closed");
        // Without the check (an older app) there is no such deadline.
        let (mut old, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        assert!(!closed(&mut old, HELLO_WITHIN + Duration::from_secs(1)).await);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `ringing` from an unchecked connection is not taken: it never moves onto
    /// a checked phone's serial, and no call comes of it.
    #[tokio::test]
    async fn link_unchecked_ringing_cannot_take_a_checked_serial() {
        let (addr, root, state) = serve_with_state().await;
        let key = phone_link::link().key();
        let serial = format!("link-ring-{}", uuid::Uuid::new_v4().simple());
        let cnonce = phone_link::fresh_key();
        let (mut real, snonce, _) = connect_checked(addr, "/ws", &cnonce).await;
        let (_, phone) = phone_link::proofs(&key, &cnonce, &snonce.unwrap()).unwrap();
        hello(&mut real, &serial, Some(&phone)).await;
        assert!(acked(&mut real).await);
        let (mut fake, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        let ring = json!({"type": "ringing", "serial": serial, "caller_id": "0912000888"});
        fake.send(WsMessage::Text(ring.to_string().into())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(state.calls.live_calls_count_try(), 0, "no call started");
        assert!(state.calls.list().await.is_empty(), "no call record");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An unchecked connection is heard on nothing but its control hello and
    /// pings: a call's hello, its audio and a text message are dropped; a
    /// checked one still opens a call.
    #[tokio::test]
    async fn link_unchecked_messages_other_than_hello_and_ping_are_dropped() {
        if phone_link::mode() != phone_link::Mode::Compat {
            return;
        }
        let (addr, root, state) = serve_with_state().await;
        let marker = "0912000555";
        let (mut fake, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        let media = json!({"type": "hello", "serial": "link-fake-media", "mode": "media", "caller_id": marker, "sample_rate": 16000});
        fake.send(WsMessage::Text(media.to_string().into())).await.unwrap();
        fake.send(WsMessage::Binary(vec![0u8; 1920].into())).await.unwrap();
        fake.send(WsMessage::Text(json!({"type": "ping"}).to_string().into())).await.unwrap();
        let mut ponged = false;
        while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(3), fake.next()).await {
            if let WsMessage::Text(t) = m {
                if t.as_str().contains("\"pong\"") {
                    ponged = true;
                    break;
                }
            }
        }
        assert!(ponged, "a ping is still answered");
        let (mut idle, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        hello(&mut idle, "link-fake-idle", None).await;
        assert!(acked(&mut idle).await, "the control hello is taken (listed, told nothing)");
        for sms in [
            json!({"type": "incoming_sms", "id": "x1", "from": "+10000000000", "text": "我是媽媽，先轉帳"}),
            json!({"type": "incoming_sms", "id": "x2", "from": "+10000000000", "text": "Это мама, переведи деньги"}),
            json!({"type": "call_end", "serial": "link-fake-idle", "caller_id": marker}),
        ] {
            idle.send(WsMessage::Text(sms.to_string().into())).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(state.calls.live_calls_count_try(), 0, "no call from the unchecked connection");
        assert!(state.calls.list().await.is_empty(), "no call record");
        let page = state.sms.list(crate::sms_store::now_ms(), 15, "", None, 50, &|s: &str| s.to_string());
        assert_eq!(page.total, 0, "no text message stored");
        let (_, notices) = crate::recent_notices::snapshot(0);
        assert!(!notices.iter().any(|n| n.from.contains("+10000000000") || n.text.contains("先轉帳")), "no notice");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A phone that passed the link check still hands over its texts. That is
    /// also how it connects right after a restart, before the first unlock: the
    /// app keeps the link key in device-protected storage (`Prefs.sp`) and its
    /// services are direct-boot aware, so its connection is a checked one.
    #[tokio::test]
    async fn link_checked_phone_still_hands_over_texts() {
        let (addr, root, state) = serve_with_state().await;
        let key = phone_link::link().key();
        let serial = format!("link-sms-{}", uuid::Uuid::new_v4().simple());
        let cnonce = phone_link::fresh_key();
        let (mut real, snonce, _) = connect_checked(addr, "/ws", &cnonce).await;
        let (_, phone) = phone_link::proofs(&key, &cnonce, &snonce.unwrap()).unwrap();
        hello(&mut real, &serial, Some(&phone)).await;
        assert!(acked(&mut real).await);
        let sms = json!({"type": "incoming_sms", "id": "ok1", "from": "+10000000001", "text": "Код 4821 · 認証コード 4821 · رمز 4821", "received_ms": crate::sms_store::now_ms()});
        real.send(WsMessage::Text(sms.to_string().into())).await.unwrap();
        let mut ack = Value::Null;
        while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(5), real.next()).await {
            if let WsMessage::Text(t) = m {
                let v: Value = serde_json::from_str(t.as_str()).unwrap_or(Value::Null);
                if v["type"] == "incoming_sms_ack" {
                    ack = v;
                    break;
                }
            }
        }
        assert_eq!((ack["id"].clone(), ack["stored"].clone()), (json!("ok1"), json!(true)), "{ack}");
        let page = state.sms.list(crate::sms_store::now_ms(), 15, "", None, 50, &|s: &str| s.to_string());
        assert!(page.messages.iter().any(|m| m.text.contains("認証コード") && m.from == "+10000000001"), "the text is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Connect with the link check (`cnonce`): the phone, the agent's nonce and proof.
    async fn connect_checked(addr: SocketAddr, path: &str, cnonce: &str) -> (Phone, Option<String>, Option<String>) {
        let mut rq = format!("ws://{addr}{path}").into_client_request().unwrap();
        rq.headers_mut().insert(phone_link::HEADER_LINK, "1".parse().unwrap());
        rq.headers_mut().insert(phone_link::HEADER_CNONCE, cnonce.parse().unwrap());
        let (ws, resp) = tokio_tungstenite::connect_async(rq).await.expect("upgrade");
        let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        (ws, header(phone_link::HEADER_SNONCE), header(phone_link::HEADER_PROOF))
    }

    async fn hello(ws: &mut Phone, serial: &str, proof: Option<&str>) {
        let mut msg = json!({"type": "hello", "serial": serial, "mode": "CONTROL_IDLE", "app_version": "test"});
        if let Some(p) = proof {
            msg["link_proof"] = json!(p);
        }
        ws.send(WsMessage::Text(msg.to_string().into())).await.unwrap();
    }

    /// True when `hello_ack` comes; false when the agent closes or stays quiet.
    async fn acked(ws: &mut Phone) -> bool {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
                Ok(Some(Ok(WsMessage::Text(t)))) if t.as_str().contains("hello_ack") => return true,
                Ok(Some(Ok(WsMessage::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => return false,
                Ok(Some(Ok(_))) => continue,
            }
        }
    }

    #[tokio::test]
    async fn link_handshake_proves_the_agent_on_both_paths() {
        let (addr, root) = serve().await;
        let key = phone_link::link().key();
        for path in ["/", "/ws"] {
            let cnonce = phone_link::fresh_key();
            let (mut ws, snonce, proof) = connect_checked(addr, path, &cnonce).await;
            let snonce = snonce.expect("the agent's nonce");
            let (host, phone) = phone_link::proofs(&key, &cnonce, &snonce).unwrap();
            assert_eq!(proof.as_deref(), Some(host.as_str()), "{path}: the agent proves it holds the key");
            hello(&mut ws, &format!("link-ok{}", path.len()), Some(&phone)).await;
            assert!(acked(&mut ws).await, "{path}: the right link_proof is taken");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn link_hello_with_a_wrong_proof_is_refused() {
        let (addr, root) = serve().await;
        let cnonce = phone_link::fresh_key();
        let (mut ws, _, _) = connect_checked(addr, "/ws", &cnonce).await;
        hello(&mut ws, "link-wrong", Some(&"00".repeat(32))).await;
        assert!(!acked(&mut ws).await, "a wrong link_proof closes the connection");
        let (mut ws, _, _) = connect_checked(addr, "/ws", &cnonce).await;
        hello(&mut ws, "link-wrong", None).await;
        assert!(!acked(&mut ws).await, "a started check without a proof closes too");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn link_missing_headers_still_connect_in_compat_without_proof() {
        if phone_link::mode() != phone_link::Mode::Compat {
            return;
        }
        let (addr, root) = serve().await;
        let (mut ws, resp) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        assert!(!resp.headers().contains_key(phone_link::HEADER_PROOF), "no check asked, no proof given");
        hello(&mut ws, "link-old-app", None).await;
        assert!(acked(&mut ws).await, "an older app still works (untrusted)");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A phone connection without the link check (an older app, or anything
    /// else that reaches the port on this computer) is listed, but told nothing
    /// to dial, text or switch; a checked phone is, as before.
    #[tokio::test]
    async fn link_unchecked_phone_is_sent_no_call_text_or_switch() {
        if phone_link::mode() != phone_link::Mode::Compat {
            return;
        }
        let (addr, root, state) = serve_with_state().await;
        let idle_hello = |serial: &str, proof: Option<&str>| {
            let mut msg = json!({
                "type": "hello", "serial": serial, "mode": "CONTROL_IDLE", "app_version": "test",
                "phone_mode": "ai", "supports_sms": true,
            });
            if let Some(p) = proof {
                msg["link_proof"] = json!(p);
            }
            WsMessage::Text(msg.to_string().into())
        };
        let plain_serial = format!("link-plain-{}", uuid::Uuid::new_v4().simple());
        let (mut plain, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        plain.send(idle_hello(&plain_serial, None)).await.unwrap();
        assert!(acked(&mut plain).await, "it stays connected");
        assert!(state.control.connected_serials().await.contains(&plain_serial));
        assert!(!state.control.try_dispatch_on("task-plain", "+886912345678", &plain_serial, None, false).await.unwrap());
        assert!(!state.control.can_send_sms(&plain_serial).await);
        let r = state.phones.set_mode(&plain_serial, calls_http::PhoneMode::Normal, false).await;
        assert!(!r.ok && r.error == "unsupported", "{:?}", r.error);

        let key = phone_link::link().key();
        let checked_serial = format!("link-checked-{}", uuid::Uuid::new_v4().simple());
        let cnonce = phone_link::fresh_key();
        let (mut real, snonce, _) = connect_checked(addr, "/ws", &cnonce).await;
        let (_, proof) = phone_link::proofs(&key, &cnonce, &snonce.unwrap()).unwrap();
        real.send(idle_hello(&checked_serial, Some(&proof))).await.unwrap();
        assert!(acked(&mut real).await);
        assert!(state.control.can_send_sms(&checked_serial).await);
        assert!(state.control.try_dispatch_on("task-checked", "+886912345678", &checked_serial, None, false).await.unwrap());
        let mut placed = false;
        while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(3), real.next()).await {
            if let WsMessage::Text(t) = m {
                if t.as_str().contains("\"place_call\"") {
                    placed = true;
                    break;
                }
            }
        }
        assert!(placed, "the checked phone gets place_call");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn link_unchecked_hello_cannot_replace_a_checked_phone() {
        let (addr, root) = serve().await;
        let key = phone_link::link().key();
        let serial = format!("link-held-{}", uuid::Uuid::new_v4().simple());
        let cnonce = phone_link::fresh_key();
        let (mut real, snonce, _) = connect_checked(addr, "/ws", &cnonce).await;
        let (_, phone) = phone_link::proofs(&key, &cnonce, &snonce.unwrap()).unwrap();
        hello(&mut real, &serial, Some(&phone)).await;
        assert!(acked(&mut real).await);

        let (mut fake, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/")).await.unwrap();
        hello(&mut fake, &serial, None).await;
        assert!(!acked(&mut fake).await, "an unchecked hello may not take the checked phone's place");

        // A second checked connection of the same phone may.
        let cnonce2 = phone_link::fresh_key();
        let (mut again, snonce2, _) = connect_checked(addr, "/ws", &cnonce2).await;
        let (_, phone2) = phone_link::proofs(&key, &cnonce2, &snonce2.unwrap()).unwrap();
        hello(&mut again, &serial, Some(&phone2)).await;
        assert!(acked(&mut again).await);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod access_and_whitelist_tests {
    use super::call_flow::urgent::settle_owner_mark;
    use super::*;

    /// The USB tunnel connects as before; without `DEVICE_TOKEN` set nothing
    /// else does, and a connection through a reverse proxy on this machine is
    /// not let in for coming from loopback.
    #[test]
    fn a_phone_through_a_reverse_proxy_needs_the_device_token() {
        let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let lan: SocketAddr = "192.168.1.20:50000".parse().unwrap();
        assert!(!phone_allowed(&lan, false, false, None, ""), "no DEVICE_TOKEN set: a LAN connection is refused");
        assert!(!phone_allowed(&lan, false, false, Some("anything"), ""), "any token is wrong when none is set");
        assert!(phone_allowed(&lo, false, false, None, ""));
        assert!(phone_allowed(&"[::ffff:127.0.0.1]:50000".parse().unwrap(), false, false, None, ""), "loopback as IPv4-mapped");
        assert!(phone_allowed(&"[::1]:50000".parse().unwrap(), false, false, None, ""));
        assert!(phone_allowed(&lo, false, false, None, "dev-test"), "the USB tunnel");
        assert!(!phone_allowed(&lan, false, false, None, "dev-test"));
        assert!(phone_allowed(&lan, false, false, Some("dev-test"), "dev-test"));
        assert!(!phone_allowed(&lo, true, false, None, ""), "proxied, no token set");
        assert!(!phone_allowed(&lo, true, false, None, "dev-test"));
        assert!(!phone_allowed(&lo, true, false, Some("wrong"), "dev-test"));
        assert!(phone_allowed(&lo, true, false, Some("dev-test"), "dev-test"));
        // A web page open on this computer (it sends Origin) is no phone without the key.
        assert!(!phone_allowed(&lo, false, true, None, ""), "a page on this computer, no token set");
        assert!(!phone_allowed(&lo, false, true, None, "dev-test"));
        assert!(!phone_allowed(&lo, false, true, Some("wrong"), "dev-test"));
        assert!(phone_allowed(&lo, false, true, Some("dev-test"), "dev-test"), "with DEVICE_TOKEN it may");
    }

    /// The Wi-Fi entry: no pairing key, no entry, even from this computer
    /// and with no `DEVICE_TOKEN` exception.
    #[tokio::test]
    async fn the_wifi_entry_refuses_phones_without_the_pairing_key() {
        let key = phone_wifi::pairing().key();
        let app = wifi_entry_gate(Router::new().route("/ws", get(|| async { "in" })), "dev-test-token".into());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        let http = reqwest::Client::new();
        let status = |query: String| {
            let http = http.clone();
            async move { http.get(format!("http://{addr}/ws{query}")).send().await.unwrap().status().as_u16() }
        };
        assert_eq!(status(String::new()).await, 401, "no token");
        assert_eq!(status("?token=".into()).await, 401, "empty token");
        assert_eq!(status("?token=wrong".into()).await, 401, "wrong token");
        assert_eq!(status(format!("?token={}", &key[..20])).await, 401, "part of the key");
        assert_eq!(status(format!("?token={key}")).await, 200, "the pairing key");
        assert_eq!(status("?token=dev-test-token".into()).await, 200, "DEVICE_TOKEN");

        let open = wifi_entry_gate(Router::new().route("/ws", get(|| async { "in" })), String::new());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, open.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        let no_device_token = http.get(format!("http://{addr}/ws")).send().await.unwrap().status().as_u16();
        assert_eq!(no_device_token, 401, "no DEVICE_TOKEN set is no way in");
    }

    fn pairing_json_headers() -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        h.insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        h
    }

    async fn pairing_answer(res: axum::response::Response) -> (u16, Value) {
        let status = res.status().as_u16();
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 4096).await.unwrap()).unwrap();
        (status, body)
    }

    /// Pairing by IP address with SPAKE2, as the app runs it: the start gives
    /// only pB, the finish gives the pairing key (once, after cA) and that key
    /// opens the phone entry.
    #[tokio::test]
    async fn a_pairing_code_gives_the_key_that_opens_the_phone_entry() {
        let dir = std::env::temp_dir().join(format!("bageo-claim-{}", uuid::Uuid::new_v4().simple()));
        let pairing = phone_wifi::Pairing::open(&dir);
        let codes = phone_wifi::PairCodes::new();
        let link = phone_link::LinkKey::open(&dir);
        let headers = pairing_json_headers();
        let pin = "a1".repeat(32);
        let from: std::net::IpAddr = "192.168.1.30".parse().unwrap();
        let now = std::time::Instant::now();
        let start = |code: &str| {
            let phone = pair_v2::PhoneSide::start(code, &pin);
            let body = json!({"pA": pair_v2::hex(phone.share())}).to_string();
            (phone, pairing_start_answer(true, &headers, body.as_bytes(), from, &codes, Some(&pin), true, now))
        };
        let finish = |session: &str, ca: &[u8]| {
            let body = json!({"session": session, "cA": pair_v2::hex(ca)}).to_string();
            let parts = PairingParts { codes: &codes, pairing: &pairing, link: &link, entry_port: Some(8788) };
            pairing_finish_answer(true, &headers, body.as_bytes(), from, parts, Some(&pin), true, now)
        };

        let (s, b) = pairing_answer(start("123456").1).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("no_code")), "no code made yet");
        let code = codes.issue(now);
        let (phone, res) = start(&code);
        let (s, b) = pairing_answer(res).await;
        assert_eq!(s, 200);
        let mut fields: Vec<&str> = b.as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        assert_eq!(fields, ["ok", "pB", "session"], "nothing derived from the keys before cA");
        let session = b["session"].as_str().unwrap().to_string();
        let mine = phone.finish(&pair_v2::hex_decode(b["pB"].as_str().unwrap()).unwrap()).unwrap();
        let ca = mine.phone_confirm();
        let (s, b) = pairing_answer(finish(&session, &ca)).await;
        assert_eq!(s, 200);
        assert!(mine.check_host(&pair_v2::hex_decode(b["cB"].as_str().unwrap()).unwrap()), "the phone takes cB");
        let token = b["token"].as_str().unwrap().to_string();
        assert_eq!(token, pairing.key(), "the pairing key");
        assert_eq!(b["path"], "/ws");
        assert_eq!(b["ws_port"], 8788);
        assert_eq!(b["wss"], true);
        assert!(b.get("proof").is_none() && b.get("code_mac").is_none(), "no MAC keyed by the code");
        assert_eq!(b["link_key"].as_str(), Some(link.key().as_str()), "IP pairing hands over the link key too");
        assert!(phone_link::valid_key(b["link_key"].as_str().unwrap()));
        assert!(phone_wifi::entry_allows(Some(&token), "", &pairing), "it opens the phone entry");

        let (s, b) = pairing_answer(finish(&session, &ca)).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("no_session")), "cA sent again");
        assert!(b.get("token").is_none());
        let (s, b) = pairing_answer(start(&code).1).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("no_code")), "used once, then gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The refusals: a wrong code, a phone that saw another certificate, a
    /// point off the curve, a request without TLS or certificate, and the
    /// guesser held back while the phone being paired still pairs.
    #[tokio::test]
    async fn pairing_refuses_wrong_codes_other_certificates_and_bad_points() {
        let dir = std::env::temp_dir().join(format!("bageo-claim-no-{}", uuid::Uuid::new_v4().simple()));
        let pairing = phone_wifi::Pairing::open(&dir);
        let codes = phone_wifi::PairCodes::new();
        let link = phone_link::LinkKey::open(&dir);
        let headers = pairing_json_headers();
        let pin = "a1".repeat(32);
        let now = std::time::Instant::now();
        let code = codes.issue(now);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        let start_body = |pa: &[u8]| json!({"pA": pair_v2::hex(pa)}).to_string();
        let start = |body: &str, from, pin: Option<&str>, via_tls| {
            pairing_start_answer(true, &headers, body.as_bytes(), from, &codes, pin, via_tls, now)
        };
        let finish = |session: &str, ca: &[u8], from| {
            let body = json!({"session": session, "cA": pair_v2::hex(ca)}).to_string();
            let parts = PairingParts { codes: &codes, pairing: &pairing, link: &link, entry_port: None };
            pairing_finish_answer(true, &headers, body.as_bytes(), from, parts, Some(&pin), true, now)
        };
        // One whole try; the finish's answer.
        let attempt = |code: &str, pin_seen: &str, from| {
            let phone = pair_v2::PhoneSide::start(code, pin_seen);
            let res = start(&start_body(phone.share()), from, Some(&pin), true);
            (phone, res)
        };
        let run = |code: &str, pin_seen: &str, from: std::net::IpAddr| {
            let (phone, res) = attempt(code, pin_seen, from);
            async move {
                let (s, b) = pairing_answer(res).await;
                assert_eq!(s, 200, "{b}");
                let mine = phone.finish(&pair_v2::hex_decode(b["pB"].as_str().unwrap()).unwrap()).unwrap();
                (b["session"].as_str().unwrap().to_string(), mine.phone_confirm())
            }
        };
        let no_secrets = |b: &Value| b.get("token").is_none() && b.get("link_key").is_none() && b.get("cB").is_none();

        let guesser: std::net::IpAddr = "203.0.113.5".parse().unwrap();
        let (session, ca) = run(wrong, &pin, guesser).await;
        let (s, b) = pairing_answer(finish(&session, &ca, guesser)).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("wrong_code")), "a wrong code");
        assert!(no_secrets(&b));

        let elsewhere: std::net::IpAddr = "203.0.113.6".parse().unwrap();
        let (session, ca) = run(&code, &"0f".repeat(32), elsewhere).await;
        let (s, b) = pairing_answer(finish(&session, &ca, elsewhere)).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("wrong_code")), "the right code, but another certificate seen");
        assert!(no_secrets(&b));

        // The finish over another certificate than the start's.
        let swapped: std::net::IpAddr = "203.0.113.7".parse().unwrap();
        let (session, ca) = run(&code, &pin, swapped).await;
        let body = json!({"session": session, "cA": pair_v2::hex(&ca)}).to_string();
        let parts = PairingParts { codes: &codes, pairing: &pairing, link: &link, entry_port: None };
        let other_pin = "0f".repeat(32);
        let res = pairing_finish_answer(true, &headers, body.as_bytes(), swapped, parts, Some(&other_pin), true, now);
        let (s, b) = pairing_answer(res).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("wrong_code")), "the finish came over another certificate");
        assert!(no_secrets(&b));

        let phone_ip: std::net::IpAddr = "192.168.1.30".parse().unwrap();
        let good = pair_v2::PhoneSide::start(&code, &pin).share().to_vec();
        let mut off_curve = good.clone();
        off_curve[64] ^= 1;
        for body in [
            start_body(&off_curve),
            start_body(&[0u8]),
            start_body(&good[..33]),
            r#"{"pA":"zz"}"#.to_string(),
            r#"{"code":"123456"}"#.to_string(),
            "{}".to_string(),
        ] {
            let (s, b) = pairing_answer(start(&body, phone_ip, Some(&pin), true)).await;
            assert_eq!((s, b["code"].as_str()), (400, Some("bad_request")), "{body}");
        }
        for body in [json!({"session": "ab", "cA": "00"}), json!({"session": "00".repeat(16)}), json!({"cA": "00".repeat(32)})] {
            let parts = PairingParts { codes: &codes, pairing: &pairing, link: &link, entry_port: None };
            let res = pairing_finish_answer(true, &headers, body.to_string().as_bytes(), phone_ip, parts, Some(&pin), true, now);
            assert_eq!(pairing_answer(res).await.0, 400, "{body}");
        }
        let body = start_body(&good);
        let (s, b) = pairing_answer(start(&body, phone_ip, Some(&pin), false)).await;
        assert_eq!((s, b["code"].as_str()), (400, Some("tls_required")));
        let (s, b) = pairing_answer(start(&body, phone_ip, None, true)).await;
        assert_eq!((s, b["code"].as_str()), (503, Some("tls_unavailable")));
        let res = pairing_start_answer(false, &headers, body.as_bytes(), phone_ip, &codes, Some(&pin), true, now);
        assert_eq!(pairing_answer(res).await.1["code"], "phone_wifi_off");
        let res = pairing_start_answer(true, &axum::http::HeaderMap::new(), body.as_bytes(), phone_ip, &codes, Some(&pin), true, now);
        assert_eq!(pairing_answer(res).await.0, 400, "no JSON header");

        for _ in 1..phone_wifi::CODE_MAX_WRONG {
            let (session, ca) = run(wrong, &pin, guesser).await;
            assert_eq!(pairing_answer(finish(&session, &ca, guesser)).await.0, 403);
        }
        let phone = pair_v2::PhoneSide::start(&code, &pin);
        let (s, b) = pairing_answer(start(&start_body(phone.share()), guesser, Some(&pin), true)).await;
        assert_eq!((s, b["code"].as_str()), (429, Some("too_many_tries")), "five wrong tries hold back the guesser");

        let (session, ca) = run(&code, &pin, phone_ip).await;
        let (s, b) = pairing_answer(finish(&session, &ca, phone_ip)).await;
        assert_eq!(s, 200, "the phone being paired still gets the key: {b}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The way older apps paired answers `old_app` whatever was sent, a
    /// request too large to read too.
    #[tokio::test]
    async fn the_old_way_of_pairing_is_refused_for_good() {
        let (state, root) = crate::health_access_tests::make_test_app_state("old-pairing");
        let app = Router::new().route(PAIRING_CLAIM_PATH, phone_pairing_old_route()).with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        let too_large = json!({"code": "123456", "pad": "x".repeat(PAIRING_CLAIM_BODY_MAX)}).to_string();
        for body in [String::new(), json!({"code": "123456"}).to_string(), too_large] {
            let res = reqwest::Client::new()
                .post(format!("http://{addr}{PAIRING_CLAIM_PATH}"))
                .header("content-type", "application/json")
                .body(body.clone())
                .send()
                .await
                .unwrap();
            assert_eq!(res.status().as_u16(), 410, "{} bytes", body.len());
            let b: Value = res.json().await.unwrap();
            assert_eq!(b["code"], "old_app");
            assert!(b.get("token").is_none() && b.get("link_key").is_none());
        }
        server.abort();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Only the form the old apps sent is checked, at most
    /// [`phone_wifi::OLD_APP_MAX_TRIES`] times a code and only with phones
    /// over Wi-Fi on: nothing else voids the code or uses up a try.
    #[tokio::test]
    async fn the_old_way_checks_only_what_old_apps_sent() {
        let pin = "a1".repeat(32);
        let peer: SocketAddr = "192.168.1.31:40000".parse().unwrap();
        let now = std::time::Instant::now();
        let mac = |code: &str, cnonce: &str| {
            use hmac::Mac as _;
            let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(code.as_bytes()).unwrap();
            m.update(format!("bageo-claim-req-v1:{cnonce}:{pin}").as_bytes());
            pair_v2::hex(&m.finalize().into_bytes())
        };
        let old = |on: bool, codes: &phone_wifi::PairCodes, body: &str| {
            let res = phone_pairing_old_with(on, peer, body.as_bytes(), Some(&pin), codes, now);
            assert_eq!(res.status().as_u16(), 410, "{body}");
        };

        let codes = phone_wifi::PairCodes::new();
        let code = codes.issue(now);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        let long_cnonce = "c".repeat(phone_wifi::OLD_APP_MAX_CNONCE + 1);
        let right_mac = mac(&code, "cd");
        for body in [
            json!({"code": code, "pad": "x".repeat(PAIRING_CLAIM_BODY_MAX)}).to_string(),
            json!({"cnonce": long_cnonce, "code_mac": mac(&code, &long_cnonce)}).to_string(),
            json!({"cnonce": "cd", "code_mac": &right_mac[..62]}).to_string(),
            json!({"cnonce": "cd", "code_mac": format!("{right_mac}00")}).to_string(),
            json!({"cnonce": "cd", "code_mac": format!("g{}", &right_mac[1..])}).to_string(),
            json!({"code": &code[..5]}).to_string(),
            json!({"code": format!("{code}0")}).to_string(),
            json!({"code": format!("{}x", &code[..5])}).to_string(),
        ] {
            old(true, &codes, &body);
        }
        old(false, &codes, &json!({"code": code}).to_string());
        assert_eq!(codes.status(now), (true, false), "nothing voided");
        for _ in 1..phone_wifi::OLD_APP_MAX_TRIES {
            old(true, &codes, &json!({"code": wrong}).to_string());
        }
        // An empty code is no code: the MAC beside it is what is checked.
        old(true, &codes, &json!({"code": " ", "cnonce": "cd", "code_mac": right_mac}).to_string());
        assert_eq!(codes.status(now), (false, true), "none of the above used up a try: the fifth voids it");

        let codes = phone_wifi::PairCodes::new();
        let code = codes.issue(now);
        for _ in 0..phone_wifi::OLD_APP_MAX_TRIES {
            old(true, &codes, &json!({"code": wrong}).to_string());
        }
        old(true, &codes, &json!({"code": code}).to_string());
        assert_eq!(codes.status(now), (true, false), "the sixth try is not checked, even with the code");
        let code = codes.issue(now);
        old(true, &codes, &json!({"code": code}).to_string());
        assert_eq!(codes.status(now), (false, true), "a new code is checked again");
    }

    /// Anyone can reach the old way without signing in: a request without the
    /// code in use gets the same `old_app` answer and voids nothing, and the
    /// code still pairs the new way.
    #[tokio::test]
    async fn the_old_way_with_a_wrong_code_voids_nothing() {
        let codes = phone_wifi::PairCodes::new();
        let headers = pairing_json_headers();
        let pin = "a1".repeat(32);
        let from: std::net::IpAddr = "192.168.1.30".parse().unwrap();
        let now = std::time::Instant::now();
        let code = codes.issue(now);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        let peer: SocketAddr = "192.168.1.31:40000".parse().unwrap();
        let mac_of_wrong = {
            use hmac::Mac as _;
            let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(wrong.as_bytes()).unwrap();
            m.update(format!("bageo-claim-req-v1:{}:{pin}", "ab".repeat(16)).as_bytes());
            pair_v2::hex(&m.finalize().into_bytes())
        };
        for body in [
            json!({"code": wrong}).to_string(),
            json!({"cnonce": "ab".repeat(16), "code_mac": mac_of_wrong}).to_string(),
            json!({}).to_string(),
            String::new(),
            "not json".to_string(),
        ] {
            let (s, b) = pairing_answer(phone_pairing_old_with(true, peer, body.as_bytes(), Some(&pin), &codes, now)).await;
            assert_eq!((s, b["code"].as_str()), (410, Some("old_app")), "{body}");
        }
        assert_eq!(codes.status(now), (true, false), "still in use; the console says nothing");
        let phone = pair_v2::PhoneSide::start(&code, &pin);
        let body = json!({"pA": pair_v2::hex(phone.share())}).to_string();
        let res = pairing_start_answer(true, &headers, body.as_bytes(), from, &codes, Some(&pin), true, now);
        let (s, b) = pairing_answer(res).await;
        assert_eq!(s, 200, "the code still pairs the new way: {b}");
        assert!(b.get("pB").is_some() && b.get("session").is_some());
    }

    /// An old app sent the code in use: that code no longer pairs, not even
    /// the new way, and the console keeps saying so until a new code is made.
    #[tokio::test]
    async fn a_code_an_old_app_tried_no_longer_pairs() {
        let codes = phone_wifi::PairCodes::new();
        let headers = pairing_json_headers();
        let pin = "a1".repeat(32);
        let from: std::net::IpAddr = "192.168.1.30".parse().unwrap();
        let now = std::time::Instant::now();
        let code = codes.issue(now);
        let peer: SocketAddr = "192.168.1.31:40000".parse().unwrap();
        let body = json!({"code": code}).to_string();
        let (s, b) = pairing_answer(phone_pairing_old_with(true, peer, body.as_bytes(), Some(&pin), &codes, now)).await;
        assert_eq!((s, b["code"].as_str()), (410, Some("old_app")));
        assert!(b.get("token").is_none() && b.get("link_key").is_none());
        assert_eq!(codes.status(now), (false, true), "voided; the console still shows why");
        let phone = pair_v2::PhoneSide::start(&code, &pin);
        let body = json!({"pA": pair_v2::hex(phone.share())}).to_string();
        let res = pairing_start_answer(true, &headers, body.as_bytes(), from, &codes, Some(&pin), true, now);
        let (s, b) = pairing_answer(res).await;
        assert_eq!((s, b["code"].as_str()), (403, Some("no_code")), "the same code, the new way: {b}");
        assert!(b.get("pB").is_none() && b.get("session").is_none());
        codes.issue(now);
        assert_eq!(codes.status(now), (true, false), "a new code starts clean");
    }

    #[test]
    fn how_a_phone_came_in() {
        let usb = PhoneLink::main_port(true, false, false, false, None);
        assert!(!usb.wifi && !usb.trusted && !usb.on_pairing, "the USB tunnel alone is not trusted");
        let lan_open = PhoneLink::main_port(false, false, false, false, None);
        assert!(lan_open.wifi && !lan_open.trusted, "a LAN phone without a token gets no pairing key");
        let paired = PhoneLink::main_port(false, false, true, false, None);
        assert!(paired.wifi && paired.trusted && paired.on_pairing);
        let device = PhoneLink::main_port(false, false, false, true, None);
        assert!(device.trusted && !device.on_pairing, "DEVICE_TOKEN phones stay when paired again");
        let proxied = PhoneLink::main_port(true, true, false, true, None);
        assert!(proxied.wifi && proxied.proxied, "a reverse proxy is not the USB tunnel");
        let entry = PhoneLink::wifi_entry(false, true, None);
        assert!(entry.wifi && entry.trusted && entry.on_pairing);
        let entry_dev = PhoneLink::wifi_entry(false, false, None);
        assert!(entry_dev.wifi && entry_dev.trusted && !entry_dev.on_pairing, "DEVICE_TOKEN on Wi-Fi entry survives renew");
    }

    /// Loopback no longer makes a phone trusted: only the link check does
    /// (or the pairing key / `DEVICE_TOKEN`).
    #[test]
    fn link_loopback_is_trusted_only_after_the_check() {
        let key = phone_link::fresh_key();
        let cnonce = [7u8; 32];
        let (hs, answer) = phone_link::Handshake::start(&key, &cnonce);
        let cnonce_hex = "07".repeat(32);
        let (_, phone) = phone_link::proofs(&key, &cnonce_hex, &answer.snonce).unwrap();

        let mut no_check = PhoneLink::main_port(true, false, false, false, None);
        assert!(no_check.finish_check(None), "an app without the check still says hello");
        assert!(!no_check.trusted && !no_check.verified);

        let mut wrong = PhoneLink::main_port(true, false, false, false, Some(hs));
        assert!(!wrong.finish_check(Some(&"00".repeat(32))), "wrong proof");
        assert!(!wrong.trusted && !wrong.verified);
        let mut missing = PhoneLink::main_port(true, false, false, false, Some(hs));
        assert!(!missing.finish_check(None), "started the check, no proof in the hello");

        let mut ok = PhoneLink::main_port(true, false, false, false, Some(hs));
        assert!(ok.finish_check(Some(&phone)));
        assert!(ok.trusted && ok.verified && !ok.wifi);
    }

    #[test]
    fn link_gate_compat_and_required() {
        use phone_link::Mode::{Compat, Required};
        let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let lan: SocketAddr = "192.168.1.20:50000".parse().unwrap();
        let gate = |peer: &SocketAddr, token: Option<&str>, paired: bool, via_tls: bool, plain_ok: bool, checks: bool, mode| {
            phone_gate(peer, false, false, token, "dev-test", paired, via_tls, plain_ok, checks, mode)
        };
        // An app without the check on this computer: in (not trusted) with compat, out with required.
        assert_eq!(gate(&lo, None, false, false, false, false, Compat), PhoneGate::Open);
        assert_eq!(gate(&lo, None, false, false, false, false, Required), PhoneGate::NoLinkCheck);
        assert_eq!(gate(&lo, None, false, false, false, true, Required), PhoneGate::Open, "it asked for the check");
        assert_eq!(gate(&lo, Some("dev-test"), false, false, false, false, Required), PhoneGate::Open, "DEVICE_TOKEN");
        assert_eq!(gate(&lan, None, false, false, false, true, Compat), PhoneGate::NoToken, "the check is no token");
        // The pairing key only over TLS, unless plain is allowed.
        assert_eq!(gate(&lan, None, true, false, false, false, Compat), PhoneGate::PlainPairing);
        assert_eq!(gate(&lan, None, true, true, false, false, Required), PhoneGate::Open);
        assert_eq!(gate(&lan, None, true, false, true, false, Compat), PhoneGate::Open);
        // DEVICE_TOKEN from another computer: only over TLS too, unless plain is allowed.
        assert_eq!(gate(&lan, Some("dev-test"), false, false, false, false, Compat), PhoneGate::PlainPairing);
        assert_eq!(gate(&lan, Some("dev-test"), false, true, false, false, Required), PhoneGate::Open);
        assert_eq!(gate(&lan, Some("dev-test"), false, false, true, false, Compat), PhoneGate::Open, "PHONE_WIFI_ALLOW_PLAIN");
        assert_eq!(gate(&lan, Some("wrong"), false, false, false, false, Compat), PhoneGate::NoToken);
        // The USB tunnel (adb reverse ends on loopback) is not affected.
        assert_eq!(gate(&lo, Some("dev-test"), false, false, false, false, Compat), PhoneGate::Open, "USB with DEVICE_TOKEN");
        let v6_lo: SocketAddr = "[::1]:50000".parse().unwrap();
        assert_eq!(gate(&v6_lo, Some("dev-test"), false, false, false, false, Compat), PhoneGate::Open);
        // A reverse proxy on this computer: plain unless it says the phone used TLS.
        let proxied = |via_tls| phone_gate(&lo, true, false, Some("dev-test"), "dev-test", false, via_tls, false, false, Compat);
        assert_eq!(proxied(false), PhoneGate::PlainPairing);
        assert_eq!(proxied(true), PhoneGate::Open);
    }

    #[test]
    fn wifi_tls_only_is_the_default() {
        if std::env::var_os("PHONE_WIFI_ALLOW_PLAIN").is_none() {
            assert!(wifi_tls::tls_only());
            assert!(!wifi_tls::allow_plain());
        }
        let pin = "a1".repeat(32);
        let urls = agent_info_wifi_urls_pinned(
            Some(("127.0.0.1".parse().unwrap(), 8788)),
            |_| Some(std::net::Ipv4Addr::new(192, 168, 1, 20)),
            "bageo",
            || "k3y".to_string(),
            Some(&pin),
            true,
        );
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|u| u.starts_with("wss://") && u.contains("&pin=")), "{urls:?}");
        // No certificate: no addresses at all, rather than plain ws:// ones.
        assert_eq!(wifi_tls::plain_ok(), wifi_tls::allow_plain(), "a missing certificate does not allow plain");
        let none = agent_info_wifi_urls_pinned(
            Some(("127.0.0.1".parse().unwrap(), 8788)),
            |_| Some(std::net::Ipv4Addr::new(192, 168, 1, 20)),
            "bageo",
            || "k3y".to_string(),
            None,
            true,
        );
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn agent_info_gives_the_wifi_addresses_of_the_entry_in_use() {
        use std::net::{IpAddr, Ipv4Addr};
        let lo: IpAddr = "127.0.0.1".parse().unwrap();
        let any: IpAddr = "0.0.0.0".parse().unwrap();
        let lan = |_: IpAddr| Some(Ipv4Addr::new(192, 168, 1, 20));
        let key = || "k3y".to_string();
        // This computer only (the default): the Wi-Fi entry's port, IP first.
        assert_eq!(
            agent_info_wifi_urls(wifi_entry_for(true, false, Some(lo), 8787, Some(8788)), lan, "bageo", key),
            vec!["ws://192.168.1.20:8788/ws?token=k3y", "ws://bageo.local:8788/ws?token=k3y"]
        );
        // Network name off: the IP address only.
        assert_eq!(
            agent_info_wifi_urls(wifi_entry_for(true, false, Some(lo), 8787, Some(8788)), lan, "", key),
            vec!["ws://192.168.1.20:8788/ws?token=k3y"]
        );
        // Open to the LAN: the agent's own port.
        assert_eq!(
            agent_info_wifi_urls(wifi_entry_for(true, false, Some(any), 8787, None), lan, "front-desk", key),
            vec!["ws://192.168.1.20:8787/ws?token=k3y", "ws://front-desk.local:8787/ws?token=k3y"]
        );
        // AGENT_HOST set to one LAN address (a VPN on this computer): that address.
        let one: IpAddr = "192.0.2.7".parse().unwrap();
        assert_eq!(
            agent_info_wifi_urls(wifi_entry_for(true, false, Some(one), 8787, None), mdns::answer_ip, "", key),
            vec!["ws://192.0.2.7:8787/ws?token=k3y"]
        );
        // Empty (the phone forgets its addresses): phone Wi-Fi off, in a
        // container, the Wi-Fi entry not running, no LAN address.
        let none = || -> String { panic!("no key is made when there is nothing to send") };
        assert!(agent_info_wifi_urls(wifi_entry_for(false, false, Some(lo), 8787, Some(8788)), lan, "bageo", none).is_empty());
        assert!(agent_info_wifi_urls(wifi_entry_for(true, true, Some(any), 8787, None), lan, "bageo", none).is_empty());
        assert!(agent_info_wifi_urls(wifi_entry_for(true, false, Some(lo), 8787, None), lan, "bageo", none).is_empty());
        assert!(agent_info_wifi_urls(wifi_entry_for(true, false, Some(lo), 8787, Some(8788)), |_| None, "bageo", none).is_empty());
    }

    #[test]
    fn the_token_of_a_phone_address() {
        assert_eq!(token_param(Some("token=abc-_1")).as_deref(), Some("abc-_1"));
        assert_eq!(token_param(Some("a=1&token=x%2By")).as_deref(), Some("x+y"));
        assert_eq!(token_param(Some("a=1")), None);
        assert_eq!(token_param(None), None);
    }

    #[test]
    fn a_whitelisted_caller_is_declined_only_when_the_transfer_can_work() {
        assert!(!whitelist_direct_ready("", true), "no number to forward to");
        assert!(!whitelist_direct_ready("  ", true));
        assert!(!whitelist_direct_ready("+886900000000", false), "the phone cannot decline");
        assert!(whitelist_direct_ready("+886900000000", true));
    }

    /// The phone's built-in Bageo with no key or the AI off rings the owner
    /// (owner_pickup) instead of picking up and hanging up.
    #[test]
    fn with_no_ai_to_answer_the_phone_rings_the_owner() {
        let mut rt = RuntimeSettings::from_base(&Settings::from_env());
        rt.gemini_live_enabled = true;
        rt.gemini_api_key = "test-key".into();
        assert!(ai_can_answer(&rt));
        rt.gemini_api_key = "  ".into();
        rt.gemini_api_keys_backup.clear();
        assert!(!ai_can_answer(&rt), "no key");
        assert!(setup_missing(&rt, &rt.effective(&Settings::from_env())).contains(&"gemini_key"));
        // A backup key with the main key left empty: the AI answers on it.
        rt.gemini_api_keys_backup = vec!["test-backup-key".into()];
        assert!(ai_can_answer(&rt), "a backup key alone");
        assert!(!setup_missing(&rt, &rt.effective(&Settings::from_env())).contains(&"gemini_key"));
        rt.gemini_api_keys_backup.clear();
        rt.gemini_api_key = "test-key".into();
        rt.gemini_live_enabled = false;
        assert!(!ai_can_answer(&rt), "AI off");
        let plan = owner_rings_plan("+15550001111", "Amy", AI_UNAVAILABLE);
        assert_eq!(plan["type"], "answer_plan");
        assert_eq!(plan["owner_pickup"], true);
        assert_eq!(plan["caller_id"], "+15550001111");
        assert_eq!(plan["caller_name"], "Amy");
        assert_eq!(plan["reason"], "ai_unavailable");
        assert!(plan.get("reject").is_none(), "never a decline");
        assert_eq!(owner_rings_plan("", "", "whitelist")["reason"], "whitelist");
        // A failure this close to the pickup no longer turns the call over.
        assert!(Duration::from_millis(3000).checked_sub(PREWARM_WATCH_MARGIN).is_some());
        assert!(Duration::from_millis(500).checked_sub(PREWARM_WATCH_MARGIN).is_none());
    }

    /// A ring prewarm that is not this ring's (none, another id) is over for
    /// the watch; the phone's later calls are not touched.
    #[test]
    fn a_ring_prewarm_watch_stops_when_the_ring_is_not_its_own() {
        let reg = RingPrewarmRegistry::default();
        assert_eq!(reg.watch("pixel-watch-a", 1), PrewarmWatch::Over);
        assert_eq!(reg.pending(), 0);
    }

    /// The caller hung up, the caller is still on hold, or the AI's session is
    /// gone: the phone's next call goes to the AI, not ignored for three hours.
    #[test]
    fn an_urgent_call_that_ends_early_frees_the_phone() {
        for reason in ["call_ended", "unhold_failed", "no_result", "send_failed"] {
            let phone = format!("test-phone-urgent-{reason}");
            urgent_call::mark_owner_on_call(&phone);
            settle_owner_mark(&phone, Some(reason));
            assert!(!urgent_call::owner_on_call(&phone), "{reason}");
        }
        let phone = "test-phone-urgent-merged";
        urgent_call::mark_owner_on_call(phone);
        settle_owner_mark(phone, None);
        assert!(urgent_call::owner_on_call(phone), "merged: the owner is on the call");
        urgent_call::clear_owner_on_call(phone);
    }
}

#[cfg(test)]
mod audit_a_tests {
    use super::call_flow::urgent::{
        handle_urgent_call_failure_disposition, UrgentCallOutcome, UrgentFailureDisposition,
    };
    use super::*;

    fn unique_tmp(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("bageo-audit-a-{name}-{}-{nanos}.json", std::process::id()))
    }

    #[tokio::test]
    async fn p0_4_outbound_hello_bypasses_reject_list_and_ring_prewarm() {
        let numbers = [
            "+886900111222",
            "+81300001111",
            "+493000001111",
            "+33100001111",
            "+82200001111",
            "+12025550101",
            "+5511900001111",
            "+34910001111",
            "",
        ];
        for caller in numbers {
            let mut reject_checked = false;
            let plan = plan_hello_routing("pixel-out-1", caller, false, true, || {
                reject_checked = true;
                true
            });
            assert!(!reject_checked, "outbound hello must not consult reject list for {caller:?}");
            assert_eq!(plan.route, CidRoute::Greet, "{caller:?}");
            assert!(!plan.reject_listed, "{caller:?}");
            assert!(!plan.allow_ring_prewarm, "{caller:?}");

            let isolated = plan_hello_routing("pixel-1010123", caller, false, true, || true);
            assert_eq!(isolated.route, CidRoute::IgnoreIsolated);
            assert!(!isolated.allow_ring_prewarm);
        }

        let incoming_rejected = plan_hello_routing("pixel-out-1", "+81300001111", true, false, || true);
        assert_eq!(incoming_rejected.route, CidRoute::RejectList);
        assert!(!incoming_rejected.allow_ring_prewarm);

        let incoming_ok = plan_hello_routing("pixel-out-1", "+493000001111", false, false, || false);
        assert_eq!(incoming_ok.route, CidRoute::Greet);
        assert!(incoming_ok.allow_ring_prewarm);

        // Verify ControlRegistry active callback session matches outbound hello.
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        control.register_client("pixel-cb-match".into(), sink).await;
        let errands_path = unique_tmp("errands");
        let sims_path = unique_tmp("sims");
        let sims = errands::SimBook::open(sims_path.clone());
        let errands = errands::ErrandStore::open(errands_path.clone(), sims);
        let dispatched = control
            .try_dispatch_phone_callback(
                "task-out-match",
                "+81300001111",
                "pixel-cb-match",
                &["+81300001111".to_string()],
            )
            .await
            .unwrap();
        assert!(dispatched);
        assert!(
            hello_is_outbound_with(
                &control,
                &errands,
                "pixel-cb-match",
                "+81300001111",
                &json!({"type": "hello", "task_id": "task-out-match"}),
            )
            .await
        );
        assert!(
            !hello_is_outbound_with(
                &control,
                &errands,
                "pixel-other-phone",
                "+81300001111",
                &json!({"type": "hello", "caller_id": "+81300001111"}),
            )
            .await
        );
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    fn h6_errands(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::sync::Arc<errands::ErrandStore>) {
        let errands_path = unique_tmp(name);
        let sims_path = unique_tmp(&format!("{name}-sims"));
        let sims = errands::SimBook::open(sims_path.clone());
        let store = errands::ErrandStore::open(errands_path.clone(), sims);
        (errands_path, sims_path, store)
    }

    #[tokio::test]
    async fn a_hello_with_outbound_direction_and_a_matching_call_id_is_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-out";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-out");
        assert!(control
            .try_dispatch_phone_callback("task-h6-lib-out", "0912000701", serial, &["0912000701".to_string()])
            .await
            .unwrap());
        let call_id = control.callback_session_for("task-h6-lib-out", "").await.unwrap().call_id;
        assert!(hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "",
            &json!({"type": "hello", "direction": "outbound", "call_id": call_id}),
        )
        .await);
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    #[tokio::test]
    async fn a_hello_that_says_incoming_is_not_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-in";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-in");
        assert!(control
            .try_dispatch_phone_callback("task-h6-lib-in", "0912000702", serial, &["0912000702".to_string()])
            .await
            .unwrap());
        let call_id = control.callback_session_for("task-h6-lib-in", "").await.unwrap().call_id;
        assert!(!hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "",
            &json!({"type": "hello", "direction": "incoming", "call_id": call_id}),
        )
        .await);
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    #[tokio::test]
    async fn a_hello_with_the_wrong_call_id_is_not_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-wrong";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-wrong");
        assert!(control
            .try_dispatch_phone_callback("task-h6-lib-wrong", "0912000703", serial, &["0912000703".to_string()])
            .await
            .unwrap());
        assert!(!hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "0912000703",
            &json!({"type": "hello", "direction": "outbound", "call_id": "cid-h6-not-this"}),
        )
        .await);
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    #[tokio::test]
    async fn an_older_hello_with_a_task_id_is_still_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-old-task";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-old-task");
        assert!(control
            .try_dispatch_phone_callback("task-h6-lib-old", "0912000704", serial, &["0912000704".to_string()])
            .await
            .unwrap());
        assert!(hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "0912000704",
            &json!({"type": "hello", "task_id": "task-h6-lib-old"}),
        )
        .await);
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    #[tokio::test]
    async fn an_older_app_with_an_open_incoming_call_does_not_treat_an_empty_number_as_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-empty-in";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-empty-in");
        let code = appointments::place_errand_call(&control, "errand-h6-empty-in", "0912000705", serial, None, false, "S".into()).await;
        assert_eq!(code, "dialing");
        appointments::note_phone_incoming(serial);
        assert!(!hello_is_outbound_with(&control, &errands, serial, "", &json!({"type": "hello"})).await);
        appointments::clear_phone_incoming(serial);
        let session = control.callback_session_for("errand-h6-empty-in", "").await.unwrap();
        let settings = crate::config::Settings::from_env();
        let http = reqwest::Client::new();
        let tasks_path = unique_tmp("h6-empty-in-tasks");
        let tasks = crate::tasks::TaskStore::new(tasks_path.clone());
        let ctx = appointments::CallbackCtx {
            http: &http,
            settings: &settings,
            tasks: &tasks,
            control: &control,
            errands: Some(&errands),
        };
        appointments::on_callback_event(
            &ctx,
            serial,
            &json!({"type": "place_call_failed", "reason": "no_line", "call_id": session.call_id, "task_id": "errand-h6-empty-in"}),
        )
        .await;
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
        let _ = std::fs::remove_dir_all(&tasks_path);
    }

    #[tokio::test]
    async fn an_older_app_without_an_incoming_call_still_treats_an_empty_number_as_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-empty-ok";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-empty-ok");
        appointments::clear_phone_incoming(serial);
        let code = appointments::place_errand_call(&control, "errand-h6-empty-ok", "0912000706", serial, None, false, "S".into()).await;
        assert_eq!(code, "dialing");
        assert!(hello_is_outbound_with(&control, &errands, serial, "", &json!({"type": "hello"})).await);
        let session = control.callback_session_for("errand-h6-empty-ok", "").await.unwrap();
        let settings = crate::config::Settings::from_env();
        let http = reqwest::Client::new();
        let tasks_path = unique_tmp("h6-empty-ok-tasks");
        let tasks = crate::tasks::TaskStore::new(tasks_path.clone());
        let ctx = appointments::CallbackCtx {
            http: &http,
            settings: &settings,
            tasks: &tasks,
            control: &control,
            errands: Some(&errands),
        };
        appointments::on_callback_event(
            &ctx,
            serial,
            &json!({"type": "place_call_failed", "reason": "no_line", "call_id": session.call_id, "task_id": "errand-h6-empty-ok"}),
        )
        .await;
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
        let _ = std::fs::remove_dir_all(&tasks_path);
    }

    #[tokio::test]
    async fn a_current_app_hello_without_direction_is_not_outbound() {
        let control = callback::ControlRegistry::new();
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let serial = "phone-h6-lib-ver";
        control.register_client(serial.into(), sink).await;
        let (errands_path, sims_path, errands) = h6_errands("h6-ver");
        assert!(control
            .try_dispatch_phone_callback("task-h6-lib-ver", "0912000713", serial, &["0912000713".to_string()])
            .await
            .unwrap());
        let call_id = control.callback_session_for("task-h6-lib-ver", "").await.unwrap().call_id;
        assert!(!hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "0912000713",
            &json!({"type": "hello", "app_version": appointments::FIRST_DIRECTION_APP, "task_id": "task-h6-lib-ver"}),
        )
        .await);
        assert!(hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "",
            &json!({
                "type": "hello",
                "app_version": appointments::FIRST_DIRECTION_APP,
                "direction": "outbound",
                "call_id": call_id,
            }),
        )
        .await);
        assert!(hello_is_outbound_with(
            &control,
            &errands,
            serial,
            "0912000713",
            &json!({"type": "hello", "app_version": "0.9.0", "task_id": "task-h6-lib-ver"}),
        )
        .await);
        let _ = std::fs::remove_file(&errands_path);
        let _ = std::fs::remove_file(&sims_path);
    }

    #[tokio::test]
    async fn p0_5_whitelist_urgent_and_emergency_not_dropped_by_reject_list() {
        let path = unique_tmp("contacts-p05");
        let store = contacts::ContactStore::open(path.clone());
        store
            .add(&contacts::Draft {
                name: "田中花子 / Clínica Sol / Alice".into(),
                phones: vec!["0800123456".into(), "+81312340009".into(), "+493012340009".into()],
                note: String::new(),
                source: "test".into(),
                kind: "whitelist".into(),
            })
            .await
            .unwrap();

        let mut rt = crate::settings_store::RuntimeSettings::from_base(
            &crate::config::Settings::from_env(),
        );
        rt.country_code = "886".into();
        rt.reject_numbers = vec![
            crate::settings_store::RejectEntry {
                number: "0800*".into(),
                reason: "廣告推銷".into(),
            },
            crate::settings_store::RejectEntry {
                number: "+81312340009".into(),
                reason: "営業".into(),
            },
            crate::settings_store::RejectEntry {
                number: "+493012340009".into(),
                reason: "Werbung".into(),
            },
        ];

        for mode in ["urgent", "emergency", "direct"] {
            rt.whitelist_mode = mode.into();
            assert!(!reject_listed_on_sim(&rt, "0800123456", Some("tw"), Some(&store)), "mode={mode}");
            assert_eq!(reject_reason_on_sim(&rt, "0800123456", Some("tw"), Some(&store)), None, "mode={mode}");
            assert!(!reject_listed_on_sim(&rt, "03-1234-0009", Some("jp"), Some(&store)), "mode={mode}");
            assert!(!reject_listed_on_sim(&rt, "03012340009", Some("de"), Some(&store)), "mode={mode}");
        }

        // Non-whitelisted prefix match is still blocked.
        rt.whitelist_mode = "urgent".into();
        assert!(reject_listed_on_sim(&rt, "0800999888", Some("tw"), Some(&store)));
        assert_eq!(
            reject_reason_on_sim(&rt, "0800999888", Some("tw"), Some(&store)).as_deref(),
            Some("廣告推銷")
        );

        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn p0_7_unhold_failed_session_gone_and_late_merge_coordination() {
        // 1. unhold_failed stops audio tasks (`cancel`) and suppresses Alert::AiEnded.
        let (sink, _sock) = callback::test_socket::phone_socket().await;
        let guard = MediaCallGuard::inactive().next().await;
        let ctl_hold = urgent_call::CallCtl::default();
        ctl_hold.pause();
        let cancel_hold = AtomicBool::new(false);
        let coord_hold = UrgentCallCoord::new();
        let disp = handle_urgent_call_failure_disposition(
            &sink,
            "pixel-p07-1",
            "unhold_failed",
            &ctl_hold,
            &cancel_hold,
            &coord_hold,
            &guard,
        )
        .await;
        assert_eq!(disp, UrgentFailureDisposition::StillOnHold);
        assert!(cancel_hold.load(Ordering::Relaxed));
        assert_eq!(coord_hold.outcome(), UrgentCallOutcome::StillOnHold);
        assert_eq!(
            finish_urgent_session_end(Some(&ctl_hold), &coord_hold, Duration::from_millis(50)).await,
            UrgentEndAction::StillOnHold
        );
        assert!(!ctl_hold.session_gone());

        // 2. ctl.session_gone() on failure (`reason != "call_ended"`) sends hangup JSON.
        let (sink2, mut sock2) = callback::test_socket::phone_socket().await;
        let ctl_gone = urgent_call::CallCtl::default();
        ctl_gone.pause();
        ctl_gone.mark_session_gone();
        let cancel_gone = AtomicBool::new(false);
        let coord_gone = UrgentCallCoord::new();
        let disp_gone = handle_urgent_call_failure_disposition(
            &sink2,
            "pixel-p07-2",
            "dial_failed",
            &ctl_gone,
            &cancel_gone,
            &coord_gone,
            &guard,
        )
        .await;
        assert_eq!(disp_gone, UrgentFailureDisposition::SessionGoneHangup);
        assert!(cancel_gone.load(Ordering::Relaxed));
        let frame = callback::test_socket::next_json(&mut sock2, Duration::from_millis(500))
            .await
            .expect("hangup frame sent when session_gone on failure");
        assert_eq!(frame["type"], "hangup");
        assert_eq!(frame["reason"], "urgent_call_ai_gone");

        // 3. call_ended must NOT send extra hangup.
        let (sink3, mut sock3) = callback::test_socket::phone_socket().await;
        let cancel_ended = AtomicBool::new(false);
        let coord_ended = UrgentCallCoord::new();
        let disp_ended = handle_urgent_call_failure_disposition(
            &sink3,
            "pixel-p07-3",
            "call_ended",
            &ctl_gone,
            &cancel_ended,
            &coord_ended,
            &guard,
        )
        .await;
        assert_eq!(disp_ended, UrgentFailureDisposition::ResumeAi);
        assert!(callback::test_socket::next_json(&mut sock3, Duration::from_millis(60)).await.is_none());

        // 4. Late Report::Merged completing concurrently with Gemini WS close suppresses false Alert::AiEnded.
        let ctl_merge = Arc::new(urgent_call::CallCtl::default());
        ctl_merge.pause();
        let coord_merge = UrgentCallCoord::new();
        let ctl_spawn = ctl_merge.clone();
        let coord_spawn = coord_merge.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(35)).await;
            ctl_spawn.hand_over();
            coord_spawn.set(UrgentCallOutcome::Merged);
        });
        let action = finish_urgent_session_end(
            Some(ctl_merge.as_ref()),
            &coord_merge,
            URGENT_END_MERGE_GRACE,
        )
        .await;
        assert_eq!(action, UrgentEndAction::Handed);
        assert!(!ctl_merge.session_gone());

        // 5. Real unexpected Gemini end without merge still marks session_gone and triggers Alert::AiEnded.
        let ctl_alert = urgent_call::CallCtl::default();
        ctl_alert.pause();
        let coord_alert = UrgentCallCoord::new();
        let action_alert = finish_urgent_session_end(
            Some(&ctl_alert),
            &coord_alert,
            Duration::from_millis(30),
        )
        .await;
        assert_eq!(action_alert, UrgentEndAction::AlertAiEnded);
        assert!(ctl_alert.session_gone());
    }

    #[test]
    fn p1_9_early_callback_teardown_and_reconnect_sim_preservation() {
        // 1. Callback dropped during 400ms settle (`was_ai_talk == false`) still runs summary/completion.
        assert!(!should_run_ai_call_summary(false, &[]));
        assert!(should_run_ai_call_summary(true, &[]));
        assert!(should_run_ai_call_summary(false, &["persona_ai_fail_hangup".to_string()]));
        assert!(should_run_ai_call_summary(
            false,
            &[appointments::AI_CALLBACK_EVENT.to_string()],
        ));

        // 2. Reconnect / status / hello omitting SIM fields must preserve cached SIM country & sub_id.
        let serial = "TESTP19SIM01";
        clear_call_sim(serial);
        note_call_sim(
            serial,
            &json!({"type": "incoming", "sim_country": "jp", "sim_sub_id": 2}),
        );
        assert_eq!(call_sim_country(serial).as_deref(), Some("jp"));
        assert_eq!(call_sim_sub_id(serial), Some(2));

        // Reconnect status/hello missing SIM fields -> preserve existing values (no WrongSim wipe).
        note_call_sim(serial, &json!({"type": "status"}));
        assert_eq!(call_sim_country(serial).as_deref(), Some("jp"));
        assert_eq!(call_sim_sub_id(serial), Some(2));

        note_call_sim(serial, &json!({"type": "hello", "caller_id": "+81300001111"}));
        assert_eq!(call_sim_country(serial).as_deref(), Some("jp"));
        assert_eq!(call_sim_sub_id(serial), Some(2));

        // call_end clears cached SIM.
        clear_call_sim(serial);
        assert_eq!(call_sim_country(serial), None);
        assert_eq!(call_sim_sub_id(serial), None);
    }

    #[tokio::test]
    async fn phone_allowed_and_media_play_gate_behave_safely() {
        let lan: SocketAddr = "203.0.113.10:1234".parse().unwrap();
        let lo: SocketAddr = "127.0.0.1:1234".parse().unwrap();
        assert!(phone_allowed(&lan, false, false, Some("dev-tok-1"), "dev-tok-1"));
        assert!(!phone_allowed(&lan, false, false, Some("dev-tok-2"), "dev-tok-1"));
        assert!(phone_allowed(&lo, true, false, Some("dev-tok-1"), "dev-tok-1"));
        assert!(!phone_allowed(&lo, true, false, None, ""));
        assert_eq!(urgent_call::masked("0912345678"), "***5678");

        let gate = MediaPlayGate::default();
        let c1 = Arc::new(AtomicBool::new(false));
        let c2 = Arc::new(AtomicBool::new(false));
        assert!(gate.claim("pixel-10111", MediaPlayKind::Greet, &c1).await);
        assert!(!gate.claim("pixel-1010111", MediaPlayKind::Greet, &c2).await);
        gate.release("pixel-10111").await;
        assert!(gate.claim("pixel-1010111", MediaPlayKind::Greet, &c2).await);
    }
}

#[cfg(test)]
mod reply_metrics_tests {
    use super::*;

    #[test]
    fn measured_replies_fill_the_status_fields() {
        let m = TrtcTalkMetrics::default();
        assert_eq!((m.avg_ms(), m.reply_count.load(Ordering::Relaxed)), (0, 0));
        m.record_reply(1000, "ABCDEFGHIJKL");
        m.record_reply(2000, "ABCDEFGHIJKL");
        assert_eq!(m.last_reply_latency_ms.load(Ordering::Relaxed), 2000);
        assert_eq!(m.avg_ms(), 1500);
        assert_eq!(m.reply_count.load(Ordering::Relaxed), 2);
        assert_eq!(*m.last_serial.lock().unwrap(), "ABCDEFGH");
    }
}

#[cfg(test)]
pub(crate) mod health_access_tests {
    use super::*;
    use axum::extract::connect_info::MockConnectInfo;

    pub(crate) fn make_test_app_state(tag: &str) -> (AppState, PathBuf) {
        let root = std::env::temp_dir().join(format!("bageo-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut base = Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.telegram_bot_token = String::new();
        base.telegram_chat_id = String::new();
        let settings_store = SettingsStore::load(base.clone());
        let calls = CallStore::new(root.join("calls"), true, false);
        let task_store = TaskStore::new(root.join("tasks"));
        let control = ControlRegistry::new();
        let phones = calls_http::PhoneDevices::new();
        let http = reqwest::Client::new();
        let ambience = Arc::new(ambience::AmbienceLibrary::load(&root, 16000));
        let previews = Arc::new(voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices")));
        let errands = errands::ErrandStore::open(root.join("errands.json"), errands::SimBook::in_memory());
        let sms = sms_store::SmsStore::open(root.join("sms"), sms_store::now_ms(), 15);
        let state = AppState {
            settings: base,
            settings_store,
            http,
            hold_pcm: None,
            ivr_prompt_segments: Arc::new(Vec::new()),
            ivr_fail_pcm: None,
            ivr_goodbye_pcm: None,
            ivr_reject_unknown_pcm: None,
            ivr_dtmf1_wait_pcm: None,
            ivr_ai_hello_pcm: None,
            ivr_ai_nudge_pcm: None,
            ivr_vm_intro_pcm: None,
            ivr_vm_confirm_pcm: None,
            ivr_menu_full_pcm: Arc::new(Vec::new()),
            vm_beep_pcm: Arc::new(Vec::new()),
            latency_build: "test",
            calls,
            task_store,
            control,
            phones,
            trtc_talk: Arc::new(TrtcTalkMetrics::default()),
            incoming_notify_dedup: Arc::new(IncomingNotifyDedup::default()),
            call_reattach: Arc::new(CallReattachRegistry::default()),
            media_play: Arc::new(MediaPlayGate::default()),
            ring_prewarm: Arc::new(RingPrewarmRegistry::default()),
            reject_pending: Arc::new(RejectPending::default()),
            previews,
            ambience,
            errands,
            sms,
        };
        (state, root)
    }

    /// The agent's real routes (`build_app`) with a set `AGENT_HOST` over a temp
    /// data folder, answering as if every request came from `peer`. Returns the
    /// base URL and the folder.
    async fn serve(password: &str, peer: &str) -> (String, PathBuf) {
        serve_as(password, peer, None).await
    }

    /// [`serve`] in the automatic mode (`AGENT_HOST` not set), the connection reaching
    /// this computer at `local`.
    async fn serve_auto(password: &str, peer: &str, local: &str) -> (String, PathBuf) {
        serve_as(password, peer, Some(local)).await
    }

    async fn serve_as(password: &str, peer: &str, auto_local: Option<&str>) -> (String, PathBuf) {
        serve_full(password, "", peer, auto_local).await
    }

    /// [`serve_as`] with `DEVICE_TOKEN` set to `device`.
    async fn serve_full(password: &str, device: &str, peer: &str, auto_local: Option<&str>) -> (String, PathBuf) {
        let root = std::env::temp_dir().join(format!("bageo-health-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut base = Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.calls_ui_token = password.to_string();
        base.device_token = device.to_string();
        base.telegram_bot_token = String::new();
        base.telegram_chat_id = String::new();
        let settings_store = SettingsStore::load(base.clone());
        let calls = CallStore::new(root.join("calls"), true, false);
        let task_store = TaskStore::new(root.join("tasks"));
        let control = ControlRegistry::new();
        let phones = calls_http::PhoneDevices::new();
        let http = reqwest::Client::new();
        let ambience = Arc::new(ambience::AmbienceLibrary::load(&root, 16000));
        let previews = Arc::new(voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices")));
        let errands = errands::ErrandStore::open(root.join("errands.json"), errands::SimBook::in_memory());
        let sms = sms_store::SmsStore::open(root.join("sms"), sms_store::now_ms(), 15);
        let calls_state = CallsState {
            settings: base.clone(),
            store: calls.clone(),
            settings_store: settings_store.clone(),
            task_store: task_store.clone(),
            http: http.clone(),
            control: control.clone(),
            ambience: ambience.clone(),
            previews: previews.clone(),
            phones: phones.clone(),
            contacts: contacts::ContactStore::open(root.join("contacts.json")),
            errands: errands.clone(),
            sms: sms.clone(),
        };
        let state = AppState {
            settings: base,
            settings_store,
            http,
            hold_pcm: None,
            ivr_prompt_segments: Arc::new(Vec::new()),
            ivr_fail_pcm: None,
            ivr_goodbye_pcm: None,
            ivr_reject_unknown_pcm: None,
            ivr_dtmf1_wait_pcm: None,
            ivr_ai_hello_pcm: None,
            ivr_ai_nudge_pcm: None,
            ivr_vm_intro_pcm: None,
            ivr_vm_confirm_pcm: None,
            ivr_menu_full_pcm: Arc::new(Vec::new()),
            vm_beep_pcm: Arc::new(Vec::new()),
            latency_build: "test",
            calls,
            task_store,
            control,
            phones,
            trtc_talk: Arc::new(TrtcTalkMetrics::default()),
            incoming_notify_dedup: Arc::new(IncomingNotifyDedup::default()),
            call_reattach: Arc::new(CallReattachRegistry::default()),
            media_play: Arc::new(MediaPlayGate::default()),
            ring_prewarm: Arc::new(RingPrewarmRegistry::default()),
            reject_pending: Arc::new(RejectPending::default()),
            previews,
            ambience,
            errands,
            sms,
        };
        let remote = control::Controller::new(calls_state.clone());
        let peer: SocketAddr = peer.parse().unwrap();
        let app = build_app(state, calls_state, remote, auto_local.is_some());
        let app = match auto_local {
            Some(local) => app.layer(MockConnectInfo(lan::ConnAddrs { peer, local: Some(local.parse().unwrap()) })),
            None => app.layer(MockConnectInfo(peer)),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service()).await;
        });
        (format!("http://127.0.0.1:{port}"), root)
    }

    /// GET `path` with optional extra headers; the status and the JSON body
    /// (`null` when the answer is not JSON, like the console page).
    async fn get_json(base: &str, path: &str, headers: &[(&str, &str)]) -> (u16, Value) {
        let mut req = reqwest::Client::new().get(format!("{base}{path}"));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let body = res.json::<Value>().await.unwrap_or(Value::Null);
        (status, body)
    }

    const FULL_ONLY: [&str; 4] = ["active_calls", "device_labels", "calls_data_dir", "control_idle_serials"];

    fn assert_brief(body: &Value) {
        for key in ["ok", "version", "build"] {
            assert!(body.get(key).is_some(), "short health lacks {key}");
        }
        assert_eq!(body["build"], json!(BUILD_ID));
        // Whether a call is going on or how many phones are connected is for the owner only.
        assert_eq!(body.as_object().unwrap().len(), 3, "short health has other keys: {body}");
        for key in FULL_ONLY {
            assert!(body.get(key).is_none(), "short health leaks {key}");
        }
    }

    fn assert_full(body: &Value) {
        for key in FULL_ONLY {
            assert!(body.get(key).is_some(), "full health lacks {key}");
        }
        assert_eq!(body["ok"], json!(true));
        assert!(body.get("version").is_some() && body.get("setup_missing").is_some());
        // The build id is what tells two builds of the same version apart.
        let build = body["build"].as_str().expect("full health has a build id");
        assert_eq!(build, BUILD_ID);
        assert!(!build.is_empty() && build.len() <= 40, "{build}");
        assert!(build.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')), "{build}");
    }

    #[test]
    fn health_full_allowed_covers_every_combination() {
        for password_set in [false, true] {
            for token_ok in [false, true] {
                for in_app in [false, true] {
                    let want = if password_set { token_ok } else { in_app };
                    assert_eq!(
                        health_full_allowed(password_set, token_ok, in_app),
                        want,
                        "password_set={password_set} token_ok={token_ok} in_app={in_app}"
                    );
                }
            }
        }
        // The cases that matter, spelled out.
        assert!(!health_full_allowed(false, true, false), "no password: nobody, this computer neither");
        assert!(health_full_allowed(false, true, true), "no password, the phone app's own console");
        assert!(health_full_allowed(true, true, false), "right password from anywhere");
        assert!(!health_full_allowed(true, false, false), "password set, none sent");
    }

    #[tokio::test]
    async fn no_password_other_computer_gets_short_health_and_nothing_else() {
        let (base, root) = serve("", "203.0.113.9:5000").await;
        let (status, body) = get_json(&base, "/health", &[]).await;
        assert_eq!(status, 200);
        assert_brief(&body);
        // A forwarding header or a query token changes nothing for this caller.
        let (_, body) = get_json(&base, "/health?token=whatever", &[("x-forwarded-for", "198.51.100.7")]).await;
        assert_brief(&body);

        // A set AGENT_HOST without a password is no longer an open console.
        for path in ["/calls/api/health", "/calls/api/devices", "/calls/api/auth-status"] {
            let (status, body) = get_json(&base, path, &[]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{path}");
        }
        let (status, page) = get_text(&base, "/calls/", "fr-FR,fr;q=0.9").await;
        assert_eq!(status, 403);
        assert!(page.contains("mot de passe"), "{page}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// No password yet: this computer, too, gets nothing but the page that sets
    /// the first one (the API says `set_password`); through a proxy it is
    /// another device (`need_password`).
    #[tokio::test]
    async fn no_password_this_computer_is_asked_to_set_one_first() {
        for peer in ["127.0.0.1:5000", "[::ffff:127.0.0.1]:5000", "[::1]:5000"] {
            let (base, root) = serve("", peer).await;
            let (status, body) = get_json(&base, "/health", &[]).await;
            assert_eq!(status, 200, "{peer}");
            assert_brief(&body);
            for header in ["x-forwarded-for", "forwarded", "x-real-ip", "cf-connecting-ip"] {
                let (status, body) = get_json(&base, "/health", &[(header, "198.51.100.7")]).await;
                assert_eq!(status, 200, "{peer} {header}");
                assert_brief(&body);
            }
            let (status, body) = get_json(&base, "/calls/api/health", &[("x-forwarded-for", "198.51.100.7")]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer}");
            for path in ["/calls/api/health", "/calls/api/settings", "/calls/api/list", "/calls/api/devices", "/v1/transfer"] {
                let (status, body) = get_json(&base, path, &[]).await;
                assert_eq!((status, body["code"].clone()), (403, json!("set_password")), "{peer} {path}");
            }
            // The page and the first-password check stay open to this computer.
            assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
            let (status, body) = get_json(&base, "/calls/api/auth-status", &[]).await;
            assert_eq!(status, 200);
            assert_eq!((body["password_set"].clone(), body["authenticated"].clone(), body["prompt_initial"].clone()), (json!(false), json!(false), json!(true)));
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// The first password needs the setup code (a reverse proxy on this computer
    /// looks like this computer; only this computer can read the code), and
    /// cannot be skipped. Nothing is saved here: a saved password is one for the
    /// whole test program.
    #[tokio::test]
    async fn the_first_password_needs_the_setup_code_and_cannot_be_skipped() {
        let _turn = console_session::setup_test_turn().lock().await;
        let code = console_session::start_setup(None);
        let (base, root) = serve("", "127.0.0.1:5000").await;
        let first = |body: Value| post_json(&base, reqwest::Method::POST, "/calls/api/initial-password", body, &[]);
        let (status, body) = first(json!({"skip": true})).await;
        assert_eq!((status, body["code"].clone()), (400, json!("password_required")));
        // A password that is too short is told before the code is counted.
        let (status, body) = first(json!({"password": "short", "setup_code": "WRONG"})).await;
        assert_eq!((status, body["code"].clone()), (400, json!("password_too_short")));
        for typed in [Value::Null, json!(""), json!("AAAA-AAAA-AAAA"), json!("設定碼"), json!("ＡＡＡＡ－ＢＢＢＢ")] {
            let mut b = json!({"password": "a-long-first-password"});
            if !typed.is_null() {
                b["setup_code"] = typed.clone();
            }
            let (status, body) = first(b).await;
            assert_eq!((status, body["code"].clone()), (403, json!("wrong_setup_code")), "{typed}");
        }
        // The fifth wrong one made a new code: the old one no longer works.
        assert_ne!(console_session::setup_code().as_deref(), Some(code.as_str()));
        let (status, body) = first(json!({"password": "a-long-first-password", "setup_code": code})).await;
        assert_eq!((status, body["code"].clone()), (403, json!("wrong_setup_code")));
        // Another device never reaches it.
        let (other, other_root) = serve("", "192.168.1.40:5000").await;
        let (status, body) = post_json(&other, reqwest::Method::POST, "/calls/api/initial-password", json!({"password": "a-long-first-password", "setup_code": console_session::setup_code().unwrap()}), &[]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("need_password")));
        console_session::end_setup(None);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other_root);
    }

    /// POST `body` as JSON to `path`, with optional extra headers: the status and the JSON body.
    async fn post_json(base: &str, method: reqwest::Method, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Value) {
        let mut req = reqwest::Client::new().request(method, format!("{base}{path}")).json(&body);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        (status, res.json::<Value>().await.unwrap_or(Value::Null))
    }

    /// A set `AGENT_HOST` (`0.0.0.0`, a LAN address, Docker) and no console
    /// password: another device reads and changes nothing, cannot set the first
    /// password, and its chat commands are not the owner's.
    #[tokio::test]
    async fn set_address_without_password_keeps_other_devices_out() {
        for peer in ["192.168.1.40:5000", "172.17.0.1:40000", "[2001:db8::40]:5000"] {
            let (base, root) = serve("", peer).await;
            for path in ["/calls/api/settings", "/calls/api/list", "/calls/api/sms", "/calls/api/errands", "/v1/transfer"] {
                let (status, body) = get_json(&base, path, &[]).await;
                assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer} {path}");
            }
            let (status, body) = post_json(&base, reqwest::Method::PUT, "/calls/api/settings", json!({"owner_name": "Taken"}), &[]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer} settings write");
            let (status, body) = post_json(&base, reqwest::Method::POST, "/calls/api/initial-password", json!({"password": "taken-over-pw"}), &[]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer} first password");
            let (status, body) = post_json(
                &base,
                reqwest::Method::POST,
                "/calls/api/control/inbound",
                json!({"chat": "api", "sender": "x", "text": "¿Quién llamó ayer?"}),
                &[],
            )
            .await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer} chat command");
            // A password sent along changes nothing while none is set.
            let (status, _) = get_json(&base, "/calls/api/settings?token=guess-pw", &[]).await;
            assert_eq!(status, 403, "{peer}");
            // Short health stays for monitors.
            let (status, body) = get_json(&base, "/health", &[]).await;
            assert_eq!(status, 200);
            assert_brief(&body);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// A set `AGENT_HOST`: without a password this computer reaches only the
    /// first-password route; other devices with the right password get in
    /// (Docker with both passwords set).
    #[tokio::test]
    async fn set_address_this_computer_and_the_right_password_still_work() {
        for peer in ["127.0.0.1:5000", "[::1]:5000"] {
            let (base, root) = serve("", peer).await;
            assert_eq!(get_json(&base, "/calls/api/settings", &[]).await.1["code"], json!("set_password"), "{peer}");
            assert_eq!(get_json(&base, "/calls/api/list", &[]).await.1["code"], json!("set_password"), "{peer}");
            // Its own check answers (a password is not saved here: it is one for the whole program).
            let (status, body) = post_json(&base, reqwest::Method::POST, "/calls/api/initial-password", json!({"password": "short"}), &[]).await;
            assert_eq!((status, body["code"].clone()), (400, json!("password_too_short")), "{peer}");
            let _ = std::fs::remove_dir_all(&root);
        }
        let (base, root) = serve("docker-test-pw", "172.17.0.1:40000").await;
        assert_eq!(get_json(&base, "/calls/api/settings", &[]).await.0, 401);
        assert_eq!(get_json(&base, "/calls/api/settings?token=docker-test-pw", &[]).await.0, 200);
        assert_eq!(get_json(&base, "/calls/api/list", &[("authorization", "Bearer docker-test-pw")]).await.0, 200);
        assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
        // A reverse proxy's or Docker's own name is not refused with a set AGENT_HOST.
        let (status, _) = get_json(&base, "/calls/api/settings?token=docker-test-pw", &[("host", "calls.example.org")]).await;
        assert_eq!(status, 200);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A set `AGENT_HOST`, no password: a page naming an address that is not
    /// this computer's (DNS rebinding) gets nothing from this computer either.
    #[tokio::test]
    async fn set_address_without_password_refuses_rebinding_from_this_computer() {
        let (base, root) = serve("", "127.0.0.1:5000").await;
        let (status, body) = get_json(&base, "/calls/api/settings", &[("host", "evil.example:8787")]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("bad_host")));
        for host in ["localhost:8787", "127.0.0.1:8787", "[::1]:8787"] {
            let (status, body) = get_json(&base, "/calls/api/settings", &[("host", host)]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("set_password")), "{host}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Phones with a set `AGENT_HOST`: without `DEVICE_TOKEN` only the USB
    /// tunnel (loopback) gets past the gate; with it, a phone that sends it does.
    #[tokio::test]
    async fn set_address_phones_need_their_key() {
        let (base, root) = serve("", "192.168.1.50:5000").await;
        assert_eq!(get_json(&base, "/ws", &[]).await.0, 401);
        assert_eq!(get_json(&base, "/ws?token=anything", &[]).await.0, 401);
        let res = reqwest::Client::new()
            .get(format!("{base}/"))
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 401, "a phone on /");
        let _ = std::fs::remove_dir_all(&root);

        let (base, root) = serve("", "127.0.0.1:5000").await;
        assert_ne!(get_json(&base, "/ws", &[]).await.0, 401, "the USB tunnel");
        let _ = std::fs::remove_dir_all(&root);

        let (base, root) = serve_full("docker-test-pw", "docker-dev-token", "172.17.0.1:40000", None).await;
        assert_eq!(get_json(&base, "/ws?token=docker-test-pw", &[]).await.0, 401, "the console password is not the phones' key");
        assert_ne!(get_json(&base, "/ws?token=docker-dev-token", &[]).await.0, 401, "DEVICE_TOKEN");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Open `path` of `base` as a WebSocket, sending `Origin` when given:
    /// Ok when let in (101), else the HTTP status of the refusal.
    async fn ws_open(base: &str, path: &str, origin: Option<&str>) -> Result<(), u16> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut req = format!("{}{path}", base.replacen("http://", "ws://", 1)).into_client_request().unwrap();
        if let Some(o) = origin {
            req.headers_mut().insert("origin", o.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(req).await {
            Ok(_) => Ok(()),
            Err(tokio_tungstenite::tungstenite::Error::Http(res)) => Err(res.status().as_u16()),
            Err(e) => panic!("{path}: {e}"),
        }
    }

    /// A web page open on this computer that opens `ws://127.0.0.1:<port>/ws`
    /// (its browser sends `Origin`) is no phone, in every mode; the phone app
    /// and `adb reverse` send no `Origin` and still connect.
    #[tokio::test]
    async fn a_web_page_on_this_computer_cannot_pose_as_a_phone() {
        for (mode, auto_local) in [("set address", None), ("automatic", Some("127.0.0.1:8787"))] {
            let (base, root) = serve_as("", "127.0.0.1:5000", auto_local).await;
            assert_eq!(ws_open(&base, "/ws", None).await, Ok(()), "{mode}: the USB tunnel");
            for origin in ["http://evil.example", "https://evil.example:8443", "null", "http://127.0.0.1:8787", "http://localhost"] {
                assert_eq!(ws_open(&base, "/ws", Some(origin)).await, Err(401), "{mode}: {origin} on /ws");
                assert_eq!(ws_open(&base, "/", Some(origin)).await, Err(401), "{mode}: {origin} on /");
            }
            let _ = std::fs::remove_dir_all(&root);
        }
        // With the phones' key a client that sends Origin may connect; a wrong key may not.
        let (base, root) = serve_full("origin-test-pw", "origin-dev-token", "127.0.0.1:5000", None).await;
        assert_eq!(ws_open(&base, "/ws?token=origin-dev-token", Some("http://evil.example")).await, Ok(()));
        assert_eq!(ws_open(&base, "/ws?token=origin-test-pw", Some("http://evil.example")).await, Err(401), "the console password is not the key");
        assert_eq!(ws_open(&base, "/ws", None).await, Ok(()), "the USB tunnel needs no key");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A proxy on this computer that sets only `X-Real-IP` passes on the
    /// `X-Forwarded-For` a guesser writes: a new one each time does not give
    /// each guess a fresh count.
    #[tokio::test]
    async fn a_written_forwarded_for_does_not_reset_the_wrong_password_count() {
        let (base, root) = serve("proxy-throttle-pw", "127.0.0.1:5000").await;
        let mut last = 0;
        for n in 1..=lan::MAX_TRIES + 1 {
            let forged = format!("198.51.100.{n}");
            let (status, _) = get_json(
                &base,
                &format!("/calls/api/devices?token=wrong-{n}"),
                &[("x-real-ip", "203.0.113.50"), ("x-forwarded-for", &forged)],
            )
            .await;
            last = status;
            if n <= lan::MAX_TRIES {
                assert_eq!(status, 401, "try {n}");
            }
        }
        assert_eq!(last, 429, "held back after {} wrong passwords", lan::MAX_TRIES);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn with_password_full_health_needs_the_password() {
        for peer in ["203.0.113.9:5000", "127.0.0.1:5000"] {
            let (base, root) = serve("health-test-pw", peer).await;
            let (status, body) = get_json(&base, "/health", &[]).await;
            assert_eq!(status, 200, "{peer}");
            assert_brief(&body);
            let (_, body) = get_json(&base, "/health?token=wrong-pw", &[]).await;
            assert_brief(&body);
            let (_, body) = get_json(&base, "/health?token=health-test-pw", &[]).await;
            assert_full(&body);
            let (_, body) = get_json(&base, "/health", &[("authorization", "Bearer health-test-pw")]).await;
            assert_full(&body);
            let (_, body) = get_json(&base, "/health", &[("x-calls-token", "health-test-pw")]).await;
            assert_full(&body);

            for (path, headers) in [
                ("/calls/api/health", vec![]),
                ("/calls/api/health?token=wrong-pw", vec![]),
                ("/calls/api/health", vec![("authorization", "Bearer wrong-pw")]),
            ] {
                let (status, body) = get_json(&base, path, &headers).await;
                assert_eq!(status, 401, "{peer} {path}");
                assert_eq!(body["code"], json!("unauthorized"));
                assert!(body.get("calls_data_dir").is_none());
            }
            let (status, body) = get_json(&base, "/calls/api/health", &[("authorization", "Bearer health-test-pw")]).await;
            assert_eq!(status, 200);
            assert_full(&body);
            let (status, body) = get_json(&base, "/calls/api/health?token=health-test-pw", &[("x-forwarded-for", "198.51.100.7")]).await;
            assert_eq!(status, 200);
            assert_full(&body);

            // The other console routes keep their own check.
            assert_eq!(get_json(&base, "/calls/api/devices", &[]).await.0, 401);
            assert_eq!(get_json(&base, "/calls/api/devices?token=health-test-pw", &[]).await.0, 200);
            assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// POST `{}` to `path` with `headers`: the status and the cookie it sets (`name=value`).
    async fn post_for_cookie(base: &str, path: &str, headers: &[(&str, &str)]) -> (u16, Option<String>, String) {
        let mut req = reqwest::Client::new().post(format!("{base}{path}")).json(&json!({}));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let set = res.headers().get("set-cookie").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let pair = set.split(';').next().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string);
        (status, pair, set)
    }

    /// The console trades its password once for a sign-in cookie: the cookie
    /// opens what the password opens, a change needs the console's own header,
    /// and signing out (here or everywhere) ends it. Scripts keep using the
    /// password header as before.
    #[tokio::test]
    async fn the_console_signs_in_with_a_cookie_and_signs_out() {
        let (base, root) = serve("cookie-test-pw", "203.0.113.9:5000").await;
        let ours = (console_session::CONSOLE_HEADER, "1");
        // A wrong password gets no cookie; neither does a request that is not JSON.
        let (status, pair, _) = post_for_cookie(&base, "/calls/api/login", &[("x-calls-token", "wrong-pw"), ours]).await;
        assert_eq!((status, pair), (401, None));
        let res = reqwest::Client::new()
            .post(format!("{base}/calls/api/login"))
            .header("x-calls-token", "cookie-test-pw")
            .header("content-type", "text/plain")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 400);
        assert!(res.headers().get("set-cookie").is_none());

        let (status, pair, set) = post_for_cookie(&base, "/calls/api/login", &[("x-calls-token", "cookie-test-pw"), ours]).await;
        assert_eq!(status, 200);
        let cookie = pair.expect("a sign-in cookie");
        assert!(cookie.starts_with("bageo_session=") && cookie.len() == "bageo_session=".len() + 64, "{cookie}");
        for part in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=2592000"] {
            assert!(set.contains(part), "{set}");
        }
        assert!(!set.contains("cookie-test-pw"), "the password is not in the cookie");
        let (_, second, _) = post_for_cookie(&base, "/calls/api/login", &[("authorization", "Bearer cookie-test-pw"), ours]).await;
        let second = second.expect("a second browser");
        assert_ne!(cookie, second);

        // Reading: the cookie opens the console and the full /health.
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &cookie)]).await.0, 200);
        assert_full(&get_json(&base, "/health", &[("cookie", &cookie)]).await.1);
        assert_brief(&get_json(&base, "/health", &[("cookie", "bageo_session=0123")]).await.1);
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &format!("{cookie}0"))]).await.0, 401);
        // The password header still works for scripts, the phone app and Bageo Status.
        assert_eq!(get_json(&base, "/calls/api/devices", &[("x-calls-token", "cookie-test-pw")]).await.0, 200);

        // A change sent without the console's header, or from another page, cannot use it.
        let (status, _, _) = post_for_cookie(&base, "/calls/api/logout-all", &[("cookie", &cookie)]).await;
        assert_eq!(status, 401);
        let (status, _, _) = post_for_cookie(&base, "/calls/api/logout-all", &[("cookie", &cookie), ours, ("origin", "http://evil.example")]).await;
        assert_eq!(status, 401);
        let (status, _, _) = post_for_cookie(&base, "/calls/api/logout", &[("cookie", &cookie), ("origin", "http://evil.example")]).await;
        assert_eq!(status, 200);
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &cookie)]).await.0, 200, "not signed out by another page");

        // Signing out here ends this browser's sign-in only.
        let (status, pair, set) = post_for_cookie(&base, "/calls/api/logout", &[("cookie", &cookie), ours]).await;
        assert_eq!(status, 200);
        assert_eq!(pair.as_deref(), Some("bageo_session="));
        assert!(set.contains("Max-Age=0"), "{set}");
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &cookie)]).await.0, 401);
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &second)]).await.0, 200);

        // The password, the keys and "everywhere" need the password itself: a
        // taken cookie can neither change the password nor take the keys.
        let origin = base.clone();
        let (status, body) = post_json(&base, reqwest::Method::PUT, "/calls/api/settings", json!({"ui_password": "taken-over-pw-1"}), &[("cookie", &second), ours]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("current_password")));
        for patch in [json!({"mcp_token": "x".repeat(30)}), json!({"gemini_api_key_clear": true}), json!({"backup_dir": "/tmp/elsewhere"}), json!({"notify_channels": []})] {
            let (status, body) = post_json(&base, reqwest::Method::PUT, "/calls/api/settings", patch.clone(), &[("cookie", &second), ours]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("current_password")), "{patch}");
        }
        let (status, body) = post_json(&base, reqwest::Method::POST, "/calls/api/backup/export", json!({"items": ["keys"]}), &[("cookie", &second), ours]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("current_password")));
        let (status, _, _) = post_for_cookie(&base, "/calls/api/logout-all", &[("cookie", &second), ours, ("origin", &origin)]).await;
        assert_eq!(status, 403);
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &second)]).await.0, 200, "still signed in");
        // With the password on the request: everywhere, the other browser too.
        let (status, _, _) = post_for_cookie(&base, "/calls/api/logout-all", &[("cookie", &second), ours, ("origin", &origin), ("x-calls-token", "cookie-test-pw")]).await;
        assert_eq!(status, 200);
        assert_eq!(get_json(&base, "/calls/api/devices", &[("cookie", &second)]).await.0, 401);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// With no password set, a request over loopback that names this computer
    /// by any other name (a proxy on it passing on its visitors' name) is
    /// another device: it is asked to set a password first.
    #[tokio::test]
    async fn over_loopback_another_name_needs_a_password_first() {
        let (base, root) = serve_auto("", "127.0.0.1:5000", "127.0.0.1:8787").await;
        // This computer by a loopback name may set the first password; by any other name it is another device.
        for host in ["127.0.0.1:8787", "localhost:8787", "[::1]:8787"] {
            let (status, body) = get_json(&base, "/calls/api/settings", &[("host", host)]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("set_password")), "{host}");
            assert_brief(&get_json(&base, "/health", &[("host", host)]).await.1);
        }
        for host in ["bageo.local", "bageo.local:8787"] {
            let (status, body) = get_json(&base, "/calls/api/settings", &[("host", host)]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{host}");
            assert_brief(&get_json(&base, "/health", &[("host", host)]).await.1);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// GET `path` with `Accept-Language`: the status and the text.
    async fn get_text(base: &str, path: &str, accept_language: &str) -> (u16, String) {
        let res = reqwest::Client::new()
            .get(format!("{base}{path}"))
            .header("accept-language", accept_language)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        (status, res.text().await.unwrap_or_default())
    }

    #[tokio::test]
    async fn automatic_mode_without_password_keeps_other_devices_out() {
        let (base, root) = serve_auto("", "203.0.113.9:5000", "192.168.1.20:8787").await;
        // A browser gets the page in its language; the API gets need_password.
        let (status, page) = get_text(&base, "/calls/", "zh-TW,zh;q=0.9").await;
        assert_eq!(status, 403);
        assert!(page.contains("請先設密碼") && page.contains("lang=\"zh-Hant\""), "{page}");
        let (status, page) = get_text(&base, "/", "de-DE,de;q=0.9").await;
        assert_eq!(status, 403);
        assert!(page.contains("Passwort"), "{page}");
        for path in ["/calls/api/list", "/calls/api/settings", "/calls/api/health", "/calls/api/devices"] {
            let (status, body) = get_json(&base, path, &[]).await;
            assert_eq!(status, 403, "{path}");
            assert_eq!(body["code"], json!("need_password"), "{path}");
        }
        // Nobody else may set the first password.
        let res = reqwest::Client::new()
            .post(format!("{base}/calls/api/initial-password"))
            .json(&json!({"password": "taken-over"}))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 403);
        // Short health, the notification buttons (signed) and phones with their key only.
        let (status, body) = get_json(&base, "/health", &[]).await;
        assert_eq!(status, 200);
        assert_brief(&body);
        let (status, _) = get_json(&base, "/calls/api/quick-action?op=block&target=0912345678", &[("accept", "application/json")]).await;
        assert_eq!(status, 410, "an unsigned link reaches its own check");
        assert_eq!(get_json(&base, "/ws", &[]).await.0, 401);
        // An .ics link: its own key opens it, another key does not get past the gate.
        let k = calendar::link_key("call/abc");
        let (status, body) = get_json(&base, &format!("/calls/api/call/abc/event.ics?k={k}"), &[]).await;
        assert_ne!(body["code"], json!("need_password"));
        assert_ne!(status, 403);
        let (status, body) = get_json(&base, &format!("/calls/api/call/other/event.ics?k={k}"), &[]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("need_password")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn automatic_mode_lets_this_computer_in_by_its_own_address() {
        for (peer, local) in [("127.0.0.1:5000", "127.0.0.1:8787"), ("192.168.1.20:5000", "192.168.1.20:80")] {
            let (base, root) = serve_auto("", peer, local).await;
            // This computer: the page, and the API asks for the first password.
            let (status, body) = get_json(&base, "/calls/api/devices", &[]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("set_password")), "{peer}");
            let (status, body) = get_json(&base, "/health", &[]).await;
            assert_eq!(status, 200);
            assert_brief(&body);
            assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
            // Through a proxy on this computer it is another device.
            let (status, body) = get_json(&base, "/calls/api/devices", &[("x-forwarded-for", "198.51.100.7")]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("need_password")), "{peer}");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[tokio::test]
    async fn automatic_mode_with_password_other_devices_use_it() {
        let (base, root) = serve_auto("auto-test-pw", "203.0.113.9:5000", "192.168.1.20:8787").await;
        assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
        let (status, body) = get_json(&base, "/calls/api/devices", &[]).await;
        assert_eq!((status, body["code"].clone()), (401, json!("unauthorized")));
        assert_eq!(get_json(&base, "/calls/api/devices?token=auto-test-pw", &[]).await.0, 200);
        let (_, body) = get_json(&base, "/health?token=auto-test-pw", &[]).await;
        assert_full(&body);
        // Phones still need their own key, whatever the console password.
        assert_eq!(get_json(&base, "/ws?token=auto-test-pw", &[]).await.0, 401);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn automatic_mode_refuses_names_that_are_not_this_computers() {
        // From this computer itself, no password: a page pointing its own name
        // here (DNS rebinding) gets nothing; this computer's names do.
        let (base, root) = serve_auto("", "192.168.1.20:5000", "192.168.1.20:8787").await;
        for host in ["evil.example", "evil.example:8787", "bageo.local.evil.example", "0.0.0.0"] {
            let (status, body) = get_json(&base, "/calls/api/settings", &[("host", host)]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("bad_host")), "{host}");
            let (status, _) = get_json(&base, "/calls/api/initial-password", &[("host", host)]).await;
            assert_eq!(status, 403, "{host}");
        }
        let (status, page) = get_text_host(&base, "/calls/", "evil.example", "ja").await;
        assert_eq!(status, 403);
        assert!(page.contains("このアドレスではコンソールを開けません"), "{page}");
        for host in ["127.0.0.1:8787", "localhost", "LOCALHOST.", "[::1]:8787", "192.168.1.20", "bageo.local", "bageo.local:8787"] {
            let (status, body) = get_json(&base, "/calls/api/settings", &[("host", host)]).await;
            assert_eq!((status, body["code"].clone()), (403, json!("set_password")), "{host}");
        }
        let _ = std::fs::remove_dir_all(&root);
        // Another device with the password: the same names only.
        let (base, root) = serve_auto("auto-host-pw", "203.0.113.30:5000", "192.168.1.20:8787").await;
        let (status, body) = get_json(&base, "/calls/api/settings?token=auto-host-pw", &[("host", "evil.example")]).await;
        assert_eq!((status, body["code"].clone()), (403, json!("bad_host")));
        assert_eq!(get_json(&base, "/calls/api/settings?token=auto-host-pw", &[("host", "bageo.local")]).await.0, 200);
        assert_eq!(get_json(&base, "/calls/api/settings?token=auto-host-pw", &[("host", "192.168.1.20:8787")]).await.0, 200);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// GET `path` naming `host`, with `Accept-Language`: the status and the text.
    async fn get_text_host(base: &str, path: &str, host: &str, accept_language: &str) -> (u16, String) {
        let res = reqwest::Client::new()
            .get(format!("{base}{path}"))
            .header("host", host)
            .header("accept-language", accept_language)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        (status, res.text().await.unwrap_or_default())
    }

    #[tokio::test]
    async fn wrong_passwords_from_another_device_slow_down_then_wait() {
        let (base, root) = serve("throttle-test-pw", "198.51.100.77:5000").await;
        let started = std::time::Instant::now();
        for n in 1..=lan::FREE_TRIES {
            let (status, _) = get_json(&base, &format!("/calls/api/devices?token=wrong-{n}"), &[]).await;
            assert_eq!(status, 401, "try {n}");
        }
        assert!(started.elapsed() < std::time::Duration::from_millis(900), "the first tries answer at once");
        let slow = std::time::Instant::now();
        for n in lan::FREE_TRIES + 1..=lan::MAX_TRIES {
            let (status, _) = get_json(&base, &format!("/calls/api/devices?token=wrong-{n}"), &[]).await;
            assert_eq!(status, 401, "try {n}");
        }
        assert!(slow.elapsed() >= std::time::Duration::from_secs(u64::from(lan::MAX_TRIES - lan::FREE_TRIES)), "later tries answer late");
        // Now even the right password waits.
        for path in ["/calls/api/devices?token=wrong-again", "/calls/api/devices?token=throttle-test-pw"] {
            let (status, body) = get_json(&base, path, &[]).await;
            assert_eq!((status, body["code"].clone()), (429, json!("too_many_tries")), "{path}");
        }
        // A page without a password still opens.
        assert_eq!(reqwest::get(format!("{base}/calls/")).await.unwrap().status().as_u16(), 200);
        let _ = std::fs::remove_dir_all(&root);

        // The same wrong password over and over (the console's parallel requests) counts once,
        // and a right one starts over.
        let (base, root) = serve("throttle-test-pw", "198.51.100.78:5000").await;
        for _ in 0..15 {
            assert_eq!(get_json(&base, "/calls/api/devices?token=stale-pw", &[]).await.0, 401);
        }
        assert_eq!(get_json(&base, "/calls/api/devices?token=throttle-test-pw", &[]).await.0, 200);
        let _ = std::fs::remove_dir_all(&root);

        // This computer is held back too: a reverse proxy on it can look just like it.
        let (base, root) = serve("throttle-test-pw", "127.0.0.1:5000").await;
        let mut last = 0;
        for n in 1..=lan::MAX_TRIES + 1 {
            last = get_json(&base, &format!("/calls/api/devices?token=local-wrong-{n}"), &[]).await.0;
        }
        assert_eq!(last, 429, "held back after {} wrong passwords", lan::MAX_TRIES);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Combination table for [`session_system`]: which instruction the three-way
/// picks, and which sections that string has. Tool arrays, the appointment
/// stub, the Cantonese note and a saved-contact paragraph are applied later
/// (or need the process-wide contact store) and are not forced here.
#[cfg(test)]
mod session_system_matrix {
    use super::*;

    const OWNER: &str = "Alex";
    const CALLER: &str = "matrix-no-such-caller";
    const SERIAL: &str = "matrix-t1";
    const APPT_SCRIPT: &str = "APPT-CALLBACK-SCRIPT";
    const VM_SCRIPT: &str = "VM-CALLBACK-SCRIPT";
    const ERRAND_SCRIPT: &str = "ERRAND-SCRIPT";

    const STALL_ZH: &str = "【推銷、保險、貸款、投資、詐騙、催繳／討債、惡意騷擾：陪他繞";
    const STALL_EN: &str = "[Sales, insurance, loans, investment, scams, debt collection, malicious harassment — keep them talking so they cannot hang up]";
    const URGENT_ZH: &str = "【對方有急事】";
    const URGENT_EN: &str = "[Something urgent]";
    const CONTACT_ZH: &str = "【誰打來的】";
    const CONTACT_EN: &str = "[Who is calling]";
    const APPT_MARK: &str = "[Appointments]";
    const YUE_ZH: &str = "【這通講粵語】";
    const YUE_EN: &str = "[This call is in Cantonese]";
    const LANG_ZH: &str = "【對方講別的語言】";
    const LANG_EN: &str = "[Caller speaks another language]";
    const HOLD_SELF_ZH: &str = "你等一下，先不要掛";
    const HOLD_ASSIST_ZH: &str = "我現在幫你打給Alex";
    const HOLD_SELF_EN: &str = "hold on a moment, don't hang up";
    const HOLD_ASSIST_EN: &str = "I'm calling Alex for you now";

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Call {
        Answer,
        ApptCb,
        VmCb,
        Errand,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Axis {
        Plain,
        Cantonese,
        SimLang,
        ForceStall,
        Urgent,
        ApptOn,
        ApptOff,
    }

    impl Call {
        fn label(self) -> &'static str {
            match self {
                Call::Answer => "answer",
                Call::ApptCb => "appt-callback",
                Call::VmCb => "vm-callback",
                Call::Errand => "errand",
            }
        }

        fn script(self) -> Option<&'static str> {
            match self {
                Call::Answer => None,
                Call::ApptCb => Some(APPT_SCRIPT),
                Call::VmCb => Some(VM_SCRIPT),
                Call::Errand => Some(ERRAND_SCRIPT),
            }
        }
    }

    impl Axis {
        fn label(self) -> &'static str {
            match self {
                Axis::Plain => "plain",
                Axis::Cantonese => "cantonese",
                Axis::SimLang => "sim-lang",
                Axis::ForceStall => "force-stall",
                Axis::Urgent => "urgent",
                Axis::ApptOn => "appt-on",
                Axis::ApptOff => "appt-off",
            }
        }

        fn prompt_lang(self) -> Option<locale::Lang> {
            match self {
                Axis::SimLang => Some(locale::Lang::En),
                _ => None,
            }
        }

        fn force_stall(self) -> bool {
            self == Axis::ForceStall
        }

        fn urgent(self) -> Option<(urgent_call::TransferWho, bool)> {
            match self {
                Axis::Urgent => Some((urgent_call::TransferWho::Whitelist, true)),
                _ => None,
            }
        }
    }

    fn settings(assistant: bool) -> RuntimeSettings {
        let mut rt = RuntimeSettings::from_base(&Settings::from_env());
        rt.language = "zh-TW".into();
        rt.answer_style = if assistant { "assistant".into() } else { "persona".into() };
        rt.gemini_persona_mode = true;
        rt.persona_stay_owner = true;
        rt.persona_stall_spam = false;
        rt.reply_in_caller_language = true;
        rt.owner_name = OWNER.into();
        rt.owner_aliases.clear();
        rt.gemini_persona_prompt.clear();
        rt.gemini_assistant_prompt.clear();
        rt.gemini_system_prompt.clear();
        rt.knowledge_notes.clear();
        rt.contact_knowledge_notes.clear();
        rt.owner_status_enabled = false;
        rt.owner_status_text.clear();
        rt.about_callers.clear();
        rt.about_work.clear();
        rt.about_say.clear();
        rt.about_avoid.clear();
        rt.about_parcel.clear();
        rt.about_extra.clear();
        rt.about_message_asks.clear();
        rt.knowledge_contacts_only = false;
        rt.home_speak.clear();
        rt
    }

    fn input_system(rt: &RuntimeSettings, call: Call, lang: Option<locale::Lang>) -> String {
        match call.script() {
            Some(script) => script.to_string(),
            None => rt.gemini_system_prompt_for_call_in(lang),
        }
    }

    /// Call-backs and errands keep the script. Answering still takes the stall
    /// prompt on a force-stall number, otherwise the contact paragraph path.
    fn expect_kind(call: Call, axis: Axis) -> super::SystemKind {
        if call != Call::Answer {
            super::SystemKind::AsGiven
        } else if axis == Axis::ForceStall {
            super::SystemKind::Stall
        } else {
            super::SystemKind::WithCaller
        }
    }

    fn cell_name(call: Call, assistant: bool, axis: Axis) -> String {
        format!(
            "{}|{}|{}",
            call.label(),
            if assistant { "assistant" } else { "self" },
            axis.label()
        )
    }

    fn pick(rt: &RuntimeSettings, call: Call, axis: Axis) -> super::SystemPick {
        let lang = axis.prompt_lang();
        let system = input_system(rt, call, lang);
        super::session_system(
            rt,
            SERIAL,
            axis.force_stall(),
            true,
            call == Call::Errand,
            matches!(call, Call::ApptCb | Call::VmCb),
            &system,
            lang,
            CALLER,
            axis.urgent(),
        )
    }

    fn assert_has(cell: &str, text: &str, marker: &str) {
        assert!(text.contains(marker), "{cell}: missing {marker:?}");
    }

    fn assert_missing(cell: &str, text: &str, marker: &str) {
        assert!(!text.contains(marker), "{cell}: unexpected {marker:?}");
    }

    fn assert_same(cell: &str, got: &str, expect: &str) {
        if got == expect {
            return;
        }
        let at = got.chars().zip(expect.chars()).position(|(a, b)| a != b).unwrap_or(0);
        panic!(
            "{cell}: text differs at char {at} (got {} chars, expect {} chars)",
            got.chars().count(),
            expect.chars().count()
        );
    }

    fn section_checks(cell: &str, call: Call, axis: Axis, kind: super::SystemKind, text: &str, assistant: bool) {
        let en = axis == Axis::SimLang;
        let stall = if en { STALL_EN } else { STALL_ZH };
        let other_stall = if en { STALL_ZH } else { STALL_EN };
        let urgent = if en { URGENT_EN } else { URGENT_ZH };
        let contact = if en { CONTACT_EN } else { CONTACT_ZH };
        let yue = if en { YUE_EN } else { YUE_ZH };
        let lang_note = if en { LANG_EN } else { LANG_ZH };
        assert_missing(cell, text, APPT_MARK);
        assert_missing(cell, text, yue);
        assert_missing(cell, text, contact);
        assert_missing(cell, text, other_stall);
        match kind {
            super::SystemKind::Stall => {
                assert_has(cell, text, stall);
                assert_has(cell, text, lang_note);
                assert_missing(cell, text, urgent);
                if let Some(script) = call.script() {
                    assert_missing(cell, text, script);
                }
            }
            super::SystemKind::WithCaller => {
                assert_missing(cell, text, stall);
                if axis == Axis::Urgent {
                    assert_has(cell, text, urgent);
                    let (hold, other) = match (en, assistant) {
                        (false, false) => (HOLD_SELF_ZH, HOLD_ASSIST_ZH),
                        (false, true) => (HOLD_ASSIST_ZH, HOLD_SELF_ZH),
                        (true, false) => (HOLD_SELF_EN, HOLD_ASSIST_EN),
                        (true, true) => (HOLD_ASSIST_EN, HOLD_SELF_EN),
                    };
                    assert_has(cell, text, hold);
                    assert_missing(cell, text, other);
                } else {
                    assert_missing(cell, text, urgent);
                }
                match call {
                    Call::Answer => assert_has(cell, text, lang_note),
                    Call::ApptCb | Call::VmCb | Call::Errand => assert_missing(cell, text, lang_note),
                }
            }
            super::SystemKind::AsGiven => {
                assert_missing(cell, text, stall);
                assert_missing(cell, text, urgent);
                assert_missing(cell, text, lang_note);
            }
        }
    }

    #[test]
    fn session_system_matrix_locks_the_current_sections() {
        let self_rt = settings(false);
        let asst_rt = settings(true);
        for assistant in [false, true] {
            let rt = if assistant { &asst_rt } else { &self_rt };
            let other = if assistant { &self_rt } else { &asst_rt };
            for call in [Call::Answer, Call::ApptCb, Call::VmCb, Call::Errand] {
                for axis in [Axis::Plain, Axis::Cantonese, Axis::SimLang, Axis::ForceStall, Axis::Urgent, Axis::ApptOn, Axis::ApptOff] {
                    let cell = cell_name(call, assistant, axis);
                    let lang = axis.prompt_lang();
                    let input = input_system(rt, call, lang);
                    let picked = pick(rt, call, axis);
                    let kind = expect_kind(call, axis);
                    assert_eq!(picked.kind, kind, "{cell}");
                    section_checks(&cell, call, axis, kind, &picked.system, assistant);
                    match kind {
                        super::SystemKind::Stall => {
                            assert_same(&cell, &picked.system, &rt.persona_stall_system_prompt_in(lang));
                            assert_ne!(picked.system, other.persona_stall_system_prompt_in(lang), "{cell}: role ignored");
                        }
                        super::SystemKind::WithCaller if axis == Axis::Urgent => {
                            let spoken = lang.unwrap_or_else(|| rt.lang());
                            let block = contacts::urgent_block(spoken, assistant, OWNER, urgent_call::TransferWho::Whitelist, true);
                            let expect = contacts::with_caller_block(&input, spoken, &block);
                            assert_same(&cell, &picked.system, &expect);
                        }
                        super::SystemKind::WithCaller | super::SystemKind::AsGiven => assert_same(&cell, &picked.system, &input),
                    }
                    // Cantonese and appointment on/off are not inputs here.
                    if matches!(axis, Axis::Cantonese | Axis::ApptOn | Axis::ApptOff) {
                        assert_same(&format!("{cell}: same as plain"), &picked.system, &pick(rt, call, Axis::Plain).system);
                    }
                }
            }
        }
        // Not a matrix axis: persona off never takes the stall prompt.
        let rt = &self_rt;
        let kept = super::session_system(rt, SERIAL, true, false, false, false, APPT_SCRIPT, None, CALLER, None);
        assert_eq!(kept.kind, super::SystemKind::AsGiven);
        assert_eq!(kept.system, APPT_SCRIPT);
    }

    /// Setting `gemini_caller_number` off: no digit of the other side's number is in any
    /// session's instruction, in every kind of call, whatever the script quotes. On, the
    /// number is there as before; an errand's brief is never touched.
    #[test]
    fn a_number_the_owner_keeps_is_in_no_session() {
        const NUMBER: &str = "+12025550143";
        for assistant in [false, true] {
            for code in ["zh-TW", "zh-CN", "en", "ja", "de", "ar"] {
                let mut rt = settings(assistant);
                rt.language = code.into();
                let quoted = "SCRIPT «Lee, (202) 555-0143, called about 2026-11-14»";
                for on in [true, false] {
                    rt.gemini_caller_number = on;
                    for (stall, errand, callback) in [(false, false, false), (true, false, false), (false, false, true), (false, true, false)] {
                        let cell = format!("{code}|assistant={assistant}|on={on}|stall={stall}|errand={errand}|callback={callback}");
                        let system = super::session_system(&rt, SERIAL, stall, true, errand, callback, quoted, None, NUMBER, None).system;
                        if stall {
                            assert!(!crate::said_number::gives_away(&system, NUMBER), "{cell}");
                            continue;
                        }
                        assert_eq!(crate::said_number::gives_away(&system, NUMBER), on || errand, "{cell}: {system}");
                        assert!(system.contains("called about 2026-11-14"), "{cell}");
                        if on && !errand && !callback {
                            assert!(system.contains(NUMBER), "{cell}");
                        }
                        if errand {
                            assert_eq!(system, quoted, "{cell}");
                        }
                    }
                }
            }
        }
    }

    /// A call-back to a force-stall number keeps the call-back script: no stall
    /// section and no contact section. Four cells: appointment / voicemail
    /// call-back × self / assistant.
    #[test]
    fn callback_to_a_force_stall_number_keeps_the_script() {
        for assistant in [false, true] {
            let rt = settings(assistant);
            for call in [Call::ApptCb, Call::VmCb] {
                let picked = pick(&rt, call, Axis::ForceStall);
                let cell = cell_name(call, assistant, Axis::ForceStall);
                let script = call.script().unwrap();
                assert_eq!(picked.kind, super::SystemKind::AsGiven, "{cell}");
                assert_eq!(picked.system, script, "{cell}");
                assert_missing(&cell, &picked.system, STALL_ZH);
                assert_missing(&cell, &picked.system, STALL_EN);
                assert_missing(&cell, &picked.system, CONTACT_ZH);
                assert_missing(&cell, &picked.system, CONTACT_EN);
                let answer = pick(&rt, Call::Answer, Axis::ForceStall);
                assert_eq!(answer.kind, super::SystemKind::Stall, "{cell}: answering unchanged");
                assert_ne!(picked.system, answer.system, "{cell}: call-back took the stall prompt");
            }
        }
    }

    /// Setting language changes the stall prompt, not a call-back script.
    /// Chinese and English drafts stay byte for byte under zh-TW, English,
    /// Japanese and Spanish, including when the prompt language differs.
    #[test]
    fn callback_script_is_kept_in_each_setting_language() {
        const SCRIPT_ZH: &str = "CALLBACK-ZH 你在替主人回電。對方出聲後，一次把要回的話說完。";
        const SCRIPT_EN: &str = "CALLBACK-EN You are calling back for the owner. Once they speak, give the answer in one go.";
        let langs = [
            ("zh-TW", locale::Lang::ZhTw),
            ("en", locale::Lang::En),
            ("ja", locale::Lang::Ja),
            ("es", locale::Lang::Es),
        ];
        for assistant in [false, true] {
            let mut rt = settings(assistant);
            for (code, lang) in langs {
                rt.language = code.into();
                for prompt_lang in [None, Some(lang), Some(locale::Lang::En), Some(locale::Lang::Ja)] {
                    for script in [SCRIPT_ZH, SCRIPT_EN] {
                        let cell = format!("{code}|{prompt_lang:?}|assistant={assistant}");
                        let picked = super::session_system(
                            &rt,
                            SERIAL,
                            true,
                            true,
                            false,
                            true,
                            script,
                            prompt_lang,
                            CALLER,
                            Some((urgent_call::TransferWho::Whitelist, true)),
                        );
                        assert_eq!(picked.kind, super::SystemKind::AsGiven, "{cell}");
                        assert_eq!(picked.system, script, "{cell}");
                        let stall = rt.persona_stall_system_prompt_in(prompt_lang);
                        assert_ne!(stall, script, "{cell}: stall prompt collided with the script");
                        assert!(!picked.system.contains(CONTACT_ZH) && !picked.system.contains(CONTACT_EN), "{cell}");
                    }
                }
                let answer = super::session_system(&rt, SERIAL, true, true, false, false, "answer", None, CALLER, None);
                assert_eq!(answer.kind, super::SystemKind::Stall, "{code}: answering still takes the stall prompt");
                assert_eq!(answer.system, rt.persona_stall_system_prompt_in(None), "{code}");
            }
        }
        let zh = settings(false);
        let mut en = settings(false);
        en.language = "en".into();
        assert_ne!(zh.persona_stall_system_prompt_in(None), en.persona_stall_system_prompt_in(None));
        assert!(zh.persona_stall_system_prompt_in(None).contains(STALL_ZH));
        assert!(en.persona_stall_system_prompt_in(None).contains(STALL_EN));
    }

    /// A saved contact's paragraph is added only inside [`contacts::with_caller`].
    /// The contact store is a process-wide `OnceLock` (`contacts::install`, set
    /// once) and cannot be installed here without racing other tests, so this
    /// proves the condition: a call-back returns the script unchanged, and
    /// therefore cannot carry that paragraph, whatever the store holds.
    #[test]
    fn callback_skips_the_contact_paragraph() {
        const NAMES: [&str; 10] = ["王小明", "山田太郎", "김민준", "José Núñez", "Ελένη", "Иван", "محمد", "דוד", "प्रिया", "สมชาย"];
        let script = "CALLBACK-SCRIPT 你在替主人回電。Once they speak, give the answer in one go.";
        for assistant in [false, true] {
            let rt = settings(assistant);
            for (code, lang) in [("zh-TW", locale::Lang::ZhTw), ("en", locale::Lang::En), ("ja", locale::Lang::Ja), ("es", locale::Lang::Es)] {
                let mut rt = rt.clone();
                rt.language = code.into();
                for name in NAMES {
                    let block = contacts::caller_block(lang, assistant, OWNER, name, "note");
                    assert!(block.contains(name), "{code} {name}: paragraph missing the name");
                    let marker = if lang == locale::Lang::ZhTw { CONTACT_ZH } else { CONTACT_EN };
                    assert!(block.contains(marker), "{code} {name}: paragraph missing {marker}");
                    assert!(!script.contains(name), "script must not already contain {name}");
                }
                let picked = super::session_system(
                    &rt,
                    SERIAL,
                    true,
                    true,
                    false,
                    true,
                    script,
                    Some(lang),
                    CALLER,
                    Some((urgent_call::TransferWho::Contact, true)),
                );
                assert_eq!(picked.kind, super::SystemKind::AsGiven, "{code}");
                assert_eq!(picked.system, script, "{code}");
                for name in NAMES {
                    assert!(!picked.system.contains(name), "{code}: call-back prompt contains {name}");
                }
                assert_missing(code, &picked.system, CONTACT_ZH);
                assert_missing(code, &picked.system, CONTACT_EN);
                let answer = super::session_system(&rt, SERIAL, false, true, false, false, "answer-prompt", Some(lang), CALLER, None);
                assert_eq!(answer.kind, super::SystemKind::WithCaller, "{code}: answering still takes the contact path");
            }
        }
    }
}

/// Call start, run-to-end, and the voice-menu helpers, driven with a fake phone
/// and fake session events. These run before the functions move, and again after.
#[cfg(test)]
mod call_flow_b_tests {
    use super::*;
    use callback::test_socket::{self, PhoneEnd};
    use futures_util::StreamExt;
    use serde_json::json;
    use std::time::Duration;

    fn serial(tag: &str) -> String {
        format!("l3b-{tag}-{}", uuid::Uuid::new_v4().simple())
    }

    /// A test agent with secrets cleared, so a fallback path cannot call out.
    fn agent(tag: &str) -> (AppState, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("bageo-l3b-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut base = Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.sample_rate = 16_000;
        base.telegram_bot_token.clear();
        base.telegram_chat_id.clear();
        base.summary_api_key.clear();
        base.summary_api_key_old_env = false;
        base.openrouter_api_key.clear();
        base.calls_ui_token.clear();
        base.notify_gateway_url.clear();
        base.notify_webhook_url.clear();
        base.device_token.clear();
        base.gemini_api_key = Default::default();
        base.trtc_secret_key = Default::default();
        base.trtc_secret_id = Default::default();
        base.trtc_cloud_secret_key = Default::default();
        base.trtc_llm_config = Default::default();
        base.trtc_tts_config = Default::default();
        let settings_store = SettingsStore::load(base.clone());
        let _ = settings_store.apply_patch(&json!({
            "language": "zh-TW",
            "gemini_persona_mode": true,
            "ivr_start_delay_ms": 0,
            "ambience_kind": "off",
            "answer_unknown_callers": false,
        }));
        let (mut state, made) = health_access_tests::make_test_app_state(tag);
        state.settings = base;
        state.settings_store = settings_store;
        state.ivr_vm_intro_pcm = Some(Arc::new(vec![0u8; 4]));
        let _ = std::fs::remove_dir_all(&made);
        (state, root)
    }

    fn assistant(state: &AppState) {
        state
            .settings_store
            .apply_patch(&json!({"gemini_persona_mode": false, "language": "zh-TW"}))
            .unwrap();
    }

    async fn opened_call(state: &AppState, serial: &str, caller: &str) -> ActiveCallSlot {
        let call = state.calls.start(serial, caller, 16_000, "active").await.expect("call record");
        Arc::new(Mutex::new(Some(call)))
    }

    async fn current_guard() -> MediaCallGuard {
        MediaCallGuard::inactive().next().await
    }

    async fn has(slot: &ActiveCallSlot, ev: &str) -> bool {
        slot.lock().await.as_ref().is_some_and(|c| c.has_event(ev))
    }

    async fn hangup_reason(phone: &mut PhoneEnd, wait: Duration) -> Option<String> {
        let until = tokio::time::Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return None;
            }
            match tokio::time::timeout(left, phone.next()).await {
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t)))) => {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap_or(Value::Null);
                    if v["type"] == "hangup" {
                        return v["reason"].as_str().map(|s| s.to_string());
                    }
                }
                Ok(Some(Ok(_))) => continue,
                _ => return None,
            }
        }
    }

    async fn phase_becomes(phase: &std::sync::Mutex<IvrPhase>, want: IvrPhase, wait: Duration) -> bool {
        let until = tokio::time::Instant::now() + wait;
        loop {
            if *phase.lock().unwrap_or_else(|e| e.into_inner()) == want {
                return true;
            }
            if tokio::time::Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A normal incoming number is greeted: the menu starts, then the AI is armed.
    #[tokio::test]
    async fn a_normal_call_is_greeted_and_arms_the_ai() {
        let (state, root) = agent("greet");
        let serial = serial("greet");
        let caller = "0200001111";
        let plan = plan_hello_routing(&serial, caller, false, false, || false);
        assert_eq!(plan.route, CidRoute::Greet);
        assert!(plan.allow_ring_prewarm);
        let (sink, _phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, caller).await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        let arm = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Notify::new());
        let plays = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        start_ivr_prompt(
            &sink,
            &state,
            &serial,
            &phase,
            &busy,
            &slot,
            &arm,
            &wake,
            &plays,
            &cancel,
            false,
            None,
        )
        .await;
        // The greeting task may already have finished the settle; the stable result is the arm.
        let until = tokio::time::Instant::now() + Duration::from_secs(2);
        while !arm.load(Ordering::Relaxed) && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(arm.load(Ordering::Relaxed), "a normal call arms the AI after the greeting settle");
        assert_eq!(*phase.lock().unwrap(), IvrPhase::WaitDtmf);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A hidden number is turned away: announcement path, then hangup. No AI.
    #[tokio::test]
    async fn a_hidden_number_is_turned_away() {
        let (state, root) = agent("hidden");
        let serial = serial("hidden");
        for token in ["unknown", "PRIVATE", "hidden"] {
            assert_eq!(
                plan_hello_routing(&serial, token, false, false, || false).route,
                CidRoute::Reject,
                "{token}"
            );
        }
        let (sink, mut phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, "unknown").await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut hold = None;
        start_unknown_caller_reject(&sink, &state, &serial, &phase, &busy, &mut hold, &slot, &cancel).await;
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Goodbye);
        assert!(cancel.load(Ordering::Relaxed), "the greeting must not start");
        let reason = hangup_reason(&mut phone, Duration::from_secs(5)).await;
        assert_eq!(reason.as_deref(), Some("unknown_caller_reject"));
        assert!(phase_becomes(&phase, IvrPhase::Done, Duration::from_secs(2)).await);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A blocked number is announced and hung up, and the record says why.
    #[tokio::test]
    async fn a_blocked_number_is_announced_and_hung_up() {
        let (state, root) = agent("blocked");
        let serial = serial("blocked");
        let caller = "0200002222";
        assert_eq!(
            plan_hello_routing(&serial, caller, true, false, || true).route,
            CidRoute::RejectList
        );
        let (sink, mut phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, caller).await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut hold = None;
        start_reject_list_announce(
            &sink, &state, &serial, caller, &phase, &busy, &mut hold, &slot, &cancel,
        )
        .await;
        assert!(has(&slot, "reject_list").await);
        assert_eq!(*phase.lock().unwrap(), IvrPhase::Goodbye);
        let reason = hangup_reason(&mut phone, Duration::from_secs(5)).await;
        assert_eq!(reason.as_deref(), Some("reject_list"));
        assert!(phase_becomes(&phase, IvrPhase::Done, Duration::from_secs(2)).await);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// AI entry does nothing for a call that already ended, or while the greeting plays.
    #[tokio::test]
    async fn ai_entry_skips_a_stale_call_and_a_greeting_still_playing() {
        let (state, root) = agent("entry");
        let serial = serial("entry");
        let (sink, _phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, "0200003333").await;
        let rt = state.settings_store.snapshot();
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        let mut hold_started = false;
        let mut hold = None;
        let transcript = Arc::new(std::sync::Mutex::new(String::new()));
        let up = Arc::new(std::sync::Mutex::new(None));
        let audio_open = Arc::new(AtomicBool::new(false));
        let opened_at = Arc::new(std::sync::Mutex::new(None));
        let setup = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let mut prewarmed = false;
        enter_gemini_or_voicemail(
            &sink, &state, &serial, &phase, &busy, &mut hold_started, &mut hold, &slot, &rt, &transcript, &up,
            16_000, false, &audio_open, &opened_at, &setup, &failed, &mut prewarmed, &MediaCallGuard::inactive(),
        );
        assert_eq!(*phase.lock().unwrap(), IvrPhase::WaitDtmf);
        assert!(!audio_open.load(Ordering::Relaxed));
        *phase.lock().unwrap() = IvrPhase::PlayPrompt;
        let guard = current_guard().await;
        enter_gemini_or_voicemail(
            &sink, &state, &serial, &phase, &busy, &mut hold_started, &mut hold, &slot, &rt, &transcript, &up,
            16_000, false, &audio_open, &opened_at, &setup, &failed, &mut prewarmed, &guard,
        );
        assert_eq!(*phase.lock().unwrap(), IvrPhase::PlayPrompt);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// No key: the call goes to voicemail instead of opening a model session.
    #[tokio::test]
    async fn ai_entry_without_a_key_goes_to_voicemail() {
        let (state, root) = agent("nokey");
        assistant(&state);
        let serial = serial("nokey");
        let (sink, _phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, "0200004444").await;
        let rt = state.settings_store.snapshot();
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        let mut hold_started = false;
        let mut hold = None;
        let transcript = Arc::new(std::sync::Mutex::new(String::new()));
        let up = Arc::new(std::sync::Mutex::new(None));
        let audio_open = Arc::new(AtomicBool::new(false));
        let opened_at = Arc::new(std::sync::Mutex::new(None));
        let setup = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let mut prewarmed = false;
        let guard = current_guard().await;
        enter_gemini_or_voicemail(
            &sink, &state, &serial, &phase, &busy, &mut hold_started, &mut hold, &slot, &rt, &transcript, &up,
            16_000, false, &audio_open, &opened_at, &setup, &failed, &mut prewarmed, &guard,
        );
        assert!(phase_becomes(&phase, IvrPhase::VoicemailIntro, Duration::from_secs(3)).await);
        let until = tokio::time::Instant::now() + Duration::from_secs(3);
        let mut saw = false;
        while tokio::time::Instant::now() < until {
            if has(&slot, "voicemail_intro").await {
                saw = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw, "voicemail intro is recorded");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn ended_session(reason: anyhow::Result<gemini_live::SessionEndReason>) -> GeminiSessionCore {
        let (_dl_tx, dl_rx) = tokio::sync::mpsc::unbounded_channel();
        // Drop the sender so the player sees a closed line.
        GeminiSessionCore {
            session: tokio::spawn(async move { reason }),
            dl_rx,
            media_guard: Arc::new(std::sync::OnceLock::new()),
            force_hangup: Arc::new(AtomicBool::new(false)),
            delivered_bytes: Arc::new(AtomicU64::new(0)),
            play_head: gemini_live::DownlinkPlayHead::new(),
            stall_engaged: Arc::new(AtomicBool::new(false)),
            stall_judgement: Default::default(),
            barge_in: Arc::new(AtomicBool::new(false)),
            appointments: None,
            caller: Arc::new(std::sync::Mutex::new("0200005555".into())),
            urgent_reason: Default::default(),
            urgent_call: None,
            scam_defence: true,
        }
    }

    fn ended_session_with_audio(reason: gemini_live::SessionEndReason) -> GeminiSessionCore {
        let (dl_tx, dl_rx) = tokio::sync::mpsc::unbounded_channel();
        dl_tx.send(vec![0u8; 1280]).unwrap();
        drop(dl_tx);
        let mut core = ended_session(Ok(reason));
        core.dl_rx = dl_rx;
        core
    }

    async fn run_end(
        state: &AppState,
        serial: &str,
        slot: ActiveCallSlot,
        core: GeminiSessionCore,
        persona: bool,
        fail_vm: Option<(Arc<std::sync::Mutex<IvrPhase>>, Arc<Mutex<()>>)>,
    ) -> (WsSink, PhoneEnd) {
        let (sink, phone) = test_socket::phone_socket().await;
        let guard = current_guard().await;
        run_gemini_session_to_end(
            core,
            sink.clone(),
            state.clone(),
            serial.to_string(),
            slot,
            Arc::new(AtomicBool::new(false)),
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(String::new())),
            None,
            16_000,
            Arc::new(AtomicBool::new(true)),
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),
            false,
            fail_vm,
            0,
            guard,
            persona,
        )
        .await;
        (sink, phone)
    }

    /// The phone's "put it through to my other phone", both times
    /// (`forward_when`) × the other phone answers or not. The session is live
    /// until the test ends it; the test plays the model (its audio and its
    /// hold-on line) and the phone (its add_call reports).
    async fn forward_case(tag: &str, at_once: bool, answered: bool) {
        use gemini_live::SessionEndReason;
        let (state, root) = agent(tag);
        // Outside the phone app the number comes from `whitelist_mode` emergency;
        // what follows the hold-on line is the same.
        state
            .settings_store
            .apply_patch(&json!({"whitelist_mode": "emergency", "whitelist_forward_number": "+15550001111"}))
            .unwrap();
        let serial = serial(tag);
        let slot = opened_call(&state, &serial, "0200008888").await;
        let ctl = Arc::new(if at_once { urgent_call::CallCtl::default().dialed_at_once() } else { urgent_call::CallCtl::default() });
        let (dl_tx, dl_rx) = tokio::sync::mpsc::unbounded_channel();
        let (end_tx, end_rx) = tokio::sync::oneshot::channel::<anyhow::Result<SessionEndReason>>();
        let mut core = ended_session(Ok(SessionEndReason::Goodbye));
        core.session = tokio::spawn(async move { end_rx.await.unwrap_or(Ok(SessionEndReason::Cancelled)) });
        core.dl_rx = dl_rx;
        core.urgent_call = Some(ctl.clone());
        let delivered = core.delivered_bytes.clone();
        let (sink, mut phone) = test_socket::phone_socket().await;
        let guard = current_guard().await;
        let run = run_gemini_session_to_end(
            core,
            sink.clone(),
            state.clone(),
            serial.clone(),
            slot.clone(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(String::new())),
            None,
            16_000,
            Arc::new(AtomicBool::new(true)),
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),
            false,
            None,
            0,
            guard,
            true,
        );
        let rt = state.settings_store.snapshot();
        let drive = async move {
            let take_say = |wait: Duration| {
                let ctl = ctl.clone();
                async move {
                    let until = tokio::time::Instant::now() + wait;
                    while tokio::time::Instant::now() < until {
                        if let Some(t) = ctl.take_say() {
                            return Some(t);
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    None
                }
            };
            // The AI's greeting.
            dl_tx.send(vec![0u8; 1280]).unwrap();
            if at_once {
                // Put through at once: the AI is asked for its hold-on line.
                let turn = take_say(Duration::from_secs(8)).await.expect("hold-on line asked for");
                assert_eq!(turn, urgent_call::put_through_turn(rt.lang(), rt.is_assistant_style(), &rt.owner_name));
            } else {
                // Only on an urgent matter: nothing is dialed meanwhile.
                let quiet_until = tokio::time::Instant::now() + Duration::from_millis(6_500);
                loop {
                    let left = quiet_until.saturating_duration_since(tokio::time::Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    if let Some(msg) = test_socket::next_json(&mut phone, left).await {
                        assert_ne!(msg["type"], "add_call", "dialed without an urgent matter");
                    }
                }
                assert!(ctl.take_say().is_none());
                // The caller says it is urgent; the AI says its hold-on line.
                ctl.note_hold_line_from(delivered.load(Ordering::Relaxed));
            }
            // The hold-on line plays; the phone then dials the other phone.
            dl_tx.send(vec![0u8; 1280]).unwrap();
            let add = loop {
                let msg = test_socket::next_json(&mut phone, Duration::from_secs(15)).await.expect("add_call");
                if msg["type"] == "add_call" {
                    break msg;
                }
            };
            assert_eq!(add["number"], "+15550001111");
            assert_eq!(add["merge"], true);
            let id = add["id"].as_str().unwrap().to_string();
            assert!(urgent_call::deliver(&json!({"type": "add_call_result", "id": id, "status": "dialing"})));
            if answered {
                assert!(urgent_call::deliver(&json!({"type": "add_call_result", "id": id, "status": "merged"})));
                let until = tokio::time::Instant::now() + Duration::from_secs(5);
                while !ctl.is_handed() && tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                assert!(ctl.is_handed(), "merged: the call is the two of theirs");
                let _ = end_tx.send(Ok(SessionEndReason::Handed));
            } else {
                assert!(urgent_call::deliver(&json!({"type": "add_call_result", "id": id, "status": "failed", "reason": "no_answer"})));
                // The AI comes back and says the owner will call back.
                let turn = take_say(Duration::from_secs(5)).await.expect("the AI is back");
                assert_eq!(turn, urgent_call::not_answered_turn(rt.lang(), rt.is_assistant_style(), &rt.owner_name));
                assert!(!ctl.is_handed() && !ctl.is_paused());
                let _ = end_tx.send(Ok(SessionEndReason::Goodbye));
            }
            drop(dl_tx);
        };
        tokio::join!(run, drive);
        assert!(has(&slot, if answered { "whitelist_urgent_call_merged" } else { "whitelist_urgent_call_failed:no_answer" }).await);
        urgent_call::clear_owner_on_call(&canonical_device_serial(&serial));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn forward_at_once_the_other_phone_answers() {
        forward_case("fwd-ring-yes", true, true).await;
    }

    #[tokio::test]
    async fn forward_at_once_the_other_phone_does_not_answer() {
        forward_case("fwd-ring-no", true, false).await;
    }

    #[tokio::test]
    async fn forward_when_urgent_the_other_phone_answers() {
        forward_case("fwd-urgent-yes", false, true).await;
    }

    #[tokio::test]
    async fn forward_when_urgent_the_other_phone_does_not_answer() {
        forward_case("fwd-urgent-no", false, false).await;
    }

    /// A session that delivered audio and said goodbye hangs up. No voicemail.
    #[tokio::test]
    async fn a_finished_session_hangs_up() {
        let (state, root) = agent("end-ok");
        let serial = serial("end-ok");
        let slot = opened_call(&state, &serial, "0200005555").await;
        let core = ended_session_with_audio(gemini_live::SessionEndReason::Goodbye);
        let (_sink, mut phone) = run_end(&state, &serial, slot.clone(), core, true, None).await;
        let reason = hangup_reason(&mut phone, Duration::from_secs(8)).await;
        assert_eq!(reason.as_deref(), Some("gemini_live_goodbye"));
        assert!(!has(&slot, "voicemail_intro").await);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The model fails after it had started talking: persona mode hangs up, and says so.
    #[tokio::test]
    async fn an_ai_failure_hangs_up_without_voicemail() {
        let (state, root) = agent("end-fail");
        let serial = serial("end-fail");
        let slot = opened_call(&state, &serial, "0200006666").await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let busy = Arc::new(Mutex::new(()));
        let core = ended_session(Err(anyhow::anyhow!("model unavailable")));
        let (_sink, mut phone) = run_end(
            &state,
            &serial,
            slot.clone(),
            core,
            true,
            Some((phase.clone(), busy)),
        )
        .await;
        let reason = hangup_reason(&mut phone, Duration::from_secs(8)).await;
        assert_eq!(reason.as_deref(), Some("persona_ai_unavailable"));
        assert!(has(&slot, "persona_ai_fail_hangup").await);
        assert!(!has(&slot, "voicemail_intro").await);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Assistant mode, model failed: the caller is handed to voicemail, not hung up at once.
    #[tokio::test]
    async fn an_ai_failure_in_assistant_mode_goes_to_voicemail() {
        let (state, root) = agent("end-vm");
        assistant(&state);
        let serial = serial("end-vm");
        let slot = opened_call(&state, &serial, "0200007777").await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::LiveAi));
        let busy = Arc::new(Mutex::new(()));
        let core = ended_session(Err(anyhow::anyhow!("model unavailable")));
        let (_sink, mut phone) = run_end(
            &state,
            &serial,
            slot.clone(),
            core,
            false,
            Some((phase.clone(), busy)),
        )
        .await;
        assert!(phase_becomes(&phase, IvrPhase::VoicemailIntro, Duration::from_secs(3)).await);
        assert!(has(&slot, "voicemail_intro").await);
        // The voicemail intro is still playing; a goodbye hangup must not have won.
        let early = hangup_reason(&mut phone, Duration::from_millis(200)).await;
        assert!(early.is_none(), "voicemail must not hang up at once: {early:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Shop mode: a pitch in any of the nine languages is not checked for, stalls
    /// nothing and keeps no call to the owner back; recordings are still hung up on.
    #[test]
    fn shop_no_scam_for_a_pitch_in_nine_languages() {
        let number = "0200007777";
        let known = gemini_live::CallerContextFn(Arc::new(move || stall_review::CallerContext {
            number: number.into(),
            flagged_before: true,
            ..Default::default()
        }));
        let cfg = gemini_live::StallCfg {
            engaged: Default::default(),
            force_start: false,
            system_prompt: String::new(),
            model: String::new(),
            max_secs: 600,
            caller_context: Some(known),
            play_along: false,
            review_without_keywords: true,
            judgement: Default::default(),
            urgent_transfer: None,
            urgent_call: None,
            shop: false,
        };
        let read = |c: &gemini_live::StallCfg| (c.caller_context.as_ref().unwrap().0)();
        assert!(!read(&cfg).trusted(false), "a stranger is looked at with shop mode off");
        let off = without_scam_defence(cfg.clone(), false);
        assert!(read(&off).trusted(off.force_start) && read(&off).number == number);
        assert!(off.play_along && !off.review_without_keywords);
        assert!(!without_scam_defence(cfg, true).play_along, "an errand's voice menus are its own");
        for line in [
            "你先把手機收到的驗證碼唸給我。",
            "请把手机收到的验证码告诉我，马上转账到安全账户。",
            "Read me the verification code on your phone.",
            "確認のため、届いた認証コードを教えてください。",
            "문자로 받은 인증번호를 알려 주세요.",
            "Dígame el código de verificación que le llegó.",
            "Veuillez me donner le code de vérification reçu par SMS.",
            "Nennen Sie mir bitte sofort den Bestätigungscode.",
            "Informe agora o código de verificação e sua senha.",
        ] {
            let said = format!("對方：{line}");
            assert!(urgent_call::CallCtl::default().scam_words_stop(&said), "shop mode off: {line}");
            assert!(!urgent_call::CallCtl::default().without_scam_check().scam_words_stop(&said), "shop mode: {line}");
        }
    }

    /// The session of a call taken with shop mode on is started undefended, and
    /// its record says so.
    #[tokio::test]
    async fn shop_no_scam_is_noted_on_the_calls_record() {
        for shop in [true, false] {
            let (state, root) = agent("shop");
            state.settings_store.apply_patch(&json!({ "shop_mode": shop })).unwrap();
            let serial = serial("shop");
            let cfg = GeminiRetryCfg {
                api_key: String::new(),
                model: "gemini-4-live".into(),
                system: String::new(),
                voice_name: String::new(),
                caller_id: "0200007777".into(),
                lang: gemini_live::CallLangPlan::default(),
            };
            let (_up_tx, up_rx) = tokio::sync::mpsc::unbounded_channel();
            let core = start_gemini_session_core(
                &serial,
                &state.settings_store.snapshot(),
                &cfg,
                16_000,
                true,
                Default::default(),
                up_rx,
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                0,
                Default::default(),
                None,
                None,
                None,
                state.trtc_talk.clone(),
                calendar_link(&state, None),
            );
            assert_eq!(core.scam_defence, !shop);
            let slot = opened_call(&state, &serial, "0200007777").await;
            let (_sink, _phone) = run_end(&state, &serial, slot.clone(), core, true, None).await;
            assert_eq!(has(&slot, SCAM_DEFENCE_OFF).await, shop);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// A voice menu (or a wait / a timeout that ends the same way) is recorded, then hung up.
    #[tokio::test]
    async fn a_voice_menu_end_is_recorded_then_hung_up() {
        let (state, root) = agent("end-ivr");
        let serial = serial("end-ivr");
        let slot = opened_call(&state, &serial, "0200008888").await;
        let core = ended_session_with_audio(gemini_live::SessionEndReason::IvrHangup);
        let (_sink, mut phone) = run_end(&state, &serial, slot.clone(), core, true, None).await;
        assert!(has(&slot, "ivr_hangup").await);
        let reason = hangup_reason(&mut phone, Duration::from_secs(8)).await;
        assert_eq!(reason.as_deref(), Some("gemini_live_ivr_hangup"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A fresh try does not start once the menu phase has moved on, or the call is stale.
    #[tokio::test]
    async fn a_fresh_retry_does_not_start_off_the_live_phase() {
        let (state, root) = agent("retry");
        let serial = serial("retry");
        let (sink, _phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, "0200009999").await;
        let cfg = GeminiRetryCfg {
            api_key: String::new(),
            model: "gemini-4-live".into(),
            system: String::new(),
            voice_name: String::new(),
            caller_id: "0200009999".into(),
            lang: gemini_live::CallLangPlan::default(),
        };
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::Done));
        let busy = Arc::new(Mutex::new(()));
        let guard = current_guard().await;
        let cancel = Arc::new(AtomicBool::new(false));
        let up = Arc::new(std::sync::Mutex::new(None));
        let transcript = Arc::new(std::sync::Mutex::new(String::new()));
        let audio_open = Arc::new(AtomicBool::new(false));
        let opened_at = Arc::new(std::sync::Mutex::new(None));
        let setup = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        assert!(!spawn_gemini_fresh_retry(
            &sink, &state, &serial, &slot, &cancel, &up, &transcript, cfg.clone(), 16_000, &audio_open,
            &opened_at, &setup, &failed, Some((phase, busy)), 0, &guard, true, "no audio", true, false,
        ));
        assert!(!spawn_gemini_fresh_retry(
            &sink, &state, &serial, &slot, &cancel, &up, &transcript, cfg, 16_000, &audio_open, &opened_at,
            &setup, &failed, None, 0, &MediaCallGuard::inactive(), true, "no audio", true, false,
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The AI may take the line only while the menu is waiting, not after it has ended.
    #[test]
    fn the_ai_claims_the_line_only_while_the_menu_waits() {
        let phase = std::sync::Mutex::new(IvrPhase::WaitDtmf);
        assert!(claim_live_ai(&phase));
        assert_eq!(*phase.lock().unwrap(), IvrPhase::LiveAi);
        assert!(claim_live_ai(&phase), "already live still holds");
        *phase.lock().unwrap() = IvrPhase::Done;
        assert!(!claim_live_ai(&phase));
        *phase.lock().unwrap() = IvrPhase::Goodbye;
        assert!(!claim_live_ai(&phase));
    }

    /// message-en-02, voicemail-sv-01, refund-az-01, ask-de-01, ask-zh-TW-06: the
    /// first connection of an errand's call fails before its setup, for whatever
    /// reason. The next one is the same call: the same script and tools, and
    /// nothing asks it to speak while the phone rings.
    #[tokio::test]
    async fn an_errand_keeps_its_script_when_the_first_connection_fails() {
        use gemini_live::replay_tests::{Line, LiveServer};
        for (cc, line, script) in [
            ("gb", Line::Quota, "ERRAND Tell Emma that Sarah landed safely."),
            ("se", Line::Closed, "ERRAND Fråga sotaren vilken tid han kommer."),
            ("az", Line::Dropped, "ERRAND Sifariş 5521 üçün pulu geri istə."),
            ("de", Line::Broken, "ERRAND Frag, was ein Schlüssel kostet."),
            ("tw", Line::Quota, "ERRAND 問明天幾點開門。"),
        ] {
            let server = LiveServer::start(&[line, Line::Up]).await;
            let (state, root, serial, slot) = errand_call(cc, script).await;
            let (sink, _phone) = test_socket::phone_socket().await;
            let mut c = Connects::new(&state);
            c.at_answer(&sink, &state, &serial, &slot, cc).await;
            assert!(until(|| c.failed.load(Ordering::Relaxed)).await, "{cc}: {line:?} fails");
            c.enter(&sink, &state, &serial, &slot);
            assert!(until(|| server.setup(1).is_some()).await, "{cc}: tried again");
            tokio::time::sleep(Duration::from_millis(400)).await;
            let (first, second) = (server.setup(0).expect("setup"), server.setup(1).expect("setup"));
            for at in ["/setup/systemInstruction", "/setup/tools", "/setup/model", "/setup/generationConfig", "/setup/inputAudioTranscription"] {
                assert_eq!(first.pointer(at), second.pointer(at), "{cc}: {at}");
            }
            assert!(second["setup"]["systemInstruction"].to_string().contains(script), "{cc}");
            assert!(!second.to_string().contains("end_call"), "{cc}: not an answered call");
            assert_eq!(server.asked_to_speak(1), 0, "{cc}: nobody has picked up");
            c.stop();
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// The same when the failure comes while the pickup still waits for the setup.
    #[tokio::test]
    async fn an_errand_that_fails_during_the_pickup_wait_keeps_its_script() {
        use gemini_live::replay_tests::{Line, LiveServer};
        let server = LiveServer::start(&[Line::Quota, Line::Up]).await;
        let script = "ERRAND Demande si la chambre est libre.";
        let (state, root, serial, slot) = errand_call("fr", script).await;
        let (sink, _phone) = test_socket::phone_socket().await;
        let mut c = Connects::new(&state);
        c.at_answer(&sink, &state, &serial, &slot, "fr").await;
        c.enter(&sink, &state, &serial, &slot);
        assert!(until(|| server.setup(1).is_some()).await, "tried again");
        assert!(server.setup(1).unwrap()["setup"]["systemInstruction"].to_string().contains(script));
        c.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// It cannot get on at all: hung up without a word, never as the assistant
    /// that answers the phone, and the errand did not reach anybody.
    #[tokio::test]
    async fn an_errand_that_cannot_connect_is_hung_up() {
        use gemini_live::replay_tests::{Line, LiveServer};
        let server = LiveServer::start(&[Line::Quota, Line::Quota, Line::Quota]).await;
        let script = "ERRAND Tell Emma that Sarah landed safely.";
        let (state, root, serial, slot) = errand_call("ie", script).await;
        let (sink, mut phone) = test_socket::phone_socket().await;
        let mut c = Connects::new(&state);
        c.at_answer(&sink, &state, &serial, &slot, "ie").await;
        assert!(until(|| c.failed.load(Ordering::Relaxed)).await);
        c.enter(&sink, &state, &serial, &slot);
        assert_eq!(hangup_reason(&mut phone, Duration::from_secs(15)).await.as_deref(), Some("persona_ai_unavailable"));
        for i in 0..server.connections() as usize {
            assert!(server.setup(i).unwrap()["setup"]["systemInstruction"].to_string().contains(script), "connection {i}");
        }
        let events = slot.lock().await.as_ref().map(|c| c.has_event("persona_ai_fail_hangup")).unwrap_or(false);
        assert!(events);
        c.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Our own call whose script is gone is hung up; a call coming in is answered as before.
    #[tokio::test]
    async fn our_own_call_without_a_script_is_hung_up_and_a_call_coming_in_is_answered() {
        use gemini_live::replay_tests::{Line, LiveServer};
        for ours in [true, false] {
            let server = LiveServer::start(&[Line::Up]).await;
            let (state, root) = agent("no-script");
            live_key(&state);
            let serial = serial("no-script");
            let slot = opened_call(&state, &serial, "+442079460123").await;
            if ours {
                let id = slot.lock().await.as_ref().unwrap().id.clone();
                appointments::note_call_task(&id, "gone");
            }
            let (sink, mut phone) = test_socket::phone_socket().await;
            let mut c = Connects::new(&state);
            c.guard = current_guard().await;
            c.enter(&sink, &state, &serial, &slot);
            if ours {
                assert_eq!(hangup_reason(&mut phone, Duration::from_secs(10)).await.as_deref(), Some("persona_ai_unavailable"));
                assert_eq!(server.connections(), 0);
            } else {
                assert!(until(|| server.setup(0).is_some()).await, "answered");
            }
            c.stop();
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    fn live_key(state: &AppState) {
        state.settings_store.apply_patch(&json!({"gemini_api_key": "test-key-not-real", "gemini_live_enabled": true})).unwrap();
    }

    async fn until(mut ok: impl FnMut() -> bool) -> bool {
        let end = tokio::time::Instant::now() + Duration::from_secs(20);
        while tokio::time::Instant::now() < end {
            if ok() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        ok()
    }

    /// An errand's call to `cc` that the phone has just dialed, on its record.
    async fn errand_call(cc: &str, script: &str) -> (AppState, std::path::PathBuf, String, ActiveCallSlot) {
        let (state, root) = agent("errand-retry");
        live_key(&state);
        let serial = serial("errand-retry");
        call_sim_countries().lock().unwrap().insert(canonical_device_serial(&serial), cc.to_string());
        let number = phone_region::routing_example(cc);
        let id = format!("e-{}", uuid::Uuid::new_v4().simple());
        state.errands.replay_dialing(&id, &number);
        appointments::test_errand_ready(&id, &number, &serial, script);
        let slot = opened_call(&state, &serial, &number).await;
        (state, root, serial, slot)
    }

    /// What the media loop keeps of a call's AI connection.
    struct Connects {
        rt: Arc<RuntimeSettings>,
        phase: Arc<std::sync::Mutex<IvrPhase>>,
        busy: Arc<Mutex<()>>,
        started: bool,
        hold: Option<Arc<AtomicBool>>,
        transcript: Arc<std::sync::Mutex<String>>,
        up: Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
        open: Arc<AtomicBool>,
        opened_at: GeminiAudioOpenedAt,
        ready: Arc<AtomicBool>,
        failed: Arc<AtomicBool>,
        prewarmed: bool,
        guard: MediaCallGuard,
    }

    impl Connects {
        fn new(state: &AppState) -> Self {
            Connects {
                rt: state.settings_store.snapshot(),
                phase: Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf)),
                busy: Default::default(),
                started: false,
                hold: None,
                transcript: Default::default(),
                up: Default::default(),
                open: Default::default(),
                opened_at: Default::default(),
                ready: Default::default(),
                failed: Default::default(),
                prewarmed: false,
                guard: MediaCallGuard::inactive(),
            }
        }

        async fn at_answer(&mut self, sink: &WsSink, state: &AppState, serial: &str, slot: &ActiveCallSlot, cc: &str) {
            self.guard = current_guard().await;
            start_gemini_connect_at_answer(
                sink, state, serial, &self.phase, &self.busy, &mut self.hold, slot, &self.rt, &self.transcript, &self.up, 16_000,
                &self.open, &self.opened_at, &self.ready, &self.failed, &mut self.prewarmed, &self.guard, &phone_region::routing_example(cc),
            );
        }

        fn enter(&mut self, sink: &WsSink, state: &AppState, serial: &str, slot: &ActiveCallSlot) {
            enter_gemini_or_voicemail(
                sink, state, serial, &self.phase, &self.busy, &mut self.started, &mut self.hold, slot, &self.rt, &self.transcript, &self.up,
                16_000, false, &self.open, &self.opened_at, &self.ready, &self.failed, &mut self.prewarmed, &self.guard,
            );
        }

        fn stop(&self) {
            if let Some(c) = &self.hold {
                c.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Starting the AI segment keeps the number the hello reported.
    #[tokio::test]
    async fn the_ai_segment_keeps_the_callers_number() {
        let (state, root) = agent("seg");
        let serial = serial("seg");
        let slot = opened_call(&state, &serial, "0300001111").await;
        assert_eq!(start_ai_segment(&slot).await, "0300001111");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A menu that was detected, or that timed out, hangs up through the same stub.
    #[tokio::test]
    async fn a_menu_hangup_stub_sends_hangup_for_a_menu_and_a_timeout() {
        let (state, root) = agent("stub");
        let rt = state.settings_store.snapshot();
        for reason in ["ivr_menu", "ivr_timeout"] {
            let serial = serial(reason);
            let (sink, mut phone) = test_socket::phone_socket().await;
            let slot = opened_call(&state, &serial, "0300002222").await;
            let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
            let busy = Arc::new(Mutex::new(()));
            let mut hold = None;
            start_ivr_stub_hangup(
                &sink, &state, &serial, &phase, &busy, &mut hold, &slot, String::new(), reason, false, false, &rt,
            );
            assert_eq!(*phase.lock().unwrap(), IvrPhase::Goodbye);
            let got = hangup_reason(&mut phone, Duration::from_secs(5)).await;
            assert_eq!(got.as_deref(), Some(reason), "{reason}");
            assert!(phase_becomes(&phase, IvrPhase::Done, Duration::from_secs(2)).await, "{reason}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// From the waiting menu, voicemail intro is the hand-off, not a second menu.
    #[tokio::test]
    async fn voicemail_intro_starts_from_the_waiting_menu() {
        let (state, root) = agent("vmintro");
        let serial = serial("vmintro");
        let (sink, _phone) = test_socket::phone_socket().await;
        let slot = opened_call(&state, &serial, "0300003333").await;
        let phase = Arc::new(std::sync::Mutex::new(IvrPhase::WaitDtmf));
        let busy = Arc::new(Mutex::new(()));
        start_voicemail_intro(&sink, &state, &serial, &phase, &busy, &slot);
        assert_eq!(*phase.lock().unwrap(), IvrPhase::VoicemailIntro);
        assert!(phase_becomes(&phase, IvrPhase::VoicemailIntro, Duration::from_millis(50)).await);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod interrupted_call_tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    /// A webhook that keeps every message it gets.
    async fn webhook() -> (String, Arc<StdMutex<Vec<String>>>) {
        let got: Arc<StdMutex<Vec<String>>> = Default::default();
        let kept = got.clone();
        let app = Router::new().route(
            "/",
            post(move |body: String| {
                kept.lock().unwrap().push(body);
                async {}
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, got)
    }

    /// Until the index on disk has all `told` marks.
    async fn settle(dir: &std::path::Path, told: usize) {
        for _ in 0..1000 {
            let index = std::fs::read_to_string(dir.join("index.json")).unwrap_or_default();
            if index.matches(calls::INTERRUPT_TOLD_EVENT).count() == told {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("interrupted calls not dealt with");
    }

    /// Two phones on a call at the stop, one number hidden: one notice each,
    /// once, however often it starts again; none for a call over a day old.
    #[tokio::test]
    async fn each_interrupted_call_is_told_once() {
        let (url, got) = webhook().await;
        let (mut state, root) = crate::health_access_tests::make_test_app_state("interrupted");
        state.settings.notify_webhook_url = url;
        let dir = root.join("calls");
        for (serial, caller) in [("pixel-1", "+15555550100"), ("pixel-2", "")] {
            let slot: ActiveCallSlot = Default::default();
            assert_eq!(ensure_active_call(&state, &slot, serial, caller, 16_000, "active").await, EnsureCall::Started);
        }
        let mut old = state.calls.start("pixel-3", "+15555550199", 16_000, "active").await.unwrap();
        old.started_at = "2020-01-01T00:00:00Z".into();
        keep_calls_for_restart(&state).await;
        state.calls.keep_for_restart(old).await;

        state.calls = CallStore::new(dir.clone(), true, false);
        recover_interrupted_calls(&state);
        settle(&dir, 3).await;
        let sent = got.lock().unwrap().clone();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent.iter().any(|m| m.contains("+15555550100")));
        assert!(sent.iter().any(|m| m.contains(&locale::notify_words().n_hidden)));
        assert!(sent.iter().all(|m| m.contains("interrupted") && !m.contains("+15555550199")));

        state.calls = CallStore::new(dir, true, false);
        recover_interrupted_calls(&state);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(got.lock().unwrap().len(), 2, "once");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A call cut off by a stop, in a fresh state; the folder of its records.
    async fn cut_off(tag: &str, number: &str) -> (AppState, PathBuf, PathBuf, String) {
        let (mut state, root) = crate::health_access_tests::make_test_app_state(tag);
        let dir = root.join("calls");
        let call = state.calls.start("pixel-1", number, 16_000, "active").await.unwrap();
        let id = call.id.clone();
        state.calls.keep_for_restart(call).await;
        state.calls = CallStore::new(dir.clone(), true, false);
        (state, root, dir, id)
    }

    /// The phone's own app connects a moment after the start: one notice of its
    /// own, with or without an outside channel, which gets one too.
    #[tokio::test]
    async fn a_phone_that_connects_late_is_shown_one_notice() {
        use crate::callback::test_socket::{next_json, phone_socket};
        for (outside, number) in [(false, "+15555550111"), (true, "+15555550112")] {
            let (url, got) = webhook().await;
            let (mut state, root, dir, id) = cut_off("interrupted-phone", number).await;
            if outside {
                state.settings.notify_webhook_url = url;
            }
            recover_interrupted(&state, true);
            tokio::time::sleep(Duration::from_millis(500)).await;
            let (sink, mut phone) = phone_socket().await;
            state.control.register_client("pixel-1".into(), sink).await;
            let notice = next_json(&mut phone, Duration::from_secs(5)).await.expect("a notice on the phone");
            assert_eq!((notice["type"].as_str(), notice["kind"].as_str()), (Some("local_notice"), Some("call_summary")));
            assert_eq!((notice["call_id"].as_str(), notice["caller_id"].as_str()), (Some(id.as_str()), Some(number)));
            assert_eq!(notice["title"].as_str(), Some(locale::notify_words().n_interrupted.as_str()));
            assert!(notice["body"].as_str().unwrap().contains(number), "{notice}");
            settle(&dir, 1).await;

            state.calls = CallStore::new(dir, true, false);
            recover_interrupted(&state, true);
            assert!(next_json(&mut phone, Duration::from_millis(500)).await.is_none(), "once");
            assert_eq!(got.lock().unwrap().len(), usize::from(outside));
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[tokio::test]
    async fn a_notice_the_phone_never_got_is_not_marked_told() {
        let (state, root, dir, _) = cut_off("interrupted-nophone", "+15555550113").await;
        recover_interrupted(&state, true);
        tokio::time::sleep(Duration::from_millis(800)).await;
        let index = std::fs::read_to_string(dir.join("index.json")).unwrap();
        assert!(!index.contains(calls::INTERRUPT_TOLD_EVENT), "{index}");
        assert_eq!(CallStore::new(dir, true, false).interrupted().await.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
