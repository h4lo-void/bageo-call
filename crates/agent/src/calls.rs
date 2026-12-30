// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Call history + agent-side audio capture for the LAN web UI.
//!
//! Honesty: BCR files stay on the phone. This store records metadata and:
//! - **`_remote.wav`**: continuous wall-clock remote/caller uplink for the
//!   **entire** call (menu, hold, VM, goodbye) — primary whole-call caller track.
//!   Always via `write_uplink` (cellular WS), never mixed with system playout.
//!   Unity-gain (no per-frame AGC) so the web player is not a pumped noise floor.
//! - **`<id>.wav` listen mix**: TTS plus remote **ducked** while system audio
//!   is energetic (inject echo on VOICE_DOWNLINK is distorted, so correlation
//!   sidetone misses it; energy ducking is what `/calls/` actually hears).
//! - **`_tts.wav`**: system-only (`write_tts`) — local Piper/menu/hold + TRTC
//!   downlink→phone playout (`spawn_trtc_downlink_pull_loop` in `main`). Same lane;
//!   not a separate file. Gated by `CALLS_RECORD_TTS`.
//! - **`_vm.wav`**: DTMF-2 message slice only.
//!
//! Calls recorded since streamed recording are FLAC (`<id>.flac`, `_tts.flac`,
//! `_remote.flac`, `_ai.flac`, the same tracks, lossless); older records keep
//! their WAV files. While a call goes on its tracks are spooled to a folder of
//! their own under `.recording/` in the calls folder ([`Track`]), and the seal
//! at the end reads them back a piece at a time ([`ActiveCall::seal_stream`]):
//! memory does not grow with the length of the call.
//!
//! Live telephony inject is a different path (`write_tts` PCM → phone). Do not
//! put recording AGC / WebAudio makeup gain on that lane.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tracing::{info, warn};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallRecord {
    pub id: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub serial: String,
    pub caller_id: String,
    pub duration_ms: u64,
    pub status: String,
    /// Relative path under calls root, e.g. `2026-08-01/<id>.wav`
    /// Continuous mixed (remote + TTS) covering the full call timeline.
    pub audio_path: Option<String>,
    /// System-only stream (`<id>_tts.wav`): local TTS/hold + TRTC playout.
    pub tts_audio_path: Option<String>,
    /// Continuous remote/caller uplink only (`<id>_remote.wav`) — whole call.
    #[serde(default)]
    pub remote_audio_path: Option<String>,
    /// DTMF-1 AI segment only (caller uplink while LiveAi/TrtcAi) — input for the summary.
    #[serde(default)]
    pub ai_audio_path: Option<String>,
    pub uplink_bytes: u64,
    pub tts_bytes: u64,
    pub sample_rate: u32,
    pub events: Vec<String>,
    /// Message-only voicemail WAV (DTMF 2 flow), relative path under calls root.
    #[serde(default)]
    pub voicemail_path: Option<String>,
    #[serde(default)]
    pub vm_duration_ms: u64,
    /// Caller-requested reply channel: `phone` | `none`. None = never asked (legacy / early hangup).
    #[serde(default)]
    pub reply_method: Option<String>,
    #[serde(default)]
    pub reply_contact: Option<String>,
    /// True when the contact was confirmed with the caller (e.g. pressed 1 for caller-id callback).
    #[serde(default)]
    pub contact_verified: bool,
    /// Short post-call summary (the notification lines: who called, what about,
    /// what the AI said, what to do). The
    /// full dialogue lives in [`CallNotes`] (`{date}/{id}_notes.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The call's echo check: `Some(true)` = the phone's capture never carried our
    /// own audio (Pixel 9), so the caller track is kept whole (no echo removal)
    /// and the listen mix is not ducked under the AI. None = older recordings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_free: Option<bool>,
    /// The appointment the caller agreed to on this call, as the call left it
    /// (later decisions are in [`CallNotes::appointment`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appointment: Option<crate::appointments::Appointment>,
    /// Country of the SIM the call came in on (ISO 3166 alpha-2, lowercase), when
    /// the phone app said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_country: Option<String>,
    /// That SIM's Android subscription id, when the phone app said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_sub_id: Option<i64>,
    /// The model of the phone that took the call, as the phone reported it in its
    /// hello (`Pixel 7a`). None: not reported, or a record from before it was kept
    /// (the console then names the phone from its list of phones, else by `serial`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_model: Option<String>,
    /// How the call was judged as sales / scam, when it was (kind of call,
    /// confidence, let go again) — whether or not the AI kept them talking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scam: Option<ScamJudgement>,
    /// What the owner said about it on the console (`scam` / `sales` / `safe`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scam_feedback: Option<String>,
    /// Who ended the call: `remote` (the other side), `bageo` or `unknown`
    /// ([`crate::ended_by`]). None: a record from before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_by: Option<String>,
    /// Why Bageo ended it, when it did and said ([`crate::ended_by::why`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_why: Option<String>,
    /// The line dropped, the same caller was back at once, and the call went on with what
    /// it had come to ([`ActiveCall::line_back`]): that stands whoever answered after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub went_on: bool,
}

/// How a call was judged as sales / scam during the call.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScamJudgement {
    /// `scam` or `sales`.
    pub kind: String,
    /// The scam database's kind of call ([`crate::scam_db`]); empty when none was named.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub typology: String,
    /// The second look's `high` / `medium` / `low`; empty when it did not answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub confidence: String,
    /// What decided: `review` (the second look), `hard_words` (it did not answer
    /// and the caller said words only scammers say), `keywords` (it kept failing).
    #[serde(default)]
    pub source: String,
    /// A later look found an ordinary call and the AI went back to normal.
    #[serde(default)]
    pub released: bool,
    /// Let go, but not to be trusted: they had asked for a code, money or remote
    /// control, or no look let them go (the call was taken for a recording).
    /// Nothing they agreed to stands, and nothing is suggested to the owner from
    /// the call. A record from before it was kept: false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_cleared: bool,
}

impl ScamJudgement {
    /// The call still counts as sales / scam (not let go again).
    pub fn stands(&self) -> bool {
        !self.released
    }

    /// Let go again, though what they asked for stays ([`Self::not_cleared`]).
    pub fn let_go_not_cleared(&self) -> bool {
        self.released && self.not_cleared
    }
}

/// An owner's mark for a call: `scam`, `sales` or `safe` (also `not_scam` / `normal`).
pub fn parse_scam_verdict(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_lowercase().as_str() {
        "scam" => Some("scam"),
        "sales" => Some("sales"),
        "safe" | "not_scam" | "normal" => Some("safe"),
        _ => None,
    }
}

/// Detailed post-call record for the web UI (the notification only gets `summary`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CallNotes {
    pub summary: String,
    /// Gemini's labelled dialogue (`對方：` / `接聽：` lines), whole call.
    #[serde(default)]
    pub dialogue: String,
    /// `dialogue` with an errand's private values masked, same lines. Empty when
    /// it would equal `dialogue`, or a record from before this was kept. A
    /// chat or MCP lookup and a follow-up's script use this, so the values stay
    /// out after the errand has cleared them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_dialogue: String,
    /// `model_dialogue` was worked out when the call ended: left empty, it is
    /// `dialogue` as said. False for a call that was no errand, one whose
    /// values were already gone then (nothing of it goes to a model), and a
    /// record from before this was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub model_checked: bool,
    /// The owner's-language translation of each `dialogue` line said in another
    /// language (same index as the line; `None` = said in the owner's language,
    /// too short, or not translated). Empty: nothing translated, or a record from
    /// before translations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogue_translations: Vec<Option<String>>,
    /// Where the AI's voice was cut off: the words it did not get to say, one for
    /// each `dialogue` line ending in [`crate::heard::CUT_MARK`], in order. Only
    /// the console shows them (greyed); nothing else reads them as said. Empty:
    /// nothing cut off, or a record from before they were kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogue_unheard: Vec<String>,
    /// Where each `dialogue` line starts in the recording (ms from its start;
    /// the whole call, the caller and the AI tracks share that timeline), same
    /// index as the line; `None`: not known for that line ([`crate::said_at`]).
    /// Empty: no line's start is known, or a record from before they were kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogue_starts_ms: Vec<Option<u64>>,
    /// What the owner told the AI from the phone during the call ("Tell the
    /// AI", [`crate::live_feed`]), in order: the owner's own words, kept apart
    /// from `dialogue` (the caller never heard them as said). Empty: none, or
    /// a record from before they were kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owner_notes: Vec<crate::live_feed::OwnerNote>,
    /// Whisper of the caller track (backup; empty for sales / scam stalling calls).
    #[serde(default)]
    pub recording_text: String,
    /// How the call ended (same hint the summary model gets).
    #[serde(default)]
    pub end_hint: String,
    /// `model` (the summary service wrote it) | `fallback` | `quota` (its
    /// quota ran out: written again at `summary_retry_at`) | `no_key` |
    /// `ai_fail` | `none`.
    #[serde(default)]
    pub source: String,
    /// With `quota`: when the summary is tried again (RFC 3339, UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_retry_at: Option<String>,
    #[serde(default)]
    pub updated_at: String,
    /// A date the call fixed, as a calendar suggestion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<crate::calendar::Event>,
    /// The appointment the AI took on this call and where it stands
    /// (`pending` / `booked` / `confirmed` / `declined`, text message).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appointment: Option<crate::appointments::Appointment>,
}

/// `YYYY-MM-DD` directory holding a record's files.
fn record_date_dir(rec: &CallRecord) -> Option<String> {
    [
        rec.audio_path.as_deref(),
        rec.remote_audio_path.as_deref(),
        rec.tts_audio_path.as_deref(),
        rec.ai_audio_path.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|p| p.split_once('/').map(|(d, _)| d.to_string()))
    .or_else(|| {
        DateTime::parse_from_rfc3339(&rec.started_at)
            .ok()
            .map(|d| d.with_timezone(&Utc).format("%Y-%m-%d").to_string())
    })
    .filter(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
}

/// Query params for filtered / paginated call history (used by `/calls/api/list`).
///
/// Results are always sorted **newest-first** by `started_at` (RFC3339 string
/// compare), then `id` descending for a stable tie-break.
#[derive(Debug, Clone, Default)]
pub struct CallListFilter {
    /// Exact status match (e.g. `blocked_spam`, `ended`, `ringing`).
    pub status: Option<String>,
    /// Case-insensitive substring of device serial.
    pub serial: Option<String>,
    /// Case-insensitive substring of `caller_id`.
    pub caller: Option<String>,
    /// Free-text search across caller_id, serial, id, events, and optional transcript.
    pub q: Option<String>,
    /// When set, require / exclude voicemail presence.
    pub has_voicemail: Option<bool>,
    /// When set, require / exclude a non-empty task transcript (via transcript index).
    pub has_transcript: Option<bool>,
    /// Max rows to return. `None` = no limit (backward compatible full list).
    pub limit: Option<usize>,
    /// Skip this many matching rows (default 0).
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CallListPage {
    pub calls: Vec<CallRecord>,
    /// Total matches before limit/offset.
    pub total: usize,
    pub limit: Option<usize>,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CallStats {
    pub total: usize,
    /// Calls whose `started_at` falls on today's local calendar day.
    pub today: usize,
    pub voicemails: usize,
    pub blocked: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CallIndex {
    calls: Vec<CallRecord>,
}

pub struct ActiveCall {
    pub id: String,
    pub started_at: String,
    started_instant: Instant,
    serial: String,
    caller_id: String,
    status: String,
    sample_rate: u32,
    date_dir: String,
    /// System-only track (wall-clock): TTS/hold/TRTC playout. Kept with `record_tts`
    /// off too, as the echo reference; only then it is not saved.
    tts_mix: Track,
    /// Remote/caller uplink only (wall-clock), always written for the whole call.
    remote_mix: Track,
    /// Caller bytes received while press-1 AI was active (only whether any came is used).
    ai_seg_bytes: u64,
    /// The press-1 AI segment is on.
    ai_segment_active: bool,
    /// AI segment byte span in `remote_mix` (wall-clock), for the cleaned `_ai` track.
    ai_seg_start: Option<usize>,
    ai_seg_end: Option<usize>,
    uplink_bytes: u64,
    tts_bytes: u64,
    /// Recording stops here (bytes of wall clock): [`RECORDING_MAX_SECS`] so a stuck
    /// session cannot fill the disk, or where a full disk or a failed write stopped it.
    mix_bytes_cap: u64,
    /// The call's spool folder; None keeps the tracks in memory.
    spool: Option<Spool>,
    events: Vec<String>,
    record_tts: bool,
    /// True while agent streams system audio (TTS/hold/TRTC) into the phone.
    /// While set, sidetone-correlated uplink is excluded from `mix` (not from
    /// `remote_mix`) so hold/menu is not doubled in the full recording.
    tts_outbound_active: bool,
    /// Recent outbound system PCM (~200 ms) for sidetone correlation.
    last_tts_tail: Vec<u8>,
    /// Live echo-gate probe: uplink/reference energy ratio for every frame judged
    /// while system audio was in the window (logged at finalize to tune the gate).
    echo_probe: Vec<f32>,
    /// Echo check over our first AI audio: `Some(false)` = the capture carries our
    /// own voice back (Pixel 7/7a), `Some(true)` = it does not (Pixel 9).
    echo_free: Option<bool>,
    echo_check_frames: u32,
    echo_check_max_ratio: f32,
    /// Caller may talk over the AI: echo-free line and the setting on. Shared with
    /// the Gemini session (stops our playback when the caller cuts in).
    barge_in: Arc<AtomicBool>,
    barge_in_allowed: bool,
    /// Next write offset into `remote_mix` (sequential; bursts append, not add).
    remote_write: usize,
    /// Next write offset into `tts_mix`.
    tts_write: usize,
    /// Where the last [`Self::write_tts`] put its audio in `tts_mix`.
    last_tts_at: usize,
    /// How much of the caller track is written, for where the caller's lines
    /// start ([`crate::said_at`]); shared with the phone's AI session once
    /// the caller's audio comes.
    said_clock: Arc<crate::said_at::Clock>,
    said_clock_shared: bool,
    /// The last seconds of what `tts_mix` gets, never capped: the live echo gate's
    /// and the sidetone check's reference, also past the recording's cap.
    recent_out: RecentOut,
    /// Background sound (ambience) sent on its own in the AI's pauses (echo-free
    /// phones), wall-clock.
    /// Kept apart from `tts_mix` and `recent_out` (the echo references) and added to
    /// the AI track at seal.
    bed_mix: Track,
    bed_write: usize,
    /// Legacy raw paths unused; kept for finalize cleanup compatibility.
    pcm_path: PathBuf,
    tts_pcm_path: PathBuf,
    voicemail_rel: Option<String>,
    vm_duration_ms: u64,
    reply_method: Option<String>,
    reply_contact: Option<String>,
    contact_verified: bool,
    /// What the caller agreed to on this call (appointments), shared with the Live session.
    appointments: Option<Arc<crate::appointments::CallAppointments>>,
    /// The SIM the call came in on: country and Android subscription id.
    sim_country: Option<String>,
    sim_sub_id: Option<i64>,
    /// The phone's model, from its hello ([`crate::notify::device_model`]) when the call started.
    phone_model: Option<String>,
    /// How the call was judged as sales / scam (set while it goes on).
    scam: Option<ScamJudgement>,
    /// Who ended it and why ([`crate::ended_by`]), set as it ends.
    ended_by: Option<(&'static str, Option<&'static str>)>,
    /// [`CallRecord::went_on`].
    went_on: bool,
    /// Where the session on it writes what is said ([`Self::said_into`]).
    said: Option<Arc<std::sync::Mutex<String>>>,
    /// The words when the phone's connection was lost, and whether the AI was talking then
    /// ([`Self::left`]).
    left: Option<(Arc<std::sync::Mutex<String>>, bool)>,
    /// The data the call reads ([`crate::call_snap`]): taken when its record
    /// started, or the ring prewarm's when it adopts that session; kept through
    /// a reconnect and handed to the summary.
    snap: Arc<crate::call_snap::CallSnap>,
    /// The store's calls going on now that are an errand's ([`CallStore::errand_live`]).
    errand_calls: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl ActiveCall {
    /// An errand's mark is known to the store at once, while the call goes
    /// on: nothing of it goes to a translation service (plan §14.0).
    pub fn push_event(&mut self, ev: &str) {
        if ev == crate::errands::ERRAND_EVENT {
            self.errand_calls.lock().unwrap_or_else(|e| e.into_inner()).insert(self.id.clone());
        }
        self.events.push(ev.to_string());
    }

    /// The data this call reads.
    pub(crate) fn snap(&self) -> Arc<crate::call_snap::CallSnap> {
        self.snap.clone()
    }

    /// The call goes on with the data it started ringing with (a ring prewarm's).
    pub(crate) fn adopt_snap(&mut self, snap: Arc<crate::call_snap::CallSnap>) {
        self.snap = snap;
    }

    /// Who ended the call: from how its end came (`how`) and the hangup Bageo
    /// asked the phone for during it, if any.
    pub fn note_ended(&mut self, how: crate::ended_by::LineEnd) {
        let ours = crate::ended_by::take_hangup_sent(&self.serial, self.started_instant);
        self.ended_by = Some(crate::ended_by::decide(how, ours.as_deref(), &self.events));
    }

    /// Bageo turned the call away while it rang.
    pub fn note_turned_away(&mut self) {
        self.ended_by = Some((crate::ended_by::BAGEO, Some("rejected")));
    }

    pub fn has_event(&self, ev: &str) -> bool {
        self.events.iter().any(|e| e == ev)
    }

    /// How the call was judged as sales / scam so far.
    pub fn set_scam(&mut self, judged: ScamJudgement) {
        self.scam = Some(judged);
    }

    /// The SIM the call came in on (unknown parts stay as they were).
    pub fn set_sim(&mut self, country: Option<String>, sub_id: Option<i64>) {
        if country.is_some() {
            self.sim_country = country;
        }
        if sub_id.is_some() {
            self.sim_sub_id = sub_id;
        }
    }

    pub fn sim_sub_id(&self) -> Option<i64> {
        self.sim_sub_id
    }

    /// The call's appointment book (its Live session writes, the record reads at the end).
    /// After the line had dropped it goes on with what the one before it had come to.
    pub fn set_appointments(&mut self, book: Arc<crate::appointments::CallAppointments>) {
        if let Some(old) = self.appointments.take() {
            if old.goes_on() {
                book.go_on_from(&old);
            } else {
                book.began_with(&old);
            }
        }
        self.appointments = Some(book);
    }

    /// The line had dropped and the same caller is back: the call goes on.
    pub fn line_back(&mut self) {
        if let Some(book) = &self.appointments {
            book.line_dropped();
            self.went_on |= book.goes_on();
        }
    }

    /// Where the words of the session on the call go.
    pub fn said_into(&mut self, words: Arc<std::sync::Mutex<String>>) {
        self.said = Some(words);
    }

    /// The phone's connection is gone, and nobody said that the call is over: its words and
    /// whether the AI was talking then, for an end that comes without that connection. Lost
    /// again before the AI answered, it is still the talk from before that is told of.
    pub fn left(&mut self, words: Arc<std::sync::Mutex<String>>, in_talk: bool) {
        if in_talk || !self.left.as_ref().is_some_and(|(_, talked)| *talked) {
            self.left = Some((words, in_talk));
        }
    }

    /// What [`Self::left`] says, or as far as is known without it.
    pub fn at_end(&self) -> (Arc<std::sync::Mutex<String>>, bool) {
        self.left.clone().unwrap_or_else(|| (self.said.clone().unwrap_or_default(), self.has_event("ai_segment_start")))
    }

    /// Somebody who rang the phone was put through: it did not only ring, and the AI did
    /// not place it.
    pub fn was_answered(&self) -> bool {
        ["active", "hello", "hello_reattach"].iter().any(|e| self.has_event(e))
            && !crate::appointments::is_ai_callback(&self.events)
            && !crate::errands::is_errand_record(&self.events)
    }

    /// The words of the call so far, those from before its line dropped too.
    fn words(&self) -> Option<String> {
        // The phone may be on another call by now.
        let words = self.said.as_ref().map(crate::live_text::read).or_else(|| crate::live_text::words(&self.serial, &self.started_at));
        let before = self.appointments.as_ref().map(|b| b.words_before_last()).unwrap_or_default();
        if before.is_empty() { words } else { Some(before + &words.unwrap_or_default()) }
    }

    /// The call's appointment book, read again after the call (a proposal may
    /// still have been writing to the calendar when the record was sealed).
    pub fn appointment_book(&self) -> Option<Arc<crate::appointments::CallAppointments>> {
        self.appointments.clone()
    }

    pub fn set_caller_id(&mut self, caller_id: &str) {
        if !caller_id.is_empty() {
            self.caller_id = caller_id.to_string();
        }
    }

    pub fn set_status(&mut self, status: &str) {
        self.status = status.to_string();
    }

    /// Record the caller's requested reply channel (`phone` | `none`).
    pub fn set_reply(&mut self, method: &str, contact: &str, verified: bool) {
        self.reply_method = Some(method.to_string());
        let c = contact.trim();
        self.reply_contact = if c.is_empty() {
            None
        } else {
            Some(c.to_string())
        };
        self.contact_verified = verified;
    }

    pub fn has_voicemail(&self) -> bool {
        self.voicemail_rel.is_some()
    }

    /// Relative voicemail WAV path under the call store root, if saved.
    pub fn voicemail_path(&self) -> Option<&str> {
        self.voicemail_rel.as_deref()
    }

    pub fn voicemail_secs(&self) -> f64 {
        self.vm_duration_ms as f64 / 1000.0
    }

    /// Seconds since call start (resource-shaming math).
    pub fn elapsed_secs(&self) -> f64 {
        self.started_instant.elapsed().as_secs_f64()
    }

    pub fn caller(&self) -> &str {
        &self.caller_id
    }

    pub fn serial_str(&self) -> &str {
        &self.serial
    }

    pub fn reply_method(&self) -> Option<&str> {
        self.reply_method.as_deref()
    }

    pub fn reply_contact(&self) -> Option<&str> {
        self.reply_contact.as_deref()
    }

    /// Start/stop capturing DTMF-1 AI-only uplink (after wait → hangup; no menu/hold).
    pub fn set_ai_segment_active(&mut self, on: bool) {
        if on {
            // Fresh segment: only speech after wait prompt.
            self.ai_seg_bytes = 0;
            self.ai_segment_active = true;
            // Wall-clock span in `remote_mix`; at seal the `_ai` track is cut from
            // the echo-cleaned caller track.
            self.ai_seg_start = Some(self.elapsed_bytes());
            self.ai_seg_end = None;
            self.push_event("ai_segment_start");
        } else {
            self.ai_segment_active = false;
            if self.ai_seg_start.is_some() && self.ai_seg_end.is_none() {
                self.ai_seg_end = Some(self.elapsed_bytes());
            }
            if self.ai_seg_bytes > 0 {
                self.push_event("ai_segment_end");
            }
        }
    }

    pub fn contact_verified(&self) -> bool {
        self.contact_verified
    }

    /// Wall-clock bytes of s16le mono that should exist since call start.
    fn elapsed_bytes(&self) -> usize {
        stream_now(self.sample_rate, self.started_instant)
    }

    /// Place one capture stream at wall-clock without saturating-add ([`stream_start`]),
    /// up to `cap` bytes. A long gap before it (a track quiet for minutes) goes to the
    /// spool as silence instead of memory.
    fn place_stream(
        track: &mut Track,
        pcm: &[u8],
        sample_rate: u32,
        now: usize,
        cap: usize,
        cursor: &mut usize,
    ) -> io::Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        let n = pcm.len() & !1;
        if n == 0 {
            return Ok(());
        }
        let start = stream_start(n, now, sample_rate, *cursor).min(cap);
        let end = start.saturating_add(n).min(cap);
        if start >= cap || start >= end {
            return Ok(());
        }
        // Nothing before `start` changes any more: audio is never placed before the
        // cursor, and a cut never reaches before now.
        if start > track.len() + spool_step(sample_rate) {
            track.spool_to(start)?;
        }
        track.write_at(start, &pcm[..end - start]);
        *cursor = end;
        Ok(())
    }

    /// Spool what can no longer change on each track: before both its write cursor
    /// and the clock (`now`). Checks the disk now and then; a full disk or a failed
    /// write stops the recording there (the call goes on).
    fn spool(&mut self, now: usize) {
        let Some(spool) = self.spool.as_mut() else {
            return;
        };
        if spool.off {
            return;
        }
        let cap = self.mix_bytes_cap as usize;
        let step = spool_step(self.sample_rate);
        let mut failed = None;
        for (track, cursor) in [
            (&mut self.remote_mix, self.remote_write),
            (&mut self.tts_mix, self.tts_write),
            (&mut self.bed_mix, self.bed_write),
        ] {
            let done = cursor.min(now).min(cap) & !1;
            if done >= track.flushed + step {
                match track.spool_to(done) {
                    Ok(n) => spool.bytes += n as u64,
                    Err(e) => {
                        failed = Some((track.flushed, e));
                        break;
                    }
                }
            }
        }
        if let Some((at, e)) = failed {
            self.stop_recording(at, &format!("spool write failed: {e}"));
            return;
        }
        if spool.checked.is_some_and(|t| t.elapsed() < DISK_CHECK_EVERY) {
            return;
        }
        spool.checked = Some(Instant::now());
        let need = RECORDING_MIN_FREE.saturating_add(spool.bytes);
        if let Some(free) = crate::backup::free_space(&spool.root) {
            if free < need {
                self.stop_recording(now, &format!("disk low free={free} need={need}"));
            }
        }
    }

    /// Stop recording at `at` (bytes of wall clock): the call goes on, its record
    /// keeps what came before.
    fn stop_recording(&mut self, at: usize, why: &str) {
        let at = at & !1;
        if let Some(s) = self.spool.as_mut() {
            s.off = true;
        }
        for t in [&mut self.remote_mix, &mut self.tts_mix, &mut self.bed_mix] {
            t.buf.truncate(at.saturating_sub(t.flushed));
        }
        if (at as u64) < self.mix_bytes_cap {
            self.mix_bytes_cap = at as u64;
        }
        warn!(
            "call recording stopped id={} at_s={:.1} ({why}); the call goes on",
            self.id,
            at as f64 / 2.0 / f64::from(self.sample_rate.max(1))
        );
    }

    /// Spool failures stop the recording where the track's file still holds it whole.
    fn placed(&mut self, r: io::Result<()>, which: fn(&Self) -> &Track) {
        if let Err(e) = r {
            let at = which(self).flushed;
            self.stop_recording(at, &format!("spool write failed: {e}"));
        }
    }

    /// Mark agent→phone system audio (TTS/hold/TRTC) so sidetone can be filtered.
    pub fn set_tts_outbound_active(&mut self, active: bool) {
        self.tts_outbound_active = active;
        if !active {
            self.last_tts_tail.clear();
        }
    }

    pub fn tts_outbound_active(&self) -> bool {
        self.tts_outbound_active
    }

    /// True when uplink looks like inject echo of our recent TTS/hold (sidetone).
    /// Public so IVR can skip false DTMF / TRTC STT while system playout is active.
    pub fn uplink_is_sidetone(&self, uplink: &[u8]) -> bool {
        if !self.tts_outbound_active || uplink.len() < 4 {
            return false;
        }
        let n = uplink.len() & !1;
        // Prefer correlating against the recent outbound tail (capture lag ~tens of ms).
        if self.last_tts_tail.len() >= 4 {
            let tn = n.min(self.last_tts_tail.len()) & !1;
            if tn >= 4 {
                let t0 = self.last_tts_tail.len() - tn;
                let corr = pcm_norm_corr_abs(&uplink[..tn], &self.last_tts_tail[t0..]);
                // Lower bar: catch more handset echo of menu so DTMF only sees remote keypad.
                if corr >= 0.30 {
                    return true;
                }
            }
        }
        // Wall-clock slice of the TTS-only track at "now".
        let end = self.elapsed_bytes();
        let start = end.saturating_sub(n);
        let tts = self.recent_out.slice(start, end);
        if !tts.is_empty() && pcm_rms_s16le(tts) >= 160.0 {
            let corr = pcm_norm_corr_abs(&uplink[..tts.len().min(n)], tts);
            if corr >= 0.30 {
                return true;
            }
        }
        false
    }

    /// Energy gate for the live AI uplink: true when this caller frame is most
    /// likely our own inject coming back (Pixel capture returns it at ~full level
    /// 175–245 ms later — 10–20× louder than the real caller). Compares the frame
    /// against the loudest 10 ms of system audio sent in the last 600 ms; unlike
    /// [`uplink_is_sidetone`] it keeps working after `tts_outbound_active` clears,
    /// which is exactly when the echo tail arrives.
    ///
    /// The window is the last 600 ms of *wall clock* (`tts_mix` is wall-clock
    /// placed; Gemini bursts can sit ahead of "now" and are not played yet).
    /// It must never fall back to "the last 600 ms of TTS ever written": once the
    /// AI stopped talking that froze the reference at its own loud words and
    /// zeroed every later caller frame (Gemini heard nothing after 「喂？」,
    /// `eou=0` on every call).
    pub fn uplink_is_echo(&mut self, uplink: &[u8]) -> bool {
        let sr = self.sample_rate.max(8000) as usize;
        let (start, end) = echo_ref_window(self.elapsed_bytes(), self.recent_out.end(), sr);
        if end <= start + 4 {
            return false;
        }
        let f = (sr / 100) * 2;
        let mut ref_e = 0f32;
        for frame in self.recent_out.slice(start, end).chunks_exact(f) {
            let r = pcm_rms_s16le(frame);
            ref_e = ref_e.max(r * r);
        }
        if ref_e < 300.0 * 300.0 {
            return false;
        }
        let up = pcm_rms_s16le(uplink);
        let ratio = (up * up) / ref_e.max(1.0);
        if self.echo_probe.len() < ECHO_PROBE_CAP {
            self.echo_probe.push(ratio);
        }
        self.check_echo_free(ratio);
        // Echo path gain measured ~1.1–1.25; caller must be clearly louder to pass.
        ratio < ECHO_GATE_PASS_RATIO
    }

    /// Decide once, over the first [`ECHO_FREE_MIN_FRAMES`] frames with our audio in
    /// the gate window, whether this phone returns our own voice. The loudest frame
    /// counts: echo shows up at ≈0 dB, an echo-free line stays far below even when
    /// the caller talks over our 「喂？」.
    fn check_echo_free(&mut self, ratio: f32) {
        if self.echo_free.is_some() {
            return;
        }
        self.echo_check_frames += 1;
        self.echo_check_max_ratio = self.echo_check_max_ratio.max(ratio);
        if self.echo_check_frames < ECHO_FREE_MIN_FRAMES {
            return;
        }
        let free = echo_free_verdict(self.echo_check_max_ratio);
        self.echo_free = Some(free);
        // For a recording recovered after a crash.
        if let Some(s) = self.spool.as_ref().filter(|_| free) {
            let _ = crate::private_file::create_file(&s.dir.join("echo_free"));
        }
        if free && self.barge_in_allowed {
            self.barge_in.store(true, Ordering::Relaxed);
        }
        info!(
            "echo check id={} serial={} frames={} max_db={:.1} echo_free={free} barge_in={}",
            self.id,
            self.serial,
            self.echo_check_frames,
            10.0 * self.echo_check_max_ratio.max(1e-6).log10(),
            free && self.barge_in_allowed
        );
    }

    /// Echo check verdict: `Some(true)` = this phone does not return our own audio.
    pub fn echo_free(&self) -> Option<bool> {
        self.echo_free
    }

    /// Shared with the Gemini session: true once the caller may talk over the AI.
    pub fn barge_in_flag(&self) -> Arc<AtomicBool> {
        self.barge_in.clone()
    }

    pub fn barge_in_on(&self) -> bool {
        self.barge_in.load(Ordering::Relaxed)
    }

    /// Ring prewarm: the Gemini session started before this call record existed and
    /// already holds its own flag — the echo check sets that one from now on.
    pub fn share_barge_in_flag(&mut self, flag: Arc<AtomicBool>) {
        flag.store(self.barge_in.load(Ordering::Relaxed), Ordering::Relaxed);
        self.barge_in = flag;
    }

    pub fn set_barge_in_allowed(&mut self, allowed: bool) {
        self.barge_in_allowed = allowed;
        if !allowed {
            self.barge_in.store(false, Ordering::Relaxed);
        }
    }

    /// (frames, frames gated, p50 dB, p90 dB) of uplink/reference energy while
    /// the live echo gate had system audio in its window.
    pub fn echo_probe_summary(&self) -> Option<(usize, usize, f32, f32)> {
        if self.echo_probe.is_empty() {
            return None;
        }
        let gated = self
            .echo_probe
            .iter()
            .filter(|r| **r < ECHO_GATE_PASS_RATIO)
            .count();
        let mut db: Vec<f32> = self
            .echo_probe
            .iter()
            .map(|r| 10.0 * r.max(1e-6).log10())
            .collect();
        db.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p = |q: f32| db[((db.len() - 1) as f32 * q) as usize];
        Some((db.len(), gated, p(0.5), p(0.9)))
    }

    pub fn write_uplink(&mut self, pcm: &[u8]) {
        let now = self.elapsed_bytes();
        self.write_uplink_at(pcm, now);
    }

    fn write_uplink_at(&mut self, pcm: &[u8], now: usize) {
        if pcm.is_empty() {
            return;
        }
        self.uplink_bytes = self.uplink_bytes.saturating_add(pcm.len() as u64);
        let cap = self.mix_bytes_cap as usize;
        // Unity-gain archive. Per-frame AGC used to pump the cellular noise
        // floor into `_remote` (live inject does not use this path).
        let r = Self::place_stream(
            &mut self.remote_mix,
            pcm,
            self.sample_rate,
            now,
            cap,
            &mut self.remote_write,
        );
        self.placed(r, |c| &c.remote_mix);
        // The write cursor is a position in the whole call's track (what is spooled
        // counts), not in what memory still holds.
        self.said_clock.caller_to(self.remote_write);
        if !self.said_clock_shared {
            self.said_clock_shared = true;
            crate::said_at::phone_clock(&self.serial, &self.said_clock);
        }
        if self.ai_segment_active && pcm.len() >= 2 {
            self.ai_seg_bytes = self.ai_seg_bytes.saturating_add(pcm.len() as u64 & !1);
        }
        // Full listen mix is built at seal (TTS + ducked remote). Live mix-add
        // of inject echo + clean TTS is what made `/calls/` harsh.
        self.spool(now);
    }

    /// Place system outbound PCM on the system-only track (`_tts.wav` when `record_tts`).
    /// The track is also the reference the recording's echo removal uses, so it is kept in
    /// memory with `record_tts` off too; only the file and the listen mix leave it out. The
    /// live echo gate and the barge-in check read its last seconds (`recent_out`), which go
    /// on past the recording's cap.
    /// Local Piper/menu/hold and TRTC downlink→phone playout (`spawn_trtc_downlink_pull_loop`)
    /// share this lane — caller uplink must never call this.
    pub fn write_tts(&mut self, pcm: &[u8]) {
        let now = self.elapsed_bytes();
        self.write_tts_at(pcm, now);
    }

    fn write_tts_at(&mut self, pcm: &[u8], now: usize) {
        if pcm.is_empty() {
            return;
        }
        let cap = self.mix_bytes_cap as usize;
        let r = Self::place_stream(
            &mut self.tts_mix,
            pcm,
            self.sample_rate,
            now,
            cap,
            &mut self.tts_write,
        );
        self.placed(r, |c| &c.tts_mix);
        self.last_tts_at = self.tts_write.saturating_sub(pcm.len() & !1);
        self.spool(now);
        self.recent_out.place(pcm, now, self.sample_rate);
        self.tts_bytes = self.tts_bytes.saturating_add(pcm.len() as u64);
        // Rolling tail for sidetone correlation (~200 ms @ sample_rate).
        self.last_tts_tail.extend_from_slice(pcm);
        let max_tail = (self.sample_rate as usize / 5).saturating_mul(2).max(4);
        if self.last_tts_tail.len() > max_tail {
            let drop = self.last_tts_tail.len() - max_tail;
            self.last_tts_tail.drain(..drop);
        }
    }

    /// The AI reply `id`'s first audio is `offset` bytes into what [`Self::write_tts`]
    /// put last: where the reply's lines start on the recording ([`crate::said_at`]).
    pub fn ai_reply_started(&self, id: u64, offset: u64) {
        let at = (self.last_tts_at as u64).saturating_add(offset);
        crate::said_at::ai_started(id, crate::said_at::ms_at(self.sample_rate, at));
    }

    /// Background sound frame sent on its own (an AI pause on an echo-free phone): recorded
    /// apart from the AI's voice so the live echo gate never treats it as ours.
    pub fn write_bed(&mut self, pcm: &[u8]) {
        let now = self.elapsed_bytes();
        self.write_bed_at(pcm, now);
    }

    fn write_bed_at(&mut self, pcm: &[u8], now: usize) {
        if !self.record_tts || pcm.is_empty() {
            return;
        }
        let cap = self.mix_bytes_cap as usize;
        let r = Self::place_stream(
            &mut self.bed_mix,
            pcm,
            self.sample_rate,
            now,
            cap,
            &mut self.bed_write,
        );
        self.placed(r, |c| &c.bed_mix);
        self.spool(now);
    }

    /// The phone dropped its queue (the caller cut in, or room noise made way for
    /// a reply): what we had sent for later than `ahead` from now was never
    /// played, so it leaves the recording — the AI track too when `ai` — and the
    /// next audio is placed where it was heard. Otherwise every cut reply runs
    /// on ~1 s in the recording over the caller who had interrupted it.
    pub fn drop_unplayed(&mut self, ahead: std::time::Duration, ai: bool) {
        let ms = (self.started_instant.elapsed() + ahead).as_millis() as u64;
        let pos = ((ms * u64::from(self.sample_rate) * 2 / 1000) & !1) as usize;
        self.drop_unplayed_from(pos, ai);
    }

    fn drop_unplayed_from(&mut self, pos: usize, ai: bool) {
        if ai {
            truncate_stream(&mut self.tts_mix, &mut self.tts_write, pos);
            self.recent_out.truncate(pos);
        }
        truncate_stream(&mut self.bed_mix, &mut self.bed_write, pos);
    }

    /// The tracks' sizes when the call ended at `end` (bytes of wall clock), and
    /// which files the record gets. The caller track (and the AI track when it is
    /// recorded) is padded with silence to the end.
    fn seal_plan(&self, end: usize) -> SealPlan {
        let cap = self.mix_bytes_cap as usize;
        let end = end.min(cap) & !1;
        let clip = |t: &Track| t.len().min(cap) & !1;
        let remote = clip(&self.remote_mix).max(end);
        let tts = if self.record_tts { clip(&self.tts_mix).max(end) } else { clip(&self.tts_mix) };
        // Room noise played in the AI's pauses joins the AI track: `_tts` and the
        // listen mix hold everything the caller heard from us.
        let bed = if self.record_tts { clip(&self.bed_mix) } else { 0 };
        let tts_out = if bed > 0 { tts.max(bed) } else { tts };
        // With `record_tts` off the system voice was only kept as the echo reference:
        // it stays out of the saved mix.
        let mix_tts = if self.record_tts { tts_out } else { 0 };
        let mix = remote.max(mix_tts) & !1;
        let ai = self.ai_seg_start.and_then(|s| {
            let e = self.ai_seg_end.unwrap_or(remote).min(remote);
            (s < e).then_some((s & !1, e & !1))
        });
        let echo_free = self.echo_free == Some(true);
        SealPlan {
            sample_rate: self.sample_rate.max(1),
            remote,
            tts,
            bed,
            tts_out,
            mix_tts,
            mix: if mix < 2 { 0 } else { mix },
            ai: ai.filter(|(s, e)| e - s >= self.sample_rate as usize),
            // Strip the inject echo before anything else uses the caller track
            // (listen mix, `_remote`, `_ai` → Whisper → summary). An echo-free
            // phone has none, and stripping muted whatever the caller said over
            // the AI (their interruptions vanished from the recording).
            echo: tts > 0 && !echo_free,
            duck: !echo_free,
            save_tts: self.record_tts && tts_out > 0,
        }
    }

    /// Seal the recording ([`SealPlan`]): remove the AI's echo from the caller
    /// track, bring the caller to a comfortable level, add the room noise to the
    /// AI track, mix the two for listening and keep every track's peaks under
    /// −1 dBFS — what the whole-track version did, sample for sample, reading the
    /// tracks a piece at a time. Steps that need the whole track (the echo delay
    /// and level, the caller's speech level, the peaks) get it from a reading pass
    /// first; every step after them works sample by sample.
    fn seal_stream(&self, plan: &SealPlan, sinks: &mut SealSinks<'_>) -> io::Result<()> {
        let sr = plan.sample_rate;
        let f = (sr as usize / 100).max(1);
        let fb = f * 2;
        let nb = (sr as usize / 50).max(1) * 2;
        let chunk = {
            let unit = lcm(fb, nb);
            unit * (SEAL_CHUNK / unit).max(1)
        };
        let mut lanes = Lanes::new(self, plan)?;

        // 1) Echo: every 10 ms frame's energy on both tracks; the peaks of the AI
        //    track with its room noise.
        let echo_frames = if plan.echo { (plan.remote / 2).min(plan.tts / 2) / f } else { 0 };
        let mut er = Vec::with_capacity(echo_frames);
        let mut et = Vec::with_capacity(echo_frames);
        let mut ai_range = Range16::default();
        let mut x = Vec::with_capacity(f);
        let pass1 = (echo_frames * fb).max(if plan.save_tts { plan.tts_out } else { 0 });
        let mut at = 0;
        while at < pass1 {
            lanes.read(chunk)?;
            for i in at / fb..((at + chunk).min(echo_frames * fb)) / fb {
                let o = i * fb - at;
                frame_f32(&lanes.r[o..o + fb], &mut x);
                er.push(frame_energy(&x));
                frame_f32(&lanes.t[o..o + fb], &mut x);
                et.push(frame_energy(&x));
            }
            if plan.save_tts {
                lanes.ai_track(at, chunk, plan);
                ai_range.add(&lanes.ai);
            }
            at += chunk;
        }
        let echo = EchoPlan::new(&er, &et);
        drop((er, et));
        if let Some(p) = &echo {
            tracing::debug!(
                "echo suppress delay_ms={} path_gain={:.2} env_corr={:.2}",
                p.delay * 10,
                p.path_gain,
                p.corr
            );
        }

        // 2) The caller track without the echo: its speech level and peaks.
        let mut speech = Vec::new();
        let mut s_range = Range16::default();
        lanes.rewind(self, plan)?;
        let mut sup = Suppressor::new(echo.as_ref(), f);
        let mut at = 0;
        while at < plan.remote {
            lanes.read(chunk)?;
            sup.run(at, &lanes.r, &mut lanes.s, &mut x);
            for c in lanes.s.chunks(nb).filter(|c| c.len() == nb) {
                let r = pcm_rms_s16le(c);
                if r >= 40.0 {
                    speech.push(r);
                }
            }
            s_range.add(&lanes.s);
            at += chunk;
        }
        let level = CallerLevel::new(caller_gain(speech), s_range);
        let remote_limit = PeakLimit::of(level.range(s_range), plan.remote);
        let ai_limit = PeakLimit::of(ai_range, plan.tts_out);

        // 3) The listen mix's peaks.
        let mut mix_range = Range16::default();
        if plan.mix > 0 {
            lanes.rewind(self, plan)?;
            let mut sup = Suppressor::new(echo.as_ref(), f);
            let mut at = 0;
            while at < plan.mix {
                lanes.read(chunk)?;
                lanes.caller(&mut sup, at, &level, &mut x);
                lanes.ai_track(at, chunk, plan);
                lanes.listen_mix(at, chunk, plan, nb);
                mix_range.add(&lanes.m);
                at += chunk;
            }
        }
        let mix_limit = PeakLimit::of(mix_range, plan.mix);
        let mix_limit2 = PeakLimit::of(mix_limit.range(mix_range), plan.mix);

        // 4) Write.
        lanes.rewind(self, plan)?;
        let mut sup = Suppressor::new(echo.as_ref(), f);
        let end = plan.mix.max(plan.remote).max(if plan.save_tts { plan.tts_out } else { 0 });
        let mut out = Vec::with_capacity(chunk);
        let mut at = 0;
        while at < end {
            lanes.read(chunk)?;
            lanes.caller(&mut sup, at, &level, &mut x);
            if let Some(sink) = sinks.ai.as_deref_mut() {
                if let Some((a, b)) = plan.ai {
                    let (s, e) = (a.max(at), b.min(at + lanes.c.len()));
                    if s < e {
                        sink.put(&lanes.c[s - at..e - at]);
                    }
                }
            }
            if let Some(sink) = sinks.remote.as_deref_mut() {
                remote_limit.apply_to(&lanes.c, &mut out);
                sink.put(&out);
            }
            lanes.ai_track(at, chunk, plan);
            if plan.save_tts {
                if let Some(sink) = sinks.tts.as_deref_mut() {
                    ai_limit.apply_to(&lanes.ai, &mut out);
                    sink.put(&out);
                }
            }
            if plan.mix > 0 {
                lanes.listen_mix(at, chunk, plan, nb);
                if let Some(sink) = sinks.mix.as_deref_mut() {
                    mix_limit.apply_to(&lanes.m, &mut out);
                    let once = std::mem::take(&mut out);
                    mix_limit2.apply_to(&once, &mut out);
                    sink.put(&out);
                }
            }
            at += chunk;
        }
        Ok(())
    }

    /// Seal the recording into its FLAC files under `root` (`YYYY-MM-DD/<id>…`):
    /// each is written to a temporary file and moved into place when whole. The
    /// kinds written (`mix`, `tts`, `remote`, `ai`) and their paths.
    fn seal_files(&self, root: &Path, plan: &SealPlan) -> Vec<(&'static str, String)> {
        let ai_len = plan.ai.map_or(0, |(a, b)| b - a);
        let wanted = [
            ("mix", "", plan.mix),
            ("tts", "_tts", if plan.save_tts { plan.tts_out } else { 0 }),
            ("remote", "_remote", plan.remote),
            ("ai", "_ai", ai_len),
        ];
        let mut outs: Vec<FlacOut> = Vec::new();
        for (kind, suffix, bytes) in wanted {
            if bytes == 0 {
                continue;
            }
            let rel = format!("{}/{}{suffix}.flac", self.date_dir, self.id);
            let tmp = match &self.spool {
                Some(s) => s.dir.join(format!("{kind}.flac.tmp")),
                None => root.join(format!("{rel}.tmp")),
            };
            let writer = crate::private_file::create_file(&tmp)
                .and_then(|f| crate::flac::Writer::new(BufWriter::with_capacity(256 * 1024, f), plan.sample_rate, bytes as u64 / 2));
            match writer {
                Ok(w) => outs.push(FlacOut { kind, rel, tmp, writer: Some(w), error: None }),
                Err(e) => warn!("{kind} recording file failed id={}: {e}", self.id),
            }
        }
        let mut sinks = SealSinks::default();
        for o in outs.iter_mut() {
            let slot = match o.kind {
                "mix" => &mut sinks.mix,
                "tts" => &mut sinks.tts,
                "remote" => &mut sinks.remote,
                _ => &mut sinks.ai,
            };
            *slot = Some(o as &mut dyn PcmSink);
        }
        let sealed = self.seal_stream(plan, &mut sinks);
        let mut ok = Vec::with_capacity(outs.len());
        for o in outs {
            let FlacOut { kind, rel, tmp, writer, error } = o;
            let done = match (&sealed, error, writer) {
                (Err(e), _, _) => Err(io::Error::new(e.kind(), e.to_string())),
                (_, Some(e), _) => Err(e),
                (_, None, Some(w)) => w
                    .finish()
                    .and_then(|b| b.into_inner().map_err(|e| e.into_error()))
                    .and_then(|f| f.sync_all())
                    .and_then(|()| fs::rename(&tmp, root.join(&rel))),
                (_, None, None) => Err(io::Error::other("no writer")),
            };
            match done {
                Ok(()) => ok.push((kind, rel)),
                Err(e) => {
                    warn!("{kind} recording write failed id={}: {e}", self.id);
                    let _ = fs::remove_file(&tmp);
                }
            }
        }
        ok
    }

    /// Close the spool files and remove the call's spool folder.
    fn remove_spool(&mut self) {
        for t in [&mut self.remote_mix, &mut self.tts_mix, &mut self.bed_mix] {
            t.file = None;
        }
        if let Some(s) = self.spool.take() {
            if let Err(e) = fs::remove_dir_all(&s.dir) {
                if e.kind() != io::ErrorKind::NotFound {
                    warn!("call spool remove failed id={}: {e}", self.id);
                }
            }
        }
    }
}

impl Drop for ActiveCall {
    /// A call dropped without its record being finalized leaves no spool behind.
    fn drop(&mut self) {
        self.remove_spool();
    }
}

/// Folders of the spool that belong to no interrupted call: removed. Those of
/// interrupted calls stay for [`CallStore::recover_recording`], and what is left of
/// the end of a call for [`CallStore::after_calls`].
fn remove_unfinished_recordings(root: &Path, calls: &[CallRecord]) {
    let dir = root.join(SPOOL_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let id = name.to_str().and_then(|n| n.rsplit_once('-')).map(|(id, _)| id);
        let after = id.is_some_and(|id| entry.path() == after_dir(root, id));
        if after && calls.iter().any(|c| Some(c.id.as_str()) == id) && read_after_call(&entry.path()).is_some() {
            continue;
        }
        if !after && calls.iter().any(|c| Some(c.id.as_str()) == id && c.events.iter().any(|e| e == INTERRUPTED_EVENT)) {
            continue;
        }
        match fs::remove_dir_all(entry.path()) {
            Ok(()) => removed += 1,
            Err(e) => warn!("unfinished call recording remove failed path={}: {e}", entry.path().display()),
        }
    }
    let _ = fs::remove_dir(&dir);
    if removed > 0 {
        warn!("removed {removed} unfinished call recording(s) left by a crash or power loss");
    }
}

/// Rows the last run left `ringing` or `active` are over: the program stopped in
/// the middle of them (a parked call cannot be taken up again either: that is
/// kept in memory only). True when any row changed.
fn close_left_live(calls: &mut [CallRecord], now: DateTime<Utc>) -> bool {
    let mut changed = false;
    for c in calls.iter_mut().filter(|c| c.status == "ringing" || c.status == "active") {
        c.status = "ended".to_string();
        c.ended_at = Some(c.started_at.clone());
        c.events.extend([INTERRUPTED_EVENT.to_string(), "ended".to_string()]);
        c.summary.get_or_insert_with(|| crate::locale::notify_words().n_interrupted.clone());
        if over_a_day_old(&c.started_at, now) {
            c.events.push(INTERRUPT_TOLD_EVENT.to_string());
        }
        changed = true;
    }
    changed
}

/// The words so far into a call's spool folder. A folder already gone (the call
/// was sealed) is not made again.
fn write_transcript(dir: &Path, words: &str) {
    let tmp = dir.join(format!("{TRANSCRIPT_FILE}.tmp"));
    let written = crate::private_file::create_file(&tmp)
        .and_then(|mut f| f.write_all(words.as_bytes()))
        .and_then(|()| fs::rename(&tmp, dir.join(TRANSCRIPT_FILE)));
    if let Err(e) = written {
        if e.kind() != io::ErrorKind::NotFound {
            warn!("call transcript spool write failed: {e}");
        }
    }
}

/// The spool folders of call `id`.
fn spool_dirs(root: &Path, id: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root.join(SPOOL_DIR)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_str().and_then(|n| n.rsplit_once('-')).is_some_and(|(i, tail)| i == id && tail != AFTER_CALL_DIR))
        .map(|e| e.path())
        .collect()
}

fn after_dir(root: &Path, id: &str) -> PathBuf {
    root.join(SPOOL_DIR).join(format!("{id}-{AFTER_CALL_DIR}"))
}

fn read_after_call(dir: &Path) -> Option<AfterCall> {
    serde_json::from_slice(&fs::read(dir.join(AFTER_CALL_FILE)).ok()?).ok()
}

/// A call's spool folder.
#[derive(Debug)]
struct Spool {
    dir: PathBuf,
    /// The calls folder (whose disk is checked).
    root: PathBuf,
    /// Bytes spooled so far.
    bytes: u64,
    checked: Option<Instant>,
    /// Recording stopped (a full disk, a failed write): nothing more is spooled.
    off: bool,
}

/// One wall-clock track of a call being recorded. What can no longer change
/// goes to the track's spool file a few seconds at a time ([`ActiveCall::spool`]),
/// so a call of hours holds only its last seconds in memory.
#[derive(Debug, Default)]
struct Track {
    /// Bytes `[0, flushed)` are in the spool file.
    flushed: usize,
    /// Bytes `[flushed, flushed + buf.len())`.
    buf: Vec<u8>,
    /// Spool file; None keeps the whole track in memory.
    path: Option<PathBuf>,
    file: Option<File>,
}

impl Track {
    fn spooled(path: PathBuf) -> Self {
        Self { path: Some(path), ..Self::default() }
    }

    fn len(&self) -> usize {
        self.flushed + self.buf.len()
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `data` at `start` (silence before it if the track was shorter); a part before
    /// what is spooled is dropped.
    fn write_at(&mut self, start: usize, data: &[u8]) {
        let skip = self.flushed.saturating_sub(start).min(data.len());
        let (start, data) = (start + skip, &data[skip..]);
        let end = start + data.len();
        if self.len() < end {
            self.buf.resize(end - self.flushed, 0);
        }
        self.buf[start - self.flushed..end - self.flushed].copy_from_slice(data);
    }

    /// Silence `[from, to)` as far as it is still held.
    fn silence(&mut self, from: usize, to: usize) {
        let (from, to) = (from.max(self.flushed), to.min(self.len()));
        if from < to {
            self.buf[from - self.flushed..to - self.flushed].fill(0);
        }
    }

    /// Spool `[flushed, upto)` (silence past what is held). Bytes written; 0 for a
    /// memory track.
    fn spool_to(&mut self, upto: usize) -> io::Result<usize> {
        let Some(path) = &self.path else {
            return Ok(0);
        };
        if upto <= self.flushed {
            return Ok(0);
        }
        if self.file.is_none() {
            self.file = Some(crate::private_file::create_file(path)?);
        }
        let held = upto.min(self.len()) - self.flushed;
        let Some(f) = self.file.as_mut() else {
            return Ok(0);
        };
        f.write_all(&self.buf[..held])?;
        let mut gap = upto - self.flushed - held;
        let zeros = [0u8; 16 * 1024];
        while gap > 0 {
            let n = gap.min(zeros.len());
            f.write_all(&zeros[..n])?;
            gap -= n;
        }
        self.buf.drain(..held);
        let n = upto - self.flushed;
        self.flushed = upto;
        Ok(n)
    }

    /// Reads `[0, len)` from the start: the spool file, then memory, then silence.
    fn reader(&self, len: usize) -> io::Result<TrackReader<'_>> {
        let file = match &self.path {
            Some(p) if self.flushed > 0 && len > 0 => Some(BufReader::with_capacity(64 * 1024, File::open(p)?)),
            _ => None,
        };
        Ok(TrackReader { file, flushed: self.flushed, buf: &self.buf, pos: 0, len })
    }
}

#[cfg(test)]
impl Track {
    fn from_vec(buf: Vec<u8>) -> Self {
        Self { buf, ..Self::default() }
    }

    /// `pcm` with its first `split` bytes already in the spool file `path`.
    fn spooled_from(pcm: &[u8], path: PathBuf, split: usize) -> Self {
        let mut t = Self::spooled(path);
        t.buf = pcm.to_vec();
        t.spool_to(split.min(pcm.len()) & !1).unwrap();
        t
    }

    /// The whole track as written so far.
    fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.reader(self.len()).unwrap().read(self.len(), &mut out).unwrap();
        out
    }
}

struct TrackReader<'a> {
    file: Option<BufReader<File>>,
    flushed: usize,
    buf: &'a [u8],
    pos: usize,
    len: usize,
}

impl TrackReader<'_> {
    /// The next `n` bytes, fewer at the end of the track, into `out` (cleared).
    fn read(&mut self, n: usize, out: &mut Vec<u8>) -> io::Result<()> {
        out.clear();
        let stop = self.pos + n.min(self.len - self.pos);
        if self.pos < self.flushed.min(stop) {
            let k = self.flushed.min(stop) - self.pos;
            out.resize(k, 0);
            match self.file.as_mut() {
                Some(f) => f.read_exact(&mut out[..k])?,
                None => return Err(io::Error::new(io::ErrorKind::NotFound, "spool file missing")),
            }
            self.pos += k;
        }
        let held = self.flushed + self.buf.len();
        if self.pos < stop.min(held) {
            let k = stop.min(held) - self.pos;
            let s = self.pos - self.flushed;
            out.extend_from_slice(&self.buf[s..s + k]);
            self.pos += k;
        }
        if self.pos < stop {
            out.resize(out.len() + stop - self.pos, 0);
            self.pos = stop;
        }
        Ok(())
    }
}

/// Bytes a seal reads at a time (rounded to whole frames).
const SEAL_CHUNK: usize = 256 * 1024;

fn lcm(a: usize, b: usize) -> usize {
    let (mut x, mut y) = (a.max(1), b.max(1));
    while y != 0 {
        (x, y) = (y, x % y);
    }
    a.max(1) / x * b.max(1)
}

/// How much a track gathers before it is spooled (5 s).
fn spool_step(sample_rate: u32) -> usize {
    sample_rate as usize * 2 * SPOOL_STEP_MS / 1000
}

/// Sizes of a sealed recording, in bytes ([`ActiveCall::seal_plan`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SealPlan {
    sample_rate: u32,
    /// Caller track.
    remote: usize,
    /// AI track as sent (the echo reference) …
    tts: usize,
    /// … the room noise played in its pauses …
    bed: usize,
    /// … and the two together, as saved.
    tts_out: usize,
    /// What of the AI track goes into the listen mix (0: none).
    mix_tts: usize,
    /// Listen mix (0: none).
    mix: usize,
    /// The press-1 AI part of the caller track, when long enough to keep.
    ai: Option<(usize, usize)>,
    echo: bool,
    duck: bool,
    save_tts: bool,
}

/// Where a seal's tracks go.
#[derive(Default)]
struct SealSinks<'a> {
    mix: Option<&'a mut dyn PcmSink>,
    remote: Option<&'a mut dyn PcmSink>,
    tts: Option<&'a mut dyn PcmSink>,
    ai: Option<&'a mut dyn PcmSink>,
}

trait PcmSink {
    fn put(&mut self, pcm: &[u8]);
}

impl PcmSink for Vec<u8> {
    fn put(&mut self, pcm: &[u8]) {
        self.extend_from_slice(pcm);
    }
}

/// One FLAC file being written by a seal; the first error is kept and ends it.
struct FlacOut {
    kind: &'static str,
    rel: String,
    tmp: PathBuf,
    writer: Option<crate::flac::Writer<BufWriter<File>>>,
    error: Option<io::Error>,
}

impl PcmSink for FlacOut {
    fn put(&mut self, pcm: &[u8]) {
        if let Some(w) = self.writer.as_mut() {
            if let Err(e) = w.push_s16le(pcm) {
                self.error = Some(e);
                self.writer = None;
            }
        }
    }
}

/// The three tracks read side by side, a chunk at a time, and what a seal makes of them.
struct Lanes<'a> {
    remote: TrackReader<'a>,
    tts: TrackReader<'a>,
    bed: TrackReader<'a>,
    /// Raw chunks.
    r: Vec<u8>,
    t: Vec<u8>,
    b: Vec<u8>,
    /// Caller without the echo; at its level ([`CallerLevel`]); AI track with its
    /// room noise; listen mix (before its peak limits).
    s: Vec<u8>,
    c: Vec<u8>,
    ai: Vec<u8>,
    m: Vec<u8>,
}

impl<'a> Lanes<'a> {
    fn new(call: &'a ActiveCall, plan: &SealPlan) -> io::Result<Self> {
        Ok(Self {
            remote: call.remote_mix.reader(plan.remote)?,
            tts: call.tts_mix.reader(plan.tts)?,
            bed: call.bed_mix.reader(plan.bed)?,
            r: Vec::new(),
            t: Vec::new(),
            b: Vec::new(),
            s: Vec::new(),
            c: Vec::new(),
            ai: Vec::new(),
            m: Vec::new(),
        })
    }

    fn rewind(&mut self, call: &'a ActiveCall, plan: &SealPlan) -> io::Result<()> {
        *self = Self::new(call, plan)?;
        Ok(())
    }

    fn read(&mut self, n: usize) -> io::Result<()> {
        self.remote.read(n, &mut self.r)?;
        self.tts.read(n, &mut self.t)?;
        self.bed.read(n, &mut self.b)
    }

    /// The caller track at its level, for the chunk at `at`.
    fn caller(&mut self, sup: &mut Suppressor<'_>, at: usize, level: &CallerLevel, x: &mut Vec<f32>) {
        sup.run(at, &self.r, &mut self.s, x);
        self.c.clear();
        for p in self.s.chunks_exact(2) {
            let v = level.apply(i16::from_le_bytes([p[0], p[1]]));
            self.c.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// The AI track with its room noise (saturating add, as [`mix_s16le_add`]) for
    /// the chunk `[at, at + chunk)`, as far as the saved track goes.
    fn ai_track(&mut self, at: usize, chunk: usize, plan: &SealPlan) {
        self.ai.clear();
        let n = chunk.min(plan.tts_out.saturating_sub(at));
        for i in (0..n).step_by(2) {
            let v = (i32::from(sample_at(&self.t, i)) + i32::from(sample_at(&self.b, i)))
                .clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            self.ai.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// The listen mix before its peak limits for the chunk `[at, at + chunk)`:
    /// [`build_listen_mix_opts`] window by window (`c` and `ai` already made).
    fn listen_mix(&mut self, at: usize, chunk: usize, plan: &SealPlan, win: usize) {
        self.m.clear();
        let end = plan.mix.min(at + chunk);
        let mut i = at;
        while i < end {
            let e = (i + win).min(plan.mix);
            let t: &[u8] = if i < plan.mix_tts { &self.ai[i - at..e.min(plan.mix_tts) - at] } else { &[] };
            let r: &[u8] = if i < plan.remote { &self.c[i - at..e.min(plan.remote) - at] } else { &[] };
            let o = self.m.len();
            self.m.resize(o + (e - i), 0);
            mix_window(r, t, plan.duck, &mut self.m[o..]);
            i = e;
        }
    }
}

fn sample_at(pcm: &[u8], i: usize) -> i16 {
    match pcm.get(i..i + 2) {
        Some(p) => i16::from_le_bytes([p[0], p[1]]),
        None => 0,
    }
}

/// Smallest and largest sample seen.
#[derive(Debug, Clone, Copy, Default)]
struct Range16 {
    lo: i16,
    hi: i16,
    any: bool,
}

impl Range16 {
    fn add(&mut self, pcm: &[u8]) {
        for p in pcm.chunks_exact(2) {
            let v = i16::from_le_bytes([p[0], p[1]]);
            if !self.any {
                (self.lo, self.hi, self.any) = (v, v, true);
            } else {
                self.lo = self.lo.min(v);
                self.hi = self.hi.max(v);
            }
        }
    }

    /// Its largest absolute value (as [`peak_limit_down_s16le`] measures it).
    fn peak(self) -> i32 {
        if self.any {
            i32::from(self.lo).abs().max(i32::from(self.hi).abs())
        } else {
            0
        }
    }

    /// The range after a sample-by-sample step that never reverses order.
    fn map(self, f: impl Fn(i16) -> i16) -> Range16 {
        Range16 { lo: f(self.lo), hi: f(self.hi), any: self.any }
    }
}

/// [`peak_limit_down_s16le`] to 0.89 of full scale, once the track's peak is known.
#[derive(Debug, Clone, Copy)]
struct PeakLimit(Option<f32>);

impl PeakLimit {
    /// For a track of `len` bytes whose samples span `range`.
    fn of(range: Range16, len: usize) -> Self {
        if len < 2 {
            return Self(None);
        }
        let peak = range.peak();
        if peak < 64 {
            return Self(None);
        }
        let target = 0.89f32.clamp(0.05, 0.99) * i16::MAX as f32;
        if peak as f32 <= target {
            return Self(None);
        }
        Self(Some(target / peak as f32))
    }

    fn apply(self, s: i16) -> i16 {
        match self.0 {
            Some(g) => (s as f32 * g).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            None => s,
        }
    }

    fn range(self, r: Range16) -> Range16 {
        r.map(|s| self.apply(s))
    }

    fn apply_to(self, pcm: &[u8], out: &mut Vec<u8>) {
        out.clear();
        for p in pcm.chunks_exact(2) {
            out.extend_from_slice(&self.apply(i16::from_le_bytes([p[0], p[1]])).to_le_bytes());
        }
    }
}

/// [`normalize_caller_s16le`] once the caller's speech level and peaks are known.
#[derive(Debug, Clone, Copy)]
struct CallerLevel {
    gain: Option<f32>,
    limit: PeakLimit,
}

impl CallerLevel {
    /// `range`: the caller track's samples before it.
    fn new(gain: Option<f32>, range: Range16) -> Self {
        let mut level = Self { gain, limit: PeakLimit(None) };
        if gain.is_some() {
            // Its own limit (inside normalize) sees the boosted track.
            let boosted = range.map(|s| level.boost(s));
            level.limit = PeakLimit::of(boosted, 2);
        }
        level
    }

    fn boost(&self, s: i16) -> i16 {
        match self.gain {
            Some(g) => (s as f32 * g).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            None => s,
        }
    }

    fn apply(&self, s: i16) -> i16 {
        self.limit.apply(self.boost(s))
    }

    fn range(&self, r: Range16) -> Range16 {
        r.map(|s| self.apply(s))
    }
}

/// Removes the AI's echo from the caller track a chunk at a time ([`EchoPlan`]).
struct Suppressor<'p> {
    plan: Option<&'p EchoPlan>,
    gain: EchoGain,
    f: usize,
}

impl<'p> Suppressor<'p> {
    fn new(plan: Option<&'p EchoPlan>, f: usize) -> Self {
        Self { plan, gain: EchoGain::default(), f }
    }

    /// `raw` is the caller track from byte `at` (a whole number of frames, or its end).
    fn run(&mut self, at: usize, raw: &[u8], out: &mut Vec<u8>, x: &mut Vec<f32>) {
        out.clear();
        let fb = self.f * 2;
        let Some(plan) = self.plan else {
            out.extend_from_slice(raw);
            return;
        };
        let n = plan.target.len();
        let mut o = 0;
        while o < raw.len() {
            let i = (at + o) / fb;
            if i < n && o + fb <= raw.len() {
                frame_f32(&raw[o..o + fb], x);
                self.gain.frame(plan.target[i], x, out);
                o += fb;
            } else {
                // Past the frames the echo was measured over: unchanged.
                out.extend_from_slice(&raw[o..]);
                break;
            }
        }
    }
}

/// Live echo gate: a caller frame passes only above this uplink/reference energy
/// ratio (echo path gain ~1.1–1.25 × 4 margin ≈ +7 dB over our loudest 10 ms).
const ECHO_GATE_PASS_RATIO: f32 = 1.25 * 4.0;
/// Max probe samples per call (~4 min of 60 ms frames with AI audio in window).
const ECHO_PROBE_CAP: usize = 4096;
/// Frames with our audio in the gate window before the echo verdict (~0.7 s:
/// the echo of even a short 「喂？」 lands 175–245 ms in).
const ECHO_FREE_MIN_FRAMES: u32 = 12;
/// Echo-free when no frame got within −20 dB of our loudest 10 ms (Pixel 7/7a
/// echo ≈ 0 dB; Pixel 9 measured −37…−60 dB, caller talk included).
const ECHO_FREE_MAX_RATIO: f32 = 0.01;

fn echo_free_verdict(max_ratio: f32) -> bool {
    max_ratio < ECHO_FREE_MAX_RATIO
}
/// How far back the live echo gate looks for our own audio (echo returns
/// 175–245 ms later ±40 ms, plus decay).
const ECHO_REF_WINDOW_MS: usize = 600;

/// Where a frame of `n` bytes lands on a wall-clock track whose next write is at
/// `cursor`: continuous frames append; a real gap jumps to now (silence in
/// between); a burst that would overlap appends so samples are not doubled.
fn stream_start(n: usize, now: usize, sample_rate: u32, cursor: usize) -> usize {
    let wall_start = now.saturating_sub(n);
    // 40 ms: jitter, not a dropped-packet gap.
    let jitter = ((sample_rate as usize / 25) * 2).max(4);
    if cursor == 0 {
        wall_start
    } else if wall_start + jitter < cursor {
        cursor
    } else if wall_start > cursor + jitter {
        wall_start
    } else {
        cursor
    }
}

/// How much of [`RecentOut`] behind now is kept (the echo gate looks back
/// [`ECHO_REF_WINDOW_MS`])…
const RECENT_OUT_KEEP_MS: usize = 2_000;
/// …and how much older audio may pile up before it is dropped.
const RECENT_OUT_TRIM_MS: usize = 4_000;

/// Our outbound audio of the last few seconds, placed at wall clock like
/// `tts_mix` (same offsets) but never capped: the recording stops at
/// [`RECORDING_MAX_SECS`], a stall call may go on for hours, and the live echo
/// gate must keep its reference all along.
#[derive(Debug, Default)]
struct RecentOut {
    /// Wall-clock byte offset of `buf[0]`.
    base: usize,
    buf: Vec<u8>,
    /// Next write offset (wall clock).
    write: usize,
}

impl RecentOut {
    /// Place `pcm` written at `now` (wall-clock bytes).
    fn place(&mut self, pcm: &[u8], now: usize, sample_rate: u32) {
        let n = pcm.len() & !1;
        if n == 0 {
            return;
        }
        let per_ms = sample_rate as usize * 2 / 1000;
        let floor = now.saturating_sub(per_ms * RECENT_OUT_KEEP_MS) & !1;
        if floor >= self.base + per_ms * RECENT_OUT_TRIM_MS {
            let drop = (floor - self.base).min(self.buf.len());
            self.buf.drain(..drop);
            self.base = floor;
        }
        let start = stream_start(n, now, sample_rate, self.write);
        let end = start + n;
        if end <= self.base {
            return;
        }
        let skip = self.base.saturating_sub(start);
        let (s, e) = (start + skip - self.base, end - self.base);
        if self.buf.len() < e {
            self.buf.resize(e, 0);
        }
        self.buf[s..e].copy_from_slice(&pcm[skip..n]);
        self.write = end;
    }

    /// What was written past `pos` was never played: silenced, and the next write lands there.
    fn truncate(&mut self, pos: usize) {
        if self.write <= pos {
            return;
        }
        let from = pos.saturating_sub(self.base).min(self.buf.len());
        let to = self.write.saturating_sub(self.base).min(self.buf.len());
        if from < to {
            self.buf[from..to].fill(0);
        }
        self.write = pos;
    }

    /// Wall-clock offset just past the last byte held.
    fn end(&self) -> usize {
        self.base + self.buf.len()
    }

    /// Bytes `[start, end)` of wall clock, as far as they are held.
    fn slice(&self, start: usize, end: usize) -> &[u8] {
        let s = start.max(self.base) - self.base;
        let e = end.saturating_sub(self.base).min(self.buf.len());
        if s < e {
            &self.buf[s..e]
        } else {
            &[]
        }
    }
}

/// Wall-clock bytes of s16le mono since `started` (even).
fn stream_now(sample_rate: u32, started: Instant) -> usize {
    let ms = started.elapsed().as_millis() as u64;
    ((ms.saturating_mul(u64::from(sample_rate)).saturating_mul(2) / 1000) & !1) as usize
}

/// Byte range `[start, end)` of `tts_mix` the live echo gate compares against:
/// the last [`ECHO_REF_WINDOW_MS`] of wall clock, clipped to what was written.
/// Empty (`end <= start`) once our audio is older than the window.
fn echo_ref_window(now_bytes: usize, tts_len: usize, sample_rate: usize) -> (usize, usize) {
    let start = now_bytes.saturating_sub(sample_rate * 2 * ECHO_REF_WINDOW_MS / 1000) & !1;
    let end = now_bytes.min(tts_len) & !1;
    (start, end)
}

/// Remove our own injected audio from the caller track.
///
/// Pixel `VOICE_DOWNLINK` capture contains the TYPE_TELEPHONY inject at roughly
/// full level ~200 ms later (measured: echo RMS ≈ system RMS, delay
/// 175–245 ms). That made `_remote.wav` / the listen mix sound doubled and fed
/// the AI's own words to Whisper as "caller speech".
///
/// Residual echo suppressor driven by the known reference (`tts`, same wall-clock):
/// 1. per-call delay = best log-energy envelope correlation over 0–400 ms,
/// 2. echo path gain = median remote/ref energy where the reference is active,
/// 3. per 10 ms frame, mute (≈−46 dB) where remote ≤ ~2× the expected echo;
///    pass through when clearly louder (caller talking over the AI).
/// Gains drop instantly and recover over ~40 ms. Idempotent enough to re-run
/// on already-cleaned tracks.
pub fn suppress_echo_s16le(remote: &[u8], tts: &[u8], sample_rate: u32) -> Vec<u8> {
    let f = (sample_rate as usize / 100).max(1); // samples per 10 ms frame
    let rs: Vec<f32> = remote
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32)
        .collect();
    let ts: Vec<f32> = tts
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32)
        .collect();
    let n = rs.len().min(ts.len()) / f;
    let er: Vec<f32> = (0..n).map(|i| frame_energy(&rs[i * f..(i + 1) * f])).collect();
    let et: Vec<f32> = (0..n).map(|i| frame_energy(&ts[i * f..(i + 1) * f])).collect();
    let Some(plan) = EchoPlan::new(&er, &et) else {
        return remote.to_vec();
    };
    let mut out = Vec::with_capacity(remote.len());
    let mut gain = EchoGain::default();
    for (i, &t) in plan.target.iter().enumerate() {
        gain.frame(t, &rs[i * f..(i + 1) * f], &mut out);
    }
    // Tail beyond the reference: unchanged.
    out.extend_from_slice(&remote[(n * f * 2).min(remote.len())..]);
    tracing::debug!(
        "echo suppress delay_ms={} path_gain={:.2} env_corr={:.2}",
        plan.delay * 10,
        plan.path_gain,
        plan.corr
    );
    out
}

/// Mean energy of a 10 ms frame.
fn frame_energy(s: &[f32]) -> f32 {
    s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32
}

/// A frame of s16le as f32 samples (into `x`).
fn frame_f32(pcm: &[u8], x: &mut Vec<f32>) {
    x.clear();
    x.extend(pcm.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32));
}

/// What [`suppress_echo_s16le`] does to each 10 ms frame of the caller track, from
/// both tracks' frame energies over the whole call.
struct EchoPlan {
    /// Gain each frame is taken to.
    target: Vec<f32>,
    delay: usize,
    path_gain: f32,
    corr: f32,
}

impl EchoPlan {
    /// None: too short, or no system audio played (nothing to remove).
    fn new(er: &[f32], et: &[f32]) -> Option<Self> {
        let n = er.len().min(et.len());
        if n < 20 {
            return None;
        }
        let (er, et) = (&er[..n], &et[..n]);
        if et.iter().all(|e| *e < 300.0 * 300.0) {
            return None;
        }

        // 1) delay (frames) by envelope correlation.
        let lr: Vec<f32> = er.iter().map(|e| (e + 1e3).ln()).collect();
        let lt: Vec<f32> = et.iter().map(|e| (e + 1e3).ln()).collect();
        let corr = |a: &[f32], b: &[f32]| -> f32 {
            let m = a.len() as f32;
            let (ma, mb) = (a.iter().sum::<f32>() / m, b.iter().sum::<f32>() / m);
            let (mut num, mut va, mut vb) = (0f32, 0f32, 0f32);
            for (x, y) in a.iter().zip(b) {
                num += (x - ma) * (y - mb);
                va += (x - ma) * (x - ma);
                vb += (y - mb) * (y - mb);
            }
            if va <= 1e-9 || vb <= 1e-9 {
                -2.0
            } else {
                num / (va.sqrt() * vb.sqrt())
            }
        };
        let mut delay = 20usize;
        let mut best = -2f32;
        for k in 0..=40usize.min(n - 1) {
            let c = corr(&lt[..n - k], &lr[k..]);
            if c > best {
                best = c;
                delay = k;
            }
        }
        drop((lr, lt));

        // 2) echo path gain (median ratio over frames where the delayed reference is loud).
        let mut ratios: Vec<f32> = (delay..n)
            .filter(|&i| et[i - delay] > 300.0 * 300.0)
            .map(|i| er[i] / et[i - delay].max(1.0))
            .collect();
        let path_gain = if ratios.len() > 20 {
            ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            ratios[ratios.len() / 2].clamp(0.05, 4.0)
        } else {
            1.0
        };
        drop(ratios);

        // 3) per-frame gain from expected echo (delayed reference smeared −2..+6 frames).
        let mut target = vec![1f32; n];
        for (i, t) in target.iter_mut().enumerate() {
            let mut ref_e = 0f32;
            // Delay wanders ±40 ms around the estimate within one call; codec smear
            // and decay add ~80 ms of tail.
            for k in -6i64..=10 {
                let j = i as i64 - delay as i64 - k;
                if j >= 0 && (j as usize) < n {
                    ref_e = ref_e.max(et[j as usize]);
                }
            }
            let expected = ref_e * path_gain;
            if expected > 120.0 * 120.0 {
                let ratio = er[i] / expected.max(1.0);
                // Real callers are ~15× quieter than the echo, so only treat a frame
                // as double-talk when it is far above the expected echo.
                let open = ((ratio - 4.0) / 8.0).clamp(0.0, 1.0);
                *t = ECHO_FLOOR_GAIN + (1.0 - ECHO_FLOOR_GAIN) * open;
            }
        }
        Some(Self { target, delay, path_gain, corr: best })
    }
}

/// The echo suppressor's gain from frame to frame: drops at once, recovers over ~40 ms.
#[derive(Debug, Clone, Copy)]
struct EchoGain {
    cur: f32,
    prev: f32,
}

impl Default for EchoGain {
    fn default() -> Self {
        Self { cur: 1.0, prev: 1.0 }
    }
}

impl EchoGain {
    /// One frame `x` taken toward `target`, appended to `out` as s16le.
    fn frame(&mut self, target: f32, x: &[f32], out: &mut Vec<u8>) {
        self.cur = if target < self.cur {
            target
        } else {
            self.cur + (target - self.cur) * 0.25
        };
        let f = x.len();
        for (s, v) in x.iter().enumerate() {
            let g = self.prev + (self.cur - self.prev) * (s as f32 / f as f32);
            let v = (v * g).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        self.prev = self.cur;
    }
}

/// Echo-only frames are muted outright: the capture floor is digital silence
/// (~1 RMS), so any residual stays intelligible to Whisper and audible after
/// the caller-level boost in [`normalize_caller_s16le`].
const ECHO_FLOOR_GAIN: f32 = 0.0;

/// Bring quiet caller speech up to a comfortable level for the web player and
/// Whisper. Pixel capture delivers the far end at ~100–500 RMS (≈ −40 dBFS) with
/// a ~1 RMS floor, so a fixed per-call gain (no pumping AGC) is clean.
/// Gain = target / 80th-percentile speech-frame RMS, clamped to 1–16×.
pub fn normalize_caller_s16le(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let f = ((sample_rate as usize / 50).max(1)) * 2; // 20 ms frames (bytes)
    let speech: Vec<f32> = pcm
        .chunks(f)
        .filter(|c| c.len() == f)
        .map(pcm_rms_s16le)
        .filter(|r| *r >= 40.0)
        .collect();
    let Some(gain) = caller_gain(speech) else {
        return pcm.to_vec();
    };
    let mut out = Vec::with_capacity(pcm.len());
    for c in pcm.chunks_exact(2) {
        let v = (i16::from_le_bytes([c[0], c[1]]) as f32 * gain)
            .round()
            .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    peak_limit_down_s16le(&mut out, 0.89);
    out
}

/// [`normalize_caller_s16le`]'s gain from the RMS of the caller's 20 ms frames with
/// speech in them; None leaves the track as it is.
fn caller_gain(mut speech: Vec<f32>) -> Option<f32> {
    if speech.len() < 10 {
        return None;
    }
    speech.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p80 = speech[speech.len() * 8 / 10].max(1.0);
    let gain = (3200.0 / p80).clamp(1.0, 16.0);
    (gain >= 1.2).then_some(gain)
}

/// Saturating add of two s16le streams (in-place into `dst`).
#[allow(dead_code)]
fn mix_s16le_add(dst: &mut [u8], src: &[u8]) {
    let n = dst.len().min(src.len()) & !1;
    for i in (0..n).step_by(2) {
        let a = i16::from_le_bytes([dst[i], dst[i + 1]]) as i32;
        let b = i16::from_le_bytes([src[i], src[i + 1]]) as i32;
        let sum = (a + b).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let bytes = sum.to_le_bytes();
        dst[i] = bytes[0];
        dst[i + 1] = bytes[1];
    }
}

/// Scale s16le down so peak ≤ `target_peak` (0..1 of i16::MAX). Never boosts.
fn peak_limit_down_s16le(pcm: &mut [u8], target_peak: f32) -> f32 {
    let n = pcm.len() & !1;
    if n < 2 {
        return 1.0;
    }
    let mut peak = 0i32;
    for i in (0..n).step_by(2) {
        let a = (i16::from_le_bytes([pcm[i], pcm[i + 1]]) as i32).abs();
        if a > peak {
            peak = a;
        }
    }
    if peak < 64 {
        return 1.0;
    }
    let target = target_peak.clamp(0.05, 0.99) * i16::MAX as f32;
    if peak as f32 <= target {
        return 1.0;
    }
    let gain = target / peak as f32;
    for i in (0..n).step_by(2) {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f32 * gain;
        let out = s.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        let b = out.to_le_bytes();
        pcm[i] = b[0];
        pcm[i + 1] = b[1];
    }
    gain
}

/// Peak-normalize s16le mono toward `target_peak` (0..1 of i16::MAX). Returns gain applied.
fn peak_normalize_s16le(pcm: &mut [u8], target_peak: f32) -> f32 {
    let n = pcm.len() & !1;
    if n < 2 {
        return 1.0;
    }
    let mut peak = 0i32;
    for i in (0..n).step_by(2) {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as i32;
        let a = s.abs();
        if a > peak {
            peak = a;
        }
    }
    if peak < 64 {
        // Near-silence — do not amplify noise floor into "speech".
        return 1.0;
    }
    let target = (target_peak.clamp(0.05, 0.95) * i16::MAX as f32) as f32;
    let gain = (target / peak as f32).clamp(1.0, 12.0);
    if (gain - 1.0).abs() < 0.05 {
        return 1.0;
    }
    for i in (0..n).step_by(2) {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f32 * gain;
        let out = s.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        let b = out.to_le_bytes();
        pcm[i] = b[0];
        pcm[i + 1] = b[1];
    }
    gain
}

fn pcm_rms_s16le(pcm: &[u8]) -> f32 {
    let n = (pcm.len() / 2).max(1);
    let mut acc = 0.0f64;
    let mut i = 0;
    while i + 1 < pcm.len() {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f64;
        acc += s * s;
        i += 2;
    }
    (acc / n as f64).sqrt() as f32
}

/// Trim leading inject-beep bleed (loud near-constant tone) then RMS-boost speech.
/// Returns (pcm, trim_ms, gain).
fn prepare_voicemail_pcm(pcm: &[u8], sample_rate: u32) -> (Vec<u8>, u32, f32) {
    let sr = sample_rate.max(1) as usize;
    let win = ((sr / 50) * 2).max(2); // 20 ms
    let max_trim = (sr * 8 / 10) * 2; // up to 800 ms lead trim (bytes)
    let mut off = 0usize;
    while off + win <= pcm.len().min(max_trim + win) {
        let chunk = &pcm[off..off + win];
        let rms = pcm_rms_s16le(chunk);
        let mut peak = 0i32;
        for i in (0..chunk.len()).step_by(2) {
            let s = i16::from_le_bytes([chunk[i], chunk[i + 1]]) as i32;
            peak = peak.max(s.abs());
        }
        // Steady loud tone (beep sidetone) — not speech.
        if rms >= 2500.0 && peak >= 6000 {
            off += win;
            continue;
        }
        break;
    }
    let mut out = pcm[off.min(pcm.len())..].to_vec();
    if out.len() < 2 {
        return (pcm.to_vec(), 0, 1.0);
    }
    // RMS over active windows only — whole-buffer RMS is silence-diluted and
    // over-amplifies noise when the caller spoke briefly (a quick "testing, testing").
    let win = ((sr / 50) * 2).max(2);
    let mut acc = 0.0f64;
    let mut n_win = 0usize;
    let mut i = 0usize;
    while i + win <= out.len() {
        let wrms = pcm_rms_s16le(&out[i..i + win]) as f64;
        if wrms >= 80.0 {
            acc += wrms * wrms;
            n_win += 1;
        }
        i += win;
    }
    let rms = if n_win > 0 {
        (acc / n_win as f64).sqrt() as f32
    } else {
        pcm_rms_s16le(&out)
    };
    let mut gain = 1.0f32;
    if rms >= 40.0 && rms < 2500.0 {
        gain = (1800.0 / rms).clamp(1.0, 14.0);
        if gain > 1.05 {
            for i in (0..out.len()).step_by(2) {
                if i + 1 >= out.len() {
                    break;
                }
                let s = i16::from_le_bytes([out[i], out[i + 1]]) as f32 * gain;
                let v = s.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                let b = v.to_le_bytes();
                out[i] = b[0];
                out[i + 1] = b[1];
            }
        } else {
            gain = 1.0;
        }
    }
    let trim_ms = ((off / 2) * 1000 / sr) as u32;
    (out, trim_ms, gain)
}

/// Absolute normalized correlation of two s16le mono buffers (0..1).
fn pcm_norm_corr_abs(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().min(b.len()) & !1;
    if n < 4 {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    let mut i = 0;
    while i + 1 < n {
        let sa = i16::from_le_bytes([a[i], a[i + 1]]) as f64;
        let sb = i16::from_le_bytes([b[i], b[i + 1]]) as f64;
        dot += sa * sb;
        na += sa * sa;
        nb += sb * sb;
        i += 2;
    }
    if na < 1.0 || nb < 1.0 {
        return 0.0;
    }
    (dot.abs() / (na.sqrt() * nb.sqrt())) as f32
}

/// Cut a wall-clock stream back to `pos`: written audio past it is silenced and
/// the next write lands there.
fn truncate_stream(track: &mut Track, cursor: &mut usize, pos: usize) {
    if *cursor <= pos {
        return;
    }
    track.silence(pos, *cursor);
    *cursor = pos;
}

/// Listen mix for `/calls/`: system PCM plus remote ducked while TTS is loud.
///
/// Inject echo on VOICE_DOWNLINK is not a linear copy of TTS (corr often &lt;0.2),
/// so correlation sidetone cannot stop the old saturating-add mix from clipping.
pub fn build_listen_mix(remote: &[u8], tts: &[u8], sample_rate: u32) -> Vec<u8> {
    build_listen_mix_opts(remote, tts, sample_rate, true)
}

/// [`build_listen_mix`]; `duck = false` for echo-free calls: the caller track
/// holds only the caller, so both sides play at full level like on the line
/// (ducking would also bury them under the background sound in the AI track).
pub fn build_listen_mix_opts(remote: &[u8], tts: &[u8], sample_rate: u32, duck: bool) -> Vec<u8> {
    let n = remote.len().max(tts.len()) & !1;
    if n < 2 {
        return Vec::new();
    }
    let win = ((sample_rate.max(1) as usize / 50) * 2).max(2); // 20 ms
    let mut out = vec![0u8; n];
    let mut i = 0usize;
    while i < n {
        let e = (i + win).min(n);
        let t_slice = if i < tts.len() {
            &tts[i..e.min(tts.len())]
        } else {
            &[]
        };
        let r_slice = if i < remote.len() {
            &remote[i..e.min(remote.len())]
        } else {
            &[]
        };
        mix_window(r_slice, t_slice, duck, &mut out[i..e]);
        i = e;
    }
    peak_limit_down_s16le(&mut out, 0.89);
    out
}

/// One 20 ms window of the listen mix into `out`: the AI (`tts`) plus the caller,
/// the caller ducked while the AI is loud (when `duck`).
fn mix_window(remote: &[u8], tts: &[u8], duck: bool, out: &mut [u8]) {
    let t_rms = if tts.len() >= 4 { pcm_rms_s16le(tts) } else { 0.0 };
    let duck = if duck && t_rms >= 400.0 { 0.12 } else { 1.0 };
    let span = out.len();
    let mut off = 0usize;
    while off + 1 < span {
        let t = if off + 1 < tts.len() {
            i16::from_le_bytes([tts[off], tts[off + 1]]) as i32
        } else {
            0
        };
        let r = if off + 1 < remote.len() {
            i16::from_le_bytes([remote[off], remote[off + 1]]) as i32
        } else {
            0
        };
        let mixed = t + ((r as f32) * duck).round() as i32;
        let v = mixed.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        out[off..off + 2].copy_from_slice(&v.to_le_bytes());
        off += 2;
    }
}

pub struct CallStore {
    root: PathBuf,
    record_enabled: bool,
    record_tts: bool,
    index: Mutex<CallIndex>,
    /// Monotonic snapshot counter: bumped under the index lock for every save.
    index_seq: std::sync::atomic::AtomicU64,
    /// Serializes disk writes; holds the seq of the newest snapshot on disk so an
    /// older snapshot that finishes later never overwrites a newer one.
    index_written: Arc<std::sync::Mutex<u64>>,
    /// Small LRU-ish cache of rebuilt `/listen` WAVs (call id → bytes).
    listen_cache: std::sync::Mutex<Vec<(String, bytes::Bytes)>>,
    /// One write lock per call id for its `_notes.json`: every save, and every
    /// read-modify-write ([`CallStore::update_notes`]), runs under it. Entries nobody
    /// holds are dropped on the next lookup, so the table stays small.
    notes_locks: std::sync::Mutex<std::collections::HashMap<String, Arc<Mutex<()>>>>,
    /// Calls going on now marked an errand's ([`ActiveCall::push_event`]):
    /// their index rows say so only once they end.
    errand_calls: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// One change of an [`AfterCall`] at a time. The calls deleted while the end of
    /// some call was being seen to: nothing more is written of theirs.
    after_calls: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// Since when the ends of calls now being seen to are ([`WrapUp`]).
    wrap_ups: Arc<std::sync::Mutex<Vec<(u64, Instant)>>>,
}

/// What a call that ended had agreed to, on disk from the hang-up until its
/// appointments have their tasks and the owner was told: a start that finds one
/// was stopped in between and sees to it. Not in a backup, and an older Bageo
/// clears it away with the unfinished recordings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AfterCall {
    pub appointment: crate::appointments::Appointment,
    /// The call was read and its appointments stand: only the owner is still to be
    /// told of those in `tasks`.
    #[serde(default)]
    pub read: bool,
    /// Their tasks. None: not made yet, or not all. Not `read`: made at the hang-up,
    /// or because the program was about to end.
    #[serde(default)]
    pub tasks: Option<Vec<String>>,
    /// `read`, and the owner is still to be told of the summary too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<SummaryNotice>,
}

/// The summary of a call as the owner is to be told of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SummaryNotice {
    /// For the owner's channels. Empty: it went out, or none is set.
    #[serde(default)]
    pub body: String,
    /// It was the AI's own call-back with an appointment's answer.
    #[serde(default)]
    pub callback: bool,
    /// For the phone's own app; None: shown, or there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<serde_json::Value>,
    /// How often `body` was sent and no channel took it, or may not have.
    #[serde(default)]
    pub tries: u32,
}

impl SummaryNotice {
    /// Nothing of it is still to be told.
    pub fn is_told(&self) -> bool {
        self.body.is_empty() && self.local.is_none()
    }
}

/// The end of a call is being seen to (summary, tasks, notices) as long as this
/// is held ([`CallStore::wrapping_up`]).
pub struct WrapUp {
    no: u64,
    all: Arc<std::sync::Mutex<Vec<(u64, Instant)>>>,
}

impl Drop for WrapUp {
    fn drop(&mut self) {
        self.all.lock().unwrap_or_else(|e| e.into_inner()).retain(|(no, _)| *no != self.no);
    }
}

/// The end of a call that takes longer than this is stuck: nothing waits for it.
const WRAP_UP_MAX: std::time::Duration = std::time::Duration::from_secs(5 * 60);

const LISTEN_CACHE_MAX: usize = 6;

/// A call is recorded whole: its tracks are spooled to disk as it goes and sealed
/// a piece at a time, so memory does not grow with its length. This limit only
/// guards against a session that never ends: twice the longest stall call.
pub const RECORDING_MAX_SECS: u64 = 12 * 60 * 60;
/// When the call's spool folder cannot be made, its tracks stay in memory and
/// only the first 30 minutes are recorded (as before recordings were spooled).
const RECORDING_MEMORY_MAX_SECS: u64 = 30 * 60;
/// Recording stops (the call goes on) when the disk holding the calls folder has
/// less room than this plus what the call has spooled (the seal writes about that
/// much again before the spool is removed).
const RECORDING_MIN_FREE: u64 = 512 * 1024 * 1024;
/// How often a call being recorded checks the disk.
const DISK_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// A track gathers this much that can no longer change before it is spooled.
const SPOOL_STEP_MS: usize = 5_000;
/// The `_ai` track (the caller while the AI answered) is only read by the
/// post-call Whisper pass, which longer calls skip: they are saved without it
/// (it would repeat most of `_remote`).
pub const AI_TRACK_MAX_MS: u64 = 5 * 60 * 1000;
/// Calls folder subfolder for the recordings of calls in progress, one folder a
/// call. What a crash or power loss left in it is recovered or removed at start.
const SPOOL_DIR: &str = ".recording";
/// The words so far of a call in progress, in its spool folder.
const TRANSCRIPT_FILE: &str = "transcript.txt";
/// Folder of the spool of a call whose end is still to be seen to, `{id}-after`:
/// its [`AfterCall`] and its words.
const AFTER_CALL_DIR: &str = "after";
const AFTER_CALL_FILE: &str = "after_call.json";
/// The mark of a call the program stopped in the middle of.
pub const INTERRUPTED_EVENT: &str = "interrupted";
/// The owner was told of it, or is not to be (it was over a day old).
pub const INTERRUPT_TOLD_EVENT: &str = "interrupted_told";
/// Its notice went to the outside channels (or none is set)…
pub const INTERRUPT_SENT_EVENT: &str = "interrupted_sent";
/// …and to the phone's own app (or there is none to show it). Both: told.
pub const INTERRUPT_SHOWN_EVENT: &str = "interrupted_shown";

/// Too old to tell the owner about.
pub fn over_a_day_old(started_at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(started_at)
        .map(|t| now.signed_duration_since(t) > Duration::days(1))
        .unwrap_or(true)
}

impl CallStore {
    pub fn new(
        root: PathBuf,
        record_enabled: bool,
        record_tts: bool,
    ) -> Arc<Self> {
        if record_enabled {
            if let Err(e) = crate::private_file::create_dir_private(&root) {
                warn!("calls dir create {}: {e}", root.display());
            }
        }
        let mut index = load_index(&root).unwrap_or_default();
        let closed = close_left_live(&mut index.calls, Utc::now());
        remove_unfinished_recordings(&root, &index.calls);
        // Drop rows created by a work-profile twin of the phone app (empty CID copies of
        // real calls); its audio files age out with retention.
        let before = index.calls.len();
        index.calls.retain(|c| !is_twin_serial(&c.serial));
        if index.calls.len() != before {
            info!("dropped {} twin-session call rows", before - index.calls.len());
        }
        if closed || index.calls.len() != before {
            if let Ok(data) = serde_json::to_vec(&index) {
                let _ = write_index_bytes(&root, &data);
            }
        }
        Arc::new(Self {
            root,
            record_enabled,
            record_tts,
            index: Mutex::new(index),
            index_seq: std::sync::atomic::AtomicU64::new(0),
            index_written: Arc::new(std::sync::Mutex::new(0)),
            listen_cache: std::sync::Mutex::new(Vec::new()),
            notes_locks: std::sync::Mutex::new(std::collections::HashMap::new()),
            errand_calls: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
            after_calls: Arc::default(),
            wrap_ups: Arc::default(),
        })
    }

    /// The end of a call is seen to from now on, until this is dropped.
    pub fn wrap_up(&self) -> WrapUp {
        static NO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let no = NO.fetch_add(1, Ordering::Relaxed);
        self.wrap_ups.lock().unwrap_or_else(|e| e.into_inner()).push((no, Instant::now()));
        WrapUp { no, all: self.wrap_ups.clone() }
    }

    /// The end of some call is still being seen to, and not for longer than
    /// [`WRAP_UP_MAX`].
    pub fn wrapping_up(&self) -> bool {
        self.wrapping_up_at(Instant::now())
    }

    fn wrapping_up_at(&self, now: Instant) -> bool {
        self.wrap_ups.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(_, since)| now.saturating_duration_since(*since) < WRAP_UP_MAX)
    }

    /// Change what is kept of the end of call `id` ([`AfterCall`]): `change` gets
    /// what is there and gives what is to be; None: nothing more, it is cleared
    /// away. `words`: the call's transcript, kept with it.
    async fn change_after_call(&self, id: &str, words: Option<String>, change: impl FnOnce(Option<AfterCall>) -> Option<AfterCall> + Send + 'static) {
        if !record_id_ok(id) {
            return;
        }
        let (one, dir, file) = (self.after_calls.clone(), after_dir(&self.root, id), id.to_string());
        let done = tokio::task::spawn_blocking(move || {
            let deleted = one.lock().unwrap_or_else(|e| e.into_inner());
            let was = read_after_call(&dir);
            let kept = match change(was.clone()).filter(|_| !deleted.contains(&file)) {
                Some(new) => {
                    crate::private_file::create_dir_private(&dir)?;
                    if let Some(words) = words {
                        write_transcript(&dir, &words);
                    }
                    if was.as_ref() == Some(&new) {
                        return Ok(());
                    }
                    let path = dir.join(AFTER_CALL_FILE);
                    crate::private_file::write_atomic(&path, &path.with_extension("json.tmp"), &serde_json::to_vec(&new)?)
                }
                None => fs::remove_dir_all(&dir),
            };
            kept.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        })
        .await;
        match done {
            Ok(Ok(())) => {}
            Ok(Err(e)) => warn!("what is left of the end of a call not kept id={id}: {e}"),
            Err(e) => warn!("what is left of the end of a call not kept id={id}: {e}"),
        }
    }

    /// Call `id` is over and its end is still to be seen to: `agreed` is what the
    /// caller had said yes to. Tasks made of all of it already stay noted.
    pub async fn keep_after_call(&self, id: &str, agreed: Option<crate::appointments::Appointment>, words: String) {
        let Some(appointment) = agreed.and_then(|a| a.agreed_only()) else {
            return self.after_call_done(id).await;
        };
        let change = |was: Option<AfterCall>| {
            let had = was.as_ref().map(|w| w.appointment.each()).unwrap_or_default();
            // One said yes to since, or moved since, has no task yet.
            let all_had = appointment.each().iter().all(|a| had.iter().any(|h| h.same_as(a) && (&h.start, &h.end) == (&a.start, &a.end)));
            Some(AfterCall { appointment, read: false, tasks: was.and_then(|w| w.tasks).filter(|_| all_had), notice: None })
        };
        self.change_after_call(id, Some(words), change).await;
    }

    /// Call `id` has these tasks, and is still to be read.
    pub async fn after_call_tasks(&self, id: &str, tasks: Vec<String>) {
        // Nothing is there any more: its end was seen to meanwhile.
        self.change_after_call(id, None, |was| was.map(|w| if w.read { w } else { AfterCall { tasks: Some(tasks), ..w } })).await;
    }

    /// [`Self::after_call_tasks`], and `agreed` is what those are of by now: both at once,
    /// so a start never finds tasks beside what was agreed to before them.
    pub async fn after_call_as_tasked(&self, id: &str, agreed: crate::appointments::Appointment, tasks: Vec<String>) {
        self.change_after_call(id, None, |was| was.map(|w| if w.read { w } else { AfterCall { appointment: agreed, read: false, tasks: Some(tasks), notice: None } })).await;
    }

    /// Call `id` was read and has its tasks; the owner is still to be told of `tasks`.
    pub async fn after_call_read(&self, id: &str, appointment: &crate::appointments::Appointment, tasks: Vec<String>) {
        self.after_call_to_tell(id, appointment, tasks, SummaryNotice::default()).await;
    }

    /// [`Self::after_call_read`], and before those of `notice`.
    pub async fn after_call_to_tell(&self, id: &str, appointment: &crate::appointments::Appointment, tasks: Vec<String>, notice: SummaryNotice) {
        let notice = Some(notice).filter(|n| !n.is_told());
        let new = (!tasks.is_empty() || notice.is_some()).then(|| AfterCall { appointment: appointment.clone(), read: true, tasks: Some(tasks), notice });
        self.change_after_call(id, None, |_| new).await;
    }

    /// The records of `ids` are deleted: what is kept of their ends goes with them,
    /// and is not written again by an end still being seen to.
    async fn forget_after_calls(&self, ids: Vec<String>) {
        let (one, wrap_ups, root) = (self.after_calls.clone(), self.wrap_ups.clone(), self.root.clone());
        let _ = tokio::task::spawn_blocking(move || {
            let mut deleted = one.lock().unwrap_or_else(|e| e.into_inner());
            // The ends of the calls deleted before are over.
            if wrap_ups.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                deleted.clear();
            } else {
                deleted.extend(ids.iter().cloned());
            }
            for id in ids.iter().filter(|id| record_id_ok(id)) {
                if let Err(e) = fs::remove_dir_all(after_dir(&root, id)) {
                    if e.kind() != io::ErrorKind::NotFound {
                        warn!("what is left of the end of a deleted call not removed id={id}: {e}");
                    }
                }
            }
        })
        .await;
    }

    /// Nothing is left to do for call `id`.
    pub async fn after_call_done(&self, id: &str) {
        self.change_after_call(id, None, |_| None).await;
    }

    /// The end of call `id` is still to be read.
    pub async fn still_to_be_read(&self, id: &str) -> bool {
        !id.is_empty() && self.after_calls().await.iter().any(|(c, left, _)| c.id == id && !left.read)
    }

    /// The calls whose end is not seen to yet, with the words of each.
    pub async fn after_calls(&self) -> Vec<(CallRecord, AfterCall, String)> {
        let idx = self.index.lock().await;
        let ids = fs::read_dir(self.root.join(SPOOL_DIR)).into_iter().flatten().flatten().filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.rsplit_once('-').filter(|(_, tail)| *tail == AFTER_CALL_DIR).map(|(id, _)| id.to_string())
        });
        ids.filter_map(|id| {
            let rec = idx.calls.iter().find(|c| c.id == id)?;
            let dir = after_dir(&self.root, &id);
            Some((rec.clone(), read_after_call(&dir)?, fs::read_to_string(dir.join(TRANSCRIPT_FILE)).unwrap_or_default()))
        })
        .collect()
    }

    /// Keep the words of every call going on in its spool folder, so a start
    /// after a crash has them. Not an errand's: its private values stay out.
    /// Under the index lock: a row is not closed between the look and the write.
    pub async fn save_transcripts(&self) {
        let idx = self.index.lock().await;
        for c in idx.calls.iter().filter(|c| (c.status == "ringing" || c.status == "active") && !self.errand_live(&c.id)) {
            let Some(words) = crate::live_text::words(&c.serial, &c.started_at).filter(|w| !w.is_empty()) else {
                continue;
            };
            for dir in spool_dirs(&self.root, &c.id) {
                write_transcript(&dir, &words);
            }
        }
    }

    /// The program is stopping in the middle of `call`: its row, everything
    /// recorded and the words so far go to disk. The next start closes it.
    pub async fn keep_for_restart(&self, mut call: ActiveCall) {
        let words = call.words().filter(|w| !w.is_empty());
        let mut rec = call.to_record(None, None, 0);
        // A time still waiting for their yes is not one the caller agreed to.
        rec.appointment = rec.appointment.and_then(|a| a.agreed_only());
        // Dropping the call removes its spool folder: take it first.
        if let Some(spool) = call.spool.take() {
            for t in [&mut call.remote_mix, &mut call.tts_mix, &mut call.bed_mix] {
                if let Err(e) = t.spool_to(t.len()) {
                    warn!("call spool write failed id={}: {e}", call.id);
                }
            }
            if !rec.events.iter().any(|e| e == crate::errands::ERRAND_EVENT) {
                if let Some(words) = words {
                    write_transcript(&spool.dir, &words);
                }
            }
        }
        let snap = {
            let mut idx = self.index.lock().await;
            let Some(slot) = idx.calls.iter_mut().find(|c| c.id == rec.id) else {
                return;
            };
            rec.summary = slot.summary.take();
            rec.scam_feedback = slot.scam_feedback.take();
            *slot = rec;
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
    }

    /// Interrupted calls with something still to do: a recording to recover or
    /// the owner to tell.
    pub async fn interrupted(&self) -> Vec<CallRecord> {
        let idx = self.index.lock().await;
        let has = |c: &CallRecord, ev: &str| c.events.iter().any(|e| e == ev);
        idx.calls
            .iter()
            .filter(|c| has(c, INTERRUPTED_EVENT) && (!has(c, INTERRUPT_TOLD_EVENT) || !spool_dirs(&self.root, &c.id).is_empty()))
            .cloned()
            .collect()
    }

    /// The call `id`, which the program was stopped in the middle of, had agreed to `appt`:
    /// its end is seen to with that. False: there is no such call to be seen to.
    pub async fn agreed_before_stop(&self, id: &str, appt: &crate::appointments::Appointment) -> bool {
        let snap = {
            let mut idx = self.index.lock().await;
            let has = |c: &CallRecord, ev: &str| c.events.iter().any(|e| e == ev);
            let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id && has(c, INTERRUPTED_EVENT) && !has(c, INTERRUPT_TOLD_EVENT)) else {
                return false;
            };
            let mut all = rec.appointment.take().map(|a| a.each()).unwrap_or_default();
            all.retain(|a| !a.same_as(appt));
            all.push(appt.clone());
            let mut first = all.remove(0);
            first.more = all;
            rec.appointment = Some(first);
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
        true
    }

    /// An event of a call still going on, written into the index now. A hard
    /// stop keeps what was saved; events only in memory do not. Already there:
    /// left as it is.
    pub async fn note_live(&self, id: &str, event: &str) {
        let snap = {
            let mut idx = self.index.lock().await;
            let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id) else {
                return;
            };
            if rec.events.iter().any(|e| e == event) {
                return;
            }
            rec.events.push(event.to_string());
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
    }

    /// The notice of the interrupted call `id` got one of its two ways
    /// (`INTERRUPT_SENT_EVENT`, `INTERRUPT_SHOWN_EVENT`).
    pub async fn mark_interrupt(&self, id: &str, way: &str) {
        let snap = {
            let mut idx = self.index.lock().await;
            let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id) else {
                return;
            };
            rec.events.push(way.to_string());
            if [INTERRUPT_SENT_EVENT, INTERRUPT_SHOWN_EVENT].iter().all(|w| rec.events.iter().any(|e| e == w)) {
                rec.events.push(INTERRUPT_TOLD_EVENT.to_string());
            }
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
    }

    /// Seal what the spool folder of the interrupted call `id` holds into its
    /// recording, remove the folder and hand back the words kept there. A
    /// recording that cannot be sealed goes with the folder.
    pub async fn recover_recording(&self, id: &str) -> Option<String> {
        let rec = self.get(id).await?;
        let dirs = spool_dirs(&self.root, id);
        let size = |d: &PathBuf| fs::metadata(d.join("remote.pcm")).map_or(0, |m| m.len());
        let dir = dirs.iter().max_by_key(|d| size(d))?.clone();
        let words = fs::read_to_string(dir.join(TRANSCRIPT_FILE)).ok();
        let date_dir = record_date_dir(&rec)?;
        if rec.audio_path.is_none() && rec.sample_rate > 0 {
            let mut call = self.new_active(
                &rec.id,
                &rec.started_at,
                date_dir,
                &rec.serial,
                &rec.caller_id,
                rec.sample_rate,
                "ended",
                Vec::new(),
            );
            call.remove_spool();
            let track = |name: &str| {
                let path = dir.join(name);
                let flushed = fs::metadata(&path).map_or(0, |m| m.len() as usize) & !1;
                Track { flushed, path: Some(path), ..Track::default() }
            };
            (call.remote_mix, call.tts_mix, call.bed_mix) = (track("remote.pcm"), track("tts.pcm"), track("bed.pcm"));
            call.echo_free = rec.echo_free.or_else(|| dir.join("echo_free").exists().then_some(true));
            call.spool = Some(Spool { dir: dir.clone(), root: self.root.clone(), bytes: 0, checked: None, off: true });
            let root = self.root.clone();
            let sealed = tokio::task::spawn_blocking(move || {
                let end = call.remote_mix.len().max(call.tts_mix.len()).max(call.bed_mix.len());
                let plan = call.seal_plan(end);
                let ok = call.seal_files(&root, &plan);
                (ok, plan, call.tts_mix.len(), call.echo_free)
            })
            .await;
            match sealed {
                Ok((ok, plan, tts_bytes, echo_free)) if !ok.is_empty() => {
                    let snap = {
                        let mut idx = self.index.lock().await;
                        if let Some(slot) = idx.calls.iter_mut().find(|c| c.id == id) {
                            let pick = |k: &str| ok.iter().find(|(kind, _)| *kind == k).map(|(_, r)| r.clone());
                            slot.audio_path = pick("mix");
                            slot.tts_audio_path = pick("tts");
                            slot.remote_audio_path = pick("remote");
                            slot.duration_ms = plan.remote as u64 * 500 / u64::from(plan.sample_rate);
                            slot.ended_at = DateTime::parse_from_rfc3339(&slot.started_at).ok().map(|t| {
                                (t.with_timezone(&Utc) + Duration::milliseconds(slot.duration_ms as i64))
                                    .to_rfc3339_opts(SecondsFormat::Secs, true)
                            });
                            slot.uplink_bytes = plan.remote as u64;
                            slot.tts_bytes = tts_bytes as u64;
                            slot.echo_free = echo_free;
                            self.snapshot_index(&idx)
                        } else {
                            None
                        }
                    };
                    if snap.is_none() {
                        // Deleted while it was sealed.
                        for (_, rel) in &ok {
                            remove_record_file(&self.root, rel);
                        }
                    }
                    self.write_index_snapshot(snap).await;
                    info!("interrupted call recording recovered id={id}");
                }
                Ok(_) => warn!("interrupted call has no recording to recover id={id}"),
                Err(e) => warn!("interrupted call recording recovery failed id={id}: {e}"),
            }
        }
        for d in spool_dirs(&self.root, id) {
            if let Err(e) = fs::remove_dir_all(&d) {
                if e.kind() != io::ErrorKind::NotFound {
                    warn!("call spool remove failed id={id}: {e}");
                }
            }
        }
        words
    }

    /// Call `id`, going on now, was marked an errand's ([`ActiveCall::push_event`]).
    pub fn errand_live(&self, id: &str) -> bool {
        self.errand_calls.lock().unwrap_or_else(|e| e.into_inner()).contains(id)
    }

    /// Serialize the index while the caller still holds the lock (cheap, in-memory),
    /// then write it on a blocking thread so the call/UI path never waits on disk.
    fn snapshot_index(&self, idx: &CallIndex) -> Option<(u64, Vec<u8>)> {
        let seq = self
            .index_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        match serde_json::to_vec(idx) {
            Ok(data) => Some((seq, data)),
            Err(e) => {
                warn!("index serialize failed: {e:#}");
                None
            }
        }
    }

    async fn write_index_snapshot(&self, snap: Option<(u64, Vec<u8>)>) {
        let Some((seq, data)) = snap else { return };
        let root = self.root.clone();
        let written = self.index_written.clone();
        let res = tokio::task::spawn_blocking(move || {
            let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
            if *last >= seq {
                return Ok(()); // a newer snapshot already landed
            }
            write_index_bytes(&root, &data)?;
            *last = seq;
            Ok::<(), anyhow::Error>(())
        })
        .await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => warn!("save index: {e:#}"),
            Err(e) => warn!("save index task: {e}"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Add call records of a backup this store does not have (by id); the
    /// ones it has stay as they are. A row still ringing or active in the
    /// backup is over here. How many were added.
    pub async fn merge_records(&self, records: Vec<CallRecord>) -> usize {
        let (added, snap) = {
            let mut idx = self.index.lock().await;
            let mut have: std::collections::HashSet<String> = idx.calls.iter().map(|c| c.id.clone()).collect();
            let mut added = 0;
            for mut r in records {
                if !record_id_ok(&r.id) || is_twin_serial(&r.serial) || !have.insert(r.id.clone()) {
                    continue;
                }
                if r.status == "ringing" || r.status == "active" {
                    r.status = "ended".to_string();
                }
                idx.calls.push(r);
                added += 1;
            }
            if added == 0 {
                return 0;
            }
            idx.calls.sort_by(|a, b| b.started_at.cmp(&a.started_at));
            (added, self.snapshot_index(&idx))
        };
        self.write_index_snapshot(snap).await;
        added
    }

    /// Remove the calls older than retention_days (the setting as it is now):
    /// their rows and every file they have.
    ///
    /// Date directories are also pruned so orphaned WAV/PCM files cannot bypass the
    /// index-based cleanup. Only strict `YYYY-MM-DD` children of the calls root are
    /// eligible for directory removal. With recording off nothing new is
    /// written, but the calls kept while it was on still go when they are old.
    pub async fn purge_expired(&self, retention_days: u32) {
        let retention_days = retention_days.clamp(1, 3650);
        let cutoff = Utc::now() - Duration::days(i64::from(retention_days));
        let cutoff_date = cutoff.date_naive();
        let mut expired = Vec::new();
        let mut changed = false;
        let snap = {
            let mut idx = self.index.lock().await;
            idx.calls.retain(|record| {
                let is_expired = DateTime::parse_from_rfc3339(&record.started_at)
                    .map(|dt| dt.with_timezone(&Utc) < cutoff)
                    .unwrap_or(false);
                if is_expired {
                    expired.push(record.clone());
                    changed = true;
                    false
                } else {
                    true
                }
            });
            if changed {
                self.snapshot_index(&idx)
            } else {
                None
            }
        };
        self.write_index_snapshot(snap).await;
        if changed {
            self.forget_after_calls(expired.iter().map(|c| c.id.clone()).collect()).await;
        }

        let expired_count = expired.len();
        let root = self.root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for record in &expired {
                for rel in [
                    record.audio_path.as_deref(),
                    record.tts_audio_path.as_deref(),
                    record.remote_audio_path.as_deref(),
                    record.ai_audio_path.as_deref(),
                    record.voicemail_path.as_deref(),
                ]
                .into_iter()
                .flatten()
                {
                    remove_record_file(&root, rel);
                }
            }
            prune_expired_date_dirs(&root, cutoff_date);
        })
        .await;
        if changed {
            info!(
                "expired call data purged records={} retention_days={}",
                expired_count, retention_days
            );
        }
    }

    pub async fn start(
        &self,
        serial: &str,
        caller_id: &str,
        sample_rate: u32,
        initial_status: &str,
    ) -> Option<ActiveCall> {
        if !self.record_enabled {
            return None;
        }
        let id = Uuid::new_v4().to_string();
        let started_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        let date_dir = Utc::now().format("%Y-%m-%d").to_string();
        let dir = self.root.join(&date_dir);
        if let Err(e) = crate::private_file::create_dir_private(&dir) {
            warn!("calls date dir {}: {e}", dir.display());
            return None;
        }
        let call = self.new_active(
            &id,
            &started_at,
            date_dir,
            serial,
            caller_id,
            sample_rate,
            initial_status,
            vec![initial_status.to_string()],
        );
        let draft = call.to_record(None, None, 0);
        let snap = {
            let mut idx = self.index.lock().await;
            idx.calls.insert(0, draft);
            self.snapshot_index(&idx)
        };
        // Index write is off the hot path: the record is already visible in memory
        // for /live and /list; disk persistence follows on a blocking thread.
        let store_root = self.root.clone();
        let written = self.index_written.clone();
        if let Some((seq, data)) = snap {
            tokio::task::spawn_blocking(move || {
                let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
                if *last < seq {
                    if let Err(e) = write_index_bytes(&store_root, &data) {
                        warn!("save index (start): {e:#}");
                    } else {
                        *last = seq;
                    }
                }
            });
        }
        info!(
            "call record start id={id} serial={serial} caller={} status={initial_status} continuous_mix=true remote_track=true",
            crate::urgent_call::masked(caller_id)
        );
        Some(call)
    }

    /// A call record finalized moments ago taken up again by the same call: a
    /// blocked number declined while it rang and then picked up anyway by a phone
    /// app that cannot decline. One record for the call; `drop_events` are the
    /// marks of the first ending. None when recording is off, the record is
    /// unknown or still in progress.
    pub async fn resume(&self, id: &str, drop_events: &[&str]) -> Option<ActiveCall> {
        if !self.record_enabled {
            return None;
        }
        let (call, snap) = {
            let mut idx = self.index.lock().await;
            let rec = idx.calls.iter_mut().find(|c| c.id == id)?;
            if rec.ended_at.is_none() {
                return None;
            }
            let date_dir = record_date_dir(rec)
                .unwrap_or_else(|| Utc::now().format("%Y-%m-%d").to_string());
            let events: Vec<String> = rec
                .events
                .iter()
                .filter(|e| !drop_events.contains(&e.as_str()))
                .cloned()
                .collect();
            let mut call = self.new_active(
                &rec.id,
                &rec.started_at,
                date_dir,
                &rec.serial,
                &rec.caller_id,
                rec.sample_rate,
                "active",
                events,
            );
            call.set_sim(rec.sim_country.clone(), rec.sim_sub_id);
            if rec.phone_model.is_some() {
                call.phone_model = rec.phone_model.clone();
            }
            call.scam = rec.scam.clone();
            call.went_on = rec.went_on;
            // In progress again (the call list and /live show it so).
            rec.status = "active".to_string();
            rec.ended_at = None;
            rec.events = call.events.clone();
            (call, self.snapshot_index(&idx))
        };
        self.write_index_snapshot(snap).await;
        info!("call record resumed id={id} serial={}", call.serial);
        Some(call)
    }

    /// A fresh in-memory call (nothing written yet).
    #[allow(clippy::too_many_arguments)]
    fn new_active(
        &self,
        id: &str,
        started_at: &str,
        date_dir: String,
        serial: &str,
        caller_id: &str,
        sample_rate: u32,
        status: &str,
        events: Vec<String>,
    ) -> ActiveCall {
        let dir = self.root.join(&date_dir);
        let pcm_path = dir.join(format!("{id}.pcm"));
        let tts_pcm_path = dir.join(format!("{id}_tts.pcm"));
        // Its own folder: a call resumed under the same id never meets the old one's files.
        let spool_dir = self
            .root
            .join(SPOOL_DIR)
            .join(format!("{id}-{}", &Uuid::new_v4().simple().to_string()[..8]));
        let spool = match crate::private_file::create_dir_private(&spool_dir) {
            Ok(()) => Some(Spool { dir: spool_dir, root: self.root.clone(), bytes: 0, checked: None, off: false }),
            Err(e) => {
                warn!("call spool folder {}: {e}; recording the first 30 minutes in memory", spool_dir.display());
                None
            }
        };
        let track = |name: &str| match &spool {
            Some(s) => Track::spooled(s.dir.join(name)),
            None => Track::default(),
        };
        let (remote_mix, tts_mix, bed_mix) = (track("remote.pcm"), track("tts.pcm"), track("bed.pcm"));
        let max_secs = if spool.is_some() { RECORDING_MAX_SECS } else { RECORDING_MEMORY_MAX_SECS };
        let mix_bytes_cap = u64::from(sample_rate) * 2 * max_secs;
        ActiveCall {
            id: id.to_string(),
            started_at: started_at.to_string(),
            started_instant: Instant::now(),
            serial: serial.to_string(),
            caller_id: caller_id.to_string(),
            status: status.to_string(),
            sample_rate,
            date_dir,
            tts_mix,
            remote_mix,
            ai_seg_bytes: 0,
            ai_segment_active: false,
            ai_seg_start: None,
            ai_seg_end: None,
            uplink_bytes: 0,
            tts_bytes: 0,
            mix_bytes_cap,
            spool,
            events,
            record_tts: self.record_tts,
            tts_outbound_active: false,
            last_tts_tail: Vec::new(),
            echo_probe: Vec::new(),
            echo_free: None,
            echo_check_frames: 0,
            echo_check_max_ratio: 0.0,
            barge_in: Arc::new(AtomicBool::new(false)),
            barge_in_allowed: false,
            remote_write: 0,
            tts_write: 0,
            last_tts_at: 0,
            said_clock: crate::said_at::Clock::new(sample_rate),
            said_clock_shared: false,
            recent_out: RecentOut::default(),
            bed_mix,
            bed_write: 0,
            pcm_path,
            tts_pcm_path,
            voicemail_rel: None,
            vm_duration_ms: 0,
            reply_method: None,
            reply_contact: None,
            contact_verified: false,
            appointments: None,
            sim_country: None,
            sim_sub_id: None,
            phone_model: crate::notify::device_model(&crate::canonical_device_serial(serial)).or_else(|| crate::notify::device_model(serial)),
            scam: None,
            ended_by: None,
            went_on: false,
            said: None,
            left: None,
            snap: crate::call_snap::for_this_call(),
            errand_calls: self.errand_calls.clone(),
        }
    }

    pub async fn finalize(&self, mut call: ActiveCall, final_status: &str) -> CallRecord {
        // The call's live label is for a call still going on (every kind of
        // Bageo, and every way a call ends, passes here).
        crate::live_feed::forget(&call.id);
        call.push_event(final_status);
        call.status = final_status.to_string();
        if let Some((n, gated, p50, p90)) = call.echo_probe_summary() {
            // Uplink vs our loudest recent 10 ms while AI audio was in the gate
            // window. ~0 dB = echo at full level; caller passes above ~+7 dB.
            info!(
                "echo probe id={} serial={} frames={n} gated={gated} up_vs_ref_db p50={p50:.1} p90={p90:.1}",
                call.id, call.serial
            );
        }

        let duration_ms = call.started_instant.elapsed().as_millis() as u64;
        let ended_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

        // DTMF-1 AI segment only (caller speech while AI was live).
        call.ai_segment_active = false;
        let sr = call.sample_rate;
        let root = self.root.clone();
        let call_id = call.id.clone();
        let fallback_record = call.to_record(Some(ended_at.clone()), None, duration_ms);
        // Before the seal, which may take a while: from the hang-up on, a stop does
        // not lose what the caller agreed to.
        if fallback_record.appointment.is_some() && !fallback_record.events.iter().any(|e| e == crate::errands::ERRAND_EVENT) {
            let words = call.words().unwrap_or_default();
            self.keep_after_call(&call.id, fallback_record.appointment.clone(), words).await;
        }

        // Seal the timeline (echo suppression, normalization, mix, peak limiting)
        // and write every track inside one blocking task so the device WS loop
        // never stalls on CPU work or disk IO.
        let (mut final_record, raw_mix_secs) = match tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let mut plan = call.seal_plan(call.elapsed_bytes());
            if duration_ms > AI_TRACK_MAX_MS {
                plan.ai = None;
            }
            let raw_mix_secs = (plan.mix as f64 / 2.0) / f64::from(sr.max(1));
            let ok = call.seal_files(&root, &plan);
            if let Some((a, b)) = plan.ai {
                if ok.iter().any(|(k, _)| *k == "ai") {
                    info!("ai segment flac id={call_id} bytes={}", b - a);
                }
            }
            info!(
                "call recording sealed id={call_id} secs={raw_mix_secs:.1} files={} took_ms={}",
                ok.len(),
                started.elapsed().as_millis()
            );
            call.remove_spool();
            for p in [call.pcm_path.clone(), call.tts_pcm_path.clone()] {
                let _ = fs::remove_file(p);
            }
            let pick = |k: &str| ok.iter().find(|(kind, _)| *kind == k).map(|(_, r)| r.clone());
            let mut rec = call.to_record(Some(ended_at), pick("mix"), duration_ms);
            rec.tts_audio_path = pick("tts");
            rec.remote_audio_path = pick("remote");
            rec.ai_audio_path = pick("ai");
            (rec, raw_mix_secs)
        })
        .await
        {
            Ok(pair) => pair,
            Err(e) => {
                warn!("wav write task failed: {e}");
                (fallback_record, 0.0)
            }
        };
        final_record.status = final_status.to_string();

        let snap = {
            let mut idx = self.index.lock().await;
            if let Some(slot) = idx.calls.iter_mut().find(|c| c.id == final_record.id) {
                // A late re-finalize must not wipe a summary or scam_feedback already written.
                if final_record.summary.is_none() {
                    final_record.summary = slot.summary.take();
                }
                if final_record.scam_feedback.is_none() {
                    final_record.scam_feedback = slot.scam_feedback.take();
                }
                if final_record.ended_by.is_none() {
                    final_record.ended_by = slot.ended_by.take();
                    final_record.ended_why = slot.ended_why.take();
                }
                if final_record.phone_model.is_none() {
                    final_record.phone_model = slot.phone_model.take();
                }
                *slot = final_record.clone();
            } else {
                idx.calls.insert(0, final_record.clone());
            }
            idx.calls.sort_by(|a, b| b.started_at.cmp(&a.started_at));
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
        // The words written while the seal removed the folder.
        for dir in spool_dirs(&self.root, &final_record.id) {
            let _ = fs::remove_file(dir.join(TRANSCRIPT_FILE));
            let _ = fs::remove_file(dir.join(format!("{TRANSCRIPT_FILE}.tmp")));
            let _ = fs::remove_dir(dir);
        }
        // Its row now says so itself.
        self.errand_calls.lock().unwrap_or_else(|e| e.into_inner()).remove(&final_record.id);
        let mix_secs = if final_record.audio_path.is_some() {
            raw_mix_secs
        } else {
            0.0
        };
        info!(
            "call record end id={} serial={} caller={} dur_ms={} mix_s={:.1} uplink={} tts={} audio={:?} remote={:?}",
            final_record.id,
            final_record.serial,
            crate::urgent_call::masked(&final_record.caller_id),
            final_record.duration_ms,
            mix_secs,
            final_record.uplink_bytes,
            final_record.tts_bytes,
            final_record.audio_path,
            final_record.remote_audio_path
        );
        final_record
    }

    pub async fn list(&self) -> Vec<CallRecord> {
        let idx = self.index.lock().await;
        idx.calls.clone()
    }

    /// Filter + paginate call history. `transcript_by_call` is optional (call_id → text)
    /// so `/api/list?q=` can search voicemail transcripts from TaskStore.
    pub async fn list_filtered(
        &self,
        filter: &CallListFilter,
        transcript_by_call: Option<&std::collections::HashMap<String, String>>,
    ) -> CallListPage {
        let idx = self.index.lock().await;
        let mut matched: Vec<CallRecord> = idx
            .calls
            .iter()
            .filter(|c| call_matches(c, filter, transcript_by_call))
            .cloned()
            .collect();
        // Stable newest-first: started_at DESC, then id DESC (documented as sort=started_at_desc).
        matched.sort_by(|a, b| {
            b.started_at
                .cmp(&a.started_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        let total = matched.len();
        let offset = filter.offset.unwrap_or(0).min(total);
        let end = match filter.limit {
            Some(lim) => (offset + lim).min(total),
            None => total,
        };
        let calls = if offset >= total {
            Vec::new()
        } else {
            matched[offset..end].to_vec()
        };
        CallListPage {
            calls,
            total,
            limit: filter.limit,
            offset: filter.offset.unwrap_or(0),
        }
    }

    /// Summary counts for the calls toolbar (today = the machine's calendar day).
    pub async fn stats(&self) -> CallStats {
        let idx = self.index.lock().await;
        let tw = |dt: DateTime<Utc>| dt.with_timezone(&chrono::Local).date_naive();
        let today_tw = tw(Utc::now());
        let mut today = 0usize;
        let mut voicemails = 0usize;
        let mut blocked = 0usize;
        let mut total = 0usize;
        for c in idx.calls.iter().filter(|c| !is_twin_serial(&c.serial)) {
            total += 1;
            let is_today = DateTime::parse_from_rfc3339(&c.started_at)
                .map(|d| tw(d.with_timezone(&Utc)) == today_tw)
                .unwrap_or(false);
            if is_today {
                today += 1;
            }
            if c.voicemail_path.is_some() {
                voicemails += 1;
            }
            // Calls from blocked numbers (and the older spam status).
            if c.status == "blocked_spam" || c.events.iter().any(|e| e == "reject_list") {
                blocked += 1;
            }
        }
        CallStats {
            total,
            today,
            voicemails,
            blocked,
        }
    }

    pub async fn get(&self, id: &str) -> Option<CallRecord> {
        let idx = self.index.lock().await;
        idx.calls.iter().find(|c| c.id == id).cloned()
    }

    /// The judgement so far, on a call that is still ringing or active. Memory
    /// only: the finished record is written when the call ends, and this must
    /// not stall the call on disk. False when that live record is not in the index yet.
    pub async fn set_live_scam(&self, id: &str, judged: &ScamJudgement) -> bool {
        let mut idx = self.index.lock().await;
        let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        let st = rec.status.as_str();
        if st != "ringing" && st != "active" {
            return false;
        }
        rec.scam = Some(judged.clone());
        true
    }

    /// The owner's mark for a call (`scam` / `sales` / `safe`): the record after
    /// it, or None when the call is unknown.
    pub async fn set_scam_feedback(&self, id: &str, verdict: &str) -> Option<CallRecord> {
        let (rec, snap) = {
            let mut idx = self.index.lock().await;
            let rec = idx.calls.iter_mut().find(|c| c.id == id)?;
            rec.scam_feedback = Some(verdict.to_string());
            let rec = rec.clone();
            (rec, self.snapshot_index(&idx))
        };
        self.write_index_snapshot(snap).await;
        Some(rec)
    }

    /// A way to reach the caller found after the call (a number they said to call
    /// back on): `method` `phone` / `email`. A record that already has one keeps it.
    pub async fn set_reply_contact(&self, id: &str, method: &str, contact: &str) -> bool {
        let contact = contact.trim();
        if contact.is_empty() {
            return false;
        }
        let snap = {
            let mut idx = self.index.lock().await;
            let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id) else {
                return false;
            };
            if rec.reply_contact.as_deref().is_some_and(|c| !c.trim().is_empty()) {
                return false;
            }
            rec.reply_method = Some(method.to_string());
            rec.reply_contact = Some(contact.to_string());
            rec.contact_verified = false;
            self.snapshot_index(&idx)
        };
        self.write_index_snapshot(snap).await;
        true
    }

    /// Store the post-call notes: short summary on the index row (list / notification),
    /// everything else in `{date}/{id}_notes.json` (purged with the date dir).
    pub async fn save_notes(&self, id: &str, notes: &CallNotes) -> Result<()> {
        let lock = self.notes_lock(id);
        let _guard = lock.lock().await;
        self.save_notes_locked(id, notes).await
    }

    /// The write lock of one call's notes. Locks no one else holds are dropped here
    /// (a clone is only handed out under the table lock, so a held lock stays).
    fn notes_lock(&self, id: &str) -> Arc<Mutex<()>> {
        let mut table = self.notes_locks.lock().unwrap_or_else(|e| e.into_inner());
        table.retain(|key, lock| key == id || Arc::strong_count(lock) > 1);
        table.entry(id.to_string()).or_default().clone()
    }

    /// Change a call's saved notes as one step: `change` gets the notes as they are on
    /// disk now and returns whether it changed them. Updates of the same call never
    /// overwrite each other. `Ok(false)`: no notes saved yet, or nothing changed.
    pub async fn update_notes(
        &self,
        id: &str,
        change: impl FnOnce(&mut CallNotes) -> bool,
    ) -> Result<bool> {
        let lock = self.notes_lock(id);
        let _guard = lock.lock().await;
        let Some(mut notes) = self.load_notes(id).await else {
            return Ok(false);
        };
        if !change(&mut notes) {
            return Ok(false);
        }
        self.save_notes_locked(id, &notes).await?;
        Ok(true)
    }

    async fn save_notes_locked(&self, id: &str, notes: &CallNotes) -> Result<()> {
        if !record_id_ok(id) {
            anyhow::bail!("call id is no file name");
        }
        let (snap, dir) = {
            let mut idx = self.index.lock().await;
            let Some(rec) = idx.calls.iter_mut().find(|c| c.id == id) else {
                anyhow::bail!("call {id} not in index");
            };
            rec.summary = Some(notes.summary.clone());
            let dir = record_date_dir(rec);
            (self.snapshot_index(&idx), dir)
        };
        self.write_index_snapshot(snap).await;
        let dir = dir.with_context(|| format!("no date dir for call {id}"))?;
        let dir_path = self.root.join(dir);
        let path = dir_path.join(format!("{id}_notes.json"));
        let tmp = dir_path.join(format!("{id}_notes.json.tmp"));
        let data = serde_json::to_vec(notes)?;
        tokio::task::spawn_blocking(move || {
            crate::private_file::write_atomic(&path, &tmp, &data)
                .with_context(|| format!("write {}", path.display()))
        })
        .await??;
        Ok(())
    }

    pub async fn load_notes(&self, id: &str) -> Option<CallNotes> {
        let rec = self.get(id).await?;
        let path = record_path(&self.root, &format!("{}/{id}_notes.json", record_date_dir(&rec)?))?;
        let data = tokio::task::spawn_blocking(move || fs::read(path)).await.ok()?.ok()?;
        serde_json::from_slice(&data).ok()
    }

    /// Add what finished after the notes were first saved: a calendar suggestion
    /// (kept only if the notes have none yet) and the dialogue translations (kept
    /// only if there is any). Everything else in the notes is read back from disk as
    /// it is now, so a write made meanwhile stays. `Ok(false)`: nothing to add or no
    /// notes saved yet.
    pub async fn add_late_notes(
        &self,
        id: &str,
        calendar: Option<crate::calendar::Event>,
        translations: Vec<Option<String>>,
    ) -> Result<bool> {
        self.update_notes(id, |notes| {
            let mut changed = false;
            if notes.calendar.is_none() {
                if let Some(ev) = calendar {
                    notes.calendar = Some(ev);
                    changed = true;
                }
            }
            if translations.iter().any(|t| t.is_some()) {
                notes.dialogue_translations = translations;
                changed = true;
            }
            // Dialogue is not rewritten here. The masked copy was saved when the
            // call ended, before the errand cleared its values; recomputing now
            // would find nothing left to match.
            changed
        })
        .await
    }

    /// In-progress sessions still open in the index (`ringing` / `active`).
    pub async fn live_calls(&self) -> Vec<CallRecord> {
        let idx = self.index.lock().await;
        idx.calls
            .iter()
            .filter(|c| {
                let st = c.status.as_str();
                (st == "ringing" || st == "active") && !is_twin_serial(&c.serial)
            })
            .cloned()
            .collect()
    }

    /// Best-effort synchronous count of live calls for JNI status snapshots.
    pub fn live_calls_count_try(&self) -> usize {
        self.index
            .try_lock()
            .map(|idx| {
                idx.calls
                    .iter()
                    .filter(|c| {
                        let st = c.status.as_str();
                        (st == "ringing" || st == "active") && !is_twin_serial(&c.serial)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    /// Delete a single finished call record, its WAV files, and its `_notes.json`.
    /// Returns `Err("call_in_progress")` if the call is still `ringing` or `active`,
    /// `Ok(false)` if not found, and `Ok(true)` when deleted.
    pub async fn delete_call(&self, id: &str) -> std::result::Result<bool, &'static str> {
        let (removed, snap) = {
            let mut idx = self.index.lock().await;
            let Some(pos) = idx.calls.iter().position(|c| c.id == id) else {
                return Ok(false);
            };
            let st = idx.calls[pos].status.as_str();
            if st == "ringing" || st == "active" {
                return Err("call_in_progress");
            }
            let rec = idx.calls.remove(pos);
            let snap = self.snapshot_index(&idx);
            (rec, snap)
        };
        {
            let remote_key = format!("{id}:remote");
            let mut cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|(k, _)| k != id && k != &remote_key);
        }
        self.write_index_snapshot(snap).await;
        let root = self.root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            remove_record_artifacts(&root, &removed);
        })
        .await;
        self.forget_after_calls(vec![id.to_string()]).await;
        info!(call_id = id, "call record deleted");
        Ok(true)
    }

    /// Delete all finished call records (preserving any `ringing` / `active` call),
    /// their WAV files, and their `_notes.json`. Returns `(deleted_count, deleted_ids)`.
    pub async fn delete_all_finished(&self) -> (usize, std::collections::HashSet<String>) {
        let (removed, snap) = {
            let mut idx = self.index.lock().await;
            let mut removed = Vec::new();
            idx.calls.retain(|c| {
                let st = c.status.as_str();
                if st == "ringing" || st == "active" {
                    true
                } else {
                    removed.push(c.clone());
                    false
                }
            });
            if removed.is_empty() {
                return (0, std::collections::HashSet::new());
            }
            let snap = self.snapshot_index(&idx);
            (removed, snap)
        };
        let ids: std::collections::HashSet<String> =
            removed.iter().map(|c| c.id.clone()).collect();
        {
            let mut cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|(k, _)| {
                let base = k.strip_suffix(":remote").unwrap_or(k.as_str());
                !ids.contains(base)
            });
        }
        self.write_index_snapshot(snap).await;
        let count = removed.len();
        let root = self.root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for rec in &removed {
                remove_record_artifacts(&root, rec);
            }
        })
        .await;
        self.forget_after_calls(ids.iter().cloned().collect()).await;
        info!(deleted = count, "finished call records cleared");
        (count, ids)
    }

    pub fn audio_abs(&self, rel: &str) -> Option<PathBuf> {
        let p = record_path(&self.root, rel)?;
        if p.is_file() {
            Some(p)
        } else {
            None
        }
    }

    fn read_wav_pcm(&self, rel: &str) -> Option<(Vec<u8>, u32, u16)> {
        let path = self.audio_abs(rel)?;
        let bytes = fs::read(&path).ok()?;
        parse_wav_pcm(&bytes)
    }

    /// Cached `listen_wav` for finished calls (blocking; call from `spawn_blocking`).
    /// Re-mixing a 10-minute call costs ~40 MB of reads + CPU; browsers re-request
    /// on every seek/replay, so keep the last few results in memory.
    pub fn listen_wav_cached(&self, rec: &CallRecord) -> Option<bytes::Bytes> {
        let cacheable = rec.ended_at.is_some();
        if cacheable {
            let cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, v)) = cache.iter().find(|(id, _)| *id == rec.id) {
                return Some(v.clone());
            }
        }
        let wav = bytes::Bytes::from(self.listen_wav(rec)?);
        if cacheable {
            let mut cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|(id, _)| *id != rec.id);
            cache.insert(0, (rec.id.clone(), wav.clone()));
            cache.truncate(LISTEN_CACHE_MAX);
        }
        Some(wav)
    }

    /// Echo-cleaned caller track for `/api/audio/{id}/remote` (blocking; cached).
    /// Calls recorded before the suppressor still have raw echo in `_remote.wav`.
    pub fn remote_clean_cached(&self, rec: &CallRecord) -> Option<bytes::Bytes> {
        let key = format!("{}:remote", rec.id);
        let cacheable = rec.ended_at.is_some();
        if cacheable {
            let cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, v)) = cache.iter().find(|(id, _)| *id == key) {
                return Some(v.clone());
            }
        }
        let (r, sr, _) = rec
            .remote_audio_path
            .as_deref()
            .and_then(|rel| self.read_wav_pcm(rel))?;
        let tts = if rec.echo_free == Some(true) {
            None
        } else {
            rec.tts_audio_path
                .as_deref()
                .and_then(|rel| self.read_wav_pcm(rel))
        };
        let cleaned = match tts {
            Some((t, _, _)) => suppress_echo_s16le(&r, &t, sr.max(1)),
            None => r,
        };
        let cleaned = normalize_caller_s16le(&cleaned, sr.max(1));
        let wav = bytes::Bytes::from(wav_from_pcm(&cleaned, sr.max(1), 1));
        if cacheable {
            let mut cache = self.listen_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|(id, _)| *id != key);
            cache.insert(0, (key, wav.clone()));
            cache.truncate(LISTEN_CACHE_MAX);
        }
        Some(wav)
    }

    /// On-the-fly listen WAV for `/calls/` (ducked mix, peak-limited down only).
    ///
    /// Rebuilds from `_remote` + `_tts` so **old** additive-clip mix files still
    /// play cleanly on the page. Live telephony path is not involved.
    pub fn listen_wav(&self, rec: &CallRecord) -> Option<Vec<u8>> {
        let remote = rec
            .remote_audio_path
            .as_deref()
            .and_then(|rel| self.read_wav_pcm(rel));
        let tts = rec
            .tts_audio_path
            .as_deref()
            .and_then(|rel| self.read_wav_pcm(rel));
        let (mut pcm, sr) = match (remote, tts) {
            (Some((r, rsr, _)), Some((t, tsr, _))) => {
                let sr = if rsr > 0 { rsr } else { tsr }.max(1);
                if rec.echo_free == Some(true) {
                    let r = normalize_caller_s16le(&r, sr);
                    (build_listen_mix_opts(&r, &t, sr, false), sr)
                } else {
                    let r = normalize_caller_s16le(&suppress_echo_s16le(&r, &t, sr), sr);
                    (build_listen_mix(&r, &t, sr), sr)
                }
            }
            (Some((r, rsr, _)), None) => (r, rsr.max(1)),
            (None, Some((t, tsr, _))) => (t, tsr.max(1)),
            (None, None) => {
                let (p, sr, _) = rec
                    .audio_path
                    .as_deref()
                    .and_then(|rel| self.read_wav_pcm(rel))?;
                (p, sr.max(1))
            }
        };
        if pcm.len() < 2 {
            return None;
        }
        peak_limit_down_s16le(&mut pcm, 0.89);
        Some(wav_from_pcm(&pcm, sr, 1))
    }

    /// Write the message-only voicemail WAV next to the call mix and tag the call.
    /// Returns the relative path on success.
    pub fn save_voicemail_wav(&self, call: &mut ActiveCall, pcm: &[u8]) -> Option<String> {
        if pcm.len() < 2 {
            return None;
        }
        // Strip leading beep-sidetone bleed, then RMS-boost quiet caller speech
        // (peak-norm alone fails when the file starts with a loud tone).
        let (boosted, trim_ms, gain) = prepare_voicemail_pcm(pcm, call.sample_rate);
        let rel = format!("{}/{}_vm.wav", call.date_dir, call.id);
        let abs = self.root.join(&rel);
        match write_wav(&abs, &boosted, call.sample_rate, 1) {
            Ok(()) => {
                let dur_ms = (boosted.len() as u64 / 2) * 1000 / u64::from(call.sample_rate.max(1));
                call.voicemail_rel = Some(rel.clone());
                call.vm_duration_ms = dur_ms;
                info!(
                    "voicemail saved id={} bytes={} dur_ms={dur_ms} trim_ms={trim_ms} rms_gain={gain:.2} rel={rel}",
                    call.id,
                    boosted.len()
                );
                Some(rel)
            }
            Err(e) => {
                warn!("voicemail wav write failed id={}: {e:#}", call.id);
                None
            }
        }
    }
}

impl ActiveCall {
    fn to_record(
        &self,
        ended_at: Option<String>,
        audio_path: Option<String>,
        duration_ms: u64,
    ) -> CallRecord {
        CallRecord {
            id: self.id.clone(),
            started_at: self.started_at.clone(),
            ended_at,
            serial: self.serial.clone(),
            caller_id: self.caller_id.clone(),
            duration_ms,
            status: self.status.clone(),
            audio_path,
            tts_audio_path: None,
            remote_audio_path: None,
            ai_audio_path: None,
            uplink_bytes: self.uplink_bytes,
            tts_bytes: self.tts_bytes,
            sample_rate: self.sample_rate,
            events: self.events.clone(),
            voicemail_path: self.voicemail_rel.clone(),
            vm_duration_ms: self.vm_duration_ms,
            reply_method: self.reply_method.clone(),
            reply_contact: self.reply_contact.clone(),
            contact_verified: self.contact_verified,
            summary: None,
            echo_free: self.echo_free,
            appointment: self.appointments.as_ref().and_then(|b| b.outcome()),
            sim_country: self.sim_country.clone(),
            sim_sub_id: self.sim_sub_id,
            phone_model: self.phone_model.clone(),
            scam: self.scam.clone(),
            scam_feedback: None,
            ended_by: self.ended_by.map(|(by, _)| by.to_string()),
            ended_why: self.ended_by.and_then(|(_, why)| why).map(str::to_string),
            went_on: self.went_on,
        }
    }
}

fn index_path(root: &Path) -> PathBuf {
    root.join("index.json")
}

/// The call records of an `index.json` (a backup's).
pub fn records_from_index_json(bytes: &[u8]) -> serde_json::Result<Vec<CallRecord>> {
    serde_json::from_slice::<CallIndex>(bytes).map(|i| i.calls)
}

/// A file a call record names: `YYYY-MM-DD/<name>` in the calls folder, the
/// name only letters, digits, `.`, `-` and `_`, and not hidden. Nothing else
/// is read or deleted for a record.
pub fn record_file_ok(rel: &str) -> bool {
    let Some((day, name)) = rel.split_once('/') else {
        return false;
    };
    day.len() == 10
        && NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()
        && !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// A call id that can be part of a file name.
pub fn record_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `rel` in the calls folder `root`: a record path ([`record_file_ok`]) that,
/// links followed, is still inside the folder.
fn record_path(root: &Path, rel: &str) -> Option<PathBuf> {
    if !record_file_ok(rel) {
        return None;
    }
    let (day, name) = rel.split_once('/')?;
    let path = root.join(day).join(name);
    if let (Ok(inside), Ok(real)) = (root.canonicalize(), path.canonicalize()) {
        if !real.starts_with(&inside) {
            return None;
        }
    }
    Some(path)
}

fn remove_record_file(root: &Path, rel: &str) {
    let Some(path) = record_path(root, rel) else {
        return;
    };
    if let Err(e) = fs::remove_file(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            warn!(
                "expired recording remove failed path={}: {e}",
                path.display()
            );
        }
    }
}

fn remove_record_artifacts(root: &Path, record: &CallRecord) {
    let mut dirs = std::collections::BTreeSet::new();
    for rel in [
        record.audio_path.as_deref(),
        record.tts_audio_path.as_deref(),
        record.remote_audio_path.as_deref(),
        record.ai_audio_path.as_deref(),
        record.voicemail_path.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some((d, _)) = rel.split_once('/') {
            if NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok() {
                dirs.insert(d.to_string());
            }
        }
        remove_record_file(root, rel);
    }
    if let Some(dir) = record_date_dir(record) {
        remove_record_file(root, &format!("{dir}/{}_notes.json", record.id));
        dirs.insert(dir);
    }
    for dir in dirs {
        let p = root.join(&dir);
        if p.starts_with(root) {
            let _ = fs::remove_dir(&p);
        }
    }
}

fn prune_expired_date_dirs(root: &Path, cutoff_date: NaiveDate) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(date) = NaiveDate::parse_from_str(name, "%Y-%m-%d") else {
            continue;
        };
        if date < cutoff_date {
            if let Err(e) = fs::remove_dir_all(&path) {
                warn!(
                    "expired recordings directory remove failed path={}: {e}",
                    path.display()
                );
            }
        }
    }
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    // Unicode-aware so Mandarin / mixed case Latin both match under `q=`.
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// Secondary-user / work-profile app copy (`pixel-101NNNN` next to `pixel-1NNNN`).
/// Mirrors main.rs `is_isolated_screening_serial`.
pub fn is_twin_serial(serial: &str) -> bool {
    serial
        .trim()
        .strip_prefix("pixel-")
        .map(|rest| rest.len() >= 7 && rest.starts_with("101") && rest.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
}

fn call_matches(
    c: &CallRecord,
    filter: &CallListFilter,
    transcript_by_call: Option<&std::collections::HashMap<String, String>>,
) -> bool {
    if is_twin_serial(&c.serial) {
        return false;
    }
    if let Some(ref st) = filter.status {
        let st = st.trim();
        if !st.is_empty() && !c.status.eq_ignore_ascii_case(st) {
            return false;
        }
    }
    if let Some(ref serial) = filter.serial {
        let serial = serial.trim();
        if !serial.is_empty() && !contains_ci(&c.serial, serial) {
            return false;
        }
    }
    if let Some(ref caller) = filter.caller {
        let caller = caller.trim();
        if !caller.is_empty() && !contains_ci(&c.caller_id, caller) {
            return false;
        }
    }
    if let Some(want_vm) = filter.has_voicemail {
        let has = c.voicemail_path.is_some();
        if has != want_vm {
            return false;
        }
    }
    if let Some(want_tx) = filter.has_transcript {
        let has = transcript_by_call
            .and_then(|m| m.get(&c.id))
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false);
        if has != want_tx {
            return false;
        }
    }
    if let Some(ref q) = filter.q {
        let q = q.trim();
        if !q.is_empty() {
            let in_meta = contains_ci(&c.caller_id, q)
                || contains_ci(&c.serial, q)
                || contains_ci(&c.id, q)
                || contains_ci(&c.status, q)
                || c.summary.as_deref().is_some_and(|s| contains_ci(s, q))
                || c.events.iter().any(|e| contains_ci(e, q))
                || c.reply_contact
                    .as_deref()
                    .map(|r| contains_ci(r, q))
                    .unwrap_or(false);
            let in_transcript = transcript_by_call
                .and_then(|m| m.get(&c.id))
                .map(|t| contains_ci(t, q))
                .unwrap_or(false);
            if !in_meta && !in_transcript {
                return false;
            }
        }
    }
    true
}

fn load_index(root: &Path) -> Result<CallIndex> {
    let path = index_path(root);
    if !path.exists() {
        return Ok(CallIndex::default());
    }
    let mut f = File::open(&path).with_context(|| format!("open {}", path.display()))?;
    let mut buf = String::new();
    f.read_to_string(&mut buf)?;
    if buf.trim().is_empty() {
        return Ok(CallIndex::default());
    }
    match serde_json::from_str(&buf) {
        Ok(idx) => Ok(idx),
        Err(e) => {
            let stamp = Utc::now().format("%Y%m%dT%H%M%SZ");
            let backup = root.join(format!("index.unreadable-{stamp}.json"));
            warn!(
                "corrupt calls index path={} moved_to={}: {e}",
                path.display(),
                backup.display()
            );
            let _ = fs::rename(&path, &backup);
            // One bad record does not take the others with it.
            let calls: Vec<CallRecord> = serde_json::from_str::<serde_json::Value>(&buf)
                .ok()
                .and_then(|v| v.get("calls")?.as_array().cloned())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            let idx = CallIndex { calls };
            if !idx.calls.is_empty() {
                write_index_bytes(root, &serde_json::to_vec(&idx)?)?;
            }
            Ok(idx)
        }
    }
}

fn write_index_bytes(root: &Path, data: &[u8]) -> Result<()> {
    let path = index_path(root);
    let tmp = root.join("index.json.tmp");
    crate::private_file::write_atomic(&path, &tmp, data)?;
    Ok(())
}

pub fn wav_from_pcm(pcm: &[u8], sample_rate: u32, channels: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(&wav_header(pcm.len() as u32, sample_rate, channels));
    out.extend_from_slice(pcm);
    out
}

/// The 44-byte header of a 16-bit PCM WAV holding `data_len` bytes.
pub fn wav_header(data_len: u32, sample_rate: u32, channels: u16) -> [u8; 44] {
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample) / 8;
    let block_align = channels * bits_per_sample / 8;
    let riff_chunk_size = 36u32.saturating_add(data_len);
    let mut out = Vec::with_capacity(44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_chunk_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    let mut header = [0u8; 44];
    header.copy_from_slice(&out);
    header
}

pub fn parse_wav_pcm(bytes: &[u8]) -> Option<(Vec<u8>, u32, u16)> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut i = 12usize;
    let mut channels = 1u16;
    let mut rate = 16_000u32;
    let mut bits = 16u16;
    let mut pcm: Option<Vec<u8>> = None;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().ok()?) as usize;
        let start = i + 8;
        let end = start.saturating_add(size);
        if end > bytes.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            channels = u16::from_le_bytes(bytes[start + 2..start + 4].try_into().ok()?);
            rate = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().ok()?);
            bits = u16::from_le_bytes(bytes[start + 14..start + 16].try_into().ok()?);
        } else if id == b"data" {
            pcm = Some(bytes[start..end].to_vec());
        }
        i = end + (size & 1);
    }
    let pcm = pcm?;
    if bits != 16 || channels == 0 {
        return None;
    }
    Some((pcm, rate.max(1), channels))
}

fn write_wav(path: &Path, pcm: &[u8], sample_rate: u32, channels: u16) -> Result<()> {
    let bytes = wav_from_pcm(pcm, sample_rate, channels);
    let mut f = crate::private_file::create_file(path).with_context(|| format!("create {}", path.display()))?;
    f.write_all(&bytes)?;
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod recording_tests;
#[cfg(test)]
mod interrupted_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn record_paths_never_leave_the_calls_folder() {
        let top = std::env::temp_dir().join(format!("bageo-record-paths-{}", Uuid::new_v4()));
        let root = top.join("calls");
        fs::create_dir_all(root.join("config")).unwrap();
        fs::create_dir_all(root.join("2026-02-03")).unwrap();
        fs::write(top.join("outside.txt"), b"x").unwrap();
        fs::write(root.join("config").join("settings.json"), b"{}").unwrap();
        fs::write(root.join("2026-02-03").join("call-a.wav"), b"RIFF").unwrap();
        let store = CallStore::new(root.clone(), true, false);
        let outside = top.join("outside.txt").to_string_lossy().into_owned();
        for rel in ["../outside.txt", "/etc/hosts", outside.as_str(), "config/settings.json", "2026-02-03/../../outside.txt", "2026-02-03/.hidden", "2026-02-03"] {
            assert!(store.audio_abs(rel).is_none(), "{rel} was read");
            remove_record_file(&root, rel);
        }
        assert!(top.join("outside.txt").exists() && root.join("config").join("settings.json").exists(), "nothing deleted");
        assert!(store.audio_abs("2026-02-03/call-a.wav").is_some());
        #[cfg(unix)]
        {
            // A date folder that is a link to elsewhere is not followed.
            std::os::unix::fs::symlink(&top, root.join("2026-02-04")).unwrap();
            assert!(store.audio_abs("2026-02-04/outside.txt").is_none());
            remove_record_file(&root, "2026-02-04/outside.txt");
            assert!(top.join("outside.txt").exists());
        }
        let _ = fs::remove_dir_all(&top);
    }

    pub(super) fn test_call() -> ActiveCall {
        ActiveCall {
            id: "t".into(),
            started_at: "x".into(),
            started_instant: Instant::now(),
            serial: "s".into(),
            caller_id: String::new(),
            status: "active".into(),
            sample_rate: 16000,
            date_dir: "d".into(),
            tts_mix: Track::default(),
            remote_mix: Track::default(),
            ai_seg_bytes: 0,
            ai_segment_active: false,
            ai_seg_start: None,
            ai_seg_end: None,
            uplink_bytes: 0,
            tts_bytes: 0,
            mix_bytes_cap: 16000 * 2 * 60,
            spool: None,
            events: vec![],
            record_tts: true,
            tts_outbound_active: false,
            last_tts_tail: Vec::new(),
            echo_probe: Vec::new(),
            echo_free: None,
            echo_check_frames: 0,
            echo_check_max_ratio: 0.0,
            barge_in: Arc::new(AtomicBool::new(false)),
            barge_in_allowed: true,
            remote_write: 0,
            tts_write: 0,
            last_tts_at: 0,
            said_clock: crate::said_at::Clock::new(16000),
            said_clock_shared: false,
            recent_out: RecentOut::default(),
            bed_mix: Track::default(),
            bed_write: 0,
            pcm_path: PathBuf::from("/tmp/x.pcm"),
            tts_pcm_path: PathBuf::from("/tmp/x_tts.pcm"),
            voicemail_rel: None,
            vm_duration_ms: 0,
            reply_method: None,
            reply_contact: None,
            contact_verified: false,
            appointments: None,
            sim_country: None,
            sim_sub_id: None,
            phone_model: None,
            scam: None,
            ended_by: None,
            went_on: false,
            said: None,
            left: None,
            snap: crate::call_snap::for_this_call(),
            errand_calls: Arc::default(),
        }
    }

    /// A sealed recording's tracks (empty: not written).
    #[derive(Debug, Default, PartialEq)]
    pub(super) struct Sealed {
        pub(super) mix: Vec<u8>,
        pub(super) remote: Vec<u8>,
        pub(super) tts: Vec<u8>,
        pub(super) ai: Vec<u8>,
    }

    /// Seal `call` ending at `end` (bytes of wall clock) into memory.
    pub(super) fn seal_at(call: &ActiveCall, end: usize) -> Sealed {
        let plan = call.seal_plan(end);
        let mut s = Sealed::default();
        let mut sinks = SealSinks {
            mix: (plan.mix > 0).then_some(&mut s.mix as &mut dyn PcmSink),
            remote: (plan.remote > 0).then_some(&mut s.remote as &mut dyn PcmSink),
            tts: plan.save_tts.then_some(&mut s.tts as &mut dyn PcmSink),
            ai: plan.ai.is_some().then_some(&mut s.ai as &mut dyn PcmSink),
        };
        call.seal_stream(&plan, &mut sinks).unwrap();
        assert_eq!(s.mix.len(), plan.mix);
        assert_eq!(s.remote.len(), plan.remote);
        assert_eq!(s.tts.len(), if plan.save_tts { plan.tts_out } else { 0 });
        s
    }

    fn seal_mem(call: &ActiveCall) -> Sealed {
        seal_at(call, call.elapsed_bytes())
    }

    /// A line's start is read off the audio written into the recording: the
    /// caller's from how much of the caller track is written when their voice
    /// started, the AI's from where its reply's first audio went on the AI
    /// track (a burst written ahead of the wall clock included).
    #[test]
    fn line_starts_come_from_the_audio_written_into_the_recording() {
        let mut call = test_call();
        call.serial = format!("calls-said-{}", Uuid::new_v4().simple());
        let words = Some(Arc::new(std::sync::Mutex::new(String::new())));
        let buf = words.as_ref().unwrap();
        // 1 s of the caller; their voice started 400 ms before its end.
        call.write_uplink(&tone_s16le(16_000, 16_000));
        crate::said_at::caller_voice(&call.serial, &words, 400);
        crate::said_at::piece(buf, true, "Bonjour ?", true);
        // The AI's reply: 1 s of it goes out at once, then its next 40 ms
        // (ahead of the wall clock); the reply starts 10 ms into those.
        call.write_tts(&tone_s16le(16_000, 16_000));
        let id = crate::said_at::ai_reply(&call.serial, &words);
        crate::said_at::piece(buf, false, "Bonjour, je vous écoute.", false);
        call.write_tts(&tone_s16le(8_000, 640));
        assert!(call.last_tts_at >= 32_000, "placed after the first second: {}", call.last_tts_at);
        call.ai_reply_started(id, 320);
        let raw = "對方：Bonjour ?\n接聽：Bonjour, je vous écoute.";
        let caller_ms = crate::said_at::ms_at(16_000, call.remote_write as u64).saturating_sub(400);
        let ai_ms = crate::said_at::ms_at(16_000, call.last_tts_at as u64 + 320);
        assert_eq!(crate::said_at::take(buf).line_starts(raw, 2), vec![Some(caller_ms), Some(ai_ms)]);
    }

    #[test]
    fn mix_pads_silence_to_wall_clock() {
        let mut call = test_call();
        std::thread::sleep(Duration::from_millis(50));
        // One short remote burst near "now".
        let tone = vec![100u8, 0u8, 100u8, 0u8]; // 2 samples
        call.write_uplink(&tone);
        let s = seal_mem(&call);
        // ~50ms => ~1600 bytes at 16 kHz s16le; allow slack.
        assert!(
            s.mix.len() >= 1200,
            "expected silence pad, got {} bytes",
            s.mix.len()
        );
        assert!(s.mix.len() % 2 == 0);
        assert!(
            s.remote.len() >= 1200,
            "remote track must pad too, got {}",
            s.remote.len()
        );
    }

    #[test]
    fn write_tts_lands_on_system_lane_not_remote() {
        // TRTC downlink→phone and local Piper/hold share write_tts → `_tts.wav` (the system-only track).
        let mut call = test_call();
        std::thread::sleep(Duration::from_millis(20));
        let mut tone = Vec::new();
        for i in 0..80 {
            let s = if i % 2 == 0 { 8000i16 } else { -8000i16 };
            tone.extend_from_slice(&s.to_le_bytes());
        }
        call.write_tts(&tone);
        let s = seal_mem(&call);
        assert_eq!(call.tts_bytes, tone.len() as u64);
        assert!(
            s.tts.iter().any(|&b| b != 0),
            "system lane (_tts) must receive write_tts PCM"
        );
        assert!(
            s.remote.iter().all(|&b| b == 0),
            "caller remote lane must stay empty for write_tts (僅系統／TRTC)"
        );
        assert!(
            s.mix.iter().any(|&b| b != 0),
            "full mix must also include system outbound"
        );
    }

    #[test]
    fn the_system_track_stays_the_echo_reference_with_recording_it_off() {
        // `CALLS_RECORD_TTS=false`: no `_tts.wav` and no system voice in the saved mix, but the
        // live echo gate and the barge-in check still see what we sent.
        let mut call = test_call();
        call.record_tts = false;
        std::thread::sleep(Duration::from_millis(20));
        let tone = tone_s16le(8000, 4000);
        call.write_tts(&tone);
        assert_eq!(call.tts_bytes, tone.len() as u64);
        assert!(call.tts_mix.to_vec().iter().any(|&b| b != 0), "the echo reference must be kept");
        assert!(!call.last_tts_tail.is_empty(), "the sidetone tail must be kept");
        assert!(call.uplink_is_echo(&tone_s16le(8000, 960)), "the live echo gate still blocks echo");
        for _ in 1..ECHO_FREE_MIN_FRAMES {
            call.uplink_is_echo(&tone_s16le(2, 960));
        }
        assert_eq!(call.echo_free, Some(false));
        assert!(!call.barge_in_on());
        let mut free = test_call();
        free.record_tts = false;
        std::thread::sleep(Duration::from_millis(20));
        free.write_tts(&tone);
        for _ in 0..ECHO_FREE_MIN_FRAMES {
            free.uplink_is_echo(&tone_s16le(2, 960));
        }
        assert_eq!(free.echo_free, Some(true));
        assert!(free.barge_in_on(), "echo-free barge-in still opens");
        let s = seal_mem(&call);
        assert!(s.mix.iter().all(|&b| b == 0), "the saved mix must not hold the system voice");
        assert!(s.tts.is_empty(), "nothing of the system track is kept after the seal");
    }

    #[test]
    fn sidetone_skipped_in_mix_but_remote_always() {
        let mut call = test_call();
        std::thread::sleep(Duration::from_millis(30));
        call.set_tts_outbound_active(true);
        // Build a longer loud burst so correlation is meaningful.
        let mut loud = Vec::new();
        for i in 0..160 {
            let s = if i % 2 == 0 { 12000i16 } else { -12000i16 };
            loud.extend_from_slice(&s.to_le_bytes());
        }
        call.write_tts(&loud);
        assert!(call.tts_bytes > 0);
        // Identical uplink = inject sidetone. Remote always keeps it; listen mix
        // ducks remote while TTS energy is high so the two are not saturating-added.
        call.write_uplink(&loud);
        assert_eq!(call.uplink_bytes, loud.len() as u64);
        let s = seal_mem(&call);
        assert!(
            s.remote.iter().any(|&b| b != 0),
            "remote track must always capture uplink during TTS/hold"
        );
        let tts_peak = peak_abs_s16le(&s.tts);
        let mix_peak = peak_abs_s16le(&s.mix);
        assert!(
            mix_peak <= tts_peak.saturating_add(tts_peak / 5).max(1000),
            "listen mix must not double TTS+echo (mix_peak={mix_peak} tts_peak={tts_peak})"
        );
        call.set_tts_outbound_active(false);
        std::thread::sleep(Duration::from_millis(30));
        let remote_before = call.remote_mix.to_vec();
        call.write_uplink(&loud);
        assert_ne!(
            call.remote_mix.to_vec(), remote_before,
            "uplink must still land on remote after TTS ends"
        );
    }

    fn peak_abs_s16le(pcm: &[u8]) -> u32 {
        pcm.chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as u32)
            .max()
            .unwrap_or(0)
    }

    /// Square-ish wave with RMS == `amp`.
    pub(super) fn tone_s16le(amp: i16, samples: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(samples * 2);
        for i in 0..samples {
            let s = if i % 2 == 0 { amp } else { -amp };
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    /// Call whose clock started `secs_ago`, with AI audio at [`a`, `b`) s of the
    /// wall-clock `tts_mix` (nothing written after `b`, like a finished turn).
    fn call_with_tts(secs_ago: f32, a: f32, b: f32, amp: i16) -> ActiveCall {
        let mut call = test_call();
        call.started_instant = Instant::now()
            .checked_sub(Duration::from_secs_f32(secs_ago))
            .expect("monotonic clock older than test offset");
        let sr = call.sample_rate as usize;
        let s = (a * sr as f32) as usize * 2;
        let e = (b * sr as f32) as usize * 2;
        let mut tts = vec![0u8; s];
        tts.extend_from_slice(&tone_s16le(amp, (e - s) / 2));
        call.recent_out = RecentOut { base: 0, buf: tts.clone(), write: tts.len() };
        call.tts_mix = Track::from_vec(tts);
        call
    }

    #[test]
    fn the_echo_gate_keeps_working_past_the_recording_cap() {
        // The recording holds 2 s here; the call is 5 s in and the AI is speaking
        // (its second second is sent ahead of the clock, like a Gemini burst).
        let mut call = test_call();
        call.mix_bytes_cap = 16_000 * 2 * 2;
        call.started_instant = Instant::now()
            .checked_sub(Duration::from_secs(5))
            .expect("monotonic clock older than test offset");
        call.write_tts(&tone_s16le(8000, 16_000));
        call.write_tts(&tone_s16le(8000, 16_000));
        assert!(call.tts_mix.is_empty(), "nothing past the recording cap is recorded");
        // Our own voice coming back is still held back from Gemini…
        assert!(call.uplink_is_echo(&tone_s16le(8000, 960)), "echo past the recording cap");
        // …and the caller, clearly louder, still passes.
        assert!(!call.uplink_is_echo(&tone_s16le(30000, 960)));
        // The sidetone check reads it too.
        call.set_tts_outbound_active(true);
        call.last_tts_tail.clear();
        assert!(call.uplink_is_sidetone(&tone_s16le(8000, 320)));
        // A cut reply is gone from it as from the recording.
        call.drop_unplayed(Duration::ZERO, true);
        let after = call.elapsed_bytes() + 64;
        assert!(call.recent_out.slice(after, after + 3200).iter().all(|&b| b == 0));
    }

    #[test]
    fn the_echo_reference_stays_a_few_seconds_over_hours() {
        let per_s = 16_000 * 2;
        let second = tone_s16le(8000, 16_000);
        let mut r = RecentOut::default();
        // Six hours of a talking AI, a second at a time.
        let mut now = 0;
        for _ in 0..(6 * 60 * 60) {
            now += per_s;
            r.place(&second, now, 16_000);
        }
        assert!(r.buf.len() <= per_s * (RECENT_OUT_KEEP_MS + RECENT_OUT_TRIM_MS) / 1000 + 2 * per_s, "{} bytes", r.buf.len());
        assert_eq!(r.write, now);
        // The last 600 ms are there, whole.
        let window = r.slice(now - per_s * 6 / 10, now);
        assert_eq!(window.len(), per_s * 6 / 10);
        assert!(pcm_rms_s16le(window) > 7000.0);
        // A gap (the AI quiet for a minute) jumps ahead; older audio is let go.
        now += 60 * per_s;
        r.place(&second, now, 16_000);
        assert!(r.slice(now - per_s, now).len() == per_s && r.base > now - 3 * per_s);
        // Audio from before what is held lands only in part, never out of bounds.
        let mut early = RecentOut { base: 10 * per_s, buf: vec![0; per_s], write: 0 };
        early.place(&tone_s16le(8000, 8 * 16_000), 10 * per_s + per_s / 2, 16_000);
        assert_eq!(early.end(), 10 * per_s + per_s);
        assert!(pcm_rms_s16le(early.slice(10 * per_s, 10 * per_s + per_s / 2)) > 7000.0);
    }

    #[test]
    fn recent_out_places_like_the_recording_until_the_cap() {
        let mut call = test_call();
        call.started_instant = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("monotonic clock older than test offset");
        call.write_tts(&tone_s16le(8000, 4_000));
        call.write_tts(&tone_s16le(6000, 4_000));
        let (b, e) = (call.recent_out.base, call.recent_out.end());
        assert_eq!(call.recent_out.slice(b, e), &call.tts_mix.to_vec()[b..e]);
        assert_eq!(call.recent_out.write, call.tts_write);
    }

    /// `len_s` of silence with a tone at [`a`, `b`) s (16 kHz).
    fn tone_at(len_s: f32, a: f32, b: f32, amp: i16) -> Vec<u8> {
        let mut v = vec![0u8; (len_s * 16_000.0) as usize * 2];
        let (s, e) = ((a * 16_000.0) as usize, (b * 16_000.0) as usize);
        v[s * 2..e * 2].copy_from_slice(&tone_s16le(amp, e - s));
        v
    }

    fn rms_at(pcm: &[u8], a: f32, b: f32) -> f32 {
        pcm_rms_s16le(&pcm[(a * 16_000.0) as usize * 2..(b * 16_000.0) as usize * 2])
    }

    #[test]
    fn echo_free_recording_keeps_the_caller_over_the_ai_and_the_room_noise() {
        // Echo-free phone: whatever the caller said over the AI must not be muted
        // as "echo", and the background sound played in pauses must be recorded.
        let build = |echo_free: bool| {
            let mut call = test_call();
            call.started_instant = Instant::now()
                .checked_sub(Duration::from_secs(3))
                .expect("monotonic clock older than test offset");
            call.echo_free = Some(echo_free);
            call.tts_mix = Track::from_vec(tone_at(3.0, 1.0, 2.0, 8000)); // AI 1.0–2.0 s
            call.remote_mix = Track::from_vec(tone_at(3.0, 1.5, 2.5, 300)); // caller cuts in at 1.5 s
            call.bed_mix = Track::from_vec(tone_at(3.0, 2.0, 3.0, 200)); // room noise in the pause
            let s = seal_mem(&call);
            (call, s)
        };
        let (free_call, free) = build(true);
        assert!(rms_at(&free.remote, 1.6, 1.9) > 1000.0);
        assert!(rms_at(&free.tts, 2.6, 2.9) > 150.0);
        // Not ducked: both voices at once are louder than the AI alone.
        assert!(rms_at(&free.mix, 1.6, 1.9) > rms_at(&free.tts, 1.6, 1.9) * 1.2);
        assert_eq!(free_call.to_record(None, None, 0).echo_free, Some(true));
        // A phone that returns our audio still gets its echo removed.
        let (_, echo) = build(false);
        assert!(rms_at(&echo.remote, 1.6, 1.9) < 50.0);
    }

    #[test]
    fn unplayed_audio_leaves_the_recording() {
        let mut call = test_call();
        call.started_instant = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("monotonic clock older than test offset");
        // Two 1 s writes now: the second (sent ahead, head burst) lands at 1–2 s.
        call.write_tts(&tone_s16le(8000, 16_000));
        call.write_tts(&tone_s16le(8000, 16_000));
        call.write_bed(&tone_s16le(200, 16_000));
        call.write_bed(&tone_s16le(200, 16_000));
        // Caller cut in: the phone plays ~200 ms more, the rest never reached them.
        call.drop_unplayed(Duration::from_millis(200), true);
        assert!(rms_at(&call.tts_mix.to_vec(), 0.5, 1.15) > 7000.0);
        assert_eq!(rms_at(&call.tts_mix.to_vec(), 1.4, 1.95), 0.0);
        assert_eq!(rms_at(&call.bed_mix.to_vec(), 1.4, 1.95), 0.0);
        // The next audio is placed where the phone left off.
        let at = call.tts_write as f32 / 32_000.0;
        assert!((1.15..1.35).contains(&at), "{at}");
        // A room-noise cut leaves the AI track alone.
        call.write_bed(&tone_s16le(200, 16_000));
        call.drop_unplayed(Duration::ZERO, false);
        assert!(call.bed_write <= call.tts_write);
        assert!(rms_at(&call.tts_mix.to_vec(), 0.5, 1.15) > 7000.0);
    }

    #[test]
    fn echo_gate_blocks_echo_right_after_ai_audio() {
        // AI spoke 1.0–1.5 s, now 1.7 s: the echo tail (≈ same level) is gated.
        let mut call = call_with_tts(1.7, 1.0, 1.5, 8000);
        assert!(call.uplink_is_echo(&tone_s16le(8000, 960)));
        let (n, gated, _, _) = call.echo_probe_summary().expect("probe");
        assert_eq!((n, gated), (1, 1));
    }

    #[test]
    fn echo_gate_releases_once_ai_audio_leaves_window() {
        // Regression: the window was anchored at the end of the last
        // TTS write, so every caller frame after 「喂？」 stayed gated forever.
        let mut call = call_with_tts(3.0, 1.0, 1.5, 8000);
        assert!(
            !call.uplink_is_echo(&tone_s16le(3000, 960)),
            "caller 1.5 s after the AI stopped must reach Gemini"
        );
        let mut later = call_with_tts(20.0, 1.0, 1.5, 12000);
        assert!(
            !later.uplink_is_echo(&tone_s16le(200, 960)),
            "quiet caller long after the AI stopped must reach Gemini"
        );
        assert!(later.echo_probe_summary().is_none(), "no AI audio in window → no probe");
    }

    #[test]
    fn echo_gate_ignores_burst_not_played_yet() {
        // Gemini burst placed at 0.5–1.5 s while now = 0.4 s: nothing played yet.
        let mut call = call_with_tts(0.4, 0.5, 1.5, 8000);
        assert!(!call.uplink_is_echo(&tone_s16le(3000, 960)));
    }

    #[test]
    fn echo_check_enables_barge_in_only_on_echo_free_lines() {
        // Echo-free phone: nothing of our 「喂？」 comes back (caller line noise only).
        let mut p9 = call_with_tts(1.7, 1.0, 1.5, 8000);
        for _ in 0..ECHO_FREE_MIN_FRAMES {
            assert!(p9.uplink_is_echo(&tone_s16le(2, 960)));
        }
        assert_eq!(p9.echo_free, Some(true));
        assert!(p9.barge_in_on());
        // Echoing phone: one frame of our voice back at full level is enough.
        let mut p7 = call_with_tts(1.7, 1.0, 1.5, 8000);
        p7.uplink_is_echo(&tone_s16le(8000, 960));
        for _ in 1..ECHO_FREE_MIN_FRAMES {
            p7.uplink_is_echo(&tone_s16le(2, 960));
        }
        assert_eq!(p7.echo_free, Some(false));
        assert!(!p7.barge_in_on());
        // Echo-free but the setting is off: no barge-in.
        let mut off = call_with_tts(1.7, 1.0, 1.5, 8000);
        off.set_barge_in_allowed(false);
        for _ in 0..ECHO_FREE_MIN_FRAMES {
            off.uplink_is_echo(&tone_s16le(2, 960));
        }
        assert_eq!(off.echo_free, Some(true));
        assert!(!off.barge_in_on());
        // A caller talking over our first words still reads echo-free (−24 dB).
        assert!(echo_free_verdict((500.0f32 / 8000.0).powi(2)));
        assert!(!echo_free_verdict(1.0));
    }

    #[test]
    fn echo_gate_passes_caller_clearly_louder_than_ai() {
        let mut call = call_with_tts(1.6, 1.0, 1.5, 2000);
        assert!(!call.uplink_is_echo(&tone_s16le(9000, 960)));
        let (n, gated, p50, _) = call.echo_probe_summary().expect("probe");
        assert_eq!((n, gated), (1, 0));
        assert!(p50 > 10.0, "9000 vs 2000 RMS ≈ +13 dB, got {p50}");
    }

    #[test]
    fn echo_ref_window_is_wall_clock() {
        let sr = 16_000usize;
        let s = |secs: f32| ((secs * sr as f32) as usize) * 2;
        // TTS ended long ago → empty window (was: last 600 ms of that TTS).
        let (a, b) = echo_ref_window(s(5.0), s(1.5), sr);
        assert!(b <= a);
        // Still speaking with burst ahead of now → window ends at now.
        let (a, b) = echo_ref_window(s(2.0), s(3.0), sr);
        assert_eq!((a, b), (s(1.4), s(2.0)));
    }

    #[test]
    fn burst_uplink_appends_instead_of_mix_add() {
        let mut call = test_call();
        std::thread::sleep(Duration::from_millis(20));
        let mut tone = Vec::new();
        for _ in 0..160 {
            tone.extend_from_slice(&8000i16.to_le_bytes());
        }
        call.write_uplink(&tone);
        call.write_uplink(&tone);
        let s = seal_mem(&call);
        let peak = peak_abs_s16le(&s.remote);
        assert!(
            peak <= 9000,
            "burst frames must not saturating-add (peak={peak})"
        );
        let nonzero = s
            .remote
            .chunks_exact(2)
            .filter(|c| i16::from_le_bytes([c[0], c[1]]) != 0)
            .count();
        assert!(
            nonzero >= 300,
            "both burst frames must be kept, nonzero_samples={nonzero}"
        );
    }

    #[test]
    fn write_uplink_does_not_agc_quiet_frames() {
        let mut call = test_call();
        std::thread::sleep(Duration::from_millis(10));
        let mut quiet = Vec::new();
        for _ in 0..160 {
            quiet.extend_from_slice(&200i16.to_le_bytes());
        }
        call.write_uplink(&quiet);
        let peak = peak_abs_s16le(&call.remote_mix.to_vec());
        assert!(
            (180..=220).contains(&peak),
            "quiet uplink must stay unity-gain, peak={peak}"
        );
    }

    #[test]
    fn listen_mix_ducks_remote_under_tts() {
        let sr = 16000u32;
        let mut tts = vec![0u8; 640]; // 20 ms
        let mut remote = vec![0u8; 640];
        for i in (0..640).step_by(2) {
            tts[i..i + 2].copy_from_slice(&10_000i16.to_le_bytes());
            remote[i..i + 2].copy_from_slice(&10_000i16.to_le_bytes());
        }
        let mixed = build_listen_mix(&remote, &tts, sr);
        let peak = peak_abs_s16le(&mixed);
        assert!(
            peak < 16_000,
            "ducked mix must not clip-add two 10000 peaks, peak={peak}"
        );
        // Silent TTS window: remote should pass through.
        let silent_tts = vec![0u8; 640];
        let passed = build_listen_mix(&remote, &silent_tts, sr);
        let pass_peak = peak_abs_s16le(&passed);
        assert!(
            (8_000..12_000).contains(&pass_peak),
            "remote must pass when TTS is silent, peak={pass_peak}"
        );
    }

    #[test]
    fn echo_suppressor_removes_delayed_inject_keeps_caller() {
        let sr = 16_000u32;
        let n = sr as usize * 6;
        let mut tts = vec![0i16; n];
        let mut remote = vec![0i16; n];
        // System speech 0.5–2.5 s (noisy tone so envelopes vary).
        let mut seed = 1u32;
        for i in sr as usize / 2..sr as usize * 5 / 2 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let env = ((i as f32 / 900.0).sin().abs() * 0.8 + 0.2) * 6000.0;
            tts[i] = ((i as f32 * 0.07).sin() * env + ((seed >> 16) as f32 / 65536.0 - 0.5) * 800.0) as i16;
        }
        // Echo: same signal, 210 ms later, slightly distorted.
        let d = sr as usize * 21 / 100;
        for i in 0..n - d {
            remote[i + d] = (tts[i] as f32 * -0.9) as i16;
        }
        // Real caller speech 3.5–5 s while the system is silent.
        for i in sr as usize * 7 / 2..sr as usize * 5 {
            remote[i] = ((i as f32 * 0.031).sin() * 4000.0) as i16;
        }
        let le = |v: &[i16]| v.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        let out = suppress_echo_s16le(&le(&remote), &le(&tts), sr);
        let rms = |b: &[u8], a: usize, z: usize| -> f32 {
            let s: Vec<f32> = b[a * 2..z * 2]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32)
                .collect();
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        let echo_in = rms(&le(&remote), sr as usize, sr as usize * 2);
        let echo_out = rms(&out, sr as usize, sr as usize * 2);
        assert!(echo_out < echo_in / 30.0, "echo {echo_in} -> {echo_out}");
        let caller_in = rms(&le(&remote), sr as usize * 4, sr as usize * 9 / 2);
        let caller_out = rms(&out, sr as usize * 4, sr as usize * 9 / 2);
        assert!((caller_out - caller_in).abs() < caller_in * 0.02, "caller {caller_in} -> {caller_out}");
        assert_eq!(out.len(), remote.len() * 2);
    }

    #[test]
    fn twin_serial_detection() {
        assert!(is_twin_serial("pixel-1010111"));
        assert!(!is_twin_serial("pixel-10111"));
        assert!(!is_twin_serial("pixel-10103"));
    }

    #[test]
    fn peak_normalize_boosts_quiet_speech() {
        // Quiet samples around ±500.
        let mut pcm = Vec::new();
        for _ in 0..100 {
            pcm.extend_from_slice(&500i16.to_le_bytes());
            pcm.extend_from_slice(&(-400i16).to_le_bytes());
        }
        let g = peak_normalize_s16le(&mut pcm, 0.72);
        assert!(g > 2.0, "expected boost, gain={g}");
        let peak = pcm
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        // The gain is capped at 12×: 500 → 6000.
        assert!(peak >= 5_500, "peak after norm={peak}");
    }

    #[test]
    fn prepare_voicemail_trims_beep_and_boosts_speech() {
        let sr = 16000u32;
        let mut pcm = Vec::new();
        let tone_n = sr as usize / 5; // 200ms
        for _ in 0..tone_n {
            pcm.extend_from_slice(&10000i16.to_le_bytes());
        }
        let speech_n = sr as usize * 3 / 10; // 300ms
        for _ in 0..speech_n {
            pcm.extend_from_slice(&400i16.to_le_bytes());
        }
        let (out, trim_ms, gain) = prepare_voicemail_pcm(&pcm, sr);
        assert!(trim_ms >= 150, "trim_ms={trim_ms}");
        assert!(gain > 2.0, "gain={gain}");
        let peak = out
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 1_500, "boosted peak={peak}");
    }

    #[tokio::test]
    async fn retention_cleans_old_calls_even_with_recording_off() {
        let dir = std::env::temp_dir().join(format!("bageo-retention-calls-{}", Uuid::new_v4()));
        let ids = {
            let store = CallStore::new(dir.clone(), true, false);
            let mut ids = Vec::new();
            for caller in ["+15555550123", "+15555550124"] {
                let call = store.start("pixel-1", caller, 16000, "active").await.unwrap();
                ids.push(call.id.clone());
                store.finalize(call, "ended").await;
            }
            ids
        };
        // The first call 20 days old, with a recording of its own; the second 3 days old.
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let old_file = format!("{today}/retention-old-test.wav");
        std::fs::create_dir_all(dir.join(&today)).unwrap();
        std::fs::write(dir.join(&old_file), b"RIFF").unwrap();
        let path = dir.join("index.json");
        let mut index: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for row in index["calls"].as_array_mut().unwrap() {
            let old = row["id"] == ids[0].as_str();
            row["started_at"] = serde_json::json!((Utc::now() - chrono::Duration::days(if old { 20 } else { 3 })).to_rfc3339());
            if old {
                row["audio_path"] = serde_json::json!(old_file);
            }
        }
        std::fs::write(&path, serde_json::to_vec(&index).unwrap()).unwrap();
        // Recording is off now: the calls kept while it was on still go when they are old.
        let store = CallStore::new(dir.clone(), false, false);
        store.purge_expired(15).await;
        assert!(store.get(&ids[0]).await.is_none());
        assert!(store.get(&ids[1]).await.is_some());
        assert!(!dir.join(&old_file).exists(), "its recording went with it");
        // Fewer days: the second one goes too, also from the file.
        store.purge_expired(2).await;
        assert!(store.get(&ids[1]).await.is_none());
        assert!(CallStore::new(dir.clone(), false, false).get(&ids[1]).await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn notes_round_trip_and_summary_on_row() {
        let dir = std::env::temp_dir().join(format!("pixel-call-notes-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let id = call.id.clone();
        let rec = store.finalize(call, "ended").await;
        assert!(rec.summary.is_none());
        assert!(store.load_notes(&id).await.is_none());
        let notes = CallNotes {
            summary: "對方：林專員（銀行）\n事情：推銷信貸".into(),
            dialogue: "接聽：喂？\n對方：您好，我是林專員".into(),
            source: "model".into(),
            ..Default::default()
        };
        store.save_notes(&id, &notes).await.unwrap();
        let row = store.get(&id).await.unwrap();
        assert_eq!(row.summary.as_deref(), Some(notes.summary.as_str()));
        let back = store.load_notes(&id).await.unwrap();
        assert_eq!(back.dialogue, notes.dialogue);
        assert_eq!(back.source, "model");
        // Search hits the summary.
        assert!(call_matches(
            &row,
            &CallListFilter { q: Some("信貸".into()), ..Default::default() },
            None
        ));
        assert!(store.save_notes("no-such-call", &notes).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A call's live label (sales / scam) goes when its record is closed, on a
    /// computer or Docker Bageo too (no phone screens there to end it).
    #[tokio::test]
    async fn a_closed_call_forgets_its_live_label() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-label-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store
            .start("pixel-1", "0911111111", 16000, "active")
            .await
            .unwrap();
        let id = call.id.clone();
        crate::live_feed::remember(
            &id,
            &ScamJudgement {
                kind: "scam".into(),
                ..Default::default()
            },
        );
        assert_eq!(crate::live_feed::tag_code(&id), "scam");
        store.finalize(call, "ended").await;
        assert_eq!(crate::live_feed::tag_code(&id), "");
        assert!(crate::live_feed::judgement(&id).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn late_notes_add_the_calendar_without_losing_translations_or_the_summary() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-late-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store.start("pixel-1", "+12025550143", 16000, "active").await.unwrap();
        let id = call.id.clone();
        store.finalize(call, "ended").await;
        let ev = crate::calendar::Event {
            title: "Dentist".into(),
            start: "2026-11-26T10:00".into(),
            end: "2026-11-26T11:00".into(),
            all_day: false,
        };
        // No notes yet: nothing to add to.
        assert!(!store.add_late_notes(&id, Some(ev.clone()), Vec::new()).await.unwrap());

        // The notes are saved at once, without the suggestion and the translations.
        let notes = CallNotes {
            summary: "Caller: Ann".into(),
            dialogue: "Caller: Hola\nAI: Hello".into(),
            source: "model".into(),
            ..Default::default()
        };
        store.save_notes(&id, &notes).await.unwrap();
        assert!(store.load_notes(&id).await.unwrap().calendar.is_none());

        // The translation lands first, the calendar suggestion later: both stay.
        let tr = vec![Some("你好".to_string()), None];
        assert!(store.add_late_notes(&id, None, tr.clone()).await.unwrap());
        assert!(store.add_late_notes(&id, Some(ev.clone()), Vec::new()).await.unwrap());
        let back = store.load_notes(&id).await.unwrap();
        assert_eq!(back.calendar, Some(ev.clone()));
        assert_eq!(back.dialogue_translations, tr);
        assert_eq!(back.summary, "Caller: Ann");
        assert_eq!(back.dialogue, notes.dialogue);
        assert_eq!(store.get(&id).await.unwrap().summary.as_deref(), Some("Caller: Ann"));

        // An event already in the notes (an appointment's) is not replaced; nothing new: no write.
        let other = crate::calendar::Event { title: "Other".into(), ..ev.clone() };
        assert!(!store.add_late_notes(&id, Some(other), Vec::new()).await.unwrap());
        assert_eq!(store.load_notes(&id).await.unwrap().calendar, Some(ev));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn updates_of_one_calls_notes_do_not_overwrite_each_other() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-race-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store.start("pixel-1", "+12025550143", 16000, "active").await.unwrap();
        let id = call.id.clone();
        store.finalize(call, "ended").await;
        let ev = crate::calendar::Event {
            title: "Dentist".into(),
            start: "2026-11-26T10:00".into(),
            end: "2026-11-26T11:00".into(),
            all_day: false,
        };
        for round in 0..30 {
            let notes = CallNotes { summary: "Caller: Ann".into(), source: "model".into(), ..Default::default() };
            store.save_notes(&id, &notes).await.unwrap();
            let tr = vec![Some(format!("你好 {round}"))];
            let end_hint = format!("hint {round}");
            // A late calendar suggestion with translations, an edit of another field, and a
            // plain save of the same notes all at once.
            let (a, b, c) = tokio::join!(
                store.add_late_notes(&id, Some(ev.clone()), tr.clone()),
                store.update_notes(&id, |n| {
                    n.end_hint = end_hint.clone();
                    true
                }),
                store.update_notes(&id, |n| {
                    n.recording_text = "rec".into();
                    true
                }),
            );
            assert!(a.unwrap() && b.unwrap() && c.unwrap());
            let back = store.load_notes(&id).await.unwrap();
            assert_eq!(back.calendar, Some(ev.clone()), "round {round}");
            assert_eq!(back.dialogue_translations, tr, "round {round}");
            assert_eq!(back.end_hint, end_hint, "round {round}");
            assert_eq!(back.recording_text, "rec", "round {round}");
            assert_eq!(back.summary, "Caller: Ann", "round {round}");
        }
        // No update running: the lock table does not keep the call.
        store.update_notes("other", |_| true).await.unwrap();
        assert_eq!(store.notes_locks.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn notes_keep_line_translations_and_old_notes_still_read() {
        // A record from before translations: no field, nothing translated.
        let old: CallNotes = serde_json::from_str(
            r#"{"summary":"對方：Tom","dialogue":"接聽：Hello?\n對方：Hello. Do you speak English?","recording_text":"","end_hint":"","source":"model","updated_at":"2026-11-14T05:17:08Z"}"#,
        )
        .unwrap();
        assert!(old.dialogue_translations.is_empty());
        assert!(old.dialogue_unheard.is_empty());
        // Nothing translated or cut off: the fields stay out of the file.
        assert!(!serde_json::to_string(&old).unwrap().contains("dialogue_translations"));
        assert!(!serde_json::to_string(&old).unwrap().contains("dialogue_unheard"));
        assert!(old.dialogue_starts_ms.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("dialogue_starts_ms"));
        assert!(old.model_dialogue.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("model_dialogue"));

        let dir = std::env::temp_dir().join(format!("bageo-calls-tr-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let call = store.start("pixel-1", "+12025550143", 16000, "active").await.unwrap();
        let id = call.id.clone();
        store.finalize(call, "ended").await;
        let notes = CallNotes {
            dialogue: format!("接聽：Hello, this is{}\n對方：Hello. Do you speak English?", crate::heard::CUT_MARK),
            dialogue_translations: vec![None, Some("你好，你會說英文嗎？".into())],
            dialogue_unheard: vec![" the assistant.".into()],
            ..old
        };
        store.save_notes(&id, &notes).await.unwrap();
        let back = store.load_notes(&id).await.unwrap();
        assert_eq!(back.dialogue_translations, notes.dialogue_translations);
        assert_eq!(back.dialogue_unheard, notes.dialogue_unheard);
        assert_eq!(back.dialogue, notes.dialogue);
        // Adding translations later keeps the words not heard.
        store.add_late_notes(&id, None, vec![None, Some("你好？".into())]).await.unwrap();
        assert_eq!(store.load_notes(&id).await.unwrap().dialogue_unheard, notes.dialogue_unheard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_record_carries_what_the_caller_agreed_to() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-appt-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let mut call = store.start("pixel-1", "0911111111", 16000, "active").await.unwrap();
        let book = crate::appointments::CallAppointments::new();
        call.set_appointments(book.clone());
        book.record(crate::appointments::Appointment {
            start: "2026-11-14T15:00".into(),
            end: "2026-11-14T16:00".into(),
            title: "看房".into(),
            mode: "confirm".into(),
            status: crate::appointments::PENDING.into(),
            ..Default::default()
        });
        let rec = store.finalize(call, "ended").await;
        assert_eq!(rec.appointment.as_ref().map(|a| a.title.as_str()), Some("看房"));
        let json = serde_json::to_value(&rec).unwrap();
        assert_eq!(json["appointment"]["status"], "pending");
        // A call without one has no key at all.
        let plain = store.start("pixel-1", "0922222222", 16000, "active").await.unwrap();
        let rec = store.finalize(plain, "ended").await;
        assert!(serde_json::to_value(&rec).unwrap().get("appointment").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_call_record_keeps_the_model_the_phone_reported() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-model-{}", Uuid::new_v4()));
        let serial = format!("pixel-model-{}", &Uuid::new_v4().simple().to_string()[..8]);
        crate::notify::remember_device(&serial, " Pixel 7a ");
        let store = CallStore::new(dir.clone(), true, false);
        let call = store.start(&serial, "0912345678", 16000, "active").await.unwrap();
        let id = call.id.clone();
        assert_eq!(store.live_calls().await.iter().find(|c| c.id == id).and_then(|c| c.phone_model.clone()).as_deref(), Some("Pixel 7a"));
        let rec = store.finalize(call, "ended").await;
        assert_eq!(rec.phone_model.as_deref(), Some("Pixel 7a"));
        // Kept on disk, so a later start (the phone not seen since) still names it.
        crate::notify::forget_device(&serial);
        let again = CallStore::new(dir.clone(), true, false);
        assert_eq!(again.get(&id).await.unwrap().phone_model.as_deref(), Some("Pixel 7a"));
        // A phone that never said its model: no key at all, as records were before.
        let unknown = store.start("pixel-model-none", "0922222222", 16000, "active").await.unwrap();
        let rec = store.finalize(unknown, "ended").await;
        assert!(serde_json::to_value(&rec).unwrap().get("phone_model").is_none());
        // An old record without the key still reads.
        let old: CallRecord = serde_json::from_value(serde_json::json!({
            "id": "old", "started_at": "2026-01-01T00:00:00Z", "ended_at": null, "serial": "pixel-10341", "caller_id": "",
            "duration_ms": 0, "status": "ended", "audio_path": null, "tts_audio_path": null, "uplink_bytes": 0, "tts_bytes": 0,
            "sample_rate": 16000, "events": []
        }))
        .unwrap();
        assert_eq!(old.phone_model, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_declined_call_picked_up_after_all_keeps_one_record() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-resume-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        let mut call = store.start("pixel-1", "0912345678", 16000, "reject_list").await.unwrap();
        call.push_event("reject_list_declined");
        call.set_sim(Some("tw".into()), Some(2));
        let id = call.id.clone();
        let rec = store.finalize(call, "ended").await;
        assert_eq!(rec.sim_sub_id, Some(2));
        // Still live: nothing to resume.
        let live = store.start("pixel-2", "0922222222", 16000, "active").await.unwrap();
        assert!(store.resume(&live.id, &[]).await.is_none());
        // The phone picked up anyway: the same record goes on.
        let mut again = store.resume(&id, &["reject_list_declined", "ended"]).await.unwrap();
        assert_eq!(again.id, id);
        assert!(again.has_event("reject_list") && !again.has_event("reject_list_declined"));
        assert_eq!(store.live_calls().await.iter().filter(|c| c.id == id).count(), 1);
        again.push_event("hello");
        let rec = store.finalize(again, "ended").await;
        assert_eq!(rec.sim_country.as_deref(), Some("tw"));
        assert_eq!(store.list().await.iter().filter(|c| c.id == id).count(), 1);
        assert!(store.get(&id).await.unwrap().ended_at.is_some());
        // A number said on the call to call back on.
        assert!(store.set_reply_contact(&id, "phone", "0933333333").await);
        assert!(!store.set_reply_contact(&id, "phone", "0944444444").await);
        assert_eq!(store.get(&id).await.unwrap().reply_contact.as_deref(), Some("0933333333"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn call_matches_status_caller_and_transcript() {
        let rec = CallRecord {
            id: "abc".into(),
            started_at: "2026-08-03T01:00:00Z".into(),
            ended_at: None,
            serial: "pixel-10144".into(),
            caller_id: "+886912345678".into(),
            duration_ms: 1000,
            status: "blocked_spam".into(),
            audio_path: None,
            tts_audio_path: None,
            ai_audio_path: None,
            remote_audio_path: None,
            uplink_bytes: 0,
            tts_bytes: 0,
            sample_rate: 16000,
            events: vec!["ringing".into()],
            voicemail_path: Some("2026-08-03/abc_vm.wav".into()),
            vm_duration_ms: 5000,
            reply_method: None,
            reply_contact: None,
            contact_verified: false,
            summary: None,
            echo_free: None,
            appointment: None,
            sim_country: None,
            sim_sub_id: None,
            phone_model: None,
            scam: None,
            scam_feedback: None,
            ended_by: None,
            ended_why: None,
            went_on: false,
        };
        let mut transcripts = std::collections::HashMap::new();
        transcripts.insert("abc".into(), "請回撥明天開會".into());

        assert!(call_matches(
            &rec,
            &CallListFilter {
                status: Some("blocked_spam".into()),
                ..Default::default()
            },
            None
        ));
        assert!(!call_matches(
            &rec,
            &CallListFilter {
                status: Some("ended".into()),
                ..Default::default()
            },
            None
        ));
        assert!(call_matches(
            &rec,
            &CallListFilter {
                caller: Some("912345".into()),
                ..Default::default()
            },
            None
        ));
        assert!(call_matches(
            &rec,
            &CallListFilter {
                q: Some("開會".into()),
                ..Default::default()
            },
            Some(&transcripts)
        ));
        assert!(call_matches(
            &rec,
            &CallListFilter {
                has_voicemail: Some(true),
                serial: Some("10144".into()),
                ..Default::default()
            },
            None
        ));
        assert!(call_matches(
            &rec,
            &CallListFilter {
                has_transcript: Some(true),
                ..Default::default()
            },
            Some(&transcripts)
        ));
        assert!(!call_matches(
            &rec,
            &CallListFilter {
                has_transcript: Some(true),
                ..Default::default()
            },
            None
        ));
        assert!(call_matches(
            &rec,
            &CallListFilter {
                has_transcript: Some(false),
                ..Default::default()
            },
            None
        ));
    }
}

#[cfg(test)]
mod review_t4_tests {
    use super::*;

    /// A blocked number declined while it rang and a call turned away during
    /// another call never count as live (the deploy waits for
    /// active_call_count=0), also when the phone sends `incoming` twice.
    #[tokio::test]
    async fn declined_and_call_waiting_records_never_count_as_live() {
        let dir = std::env::temp_dir().join(format!("bageo-review-t4-{}", Uuid::new_v4()));
        let store = CallStore::new(dir.clone(), true, false);
        for status in ["reject_list", "reject_list", "call_waiting_rejected"] {
            let mut call = store.start("pixel-1", "0912345678", 16000, status).await.unwrap();
            assert!(store.live_calls().await.is_empty(), "{status} counted live while open");
            call.push_event("reject_list_declined");
            let rec = store.finalize(call, "ended").await;
            assert!(rec.ended_at.is_some());
            assert!(store.live_calls().await.is_empty());
        }
        // An old app picked the declined call up: live while it plays, not after.
        let first = store.list().await.iter().find(|c| c.status == "ended").unwrap().id.clone();
        let again = store.resume(&first, &["reject_list_declined", "ended"]).await.unwrap();
        assert_eq!(store.live_calls().await.len(), 1);
        store.finalize(again, "ended").await;
        assert!(store.live_calls().await.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn corrupt_index_is_quarantined_and_scam_feedback_survives_finalize() {
        let dir = std::env::temp_dir().join(format!("bageo-calls-nl1-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.json"), "{broken json").unwrap();
        let store = CallStore::new(dir.clone(), true, false);
        assert!(store.list().await.is_empty());
        let quarantined = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("index.unreadable-"));
        assert!(quarantined, "corrupt index.json must be renamed aside");

        let call = store.start("pixel-1", "0912345678", 16000, "ended").await.unwrap();
        let cid = call.id.clone();
        assert!(store.set_scam_feedback(&cid, "not_sales").await.is_some());
        let rec = store.finalize(call, "ended").await;
        assert_eq!(rec.scam_feedback.as_deref(), Some("not_sales"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
