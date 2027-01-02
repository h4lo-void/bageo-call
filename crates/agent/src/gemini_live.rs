// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Google Gemini Live API (WebSocket) for DTMF-1 realtime voice.
//!
//! Protocol: BidiGenerateContent over WSS (AI Studio / Gemini API key).
//! Input audio: PCM s16le mono 16 kHz. Output: PCM s16le mono 24 kHz (resampled to phone rate).
//! Never log API keys.

use anyhow::{bail, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tracing::{info, warn};

use crate::core_pack::words::gemini_live::{
    ACK_CHARS, ACK_WORDS, CALLBACK_NOT_SPEECH, CALLER_WRAPS_UP_PARTICLES, HAS_RELAY_MATTER_MARKS, LATIN_LANG_WORDS,
    LOOKS_LIKE_BACKCHANNEL_MARKS, LOOKS_LIKE_GOODBYE_MARKS, LOOKS_LIKE_NOTED_ACK_MARKS, LOOKS_LIKE_OPENING_ASK_MARKS,
    LOOKS_LIKE_RELAY_VERB_MARKS, NARRATION_MARKS, NARRATION_OPENERS, OWNER_STATUS_CONTENT_END, OWNER_STATUS_CONTENT_PREFIX,
};
#[cfg(test)]
use crate::core_pack::words::gemini_live::{
    CALLER_OPENERS, HK_NEW_SIM_MARKS, KR_PROMPTS, PROMPT_ABROAD, PROMPT_BEWARE, PROMPT_WORDS, TW_HIDDEN_MARKS, TW_HIDDEN_WORDS,
    TW_WORDS,
};
use crate::hold_music::resample_s16le_mono_pub;
use crate::log_text::Said;

// The words are in the prompt book (data/prompts/<language>.json); these are their handles.
crate::prompt_book::prompt_texts! {
    /// Sentences of the built-in persona prompt that sales / scam stalling swaps
    /// out (the long ones they replace are the `PERSONA_*_LINE` / `_BLOCK` below).
    pub(crate) PERSONA_SALES_REJECT_DEFAULT = "zh-TW/live_persona_sales_reject_default";
    pub(crate) PERSONA_HOLD_OFF_DEFAULT = "zh-TW/live_persona_hold_off_default";
    pub(crate) PERSONA_END_DEFAULT = "zh-TW/live_persona_end_default";
    /// The language line of [`default_persona_prompt`]: spoken Chinese, and a
    /// caller who speaks another language gets that language.
    pub(crate) PERSONA_LANGUAGE_LINE = "zh-TW/live_persona_language_line";
    /// The language line of [`legacy_persona_prompt`].
    pub(crate) PERSONA_LANGUAGE_LINE_LEGACY = "zh-TW/live_persona_language_line_legacy";
    /// Taiwan carriers open every international call with a recorded warning; the
    /// model took it for a robocall and said 「喔不用了，掰掰」 before the real
    /// caller spoke. This note tells it to ignore the warning.
    pub PERSONA_CARRIER_NOTE = "zh-TW/live_persona_carrier_note";
    /// A caller who cannot hear us keeps saying hello: answer with a whole sentence.
    pub PERSONA_HELLO_LOOP_NOTE = "zh-TW/live_persona_hello_loop_note";
    /// Times, amounts and numbers the caller gives are read back once as a
    /// question: speech-to-text garbles fast speech (「四點半」 came through as
    /// 「字點看可以」 and was taken for four o'clock). Added after every prompt
    /// of a normal call, edited ones too, never to the sales / scam stalling one;
    /// it names itself the exception to 「不要把對方的話整段覆述」.
    pub PERSONA_READBACK_NOTE = "zh-TW/live_persona_readback_note";
    /// Fixed guard appended to every persona prompt (not editable from the UI).
    /// `{owner}` = setting `owner_name`. A card desk asking whether a purchase
    /// was the owner's gets neither a yes nor a no (the AI cannot know; 「我那時在
    /// 睡覺」 got a real card blocked or a fraud case opened) and no agreement to
    /// block or dispute anything: the owner checks with the bank himself.
    /// `{ai_identity}` = nothing on a normal call (it speaks as the owner), the
    /// stalling line once the call is judged (see `prompts::Pack::guard`).
    pub PERSONA_GUARD = "zh-TW/live_persona_guard";
    /// Sentence of the default persona prompt that sales / scam stalling replaces.
    pub(crate) PERSONA_SALES_REJECT_LINE = "zh-TW/live_persona_sales_reject_line";
    /// Lines of the default persona prompt that let the model brush a caller off
    /// politely ("let me think about it", "I'll check later", "okay, got it", a
    /// goodbye when they wrap up). Right for a normal call; in a sales / scam call
    /// they end it — several of them in a row and the caller leaves —
    /// so [`StallPrompt::Full`] swaps them for the stall wording.
    pub(crate) PERSONA_ACK_LINE = "zh-TW/live_persona_ack_line";
    pub(crate) PERSONA_ACK_STALL = "zh-TW/live_persona_ack_stall";
    pub(crate) PERSONA_HOLD_OFF_LINE = "zh-TW/live_persona_hold_off_line";
    pub(crate) PERSONA_HOLD_OFF_STALL = "zh-TW/live_persona_hold_off_stall";
    pub(crate) PERSONA_END_BLOCK = "zh-TW/live_persona_end_block";
    pub(crate) PERSONA_END_STALL = "zh-TW/live_persona_end_stall";
    /// Leads the stall prompt: the block at the end outranks everything above it.
    pub(crate) PERSONA_STALL_HEAD = "zh-TW/live_persona_stall_head";
    /// Sales / scam stalling: no time limit, keep the caller going round in circles
    /// (ask about every term of the offer) and, when they say bye, come up with
    /// another question so they cannot hang up. Appended when the call is judged.
    /// The model must not check the caller out (name, extension, case number,
    /// "how do I know you are real"): that tells a scammer he is caught and he
    /// hangs up. Instead: interested, slow, chatty, always the one driving with a
    /// question he has to talk long about. There is no per-reply formula (half a
    /// sentence + one question, every turn) — a goal, a character and a box of
    /// moves the model picks from and mixes itself.
    pub PERSONA_STALL_BLOCK = "zh-TW/live_persona_stall_block";
    /// Replaces the reject line until the call is judged (then the session rotates
    /// to [`StallPrompt::Full`]).
    pub(crate) PERSONA_SALES_LISTEN_LINE = "zh-TW/live_persona_sales_listen_line";
    ZH_LIVE_LEGACY_PERSONA_PROMPT = "zh-TW/live_legacy_persona_prompt";
    ZH_LIVE_DEFAULT_SYSTEM_PROMPT = "zh-TW/live_default_system_prompt";
    EN_LIVE_CALLBACK_KICK_CLIENT_CONTENT = "en/live_callback_kick_client_content";
    EN_LIVE_CALLBACK_UNHEARD_CLIENT_CONTENT_1 = "en/live_callback_unheard_client_content_1";
    EN_LIVE_CALLBACK_UNHEARD_CLIENT_CONTENT_2 = "en/live_callback_unheard_client_content_2";
    ZH_LIVE_CLARIFY_OR_RECAP_KICK_TEXT = "zh-TW/live_clarify_or_recap_kick_text";
    ZH_LIVE_GREET_KICK_STYLE_HI_NOTE = "zh-TW/live_greet_kick_style_hi_note";
    ZH_LIVE_GREET_KICK_STYLE_HELLO_LEAVE_MESSAGE = "zh-TW/live_greet_kick_style_hello_leave_message";
    ZH_LIVE_GREET_KICK_STYLE_LISTENING = "zh-TW/live_greet_kick_style_listening";
    ZH_LIVE_GREET_KICK_STYLE_HALLO = "zh-TW/live_greet_kick_style_hallo";
    ZH_LIVE_GREET_KICK_STYLE_STATE_REASON = "zh-TW/live_greet_kick_style_state_reason";
    ZH_LIVE_GREET_KICK_STYLE_AWAY = "zh-TW/live_greet_kick_style_away";
    ZH_LIVE_GREET_KICK_OPEN = "zh-TW/live_greet_kick_open";
    ZH_LIVE_GREET_KICK_OPEN_WITH_STATUS = "zh-TW/live_greet_kick_open_with_status";
    ZH_LIVE_STATUS_RETRY_KICK = "zh-TW/live_status_retry_kick";
    ZH_LIVE_OWNER_STATUS_BLOCK = "zh-TW/live_owner_status_block";
    ZH_LIVE_DEFAULT_PERSONA_PROMPT = "zh-TW/live_default_persona_prompt";
}

const DEFAULT_MODEL: &str = LIVE4_MODEL;
const WS_BASE: &str =
    "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const SETUP_TIMEOUT: Duration = Duration::from_secs(8);
/// Require at least one Gemini PCM frame to be delivered into the media WS soon after unmute.
const FIRST_DELIVERY_TIMEOUT: Duration = Duration::from_secs(5);
const FIRST_DELIVERY_RETRY_AFTER: Duration = Duration::from_millis(2_500);
const KICK_SEND_TIMEOUT: Duration = Duration::from_secs(2);
const SETUP_SEND_TIMEOUT: Duration = Duration::from_secs(2);
const API_SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// Opening a call's session, every key tried included, takes no longer than
/// one key could: connect, send the setup, wait for it.
const OPEN_KEYS_BUDGET: Duration = CONNECT_TIMEOUT
    .saturating_add(SETUP_SEND_TIMEOUT)
    .saturating_add(SETUP_TIMEOUT);
/// A fresh session mid-call (the sound waits meanwhile), every key tried included.
const ROTATE_KEYS_BUDGET: Duration = Duration::from_secs(10);
/// Less time than this left: no other key is tried.
const KEY_TRY_MIN: Duration = Duration::from_secs(1);
/// How long after the follow-up reply finishes we wait for late input
/// transcription before settling a deferred opening-followup check when
/// Gemini Live omits a `finished` marker. Long enough for lagging input STT
/// (typically 0.5-2 s behind `turnComplete`), short enough that a genuine
/// drift reminder still lands even if the caller stays quiet.
const OPENING_FOLLOWUP_SETTLE_WAIT: Duration = Duration::from_secs(4);
/// Backoff before retrying a language switch or drift note whose WebSocket
/// write failed, so a flaky send does not spin on the 20 ms loop tick.
const LANG_NOTE_RETRY_WAIT: Duration = Duration::from_millis(200);
/// The same for the owner's note (it stays queued; live_feed drops it after 90 s).
const OWNER_NOTE_RETRY_WAIT: Duration = Duration::from_millis(500);

/// Uplink chunk size to Gemini (~40 ms @ 16 kHz mono s16le).
const UPLINK_CHUNK_MS: u32 = 40;
/// After caller voice, this much silence → local activityEnd (force turn).
/// Was 320ms — Chinese mid-phrase pauses were cut → model heard fragments and
/// kept saying it could not hear. 700ms is still above that fragment cut; 1000ms left
/// Gemini waiting ~10s when local EOU never fired (quiet PSTN, no activityStart).
const LOCAL_EOU_SILENCE_MS: u32 = 700;
/// RMS threshold on 16 kHz s16le for local VAD (phone uplink). Quiet PSTN
/// peaks ~580; 220 dropped too many frames and blocked activityStart.
const LOCAL_VAD_RMS: f32 = 180.0;
/// Minimum voiced ms before we open activity (arm turn).
const LOCAL_MIN_VOICE_MS: u32 = 200;
/// Do not force EOU until the caller has spoken at least this long in the turn.
/// 450ms covers short phrases of about three syllables.
const LOCAL_MIN_TURN_VOICE_MS: u32 = 450;
/// A lone short word (「喂？」, "yes", "okay", "mm": the 200–450 ms of voice that opened
/// the activity) is a whole turn too — end it after this longer pause. Without it
/// the activity stayed open until the caller said more (or 15 s): a caller's
/// 「喂？」 (240 ms) got no answer, a second one was answered 1.8 s late,
/// their next short word never was → they hung up.
const LOCAL_SHORT_TURN_EOU_SILENCE_MS: u32 = 1_000;
/// Gemini's own turn detection (setting `gemini_server_vad`): silence after the
/// caller's speech before the server ends the turn (Google default ≈ 800 ms).
const SERVER_VAD_SILENCE_MS: u32 = 700;
// Short exchanges on an outgoing errand. Without a confirmed greeting or
// acknowledgement a lone syllable may still be part of a time or number.
const ERRAND_VAD_SILENCE_MS: u32 = 500;
const STALL_SERVER_VAD_SILENCE_MS: u32 = 950;
/// Barge-in (echo-free phones): this much caller voice over our playback stops
/// it — a short backchannel ("mm", "okay", "yeah, right") does not. Until then
/// Gemini does not hear them either: its own VAD cut the reply at the first
/// sound (on one call 4 replies in 55 s, one after 0.35 s by a quiet "okay").
/// 480 ms still cut a reply on a two-word backchannel; people talking over us for
/// real go on for seconds.
const BARGE_IN_VOICE_MS: u32 = 800;
/// The caller took the floor but our reply is all generated and this close to
/// its end: let it finish instead of chopping the last words.
const BARGE_IN_FINISH_MS: u64 = 1_000;
/// Our audio is still in the caller's ear this long after the phone played its
/// last frame (AudioTrack buffer + the cellular leg, both ways).
const OVERLAP_AUDIBLE_TAIL: Duration = Duration::from_millis(400);
/// Caller audio held back while our reply is audible: this much before their
/// voice starts…
const OVERLAP_PREROLL_MS: u32 = 300;
/// …and at most this much in all.
const OVERLAP_HOLD_MS: u32 = 2_000;
/// A short word over the end of our reply ("okay", "right", "bye") is their answer:
/// passed on to Gemini if it came this close to the end; earlier ones are dropped.
const OVERLAP_TAIL_ANSWER: Duration = Duration::from_millis(1_200);
/// While the caller (or the carrier's international-call prompt) is talking the
/// model cannot answer, so the first-audio watchdog pauses — up to this much.
const FIRST_DELIVERY_CALLER_GRACE_MAX: Duration = Duration::from_secs(12);
/// Caller counts as still talking this long after their last voiced frame.
const FIRST_DELIVERY_CALLER_HOLD: Duration = Duration::from_millis(1_200);
/// Held (pre-pickup) opening that came back text-only: ask again at most this
/// often before the dialogue opens (each try ≈ 0.5 s; a ring lasts ~3 s).
const WARM_TEXT_ONLY_REKICKS: u32 = 3;
/// Before activityStart, do not zero voiced_ms on every sub-threshold frame.
/// Only a run of this much continuous silence resets the accumulator (quiet
/// PSTN dips). Instant reset never reached LOCAL_MIN_VOICE_MS → no
/// activityStart → no activityEnd → Gemini waits ~10s.
const LOCAL_PRE_ACTIVITY_HANGOVER_MS: u32 = 350;
/// Target RMS for uplink AGC into Gemini (s16le full-scale ~32768).
const UPLINK_TARGET_RMS: f32 = 4500.0;
/// Real caller speech arrives at ~100–500 RMS (measured) with a
/// near-digital-silence floor; 16× is safe now that our own echo is gated to
/// zeros upstream (main.rs `uplink_is_echo`) instead of being boosted.
const UPLINK_GAIN_MAX: f32 = 16.0;
/// Raw (pre-AGC) minimum for a voiced frame (= where the AGC starts lifting).
/// Phones keep the earpiece at min so callers arrive at ~100–500
/// RMS over a ~1 RMS digital floor; at max earpiece volume line noise of
/// ~20–200 RMS read as endless "voice" — the floor ratio below covers that.
const LOCAL_VAD_RAW_MIN_RMS: f32 = 40.0;
/// Voiced frames must also sit this far above the line-noise floor (≈ +9.5 dB).
const LOCAL_VAD_FLOOR_RATIO: f32 = 3.0;
/// Cap for the floor-derived threshold so a mis-tracked floor cannot deafen VAD
/// (real speech at max capture volume is ~3000–6000 RMS).
const LOCAL_VAD_RAW_MAX_THRESHOLD: f32 = 1_500.0;
/// Noise floor = min raw RMS over this much recent (non-gated) uplink.
const LOCAL_NOISE_FLOOR_WINDOW_MS: u32 = 2_400;
/// Floor is trusted only after this much history (else just the raw minimum).
const LOCAL_NOISE_FLOOR_MIN_HISTORY_MS: u32 = 600;
/// Uplink held while no activity is open and sent right after activityStart:
/// VAD needs ~180–480 ms of voice to confirm, and with manual activity Gemini
/// only hears what follows activityStart — the first syllable used to be lost.
const LOCAL_PREROLL_MS: u32 = 600;
/// Force activityEnd after this long in one activity (noise that never drops
/// under the VAD gate must not leave Gemini waiting forever).
const LOCAL_MAX_ACTIVITY_MS: u32 = 15_000;

/// Min-statistics line-noise tracker over recent uplink frames.
/// Gated (all-zero) frames are skipped by the caller.
#[derive(Default)]
struct NoiseFloor {
    hist: std::collections::VecDeque<(f32, u32)>,
    total_ms: u32,
}

impl NoiseFloor {
    fn push(&mut self, rms: f32, frame_ms: u32) {
        self.hist.push_back((rms, frame_ms));
        self.total_ms = self.total_ms.saturating_add(frame_ms);
        while self.total_ms > LOCAL_NOISE_FLOOR_WINDOW_MS && self.hist.len() > 1 {
            if let Some((_, ms)) = self.hist.pop_front() {
                self.total_ms = self.total_ms.saturating_sub(ms);
            }
        }
    }

    fn floor(&self) -> f32 {
        if self.total_ms < LOCAL_NOISE_FLOOR_MIN_HISTORY_MS {
            return 0.0;
        }
        self.hist
            .iter()
            .map(|(r, _)| *r)
            .fold(f32::INFINITY, f32::min)
            .min(f32::MAX)
    }

    /// Raw RMS a frame needs to count as caller voice.
    fn voice_threshold(&self) -> f32 {
        (self.floor() * LOCAL_VAD_FLOOR_RATIO)
            .min(LOCAL_VAD_RAW_MAX_THRESHOLD)
            .max(LOCAL_VAD_RAW_MIN_RMS)
    }
}

/// Append to the pre-activity hold buffer, keeping only the newest `cap` bytes.
fn push_preroll(buf: &mut Vec<u8>, pcm: &[u8], cap: usize) {
    buf.extend_from_slice(pcm);
    if buf.len() > cap {
        let drop = (buf.len() - cap) & !1;
        buf.drain(..drop);
    }
}

/// Echo-free line: what the caller says while our reply is still in their ear.
/// It is kept from Gemini (which gets silence) until it is clearly more than a
/// backchannel — people do not stop mid-word for an "mm".
#[derive(Default)]
struct OverlapHold {
    held: Vec<u8>,
    /// Current run of voice and the quiet since its last voiced frame.
    run_ms: u32,
    quiet_ms: u32,
    /// Longest run since our reply started.
    best_ms: u32,
    voice_at: Option<tokio::time::Instant>,
}

/// What became of the held audio once our reply was over.
#[derive(Debug, PartialEq)]
enum OverlapEnd {
    Nothing,
    /// A word on the end of our reply is the caller's answer: `held` goes to
    /// Gemini; `open` = (voiced, quiet) ms when they are still talking.
    Answer { held: Vec<u8>, voiced_ms: u32, open: Option<(u32, u32)> },
    /// An earlier backchannel was not meant for us: dropped.
    Backchannel { voiced_ms: u32 },
}

impl OverlapHold {
    fn reset(&mut self) {
        self.held.clear();
        self.run_ms = 0;
        self.quiet_ms = 0;
        self.best_ms = 0;
        self.voice_at = None;
    }

    /// One caller frame (16 kHz s16le) over our reply. `Some((held, voiced_ms))`
    /// once they have talked [`BARGE_IN_VOICE_MS`] in a row: they took the floor
    /// and Gemini gets everything from just before their first syllable.
    fn push(
        &mut self,
        pcm: &[u8],
        voice: bool,
        frame_ms: u32,
        now: tokio::time::Instant,
    ) -> Option<(Vec<u8>, u32)> {
        let bytes = |ms: u32| (16_000usize * ms as usize / 1000) * 2;
        let keep = self
            .voice_at
            .is_some_and(|t| now.saturating_duration_since(t) <= OVERLAP_TAIL_ANSWER);
        push_preroll(
            &mut self.held,
            pcm,
            bytes(if keep || voice { OVERLAP_HOLD_MS } else { OVERLAP_PREROLL_MS }),
        );
        if voice {
            self.run_ms = self.run_ms.saturating_add(frame_ms);
            self.best_ms = self.best_ms.max(self.run_ms);
            self.quiet_ms = 0;
            self.voice_at = Some(now);
        } else {
            self.quiet_ms = self.quiet_ms.saturating_add(frame_ms);
            if self.quiet_ms >= LOCAL_PRE_ACTIVITY_HANGOVER_MS {
                self.run_ms = 0;
            }
        }
        if self.run_ms < BARGE_IN_VOICE_MS {
            return None;
        }
        let voiced_ms = self.run_ms;
        let held = std::mem::take(&mut self.held);
        self.reset();
        Some((held, voiced_ms))
    }

    /// Our reply is over (or the caller's turn is open anyway).
    fn end(&mut self, now: tokio::time::Instant) -> OverlapEnd {
        let held = std::mem::take(&mut self.held);
        let recent = self
            .voice_at
            .is_some_and(|t| now.saturating_duration_since(t) <= OVERLAP_TAIL_ANSWER);
        let out = if self.best_ms < LOCAL_MIN_VOICE_MS {
            OverlapEnd::Nothing
        } else if recent {
            let open = (self.quiet_ms < LOCAL_PRE_ACTIVITY_HANGOVER_MS)
                .then_some((self.run_ms, self.quiet_ms));
            OverlapEnd::Answer { held, voiced_ms: self.best_ms, open }
        } else {
            OverlapEnd::Backchannel { voiced_ms: self.best_ms }
        };
        self.reset();
        out
    }

    fn is_idle(&self) -> bool {
        self.held.is_empty() && self.best_ms == 0
    }
}

pub fn default_model() -> &'static str {
    DEFAULT_MODEL
}

/// Default prebuilt voice (Gemini Live speechConfig). Accent is mainly from
/// system prompt language; voice name only changes timbre (Aoede/Kore/Puck/…).
pub fn default_voice_name() -> &'static str {
    "Charon"
}

/// One line of the preview must come back within this.
const PREVIEW_LINE_TIMEOUT: Duration = Duration::from_secs(15);

/// Speak `lines` in `voice` on one short Live session (a turn per line), at
/// `phone_sr` and with a call's downlink processing — the settings page's preview.
pub async fn speak_lines(
    lang: crate::locale::Lang,
    api_key: &str,
    model: &str,
    thinking_level: &str,
    voice: &str,
    lines: &[&str],
    phone_sr: u32,
) -> Result<Vec<Vec<u8>>> {
    speak_lines_as(lang, &crate::prompts::pack(lang).preview_system, api_key, model, thinking_level, voice, lines, phone_sr).await
}

/// [`speak_lines`] with another speaker (`system`), e.g. the announcement voice.
#[allow(clippy::too_many_arguments)]
pub async fn speak_lines_as(
    lang: crate::locale::Lang,
    system: &str,
    api_key: &str,
    model: &str,
    thinking_level: &str,
    voice: &str,
    lines: &[&str],
    phone_sr: u32,
) -> Result<Vec<Vec<u8>>> {
    Ok(speak_lines_heard(lang, system, api_key, model, thinking_level, voice, lines, phone_sr, false)
        .await?
        .into_iter()
        .map(|(pcm, _)| pcm)
        .collect())
}

/// [`speak_lines_as`], each line with what Gemini says it spoke (its output
/// transcription) when `transcribe` — to check a recording says the line.
#[allow(clippy::too_many_arguments)]
pub async fn speak_lines_heard(
    lang: crate::locale::Lang,
    system: &str,
    api_key: &str,
    model: &str,
    thinking_level: &str,
    voice: &str,
    lines: &[&str],
    phone_sr: u32,
    transcribe: bool,
) -> Result<Vec<(Vec<u8>, String)>> {
    speak_lines_coded(lang, system, api_key, model, thinking_level, voice, lines, phone_sr, transcribe.then(|| crate::locale::phrases(lang).stt)).await
}

/// [`speak_lines_heard`] with the language code the transcription is asked for
/// (`None` = no transcription): the recordings of voice packs pass an official
/// Gemini Live code ([bageo_packs::data::OFFICIAL_LANGS]).
#[allow(clippy::too_many_arguments)]
pub async fn speak_lines_coded(
    lang: crate::locale::Lang,
    system: &str,
    api_key: &str,
    model: &str,
    thinking_level: &str,
    voice: &str,
    lines: &[&str],
    phone_sr: u32,
    transcribe_in: Option<&str>,
) -> Result<Vec<(Vec<u8>, String)>> {
    let transcribe = transcribe_in.is_some();
    let key = api_key.trim();
    if key.is_empty() {
        bail!("Gemini API key is not set");
    }
    let model = match model.trim() {
        "" => DEFAULT_MODEL,
        m => m,
    };
    let model_path = if model.starts_with("models/") {
        model.to_string()
    } else {
        format!("models/{model}")
    };
    // One retry: right after an agent restart the first connects failed with
    // "Network is unreachable".
    let mut connected = None;
    for attempt in 0..2 {
        match tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(ws_url(key))).await {
            Ok(Ok((ws, _))) => {
                connected = Some(ws);
                break;
            }
            Ok(Err(e)) if attempt == 1 => bail!(
                "cannot reach Gemini: {}",
                without_key(&format!("{e:#}"), key)
            ),
            Err(_) if attempt == 1 => bail!("connecting to Gemini timed out"),
            _ => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
    let Some(ws) = connected else { bail!("cannot reach Gemini") };
    let (mut sink, mut stream) = ws.split();
    let mut setup = json!({
        "setup": {
            "model": model_path,
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } } }
            },
            "systemInstruction": { "parts": [{ "text": system }] }
        }
    });
    if let Some(level) = live_thinking_level(model, thinking_level) {
        tools::set_thinking(&mut setup, Some(level));
    }
    if let Some(code) = transcribe_in {
        if let Some(s) = setup.pointer_mut("/setup").and_then(|x| x.as_object_mut()) {
            s.insert(
                "outputAudioTranscription".into(),
                json!({ "languageCodes": [code] }),
            );
        }
    }
    send_text_before_deadline(
        &mut sink,
        setup.to_string(),
        tokio::time::Instant::now() + SETUP_SEND_TIMEOUT,
        "gemini preview setup send",
    )
    .await?;
    let deadline = tokio::time::Instant::now() + SETUP_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, stream.next()).await {
            Ok(Some(Ok(WsMessage::Close(frame)))) => {
                bail!("Gemini refused this setup (voice {voice}, model {model}): {frame:?}")
            }
            Ok(Some(Ok(msg))) => {
                let Some(t) = text_from_ws(msg) else { continue };
                if t.contains("setupComplete") || t.contains("setup_complete") {
                    break;
                }
                if let Some(err) = serde_json::from_str::<Value>(&t).ok().and_then(|v| v.get("error").cloned()) {
                    bail!("Gemini setup error: {err}");
                }
            }
            Ok(Some(Err(e))) => bail!("Gemini connection error: {e}"),
            Ok(None) => bail!("Gemini closed the connection"),
            Err(_) => bail!("Gemini setup timed out"),
        }
    }
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let mut pcm: Vec<u8> = Vec::new();
        let mut heard = String::new();
        // A turn sometimes comes back as a transcript only (no audio): ask again.
        for _ in 0..2 {
            heard.clear();
            let turn = json!({
                "clientContent": {
                    "turns": [{ "role": "user", "parts": [{ "text": crate::prompts::pack(lang).read_line.replace("{line}", line) }] }],
                    "turnComplete": true
                }
            });
            send_text_before_deadline(
                &mut sink,
                turn.to_string(),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini preview line send",
            )
            .await?;
            let mut deadline = tokio::time::Instant::now() + PREVIEW_LINE_TIMEOUT;
            let mut spoken = false;
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(left, stream.next()).await {
                    Ok(Some(Ok(msg))) => {
                        let Some(v) = text_from_ws(msg).and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        else {
                            continue;
                        };
                        if let Some(t) = output_transcription_text(&v) {
                            heard.push_str(t);
                        }
                        handle_server_msg(&v, phone_sr, &mut |c: Vec<u8>| pcm.extend_from_slice(&c));
                        if v.pointer("/serverContent/turnComplete").and_then(|x| x.as_bool()) == Some(true) {
                            if !transcribe {
                                break;
                            }
                            // The transcript of a short line can come after the turn ends.
                            if !spoken {
                                spoken = true;
                                deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
                            }
                        }
                    }
                    Ok(Some(Err(e))) => bail!("Gemini connection error: {e}"),
                    Ok(None) => bail!("Gemini closed the connection"),
                    Err(_) => break,
                }
            }
            if !pcm.is_empty() {
                break;
            }
        }
        if pcm.is_empty() {
            bail!("Gemini produced no audio with voice {voice}");
        }
        out.push((pcm, heard));
    }
    let _ = sink.send(WsMessage::Close(None)).await;
    Ok(out)
}

pub const OWNER_STATUS_MAX_CHARS: usize = 400;
pub const OWNER_STATUS_BEGIN: &str = "【目前狀態（必須先說）】";
#[cfg(test)]
const OLD_OWNER_STATUS_CONTENT_PREFIX: &str = "內容：";
#[cfg(test)]
const OLD_OWNER_STATUS_CONTENT_END: &str = "說完再用一兩句請對方說要轉達什麼。";

/// Strip controls and cap length for the desk-status note shown in greetings.
pub fn sanitize_owner_status(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    crate::errands::take_graphemes(cleaned.trim(), OWNER_STATUS_MAX_CHARS)
}

/// Rewrite stored/default opening rules that tell the model to skip or paraphrase.
fn neutralize_opening_conflicts(system: &str) -> String {
    system
        .replace(
            "不要念稿。",
            "不要念客服稿；但目前狀態原文一定要講。",
        )
        .replace(
            "即使內部指示要立刻問好，也要自己換說法，不要照唸罐頭句。",
            "即使內部指示要立刻問好，也要自己換說法，不要照唸罐頭句。若指示含目前狀態原文，必須講出原文，不准省略。",
        )
        .replace(
            "不要逐字背例句。若對方已直接說事由可跳過開場。",
            "開場例句可換措辭，但目前狀態原文不准省略。即使對方已經開口，仍必須先講完現況再回應。",
        )
        .replace(
            "1）開場後聽對方說（若對方已直接說事由可跳過開場）。",
            "1）開場第一句必須先講目前狀態原文，再聽對方說。",
        )
        .replace(
            "開場對方只說「喂／你好」時：只問好，不要說再見、不要空轉達。",
            "開場對方只說「喂／你好」時：仍要先講目前狀態，再請對方留話；不要說再見、不要空轉達。",
        )
        .replace(
            "若對方已直接說事由可跳過開場。",
            "即使對方已直接說事由，仍必須先講完目前狀態再回應。",
        )
}

/// Prepend a hard "current status" block (「目前狀態」) and neutralize skip/paraphrase opening rules.
pub fn with_owner_status(system: &str, enabled: bool, text: &str) -> String {
    let status = sanitize_owner_status(text);
    if !enabled || status.is_empty() {
        return system.to_string();
    }
    let base = neutralize_opening_conflicts(system);
    ZH_LIVE_OWNER_STATUS_BLOCK.fill(&[
        ("status_begin", &OWNER_STATUS_BEGIN),
        ("content_prefix", &*OWNER_STATUS_CONTENT_PREFIX),
        ("status", &status),
        ("content_end", &*OWNER_STATUS_CONTENT_END),
        ("base", &base),
    ])
}

/// Pull the desk-status note back out of a system prompt (empty if unset).
pub fn extract_owner_status(system: &str) -> String {
    let Some((_, after)) = system.split_once(*OWNER_STATUS_CONTENT_PREFIX) else {
        return String::new();
    };
    let body = after
        .split_once(*OWNER_STATUS_CONTENT_END)
        .map(|(body, _)| body)
        .unwrap_or(after);
    sanitize_owner_status(body)
}

/// True when output STT likely spoke the desk-status note (not a generic hello).
pub fn output_covers_owner_status(text: &str, status: &str) -> bool {
    let status = sanitize_owner_status(status);
    if status.is_empty() {
        return true;
    }
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let s: String = status.chars().filter(|c| !c.is_whitespace()).collect();
    if s.chars().count() >= 4 && t.contains(&s) {
        return true;
    }
    let s_chars: Vec<char> = s.chars().collect();
    let window_hits = |width: usize| -> usize {
        if s_chars.len() < width {
            return 0;
        }
        let mut hits = 0usize;
        let mut i = 0;
        while i + width <= s_chars.len() {
            let needle: String = s_chars[i..i + width].iter().collect();
            if t.contains(&needle) {
                hits += 1;
            }
            i += 1;
        }
        hits
    };
    if window_hits(4) >= 2 {
        return true;
    }
    // 「外送桌」is 3 chars; require two hits so「如果是」alone is not enough.
    window_hits(3) >= 2
}

pub fn default_system_prompt() -> std::borrow::Cow<'static, str> {
    // Keep short: Live model follows system text tightly.
    // Product: one topic-recap relay sentence before the goodbye (not a forced yes/no check).
    // Taiwan Mandarin / Traditional Chinese: accent via system/kick language (no speech-config field).
    ZH_LIVE_DEFAULT_SYSTEM_PROMPT.get()
}

// ---------------------------------------------------------------------------
// Persona mode: Gemini answers as the owner — no greeting WAV,
// no recap ritual, no goodbye WAV. Ends on a natural closing, the caller
// hanging up, or a long silence; there is no fixed clock.
// ---------------------------------------------------------------------------

/// The long Chinese persona prompt of releases up to the generic one
/// ([`default_persona_prompt`]). Kept only so that a copy saved from it still
/// counts as the built-in prompt (`prompts::is_unedited_default`).
///
/// Design notes, from what real calls showed:
/// - The model tends to answer instantly in flat, complete sentences with the
///   same stock phrases; the prompt asks for natural reactions, short
///   sentences and varied wording.
/// - Real matters are heard out in full: there are no deflection lines
///   ("I'm busy, I'll call you back") that would cut an important call short.
/// - No stereotyped character: an ordinary person on the phone, register
///   follows the caller (friend vs. bank vs. elder), particles only to take
///   the floor, no put-on accent.
/// - Nothing to look up mid-call, no hold lines ("let me check"), no
///   narrating what it is doing; unknown facts are neither confirmed nor
///   denied; a bare "okay / thanks" from the caller does not end the call.
/// - The prompt describes the situation and the few hard lines, and leaves the
///   rest to the model: own reactions, mood and opinions, length by situation,
///   small talk answered like a person (only things that matter stay unsaid).
pub(crate) fn legacy_persona_prompt() -> std::borrow::Cow<'static, str> {
    ZH_LIVE_LEGACY_PERSONA_PROMPT.get()
}

/// The built-in persona prompt: short and the same for every owner. It says
/// who the AI is, the feel of a phone call and the few lines it never crosses;
/// the owner's own situation goes into the prompt they write themselves.
/// The section titles stay (the opening instructions point at 【接起來】, the
/// prompt-leak check looks for 【你是誰】), and so do the three sentences that
/// sales / scam stalling swaps out ([`PERSONA_SALES_REJECT_DEFAULT`],
/// [`PERSONA_HOLD_OFF_DEFAULT`], [`PERSONA_END_DEFAULT`]).
pub fn default_persona_prompt() -> &'static str {
    static PROMPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PROMPT.get_or_init(|| {
        ZH_LIVE_DEFAULT_PERSONA_PROMPT.fill(&[
            ("language_line", &PERSONA_LANGUAGE_LINE),
            ("hold_off", &PERSONA_HOLD_OFF_DEFAULT),
            ("sales_reject", &PERSONA_SALES_REJECT_DEFAULT),
            ("end", &PERSONA_END_DEFAULT),
        ])
    })
}

/// The same line up to caf7bc4: it kept an English-speaking caller on Chinese. A
/// saved copy of that prompt still counts as the built-in one
/// (`prompts::is_unedited_default`).
pub(crate) const PERSONA_LANGUAGE_LINE_CAF7BC4: &str = "用台灣平常講的中文、繁體用詞；不要中國大陸的說法（不要「没事、行、挺好、回拨、咱们」）；不要講英文（OK 可以）。";

/// How a persona prompt treats sales / scam calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallPrompt {
    /// Stalling off: the default "no thanks" line (「喔不用了，謝謝」).
    Off,
    /// Stalling on, call not judged yet: just don't brush them off. Every call starts
    /// here — the full block is ~900 chars and stays out of normal calls.
    ListenFirst,
    /// Judged sales / scam: the rotated session carries the full block.
    Full,
}

/// Persona system prompt for one call (+ optional desk-status note, softly).
pub fn persona_system_prompt(
    custom: &str,
    owner_status_enabled: bool,
    owner_status: &str,
    stall: StallPrompt,
) -> String {
    // The running agent's language / style / owner; a call's own settings go
    // through `prompts::build` directly (`RuntimeSettings::call_prompt`).
    let active = crate::locale::active();
    crate::prompts::build(&crate::prompts::Ctx {
        lang: active.lang,
        assistant: active.assistant,
        owner_admits_ai: active.owner_admits_ai,
        owner: &active.owner,
        aliases: &active.owner_aliases,
        custom,
        status: if owner_status_enabled { owner_status } else { "" },
        stall,
        knowledge: "",
        about: None,
        carrier_note: active.lang == crate::locale::Lang::ZhTw,
        auto_language: false,
    })
}

pub(crate) mod key_ring;
pub(crate) mod errand_gate;
mod answer_out;
mod offer_hold;
mod voice_floor;
mod kick;
pub(crate) use kick::errand_opening_identity_line;
mod model;
pub(crate) mod tools;
mod lang_plan;
mod hour;
mod reply_redo;
mod recording;
mod carrier;
mod scam_ask;
mod stall;
use key_ring::{KeyRing, KeyTrouble, Tried};
use kick::{callback_kick_client_content, send_kick, status_retry_kick_client_content};
#[cfg(test)]
use kick::{
    greets_kick_client_content, greets_kick_client_content_for, greets_kick_style_index, greets_kick_user_text,
    greets_kick_user_text_for, opening_from_abroad, persona_kick_client_content, persona_kick_text, GREET_KICK_STYLES,
};
pub use model::{
    live_family, live_model_effective, live_thinking_level, model_gone, per_call_fallback_kind, per_call_fallback_model, LiveFamily,
    LIVE4_MODEL,
};
use model::{
    note_declaration_refused, note_live_model_effective, setup_retry_without_declarations, tool_answer_owes_reply, END_CALL_REFUSED,
    NON_BLOCKING_REFUSED,
};
#[cfg(test)]
use model::non_blocking_refused;
pub use lang_plan::{
    call_lang_plan_chosen, callback_lang_plan, cantonese_chosen, is_intl_caller, other_script_lang, CallLangPlan, Cantonese,
    CANTONESE_STT,
};
#[allow(unused_imports)]
pub use lang_plan::{call_lang_plan, call_lang_plan_for, other_lang_stt_of_country};
pub(crate) use lang_plan::{dialogue_in_other_language, own_tongue, plan_for_number};
use lang_plan::{call_language_for, carrier_note_due, turn_tells_language};
#[cfg(test)]
use lang_plan::{opening_lang_for, stt_codes};
pub use carrier::{expects_carrier_intl_prompt, IntlPromptCheck};
pub(crate) use carrier::looks_like_carrier_intl_prompt;
use carrier::{
    caller_spoke_in_reply_window, carrier_prompt_timing, intl_drops_model_audio, intl_gate_at_unmute, intl_gate_step_quiet,
    kick_after_carrier_prompt, only_carrier_prompt_so_far, prompt_reply_step, prompt_reply_window, prompt_tail_step,
    shown_with_plus_852, silence_turn_after_carrier_prompt, CarrierHeard, CarrierPromptFilter, PromptKick, PromptReplyStep,
    PromptTail, INTL_OPENING_HOLD,
};
#[cfg(test)]
use carrier::{
    intl_gate_step, CARRIER_PROMPT_QUIET, CARRIER_PROMPT_SPAN, HK_CARRIER_PROMPT_QUIET, OLD_CALLER_OPENERS, OLD_HK_NEW_SIM_MARKS,
    OLD_KR_PROMPTS, OLD_PROMPT_ABROAD, OLD_PROMPT_BEWARE, OLD_PROMPT_WORDS, OLD_TW_HIDDEN_MARKS, OLD_TW_HIDDEN_WORDS, OLD_TW_WORDS,
    PROMPT_REPLY_WAIT, PROMPT_TAIL_MAX,
};
pub(crate) use stall::{
    caller_said_scam_words, caller_words_back_a_scam, dialogue_is_sales_for, dialogue_own_matter, looks_like_own_matter,
    stall_keyword_hits,
};
#[cfg(test)]
pub(crate) use stall::dialogue_is_sales;
use scam_ask::{asking_part, code_word, everyday_word, hard_alone, office_names_one, own_code, said_hard, soft_asks, times_named, OwnCode};
use stall::{
    everyday_for_keywords, hits_point_to_sales, ordinary_call, sales_look_open, scenario_look_due, score_engages, stall_engages,
    stall_score_add,
};
#[cfg(test)]
use stall::{has_keyword, stall_keyword_weight};

/// Openings this program puts on a turn it sends, and the language-note titles.
/// ASCII is lower case: the search text is ASCII-lowercased, which keeps every
/// byte where it was. A person does not say these on a phone. `system` or
/// `instructions` alone are not here.
const PROGRAM_PREFIX_MARKS: &[&str] = &[
    "[system instruction",
    "[system note",
    "[caller speaks another language]",
    "【系",
    "【系統指令",
    "【系统指令",
    "【系統提示",
    "【系统提示",
    "【系統：",
    "【系统：",
    "【對方講別的語言】",
    "【对方讲别的语言】",
    "說的話】",
    "说的话】",
    "講的話】",
    "讲的话】",
    "現況】",
    "现况】",
    "caller said]",
    "the caller]",
    "other person]",
];

/// The headers as sent, lower case, so a transcript piece that is only part of
/// one (the stream cuts a prefix in two) is still the leak. Not a word a person
/// says: a piece counts only when it carries a bracket, the middle dot, the
/// header's colon or its dash.
const SENT_PREFIXES: &[&str] = &[
    "[system instruction \u{2014} not something the caller said]",
    "[system note \u{2014} not something the caller said]",
    "[system note \u{2014} not said by the caller]",
    "[system note, not said by the other person]",
    "[system note, not said by the caller]",
    "[system note]",
    "[caller speaks another language]",
    "【系統指令\u{00B7}不是對方說的話】",
    "【系統指令\u{00B7}立刻開口\u{00B7}這不是來電者講的話】",
    "【系統指令\u{00B7}補講現況】",
    "【系統提示\u{00B7}不是對方說的話】",
    "【系統：",
    "【對方講別的語言】",
    "【系统指令\u{00B7}不是对方说的话】",
    "【系统指令\u{00B7}立刻开口\u{00B7}这不是来电者讲的话】",
    "【系统指令\u{00B7}补讲现况】",
    "【系统提示\u{00B7}不是对方说的话】",
    "【系统：",
    "【对方讲别的语言】",
];

fn header_punct(c: char) -> bool {
    matches!(c, '[' | ']' | '【' | '】' | '\u{00B7}' | '：')
}

/// `chunk` (already trimmed, ASCII-lowercased) is a cut piece of `header`: the
/// whole piece, or the start of a longer piece that still begins with one.
fn prefix_fragment(chunk: &str, header: &str) -> bool {
    let n = chunk.chars().count();
    if n < 2 {
        return false;
    }
    let h = header.chars().count();
    if n <= h && header.contains(chunk) && chunk.chars().any(header_punct) {
        return true;
    }
    let header_chars: Vec<char> = header.chars().collect();
    let chunk_chars: Vec<char> = chunk.chars().collect();
    let mut i = 0;
    while i < header_chars.len() && i < chunk_chars.len() && header_chars[i] == chunk_chars[i] {
        i += 1;
    }
    if i >= 2 && chunk_chars[..i].iter().copied().any(header_punct) {
        return true;
    }
    let max = header_chars.len().min(chunk_chars.len());
    for len in (2..=max).rev() {
        let suffix = &header_chars[header_chars.len() - len..];
        if chunk_chars.starts_with(suffix) && suffix.iter().copied().any(header_punct) {
            return true;
        }
    }
    false
}

/// A cut of a sent header that the mark list does not contain whole: the opening
/// bracket with only the start of the title, or the closing bracket with the
/// title's tail. Ordinary speech has neither bracket.
fn cut_header_piece(chunk: &str) -> bool {
    let chars: Vec<char> = chunk.chars().collect();
    let n = chars.len();
    if n < 2 {
        return false;
    }
    if chars[0] == '[' || chars[0] == '【' {
        let rest: String = chars[1..].iter().collect();
        const OPEN: &[&str] = &[
            "system instruction",
            "system note",
            "caller speaks another language",
            "系",
            "對方講別的語言",
            "对方讲别的语言",
        ];
        if OPEN.iter().any(|o| rest.starts_with(o) || o.starts_with(rest.as_str())) {
            return true;
        }
    }
    if matches!(chars.last().copied(), Some(']' | '】')) {
        const TAIL: &[&str] = &[
            "caller", "note", "person", "language", "instruction", "said", "話", "话", "況", "况", "指令", "提示", "語言", "语言",
        ];
        if TAIL.iter().any(|w| chunk.contains(w)) {
            return true;
        }
    }
    // 【系統： / 【系统： cut after the bracket. Not 總統：, which does not start here.
    chunk.starts_with("統：") || chunk.starts_with("统：")
}

/// Where a program prefix, or a piece of one, starts in ASCII-lowercased `lower`.
fn program_prefix_at(lower: &str) -> Option<usize> {
    let mark = PROGRAM_PREFIX_MARKS.iter().filter_map(|m| lower.find(m)).min();
    if let Some(i) = mark {
        return Some(i);
    }
    let trimmed = lower.trim();
    if trimmed.chars().count() < 2 || !(SENT_PREFIXES.iter().any(|h| prefix_fragment(trimmed, h)) || cut_header_piece(trimmed)) {
        return None;
    }
    Some(lower.len() - lower.trim_start().len())
}

/// Output transcript carrying the model's own instructions instead of what it
/// said (seen with the extended-thinking model: narrator rules and the whole
/// persona prompt after one spoken sentence). Kept out of the call transcript
/// and the closing / bye logic. A prefix this program itself sent counts too,
/// including when the transcript cuts that prefix in two.
fn looks_like_leaked_internals(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["thinker", "narrat", "structure:", "thought token", "tool names"]
        .iter()
        .any(|m| lower.contains(m))
        || ["【你是誰】", "【講話的樣子】", "【底線", "【你是谁】", "【讲话的样子】", "【底线", "[Who you are]", "[How you talk]", "[Hard line"]
            .iter()
            .any(|m| text.contains(m))
        || program_prefix_at(&lower).is_some()
}

/// The model's narration about the call instead of words to the caller (seen
/// right after its last line as it ended a call: "The user confirmed there was no
/// more information needed…"). Lower-case ASCII; nobody says these to a caller.
/// Tool words and the like count wherever they stand; "The user …" only when a
/// sentence opens with it ([`NARRATION_OPENERS`]).
#[cfg(test)]
const OLD_NARRATION_MARKS: &[&str] = &[
    "user confirmed", "end_call", "function call", "tool call", "(system", "system note", "internal note",
    // A JSON object the model printed instead of speaking (seen: `{"camera_state": …}`).
    "{\"", "{ \"",
    // Headers this program sends. A person does not say the brackets.
    "[system instruction", "[system note", "[caller speaks another language]", "【系", "【系統指令", "【系统指令", "【系統提示",
    "【系统提示", "【系統：", "【系统：", "【對方講別的語言】", "【对方讲别的语言】", "說的話】", "说的话】", "講的話】", "讲的话】", "現況】",
    "现况】", "caller said]", "the caller]", "other person]",
];

/// The model talking about "the user" in the third person. Said to a caller it
/// shows up inside an ordinary sentence ("the user name", "the user manual"), so
/// it is narration only as the first words of a sentence.
#[cfg(test)]
const OLD_NARRATION_OPENERS: &[&str] = &["the user ", "the user'", "the user\u{2019}", "the user,", "the user."];

/// Where the sentence holding byte `at` of `text` starts.
fn sentence_start(text: &str, at: usize) -> usize {
    text[..at]
        .char_indices()
        .rev()
        .find(|&(_, c)| matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '…' | '\n'))
        .map_or(0, |(i, c)| i + c.len_utf8())
}

/// `at` is the first word of its sentence (only spaces, quotes, bullets or
/// markdown marks before it).
fn opens_sentence(text: &str, at: usize) -> bool {
    text[sentence_start(text, at)..at]
        .chars()
        .all(|c| c.is_whitespace() || "*_\"'\u{201c}\u{201d}\u{2018}([#>\u{2022}-`".contains(c))
}

/// Where the model's narration starts in what the AI said: the start of the
/// sentence that holds a narration mark ([`NARRATION_MARKS`], [`NARRATION_OPENERS`]).
/// None: no narration.
fn narration_start(text: &str) -> Option<usize> {
    // ASCII lower-casing keeps every byte where it was.
    let lower = text.to_ascii_lowercase();
    let marks = NARRATION_MARKS.iter().filter_map(|m| lower.find(m));
    let openers = NARRATION_OPENERS
        .iter()
        .filter_map(|m| lower.match_indices(m).map(|(i, _)| i).find(|&i| opens_sentence(text, i)));
    let at = marks.chain(openers).chain(program_prefix_at(&lower)).min()?;
    Some(sentence_start(text, at))
}

/// The AI's words without the model's narration: it comes after the turn's
/// last spoken line, so everything from its first sentence on is left out.
fn without_narration(text: &str) -> &str {
    match narration_start(text) {
        Some(i) => text[..i].trim_end(),
        None => text,
    }
}

fn output_transcription_text(v: &Value) -> Option<&str> {
    v.pointer("/serverContent/outputTranscription/text")
        .or_else(|| v.pointer("/outputTranscription/text"))
        .and_then(|x| x.as_str())
}

fn without_output_transcription(v: &Value) -> Value {
    let mut c = v.clone();
    if let Some(sc) = c.get_mut("serverContent").and_then(|x| x.as_object_mut()) {
        sc.remove("outputTranscription");
    }
    if let Some(o) = c.as_object_mut() {
        o.remove("outputTranscription");
    }
    c
}

/// `v` with its output transcription's text replaced by `text`.
fn with_output_transcription(v: &Value, text: &str) -> Value {
    let mut c = v.clone();
    for path in ["/serverContent/outputTranscription/text", "/outputTranscription/text"] {
        if let Some(t) = c.pointer_mut(path) {
            *t = json!(text);
        }
    }
    c
}

/// Written in a script one of the AI's languages uses (Latin, Han, kana,
/// Hangul), or punctuation and spaces that go with them.
fn ai_script(c: char) -> bool {
    c.is_ascii()
        || c.is_whitespace()
        || matches!(c,
            '\u{00A0}'..='\u{024F}'
            | '\u{1100}'..='\u{11FF}'
            | '\u{1E00}'..='\u{1EFF}'
            | '\u{2000}'..='\u{206F}'
            | '\u{3000}'..='\u{30FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF00}'..='\u{FFEF}')
}

/// A letter of a script none of the AI's languages is written in
/// (Devanagari, Thai, Cyrillic, Arabic…).
fn other_script(c: char) -> bool {
    c.is_alphabetic() && !ai_script(c)
}

/// Which script a letter of [`other_script`] is in: its Unicode block, with
/// the blocks of one script (Arabic, Hebrew, Cyrillic, Greek) taken as one.
fn script_block(c: char) -> u32 {
    match c as u32 {
        0x0370..=0x03FF | 0x1F00..=0x1FFF => 0x0370,
        0x0400..=0x052F => 0x0400,
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => 0x0590,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => 0x0600,
        n => n & !0x7F,
    }
}

/// Notes in `heard` the scripts of [`other_script`] letters in `text` (the
/// other side's words): the AI's own words in them are no slip.
fn note_other_scripts(text: &str, heard: &mut Vec<u32>) {
    for c in text.chars().filter(|c| other_script(*c)) {
        let b = script_block(c);
        if !heard.contains(&b) {
            heard.push(b);
        }
    }
}

/// Urdu and Hindi sound the same: speech-to-text writes a word of the one in the
/// other's script («हूँ» for «ہوں»), and left out it is a hole in the line.
fn sister_script(lang: crate::locale::Lang) -> Option<u32> {
    match lang.code() {
        "ur" => Some(script_block('\u{0939}')),
        "hi" => Some(script_block('\u{06C1}')),
        _ => None,
    }
}

/// The script of the language the call is held in, or was opened in, is no slip either, also
/// before the other side has said a word in it: a garage answered a Russian call with a price
/// in figures, and all the AI said in Russian was left out of the record.
fn note_own_scripts(text: &str, call: &crate::lang_lock::CallLanguage, heard: &mut Vec<u32>) {
    use crate::{lang_lock::Spoken, locale::Lang};
    let own: Vec<_> = call.base().iter().take(1).copied().chain([call.spoken()]).filter_map(|s| if let Spoken::Lang(Lang::Ext(e)) = s { Some(e.script()) } else { None }).collect();
    for c in text.chars().filter(|c| other_script(*c)) {
        let b = script_block(c);
        if !heard.contains(&b) && crate::lang_lock::script_of_letter(c).is_some_and(|s| own.contains(&s)) {
            heard.push(b);
        }
    }
}

/// The AI's words have a letter of a script none of its languages use and
/// the other side has not spoken (`heard`, [`note_other_scripts`]).
fn has_unheard_script(text: &str, heard: &[u32]) -> bool {
    text.chars().any(|c| other_script(c) && !heard.contains(&script_block(c)))
}

/// The AI's own words without what is in a script none of its languages use
/// (a speech-to-text slip: 「七」 came back as 「सात」); None when nothing is left.
fn without_other_script(text: &str) -> Option<String> {
    without_unheard_scripts(text, &[])
}

/// [`without_other_script`], keeping the scripts the other side has spoken
/// (`heard`): their Hebrew or Arabic is the call's, not a slip.
fn without_unheard_scripts(text: &str, heard: &[u32]) -> Option<String> {
    let lead = text.starts_with(char::is_whitespace);
    let kept: String = text.chars().filter(|c| ai_script(*c) || heard.contains(&script_block(*c))).collect();
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if kept.is_empty() {
        return None;
    }
    Some(if lead { format!(" {kept}") } else { kept })
}

/// Told to the model when a reply of its was dropped unheard
/// ([`FloorStep::Drop`]), so it does not count it as said: before the answer
/// reached them it says it all once they speak; after, it says nothing more
/// unless they speak. `turnComplete` false: it asks for no reply now.
fn callback_unheard_client_content(answered: bool) -> String {
    let text = if answered {
        EN_LIVE_CALLBACK_UNHEARD_CLIENT_CONTENT_1.get()
    } else {
        EN_LIVE_CALLBACK_UNHEARD_CLIENT_CONTENT_2.get()
    };
    json!({
        "clientContent": {
            "turns": [{ "role": "user", "parts": [{ "text": text }] }],
            "turnComplete": false
        }
    })
    .to_string()
}

/// A call-back nobody speaks on this long (it rings, or the line stays
/// silent) is ended: no answer.
const CALLBACK_RING_MAX: Duration = Duration::from_secs(70);

/// AI call-back: the callee counts as having spoken (the AI may answer) once
/// this much of their voice is on the line, in runs of at least
/// `LOCAL_MIN_VOICE_MS` (a click or a breath is none)…
const CALLBACK_CALLEE_VOICE_MS: u32 = 400;
/// Before pickup there is no transcript yet, and a crisp 「喂？」 or "Hello?" is
/// often ~250–300 ms followed by silence; ringback tones are filtered separately.
const CALLBACK_PICKUP_VOICE_MS: u32 = LOCAL_MIN_VOICE_MS;
/// …or this much when their words ask to hear it again (「什麼？」, "Sorry?").
const CALLBACK_CALLEE_ASK_VOICE_MS: u32 = LOCAL_MIN_VOICE_MS;
/// Their voice and their words count together only this close: a quiet line
/// this long starts over (a ringing tone, the line goes quiet, then a stray
/// transcript is no one speaking).
const CALLBACK_CALLEE_QUIET_RESET_MS: u32 = 2_500;
/// A reply the model generated before the callee had spoken waits this long
/// after its end for their words (the transcript may come after the reply),
/// then it is dropped unheard.
const CALLBACK_HELD_GRACE: Duration = Duration::from_millis(1_500);
/// Once the AI has given the answer (it ends on a goodbye), the line quiet this
/// long on both sides ends the call.
const CALLBACK_DONE_QUIET: Duration = Duration::from_secs(8);
/// Replies of the AI that reach the line on one call-back, the answer included;
/// the call ends a moment after the last one.
const CALLBACK_REPLIES_MAX: u32 = 4;
/// Quiet line after that last reply before the call ends.
const CALLBACK_LAST_REPLY_QUIET: Duration = Duration::from_secs(1);
/// Model audio held for a call-back reply, in seconds of speech (the answer
/// runs ~10–15 s and is generated faster than it is spoken).
const CALLBACK_HOLD_SECS: usize = 30;
/// Before the callee picks up, voice counts as theirs only once they pause
/// this long (the AI does not start over their 「喂？你好」)…
const CALLBACK_PICKUP_PAUSE_MS: u32 = 600;
/// …or after this much of it.
const CALLBACK_PICKUP_TALK_MS: u32 = 3_000;
/// Share of a frame's energy between 350 and 520 Hz that makes it a ringing
/// tone: ring-back tones are 400–480 Hz everywhere (440+480 Hz in Taiwan and
/// the US, 425 in Europe, 450 in China, 400 in Japan) and louder than a caller
/// on the line; speech spreads over far more of the spectrum.
const RINGBACK_BAND_SHARE: f64 = 0.6;

/// A 16 kHz frame that is a ringing tone rather than a voice
/// ([`RINGBACK_BAND_SHARE`], from the frame's own DFT bins).
fn ringback_like(pcm16: &[u8]) -> bool {
    let x: Vec<f64> = pcm16
        .chunks_exact(2)
        .map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])))
        .collect();
    let n = x.len();
    let total: f64 = x.iter().map(|s| s * s).sum();
    if n < 160 || total <= 0.0 {
        return false;
    }
    let bins = |hz: f64| hz * n as f64 / 16_000.0;
    let mut band = 0.0;
    for k in bins(350.0).ceil() as usize..=bins(520.0).floor() as usize {
        let coeff = 2.0 * (2.0 * std::f64::consts::PI * k as f64 / n as f64).cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for &v in &x {
            let s0 = v + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        band += s1 * s1 + s2 * s2 - coeff * s1 * s2;
    }
    2.0 * band / (n as f64 * total) >= RINGBACK_BAND_SHARE
}

/// What a ringing or quiet line comes out as in the callee's transcript with
/// nobody speaking: the words of the Taiwan carrier's international-call warning
/// (they were vocabulary on the caller's side, and a silent call-back line came
/// out as 「國際電話」 twice — the AI gave its answer twice) and subtitle lines
/// speech-to-text makes up on silence. Longest first.
#[cfg(test)]
const OLD_CALLBACK_NOT_SPEECH: &[&str] = &[
    "謝謝觀看", "感謝觀看", "國際電話", "國際來電", "國外來電", "這是", "此為", "請您", "請", "注意", "小心", "詐騙",
    "接通", "掛斷", "字幕",
];

/// The callee's transcript has words of theirs in it: something is left once
/// STT markers (`<noise>`) and the mishearings of a quiet line
/// ([`CALLBACK_NOT_SPEECH`]) are taken out. A lone 「喂」 counts.
pub(crate) fn callee_said_words(text: &str) -> bool {
    let mut t: String = crate::zh_tw::norm(&strip_stt_markers(text))
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    for w in *CALLBACK_NOT_SPEECH {
        t = t.replace(w, "");
    }
    !t.is_empty()
}

/// The callee asks to hear it again (「什麼？」「再說一次」, "Sorry?", "What?").
fn callee_asks_again(text: &str) -> bool {
    let t = crate::zh_tw::norm(text).to_lowercase();
    [
        "什麼", "蛤", "啥", "再說", "再講", "沒聽", "聽不", "what", "sorry", "pardon", "again", "repeat",
        "もう一度", "なんて", "뭐라고", "다시", "qué", "perdón", "repite", "quoi", "comment", "répét",
        "vous pouvez répéter", "wie bitte", "nochmal", "noch mal", "o quê", "desculpa", "repete",
        "come scusi", "come prego", "come ha detto", "come?", "può ripetere", "non ho capito",
        "sao ạ", "nói lại", "không nghe rõ", "gimana", "bisa ulangi", "kurang jelas",
        "อะไรนะ", "พูดอีกที", "ไม่ได้ยิน",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// AI call-back: what the callee has said since the AI's last reply began —
/// their voice on the line (local VAD frames) and their transcript — and
/// whether that is someone really speaking ([`Self::spoke`]).
#[derive(Debug, Default, Clone)]
struct CalleeHeard {
    /// Current run of voice, and the quiet line since its last voiced frame.
    run_ms: u32,
    quiet_ms: u32,
    /// Voice in runs of at least `LOCAL_MIN_VOICE_MS`.
    voice_ms: u32,
    words: String,
    /// They spoke: kept until the AI's next reply begins (the reply may come
    /// after a pause).
    spoke: bool,
    /// Before pickup Gemini hears nothing, so there is no transcript: their
    /// voice alone counts (ringing tones are not voice: [`ringback_like`]).
    voice_only: bool,
}

impl CalleeHeard {
    /// One uplink frame: `voiced` = their voice (our own echo is not).
    fn frame(&mut self, voiced: bool, frame_ms: u32) {
        if voiced {
            self.quiet_ms = 0;
            let before = self.run_ms;
            self.run_ms = self.run_ms.saturating_add(frame_ms);
            if self.run_ms >= LOCAL_MIN_VOICE_MS {
                let add = if before < LOCAL_MIN_VOICE_MS { self.run_ms } else { frame_ms };
                self.voice_ms = self.voice_ms.saturating_add(add);
            }
        } else {
            self.quiet_ms = self.quiet_ms.saturating_add(frame_ms);
            if self.quiet_ms >= LOCAL_PRE_ACTIVITY_HANGOVER_MS {
                self.run_ms = 0;
            }
            if self.quiet_ms >= CALLBACK_CALLEE_QUIET_RESET_MS && !self.spoke {
                self.voice_ms = 0;
                self.words.clear();
            }
        }
        self.check();
    }

    /// A piece of their transcript.
    fn words(&mut self, piece: &str) {
        push_tx_window(&mut self.words, piece, 400);
        self.check();
    }

    /// Their voice and their words, both: [`CALLBACK_CALLEE_VOICE_MS`] of voice
    /// (less when they ask to hear it again) and words that are not a quiet
    /// line's mishearing ([`callee_said_words`]).
    fn check(&mut self) {
        if self.spoke {
            return;
        }
        if self.voice_only {
            self.spoke = self.voice_ms >= CALLBACK_PICKUP_VOICE_MS;
            return;
        }
        if !callee_said_words(&self.words) {
            return;
        }
        let need = if callee_asks_again(&self.words) {
            CALLBACK_CALLEE_ASK_VOICE_MS
        } else {
            CALLBACK_CALLEE_VOICE_MS
        };
        self.spoke = self.voice_ms >= need;
    }

    fn spoke(&self) -> bool {
        self.spoke
    }

    /// They have picked up: spoken, then paused (or talked on long enough).
    fn picked_up(&self) -> bool {
        self.spoke && (self.quiet_ms >= CALLBACK_PICKUP_PAUSE_MS || self.voice_ms >= CALLBACK_PICKUP_TALK_MS)
    }
}

/// AI call-back. Until the callee picks up and speaks, Gemini hears silence and
/// no caller turn opens ([`Self::line_audio`], [`Self::turn_may_open`]): a
/// ringing tone or a quiet line cannot make the model talk. Their voice — not a
/// ringing tone — then sends the model its cue ([`Self::pickup`]). After that a
/// reply of the model's reaches the line only when the callee has really spoken
/// (voice and words, [`CalleeHeard`]) since the AI's last reply began; until
/// then its audio is held, and dropped — the model told so — if their words do
/// not come. At most [`CALLBACK_REPLIES_MAX`] replies reach the line.
#[derive(Debug, Default)]
struct CallbackFloor {
    callee: CalleeHeard,
    /// The callee has picked up and spoken: the line reaches Gemini.
    picked: bool,
    /// The model's current reply is on the line.
    on_line: bool,
    /// A reply held off the line: `Some(None)` while it is generated,
    /// `Some(Some(t))` once it ended at `t`.
    held: Option<Option<tokio::time::Instant>>,
    /// Replies that reached the line (the first one is the answer).
    replies: u32,
    /// The owner's note asked for the next reply ([`Self::owner_turn`]).
    asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FloorStep {
    Wait,
    /// The callee spoke: the held reply plays (`over`: its generation has ended).
    Play { over: bool },
    /// Their words did not come: the held reply is dropped unheard, and the
    /// model is told so (`note`, [`callback_unheard_client_content`]).
    Drop { note: String },
}

impl CallbackFloor {
    /// A call-back's floor at dialing: waiting for the callee to pick up.
    fn for_pickup() -> Self {
        Self { callee: CalleeHeard { voice_only: true, ..Default::default() }, ..Default::default() }
    }

    /// One uplink frame (16 kHz): `voiced` = the local VAD heard voice there.
    /// Before pickup a ringing tone is no voice.
    fn line_frame(&mut self, pcm16: &[u8], voiced: bool, frame_ms: u32) {
        let voiced = voiced && (self.picked || !ringback_like(pcm16));
        self.callee.frame(voiced, frame_ms);
    }

    /// Gemini gets this frame's real audio (else silence): only once the callee
    /// has picked up, and inside their turn.
    fn line_audio(&self, activity_open: bool) -> bool {
        self.picked && activity_open
    }

    /// The local VAD may open a caller turn: not before pickup.
    fn turn_may_open(&self) -> bool {
        self.picked
    }

    /// The callee has just picked up and spoken: the cue that has the model say
    /// the answer (once).
    fn pickup(&mut self) -> Option<String> {
        if self.picked || !self.callee.picked_up() {
            return None;
        }
        self.picked = true;
        Some(callback_kick_client_content())
    }

    fn drop_step(&self) -> FloorStep {
        FloorStep::Drop { note: callback_unheard_client_content(self.replies > 0) }
    }

    fn may_reply(&self) -> bool {
        self.picked && (self.asked || (self.replies < CALLBACK_REPLIES_MAX && self.callee.spoke()))
    }

    /// The owner's note was sent: the reply it asks for goes on the line
    /// without the callee speaking first (it answers no line noise).
    fn owner_turn(&mut self) {
        self.asked = true;
    }

    fn start_reply(&mut self) {
        self.on_line = true;
        self.asked = false;
        self.replies += 1;
        self.callee = CalleeHeard::default();
    }

    /// Model audio came: true = it plays now, false = it is held.
    fn model_audio(&mut self) -> bool {
        if self.on_line {
            return true;
        }
        if self.held.is_none() && self.may_reply() {
            self.start_reply();
            return true;
        }
        self.held = Some(None);
        false
    }

    /// The model's turn is complete.
    fn turn_over(&mut self, now: tokio::time::Instant) {
        if self.on_line {
            self.on_line = false;
        } else if self.held == Some(None) {
            self.held = Some(Some(now));
        }
    }

    /// The line talked over the model (`interrupted`): its reply is over; a held
    /// one answered something earlier and is dropped (true).
    fn interrupted(&mut self) -> bool {
        self.on_line = false;
        self.held.take().is_some()
    }

    /// Each pass of the call loop: play or drop what is held.
    fn step(&mut self, now: tokio::time::Instant) -> FloorStep {
        let Some(ended) = self.held else {
            return FloorStep::Wait;
        };
        if self.may_reply() {
            self.held = None;
            self.start_reply();
            self.on_line = ended.is_none();
            return FloorStep::Play { over: ended.is_some() };
        }
        let stale = ended.is_some_and(|t| {
            self.replies >= CALLBACK_REPLIES_MAX || now.saturating_duration_since(t) >= CALLBACK_HELD_GRACE
        });
        if stale {
            self.held = None;
            return self.drop_step();
        }
        FloorStep::Wait
    }

    /// How long the line must stay quiet (both sides) before the call-back ends:
    /// none before the answer has been given.
    fn done_after(&self) -> Option<Duration> {
        match self.replies {
            0 => None,
            n if n >= CALLBACK_REPLIES_MAX => Some(CALLBACK_LAST_REPLY_QUIET),
            _ => Some(CALLBACK_DONE_QUIET),
        }
    }
}

/// Take the AI's lines written after `mark` back out of the transcript (a
/// reply held off the line and dropped); the caller's lines stay. Returns what
/// was removed.
fn drop_ai_lines_after(text: &mut String, mark: usize) -> String {
    if mark >= text.len() || !text.is_char_boundary(mark) {
        return String::new();
    }
    let tail = text.split_off(mark);
    let mut dropped: Vec<&str> = Vec::new();
    for line in tail.split('\n').filter(|l| !l.trim().is_empty()) {
        if let Some(said) = line.strip_prefix("接聽：") {
            dropped.push(said);
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(line);
    }
    dropped.concat()
}

/// Common short words of the Latin-script languages the AI speaks: which one a
/// line is in.
#[cfg(test)]
const OLD_LATIN_LANG_WORDS: [(crate::locale::Lang, &[&str]); 5] = [
    (crate::locale::Lang::En, &[
        "the", "and", "is", "are", "you", "your", "i", "i'm", "it", "to", "of", "for", "this", "that", "what",
        "yes", "hello", "thanks", "thank", "okay", "bye", "goodbye", "will", "can", "at", "we", "be", "not",
        "with", "on", "see", "about", "calling",
    ]),
    (crate::locale::Lang::Es, &[
        "el", "la", "los", "las", "que", "de", "y", "es", "usted", "para", "por", "con", "hola", "gracias",
        "sí", "está", "muy", "bien", "pero", "un", "una", "adiós", "llamo",
    ]),
    (crate::locale::Lang::Fr, &[
        "le", "la", "les", "de", "des", "et", "est", "vous", "je", "pas", "que", "un", "une", "bonjour",
        "merci", "oui", "c'est", "pour", "avec", "au", "revoir",
    ]),
    (crate::locale::Lang::De, &[
        "der", "die", "das", "und", "ist", "sie", "ich", "nicht", "ein", "eine", "zu", "mit", "danke", "ja",
        "bitte", "guten", "tag", "wir", "auf", "wiedersehen", "ihnen",
    ]),
    (crate::locale::Lang::Pt, &[
        "o", "os", "as", "que", "de", "e", "é", "você", "para", "com", "não", "um", "uma", "olá", "obrigado",
        "obrigada", "sim", "está", "bom", "tchau",
    ]),
];

/// The language a line of the dialogue is in, by its letters, and how much of
/// it there is: kana (Japanese, with its kanji), hangul (Korean), Chinese
/// characters (`zh`), or Latin words — which language by its common short
/// words, English when none stands out; a word weighs two characters. None for
/// a line too short to tell (「喂？」, 「好，掰掰」, "Hello?", "Okay, goodbye.").
fn line_lang(text: &str, zh: crate::locale::Lang) -> Option<(crate::locale::Lang, usize)> {
    let (mut han, mut kana, mut hangul) = (0usize, 0usize, 0usize);
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        let latin = c.is_ascii_alphabetic() || ('\u{00c0}'..='\u{024f}').contains(&c);
        if latin || (c == '\'' && !word.is_empty()) {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if ('\u{3040}'..='\u{30ff}').contains(&c) {
            kana += 1;
        } else if ('\u{ac00}'..='\u{d7af}').contains(&c) || ('\u{3130}'..='\u{318f}').contains(&c) {
            hangul += 1;
        } else if ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c) {
            han += 1;
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let latin = if words.len() >= 3 { words.len() * 2 } else { 0 };
    let cjk = |n: usize| if n >= 4 { n } else { 0 };
    // Kana make a line Japanese only as a fair share of its characters (a stray
    // kana or two that speech-to-text wrote into Chinese leaves it Chinese).
    let ja = kana >= 2 && kana * 4 >= kana + han;
    let japanese = if ja { cjk(kana + han) } else { 0 };
    let chinese = if ja { 0 } else { cjk(han) };
    let korean = cjk(hangul);
    let latin_lang = || {
        LATIN_LANG_WORDS
            .iter()
            .map(|(l, list)| (*l, words.iter().filter(|w| list.contains(&w.trim_matches('\''))).count()))
            .fold((crate::locale::Lang::En, 0), |best, (l, n)| if n > best.1 { (l, n) } else { best })
            .0
    };
    [(crate::locale::Lang::Ja, japanese), (crate::locale::Lang::Ko, korean), (zh, chinese), (crate::locale::Lang::En, latin)]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(l, n)| if l == crate::locale::Lang::En { (latin_lang(), n) } else { (l, n) })
}

/// The language a call was held in, from its dialogue (`對方：` / `接聽：` lines,
/// [`merge_dialogue_fragments`]): what the AI said — it answers in the caller's
/// language, whatever its opening line was — or, when no line of the AI's tells,
/// what the caller said. The language with the most said in it ([`line_lang`]);
/// None when no line tells. Chinese is the owner's variant when `owner` is
/// Chinese, else Traditional. None too when the side that decides spoke a
/// language without a setting ([`dialogue_in_other_language`]): Latin letters
/// alone would otherwise pass as English.
pub(crate) fn dialogue_lang(dialogue: &str, owner: crate::locale::Lang) -> Option<crate::locale::Lang> {
    match dialogue_verdict(dialogue, owner) {
        DialogueVerdict::Lang(l) => Some(l),
        _ => None,
    }
}

/// What the caller spoke, for an AI call-back only. Answering and errands do
/// not read this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallbackRecord {
    /// The caller spoke this language (a whole clear sentence, one language).
    Lang(crate::locale::Lang),
    /// The caller spoke a language the AI has no setting for.
    Other,
    /// The caller's lines do not tell a language.
    Unknown,
}

/// The language the other party spoke, from their own lines (`對方：`), read
/// the way the call reads a caller turn ([`crate::lang_lock::CallLanguage::heard_caller`]).
/// The language they spoke the most lines in; a tie keeps the later one.
/// [`CallbackRecord::Unknown`] when no line of theirs tells: the call-back then
/// keeps the language the call was held in ([`dialogue_lang`]). A language this
/// cannot read (Taiwanese, Hakka) is not one. Cantonese is not its own language
/// here: a line in Chinese letters is Chinese, and the call-back is Cantonese
/// only by the owner's choice, as any Chinese call-back is.
pub(crate) fn callback_record_lang(dialogue: &str, owner: crate::locale::Lang) -> CallbackRecord {
    use crate::lang_lock::{CallLanguage, Spoken};
    use crate::locale::Lang;
    let zh = if owner.is_zh() { owner } else { Lang::ZhTw };
    let call = CallLanguage::new(zh, zh);
    let mut counts: Vec<(Spoken, usize)> = Vec::new();
    for line in dialogue.lines() {
        let Some(text) = line.trim().strip_prefix("對方：") else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let Some(heard) = call.heard_caller(text) else {
            continue;
        };
        match counts.iter_mut().find(|(s, _)| *s == heard) {
            Some(t) => t.1 += 1,
            None => counts.push((heard, 1)),
        }
    }
    match counts.into_iter().max_by_key(|(_, n)| *n).map(|(s, _)| s) {
        Some(Spoken::Lang(l)) => CallbackRecord::Lang(l),
        Some(Spoken::Other) => CallbackRecord::Other,
        None => CallbackRecord::Unknown,
    }
}

enum DialogueVerdict {
    Lang(crate::locale::Lang),
    /// The deciding side spoke Latin letters of a language without a setting.
    Unlisted,
    Unknown,
}

fn dialogue_verdict(dialogue: &str, owner: crate::locale::Lang) -> DialogueVerdict {
    let zh = if owner.is_zh() { owner } else { crate::locale::Lang::ZhTw };
    let side = |label: &str| {
        let mut totals: Vec<(crate::locale::Lang, usize)> = Vec::new();
        let texts: Vec<&str> = dialogue.lines().filter_map(|line| line.trim().strip_prefix(label)).collect();
        for (l, n) in texts.iter().filter_map(|text| line_lang(text, zh)) {
            match totals.iter_mut().find(|(x, _)| *x == l) {
                Some(t) => t.1 += n,
                None => totals.push((l, n)),
            }
        }
        let unlisted = crate::urgency::unlisted_language(&texts.join(" "));
        (unlisted, totals.into_iter().max_by_key(|(_, n)| *n).map(|(l, _)| l))
    };
    for label in ["接聽：", "對方："] {
        match side(label) {
            (true, _) => return DialogueVerdict::Unlisted,
            (false, Some(l)) => return DialogueVerdict::Lang(l),
            (false, None) => {}
        }
    }
    DialogueVerdict::Unknown
}

/// What a Live session is for, as far as the calls the phone dials go
/// ([`run_session`]'s `callback` and `errand`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outbound {
    /// A call that came in.
    Incoming,
    /// An appointment's call-back: the owner's answer, said once.
    CallBack,
    /// An errand ([`crate::errands`]): a conversation the AI holds for the owner.
    Errand,
}

impl Outbound {
    fn of(callback: bool, errand: bool) -> Self {
        match (callback, errand) {
            (false, _) => Self::Incoming,
            (true, false) => Self::CallBack,
            (true, true) => Self::Errand,
        }
    }

    /// The answer said once ([`CallbackFloor`]): Gemini hears nothing until the
    /// callee's voice (not a ringing tone) has picked up, each reply waits for
    /// the callee to have spoken, at most [`CALLBACK_REPLIES_MAX`] replies, and a
    /// quiet line after the answer ends the call ([`CALLBACK_DONE_QUIET`]). An
    /// appointment's call-back only: an errand talks for as many turns as it
    /// takes, waits for the owner's answers (`ask_owner`), hears a voice menu
    /// or the carrier's recording from its first word, and leaves a message on
    /// voicemail.
    fn answers_once(self) -> bool {
        self == Self::CallBack
    }

    fn turn_complete(self, server_vad: bool, voiced_ms: u32, silence_ms: u32, short_reply: bool) -> bool {
        if self != Self::Errand {
            return local_turn_complete(voiced_ms, silence_ms);
        }
        let pause = if voiced_ms >= LOCAL_MIN_TURN_VOICE_MS || short_reply {
            ERRAND_VAD_SILENCE_MS
        } else if server_vad {
            LOCAL_EOU_SILENCE_MS
        } else {
            LOCAL_SHORT_TURN_EOU_SILENCE_MS
        };
        voiced_ms >= LOCAL_MIN_VOICE_MS && silence_ms >= pause
    }

    /// Speech-to-text for the other side: a call-back's callee without any
    /// vocabulary ([`stt_callee_config`]); an errand's callee with the call's
    /// own language hints only ([`stt_errand_config`], `opening` =
    /// [`CallLangPlan::opening`]); a caller with the caller's language hints
    /// and no vocabulary ([`stt_caller_config_for`]).
    fn other_side_stt(
        self,
        langs: Option<&[&'static str]>,
        opening: Option<crate::locale::Lang>,
        active: &crate::locale::Active,
    ) -> Value {
        self.other_side_stt_for(langs, opening, None, active)
    }

    fn other_side_stt_for(
        self,
        langs: Option<&[&'static str]>,
        opening: Option<crate::locale::Lang>,
        extra_other: Option<&'static str>,
        active: &crate::locale::Active,
    ) -> Value {
        self.other_side_stt_in(langs, opening, extra_other, None, active)
    }

    fn other_side_stt_in(
        self,
        langs: Option<&[&'static str]>,
        opening: Option<crate::locale::Lang>,
        extra_other: Option<&'static str>,
        region: Option<crate::country_profile::Region>,
        active: &crate::locale::Active,
    ) -> Value {
        match self {
            Self::CallBack => stt_callee_config(langs),
            Self::Errand => stt_errand_config_with_region(opening, extra_other, region, active),
            Self::Incoming => stt_caller_config_for(langs, active),
        }
    }
}

fn persona_wrap_up_client_content() -> String {
    persona_wrap_up_in(crate::locale::current())
}

/// [`persona_wrap_up_client_content`] written in `lang`: the call's prompt
/// language on a call that came in, the setting's on a call the phone dials.
fn persona_wrap_up_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_wrap_up)
}

/// Persona has no fixed clock (the model decides when the call is over),
/// only a cap: the normal-call cap (setting `persona_normal_max_min`, 3–30 min, default 5),
/// or the stall cap (`persona_stall_max_min`, 3–360 min, default 30) once the call is
/// judged sales / scam.
/// The "I have to go" wrap-up nudge goes this long before the cap, at a pause…
const WRAP_UP_LEAD_SECS: u64 = 25;
/// …or regardless of pauses this long before it (wrap-up line + goodbye must fit).
const WRAP_UP_FORCE_LEAD_SECS: u64 = 15;

/// (wrap-up at a pause, forced wrap-up, hard cap) in seconds of AI talk.
/// Assistant (relay) mode never sends the wrap-up nudge; it keeps the old [`LIVE_MAX_SECS`].
fn talk_limits(persona: bool, persona_max_secs: u64) -> (u64, u64, u64) {
    if !persona {
        return (LIVE_MAX_SECS, LIVE_MAX_SECS, LIVE_MAX_SECS);
    }
    let cap = persona_max_secs.max(WRAP_UP_LEAD_SECS + 60);
    (cap - WRAP_UP_LEAD_SECS, cap - WRAP_UP_FORCE_LEAD_SECS, cap)
}

/// The limits of a call that stalling was released from (the check found an ordinary
/// call): the normal call's cap, but at least a minute past `elapsed_secs`, so a call
/// that already talked longer than that cap gets its wrap-up and a normal goodbye
/// instead of being cut at once.
fn released_talk_limits(persona: bool, persona_max_secs: u64, elapsed_secs: u64) -> (u64, u64, u64) {
    talk_limits(persona, persona_max_secs.max(elapsed_secs + 60))
}

/// An errand call held by a queue's recording: its limits grow by the queue's
/// wait once per call, and when the queue ends (a person came on) they shrink
/// back to the original limits plus the time really spent in line.
#[derive(Debug, Default, Clone, Copy)]
struct ErrandQueueTime {
    /// The extension in force: seconds added, and the call's age then.
    open: Option<(u64, u64)>,
    used: bool,
}

impl ErrandQueueTime {
    /// A queue starts `at_s` into the call: the seconds to add to each limit,
    /// or `None` once this call already had its extension.
    fn start(&mut self, at_s: u64, extra: u64) -> Option<u64> {
        if self.used {
            return None;
        }
        self.used = true;
        self.open = Some((extra, at_s));
        Some(extra)
    }

    /// The queue ended `at_s` into the call: the seconds to take back off each
    /// limit (the part of the extension not spent in line).
    fn end(&mut self, at_s: u64) -> u64 {
        match self.open.take() {
            Some((extra, from)) => extra.saturating_sub(at_s.saturating_sub(from)),
            None => 0,
        }
    }
}

/// An errand: the AI has answered the other side this many times (turns of
/// theirs with words, each answered with its voice): a person talks with it,
/// and words such as "leave a message after the tone" or a busy line's no
/// longer end the call.
const ERRAND_PERSON_REPLIES: u32 = 2;

/// An errand: a recording that ends the call (voicemail, a busy or
/// not-in-service message) may still be on the line — also after the AI's
/// first words, which go out as soon as something is heard.
fn errand_recording_may_end(replies: u32) -> bool {
    replies < ERRAND_PERSON_REPLIES
}

/// An errand's audio count for a recording heard while the AI's turn was
/// still under way: set to the count at that turn's end (the AI speaking
/// after it, not the rest of that turn, is what counts).
const AFTER_THIS_TURN: u64 = u64::MAX;

/// An errand: new words came after a recording the AI had answered
/// ([`recording::Watch`]). A turn: it asks for the reply to them.
const ERRAND_AFTER_RECORDING_NOTE: &str = "[What answered until now was a recording, and nothing you said to it was heard. What was said last may be a person: greet them, say who is calling and what for, and answer what they said, all in one short turn in the language of the call. If it was the recording again or its goodbye, say nothing.]";

/// Added to [`crate::prompts::language_redo_note`] when an errand's opening was stopped.
const ERRAND_OPENING_AGAIN: &str = " It was your opening: say who is calling and what you call for, with its day and time, in that language from the first word, whatever language your instructions say to open in.";

/// Told that the owner is being asked after a reply of its own that was not heard, the AI
/// begins to say so within this, or is told once more (7.6 and 8.6 s of silence on real calls).
const UNHEARD_SPEAKS_WITHIN: Duration = Duration::from_millis(1_500);

/// They said goodbye with something wrong in it and the AI put it right: how long the line
/// stays open for their word on that.
const PUT_RIGHT_WAIT: Duration = Duration::from_secs(5);
/// How long an errand's line stays open after a goodbye of the AI's that came with its answer
/// to a question of theirs ("the name is Lee, thank you, goodbye"): they still have to say
/// that it is put down.
const ANSWERED_BYE_WAIT: Duration = Duration::from_secs(7);

/// The AI was told to say that the owner is being asked: their answer waits for it so long.
const INSTEAD_REPLY_WAIT: Duration = Duration::from_secs(3);

/// An errand: the reply was in a language nobody speaks on the call ([`reply_redo::strays`]).
const ERRAND_STRAY_NOTE: &str = "[Your reply was stopped: it was in a language nobody speaks on this call, and it may not have been about this call at all. Say what this call needs now, in the language of the call, from what has been said and the task alone. If you wait for an answer, say in a few words that you still do. Do not mention the stop.]";

/// An errand put through to a queue after the other side had talked with
/// the AI: context only (`turnComplete` false), once, while the queue plays.
const ERRAND_QUEUE_RESTATE_NOTE: &str = "[The call has been put through to a queue after you had already talked with someone. When a person comes on, they have not heard you yet: do not start the call over and do not say your opening again. Greet them in a word, then say again in one or two sentences what you are calling about, in the language of the call, and go on from where the matter stands. Say nothing to the queue's recording.]";

/// Words in a row that nobody says by chance the way a note to the model has them.
const NOTE_WORDS: usize = 7;

/// The AI reads out one of the notes above instead of doing what it says. Word
/// for word only: put into another language it cannot be told from the call's
/// own matter, whose words the notes and the task share.
fn reads_out_note(said: &str) -> bool {
    fn words(s: &str) -> Vec<String> {
        s.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
    }
    let said = words(said);
    said.len() >= NOTE_WORDS
        && [ERRAND_AFTER_RECORDING_NOTE, ERRAND_OPENING_AGAIN, ERRAND_STRAY_NOTE, ERRAND_QUEUE_RESTATE_NOTE].into_iter().any(|note| {
            let note = words(note);
            said.windows(NOTE_WORDS).any(|w| note.windows(NOTE_WORDS).any(|n| n == w))
        })
}

/// [`ERRAND_QUEUE_RESTATE_NOTE`] as the model gets it.
fn errand_queue_restate_note() -> String {
    crate::stall_script::client_note(ERRAND_QUEUE_RESTATE_NOTE)
}

/// What the owner told the AI on a call that a fresh session (a long call's
/// rotation) still gets: the newest this many.
const HISTORY_OWNER_NOTES_MAX: usize = 8;

/// `turns` (a fresh session's history) with what the owner told the AI
/// earlier in the call (`notes`, oldest first) ahead of the dialogue, marked
/// as the owner's instructions: the other side never said them, and a
/// fallback the owner gave ("if Friday is full, take Saturday") still holds.
fn with_owner_notes(mut turns: Vec<(&'static str, String)>, notes: &[String]) -> Vec<(&'static str, String)> {
    if notes.is_empty() {
        return turns;
    }
    let said = notes[notes.len().saturating_sub(HISTORY_OWNER_NOTES_MAX)..]
        .iter()
        .map(|n| format!("«{}»", n.split_whitespace().collect::<Vec<_>>().join(" ").replace(['«', '»'], "\"")))
        .collect::<Vec<_>>()
        .join(" ");
    let note = format!(
        "[Earlier in this call the owner told you, in order: {said}. These are the owner's own instructions to you, not words of the other side, and they still hold.] "
    );
    match turns.first_mut() {
        Some(("user", first)) => first.insert_str(0, &note),
        _ => turns.insert(0, ("user", note)),
    }
    turns
}

/// [with_owner_notes] on a universal errand (`brief`): the owner's limits and
/// private words cut out of each note first (plan §4.3: never to the call).
fn with_owner_notes_for(
    turns: Vec<(&'static str, String)>,
    notes: &[String],
    brief: Option<&crate::errands::universal::UniversalBrief>,
) -> Vec<(&'static str, String)> {
    match brief {
        Some(b) => with_owner_notes(turns, &notes.iter().map(|n| b.scrub(n)).collect::<Vec<_>>()),
        None => with_owner_notes(turns, notes),
    }
}

/// Persona: caller speech after a closing this long is either a farewell or new
/// content — their words / the model's next turn decide which.
const PERSONA_POST_ARM_VOICE_MS: u32 = 600;

/// Persona hangs up only once the caller is leaving (they said bye first, or
/// have clearly wrapped up). The AI's own 掰掰 is not enough:
/// after it the line stays open until the caller says bye / wraps up, or stays
/// silent this long (they may be waiting for us to hang up first).
const PERSONA_BYE_SILENCE: Duration = Duration::from_secs(6);
/// Notes a call gets at most after the AI asked the caller to wait
/// ([`crate::end_call::asks_to_wait`]).
const WAIT_NOTES_MAX: u32 = 2;

/// How often a shop's call hears that it can only take notes
/// ([`crate::prompts::shop_only_notes`]), and the AI's turns between two: said once, the
/// AI kept a caller on the line for eight turns "still looking for the address".
const SHOP_NOTES_MAX: u32 = 3;
const SHOP_NOTE_EVERY: u64 = 4;
/// How often the AI is told to put right what it said is done on a shop's call
/// ([`crate::shop_claims::says_done`]).
const SHOP_PUT_RIGHT_MAX: u32 = 2;

/// The note is due after this turn of the AI. `told`: how many went, and after which turn.
fn shop_note_due(told: (u32, u64), turns_done: u64) -> bool {
    let (n, last) = told;
    n == 0 || (n < SHOP_NOTES_MAX && turns_done >= last + SHOP_NOTE_EVERY)
}

/// Farewells exchanged on the caller's announced end (「係咁先啦」, then our
/// 「好，拜拜」): how long the line stays open for their own bye, which usually
/// follows at once. Quiet that long, the call ends.
const PERSONA_EXCHANGE_BYE_WAIT: Duration = Duration::from_millis(2_500);

/// The call is ours, we said goodbye, and `byes` more were said since, theirs or ours:
/// it is over once our words have played, instead of answering each other over and over.
/// Not while `they_talk`: they are speaking, or have said something not looked at yet.
fn errand_is_over(byes: u32, played: bool, they_talk: bool) -> bool {
    played && byes > 0 && !they_talk
}

/// The caller announced the end and the AI answered with its farewell
/// ([`crate::closing::ClosingEvent::FarewellsExchanged`]): the caller's latest
/// words close the call. Armed here too when the AI's farewell is one the
/// transcript check does not arm on (「我確認一下，晚點再打給你」) — not on an
/// appointment call-back (`may_arm` false), whose replies are held before they
/// play. True when something changed.
fn arm_on_farewells_exchanged(
    may_arm: bool,
    goodbye_pending: &mut bool,
    caller_end_signal: &mut bool,
    end_reason: &mut SessionEndReason,
) -> bool {
    if *goodbye_pending && *caller_end_signal {
        return false;
    }
    if !*goodbye_pending {
        if !may_arm {
            return false;
        }
        *goodbye_pending = true;
        *end_reason = SessionEndReason::Goodbye;
    }
    *caller_end_signal = true;
    true
}

/// Sentence-final particles a wrap-up may end with (「好，那就先這樣囉」).
#[cfg(test)]
const OLD_CALLER_WRAPS_UP_PARTICLES: &str = "喔哦囉啦呢吧耶齁欸啊喇嘞";

/// The caller's latest words end the call: a goodbye or a wrap-up phrase at the
/// very end of what they said (「…謝謝您，好，拜拜。」「好，那就先這樣囉」
/// 「那也不打擾您了」). Only the end counts — 「先這樣算的話一個月多少？」,
/// 「就這樣子處理」 and questions (「那就這樣嗎？」) are not farewells. Nor is a word
/// that only starts like one (「約個時間再見面」「我想先掛號」, "by EMS"), or the
/// courtesy at the end of a request (「我想查包裹，麻煩你了」「我想訂位，唔該」).
pub(crate) fn caller_wraps_up(text: &str) -> bool {
    if crate::locale::caller_wraps_up(text) {
        return true;
    }
    let tw = crate::zh_tw::norm(text).to_ascii_lowercase();
    if tw.trim_end().ends_with(|c: char| c == '？' || c == '?') {
        return false;
    }
    let t = letters_of(&tw);
    let mut t = t.trim_end_matches(|c: char| CALLER_WRAPS_UP_PARTICLES.contains(c));
    if t.ends_with('嗎') {
        return false;
    }
    // Said with nothing asked before it (「那就麻煩你了」), a goodbye of its own.
    if ["麻煩你了", "麻煩您了"].iter().any(|m| {
        t.strip_suffix(m).is_some_and(|b| b.is_empty() || ["就", "那", "好", "好的", "再", "都", "嗯", "真的", "ok"].iter().any(|l| b.ends_with(l)))
    }) {
        return true;
    }
    // Thanks after the closing do not count (「好的，那就先這樣，謝謝您」); thanks
    // alone leave nothing to match.
    loop {
        let bare = crate::locale::strip_trailing_thanks(t);
        // Nor does the courtesy after it (「好，那就這樣，麻煩你了」「冇嘢喇，唔該」).
        let bare = ["麻煩你了", "麻煩您了", "唔該"].iter().find_map(|m| bare.strip_suffix(m)).unwrap_or(bare);
        let bare = bare.trim_end_matches(|c: char| CALLER_WRAPS_UP_PARTICLES.contains(c));
        if bare.len() == t.len() {
            break;
        }
        t = bare;
    }
    // Marker near the end: at most `slack` characters may follow it (`goes_on`:
    // not these, they make it another word), and not a goodbye said to someone
    // else (「跟阿嬤說掰掰」).
    let near_end = |m: &str, slack: usize, goes_on: &dyn Fn(&str) -> bool| {
        t.rfind(m).is_some_and(|i| {
            let after = &t[i + m.len()..];
            after.chars().count() <= slack && !goes_on(after) && !bye_to_someone_else(&t[..i])
        })
    };
    let starts = |after: &str, list: &str| after.chars().next().is_some_and(|c| list.contains(c));
    // 「掰／拜拜」 count only said as a goodbye (「我們在拜拜」「你不要瞎掰」 are not),
    // and not to someone else (「跟阿嬤說掰掰」).
    if zh_bye_said_to_us(text) {
        return true;
    }
    [
        "沒事了", "沒別的事", "不打擾",
        "結束電話", "再聯絡", "再聯繫", "改天聊", "先不聊", "再跟你聯絡", "再跟您聯絡", "再跟你聯繫",
        "再跟您聯繫", "改天再聊", "下次再聊", "下次聊",
        // Cantonese (a +852 caller): 唔該晒、冇嘢喇. 「唔該」 alone is "please".
        "唔該晒", "唔該曬", "唔該哂", "冇嘢",
    ]
    .iter()
    .any(|m| near_end(m, 2, &|_| false))
        // 再見面、再見到他、再見過.
        || near_end("再見", 2, &|after| starts(after, "面到過一個他她"))
        || near_end("bye", 2, &|after| after.starts_with(|c: char| c.is_ascii_alphanumeric()))
        // 「那就這樣處理」「先這樣做」: how to do it, not the end.
        || ["先這樣", "就這樣", "先咁"].iter().any(|m| {
            near_end(m, 2, &|after| starts(after.trim_start_matches(['子', '樣']), "處做辦弄安決定訂約寫講說用改走算操進繼填放寄給交"))
        })
        // 先掛號、先掛急診.
        || near_end("先掛", 2, &|after| !after.is_empty() && !["了", "斷", "電話", "掉", "唷", "咯", "嘍", "呀"].contains(&after))
        // 「祝您生活愉快」, not 「我打來是要祝你生日快樂」.
        || ["祝您", "祝你"].iter().any(|m| {
            near_end(m, 7, &|after| {
                after.contains("生日")
                    || !["順", "愉快", "平安", "健康", "美好", "開心", "好運", "一切", "週末", "周末", "假期", "成功", "幸福", "早日"]
                        .iter()
                        .any(|w| after.contains(w))
            })
        })
}

/// Between two words in ASCII letters, in [`letters_of`].
const WORD_GAP: char = '\u{1}';

/// The letters of `text` run together, words in ASCII letters kept apart
/// ([`WORD_GAP`]): "by EMS" holds no "bye".
fn letters_of(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut apart = false;
    for c in text.chars() {
        if !c.is_alphanumeric() {
            apart = true;
            continue;
        }
        if apart && c.is_ascii() && out.chars().next_back().is_some_and(|p| p.is_ascii()) {
            out.push(WORD_GAP);
        }
        out.push(c);
        apart = false;
    }
    out
}

/// A Chinese 「拜拜／掰掰／掰」 ends `text` as a goodbye ([`crate::closing::zh_bye_ends`]),
/// not one said to someone else ([`bye_to_someone_else`]).
fn zh_bye_said_to_us(text: &str) -> bool {
    crate::closing::zh_bye_ends(text).is_some_and(|before| {
        let letters: String = before.chars().filter(|c| c.is_alphanumeric()).collect();
        !bye_to_someone_else(&letters)
    })
}

/// A Chinese goodbye ends `text` or one of its clauses (「好，掰掰，下週見」):
/// the words up to each punctuation mark are tried as the end.
fn zh_bye_in(text: &str) -> bool {
    if !text.contains('掰') && !text.contains("拜拜") {
        return false;
    }
    text.char_indices()
        .filter(|(_, c)| "，。！？、；：,.!?;:~～…\n".contains(*c))
        .map(|(i, _)| &text[..i])
        .chain(std::iter::once(text))
        .any(|p| crate::closing::zh_bye_ends(p).is_some())
}

/// What comes before a goodbye says it is meant for someone on the caller's
/// side: 「跟阿嬤說掰掰」. Said to us (「跟你說掰掰」), it still counts. Not 「對」:
/// 「對對對，我說掰掰」 is a goodbye.
/// `before`: the caller's words up to the goodbye, letters only.
fn bye_to_someone_else(before: &str) -> bool {
    let mut b = before.trim_end_matches(['掰', '拜', WORD_GAP]);
    while let Some(rest) = b.strip_suffix("bye") {
        b = rest.trim_end_matches(WORD_GAP);
    }
    let Some(b) = b.strip_suffix('說').or_else(|| b.strip_suffix('講')) else {
        return false;
    };
    let chars: Vec<char> = b.chars().collect();
    (chars.len().saturating_sub(7)..chars.len()).rev().any(|j| {
        if !"跟和向".contains(chars[j]) {
            return false;
        }
        let whom: String = chars[j + 1..].iter().collect();
        !whom.is_empty()
            && !["你", "您", "妳", "你們", "您們", "妳們", "大家"].contains(&whom.as_str())
    })
}

/// Natural closing from the model in persona mode (掰掰 / 先這樣 / 再見…).
fn looks_like_persona_closing(text: &str) -> bool {
    looks_like_goodbye(text)
        || crate::locale::ends_with_farewell(text, 2)
        // 「掰」 alone is a common short sign-off (looks_like_goodbye reads it
        // as one when said as a goodbye); 「拜」 alone is not (拜託).
        || ["先這樣", "先这样", "先掛", "先挂", "先不聊", "不聊了"]
            .iter()
            .any(|m| text.contains(m))
}

/// An AI errand's natural closing ([looks_like_persona_closing]) in its words so
/// far, without the greeting-goodbyes it opens with
/// ([crate::closing::without_opening_greeting_byes]): a piece that stops at
/// 「お忙しいところ失礼いたします」 is no farewell. `opened`: it has said more than
/// greetings in a turn before.
fn errand_ai_closing(said: &str, opened: bool) -> bool {
    looks_like_persona_closing(&crate::closing::without_opening_greeting_byes(said, opened))
}

fn errand_closing_in(said: &str, opened: bool, lang: Option<crate::locale::Lang>) -> bool {
    errand_ai_closing(said, opened)
        || (opened
            && match lang {
                Some(l) => crate::closing::ai_says_farewell_in(said, l),
                None => crate::closing::ai_says_translated_farewell(said),
            })
}

/// Speech-to-text config for the caller's side: `langs` as language hints
/// ([`CallLangPlan::caller_stt`]; `None` = it detects the language itself) and
/// no vocabulary.
fn stt_caller_config(langs: Option<&[&'static str]>) -> Value {
    stt_caller_config_for(langs, &crate::locale::active())
}

/// [`stt_caller_config`] for given settings: the language hints only. The
/// owner's name and the call logic's key words (保險, 管理室, 包裹, 國際電話…) used
/// to go in as vocabulary. A caller on a local number may speak any language,
/// and the vocabulary pulled what they said into the owner's: measured on
/// phone-quality audio, a Turkish courier's sentence came out as 「你好。我 Cargo
/// 管理室。包裹。」 and a short Vietnamese one as Chinese, with the same hints
/// and no vocabulary both came out right. The Chinese key words and the
/// carrier's 「這是國際電話，請注意小心詐騙」 were written right without it too,
/// also on a noisy line. A single word did it as well (a caller's "Alo" came
/// out as the owner's name), so nothing is sent.
fn stt_caller_config_for(langs: Option<&[&'static str]>, _active: &crate::locale::Active) -> Value {
    match langs.filter(|l| !l.is_empty()) {
        Some(l) => json!({ "languageCodes": l }),
        None => json!({}),
    }
}

/// Speech-to-text config for the callee of an AI call-back: language hints
/// only. No vocabulary: 「國際電話」 (there for the carrier's warning on calls
/// from abroad, which a call-back never gets) is what a silent call-back line
/// came out as, and the AI answered it.
fn stt_callee_config(langs: Option<&[&'static str]>) -> Value {
    match langs.filter(|l| !l.is_empty()) {
        Some(l) => json!({ "languageCodes": l }),
        None => json!({}),
    }
}

/// Speech-to-text config for the other side of an errand: the language hints
/// are the one the AI opens in (`opening`, else the setting's) and the one the
/// owner reads, once each. No owner name: short replies and even farewells
/// were transcribed as that name. No carrier word and none of the call logic's
/// key words: an errand is dialled out, so no carrier warning plays on it, and
/// 「國際電話」 is what a callee's English sentence came out as on a real
/// errand, which the AI then answered in Chinese.
fn stt_errand_config(opening: Option<crate::locale::Lang>, active: &crate::locale::Active) -> Value {
    stt_errand_config_with(opening, None, active)
}

fn stt_errand_config_with(
    opening: Option<crate::locale::Lang>,
    extra_other: Option<&'static str>,
    active: &crate::locale::Active,
) -> Value {
    stt_errand_config_with_region(opening, extra_other, None, active)
}

fn stt_errand_config_with_region(
    opening: Option<crate::locale::Lang>,
    extra_other: Option<&'static str>,
    region: Option<crate::country_profile::Region>,
    active: &crate::locale::Active,
) -> Value {
    let open_lang = opening.unwrap_or(active.lang);
    let notify_region = crate::country_profile::resolve_with(None, active.home_country.as_deref(), active.notify_lang);
    let mut langs: Vec<&'static str> = Vec::new();
    for code in [
        crate::country_profile::stt_in(region, open_lang),
        crate::country_profile::stt_in(notify_region, active.notify_lang),
    ] {
        if !langs.contains(&code) {
            langs.push(code);
        }
    }
    if let Some(code) = extra_other {
        if !langs.contains(&code) {
            langs.push(code);
        }
    }
    stt_callee_config(Some(&langs))
}

/// Speech-to-text hints for the AI's own voice: the call's opening language
/// (`opening`, persona mode — [`CallLangPlan::opening`]) and the setting's, once
/// each. Fixed, whatever the caller's side does: left to detect the language
/// itself, a short 「掰掰」 of ours came out in Latin letters or as Korean, and
/// the AI's own goodbye went unnoticed.
/// `extra`: a language the AI has no setting for that the caller speaks
/// ([`CallLangPlan::caller_other_stt`]): the AI answers in it, and its goodbye in
/// Thai, Russian, Arabic or Hindi must come back in that script to be noticed.
fn stt_ai_config(opening: Option<crate::locale::Lang>, extra: Option<&'static str>) -> Value {
    stt_ai_config_in(None, opening, extra)
}

fn stt_ai_config_in(
    region: Option<crate::country_profile::Region>,
    opening: Option<crate::locale::Lang>,
    extra: Option<&'static str>,
) -> Value {
    json!({ "languageCodes": stt_ai_codes_in(region, opening, extra) })
}

/// The codes of [`stt_ai_config`].
fn stt_ai_codes_in(
    region: Option<crate::country_profile::Region>,
    opening: Option<crate::locale::Lang>,
    extra: Option<&'static str>,
) -> Vec<&'static str> {
    let own = crate::locale::current();
    let mut codes: Vec<&'static str> = Vec::new();
    for l in opening.into_iter().chain([own]) {
        let code = crate::country_profile::stt_in(region, l);
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    if let Some(e) = extra.filter(|e| !codes.contains(e)) {
        codes.push(e);
    }
    codes
}

/// `setup` with `codes` as the hints for the AI's own voice (a rotated session,
/// once the caller turned out to speak another language).
fn with_ai_stt_codes(setup: &Value, codes: &[&'static str]) -> Value {
    let mut s = setup.clone();
    if let Some(o) = s.pointer_mut("/setup").and_then(|x| x.as_object_mut()) {
        o.insert("outputAudioTranscription".into(), json!({ "languageCodes": codes }));
    }
    s
}

/// The caller turned out to speak Thai, Russian, Arabic or Hindi
/// ([`other_script_lang`]) and the AI's hints lack it: the session rotates at
/// the next pause to add it, at the latest this long after.
const AI_STT_ROTATE_FORCE: Duration = Duration::from_secs(30);

/// Live lookup of the caller's number and saved-contact label for `stall_review`.
#[derive(Clone)]
pub struct CallerContextFn(pub Arc<dyn Fn() -> crate::stall_review::CallerContext + Send + Sync>);

impl std::fmt::Debug for CallerContextFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallerContextFn(..)")
    }
}

/// Callback invoked once when a Whitelist caller (`whitelist_mode == "emergency"`)
/// expresses an urgent / emergency matter during the call.
#[derive(Clone)]
pub struct UrgentTransferFn(pub Arc<dyn Fn(&str) + Send + Sync>);

impl std::fmt::Debug for UrgentTransferFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UrgentTransferFn(..)")
    }
}

/// Whether a Whitelist caller's utterance expresses an urgent or emergency matter
/// (across all 9 supported languages): an emergency in context, not a bare word
/// (see [`crate::urgency`]).
pub fn is_urgent_whitelist_turn(text: &str) -> bool {
    crate::urgency::is_urgent(text)
}

/// Per-call sales / scam config (None = not persona mode, or an AI call-back).
#[derive(Debug, Clone)]
pub struct StallCfg {
    /// Set once the caller's words score as sales/scam (agent records the event).
    pub engaged: Arc<AtomicBool>,
    /// Start in Stall mode immediately from second 0 (caller is on the Force-Stall list).
    pub force_start: bool,
    /// [`StallPrompt::Full`] system prompt: the session rotates to it once engaged.
    pub system_prompt: String,
    /// Model of the rotated stall session (setting `gemini_stall_model`; empty =
    /// the call's model). E.g. normal calls on the extended-thinking
    /// model, sales / scam calls go on with `gemini-3.8-live`; with
    /// `gemini-4-live` it is normally left empty.
    pub model: String,
    /// Talk cap once engaged (setting `persona_stall_max_min`), replacing the
    /// normal-call cap.
    pub max_secs: u64,
    /// Caller's number and saved-contact label (read when `stall_review` runs).
    pub caller_context: Option<CallerContextFn>,
    /// Keep a sales / scam caller talking (setting `persona_stall_spam`). Off,
    /// the call is still judged and marked, and the AI goes on as normal.
    pub play_along: bool,
    /// Look at calls no keyword flagged once the caller has said what they
    /// want (setting `scam_review_without_keywords`).
    pub review_without_keywords: bool,
    /// How the call was judged (kind of call, confidence, let go again), for
    /// the call record.
    pub judgement: Arc<std::sync::Mutex<Option<crate::calls::ScamJudgement>>>,
    /// Fired once if a Whitelist caller (`whitelist_mode == "emergency"`) states an emergency.
    pub urgent_transfer: Option<UrgentTransferFn>,
    /// Whitelist urgent call (`whitelist_mode` emergency with the owner's number set): the agent pauses the
    /// AI while the phone dials the owner, ends the session once merged, or has the
    /// AI say the owner did not answer.
    pub urgent_call: Option<Arc<crate::urgent_call::CallCtl>>,
    /// Shop mode as the session started ([`crate::settings_store::RuntimeSettings::shop_mode`]).
    /// A shop's call does not guess a courier or a card desk from the caller's words,
    /// and a repeat after the AI has spoken is not a recording.
    pub shop: bool,
}

/// Same setup, another system prompt (the rotated stall session).
fn setup_with_system_prompt(setup: &Value, prompt: &str) -> Value {
    let mut s = setup.clone();
    if let Some(si) = s.pointer_mut("/setup/systemInstruction") {
        *si = json!({ "parts": [{ "text": prompt }] });
    }
    s
}

/// The rotated stall session's setup: its prompt and, when set, its own model
/// (thinkingConfig follows that model, [`live_thinking_level`]: only the
/// extended-thinking model takes it).
fn stall_session_setup(setup: &Value, prompt: &str, model: &str, thinking_level: &str) -> Value {
    let mut s = if prompt.trim().is_empty() {
        setup.clone()
    } else {
        setup_with_system_prompt(setup, prompt)
    };
    // The stalling session takes no appointments.
    with_appointment_tools(&mut s, false, false, false);
    if let Some(window) = s.pointer_mut("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs") {
        *window = json!(STALL_SERVER_VAD_SILENCE_MS);
    }
    let model = model.trim().trim_start_matches("models/");
    if model.is_empty() {
        return s;
    }
    if let Some(m) = s.pointer_mut("/setup/model") {
        *m = json!(format!("models/{model}"));
    }
    tools::set_thinking(&mut s, live_thinking_level(model, thinking_level));
    s
}

/// Stall just engaged: switch to the stall prompt at the next pause, or by this.
const STALL_PROMPT_SWITCH_FORCE_SECS: u64 = 8;
/// A switch that is due still lets the AI finish the sentence it is saying, this much longer.
const SWITCH_MID_REPLY_GRACE: Duration = Duration::from_secs(12);

/// A due session switch is made without waiting for a pause, but not in the
/// middle of the AI's sentence unless that goes on past the grace.
fn switch_forced(due: tokio::time::Instant, now: tokio::time::Instant, mid_reply: bool) -> bool {
    now >= due && (!mid_reply || now >= due + SWITCH_MID_REPLY_GRACE)
}

/// A normal call with appointments on declares their two functions
/// ([`crate::appointments::tool_declarations`]); every other session has none.
/// `non_blocking`: propose_appointment as `NON_BLOCKING`; `explicit_blocking`:
/// the blocking ones say so ([`LiveFamily::explicit_blocking`]).
fn with_appointment_tools(setup: &mut Value, on: bool, non_blocking: bool, explicit_blocking: bool) {
    if let Some(s) = setup.get_mut("setup").and_then(|x| x.as_object_mut()) {
        match tools::declare(
            tools::ToolSet { appointments: on, end_call: false, errand_as_owner: None },
            non_blocking,
            explicit_blocking,
        ) {
            Some(v) => {
                s.insert("tools".into(), v);
            }
            None => {
                s.remove("tools");
            }
        }
    }
}

/// [`with_appointment_tools`] with what this call's appointments declare: a call
/// that looks at the phone's calendar has its own ([`crate::appointments::ApptSession::declarations`]).
fn with_call_tools(setup: &mut Value, appt: Option<&crate::appointments::ApptSession>, non_blocking: bool, explicit_blocking: bool) {
    with_appointment_tools(setup, appt.is_some(), non_blocking, explicit_blocking);
    if let (Some(a), Some(tools)) = (appt, setup.pointer_mut("/setup/tools")) {
        *tools = a.declarations(non_blocking, explicit_blocking);
    }
}

/// An errand's ask_owner and check_proposal tools replace the inbound tools.
fn with_errand_tools(setup: &mut Value, explicit_blocking: bool, as_owner: bool) {
    if let Some(s) = setup.get_mut("setup").and_then(|x| x.as_object_mut()) {
        if let Some(v) = tools::declare(
            tools::ToolSet { appointments: false, end_call: false, errand_as_owner: Some(as_owner) },
            false,
            explicit_blocking,
        ) {
            s.insert("tools".into(), v);
        }
    }
}

/// What the session rotation state becomes when stalling is released (`Release`):
/// - already rotated to the stall session (`live_is_stall`): build a normal
///   setup (`Some(...)`) even when `appt` is `None`, re-enabling appointment
///   tools when `appt` is `Some`, and ask for a rotation back;
/// - still on the normal session (`!live_is_stall`): clear any pending stall
///   `rotate_setup` and `rotate_due` so no stale rotation fires.
#[allow(clippy::too_many_arguments)]
fn release_rotation(
    live_is_stall: bool,
    setup: &Value,
    base_prompt: &str,
    appt: Option<&crate::appointments::ApptSession>,
    now: chrono::DateTime<chrono::Local>,
    appt_block_sent: bool,
    non_blocking: bool,
    explicit_blocking: bool,
) -> (Option<Value>, bool) {
    if !live_is_stall {
        return (None, false);
    }
    let mut s = setup_with_system_prompt(setup, &call_system_prompt(base_prompt, appt, now, appt_block_sent));
    with_call_tools(&mut s, appt, non_blocking, explicit_blocking);
    (Some(s), true)
}

/// Stalling is off and the call was judged sales or scam. Some when this call's
/// prompt has the question book: the same setup, with that block and the address
/// exception taken out, and the prompt to keep for a later rotation. None when
/// there is no book — the caller must not swap, so the call stays as it was.
pub(crate) fn drop_faq_rotation(
    setup: &Value,
    base_prompt: &str,
    lang: crate::locale::Lang,
    appt: Option<&crate::appointments::ApptSession>,
    now: chrono::DateTime<chrono::Local>,
    appt_block_sent: bool,
) -> Option<(Value, String)> {
    let stripped = crate::prompts::without_faq(base_prompt, lang)?;
    let next_prompt = call_system_prompt(&stripped, appt, now, appt_block_sent);
    let next = setup_with_system_prompt(setup, &next_prompt);
    (next != *setup).then_some((next, stripped))
}

/// The call's system instruction: the stored prompt, then — appointments on —
/// their short part, or (`full`: times came up on the call) the note with the
/// dates and the function's details that went in then, at the current local
/// time (the stored prompt is not changed).
fn call_system_prompt(
    base: &str,
    appt: Option<&crate::appointments::ApptSession>,
    now: chrono::DateTime<chrono::Local>,
    full: bool,
) -> String {
    match appt {
        Some(a) if full => format!("{base}\n\n{}", a.session_note(now)),
        Some(a) => format!("{base}{}", a.opening(now)),
        None => base.to_string(),
    }
}

/// The local date and time as the call's appointments count it.
fn appt_now(appt: Option<&crate::appointments::ApptSession>) -> chrono::DateTime<chrono::Local> {
    appt.map_or_else(chrono::Local::now, |a| a.now())
}

/// The language a mid-call reminder's own words are written in.
/// A call that came in: the prompt's ([`CallLangPlan::prompt_lang`], else the
/// setting). A call the phone dials: the setting's, as before — those reminders
/// are followed by a language note, and rewriting their words in English is untested.
fn kick_body_lang(outbound: Outbound, prompt_lang: crate::locale::Lang) -> crate::locale::Lang {
    if outbound == Outbound::Incoming {
        prompt_lang
    } else {
        crate::locale::current()
    }
}

/// The language of the note after a mid-call instruction ([`in_spoken_language`]).
/// A call that came in: the prompt's. A call the phone dials: English, the
/// language its script is written in.
fn note_pack_lang(outbound: Outbound, prompt_lang: crate::locale::Lang) -> crate::locale::Lang {
    if outbound == Outbound::Incoming {
        prompt_lang
    } else {
        crate::locale::Lang::En
    }
}

/// The system prompt a Live session gets. A call that came in keeps its own
/// prompt: it has the note to answer in the caller's language exactly when the
/// setting `reply_in_caller_language` is on (`prompts::build`), so switching it
/// off takes the note away. The calls the phone dials (an errand, a call-back)
/// get the note on every call, in English (the language their script is written
/// in), not the interface's. Unchanged when that note is there already.
/// An errand whose script speaks a language other than the one it is written in
/// (`spoken`: Cantonese, when the owner chose it) keeps its script's language
/// rule only: the note is about the opening language and Chinese dialects and
/// comes before every language rule above it.
fn session_prompt(prompt: &str, outbound: Outbound, spoken: Option<&str>) -> String {
    match outbound {
        Outbound::Incoming => prompt.to_string(),
        Outbound::CallBack => crate::prompts::with_caller_language_note(prompt, crate::locale::Lang::En),
        Outbound::Errand if spoken.is_some() => prompt.to_string(),
        Outbound::Errand => crate::prompts::with_errand_language_note(prompt, crate::locale::Lang::En),
    }
}

/// A session's prompt (in `lang`) when the owner chose Cantonese for the call
/// (`cantonese`): a call that came in and a call-back get the note to speak
/// it ([`crate::prompts::with_cantonese`]); an errand's script says so itself.
fn with_cantonese_note(prompt: &str, cantonese: bool, outbound: Outbound, lang: crate::locale::Lang) -> String {
    if cantonese && outbound != Outbound::Errand {
        crate::prompts::with_cantonese(prompt, lang)
    } else {
        prompt.to_string()
    }
}

/// A speech-to-text config with Cantonese the first language hint when the
/// call speaks it (`cantonese`). One that detects the language itself (no
/// hints) stays so.
fn with_cantonese_stt(mut cfg: Value, cantonese: bool) -> Value {
    if cantonese {
        if let Some(codes) = cfg.get_mut("languageCodes").and_then(Value::as_array_mut) {
            codes.retain(|c| c.as_str() != Some(CANTONESE_STT));
            codes.insert(0, json!(CANTONESE_STT));
        }
    }
    cfg
}

/// The `persona_prompt` log line of each Live session a call opens (the first,
/// a ring prewarm's, a rotation): the prompt's size and what it was scoped to.
struct PromptLog {
    sim: String,
    lang: &'static str,
    region: String,
    /// The spoken variety it carries ([`crate::prompts::Dialect`]).
    dialect: Option<crate::prompts::Dialect>,
    /// Characters of its persona text (the owner's own or the built-in one).
    user_chars: usize,
}

impl PromptLog {
    fn new(
        plan: &CallLangPlan,
        lang: crate::locale::Lang,
        region: Option<crate::country_profile::Region>,
        user_chars: usize,
    ) -> Self {
        Self {
            sim: plan.sim_country.as_deref().map_or_else(|| "-".to_string(), str::to_ascii_uppercase),
            lang: lang.code(),
            region: region.map_or_else(|| "-".to_string(), |r| r.code().to_string()),
            dialect: plan.dialect,
            user_chars,
        }
    }

    fn log(&self, chars: usize, rotate: bool) {
        info!(
            "persona_prompt chars={chars} user_chars={} sim_country={} lang={} region={} dialect={:?} rotate={}",
            self.user_chars,
            self.sim,
            self.lang,
            self.region,
            self.dialect,
            u8::from(rotate)
        );
    }
}

/// The system prompt a setup carries.
fn setup_system_prompt(setup: &Value) -> &str {
    setup
        .pointer("/setup/systemInstruction/parts/0/text")
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Distinct caller keywords → score; ≥ this marks the call as sales/scam…
const STALL_SCORE_THRESHOLD: u32 = 3;
/// …and at least one hit must weigh this much: 「銀行」「客服」「帳戶」「耽誤」 alone
/// are also how a bank opens a real follow-up call.
const STALL_STRONG_WEIGHT: u32 = 2;
/// Persona: line silent this long ("let me transfer you", "let me check") → 「喂？還在嗎？」 ("still there?").
const PERSONA_IDLE_NUDGE_SECS: u64 = 15;
const PERSONA_IDLE_NUDGES_MAX: u32 = 2;
/// Stalling: both sides this quiet after our audio played out → the model speaks up
/// with a new question instead of waiting…
const PERSONA_STALL_IDLE_NUDGE_SECS: u64 = 6;
/// …at most this many times in a row without the caller answering.
const PERSONA_STALL_IDLE_NUDGES_MAX: u32 = 4;
/// Persona: after the nudges, this much more silence ends the call.
const PERSONA_IDLE_END_SECS: u64 = 25;
/// The caller asked us to hold on ("等一下，我去拿", "one moment": see
/// [`crate::locale::asks_to_hold`]) and the line went quiet: the "still there?"
/// question waits this long…
const PERSONA_HOLD_NUDGE_SECS: u64 = 45;
/// …and the quiet line ends the call only after this long.
const PERSONA_HOLD_END_SECS: u64 = 90;
/// We hang up (talk cap, quiet line, no caller): the phone first plays what it
/// still holds of our audio, at most this long — the last word was cut off.
const HANGUP_PLAYOUT_MAX: Duration = Duration::from_millis(1_500);
/// Google drops a Live WebSocket after ~10 minutes. Long persona calls open a
/// fresh session pre-loaded with the call's transcript: at a pause after this age,
const LIVE_ROTATE_AFTER_SECS: u64 = 480;
/// …or regardless of pauses by this age (goAway / a dead socket rotate sooner).
const LIVE_ROTATE_FORCE_SECS: u64 = 560;
/// Successful rotations a call may make beyond one per [`LIVE_ROTATE_AFTER_SECS`] of
/// talk (see [`may_rotate`]). A failed one (the old socket still up) does not
/// count: it is tried again after [`rotate_retry_after`].
const LIVE_ROTATE_MAX: u32 = 6;

/// One more fresh session is allowed: the scheduled ones (one per
/// [`LIVE_ROTATE_AFTER_SECS`] of talk, so a stall call of up to six hours never runs
/// out of them) plus [`LIVE_ROTATE_MAX`] early ones (the stall prompt, a caller's
/// language, goAway, a dropped socket). A session that keeps failing still stops
/// the call within a few rotations instead of reconnecting all call long.
fn may_rotate(rotations: u32, talk: Duration) -> bool {
    let scheduled = u32::try_from(talk.as_secs() / LIVE_ROTATE_AFTER_SECS).unwrap_or(u32::MAX);
    rotations < scheduled.saturating_add(LIVE_ROTATE_MAX)
}

/// Wait before the next try after `fails` failed rotations in a row: 5, 10, 20,
/// then 40 s.
fn rotate_retry_after(fails: u32) -> Duration {
    Duration::from_secs(5 << fails.saturating_sub(1).min(3))
}
/// Text history carried into the new session (most recent part of the call).
const LIVE_HISTORY_MAX_CHARS: usize = 2_500;

/// The caller's side of the merged dialogue (its 對方 lines).
fn caller_lines(dialogue: &str) -> String {
    dialogue
        .lines()
        .filter_map(|l| l.trim().strip_prefix("對方："))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Words only scammers say were heard in this call: among the keyword hits, as
/// they came in (`heard_hard`), or anywhere in the caller's side of `transcript`.
/// Naming the ATM or a code is not one of them ([`scam_ask`]).
#[cfg(test)]
fn hard_words_said(hits: &[String], heard_hard: bool, transcript: &Option<Arc<std::sync::Mutex<String>>>) -> bool {
    hard_words_since(hits, heard_hard, transcript, 0)
}

/// [`hard_words_said`] in what came after the first `from` bytes of the
/// transcript (a caller let go: [`StallReview::released_at`]), or an office
/// naming one of the everyday words there ([`office_names_one`]).
fn hard_words_since(hits: &[String], heard_hard: bool, transcript: &Option<Arc<std::sync::Mutex<String>>>, from: usize) -> bool {
    if heard_hard || hits.iter().any(|h| hard_alone(h)) {
        return true;
    }
    let said = transcript
        .as_ref()
        .and_then(|b| b.lock().ok().and_then(|g| g.get(from..).map(|t| caller_lines(&merge_dialogue_fragments(t)))))
        .unwrap_or_default();
    said_hard(&said) || office_names_one(&said)
}

/// How often the caller has asked politely for a thing only scammers ask for
/// ([`soft_asks`]) and named one ([`times_named`]). Counts, not places in the
/// transcript: speech-to-text puts late words of the caller's in before the
/// AI's answer to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct CallerAsks {
    soft: usize,
    named: usize,
}

/// [`CallerAsks`] of the call so far; `window`: the caller's latest words, when
/// there is no transcript.
fn caller_asks(transcript: &Option<Arc<std::sync::Mutex<String>>>, window: &str) -> CallerAsks {
    let side = if transcript.is_some() { caller_side(transcript) } else { window.to_string() };
    CallerAsks { soft: soft_asks(&side), named: times_named(&side) }
}

/// The caller's own code did not come ([`own_code`]) and nothing else about the
/// call asks for a look: no other scam word (`hits`), no ask, no office.
fn only_own_code(transcript: &Option<Arc<std::sync::Mutex<String>>>, window: &str, score: u32, hits: &[String]) -> OwnCode {
    if score_engages(score, hits) || hits.iter().any(|h| !code_word(h) && (everyday_word(h) || crate::scam_db::is_hard(h))) {
        return OwnCode::default();
    }
    let side = if transcript.is_some() { caller_side(transcript) } else { window.to_string() };
    let own = own_code(&side);
    if !own.missing || said_hard(&side) || soft_asks(&side) > 0 || office_names_one(&side) {
        return OwnCode::default();
    }
    own
}

/// The model's words so far end on a farewell (「…好，掰掰。」「再見喔」) — the
/// moment its streaming transcript shows one. Stricter than
/// [`turn_ends_with_closing`]: no 「先這樣」, which also opens a sentence. Thanks
/// after it do not count (「掰掰，謝謝你」).
fn ends_with_farewell(text: &str) -> bool {
    let t = crate::locale::strip_trailing_thanks(text)
        .trim_end_matches(|c: char| {
            c.is_whitespace() || "，。！？、～~…．.!?,;；:：」』）)\"'".contains(c)
        })
        .trim_end_matches(|c: char| "喔哦囉啦呢吧耶齁欸啊".contains(c))
        .to_ascii_lowercase();
    if crate::closing::zh_bye_ends(text).is_some() {
        return true;
    }
    [
        "再見",
        "再见",
        "arrivederci",
        "buona giornata",
        "buongiornata",
        "buonanotte",
        "a presto",
        "a domani",
        "ci vediamo",
        "stammi bene",
        "grazie a lei",
    ]
    .iter()
    .any(|m| t.ends_with(m))
        || crate::locale::ends_with_farewell(text, 0)
}

/// Hang up only when the model's turn ENDS on a farewell —
/// 「先這樣算的話一個月多少？」 is not a goodbye (the plain closing check arms on it).
fn turn_ends_with_closing(text: &str) -> bool {
    let t = crate::locale::strip_trailing_thanks(text);
    let tail: Vec<char> = t.chars().rev().take(5).collect();
    let tail: String = tail.into_iter().rev().collect::<String>().to_ascii_lowercase();
    crate::closing::zh_bye_ends(&t).is_some()
        || ["再見", "再见", "不聊", "先掛", "先挂", "先這樣", "先这样"]
            .iter()
            .any(|m| tail.contains(m))
        || crate::locale::ends_with_farewell(text, 1)
        // The farewells of the translated languages' call speech.
        || crate::closing::ai_says_translated_farewell(text)
}

const STALL_WRAP_UP_MIN_REGION_REASONS: usize = 3;
const STALL_WRAP_UP_RECENT_LIMIT: usize = 3;

#[derive(Default)]
struct RecentWrapUpReasons {
    recent: std::collections::VecDeque<String>,
}

impl RecentWrapUpReasons {
    fn pick(&mut self, candidates: &[String], rand_index: impl FnOnce(usize) -> usize) -> String {
        if candidates.is_empty() {
            return String::new();
        }
        // Avoid the last 3 used reasons; if every candidate was used recently
        // (e.g. a 3-item regional list on its 4th call), drop older entries
        // from the exclusion window first so the immediate previous one stays excluded.
        let mut chosen: Option<&String> = None;
        for exclude_count in (0..=self.recent.len()).rev() {
            let skip = self.recent.len() - exclude_count;
            let pool: Vec<&String> = candidates
                .iter()
                .filter(|c| !self.recent.iter().skip(skip).any(|r| r == *c))
                .collect();
            if !pool.is_empty() {
                let idx = rand_index(pool.len()) % pool.len();
                chosen = Some(pool[idx]);
                break;
            }
        }
        let picked = chosen.unwrap_or(&candidates[0]).clone();
        if self.recent.len() >= STALL_WRAP_UP_RECENT_LIMIT {
            self.recent.pop_front();
        }
        self.recent.push_back(picked.clone());
        picked
    }
}

fn stall_wrap_up_candidates(
    lang: crate::locale::Lang,
    region: Option<crate::country_profile::Region>,
) -> Vec<String> {
    if let Some(r) = region {
        let local = crate::country_profile::wrap_up_reasons(r, lang);
        if local.len() >= STALL_WRAP_UP_MIN_REGION_REASONS {
            return local;
        }
    }
    crate::prompts::pack(lang).stall_wrap_up_reasons.clone()
}

fn persona_stall_wrap_up_with(
    lang: crate::locale::Lang,
    region: Option<crate::country_profile::Region>,
    recent: &mut RecentWrapUpReasons,
    rand_index: impl FnOnce(usize) -> usize,
) -> String {
    let p = crate::prompts::pack(lang);
    let candidates = stall_wrap_up_candidates(lang, region);
    let reason = recent.pick(&candidates, rand_index);
    let text = crate::prompt_book::fill_in(&p.kick_stall_wrap_up, &[("reason", &reason)]);
    crate::prompts::client_turn(&text)
}

fn random_reason_index(len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let mut buf = [0u8; 8];
    if getrandom::getrandom(&mut buf).is_ok() {
        (u64::from_le_bytes(buf) as usize) % len
    } else {
        0
    }
}

static RECENT_STALL_WRAP_UP: std::sync::OnceLock<std::sync::Mutex<RecentWrapUpReasons>> =
    std::sync::OnceLock::new();

fn persona_stall_wrap_up_client_content() -> String {
    persona_stall_wrap_up_in(crate::locale::current(), None)
}

fn persona_stall_wrap_up_in(
    lang: crate::locale::Lang,
    region: Option<crate::country_profile::Region>,
) -> String {
    let lock = RECENT_STALL_WRAP_UP
        .get_or_init(|| std::sync::Mutex::new(RecentWrapUpReasons::default()));
    let mut recent = lock.lock().unwrap_or_else(|e| e.into_inner());
    persona_stall_wrap_up_with(lang, region, &mut recent, random_reason_index)
}

/// Sales / scam stalling: the caller is trying to leave and the model is told
/// to hold them. `we_said_bye`: the model answered with a farewell of
/// its own; otherwise it has not answered at all.
fn persona_stall_keep_client_content(we_said_bye: bool) -> String {
    persona_stall_keep_in(we_said_bye, crate::locale::current())
}

fn persona_stall_keep_in(we_said_bye: bool, lang: crate::locale::Lang) -> String {
    let p = crate::prompts::pack(lang);
    let lead = if we_said_bye {
        &p.kick_stall_keep_lead_bye
    } else {
        &p.kick_stall_keep_lead
    };
    crate::prompts::client_turn(&p.kick_stall_keep.replace("{lead}", lead))
}

/// [persona_stall_keep_client_content] with the stalling engine's last bait
/// line (crate::stall_script) when the call has one: the caller is leaving or
/// the AI started a farewell, so the retain stage's cue goes with the nudge.
fn persona_stall_keep_with_retain(
    we_said_bye: bool,
    engine: &mut Option<crate::stall_script::StallEngine>,
    serial: &str,
    lang: crate::locale::Lang,
) -> String {
    let Some(e) = engine.as_mut() else {
        return persona_stall_keep_in(we_said_bye, lang);
    };
    let cue = e.take_retain();
    info!(
        "stall_stage stage={} tactic={} typology={} turn={} via=keep_nudge serial={serial}",
        cue.stage.name(),
        cue.tactic,
        e.typology(),
        cue.turn
    );
    let p = crate::prompts::pack(lang);
    let lead = if we_said_bye {
        &p.kick_stall_keep_lead_bye
    } else {
        &p.kick_stall_keep_lead
    };
    crate::prompts::client_turn(&format!("{} {}", p.kick_stall_keep.replace("{lead}", lead), cue.text))
}

/// Stalling: after the caller's bye, give the model this long to answer on its own
/// before it is told to hold them.
const STALL_KEEP_WAIT: Duration = Duration::from_millis(2_500);
/// Stalling: "hey, wait" nudges per call (the talk cap ends the call anyway).
const STALL_KEEP_MAX: u32 = 12;

/// Stalling, at the end of a model turn: why the model is told now to hold the
/// caller, if it is. Once per turn — the leftover words of a cut farewell also
/// ended the turn on a closing, and the AI said 「欸等一下」 twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StallKeepAtTurnEnd {
    /// Its farewell was cut while it was still generating; the nudge waited for its end.
    FarewellCut,
    /// It ended on a closing the streaming check missed (「先這樣」).
    AiSaidBye,
}

/// `farewell_cut`: a cut is waiting for this turn's end; `turn_kept`: a nudge
/// already went for this turn; `ends_on_closing`: the turn ends on a closing
/// (and another nudge is allowed).
fn stall_keep_at_turn_end(farewell_cut: bool, turn_kept: bool, ends_on_closing: bool) -> Option<StallKeepAtTurnEnd> {
    if farewell_cut {
        Some(StallKeepAtTurnEnd::FarewellCut)
    } else if !turn_kept && ends_on_closing {
        Some(StallKeepAtTurnEnd::AiSaidBye)
    } else {
        None
    }
}

fn persona_resume_reply_client_content() -> String {
    persona_resume_in(crate::locale::current())
}

fn persona_resume_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_resume)
}

/// Sales / scam: a second look ([`crate::stall_review`]) before the AI starts
/// keeping the caller busy, and one more once it has started. The AI talks on
/// meanwhile.
///
/// - Keywords crossed the line ([`StallReview::should_ask`]). A call reviewed as
///   normal is looked at again only once the score has grown by
///   [`STALL_REVIEW_STEP`], at most [`STALL_REVIEW_MAX`] such looks a call.
/// - No keywords ([`StallReview::should_ask_blind`]): a caller who is not a contact
///   is looked at once they have said what they want (their second turn with
///   something in it, or [`BLIND_FIRST_UNITS`] words) and again after
///   [`BLIND_NEXT_UNITS`] more, at most [`BLIND_MAX`] times. Scams in words no list has
///   (a new script, a language without keywords, a speech-to-text slip) were
///   never looked at before; a number marked or judged sales / scam before is
///   looked at after its first such turn.
/// - Too early (the caller has only said who they are) or a low-confidence
///   scam: looked at again once their turn has ended. The look takes about a
///   second, and by then the caller has often finished that turn ("…信用卡風險
///   管控中心。您的帳戶被誤設成分期付款，要請您現在去ATM解除分期。") and the AI is
///   answering: a look at a turn that ended, or got more keywords, while it was
///   being looked at is asked again at once, not a whole turn later. Such looks
///   do not count against the caps. The [`STALL_REVIEW_EARLY_MAX`]th "too early" of
///   a keyword-flagged call counts as a scam; a second low-confidence scam in a
///   row does when keywords flagged the call, and is let be when none did.
/// - A scam answer with nothing behind it (no keyword crossed the line, no words
///   only scammers say, the owner never marked the number): speech-to-text
///   mishears, and a reminder to pay the water bill came out as a refund and was
///   kept talking. A sure one stalls only when the look after the caller's next
///   turn says scam again (asked even past [`BLIND_MAX`]); a likely one counts as
///   unsure, like a low-confidence one.
/// - An everyday call ([`crate::scenario::ordinary`]: a courier, a notice, setting a
///   time, a card desk checking one purchase, with nothing a scammer asks for or
///   threatens): keywords alone do not back the look's "scam", so it goes as
///   above. A sales pitch the keywords flagged still does (except on a card
///   desk's purchase check), and so do words only scammers say and the owner's mark.
/// - No answer ([`Verdict::Unavailable`]): words only scammers say still stall the
///   caller; a contact or a number the owner marked safe is left alone; anything
///   else is looked at again after the caller's next turn. After
///   [`STALL_REVIEW_FAIL_MAX`] failures in a row (at once without a key) the keywords
///   decide alone, as before the review existed: Gemini being down must not let
///   an obvious scam through. Taking every failure for a scam kept ordinary
///   callers talking for a whole call.
/// - Stalling ([`StallReview::should_ask_confirm`]): one more look after the
///   caller's next [`CONFIRM_AFTER_TURNS`] turns (one, if long); a sure "normal" lets
///   the caller go back to an ordinary call ([`StallVerdictStep::Release`]). A
///   check that does not answer can be retried on the next turn. New caller
///   details can also prompt another look, within [`CONFIRM_MAX`].
/// - Words only scammers say anywhere in the caller's side of the call: it takes
///   two sure "normal" answers in a row to let them go
///   ([`CONFIRM_SURE_NORMALS`]), stalling starts again when a caller who was let go
///   says them, and an unsure "normal" is looked at once more. A sure "normal"
///   still holds in a call that was never stalled (a bank or a relative warning
///   about codes).
/// - An everyday word alone (the ATM, a code, a gift card: [`scam_ask`]) asks for
///   a look and backs its "scam", but never stalls a caller without one.
/// - A polite ask for one of those things, or one spread over sentences
///   ([`soft_asks`]): looked at at once, whatever was looked at before
///   ([`StallReview::should_ask_for_ask`]). Only a sure "normal" lets it be: no
///   answer or an unsure one stalls the caller.
/// - The caller's own code that did not come backs no "scam" ([`only_own_code`]);
///   asked to have it sent again too, and nothing else said, it is not looked at.
/// - A caller who asked for one, was stalled and let go: naming one again asks for
///   a look too, and asking outright stalls them at once.
const STALL_REVIEW_MAX: u32 = 3;
const STALL_REVIEW_STEP: u32 = 2;
/// The keywords trip mid-sentence: the first look may see half the
/// introduction, the next one the whole of it, a third the caller's matter.
const STALL_REVIEW_EARLY_MAX: u32 = 4;
/// …of a caller who asked for one of a scammer's things, or says they are the
/// police or a bank and named one.
const STALL_REVIEW_EARLY_MAX_ASKED: u32 = 2;
/// Failed looks in a row before the keywords decide alone.
const STALL_REVIEW_FAIL_MAX: u32 = 2;
/// Looks at a call no keyword flagged.
const BLIND_MAX: u32 = 3;
/// The first of them: once the caller has had this many turns with something in them…
const BLIND_FIRST_TURNS: u32 = 2;
/// …or has said this much (see [`content_units`]).
const BLIND_FIRST_UNITS: usize = 24;
/// The next ones: once the caller has said this much more.
const BLIND_NEXT_UNITS: usize = 16;
/// A caller turn with less is a 「喂？」 or a 「嗯」, not something said.
const CONTENT_TURN_UNITS: usize = 4;
/// Stalling: the check whether to let the caller go comes after this many of their turns…
const CONFIRM_AFTER_TURNS: u32 = 2;
/// …or after one, when they have said this much since stalling started.
const CONFIRM_EARLY_UNITS: usize = 12;
/// Regular checks per call, and one more when the last one was the first sure
/// "normal" of the two it takes. A caller asking about the AI gets a separate look.
const CONFIRM_MAX: u32 = 2;
/// Sure "normal" answers in a row that let a caller go who said words only
/// scammers say.
const CONFIRM_SURE_NORMALS: u32 = 2;
/// Looks asked again in a call because an everyday call's looks kept failing
/// (Gemini down): one per caller turn, then no more until more keywords come.
const EVERYDAY_RETRY_MAX: u32 = 3;

/// Why a look was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LookOrigin {
    #[default]
    Keywords,
    Blind,
    Confirm,
    /// The caller asked for a thing only scammers ask for, politely, or named it
    /// again: counted against no cap.
    Ask,
}

/// Why the call was judged sales / scam (recorded with it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EngageWhy {
    /// The second look said so.
    #[default]
    Review,
    /// The look did not answer, and the caller said words only scammers say.
    HardWords,
    /// The look kept failing: the keywords decided alone.
    KeywordRule,
}

impl EngageWhy {
    fn as_str(self) -> &'static str {
        match self {
            EngageWhy::Review => "review",
            EngageWhy::HardWords => "hard_words",
            EngageWhy::KeywordRule => "keywords",
        }
    }
}

/// What the call looks like when a verdict comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct StallFacts {
    /// The keyword score crossed the line ([`stall_engages`]).
    flagged: bool,
    /// Words only scammers say were heard ([`hard_words_since`]).
    hard_hit: bool,
    /// A polite ask no look has let be yet ([`soft_asks`]).
    soft_ask: bool,
    /// The caller asked for one of the things, was let go, and named one again.
    named_again: bool,
    /// One of the two came after what the look read.
    ask_unseen: bool,
    /// The keywords crossed the line only for an everyday word (the ATM, a code).
    everyday_only: bool,
    /// Their own code did not come, they want it sent again, and that is all.
    resend_only: bool,
    /// A saved contact or a number the owner marked safe.
    protected: bool,
    /// The owner marked the number scam / sales (not an earlier automatic verdict).
    owner_flagged: bool,
    /// An everyday call ([`ordinary_call`]): keywords alone do not back a "scam".
    ordinary: Option<crate::scenario::Scenario>,
    /// The keywords heard point to a sales pitch ([`hits_point_to_sales`]).
    sales_hits: bool,
}

impl StallFacts {
    /// Something besides the look says sales / scam: the keywords (not on an
    /// everyday call), words only scammers say, or the owner's own mark on the number.
    fn backed(&self) -> bool {
        self.keywords_back() || self.hard_hit || self.owner_flagged
    }

    /// The keywords crossed the line, and the call is no everyday call.
    fn keywords_back(&self) -> bool {
        self.flagged && self.ordinary.is_none()
    }

    /// The facts for this answer: a sales pitch the keywords flagged is no
    /// everyday call (a free class to book, insurance dressed as a notice),
    /// unless it is a card desk checking one purchase (a card's name reads as a
    /// card sale).
    fn for_answer(self, review: &crate::stall_review::Review) -> StallFacts {
        let sales = review
            .typology
            .as_deref()
            .and_then(crate::scam_db::typology)
            .is_some_and(|t| t.category == crate::scam_db::Category::Sales);
        if sales && self.flagged && self.ordinary != Some(crate::scenario::Scenario::BankVerify) {
            return StallFacts { ordinary: None, ..self };
        }
        self
    }

    /// The facts when the keywords alone decide (the look keeps failing):
    /// keywords pointing to a sales pitch make it no everyday call
    /// ([`everyday_for_keywords`]).
    fn for_keywords(self) -> StallFacts {
        if self.sales_hits && self.flagged && self.ordinary != Some(crate::scenario::Scenario::BankVerify) {
            return StallFacts { ordinary: None, ..self };
        }
        self
    }
}

/// The caller's side of the whole call so far (`transcript`: the session's raw transcript).
fn caller_side(transcript: &Option<Arc<std::sync::Mutex<String>>>) -> String {
    transcript
        .as_ref()
        .and_then(|b| b.lock().ok().map(|g| caller_lines(&merge_dialogue_fragments(&g))))
        .unwrap_or_default()
}

#[derive(Debug, Default)]
struct StallReview {
    /// A review is under way.
    pending: bool,
    /// Why the pending (or put-off) look was asked.
    origin: LookOrigin,
    /// Reviews asked for this call.
    asked: u32,
    /// Reviews that came back too early to tell.
    early: u32,
    /// Keyword looks that count against [`STALL_REVIEW_MAX`] (the pending one included).
    kw_spent: u32,
    /// Looks without keywords asked.
    blind: u32,
    /// How much the caller had said at the last look (see [`content_units`]).
    units_seen: usize,
    /// Looks that did not answer, in a row.
    fails_in_row: u32,
    /// Low-confidence scam answers in a row.
    lows: u32,
    /// Unsure "normal" answers while words only scammers say were heard.
    hard_unsure: u32,
    /// The look kept failing (or there is no key): the keywords decide alone.
    keyword_rule: bool,
    /// Why the last verdict engaged.
    why: EngageWhy,
    /// The score the last "normal" verdict was given at.
    normal_at: Option<u32>,
    /// The last look was too early, unsure or unanswered: the next one goes
    /// when the caller's next turn has ended ([`StallReview::should_ask_after_turn`]).
    after_turn: Option<LookOrigin>,
    /// The caller's turn ended while the pending review was under way
    /// ([`StallReview::note_caller_turn_end`]): it saw only part of that turn.
    turn_ended: bool,
    /// Stalling: caller turns ended since it started, what they had said when it
    /// started or last checked.
    stall_turns: u32,
    units_at_engage: usize,
    units_at_confirm: usize,
    confirm_asked: bool,
    /// Checks to let the caller go asked so far (see [`CONFIRM_MAX`]).
    confirms: u32,
    /// The last check did not answer: ask again after the caller's next turn.
    confirm_again: bool,
    /// Checks in a row that said a sure "normal" although the caller said words
    /// only scammers say (see [`CONFIRM_SURE_NORMALS`]).
    sure_normals: u32,
    /// The transcript's length when the caller was last let go: words only
    /// scammers say count from there on.
    released_at: usize,
    /// The caller asked for what only scammers ask for, outright at some point of
    /// the call or politely and was stalled: once let go, naming such a thing gets
    /// them looked at again.
    asked_for_it: bool,
    /// Their asks up to the last sure "normal" or release: only more count.
    asks_let_be: CallerAsks,
    /// Their asks in what the last look read.
    asks_read: CallerAsks,
    /// The check asked because the caller asked whether it is an AI
    /// ([`StallReview::should_ask_confirm_for_identity`]).
    identity_confirm: bool,
    /// A sure "scam" with nothing else behind it: it stalls only if the look
    /// after the caller's next turn says so again (not past [`BLIND_MAX`]).
    unbacked_scam: bool,
    /// There is no Gemini key: no look is asked again.
    no_key: bool,
    /// The call was let be only because it is an everyday one (the keywords
    /// would have stalled it): looked at again once it is not
    /// ([`StallReview::reopen_unless_everyday`]).
    everyday_normal: bool,
    /// Looks asked again because an everyday call's looks kept failing
    /// (at most [`EVERYDAY_RETRY_MAX`]).
    everyday_retries: u32,
}

/// What a verdict does to the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StallVerdictStep {
    /// Sales / scam: the AI starts stalling (stalling off: the call is marked so).
    Engage,
    /// A recording or voice menu: the AI goes quiet and we hang up (see [`ivr_hangs_up`]).
    Ivr,
    /// An ordinary call (or nothing new): nothing changes.
    Carry,
    /// Too early, unsure or unanswered: nothing changes until the caller's next turn has ended.
    AfterTurn,
    /// Too early or unsure, but the caller's turn ended or more keywords came
    /// while it was being looked at: look again now (already counted as asked).
    AskAgain,
    /// Stalling, and the check says a sure "normal": back to an ordinary call.
    Release,
    /// Stalling, and the check says a sure "normal", but the caller said words only
    /// scammers say somewhere in the call: it stays a stall until the next check
    /// says so too.
    KeepForHardWords,
}

impl StallReview {
    /// The keyword score is now `score` (`flagged`: [`stall_engages`]): ask for a review?
    fn should_ask(&mut self, flagged: bool, score: u32) -> bool {
        if !flagged || self.no_key || self.pending || self.after_turn.is_some() || self.kw_spent >= STALL_REVIEW_MAX {
            return false;
        }
        if self.normal_at.is_some_and(|at| score < at + STALL_REVIEW_STEP) {
            return false;
        }
        self.start(LookOrigin::Keywords);
        true
    }

    /// `asks` holds more than `seen`: a polite ask, or (asked for one and let go
    /// before) one of the things named again.
    fn more_asked(&self, asks: CallerAsks, seen: CallerAsks) -> (bool, bool) {
        (asks.soft > seen.soft, self.asked_for_it && self.released_at > 0 && asks.named > seen.named)
    }

    /// [`Self::more_asked`] since a look last let the caller be, for [`StallFacts`]:
    /// the polite ask, the thing named again, and whether the look under way
    /// did not read it.
    fn standing_asks(&self, asks: CallerAsks) -> (bool, bool, bool) {
        let (soft, named) = self.more_asked(asks, self.asks_let_be);
        let (soft_since, named_since) = self.more_asked(asks, self.asks_read);
        (soft, named, (soft && soft_since) || (named && named_since))
    }

    /// The caller has asked (`asks`) in words no look has read: look now, past
    /// the caps and in place of a look put off to the end of their turn. While a
    /// look is under way its answer sees to it ([`StallFacts::ask_unseen`]).
    fn should_ask_for_ask(&mut self, asks: CallerAsks) -> bool {
        let (soft, named, unseen) = self.standing_asks(asks);
        if !(soft || named) || !unseen || self.pending || self.no_key {
            return false;
        }
        self.after_turn = None;
        self.start(LookOrigin::Ask);
        true
    }

    fn start(&mut self, origin: LookOrigin) {
        self.pending = true;
        self.origin = origin;
        self.asked += 1;
        match origin {
            LookOrigin::Keywords => self.kw_spent += 1,
            LookOrigin::Blind => self.blind += 1,
            LookOrigin::Ask => {}
            LookOrigin::Confirm => {
                self.confirm_asked = true;
            }
        }
    }

    /// A look without keywords may still be asked: under [`BLIND_MAX`], or the one
    /// that must say "scam" again before stalling starts.
    fn blind_left(&self) -> bool {
        self.blind < BLIND_MAX || self.unbacked_scam
    }

    /// Why the look under way was asked, for the request.
    fn purpose(&self) -> crate::stall_review::Purpose {
        match self.origin {
            LookOrigin::Keywords | LookOrigin::Ask => crate::stall_review::Purpose::Keywords,
            LookOrigin::Blind => crate::stall_review::Purpose::Content,
            LookOrigin::Confirm => crate::stall_review::Purpose::Confirm,
        }
    }

    /// The caller's turn has just ended (the AI's reply started): ask for the
    /// review a too-early, unsure or unanswered look put off?
    fn should_ask_after_turn(&mut self) -> bool {
        let Some(origin) = self.after_turn else { return false };
        if self.pending {
            return false;
        }
        self.after_turn = None;
        if origin == LookOrigin::Blind && !self.blind_left() {
            return false;
        }
        self.start(origin);
        true
    }

    /// The caller's turn has just ended: a review under way saw only part of it.
    fn note_caller_turn_end(&mut self) {
        if self.pending {
            self.turn_ended = true;
        }
    }

    /// A caller turn ended without keywords crossing the line: the caller has
    /// had `turns` turns with something in them and said `units` so far
    /// (`eager`: the number was marked or judged sales / scam before). Look anyway?
    fn should_ask_blind(&mut self, units: usize, turns: u32, eager: bool) -> bool {
        if self.pending || self.after_turn.is_some() || self.keyword_rule || self.blind >= BLIND_MAX {
            return false;
        }
        let ready = if self.blind == 0 {
            turns >= BLIND_FIRST_TURNS || units >= BLIND_FIRST_UNITS || (eager && turns >= 1)
        } else {
            true
        };
        // Nothing new since the last look (of any kind): not again.
        let fresh = self.units_seen == 0 || units >= self.units_seen + BLIND_NEXT_UNITS;
        if !ready || !fresh {
            return false;
        }
        self.units_seen = units;
        self.start(LookOrigin::Blind);
        true
    }

    /// A look of any kind was asked when the caller had said `units`.
    fn seen(&mut self, units: usize) {
        self.units_seen = self.units_seen.max(units);
    }

    /// The call was let be only because it is an everyday one; `everyday`: it
    /// still is. Once it is not (the caller asked for a code, a fee, a
    /// transfer…), the keywords may ask for a look again at once.
    fn reopen_unless_everyday(&mut self, everyday: bool) {
        if self.everyday_normal && !everyday {
            self.everyday_normal = false;
            self.normal_at = None;
        }
    }

    /// Stalling started when the caller had said `units`.
    fn note_engaged(&mut self, units: usize) {
        self.stall_turns = 0;
        self.units_at_engage = units;
        self.sure_normals = 0;
    }

    /// The caller was let go at `score`, the transcript `at` bytes long and
    /// `asks` in it: only what they say from now on can stall them again.
    fn note_released(&mut self, score: u32, at: usize, asks: CallerAsks) {
        self.released_at = at;
        self.asked_for_it |= asks.soft > self.asks_let_be.soft;
        self.asks_let_be = asks;
        self.asks_read = asks;
        self.early = 0;
        self.normal_at = Some(score);
        self.everyday_normal = false;
        self.keyword_rule = false;
        self.fails_in_row = 0;
        self.hard_unsure = 0;
        self.kw_spent = 0;
        self.sure_normals = 0;
    }

    /// Regular checks this call may have.
    fn confirm_cap(&self) -> u32 {
        CONFIRM_MAX + u32::from(self.sure_normals > 0)
    }

    /// Unmistakable scam-only words (`hard: true`) from a caller who is not a
    /// saved contact or safe-marked number engage stalling at once without
    /// waiting for an HTTP review round-trip.
    fn engage_hard_at_once(&mut self, flagged: bool, hard: bool, protected: bool) -> bool {
        if !flagged || !hard || protected {
            return false;
        }
        self.why = EngageWhy::HardWords;
        true
    }

    /// Stalling, a caller turn just ended (`units` said so far): check now whether
    /// they should be let go? After the first look, wait for a substantial
    /// turn that adds to the conversation, or retry an unanswered look.
    fn should_ask_confirm(&mut self, units: usize, new_detail: bool) -> bool {
        self.stall_turns += 1;
        if self.pending || self.no_key || self.confirms >= self.confirm_cap() {
            return false;
        }
        let (since, fresh) = if self.confirms == 0 {
            (self.units_at_engage, true)
        } else {
            (self.units_at_confirm, new_detail)
        };
        let enough = self.stall_turns >= CONFIRM_AFTER_TURNS || units.saturating_sub(since) >= CONFIRM_EARLY_UNITS;
        if !(self.confirm_again || (fresh && enough)) {
            return false;
        }
        self.confirm_again = false;
        self.confirms += 1;
        self.stall_turns = 0;
        self.units_at_confirm = units;
        self.start(LookOrigin::Confirm);
        true
    }

    /// Stalling, and the caller just asked whether they are talking to a
    /// robot, an AI, a real person or a recording (`asks`): a caller judged
    /// wrongly gets one more check whether to be let go (a sure "normal" brings
    /// back the normal prompt), whether or not the stalling call admits it
    /// (answering as the owner with `persona_stay_owner` on it does not).
    /// Once a call.
    fn should_ask_confirm_for_identity(&mut self, asks: bool) -> bool {
        if !asks || self.identity_confirm || self.pending || self.no_key {
            return false;
        }
        self.identity_confirm = true;
        self.start(LookOrigin::Confirm);
        true
    }

    /// The verdict of the review asked at `score`, the score unchanged since.
    #[cfg(test)]
    fn verdict(&mut self, verdict: crate::stall_review::Verdict, score: u32) -> StallVerdictStep {
        self.verdict_now(verdict, score, score)
    }

    /// A sure verdict of a keyword-flagged call asked at score `asked_at`; the score is `now`.
    #[cfg(test)]
    fn verdict_now(&mut self, verdict: crate::stall_review::Verdict, asked_at: u32, now: u32) -> StallVerdictStep {
        let facts = StallFacts {
            flagged: true,
            ..StallFacts::default()
        };
        self.decide(&crate::stall_review::Review::of(verdict), asked_at, now, facts)
    }

    /// Look again now (`more`: the caller said more while it was looked at) or
    /// after their next turn; a look without keywords past its cap is not asked.
    fn again(&mut self, origin: LookOrigin, more: bool) -> StallVerdictStep {
        if origin == LookOrigin::Blind && !self.blind_left() {
            return StallVerdictStep::Carry;
        }
        if more {
            self.start(origin);
            StallVerdictStep::AskAgain
        } else {
            self.after_turn = Some(origin);
            StallVerdictStep::AfterTurn
        }
    }

    /// The answer to the look asked at score `asked_at` (the score is `now`).
    fn decide(&mut self, review: &crate::stall_review::Review, asked_at: u32, now: u32, facts: StallFacts) -> StallVerdictStep {
        use crate::stall_review::{Confidence, Verdict};
        self.pending = false;
        let mut origin = self.origin;
        // Whatever it was asked for, it is now about the ask: it goes on past the
        // caps of the others and is not one of theirs.
        if (facts.soft_ask || facts.named_again) && matches!(origin, LookOrigin::Keywords | LookOrigin::Blind) {
            if origin == LookOrigin::Keywords {
                self.kw_spent = self.kw_spent.saturating_sub(1);
            }
            origin = LookOrigin::Ask;
        }
        let more = std::mem::take(&mut self.turn_ended) || now > asked_at || facts.ask_unseen;
        let not_spent = |s: &mut Self| {
            if origin == LookOrigin::Keywords {
                s.kw_spent = s.kw_spent.saturating_sub(1);
            }
        };
        if origin == LookOrigin::Confirm {
            // No answer (too slow, a server error): asked again after the
            // caller's next turn, or a caller judged wrongly is kept to the end.
            if review.verdict == Verdict::Unavailable && self.confirms < self.confirm_cap() {
                self.confirm_again = true;
                return StallVerdictStep::AfterTurn;
            }
            // Stalling already: only a sure "normal" changes anything, and after
            // words only scammers say (a spoofed number asking for a code can
            // sound ordinary to the look) only the second one in a row, the
            // caller having said more in between.
            if review.verdict != Verdict::Normal || review.confidence != Confidence::High {
                if review.verdict != Verdict::Unavailable {
                    self.sure_normals = 0;
                }
                return StallVerdictStep::Carry;
            }
            if facts.hard_hit || facts.soft_ask || facts.named_again {
                self.sure_normals += 1;
                if self.sure_normals < CONFIRM_SURE_NORMALS {
                    self.why = EngageWhy::HardWords;
                    self.confirm_again = true;
                    return StallVerdictStep::KeepForHardWords;
                }
            }
            self.confirm_again = false;
            return StallVerdictStep::Release;
        }
        if facts.resend_only && review.verdict != Verdict::IvrRecording {
            // The look was asked before they said so. The model takes "my code did
            // not come, send it again" for a scam.
            self.after_turn = None;
            self.unbacked_scam = false;
            self.lows = 0;
            self.normal_at = Some(asked_at);
            return StallVerdictStep::Carry;
        }
        let facts = facts.for_answer(review);
        if review.verdict == Verdict::Unavailable {
            self.fails_in_row += 1;
            not_spent(self);
            let failed_enough = review.no_key || self.fails_in_row >= STALL_REVIEW_FAIL_MAX;
            if facts.hard_hit || facts.soft_ask || (facts.named_again && failed_enough) {
                self.why = EngageWhy::HardWords;
                return StallVerdictStep::Engage;
            }
            if facts.protected {
                self.normal_at = Some(asked_at);
                return StallVerdictStep::Carry;
            }
            if failed_enough {
                let facts = facts.for_keywords();
                if (facts.ordinary.is_some() || facts.everyday_only) && !review.no_key {
                    // An everyday call or word: the keywords alone do not stall it, and
                    // the call is not left to them for good either (a pitch or
                    // Gemini back later still counts). Look again after the
                    // caller's next turn, at most EVERYDAY_RETRY_MAX times;
                    // then let be until more keywords come or it is no
                    // everyday call any more (words only scammers say still
                    // stall it at once).
                    if self.everyday_retries < EVERYDAY_RETRY_MAX {
                        self.everyday_retries += 1;
                        return self.again(origin, false);
                    }
                    self.normal_at = Some(asked_at);
                    self.everyday_normal = true;
                    return StallVerdictStep::Carry;
                }
                self.keyword_rule = true;
                self.no_key |= review.no_key;
                if facts.keywords_back() && !facts.everyday_only {
                    self.why = EngageWhy::KeywordRule;
                    return StallVerdictStep::Engage;
                }
                return StallVerdictStep::Carry;
            }
            self.after_turn = Some(origin);
            return StallVerdictStep::AfterTurn;
        }
        self.fails_in_row = 0;
        self.why = EngageWhy::Review;
        // Only the look says "scam", and only the caller's words (often misheard
        // by speech-to-text) to go on: a sure answer must hold after the caller's
        // next turn, a likely one counts as unsure.
        let unbacked = !facts.backed();
        let sure_twice = std::mem::take(&mut self.unbacked_scam);
        // A shop or a payment service about an order, with no code, money or card
        // asked for in the whole call: the look alone does not stall it. The ask,
        // when it comes, is a scam of another kind (a code, a transfer) or a hit.
        if review.verdict == Verdict::ScamOrSales
            && unbacked
            && now == 0
            && review.typology.as_deref() == Some("fake_shop_order_error")
            && !(facts.hard_hit || facts.soft_ask || facts.named_again || facts.owner_flagged)
        {
            not_spent(self);
            return self.again(origin, more);
        }
        match review.verdict {
            Verdict::ScamOrSales if facts.soft_ask => StallVerdictStep::Engage,
            Verdict::ScamOrSales if unbacked && sure_twice && review.confidence != Confidence::Low => {
                self.lows = 0;
                StallVerdictStep::Engage
            }
            Verdict::ScamOrSales if unbacked && review.confidence == Confidence::High => {
                self.unbacked_scam = true;
                self.lows = 0;
                not_spent(self);
                self.after_turn = Some(origin);
                StallVerdictStep::AfterTurn
            }
            Verdict::ScamOrSales if review.confidence == Confidence::Low || unbacked => {
                self.lows += 1;
                not_spent(self);
                if self.lows >= 2 {
                    self.lows = 0;
                    if facts.keywords_back() || facts.hard_hit {
                        return StallVerdictStep::Engage;
                    }
                    // Unsure twice, and no keyword says so either (or only on an
                    // everyday call): let it be.
                    self.normal_at = Some(asked_at);
                    self.everyday_normal = facts.flagged && facts.ordinary.is_some();
                    return StallVerdictStep::Carry;
                }
                self.again(origin, more)
            }
            Verdict::ScamOrSales => StallVerdictStep::Engage,
            Verdict::IvrRecording => StallVerdictStep::Ivr,
            Verdict::Normal => {
                self.lows = 0;
                if facts.hard_hit && review.confidence == Confidence::High && self.confirm_asked {
                    // This call was stalled and let go, and now words only scammers
                    // say: the look was taken in (a spoofed saved number asking for
                    // a code sounds ordinary), and asking it again will not help.
                    // A call never stalled keeps its sure "normal": a saved number
                    // warning about codes is not a scam.
                    self.why = EngageWhy::HardWords;
                    return StallVerdictStep::Engage;
                }
                if facts.soft_ask && review.confidence != Confidence::High && !(more && self.hard_unsure == 0) {
                    // Unsure about a polite ask it read whole.
                    self.why = EngageWhy::HardWords;
                    return StallVerdictStep::Engage;
                }
                if (facts.hard_hit || facts.soft_ask || facts.named_again) && review.confidence != Confidence::High {
                    // Words only scammers say ("the code", the ATM, a safe account,
                    // remote control) and only an unsure "normal": a spoofed number
                    // asking for a code looks like this. Look once more; unsure
                    // twice, it is kept talking as a scam.
                    self.hard_unsure += 1;
                    not_spent(self);
                    if self.hard_unsure >= 2 {
                        self.why = EngageWhy::HardWords;
                        return StallVerdictStep::Engage;
                    }
                    return self.again(origin, more);
                }
                self.normal_at = Some(asked_at);
                self.everyday_normal = false;
                if review.confidence == Confidence::High {
                    self.asks_let_be = self.asks_read;
                }
                if facts.ask_unseen {
                    // Ordinary so far, but the look did not read their ask.
                    self.start(LookOrigin::Ask);
                    return StallVerdictStep::AskAgain;
                }
                StallVerdictStep::Carry
            }
            Verdict::TooEarly => {
                self.early += 1;
                not_spent(self);
                let asked = facts.hard_hit || facts.soft_ask || facts.named_again;
                if asked && self.early >= STALL_REVIEW_EARLY_MAX_ASKED {
                    self.why = EngageWhy::HardWords;
                    return StallVerdictStep::Engage;
                }
                if self.early >= STALL_REVIEW_EARLY_MAX {
                    // Still only who they are: a keyword-flagged call is a scam, as
                    // without the review; an unflagged or everyday one is let be.
                    let keywords = matches!(origin, LookOrigin::Keywords | LookOrigin::Ask) || facts.flagged;
                    if keywords && facts.ordinary.is_none() && !facts.everyday_only {
                        return StallVerdictStep::Engage;
                    }
                    if keywords {
                        // Let be only because it is an everyday call: not asked
                        // again on every word, but again once it is not one.
                        self.normal_at = Some(asked_at);
                        self.everyday_normal = true;
                    }
                    return StallVerdictStep::Carry;
                }
                self.again(origin, more)
            }
            Verdict::Unavailable => StallVerdictStep::Carry,
        }
    }
}

/// How much a caller said: each Han, kana or hangul character counts one,
/// each word of another script one.
fn content_units(text: &str) -> usize {
    let dense = |c: char| {
        ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{ac00}'..='\u{d7af}').contains(&c)
    };
    let mut n = 0;
    let mut in_word = false;
    for c in text.chars() {
        if dense(c) {
            n += 1;
            in_word = false;
        } else if c.is_alphanumeric() {
            if !in_word {
                n += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    n
}

/// The caller's side of the merged dialogue: turns with something in them, and
/// how much they said; the carrier's recorded warning is not the caller.
fn caller_content(dialogue: &str) -> (u32, usize) {
    let mut turns = 0;
    let mut units = 0;
    for line in dialogue.lines() {
        let Some(t) = line.trim().strip_prefix("對方：") else { continue };
        if looks_like_carrier_intl_prompt(t) {
            continue;
        }
        let u = content_units(t);
        units += u;
        if u >= CONTENT_TURN_UNITS {
            turns += 1;
        }
    }
    (turns, units)
}

/// What the call is recorded as once judged: the kind of call the look named,
/// or the one the keywords point to; a scam when only scammers' words were
/// heard, otherwise sales, when neither names one.
fn judgement_of(review: &crate::stall_review::Review, hits: &[String], why: EngageWhy) -> crate::calls::ScamJudgement {
    let typology = review.typology.clone().or_else(|| crate::scam_db::typology_for_hits(hits));
    let kind = match typology.as_deref().and_then(crate::scam_db::typology) {
        Some(t) => t.category.as_str(),
        None if why == EngageWhy::HardWords || hits.iter().any(|h| crate::scam_db::is_hard(h)) => "scam",
        None => "sales",
    };
    let confidence = match (why, review.verdict) {
        (EngageWhy::Review, crate::stall_review::Verdict::ScamOrSales) => review.confidence.as_str(),
        (EngageWhy::Review, _) => "low",
        _ => "",
    };
    crate::calls::ScamJudgement {
        kind: kind.to_string(),
        typology: typology.unwrap_or_default().to_string(),
        confidence: confidence.to_string(),
        source: why.as_str().to_string(),
        released: false,
        not_cleared: false,
    }
}

/// Start a second look ([`crate::stall_review::review_with_context`]) at the call so
/// far (`transcript`, merged into lines); its answer comes back on `tx` with the
/// score it was asked at. `stalled_for`: the words that got the caller stalled
/// (empty: not stalled so far), in the request also when a long call's start is not.
#[allow(clippy::too_many_arguments)]
fn spawn_stall_review(
    tx: &mpsc::UnboundedSender<(u32, crate::stall_review::Review)>,
    keys: Vec<String>,
    transcript: &Option<Arc<std::sync::Mutex<String>>>,
    stalled_for: &str,
    hits: &[String],
    ctx: crate::stall_review::CallerContext,
    score: u32,
    purpose: crate::stall_review::Purpose,
) {
    let dialogue = transcript
        .as_ref()
        .and_then(|b| b.lock().ok().map(|g| merge_dialogue_fragments(&g)))
        .unwrap_or_default();
    let stalled_for = stalled_for.to_string();
    let hits: Vec<String> = hits.to_vec();
    let tx = tx.clone();
    crate::call_snap::spawn_in_scope(async move {
        #[cfg(test)]
        if let Some(review) = replay_tests::take_review(purpose) {
            let _ = tx.send((score, review));
            return;
        }
        let review = crate::stall_review::review_with_context(&keys, &dialogue, &stalled_for, &hits, &ctx, purpose).await;
        let _ = tx.send((score, review));
    });
}

/// A recording or voice menu: we hang up once the line has been quiet this long…
const IVR_QUIET_END: Duration = Duration::from_secs(4);
/// …or this long after it was recognised.
const IVR_MAX: Duration = Duration::from_secs(20);

/// `since`: how long ago the call was found to be a recording; `line_quiet_for`:
/// how long the line has been quiet, `None` while it talks.
fn ivr_hangs_up(since: Duration, line_quiet_for: Option<Duration>) -> bool {
    since >= IVR_MAX || line_quiet_for.is_some_and(|q| q >= IVR_QUIET_END)
}

fn persona_ivr_client_content() -> String {
    persona_ivr_in(crate::locale::current())
}

fn persona_ivr_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_ivr)
}

/// The first turn on a fresh (rotated) Live socket sometimes finishes with an
/// output transcript but not one audio chunk — the caller hears nothing
/// (seen with a farewell and with a 「喂？還在嗎？」 nudge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PostRotateTurn {
    /// Audio arrived: the new socket speaks, stop watching.
    Spoke,
    /// Transcript only: ask once for the same line again, aloud.
    Rekick,
    /// Deliberately silent, caller already talking, or re-kicked once: stop watching.
    GiveUp,
}

fn post_rotate_turn(
    audio_since_rotate: bool,
    turn_text: &str,
    rekicked: bool,
    activity_open: bool,
) -> PostRotateTurn {
    if audio_since_rotate {
        PostRotateTurn::Spoke
    } else if !rekicked && !activity_open && !strip_stt_markers(turn_text).is_empty() {
        PostRotateTurn::Rekick
    } else {
        PostRotateTurn::GiveUp
    }
}

fn persona_repeat_line_client_content() -> String {
    persona_repeat_in(crate::locale::current())
}

fn persona_repeat_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_repeat)
}

fn persona_stall_idle_nudge_client_content() -> String {
    persona_stall_idle_in(crate::locale::current())
}

fn persona_stall_idle_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_stall_idle)
}

fn persona_idle_nudge_client_content() -> String {
    persona_idle_in(crate::locale::current())
}

fn persona_idle_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_idle)
}

fn persona_stay_short_client_content() -> String {
    persona_stay_short_in(crate::locale::current())
}

fn persona_stay_short_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_stay_short)
}

/// An AI turn that spoke for longer than this (ms) counts as a long one.
const STAY_SHORT_TURN_MS: u64 = 15_000;
/// Long turns in a row that bring the one reminder to keep it short.
const STAY_SHORT_TURNS: u32 = 2;

/// Second layer of the off-topic rule (`prompts::Pack::off_topic_guard`): the
/// AI talking long two turns in a row gets one reminder per call. It goes by
/// how long the AI spoke, not by what it said, so it works in every language.
#[derive(Default)]
struct StayShort {
    long_turns: u32,
    sent: bool,
}

impl StayShort {
    /// An AI turn ended after `ms` of speech; `applies` is false for a call
    /// the rule is not for (an errand, a call-back, stalling). True when the
    /// reminder is due now.
    fn turn_over(&mut self, ms: u64, applies: bool) -> bool {
        if !applies || self.sent {
            return false;
        }
        if ms > STAY_SHORT_TURN_MS {
            self.long_turns += 1;
        } else {
            self.long_turns = 0;
        }
        if self.long_turns >= STAY_SHORT_TURNS {
            self.sent = true;
            return true;
        }
        false
    }
}

fn persona_cold_nudge_client_content() -> String {
    persona_cold_in(crate::locale::current())
}

fn persona_cold_in(lang: crate::locale::Lang) -> String {
    crate::prompts::client_turn(&crate::prompts::pack(lang).kick_cold)
}

fn in_spoken_language(
    payload: String,
    spoken: Option<crate::lang_lock::Spoken>,
    dialect: Option<crate::prompts::Dialect>,
    pack_lang: crate::locale::Lang,
    cantonese: bool,
    region: Option<crate::country_profile::Region>,
) -> String {
    match spoken {
        None => payload,
        Some(crate::lang_lock::Spoken::Lang(call)) => in_call_language(payload, Some(call), dialect, pack_lang, cantonese, region),
        Some(crate::lang_lock::Spoken::Other) => append_language_note(
            payload,
            &crate::prompts::other_call_language_note(pack_lang),
        ),
    }
}

fn append_language_note(payload: String, note: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(&payload) else {
        return payload;
    };
    let text = v
        .pointer_mut("/clientContent/turns")
        .and_then(Value::as_array_mut)
        .and_then(|t| t.last_mut())
        .and_then(|t| t.get_mut("parts"))
        .and_then(Value::as_array_mut)
        .and_then(|p| p.last_mut())
        .and_then(|p| p.get_mut("text"));
    match text {
        Some(Value::String(text)) => {
            if text.contains(note.trim()) {
                return payload;
            }
            text.push_str(note);
            v.to_string()
        }
        _ => payload,
    }
}

/// A mid-call instruction turn or note (`clientContent`) with the call's
/// language named after its last text ([`crate::prompts::call_language_note`],
/// in the instructions' language): the model holds the call's language
/// ([`crate::lang_lock`]) instead of taking the instruction's or a stray word's.
/// None (a language without a setting) or anything else: unchanged. With the
/// call's spoken variety ([`CallLangPlan::dialect`]) the note leaves the way into it open.
fn in_call_language(
    payload: String,
    call: Option<crate::locale::Lang>,
    dialect: Option<crate::prompts::Dialect>,
    pack_lang: crate::locale::Lang,
    cantonese: bool,
    region: Option<crate::country_profile::Region>,
) -> String {
    let Some(call) = call else {
        return payload;
    };
    append_language_note(
        payload,
        &crate::prompts::call_language_note_in(pack_lang, call, dialect, cantonese, region),
    )
}

/// Drop STT placeholders such as `<no speech detected>` (the AI's silent turn
/// during the carrier prompt) and the marks the speech-to-text of the AI's own
/// voice writes for a pause (`{pause}`): never said, so never shown.
pub(crate) fn strip_stt_markers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0u32;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    strip_text_separators(&strip_brace_marks(&out)).trim().to_string()
}

/// Stage directions the model writes in parentheses instead of speech
/// (`（安靜等待）`, `(quietly waits)`, `(espera en silencio)`), taken out of the
/// output transcript. A parenthesis that is speech stays: a number, a reading,
/// a clarification, or anything that is not a stage cue.
pub(crate) fn strip_stage_directions(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let close = match chars[i] {
            '(' => Some(')'),
            '（' => Some('）'),
            _ => None,
        };
        if let Some(close) = close {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner: String = chars[i + 1..i + 1 + end].iter().collect();
                if !inner.contains(chars[i]) && is_stage_direction(&inner) {
                    i += end + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    // Keep a leading or trailing space: the speech-to-text uses it as the break
    // between words. Only a fragment that is nothing but a stage direction goes.
    if out.trim().chars().all(|c| c.is_whitespace() || is_stage_punct(c)) {
        String::new()
    } else {
        out
    }
}

/// Notes the model writes into its own transcript and never says: a starred
/// label with the instruction it quotes (`*about scams*: "…"`), and an English
/// translation in parentheses inside a line written in another script.
pub(crate) fn strip_model_asides(s: &str) -> String {
    let mut out = s.to_string();
    let mut from = 0;
    while let Some(at) = out[from..].find('*').map(|i| from + i) {
        match starred_note_len(&out[at..]) {
            Some(n) => out.replace_range(at..at + n, ""),
            None => from = at + 1,
        }
    }
    let mut from = 0;
    while let Some(at) = out[from..].find(['(', '（']).map(|i| from + i) {
        let open = out[at..].chars().next().map_or(1, char::len_utf8);
        let Some(end) = out[at + open..].find([')', '）']).map(|i| at + open + i) else { break };
        let close = out[end..].chars().next().map_or(1, char::len_utf8);
        let inner = &out[at + open..end];
        let outside = out[..at].chars().chain(out[end + close..].chars()).filter(|c| c.is_alphabetic());
        let (latin, other) = outside.fold((0, 0), |(l, o), c| if c.is_ascii() { (l + 1, o) } else if c > '\u{24f}' { (l, o + 1) } else { (l, o) });
        let words = inner.split_whitespace().filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).count();
        if inner.is_ascii() && words >= 5 && other > latin {
            out.replace_range(at..end + close, "");
        } else {
            from = at + open;
        }
    }
    if let Some(at) = dumped_tail(&out) {
        out.truncate(at);
        out.truncate(out.trim_end().len());
    }
    if out != s {
        while out.contains("  ") {
            out = out.replace("  ", " ");
        }
    }
    out
}

/// Where a dumped document starts in a line: a code fence, or an English tail
/// after words in another script that carries Markdown (a numbered heading,
/// bold, a code span). Plain English, addresses and links are speech.
fn dumped_tail(s: &str) -> Option<usize> {
    if let Some(at) = s.find("```") {
        return Some(at);
    }
    let foreign = |c: char| c > '\u{24f}' && !('\u{2000}'..='\u{206f}').contains(&c);
    let (i, c) = s.char_indices().rev().find(|&(_, c)| foreign(c))?;
    let start = i + c.len_utf8();
    let tail = &s[start..];
    let heading = tail.trim_start().split_once(". ").is_some_and(|(n, rest)| {
        !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()) && rest.starts_with(|c: char| c.is_ascii_uppercase()) && rest.contains(':')
    });
    let markup = heading || tail.contains('`') || tail.contains("**") || tail.contains("## ");
    (markup && tail.split_whitespace().count() >= 12).then_some(start)
}

/// The bytes of a `*label*: "quoted"` note at the start of `s`, if it is one.
fn starred_note_len(s: &str) -> Option<usize> {
    let label_end = s.get(1..)?.find('*')? + 1;
    if s[1..label_end].chars().count() > 60 {
        return None;
    }
    let rest = s[label_end + 1..].trim_start().strip_prefix([':', '：'])?.trim_start();
    let quoted = rest.strip_prefix(['"', '“'])?;
    let end = quoted.find(['"', '”'])?;
    let tail = &quoted[end..];
    let after = &tail[tail.chars().next()?.len_utf8()..];
    Some(s.len() - after.len())
}

/// Words a parenthesis must contain to be a stage direction, not speech.
const STAGE_CUES: &[&str] = &[
    "等待", "安靜", "安静", "沉默", "停頓", "停顿", "不說話", "不说话", "舞台", "quietly", "silence", "silent", "pauses", "pause",
    "sighs", "sigh", "waits", "waiting", "nods", "stage direction", "待つ", "待機", "沈黙", "기다", "침묵", "en silencio", "suspira",
    "se tait", "soupire", "stille", "seufzt", "wartet", "em silêncio", "em silencio", "بصمت", "ينتظر", "молчит", "пауза", "тишина",
    "ждёт", "ждет", "เงียบ", "चुप",
];

/// A parenthesis that contains a cue word but is still speech: a request, a
/// duration, or an object ("請保持安靜", "等待時間約十分鐘", "pause for the bill").
const NOT_A_STAGE_DIRECTION: &[&str] = &[
    "請", "请", "please", "por favor", "bitte", "s'il vous plaît", "時間", "时间", "分鐘", "分钟", "小時", "小时", "秒", "鐘", "钟",
    "minute", "minutes", "hour", "hours", "second", "seconds", "bill", "帳單", "账单", "帳", "账", "invoice", "factura", "rechnung",
    "fatura", "費", "费", "fee", "dollar", "元",
];

fn is_stage_direction(inner: &str) -> bool {
    let t = inner.trim().trim_matches(|c: char| c.is_whitespace() || is_stage_punct(c));
    if t.is_empty() || t.chars().count() > 48 || t.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let lower = t.to_lowercase();
    // A cue word inside a real remark is not a stage direction. Only a
    // parenthesis that is itself the direction ("安靜等待對方說明來意") goes.
    if NOT_A_STAGE_DIRECTION.iter().any(|w| lower.contains(w)) {
        return false;
    }
    STAGE_CUES.iter().any(|cue| lower.contains(cue))
}

fn is_stage_punct(c: char) -> bool {
    matches!(c, '…' | '.' | '。' | '、' | '，' | ',' | '!' | '！' | '?' | '？' | '-' | '—' | '~' | '～' | '·')
}

/// Output-transcript text with stage directions removed. None when nothing spoken is left.
fn output_transcript_text(raw: &str) -> Option<String> {
    let cleaned = strip_stage_directions(raw);
    if cleaned.is_empty() {
        return None;
    }
    spaced_snippet(&cleaned).filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod stage_direction_tests {
    use super::strip_stage_directions;

    /// Stage directions in fullwidth or halfwidth parentheses are not speech.
    /// A parenthesis that is a number, a reading or a clarification stays.
    /// At least half of the examples are not Chinese.
    #[test]
    fn stage_directions_in_parentheses_are_not_speech() {
        let gone = [
            "……（安靜等待…）",
            "（安静等待对方）",
            "(quietly waits)",
            "(pauses)",
            "喂，你好（沉默）",
            "Hello (silence)",
            "もしもし（少し待つ）",
            "여보세요 (잠시 침묵)",
            "hola (espera en silencio)",
            "allô (se tait)",
            "hallo (wartet still)",
            "alô (em silêncio)",
            "(ينتظر بصمت)",
            "(молчит)",
            "สวัสดี (รอเงียบ)",
            "नमस्ते (चुप है)",
        ];
        for s in gone {
            let out = strip_stage_directions(s);
            assert!(!out.contains('（') && !out.contains('('), "{s} → {out}");
            assert!(!out.contains("等待") && !out.contains("silence") && !out.contains("沈黙"), "{s} → {out}");
        }
        assert_eq!(strip_stage_directions("……（安靜等待…）"), "");
        assert_eq!(strip_stage_directions("喂，你好（安靜等待）"), "喂，你好");
        // A duration, a request or an object in parentheses is speech, not a direction.
        let kept_speech = ["（等待時間約十分鐘）", "（請保持安靜）", "(pause for the bill)"];
        for s in kept_speech {
            assert_eq!(strip_stage_directions(s), s, "{s}");
        }
        assert_eq!(strip_stage_directions("……（安靜等待對方說明來意）"), "");
        // Speech in parentheses stays, including digits, readings and clarifications.
        let kept = [
            "請打 (02) 1234-5678",
            "明天下午三點（約 15:00）",
            "明日（あした）行きます",
            "the fee (about ten dollars)",
            "Call me (555) 0100",
            "el hospital (el general)",
            "l'hôpital (les urgences)",
            "o hospital (a emergência)",
            "المستشفى (الطوارئ) يتصل",
            "больница (приёмное)",
            "โรงพยาบาล (ฉุกเฉิน)",
            "अस्पताल (आपातकाल)",
            "「喂」（聽不清楚）",
        ];
        for s in kept {
            assert_eq!(strip_stage_directions(s), s, "{s}");
        }
    }

    /// A due switch waits for the AI to finish its sentence, within the grace.
    #[test]
    fn a_due_switch_does_not_cut_the_ais_sentence() {
        use super::{switch_forced, SWITCH_MID_REPLY_GRACE};
        let due = tokio::time::Instant::now();
        let sec = std::time::Duration::from_secs(1);
        assert!(!switch_forced(due, due - sec, false));
        assert!(switch_forced(due, due, false));
        assert!(!switch_forced(due, due + sec, true));
        assert!(switch_forced(due, due + SWITCH_MID_REPLY_GRACE, true));
    }

    /// The model's own notes in its transcript are not words of the call.
    #[test]
    fn the_models_notes_are_left_out_of_the_record() {
        use super::merge_dialogue_fragments;
        let de = "接聽：Ich werde Sam *about customs/fees/scams*: \"a TAN or customs fees are\n接聽： scams.\" mit dem Paket informieren.";
        assert_eq!(merge_dialogue_fragments(de), "接聽：Ich werde Sam mit dem Paket informieren.");
        let np = "接聽：बुकिङ भोलि बुधबार? (Moving your Friday booking to tomorrow at 10:30, right?) हो?";
        assert_eq!(merge_dialogue_fragments(np), "接聽：बुकिङ भोलि बुधबार? हो?");
        let dump = "接聽：मोबाइलमा एप नै खुल्1. Understand the User's Intent: The user wants to set up a Git remote named `upstream` and associate it with a URL.";
        assert_eq!(merge_dialogue_fragments(dump), "接聽：मोबाइलमा एप नै खुल्");
        for kept in [
            "接聽：好的，網址是 https://example.com/help，email 是 help@example.com，you can write to us there any time you like.",
            "接聽：हजुर, I will tell Sam that you called about the parcel and that it needs a signature at the door tomorrow.",
            "接聽：Sure. 1. Call the bank: use the number on the card. 2. Ask for the desk that handles parcels and payments.",
            "接聽：I can pass that on (the parcel for the second floor, you said).",
            "接聽：我們的地址在二樓（the second floor）",
            "接聽：press *1* and then the hash key",
            "對方：सुनिए (this is what I really said to you)",
        ] {
            assert_eq!(merge_dialogue_fragments(kept), kept);
        }
    }

    /// A stage direction split across snippets is not speech once the line is
    /// joined. A parenthesis that is a duration, a request or an object stays.
    #[test]
    fn a_stage_direction_split_across_snippets_is_not_speech() {
        use super::merge_dialogue_fragments;
        assert_eq!(merge_dialogue_fragments("接聽：（安靜\n接聽：等待\n接聽：…）"), "");
        assert_eq!(merge_dialogue_fragments("接聽： (quietly\n接聽： waits)"), "");
        assert_eq!(merge_dialogue_fragments("接聽：喂，你好\n接聽：（安靜\n接聽：等待）"), "接聽：喂，你好");
        assert!(merge_dialogue_fragments("接聽：請等（等待時間約十分鐘）").contains("等待時間約十分鐘"));
        assert_eq!(merge_dialogue_fragments("接聽：（請保持安靜）"), "接聽：（請保持安靜）");
        assert_eq!(merge_dialogue_fragments("接聽：(pause for the bill)"), "接聽：(pause for the bill)");
    }
}

/// `s` without the separators and emphasis marks the model writes as text
/// ("---", "***", "**word**", "=="), never said: a run of two or more of the same
/// one of - * _ = # ~. A single hyphen or dash stays.
fn strip_text_separators(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut changed = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut j = i + 1;
        if matches!(c, '-' | '*' | '_' | '=' | '#' | '~') {
            while j < chars.len() && chars[j] == c {
                j += 1;
            }
            if j - i >= 2 {
                changed = true;
                i = j;
                continue;
            }
        }
        out.push(c);
        i = j;
    }
    if !changed {
        return out;
    }
    // One space where a separator sat between two words.
    let mut tidy = String::with_capacity(out.len());
    for c in out.chars() {
        if c == ' ' && (tidy.is_empty() || tidy.ends_with(char::is_whitespace)) {
            continue;
        }
        tidy.push(c);
    }
    tidy.trim_end().to_string()
}

/// `s` without marks like `{pause}` (a word or two of ASCII letters in
/// braces); other braces stay.
fn strip_brace_marks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j)
                if (1..=24).contains(&j)
                    && after[..j].chars().any(|c| c.is_ascii_alphabetic())
                    && after[..j].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ')) =>
            {
                rest = &after[j + 1..];
                // One space where the mark sat between two words.
                if out.ends_with(char::is_whitespace) || out.is_empty() {
                    rest = rest.trim_start();
                }
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Append an STT fragment: Chinese joins directly, Latin words keep a space.
/// The STT puts the break between two words either at the start of the next
/// fragment (" bye") or at the end of this one ("Okay "): both make a space. A
/// fragment's trailing space is kept at the end of `acc` (a later fragment
/// adds no second one); whoever reads the line trims it. A new sentence after
/// one that ended ("today?" + "I've", the next turn of the same side) gets a
/// space too, as [tx_gap] does; Chinese and Japanese join directly.
pub(crate) fn join_fragment(acc: &mut String, next: &str) {
    // A fragment the STT began with a space starts a new word (Korean, accented
    // Latin); Chinese and Japanese join directly; two ASCII words always get one.
    let spaced = next.starts_with(char::is_whitespace);
    let trailing = next.ends_with(char::is_whitespace);
    let next = next.trim();
    let Some(b) = next.chars().next() else {
        return;
    };
    if let Some(a) = acc.chars().last() {
        let word = |c: char| !c.is_whitespace() && !is_cjk(c);
        let after_mark = !is_cjk(b)
            && match a {
                ',' | ';' | ':' => b.is_alphabetic(),
                '.' | '!' | '?' | '…' => (b.is_alphabetic() && !b.is_lowercase()) || matches!(b, '¿' | '¡'),
                _ => false,
            };
        if (spaced && word(a) && word(b)) || (a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric()) || after_mark {
            acc.push(' ');
        }
    }
    acc.push_str(next);
    if trailing && next.chars().next_back().is_some_and(|c| !is_cjk(c)) {
        acc.push(' ');
    }
}

/// The labelled transcript (one STT fragment per line) as one line per speaker
/// run, placeholders removed — what the web record and the summary model get.
pub(crate) fn merge_dialogue_fragments(transcript: &str) -> String {
    dialogue_runs(transcript).into_iter().map(|r| r.line).collect::<Vec<_>>().join("\n")
}

/// One line of [`merge_dialogue_fragments`] and the transcript lines it was
/// made of (by index), for [`crate::said_at`].
pub(crate) struct DialogueRun {
    pub caller: bool,
    pub line: String,
    pub from: Vec<usize>,
}

/// The lines of [`merge_dialogue_fragments`], each with the lines it joins.
pub(crate) fn dialogue_runs(transcript: &str) -> Vec<DialogueRun> {
    let mut runs: Vec<(&str, String, Vec<usize>)> = Vec::new();
    for (i, line) in transcript.lines().enumerate() {
        // A fragment's trailing space is a word break (join_fragment).
        let line = line.trim_start();
        let Some((label, text)) = line.split_once('：') else {
            continue;
        };
        if label != "對方" && label != "接聽" {
            continue;
        }
        match runs.last_mut() {
            // Where the AI was cut off its words end; what it says next is a new line.
            Some((l, acc, from)) if *l == label && !crate::heard::ends_cut(acc) => {
                // Keep the carrier's recorded warning on its own line when the
                // real caller speaks right after it with no AI line in between.
                if label == "對方" && looks_like_carrier_intl_prompt(acc) {
                    let mut next = acc.clone();
                    join_fragment(&mut next, text);
                    if !looks_like_carrier_intl_prompt(&next) {
                        runs.push((label, text.trim_start().to_string(), vec![i]));
                        continue;
                    }
                }
                join_fragment(acc, text);
                from.push(i);
            }
            _ => runs.push((label, text.trim_start().to_string(), vec![i])),
        }
    }
    // Put into the owner's reading form once the line is whole: a Japanese
    // 「失礼」 fragment is only known to be Japanese once its 「します」 has joined it.
    let mut last_ai = String::new();
    let mut out = Vec::with_capacity(runs.len());
    for (l, t, from) in runs {
        // The model's own narration after its last line is not something it said.
        let t = strip_stt_markers(&t);
        // Stage directions split across snippets ("（安靜" "等待" "…）") are whole
        // only once the line is joined. A parenthesis that is speech stays.
        let staged = if l == "接聽" { strip_model_asides(&strip_stage_directions(&t)) } else { t.clone() };
        let t = if l == "接聽" { without_narration(&staged) } else { staged.as_str() };
        let t = crate::locale::for_owner(t);
        if t.is_empty() {
            continue;
        }
        if l == "接聽" {
            last_ai = t.clone();
        } else if crate::stt_echo::is_echo_of(&t, &last_ai) {
            // The caller's STT gave the AI's last line back: not their words.
            crate::stt_echo::note_left_out(&t);
            continue;
        }
        out.push(DialogueRun { caller: l == "對方", line: format!("{l}：{t}"), from });
    }
    out
}

/// The merged dialogue with the speaker labels of the agent's language
/// ("Caller: …", "AI: …") for the web record. Everything else reads the
/// labels used inside the agent (對方／接聽).
pub(crate) fn localize_dialogue(dialogue: &str, lang: crate::locale::Lang) -> String {
    let p = crate::locale::words(lang);
    dialogue
        .lines()
        .map(|l| {
            if let Some(t) = l.strip_prefix("對方：") {
                format!("{}{}{t}", p.d_caller, p.sep)
            } else if let Some(t) = l.strip_prefix("接聽：") {
                format!("{}{}{t}", p.d_ai, p.sep)
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The call so far as alternating Live turns (`對方：` → user, `接聽：` → model),
/// newest `max_chars` only, led by a note that the call is already in progress.
fn transcript_history_turns(transcript: &str, max_chars: usize) -> Vec<(&'static str, String)> {
    history_turns_with_note(transcript, max_chars, false, None, None, crate::locale::current(), false, None)
}

/// [`transcript_history_turns`]; `stall`: the call was just judged sales / scam —
/// the note also says the replies so far ("I'll think about it", "I'll check later") are over.
/// The note is in the call's prompt language (`pack_lang`) and tells the model
/// to go on in the language the caller speaks now (`prompts::Pack::history_note`),
/// named when the call's language is known (`call`, [`crate::lang_lock`]).
#[allow(clippy::too_many_arguments)]
fn history_turns_with_note(
    transcript: &str,
    max_chars: usize,
    stall: bool,
    call: Option<crate::locale::Lang>,
    dialect: Option<crate::prompts::Dialect>,
    pack_lang: crate::locale::Lang,
    cantonese: bool,
    region: Option<crate::country_profile::Region>,
) -> Vec<(&'static str, String)> {
    let p = crate::prompts::pack(pack_lang);
    let note = if stall { &p.history_note_stall } else { &p.history_note };
    let note = match call {
        Some(l) => format!("{note}{}", crate::prompts::call_language_note_in(pack_lang, l, dialect, cantonese, region).trim_start()),
        // The stalling note says nothing of the language by itself: a call held in
        // a language without a setting is named the way every mid-call note does.
        None if stall => format!("{note}{}", crate::prompts::other_call_language_note(pack_lang).trim_start()),
        None => note.clone(),
    };
    history_turns_noted(transcript, max_chars, note)
}

/// [`history_turns_with_note`] with the note `note` in front: an errand's own
/// ([`crate::errands::history_note`]), which never calls the other side the caller.
fn history_turns_noted(transcript: &str, max_chars: usize, note: String) -> Vec<(&'static str, String)> {
    let transcript = merge_dialogue_fragments(transcript);
    let mut turns: Vec<(&'static str, String)> = Vec::new();
    for line in transcript.lines() {
        let (role, text) = if let Some(t) = line.strip_prefix("對方：") {
            ("user", t)
        } else if let Some(t) = line.strip_prefix("接聽：") {
            ("model", t)
        } else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        // The carrier's recorded warning is not something the caller said.
        if role == "user" && looks_like_carrier_intl_prompt(text) {
            continue;
        }
        match turns.last_mut() {
            Some((r, acc)) if *r == role => acc.push_str(text),
            _ => turns.push((role, text.to_string())),
        }
    }
    // Keep the newest turns within the budget (a cut first turn keeps its tail).
    let mut kept: Vec<(&'static str, String)> = Vec::new();
    let mut used = 0usize;
    let mut older = turns.len();
    let mut cut_head: Option<(&'static str, String)> = None;
    for &(role, ref text) in turns.iter().rev() {
        let n = text.chars().count();
        if used + n > max_chars {
            let room = max_chars.saturating_sub(used);
            if room >= 20 {
                let tail: String = text.chars().skip(n - room).collect();
                kept.push((role, tail));
                cut_head = Some((role, text.chars().take(n - room).collect()));
                older -= 1;
            }
            break;
        }
        used += n;
        kept.push((role, text.clone()));
        older -= 1;
    }
    kept.reverse();
    // What fell out of the budget keeps its sentences with numbers (an ID, an
    // amount, a time said early in a long call), sentence by sentence, oldest
    // first, ahead of the rest, as long as they fit in their own budget; none
    // with a code, a password, a card or account number, an ID or a birthday
    // in it ([`numbered_sentences`]).
    use unicode_segmentation::UnicodeSegmentation as _;
    let mut earlier: Vec<(&'static str, String)> = Vec::new();
    let mut room = HISTORY_NUMBERS_MAX_CHARS;
    'turns: for (role, text) in turns[..older].iter().map(|(r, t)| (*r, t.clone())).chain(cut_head) {
        for s in numbered_sentences(&text) {
            let n = s.graphemes(true).count();
            if n > room {
                break 'turns;
            }
            room -= n;
            earlier.push((role, s));
        }
    }
    if !earlier.is_empty() {
        let mut joined: Vec<(&'static str, String)> = Vec::new();
        for (role, text) in earlier.into_iter().chain(kept) {
            match joined.last_mut() {
                Some((r, acc)) if *r == role => {
                    acc.push(' ');
                    acc.push_str(&text);
                }
                _ => joined.push((role, text)),
            }
        }
        kept = joined;
    }
    // Kept apart from the caller's first line by a space (Latin notes run into it otherwise).
    let note = if note.ends_with('】') || note.ends_with('）') { note } else { format!("{note} ") };
    match kept.first_mut() {
        Some(("user", first)) => first.insert_str(0, &note),
        _ => kept.insert(0, ("user", note)),
    }
    kept
}

/// Most characters (grapheme clusters) of earlier sentences with numbers a
/// fresh session's history keeps ([`history_turns_with_note`]).
const HISTORY_NUMBERS_MAX_CHARS: usize = 600;

/// Most characters (grapheme clusters) kept of one such sentence: around its
/// first number.
const HISTORY_NUMBER_SENTENCE_MAX_CHARS: usize = 160;

/// Digits in a row (spaces, dashes, points or slashes between them allowed)
/// from which a sentence is taken to hold a card, account, ID or phone number
/// or a full date, and is not kept ([`numbered_sentences`]).
const HISTORY_NUMBER_LONG_DIGITS: usize = 8;

/// Words that make a sentence with a number one not to keep: a code, a
/// password, a card, an account, an ID document, a birthday. Matched as whole
/// words, or (four letters and more) with up to three letters more
/// (`accounts`, `карты`).
const HISTORY_SECRET_WORDS: &[&str] = &[
    "otp", "pin", "cvv", "cvc", "ssn", "iban", "code", "codes", "passcode", "password", "card", "account", "birthday",
    "birthdate", "passport", "verification", "código", "codigo", "contraseña", "tarjeta", "cuenta", "nacimiento",
    "pasaporte", "carte", "compte", "naissance", "passeport", "passwort", "karte", "konto", "kontonummer", "kartennummer",
    "geburtstag", "geburtsdatum", "reisepass", "senha", "cartão", "cartao", "nascimento", "passaporte", "codice", "nascita", "код", "пароль", "карт",
    "счёт", "счет", "паспорт", "рожден",
];

/// The same, matched anywhere in the sentence (scripts without spaces, and
/// phrases): Chinese, Japanese, Korean, Arabic, Hindi, Thai and the like.
const HISTORY_SECRET_PARTS: &[&str] = &[
    "驗證碼", "验证码", "認證碼", "密碼", "密码", "卡號", "卡号", "信用卡", "帳號", "账号", "帳戶", "账户", "戶口", "身分證",
    "身份證", "身份证", "護照", "护照", "生日", "出生", "認証", "暗証", "パスワード", "口座", "カード番号", "生年月日", "マイナンバー",
    "인증", "비밀번호", "카드", "계좌", "주민등록", "생년월일", "여권", "رمز", "كلمة السر", "كلمة المرور", "بطاقة", "حساب",
    "ميلاد", "جواز", "पासवर्ड", "ओटीपी", "कार्ड", "खाता", "जन्म", "आधार", "รหัสผ่าน", "รหัสยืนยัน", "otp", "บัตร", "บัญชี",
    "วันเกิด", "หนังสือเดินทาง", "date of birth", "social security", "mot de passe", "número da conta", "conta bancária",
    "conto corrente", "carta di credito",
];

/// A sentence not to carry into a fresh session: it names a code, a password,
/// a card, an account, an ID or a birthday ([`HISTORY_SECRET_WORDS`],
/// [`HISTORY_SECRET_PARTS`]), or has a long run of digits
/// ([`HISTORY_NUMBER_LONG_DIGITS`]).
fn secret_number_sentence(s: &str) -> bool {
    let lower = s.to_lowercase();
    if HISTORY_SECRET_PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    let secret_word = |w: &str| {
        HISTORY_SECRET_WORDS
            .iter()
            .any(|k| {
                let n = k.chars().count();
                w == *k || (n >= 4 && w.starts_with(k) && w.chars().count() <= n + 3)
            })
    };
    if lower.split(|c: char| !c.is_alphanumeric()).any(secret_word) {
        return true;
    }
    let (mut run, mut longest) = (0usize, 0usize);
    let mut gap = false;
    for c in s.chars() {
        if c.is_numeric() {
            run += 1;
            longest = longest.max(run);
            gap = false;
        } else if !gap && run > 0 && matches!(c, ' ' | '-' | '.' | '/' | '\u{2010}'..='\u{2015}') {
            gap = true;
        } else {
            run = 0;
            gap = false;
        }
    }
    longest >= HISTORY_NUMBER_LONG_DIGITS
}

/// The sentences of `text` with a number in them (digits of any script: 4821,
/// ٤٨٢١, ४८२१, ４８２１), each led by "… " (what is between them is left out),
/// leaving out those [`secret_number_sentence`] finds. Cut by grapheme
/// clusters, so a combining mark (Thai, Devanagari) or an emoji stays whole. A
/// point between digits (4.5, 19.30) does not end a sentence; text without
/// sentence marks (Thai) is one sentence, kept around its first number.
fn numbered_sentences(text: &str) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation as _;
    let parts: Vec<&str> = text.graphemes(true).collect();
    let numeric = |g: &str| g.chars().any(char::is_numeric);
    let mut out: Vec<String> = Vec::new();
    let mut start = 0usize;
    for i in 0..=parts.len() {
        let end = i == parts.len()
            || match parts[i] {
                "." => !(i > 0 && numeric(parts[i - 1]) && parts.get(i + 1).is_some_and(|g| numeric(g))),
                "!" | "?" | "。" | "！" | "？" | "؟" | "।" | "॥" | "\n" | "\r\n" => true,
                _ => false,
            };
        if !end {
            continue;
        }
        let stop = (i + 1).min(parts.len());
        let sentence = &parts[start..stop];
        start = stop;
        let Some(first) = sentence.iter().position(|g| numeric(g)) else { continue };
        if secret_number_sentence(&sentence.concat()) {
            continue;
        }
        let from = first.saturating_sub(HISTORY_NUMBER_SENTENCE_MAX_CHARS / 3);
        let kept: String = sentence[from..].iter().take(HISTORY_NUMBER_SENTENCE_MAX_CHARS).copied().collect();
        let kept = kept.trim();
        if !kept.is_empty() {
            out.push(format!("… {kept}"));
        }
    }
    out
}

/// Adds what a `usageMetadata` says was cached; left None when it does not say.
fn add_cached_tokens(sum: &mut Option<u64>, usage: &Value) {
    if let Some(n) = usage.get("cachedContentTokenCount").and_then(Value::as_u64) {
        *sum = Some(sum.unwrap_or(0) + n);
    }
}

/// The end-of-session log's part for cached tokens: nothing when none were reported.
fn cached_tokens_text(sum: Option<u64>) -> String {
    sum.map_or_else(String::new, |n| format!(" tokens_cached={n}"))
}

/// Seconds in a protobuf JSON Duration (`12s` / `0.5s`); None if unparsable.
fn parse_duration_secs(v: &Value) -> Option<f64> {
    let s = v.as_str()?;
    s.trim().trim_end_matches('s').parse::<f64>().ok()
}

type LiveWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
type LiveSink = futures_util::stream::SplitSink<LiveWs, WsMessage>;
type LiveStream = futures_util::stream::SplitStream<LiveWs>;

/// Fresh Live session for an ongoing call: same setup, then the call's
/// transcript as initial history (`historyConfig.initialHistoryInClientContent`
/// — loaded without triggering a model reply).
async fn open_live_with_history(
    url: &str,
    setup: &Value,
    history: &[(&'static str, String)],
    serial: &str,
) -> Result<(LiveSink, LiveStream)> {
    let mut setup = setup.clone();
    if let Some(s) = setup.get_mut("setup").and_then(|s| s.as_object_mut()) {
        s.insert("historyConfig".into(), json!({ "initialHistoryInClientContent": true }));
    }
    let (ws, _) = match tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url)).await {
        Ok(Ok(x)) => x,
        // The address carries the key (`key=`, as encoded there).
        Ok(Err(e)) => bail!("gemini rotate connect: {}", without_key(&format!("{e:#}"), url.split_once("key=").map_or("", |(_, k)| k))),
        Err(_) => bail!("gemini rotate connect timeout"),
    };
    let (mut sink, mut stream) = ws.split();
    send_text_before_deadline(
        &mut sink,
        setup.to_string(),
        tokio::time::Instant::now() + SETUP_SEND_TIMEOUT,
        "gemini rotate setup send",
    )
    .await?;
    let deadline = tokio::time::Instant::now() + SETUP_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            bail!("gemini rotate setupComplete timeout");
        }
        match tokio::time::timeout(left, stream.next()).await {
            Ok(Some(Ok(msg))) => {
                if let WsMessage::Close(frame) = &msg {
                    bail!("gemini rotate ws closed before setup: {frame:?}");
                }
                if let Some(t) = text_from_ws(msg) {
                    if t.contains("setupComplete") || t.contains("setup_complete") {
                        break;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        if let Some(err) = v.get("error") {
                            bail!("gemini rotate setup error: {err}");
                        }
                    }
                }
            }
            Ok(Some(Err(e))) => bail!("gemini rotate ws error: {e}"),
            Ok(None) => bail!("gemini rotate ws closed"),
            Err(_) => bail!("gemini rotate setupComplete timeout"),
        }
    }
    let turns: Vec<Value> = history
        .iter()
        .map(|(role, text)| json!({ "role": role, "parts": [{ "text": text }] }))
        .collect();
    send_text_before_deadline(
        &mut sink,
        json!({ "clientContent": { "turns": turns, "turnComplete": true } }).to_string(),
        tokio::time::Instant::now() + SETUP_SEND_TIMEOUT,
        "gemini rotate history send",
    )
    .await?;
    info!(
        "Gemini Live rotated session ready serial={serial} history_turns={}",
        history.len()
    );
    Ok((sink, stream))
}

/// How a Live session ended (drives goodbye WAV / hangup in agent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEndReason {
    /// Caller hung up / agent cancel — do not play goodbye (line already going down).
    Cancelled,
    /// Caller or assistant said goodbye (再見／掰掰 etc.).
    Goodbye,
    /// Session hit max wall-clock duration.
    MaxDuration,
    /// Could not get useful dialogue (no speech / stuck).
    CantCommunicate,
    /// Remote WS closed without explicit cancel.
    WsClosed,
    /// The caller was a recording or voice menu (persona mode with sales / scam
    /// stalling on): we hung up on it.
    IvrHangup,
    /// Whitelist urgent call merged with the owner's phone: the AI leaves, the
    /// call stays up (no hangup).
    Handed,
}

impl SessionEndReason {
    /// Play clone goodbye WAV then send hangup (agent-initiated end).
    pub fn should_play_goodbye(self) -> bool {
        matches!(
            self,
            Self::Goodbye | Self::MaxDuration | Self::CantCommunicate | Self::WsClosed | Self::IvrHangup
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Goodbye => "goodbye",
            Self::MaxDuration => "max_duration",
            Self::CantCommunicate => "cant_communicate",
            Self::WsClosed => "ws_closed",
            Self::IvrHangup => "ivr_hangup",
            Self::Handed => "handed_to_owner",
        }
    }
}

/// Absolute cap on Gemini Live talk (seconds). After this → goodbye WAV + hangup.
pub const LIVE_MAX_SECS: u64 = 120;
/// After the model's audio has played, if caller never speaks this long → cant communicate.
/// Keep generous so short pauses / thinking do not force hangup.
pub const LIVE_NO_CALLER_VOICE_SECS: u64 = 25;
/// After last caller voice or model turn, idle this long with no new activity → wrap up.
pub const LIVE_IDLE_SECS: u64 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstDeliveryAction {
    Wait,
    RetryKick,
    Fail,
}

fn first_delivery_action(
    delivered_bytes: u64,
    window_elapsed: Duration,
    kick_retried: bool,
) -> FirstDeliveryAction {
    if delivered_bytes > 0 || window_elapsed < FIRST_DELIVERY_RETRY_AFTER {
        FirstDeliveryAction::Wait
    } else if kick_retried && window_elapsed >= FIRST_DELIVERY_TIMEOUT {
        FirstDeliveryAction::Fail
    } else if !kick_retried {
        FirstDeliveryAction::RetryKick
    } else {
        FirstDeliveryAction::Wait
    }
}

/// Measured from the last voice frame. The pause that confirmed pickup
/// already counts. Leave the model time to answer the audio on its own.
const ERRAND_PICKUP_KICK_AFTER: Duration = Duration::from_millis(700);

fn errand_short_reply(words: &str) -> bool {
    words.chars().any(char::is_alphabetic)
        && !words.chars().any(char::is_numeric)
        && words.chars().count() <= 30
        && (!crate::closing::says_more_than_greetings(words) || crate::closing::is_backchannel(words))
}

/// How long the line stays quiet after the AI's message on an errand's
/// voicemail before it closes (it used to ask "are you still there?" until
/// the recording ran out).
const ERRAND_VM_QUIET: Duration = Duration::from_secs(4);
/// An errand: they are leaving and the owner gave no answer in time. How long the
/// AI's last words to them may take to begin.
const ASK_REPLY_WAIT: Duration = Duration::from_secs(5);

/// An errand's cue is due: the other side picked up and spoke `since` ago, the
/// model has played nothing, they are not talking now, and no cue went yet.
fn errand_pickup_kick_due(since: Duration, delivered_bytes: u64, caller_talking: bool, kicked: bool) -> bool {
    !kicked && delivered_bytes == 0 && !caller_talking && since >= ERRAND_PICKUP_KICK_AFTER
}

/// Opening turn completed with spoken-text transcript but no audio at all —
/// the Live socket is producing text-only turns and will not recover.
fn is_transcript_only_turn(
    turn_done: bool,
    audio_chunks_out: u64,
    delivered_bytes: u64,
    out_tx_window: &str,
) -> bool {
    turn_done && audio_chunks_out == 0 && delivered_bytes == 0 && !out_tx_window.trim().is_empty()
}

/// After a function answer went up, a `turnComplete` this soon with no audio
/// since ends the turn that made the call, not the reply to it.
const TOOL_TURN_GRACE: Duration = Duration::from_millis(1_500);

/// A model turn that ends while a function call (appointments) is open — or right
/// after its answer went up, before any audio — has said nothing yet: the reply
/// is still owed. The text-only opening re-kick, the post-rotation check, the
/// closing / stalling checks and the "model owes a reply" flag must not read it
/// as a silent or finished turn.
fn tool_turn_quiet(calls_open: usize, since_answer: Option<Duration>, audio_since_answer: bool) -> bool {
    calls_open > 0 || since_answer.is_some_and(|d| d < TOOL_TURN_GRACE && !audio_since_answer)
}

/// The first-audio watchdog waits while the caller (or the carrier's prompt)
/// talks, and while a function call is open: the model speaks after its answer.
fn first_delivery_paused(activity_open: bool, caller_spoke_recently: bool, calls_open: usize) -> bool {
    activity_open || caller_spoke_recently || calls_open > 0
}

/// How long after the answer a model turn nobody asked for still counts as the
/// repeat (it came ~4 s later on the probe; the quiet-line nudge is 15 s away).
const REPEAT_GUARD_WINDOW: Duration = Duration::from_secs(12);

/// After our closing (an accepted end_call, or the goodbye armed) Gemini often
/// opens a turn of its own once the server reckons our last line has played,
/// and says that goodbye again ("Obrigado, vou avisar… Tenha um ótimo dia!"
/// twice on a real call, ~4 s after the end_call answer, SILENT or not). Once
/// our last words came after the caller's, that turn is not played and not
/// written down ([`RepeatGuard`]); the caller speaking again lets the next one
/// through. Not on an errand (our own call ends on our goodbye) nor while
/// stalling (the stalling kicks own every turn).
fn closing_repeat_guard(closing: bool, persona: bool, errand: bool, stalling: bool, ai_spoke_after_caller: bool) -> bool {
    closing && persona && !errand && !stalling && ai_spoke_after_caller
}

/// Had the model already begun its reply to the caller's last words when it
/// called a function? Audio of this turn is not enough: the opening 「喂？」 (or
/// any earlier line) was sent before the caller spoke, and a function call
/// often ends a turn of its own before the reply's audio starts. So the model
/// must also have sent audio since the caller's last end of turn.
fn spoke_since_caller(
    chunks_out: u64,
    chunks_at_turn_start: u64,
    downlink_bytes: u64,
    bytes_at_last_caller_eou: u64,
) -> bool {
    chunks_out > chunks_at_turn_start && downlink_bytes > bytes_at_last_caller_eou
}

/// Where the call stood when the model called propose_appointment after it
/// had already started speaking its reply.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CallTurn {
    /// Model turns completed so far (the calling turn is the next one).
    turns_done: u64,
    /// Caller turns ended so far.
    caller_eous: u64,
}

/// propose_appointment called after the model had already said its line ("I'll
/// check and text you"): once that turn ends, Gemini often opens a turn of its
/// own and says the line again — SILENT or not. That turn — the first one after
/// the calling turn, asked for by nobody (no caller words since the call, no
/// kick of ours) — is not played and not written down, and its end is no turn
/// for the watchdogs. Calls made before the model spoke never arm it.
///
/// Only its audio starts a drop: the output transcript runs behind the audio,
/// and the calling turn's last words often come after its turnComplete — taken
/// for the repeat, they were cut from the record and the drop stayed on until
/// the next turnComplete, swallowing the AI's whole answer to the caller's next
/// sentence (~2.5 s of silence before it was asked for again). The caller
/// starting to talk ends a drop at once.
#[derive(Debug, Default)]
struct RepeatGuard {
    armed: Option<(CallTurn, tokio::time::Instant)>,
    /// A turn is being dropped (until its turnComplete, a cut-in or the caller talking).
    dropping: bool,
    /// The caller's words came in while a turn was being dropped: the drop ended
    /// there, and what was dropped may have been the answer to them, so it is
    /// asked for again unless the rest of the turn is heard.
    reply_owed: bool,
    /// The turn being dropped is known to be a repeat ([`SaidAgain`]): their
    /// voice or words do not make the rest of it an answer.
    to_the_end: bool,
}

impl RepeatGuard {
    /// The silent answer to a call made at `call` went up.
    fn arm(&mut self, call: CallTurn, turns_done: u64, turn_started: bool, now: tokio::time::Instant) {
        // A later turn is already playing: what comes next was asked for.
        if turns_done > call.turns_done && turn_started {
            return;
        }
        self.armed = Some((call, now));
    }

    /// A kick of ours, a rotation, a sales verdict, caller words: the next turn is owed.
    fn clear(&mut self) {
        self.armed = None;
    }

    /// Model output arrives (`has_audio`: audio, else only its transcript): drop it?
    /// A transcript without audio belongs to the turn that is ending and is kept.
    fn drops(
        &mut self,
        has_audio: bool,
        turns_done: u64,
        turn_started: bool,
        caller_eous: u64,
        caller_talking: bool,
        now: tokio::time::Instant,
    ) -> bool {
        if self.dropping {
            return true;
        }
        let Some((call, at)) = self.armed else {
            return false;
        };
        if caller_talking || caller_eous != call.caller_eous || now.duration_since(at) >= REPEAT_GUARD_WINDOW {
            self.armed = None;
            return false;
        }
        if !has_audio {
            return false;
        }
        // Still the turn that made the call, or a turn already under way.
        if turns_done <= call.turns_done || turn_started {
            return false;
        }
        self.armed = None;
        self.dropping = true;
        true
    }

    fn is_dropping(&self) -> bool {
        self.dropping
    }

    /// The caller's words arrived: the model's next turn answers them. A turn
    /// being dropped may have been that answer (a short 「嗯」 the local VAD
    /// missed and whose transcript came late): the drop ends, and the reply is
    /// owed again if nothing more of that turn is heard.
    fn caller_words(&mut self) {
        self.armed = None;
        if self.dropping {
            self.dropping = self.to_the_end;
            self.reply_owed = true;
        }
    }

    /// The caller started talking (a new turn of theirs): whatever the model
    /// says next is for them.
    fn caller_started(&mut self) {
        self.armed = None;
        self.dropping &= self.to_the_end;
    }

    /// The dropped turn may have answered the caller (see [`Self::caller_words`]).
    fn reply_owed(&self) -> bool {
        self.reply_owed
    }

    /// turnComplete: true when it ends the dropped turn. Clears what was owed.
    fn turn_complete(&mut self) -> bool {
        self.reply_owed = false;
        self.to_the_end = false;
        std::mem::take(&mut self.dropping)
    }

    /// The caller cut in: whatever comes next answers them.
    fn interrupted(&mut self) {
        self.armed = None;
        self.dropping = false;
        self.reply_owed = false;
        self.to_the_end = false;
    }

    /// The turn being dropped is no repeat after all: it is heard.
    fn let_through(&mut self) {
        self.armed = None;
        self.dropping = false;
        self.to_the_end = false;
    }

    /// The turn that has begun is dropped whole, whatever they say meanwhile.
    fn drop_to_the_end(&mut self) {
        self.armed = None;
        self.dropping = true;
        self.to_the_end = true;
    }
}

/// How much an errand's opening says besides who is calling
/// ([`letter_weight`]) before a number of the task in it counts.
const MATTER_LEAST: usize = 20;
/// The same for an opening whose day and time cannot be told in it (said in
/// words, in a language whose numbers the program does not read). On 230 real
/// calls a wish without its day came to 58 at most, one with its day and time
/// in words to 79 and more.
const MATTER_IN_WORDS: usize = 70;
/// The same for a task that has no number in it.
const MATTER_NO_NUMBERS: usize = 40;

/// What an errand's opening is to say.
#[derive(Default)]
struct Matter {
    /// Who is calling, in the call's language ([`letter_weight`]).
    intro: usize,
    day: Option<chrono::NaiveDate>,
    time: Option<chrono::NaiveTime>,
    /// The numbers of a task with no date or time written in figures.
    numbers: Vec<i128>,
    /// The task is known and has none of these.
    no_numbers: bool,
}

impl Matter {
    fn of(brief: Option<&crate::errands::universal::UniversalBrief>, intro: &str) -> Self {
        use crate::errands::universal::{numbers_in, LimitRule, MILLI};
        let Some(brief) = brief else {
            return Matter { intro: said_weight(intro), ..Default::default() };
        };
        let task = brief.outbound_context().task;
        let limits = brief.limits.iter().filter_map(|l| match &l.kind {
            LimitRule::Time { local, .. } => Some(local.as_str()),
            _ => None,
        });
        let (mut day, mut time) = (None, None);
        for text in std::iter::once(task.as_str()).chain(limits) {
            for w in text.split(|c: char| !(c.is_ascii_digit() || c == '-' || c == ':')) {
                day = day.or_else(|| chrono::NaiveDate::parse_from_str(w, "%Y-%m-%d").ok());
                time = time.or_else(|| chrono::NaiveTime::parse_from_str(w, "%H:%M").ok());
            }
        }
        let numbers: Vec<i128> = if day.is_none() && time.is_none() {
            numbers_in(&task).into_iter().filter(|n| *n > 2 * MILLI).collect()
        } else {
            Vec::new()
        };
        Matter { intro: said_weight(intro), day, time, no_numbers: day.is_none() && time.is_none() && numbers.is_empty(), numbers }
    }

    /// `heard`, all the AI has said so far, has said what it calls for.
    fn said_in(&self, heard: &str) -> bool {
        let more = said_weight(heard).saturating_sub(self.intro);
        if more >= MATTER_IN_WORDS || (self.no_numbers && more >= MATTER_NO_NUMBERS) {
            return true;
        }
        more >= MATTER_LEAST && self.numbers_said(heard)
    }

    /// The day or the time of the task (any two numbers of one without) is in
    /// `heard`: in figures of any script, or in words where the program reads them.
    fn numbers_said(&self, heard: &str) -> bool {
        use chrono::{Datelike, Timelike};
        use crate::errands::universal::{numbers_in, MILLI};
        // Each run of figures by itself as well: "4 2027" is no 42 027.
        // Lao, Tibetan, Burmese and Khmer figures as plain ones.
        let plain = |c: char| {
            let zero = [0x0ED0, 0x0F20, 0x1040, 0x17E0u32].into_iter().find(|z| (*z..*z + 10).contains(&(c as u32)));
            zero.and_then(|z| char::from_digit(c as u32 - z, 10)).unwrap_or(c)
        };
        let apart: String = heard.chars().map(|c| if c.is_alphanumeric() { plain(c) } else { '|' }).collect();
        let mut said = numbers_in(heard);
        said.extend(numbers_in(&apart));
        if self.day.is_none() && self.time.is_none() {
            let found = self.numbers.iter().filter(|n| said.contains(n)).count();
            return found > 0 && found >= self.numbers.len().min(2);
        }
        let has = |n: u32| said.contains(&(i128::from(n) * MILLI));
        // A one or a two may be of "one hour", "a table for two".
        let sure = |n: u32| n > 2 && has(n);
        let day = self.day.map(|d| d.day());
        let hours = self.time.map(|t| [t.hour(), t.hour() % 12]);
        let minute = self.time.map(|t| t.minute()).filter(|m| *m != 0);
        if day.is_some_and(sure) || minute.is_some_and(sure) || hours.is_some_and(|h| h.into_iter().any(sure)) {
            return true;
        }
        if day.is_some_and(has) && hours.is_some_and(|h| h.into_iter().any(has)) {
            return true;
        }
        match (self.day, self.time) {
            (Some(d), Some(t)) => crate::booking::names_day_and_hour(heard, d.and_time(t)) || crate::booking::names_time(heard, d.and_time(t)),
            _ => false,
        }
    }
}

/// How much `said` says ([`letter_weight`]).
fn said_weight(said: &str) -> usize {
    said.chars().filter(|c| c.is_alphanumeric()).map(letter_weight).sum()
}

/// An opening that says less than this ([`letter_weight`]) is hardly more than
/// who is calling: little of a turn after it can be a repeat.
const OPENING_SHORT: usize = 70;
/// How much of a sentence is looked at before it counts as new: after a short
/// opening, and after one that has said more.
const NEW_AFTER_SHORT: usize = 8;
const NEW_AFTER_LONG: usize = 14;
/// New words inside a sentence that began like one said before (its day, say).
const NEW_INSIDE: usize = 20;
/// Audio kept from before the last words known to be a repeat: the
/// speech-to-text trails the audio, so what is new may have begun in it.
const REPEAT_TAIL_KEPT: u64 = 24_000 * 2 * 3 / 2;

/// How much one letter says: a Han or Hangul letter three, a kana two.
fn letter_weight(c: char) -> usize {
    match c as u32 {
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF => 3,
        0x3040..=0x30FF => 2,
        _ => 1,
    }
}

/// The neighbouring letters of `said` with what each group weighs: pairs in
/// Chinese, Japanese and Korean, threes in any other script. Spaces, marks and
/// case aside, so it reads any language and no word list is needed.
fn letter_groups(said: &str) -> Vec<([char; 3], usize)> {
    let c: Vec<char> = said.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    (0..c.len())
        .filter_map(|i| match letter_weight(c[i]) {
            1 => Some(([c[i], *c.get(i + 1)?, *c.get(i + 2)?], 1)),
            w => Some(([c[i], *c.get(i + 1)?, '\0'], w)),
        })
        .collect()
}

/// Of `groups`: how much is in `known`, and how much there is.
fn known_of(groups: &[([char; 3], usize)], known: &std::collections::HashSet<[char; 3]>) -> (usize, usize) {
    groups.iter().fold((0, 0), |(k, all), (g, w)| (k + if known.contains(g) { *w } else { 0 }, all + w))
}

/// Up to the end of `groups`, the last of them that weigh `weight` (all, when
/// there are fewer).
fn last_groups(groups: &[([char; 3], usize)], weight: usize) -> &[([char; 3], usize)] {
    let mut sum = 0;
    let from = groups.iter().rposition(|(_, w)| {
        sum += w;
        sum >= weight
    });
    &groups[from.unwrap_or(0)..]
}

/// `said` without the greetings it opens with.
fn past_greetings(said: &str) -> &str {
    let mut from = 0;
    for (i, c) in said.char_indices() {
        if matches!(c, ',' | '،' | '、' | '，' | '.' | '。' | '!' | '！' | '?' | '？' | '؟' | '।' | '\n') {
            let end = i + c.len_utf8();
            if crate::closing::says_more_than_greetings(&said[..end]) {
                break;
            }
            from = end;
        }
    }
    &said[from..]
}

/// The sentence of `said` that is being said (the last one). A full stop next
/// to a digit ends none ("4. januar", "10.30").
fn sentence_under_way(said: &str) -> &str {
    let mut from = 0;
    let mut before = ' ';
    for (i, c) in said.char_indices() {
        let end = i + c.len_utf8();
        let stop = matches!(c, '。' | '!' | '！' | '?' | '？' | '؟' | '।' | '۔' | '\n') || (c == '.' && !before.is_numeric());
        if stop && said[end..].chars().any(char::is_alphanumeric) {
            from = end;
        }
        before = c;
    }
    &said[from..]
}

/// What the turn after an errand's opening is, as far as its words are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterOpening {
    /// Too little to tell.
    Unsure,
    /// The opening again, so far.
    Again,
    /// Something the other side has not heard.
    New,
}

/// `said` against what the opening said. `over`: no more words are to come.
fn after_opening(opening: &str, said: &str, over: bool) -> AfterOpening {
    let opening = letter_groups(opening);
    let known: std::collections::HashSet<[char; 3]> = opening.iter().map(|(g, _)| *g).collect();
    let short = opening.iter().map(|(_, w)| w).sum::<usize>() < OPENING_SHORT;
    let said = past_greetings(said);
    if !crate::closing::says_more_than_greetings(said) {
        return if over { AfterOpening::Again } else { AfterOpening::Unsure };
    }
    // At most a third of it was said before.
    let new = |groups: &[([char; 3], usize)], least: usize| {
        let (k, all) = known_of(groups, &known);
        all >= least && k * 3 <= all
    };
    let enough = if short { NEW_AFTER_SHORT } else { NEW_AFTER_LONG };
    let groups = letter_groups(said);
    let sentence = sentence_under_way(said);
    let least = if over { NEW_AFTER_SHORT } else { enough };
    if (new(&letter_groups(sentence), least) && crate::closing::says_more_than_greetings(sentence))
        || new(last_groups(&groups, NEW_INSIDE), NEW_INSIDE)
    {
        return AfterOpening::New;
    }
    let (k, all) = known_of(&groups, &known);
    match k * 2 >= all {
        true if over || all >= enough => AfterOpening::Again,
        false if over => AfterOpening::New,
        _ => AfterOpening::Unsure,
    }
}

/// The turn after an errand's opening while it is looked at.
struct TurnAfterOpening {
    since: tokio::time::Instant,
    /// The model's messages as they came, each with the bytes of its audio.
    messages: std::collections::VecDeque<(String, u64)>,
    bytes: u64,
    said: String,
    is: AfterOpening,
    /// The matter was out before it began ([`Matter::said_in`]).
    matter_said: bool,
}

/// An errand's opening, and the turns the model opens on its own right after it
/// (~0.45 s later), before the other side has answered. Once the matter is out
/// ([`Matter::said_in`]) none of them is heard: they say it again in other words
/// ("I'm calling to find out if…"), and the one after that thanks them and says
/// goodbye (11 of 136 calls), which the shop took for the end. But the model
/// also ends its first turn with who is calling, or in the middle of a
/// sentence, and goes on with the matter in the next: dropped, the other side
/// never heard it. So while the matter is not out the turn waits for its first
/// words, which come within ~50 ms of its audio: new ones, and it goes out at
/// once; the same ones, and it is kept back until something new comes or it ends.
///
/// Also what was said in the turn before, for the log of any dropped repeat.
#[derive(Default)]
struct SaidAgain {
    /// The model's words as they came: the turn under way, the last one heard,
    /// and those before it until they answer.
    now: String,
    last: String,
    earlier: String,
    matter: Matter,
    /// They have said something since the AI began.
    answered: bool,
    /// Of the turn being dropped.
    dropped: String,
    /// The opening has just been said (`turns_done` once it was counted).
    opened: Option<u64>,
    held: Option<TurnAfterOpening>,
}

impl SaidAgain {
    const KEPT: usize = 1200;

    /// Words of the model's. `turn_open`: of a turn with audio, else the late
    /// tail of the one before.
    fn words(&mut self, said: &str, turn_open: bool, dropped: bool) {
        let to = match (dropped, turn_open) {
            (true, _) => &mut self.dropped,
            (_, true) => &mut self.now,
            _ => &mut self.last,
        };
        push_tx_window(to, said, Self::KEPT);
    }

    fn turn_over(&mut self) {
        self.dropped.clear();
        if !self.now.is_empty() {
            let before = std::mem::replace(&mut self.last, std::mem::take(&mut self.now));
            if !self.answered {
                push_tx_window(&mut self.earlier, &format!("{before} "), Self::KEPT);
            }
        }
    }

    /// They have answered: only the last turn is what the next may repeat.
    fn they_answered(&mut self) {
        self.answered = true;
        self.earlier.clear();
    }

    /// What the other side has heard, of the opening or of the last turn.
    fn heard(&self) -> String {
        format!("{} {}", self.earlier, self.last)
    }

    /// The letters dropped, and how many in a hundred of them the turn before
    /// had too. Clears them.
    fn dropped(&mut self) -> (usize, usize) {
        let said = std::mem::take(&mut self.dropped);
        self.alike(&said)
    }

    fn alike(&self, said: &str) -> (usize, usize) {
        let known = letter_groups(&self.heard()).into_iter().map(|(g, _)| g).collect();
        let (k, all) = known_of(&letter_groups(said), &known);
        (said.chars().filter(|c| c.is_alphanumeric()).count(), k * 100 / all.max(1))
    }

    fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// The turn under way was stopped and is asked for again.
    fn stopped(&mut self) {
        self.forget();
        self.last.clear();
        self.earlier.clear();
    }

    /// A new connection: nothing of the old one is held or looked for.
    fn forget(&mut self) {
        self.held = None;
        self.opened = None;
        self.now.clear();
    }

    /// The turn after the opening begins, and nobody asked for it.
    fn hold(&mut self, now: tokio::time::Instant) {
        self.opened = None;
        self.held = Some(TurnAfterOpening {
            since: now, messages: Default::default(), bytes: 0, said: String::new(), is: AfterOpening::Unsure,
            matter_said: self.matter.said_in(&self.heard()),
        });
    }

    /// The turn held cannot be anything the other side is to hear.
    fn matter_said(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.matter_said)
    }

    /// One more message of the held turn; `over`: it holds the turn's end.
    fn keep(&mut self, message: &str, audio: u64, words: Option<&str>, over: bool) -> AfterOpening {
        let heard = self.heard();
        let Some(h) = self.held.as_mut() else { return AfterOpening::Unsure };
        h.messages.push_back((message.to_string(), audio));
        h.bytes += audio;
        if let Some(w) = words {
            push_tx_window(&mut h.said, w, Self::KEPT);
        }
        if h.matter_said {
            // Its first words are only waited for to tell it from an answer
            // to them: theirs would be in by then.
            if over || !h.said.trim().is_empty() {
                h.is = AfterOpening::Again;
            }
            return h.is;
        }
        if words.is_some() || over {
            h.is = after_opening(&heard, &h.said, over);
            // Nobody says goodbye before they have answered.
            if h.is == AfterOpening::New && errand_closing_in(&h.said, true, None) {
                h.is = AfterOpening::Again;
            }
        }
        // Said before up to here: only what may hold the beginning of something
        // new stays, so that a new end is heard without the whole opening.
        if h.is == AfterOpening::Again && words.is_some() && !over {
            let known = letter_groups(&heard).into_iter().map(|(g, _)| g).collect();
            let groups = letter_groups(&h.said);
            let (k, all) = known_of(last_groups(&groups, NEW_AFTER_SHORT), &known);
            while k * 3 >= all * 2 && h.messages.front().is_some_and(|(_, b)| h.bytes - b >= REPEAT_TAIL_KEPT) {
                h.bytes -= h.messages.pop_front().map_or(0, |(_, b)| b);
            }
        }
        h.is
    }

    /// The hold is over: its messages, what the log says of it, and whether it
    /// was the opening again as far as it went.
    fn settle(&mut self) -> Option<(Vec<String>, String, bool)> {
        let h = self.held.take()?;
        let (chars, alike) = self.alike(&h.said);
        let about = format!("chars={chars} similar_pct={alike} held_ms={}", h.since.elapsed().as_millis());
        Some((h.messages.into_iter().map(|(m, _)| m).collect(), about, h.is == AfterOpening::Again))
    }
}

/// `messages` are handled next, before anything already waiting.
fn next_first(let_go: &mut std::collections::VecDeque<String>, messages: Vec<String>) {
    for m in messages.into_iter().rev() {
        let_go.push_front(m);
    }
}

enum ToolEvent {
    Done(ToolDone),
    AskDelivered { gen: u32, key: String, id: String },
    /// Something set on the call is not any more ([`crate::appointments::ApptSession::take_back_undecided`]).
    NotSet(crate::appointments::LateAnswer),
}

/// The questions with the owner that reached them and still wait for their
/// answer, as the AI wrote them.
fn delivered_questions<'a>(
    waiting: &std::collections::HashSet<String>,
    not_delivered: &std::collections::HashSet<String>,
    questions: &'a std::collections::HashMap<String, String>,
) -> Vec<&'a str> {
    let mut v: Vec<&str> = questions
        .iter()
        .filter(|(k, _)| waiting.contains(*k) && !not_delivered.contains(*k))
        .map(|(_, q)| q.as_str())
        .collect();
    v.sort_unstable();
    v
}

/// The AI's words in a turn while a question it told the other side it is
/// asking still waits (`told`), run on ([`crate::errands::waiting_turn_overrun`]):
/// the rest of the turn is cut, once per turn (`cut`). Not a closing line: it
/// may say goodbye when they cannot wait.
fn waiting_turn_cut_due(told: bool, cut: bool, turn_words: &str) -> bool {
    told && !cut && crate::errands::waiting_turn_overrun(turn_words) && !errand_ai_closing(turn_words, true)
}

/// A note of an errand's for the AI: true when it went out.
async fn send_errand_note(sink: &mut LiveSink, serial: &str, note: String, what: &'static str) -> bool {
    match send_text_before_deadline(sink, note, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, what).await {
        Ok(()) => {
            info!("Gemini Live errand note sent serial={serial} what={what}");
            true
        }
        Err(e) => {
            warn!("Gemini Live errand note failed serial={serial} what={what}: {e:#}");
            false
        }
    }
}

async fn send_still_asking_note(
    sink: &mut LiveSink,
    as_owner: bool,
    lang: crate::locale::Lang,
    questions: &[&str],
    brief: Option<&crate::errands::universal::UniversalBrief>,
    sent: &mut u32,
) -> bool {
    if !crate::errands::still_asking_room(*sent) {
        return false;
    }
    match send_text_before_deadline(
        sink,
        crate::errands::still_asking_context_for(as_owner, lang, questions, brief),
        tokio::time::Instant::now() + API_SEND_TIMEOUT,
        "gemini errand still-asking note send",
    ).await {
        Ok(()) => {
            *sent += 1;
            info!(count = *sent, "Gemini Live errand still-asking note sent");
            true
        }
        Err(_) => {
            warn!("Gemini Live errand still-asking note send failed");
            false
        }
    }
}

/// What goes with "the owner is being asked": what they have not heard whole yet, and the
/// number to call back when `question` asks for it beside other things.
fn told_first(out: &answer_out::AnswerOut, e: &crate::errands::CallHooks, question: Option<&String>) -> Option<String> {
    let owed = out.owes().then(|| out.owed(e.number_to_give()).text(false));
    let number = question.and_then(|q| e.number_beside(q));
    let first: Vec<String> = owed.into_iter().chain(number).collect();
    (!first.is_empty()).then(|| first.join(" "))
}

/// A function call's answer, back from its task.
struct ToolDone {
    /// Live socket generation it was asked on (a rotation drops older ones).
    gen: u32,
    /// Tracking key (the call id, or a stand-in when the server sent none).
    key: String,
    id: String,
    name: String,
    response: Value,
    /// The model waits for it (the watchdogs hold meanwhile); a non-blocking
    /// one is answered silently and changes nothing in the turn bookkeeping.
    blocking: bool,
    /// propose_appointment called after the model had started speaking its
    /// reply: where the call stood ([`RepeatGuard`]).
    after_speech: Option<CallTurn>,
    /// Answered from the phone's calendar.
    calendar: bool,
}

/// International call (persona mode, the carrier's warning expected): what the
/// model says first is kept off the line until the warning is over. It used to
/// wait only with an opening prepared while the phone rang; a cold start, a
/// fresh retry or a text-only prewarm said 「喂？」 into the warning (twice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntlGate {
    /// Model audio plays.
    Open,
    /// Waiting up to `until` for the warning: model audio is held.
    Waiting { until: tokio::time::Instant },
    /// The warning is playing (line voice came while waiting): model audio is
    /// dropped until the line goes quiet, at the latest at `until`.
    Prompt { until: tokio::time::Instant },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntlGateStep {
    Wait,
    /// No line voice in time: play what was held.
    Play,
    /// Line voice: the warning has started — drop what was held.
    PromptStarted,
    /// The warning is over: the model's audio plays again.
    PromptOver,
}

/// Characters of a short reply in Chinese (「嗯嗯」「好」「對啊」「好的」).
#[cfg(test)]
const OLD_ACK_CHARS: &str = "嗯喔哦噢好對对的欸啊阿呃恩唔啦呀耶囉";
/// Short replies as words of their own ("okay", "mm", 「はい」, "vâng").
#[cfg(test)]
const OLD_ACK_WORDS: &[&str] = &[
    "ok", "okay", "mm", "mhm", "hm", "hmm", "uh", "huh", "yeah", "yes", "right", "sure", "はい", "うん", "네",
    "예", "sí", "si", "oui", "ja", "sim", "vâng", "dạ", "ya",
];

/// What was said without the thanks and short replies at its end
/// (「那就先這樣，好，謝謝，嗯嗯」 → 「那就先這樣」).
fn strip_trailing_fluff(text: &str) -> &str {
    let mut t = text;
    loop {
        let before = t.len();
        t = crate::locale::strip_trailing_thanks(t).trim_end_matches(|c: char| ACK_CHARS.contains(c));
        // The last word, when it is a short reply of its own.
        let start = t
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '\''))
            .map_or(0, |(i, c)| i + c.len_utf8());
        if start < t.len() && ACK_WORDS.contains(&t[start..].to_lowercase().as_str()) {
            t = &t[..start];
        }
        if t.len() == before {
            return t;
        }
    }
}

/// What was said ends as a question (「那就先這樣嗎」 with or without 「？」).
fn ends_as_question(text: &str) -> bool {
    let t = text.trim_end();
    if t.ends_with(['?', '？']) || t.ends_with("か。") || t.ends_with("까요") {
        return true;
    }
    let core = t
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .trim_end_matches(|c: char| "喔哦囉啦呢耶齁欸啊".contains(c));
    core.ends_with('嗎') || core.ends_with('吗')
}

/// The last `n` characters of `text` (for a debug log line).
fn debug_tail(text: &str, n: usize) -> String {
    let skip = text.chars().count().saturating_sub(n);
    text.chars().skip(skip).collect()
}

/// The caller starts a new turn after the AI spoke: a line break goes at the
/// end of their words so far, so the closing check reads this turn on its own.
/// Scripts without spaces or sentence marks (Thai) would otherwise run the two
/// turns together: a question at the end of the last turn and this turn's
/// thanks and goodbye become one run of letters (「…1 วันไหมคะขอบคุณมากค่ะ…สวัสดีค่ะ」),
/// read as a question right before the goodbye.
fn mark_caller_turn(window: &mut String) {
    if window.chars().next_back().is_some_and(|c| !c.is_whitespace()) {
        window.push('\n');
    }
}

/// The caller's words with the piece that just came at their end. The window
/// skips a longer piece it already ends with (`push_tx_window`).
fn with_latest<'a>(window: &'a str, latest: &str) -> std::borrow::Cow<'a, str> {
    let piece = latest.trim();
    if piece.is_empty() || window.trim_end().ends_with(piece) {
        std::borrow::Cow::Borrowed(window)
    } else {
        std::borrow::Cow::Owned(format!("{window}{}{piece}", tx_gap(window, latest)))
    }
}

/// The caller said bye (or 「先這樣」) first, then more came of the same words:
/// 「那就先這樣」+「嗎？」, "That's all" + "for today, right?". A question takes the
/// goodbye back, and so do new words of their own; thanks and short replies
/// after it (「謝謝，嗯嗯」 in one piece) do not. `window`: the caller's words so
/// far; `latest`: the piece that just came.
fn caller_withdraws_bye(window: &str, latest: &str) -> bool {
    let heard = with_latest(window, latest);
    if ends_as_question(&heard) {
        return true;
    }
    // A backchannel or thanks in any language ("Genau", 「네네」) takes nothing back.
    if crate::closing::is_fluff(latest) {
        return false;
    }
    !caller_wraps_up(strip_trailing_fluff(&heard)) && !strip_trailing_fluff(latest).trim().is_empty()
}

/// How long a hangup of ours waits for the phone to play what it still holds.
fn hangup_playout_wait(speech_left: Duration) -> Duration {
    speech_left.min(HANGUP_PLAYOUT_MAX)
}

/// Let the phone finish our last words before we hang up ([`HANGUP_PLAYOUT_MAX`]
/// at most; a hangup by the caller does not wait).
async fn let_the_phone_finish(play_head: &DownlinkPlayHead, phone_sr: u32, cancel: &AtomicBool) -> Duration {
    let start = tokio::time::Instant::now();
    let deadline = start + hangup_playout_wait(play_head.speech_left(phone_sr));
    while tokio::time::Instant::now() < deadline
        && !cancel.load(Ordering::Relaxed)
        && !play_head.speech_left(phone_sr).is_zero()
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    start.elapsed()
}

async fn send_text_before_deadline<S>(
    sink: &mut S,
    text: String,
    deadline: tokio::time::Instant,
    label: &str,
) -> Result<()>
where
    S: futures_util::Sink<WsMessage> + Unpin,
    S::Error: std::fmt::Display,
{
    #[cfg(test)]
    if replay_tests::send_fails(label) {
        bail!("{label}: replay send failure");
    }
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        bail!("{label} absolute deadline elapsed before send");
    }
    match tokio::time::timeout(remaining, sink.send(WsMessage::Text(text.into()))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => bail!("{label}: {e}"),
        Err(_) => bail!("{label} timed out at absolute deadline"),
    }
}

fn first_delivery_window_start(
    audio_opened_at: &Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
) -> tokio::time::Instant {
    audio_opened_at
        .lock()
        .ok()
        .and_then(|opened_at| *opened_at)
        .unwrap_or_else(tokio::time::Instant::now)
}

fn api_send_deadline(
    delivered_bytes: &AtomicU64,
    first_delivery_deadline: tokio::time::Instant,
) -> tokio::time::Instant {
    let bounded = tokio::time::Instant::now() + API_SEND_TIMEOUT;
    if delivered_bytes.load(Ordering::Relaxed) == 0 {
        bounded.min(first_delivery_deadline)
    } else {
        bounded
    }
}

#[cfg(test)]
const OLD_LOOKS_LIKE_GOODBYE_MARKS: &[&str] = &["再见", "再見", "拜了", "再会", "再會"];

fn looks_like_goodbye(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    // Only clear farewells — do NOT treat "hang up" / "bad line" phrases as end (model used to
    // bail too early on noisy lines and hang up mid-message).
    if LOOKS_LIKE_GOODBYE_MARKS.iter().any(|m| t.contains(m)) || zh_bye_in(text) || crate::locale::ends_with_farewell(text, 3) {
        return true;
    }
    // AI wrap-up lines often end with 感謝您的來電 / 感谢来电 without 再見.
    let thanks = t.contains("感谢") || t.contains("感謝");
    let call = t.contains("来电") || t.contains("來電");
    thanks && call
}

#[cfg(test)]
const OLD_LOOKS_LIKE_RELAY_VERB_MARKS: &[&str] = &[
        "會幫您轉達",
        "会帮您转达",
        "會幫你轉達",
        "会帮你转达",
        "幫您轉達",
        "帮您转达",
        "幫你轉達",
        "帮你转达",
        "幫忙轉達",
        "帮忙转达",
        "我會轉達",
        "我会转达",
        "會轉達",
        "会转达",
        "轉達給",
        "转达给",
        "轉達關於",
        "转达关于",
        "轉告",
        "转告",
        "幫您記下",
        "帮您记下",
        "已記下",
        "已记下",
        "記下來了",
        "记下来了",
        "已經記下",
        "已经记下",
        // Model often says 提醒 instead of 轉達 on a finished recap.
        "會提醒",
        "会提醒",
        "我會提醒",
        "我会提醒",
        "幫您提醒",
        "帮您提醒",
        "幫你提醒",
        "帮你提醒",
        "幫忙提醒",
        "帮忙提醒",
        "提醒王先生",
        "提醒給",
        "提醒给",
];

/// Relay-verb phrases. Greeting 「我幫您轉達」 also matches — hangup must use
/// [`looks_like_complete_relay_ack`] so an opening line cannot arm goodbye.
fn looks_like_relay_verb(text: &str) -> bool {
    LOOKS_LIKE_RELAY_VERB_MARKS.iter().any(|m| text.contains(m))
}

fn has_zh_relay(text: &str) -> bool {
    text.contains("轉達")
        || text.contains("转达")
        || text.contains("轉告")
        || text.contains("转告")
        || text.contains("提醒")
}

#[cfg(test)]
const OLD_HAS_RELAY_MATTER_MARKS: &[&str] = &[
    "水費", "水费", "繳水", "缴水", "交水", "房租", "租金", "電費", "电费", "瓦斯",
    "管理費", "管理费", "停車", "停车", "包裹", "開會", "开会", "會議", "会议",
    "電話", "电话", "學費", "学费", "繳學", "缴学",
];

/// Matter words that mean the recap actually named the request (ASR 腳水費 still hits 水費).
fn has_relay_matter(text: &str) -> bool {
    HAS_RELAY_MATTER_MARKS.iter().any(|m| text.contains(m))
}

#[cfg(test)]
const OLD_LOOKS_LIKE_OPENING_ASK_MARKS: &[&str] = &[
        "您說",
        "您请说",
        "您請說",
        "请说",
        "請說",
        "有什麼需要",
        "有什么需要",
        "有什麼要",
        "有什么要",
        "要幫忙轉達什麼",
        "要帮忙转达什么",
        "要轉達什麼",
        "要转达什么",
        "方便說一下",
        "方便说一下",
        "有要留話",
        "有要留话",
        "直接說就好",
        "直接说就好",
        "我可以幫您轉達",
        "我可以帮您转达",
        "記下來轉達",
        "记下来转达",
        "找哪位",
        "找誰",
        "找谁",
        "找王先生",
];

/// Opening / "what should I relay?" — must not arm hangup.
fn looks_like_opening_ask(text: &str) -> bool {
    LOOKS_LIKE_OPENING_ASK_MARKS.iter().any(|m| text.contains(m))
        && !has_relay_matter(text)
        && topic_after_guanyu(text).is_none()
        && !text.contains("轉達給王先生")
        && !text.contains("转达给王先生")
}

fn looks_like_clarifying_question(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    if has_relay_matter(t) || text.contains("轉達給王先生") || text.contains("转达给王先生")
    {
        return false;
    }
    t.contains('？')
        || t.contains('?')
        || t.contains("嗎")
        || t.contains("吗")
        || t.contains("請問")
        || t.contains("请问")
        || t.contains("再說一次")
        || t.contains("再说一次")
}

/// Common speech-to-text slips in relay phrases. Matcher-only; does not rewrite notifications.
fn normalize_relay_stt(text: &str) -> String {
    let mut t = text.to_string();
    for (from, to) in [
        ("轉打", "轉達"),
        ("转打", "转达"),
    ] {
        if t.contains(from) {
            t = t.replace(from, to);
        }
    }
    t
}

fn strip_end_punct(text: &str) -> &str {
    text.trim_end_matches(|c: char| {
        matches!(
            c,
            '。' | '！' | '!' | '？' | '?' | '.' | '，' | ',' | '、' | ' ' | '\n' | '\t' | '　'
        )
    })
}

/// True when the model stalled after 關於 with no matter filled in.
fn looks_like_incomplete_relay(text: &str) -> bool {
    let t = strip_end_punct(text.trim());
    t.ends_with("關於") || t.ends_with("关于")
}

fn topic_after_guanyu(text: &str) -> Option<&str> {
    let (idx, needle_len) = if let Some(i) = text.rfind("關於") {
        (i, "關於".len())
    } else if let Some(i) = text.rfind("关于") {
        (i, "关于".len())
    } else {
        return None;
    };
    let rest = text[idx + needle_len..].trim_start_matches(|c: char| {
        matches!(c, '，' | ',' | '、' | ' ' | '　')
    });
    let end = rest
        .find(|c: char| matches!(c, '。' | '！' | '!' | '？' | '?' | '.' | '\n'))
        .unwrap_or(rest.len());
    let mut topic = rest[..end].trim();
    for suffix in ["的事情", "的事", "这件事", "這件事"] {
        if let Some(stripped) = topic.strip_suffix(suffix) {
            topic = stripped.trim();
            break;
        }
    }
    if let Some(stripped) = topic.strip_suffix('的') {
        topic = stripped.trim();
    }
    if topic.is_empty() {
        None
    } else {
        Some(topic)
    }
}

#[cfg(test)]
const OLD_LOOKS_LIKE_NOTED_ACK_MARKS: &[&str] = &[
    "已記下",
    "已记下",
    "記下來了",
    "记下来了",
    "已經記下",
    "已经记下",
    "幫您記下",
    "帮您记下",
];

fn looks_like_noted_ack(text: &str) -> bool {
    LOOKS_LIKE_NOTED_ACK_MARKS.iter().any(|m| text.contains(m))
}

/// Content-ack that may arm hangup: a COMPLETE recap including the matter
/// (or a complete no-topic fallback). Greeting 「我幫您轉達」 must not match.
fn looks_like_complete_relay_ack(text: &str) -> bool {
    let text = normalize_relay_stt(text);
    if looks_like_incomplete_relay(&text) {
        return false;
    }
    if looks_like_opening_ask(&text) {
        return false;
    }
    if looks_like_clarifying_question(&text) {
        return false;
    }
    if !looks_like_relay_verb(&text) && !has_zh_relay(&text) {
        return false;
    }
    if topic_after_guanyu(&text).is_some() {
        return true;
    }
    let has_guanyu = text.contains("關於") || text.contains("关于");
    if has_guanyu {
        return false;
    }
    if looks_like_noted_ack(&text) && !looks_like_opening_ask(&text) {
        return true;
    }
    // Named fallback: 「好的，會幫您轉達給王先生。」 (only if they used that name class)
    if text.contains("轉達給王先生") || text.contains("转达给王先生") {
        return true;
    }
    if text.contains("提醒王先生") {
        return true;
    }
    // Neutral fallback when caller never named anyone: 「好的，會幫您轉達。」
    let stripped = strip_end_punct(text.trim());
    if stripped.ends_with("會幫您轉達") || stripped.ends_with("会帮您转达") {
        return true;
    }
    // Recap named the matter even if ASR mangled a word (腳水費 still has 水費).
    has_zh_relay(&text) && has_relay_matter(&text)
}

/// True when the recap STT actually named the request (水費 / 關於房租 / …).
fn recap_names_matter(text: &str) -> bool {
    let text = normalize_relay_stt(text);
    has_relay_matter(&text) || topic_after_guanyu(&text).is_some()
}

#[cfg(test)]
const OLD_LOOKS_LIKE_BACKCHANNEL_MARKS: &[&str] = &[
    "好的", "好", "嗯", "喔", "哦", "啊", "了解", "收到", "嗯哼", "好喔", "好哦",
    "ok", "OK", "Okay", "okay",
];

/// Short backchannel — must not arm hangup (the model said 「好的」, then the goodbye WAV played).
fn looks_like_backchannel(text: &str) -> bool {
    let t = strip_end_punct(text.trim());
    if t.is_empty() {
        return true;
    }
    if recap_names_matter(t) || has_zh_relay(t) {
        return false;
    }
    // Other languages' backchannels too ("Vale, vale", 「なるほど」, "Genau").
    if LOOKS_LIKE_BACKCHANNEL_MARKS.iter().any(|m| t.eq_ignore_ascii_case(m)) || crate::closing::is_backchannel(t) {
        return true;
    }
    t.chars().count() <= 4 && !looks_like_clarifying_question(t)
}

/// Recap-length model audio (16 kHz s16le ≈ 32 bytes/ms). 「好的」 was ~320ms.
const MIN_RECAP_AUDIO_MS: u32 = 1600;
/// Ignore uplink VAD this long after downlink so greeting sidetone is not a fake caller turn.
const DOWNLINK_ECHO_HOLD_MS: u64 = 500;

fn pcm16_ms(bytes: u64, sr: u32) -> u32 {
    let bps = u64::from(sr.max(8_000)) * 2;
    ((bytes.saturating_mul(1000)) / bps) as u32
}

/// After the caller has spoken, hang up on a recap-length model turn when STT is
/// empty/mangled — never on a greeting backchannel, and never while they still talk.
fn post_caller_model_turn_should_hangup(
    caller_had_voice: bool,
    model_spoke_after_caller: bool,
    out_text: &str,
    post_caller_audio_ms: u32,
    caller_still_speaking: bool,
    allow_matterless: bool,
) -> bool {
    if !caller_had_voice || !model_spoke_after_caller || caller_still_speaking {
        return false;
    }
    if looks_like_incomplete_relay(out_text) {
        return false;
    }
    if looks_like_opening_ask(out_text) || looks_like_clarifying_question(out_text) {
        return false;
    }
    if recap_names_matter(out_text) {
        return true;
    }
    if looks_like_backchannel(out_text) || out_text.trim().is_empty() {
        return post_caller_audio_ms >= MIN_RECAP_AUDIO_MS;
    }
    if looks_like_complete_relay_ack(out_text) {
        return allow_matterless || post_caller_audio_ms >= MIN_RECAP_AUDIO_MS;
    }
    false
}

fn clarify_or_recap_kick_text() -> String {
    json!({
        "clientContent": {
            "turns": [{
                "role": "user",
                "parts": [{
                    "text": ZH_LIVE_CLARIFY_OR_RECAP_KICK_TEXT.get()
                }]
            }],
            "turnComplete": true
        }
    })
    .to_string()
}

/// Back-compat alias used by tests / logs: complete recap only.
fn looks_like_relay_ack(text: &str) -> bool {
    looks_like_complete_relay_ack(text)
}

/// After the paced player has drained the current turn, wait this long before
/// starting the hangup delay (avoids overlapping the last recap syllable).
const RELAY_AUDIO_IDLE_MS: u64 = 500;
/// Treat leftover smaller than one 40 ms @ 16 kHz frame as empty.
pub const PLAYER_DRAIN_SLACK_BYTES: u64 = 1280;

/// Paced Gemini → phone player occupancy. Recap STT may arm hangup intent while
/// audio is still queued; goodbye WAV / hangup must wait until this is idle.
#[derive(Default)]
pub struct DownlinkPlayHead {
    queued_bytes: AtomicU64,
    outbound: AtomicBool,
    last_out: std::sync::Mutex<Option<tokio::time::Instant>>,
    /// Bumped by the session when the caller cuts in; the player drops the rest
    /// of the turn (here and on the phone) when it sees a new value.
    flush_seq: AtomicU64,
    /// Player's estimate of when the phone finishes the AI audio sent so far.
    speech_tail: std::sync::Mutex<Option<tokio::time::Instant>>,
    /// The model is still streaming the current reply (set by the session).
    generating: AtomicBool,
    /// All audio ever handed to the player (bytes), played or dropped.
    handed: AtomicU64,
    /// All audio taken off the queue (bytes), played or dropped, in the order handed.
    taken: AtomicU64,
    /// Where a reply's first audio is among all handed (bytes), with the
    /// reply's id ([`crate::said_at`]), oldest first.
    reply_marks: std::sync::Mutex<std::collections::VecDeque<(u64, u64)>>,
}

impl DownlinkPlayHead {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn request_flush(&self) {
        self.flush_seq.fetch_add(1, Ordering::Relaxed);
    }

    pub fn flush_seq(&self) -> u64 {
        self.flush_seq.load(Ordering::Relaxed)
    }

    pub fn enqueue(&self, n: u64) {
        if n == 0 {
            return;
        }
        self.queued_bytes.fetch_add(n, Ordering::Relaxed);
        self.handed.fetch_add(n, Ordering::Relaxed);
    }

    /// All audio ever handed to the player (bytes), played or dropped.
    pub fn handed_total(&self) -> u64 {
        self.handed.load(Ordering::Relaxed)
    }

    pub fn dequeue(&self, n: u64) {
        saturating_sub_u64(&self.queued_bytes, n);
        self.taken.fetch_add(n, Ordering::Relaxed);
        self.outbound.store(true, Ordering::Relaxed);
        if let Ok(mut g) = self.last_out.lock() {
            *g = Some(tokio::time::Instant::now());
        }
    }

    pub fn drop_unplayed(&self, n: u64) {
        saturating_sub_u64(&self.queued_bytes, n);
        let taken = self.taken.fetch_add(n, Ordering::Relaxed).saturating_add(n);
        // A reply whose first audio was dropped never played.
        if let Ok(mut g) = self.reply_marks.lock() {
            while g.front().is_some_and(|&(at, _)| at < taken) {
                g.pop_front();
            }
        }
    }

    /// Reply `id` starts with the next audio handed over.
    pub fn mark_reply(&self, id: u64) {
        if let Ok(mut g) = self.reply_marks.lock() {
            g.push_back((self.handed_total(), id));
        }
    }

    /// The replies whose first audio is among the next `n` bytes the player
    /// takes, each with how far into them it is. Asked before they are
    /// [`Self::dequeue`]d.
    pub fn replies_starting(&self, n: u64) -> Vec<(u64, u64)> {
        let from = self.taken.load(Ordering::Relaxed);
        let mut out = Vec::new();
        if let Ok(mut g) = self.reply_marks.lock() {
            while let Some(&(at, id)) = g.front().filter(|&&(at, _)| at < from.saturating_add(n)) {
                g.pop_front();
                if at >= from {
                    out.push((id, at - from));
                }
            }
        }
        out
    }

    pub fn set_outbound(&self, on: bool) {
        self.outbound.store(on, Ordering::Relaxed);
    }

    pub fn queued(&self) -> u64 {
        self.queued_bytes.load(Ordering::Relaxed)
    }

    pub fn is_outbound(&self) -> bool {
        self.outbound.load(Ordering::Relaxed)
    }

    /// True when the player has no remaining turn audio (slack = one frame).
    pub fn is_drained_slack(&self, slack: u64) -> bool {
        self.queued() <= slack && !self.is_outbound()
    }

    pub fn drained_for(&self, idle: Duration, slack: u64) -> bool {
        if !self.is_drained_slack(slack) {
            return false;
        }
        match self.last_out.lock().ok().and_then(|g| *g) {
            None => true,
            Some(t) => t.elapsed() >= idle,
        }
    }

    pub fn set_speech_tail(&self, at: tokio::time::Instant) {
        if let Ok(mut g) = self.speech_tail.lock() {
            *g = Some(at);
        }
    }

    /// AI audio not yet played by the phone: still queued here plus what the
    /// phone holds (the player sends up to ~1 s ahead). Less than one frame
    /// queued here counts as nothing, as for [`Self::ai_audible`]: the player
    /// keeps such a remainder for the next reply, and counted it held every
    /// quiet-line clock (15 s still-there, 25 s end) until the 5-minute cap.
    pub fn speech_left(&self, sample_rate: u32) -> Duration {
        let queued_bytes = self.queued();
        let queued = if queued_bytes <= PLAYER_DRAIN_SLACK_BYTES {
            Duration::ZERO
        } else {
            Duration::from_millis(u64::from(pcm16_ms(queued_bytes, sample_rate)))
        };
        let on_phone = self
            .speech_tail
            .lock()
            .ok()
            .and_then(|g| *g)
            .map_or(Duration::ZERO, |t| {
                t.saturating_duration_since(tokio::time::Instant::now())
            });
        queued + on_phone
    }

    /// The caller is (still) hearing our reply: audio queued here, on the phone,
    /// or played within the last `tail`.
    pub fn ai_audible(&self, tail: Duration) -> bool {
        if self.queued() > PLAYER_DRAIN_SLACK_BYTES {
            return true;
        }
        self.speech_tail
            .lock()
            .ok()
            .and_then(|g| *g)
            .is_some_and(|t| tokio::time::Instant::now() < t + tail)
    }

    pub fn set_generating(&self, on: bool) {
        self.generating.store(on, Ordering::Relaxed);
    }

    /// More of the current reply is still coming from the model.
    pub fn generating(&self) -> bool {
        self.generating.load(Ordering::Relaxed)
    }
}

fn saturating_sub_u64(a: &AtomicU64, n: u64) {
    loop {
        let cur = a.load(Ordering::Relaxed);
        let next = cur.saturating_sub(n);
        if a
            .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
}

/// Caller said goodbye first: give the model this long after the caller's turn
/// ended to answer it before the hangup clock may start.
const CALLER_BYE_MODEL_WAIT: Duration = Duration::from_millis(3_000);

/// The hangup clock may only run while our audio has drained, the caller is
/// not mid-turn, and (caller-initiated bye) the model has started its answer.
fn goodbye_clock_may_run(player_idle: bool, activity_open: bool, waiting_model_reply: bool) -> bool {
    player_idle && !activity_open && !waiting_model_reply
}

/// The hangup clock also waits on the model: the caller said bye first and the
/// model has not answered yet (up to [`CALLER_BYE_MODEL_WAIT`]), or the caller
/// talked on after our closing and neither their words nor the model's next
/// turn have shown yet whether that was a farewell or something new
/// (a long polite farewell ending in 拜拜
/// cancelled the hangup twice as "new content").
fn goodbye_waits_on_model(
    bye_from_caller: bool,
    post_arm_talk: bool,
    model_replied: bool,
    since_caller_eou: Option<Duration>,
) -> bool {
    let fresh = since_caller_eou.map_or(true, |d| d < CALLER_BYE_MODEL_WAIT);
    (bye_from_caller && !model_replied && fresh) || (post_arm_talk && (model_replied || fresh))
}

/// Persona closing armed: the hangup clock waits until the caller's latest words
/// end the call, or the line has been quiet [`PERSONA_BYE_SILENCE`] since our
/// farewell (otherwise our own 掰掰 hangs up while the
/// caller is still asking when to call back).
fn awaits_caller_bye(caller_end_signal: bool, quiet_after_bye: bool) -> bool {
    !caller_end_signal && !quiet_after_bye
}

/// The hangup delay left once the clock may run. It counts from our last words:
/// after our own farewell and [`PERSONA_BYE_SILENCE`] of quiet both ways, that
/// long has passed already (the clock used to start only then: 6 s + the
/// regional 1.5 s after our bye, hidden_us_en 8.2 s after the caller's thanks).
fn hangup_delay_left(hangup_delay: Duration, quiet_after_our_bye: bool) -> Duration {
    if quiet_after_our_bye {
        hangup_delay.saturating_sub(PERSONA_BYE_SILENCE)
    } else {
        hangup_delay
    }
}

/// Arm (intent) is independent of play. Only start the hangup delay once the
/// player has drained the current turn; new downlink resets the clock.
fn tick_goodbye_play_clock(
    armed: bool,
    player_idle: bool,
    hangup_delay: Duration,
    now: tokio::time::Instant,
    play_at: &mut Option<tokio::time::Instant>,
) -> bool {
    if !armed || !player_idle {
        *play_at = None;
        return false;
    }
    let t0 = *play_at.get_or_insert(now);
    now.saturating_duration_since(t0) >= hangup_delay
}

/// CJK/fullwidth character written without spaces between words (Han, kana,
/// CJK punctuation, fullwidth forms). Not Hangul: Korean spaces its words.
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// With `languageCodes` zh-TW the STT sometimes spaces every character
/// (「這 是 國 際 電 話」) — keyword / bye matching then misses 「保 險」. Drop spaces
/// next to CJK; keep them between Latin words (「Hallo, ist jemand」).
fn tidy_cjk_spaces(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            let prev = chars[..i].iter().rev().find(|c| !c.is_whitespace());
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if prev.is_some_and(|&p| is_cjk(p)) || next.is_some_and(|&n| is_cjk(n)) {
                continue;
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn extract_transcription_snippets(v: &Value) -> (Vec<String>, Vec<String>) {
    let mut input = Vec::new();
    let mut output = Vec::new();
    // A snippet that starts a new word keeps one leading space (the STT sends
    // " bye" after "Okay"): push_tx_window and join_fragment read it. Callers
    // that log or match a snippet on its own trim it.
    let push = |dest: &mut Vec<String>, path: &str, output_side: bool| {
        let raw = v.pointer(path).and_then(|x| x.as_str());
        let piece = if output_side { raw.and_then(output_transcript_text) } else { raw.and_then(spaced_snippet) };
        if let Some(t) = piece {
            dest.push(t);
        }
    };
    push(&mut input, "/serverContent/inputTranscription/text", false);
    push(&mut input, "/inputTranscription/text", false);
    push(&mut output, "/serverContent/outputTranscription/text", true);
    push(&mut output, "/outputTranscription/text", true);
    (input, output)
}

fn input_transcription_finished(v: &Value) -> bool {
    ["/serverContent/inputTranscription/finished", "/inputTranscription/finished"]
        .into_iter()
        .any(|path| v.pointer(path).and_then(Value::as_bool) == Some(true))
}

#[derive(Default)]
struct OpeningFollowup {
    /// Accumulated input transcription for the single caller turn following
    /// a misheard-possible opening turn.
    caller_text: String,
    /// Non-empty audible AI replies produced while this caller turn is pending.
    /// Extra AI turns before settlement share this single deferred judgement.
    replies: Vec<String>,
    /// Set once the first audible AI reply for this caller turn finishes;
    /// settlement runs no later than this deadline.
    settle_deadline: Option<tokio::time::Instant>,
}

impl OpeningFollowup {
    fn collect(&mut self, caller_recent: &mut String) {
        if !caller_recent.is_empty() {
            push_tx_window(&mut self.caller_text, caller_recent, 400);
            caller_recent.clear();
        }
    }

    fn record_reply(&mut self, reply: &str, now: tokio::time::Instant) {
        if !reply.trim().is_empty() {
            self.replies.push(reply.to_string());
        }
        self.settle_deadline.get_or_insert(now + OPENING_FOLLOWUP_SETTLE_WAIT);
    }

    fn ready_to_settle(&self) -> bool {
        self.settle_deadline.is_some()
    }
}

struct PendingLangDrift {
    drift: crate::lang_lock::Drift,
    retry_after: Option<tokio::time::Instant>,
}

/// Session-scoped pending language switch and drift notes, so neither is lost
/// when settlement happens mid-generation or a WebSocket send fails.
#[derive(Default)]
struct LangNoteState {
    switch_owed: Option<crate::lang_lock::Spoken>,
    switch_retry_at: Option<tokio::time::Instant>,
    drift_owed: Option<PendingLangDrift>,
}

impl LangNoteState {
    fn record_caller_turn(
        &mut self,
        call_language: &mut crate::lang_lock::CallLanguage,
        caller_turn: &str,
        serial: &str,
    ) -> bool {
        let before = call_language.spoken();
        call_language.caller_turn(caller_turn);
        let now_in = call_language.spoken();
        if now_in == before {
            return false;
        }
        info!(
            "call_language now={} serial={serial}",
            call_language.lang().map_or("other", |lang| lang.code())
        );
        self.switch_owed = Some(now_in);
        self.switch_retry_at = None;
        self.drift_owed = None;
        true
    }

    fn settle_opening_followup(
        &mut self,
        call_language: &mut crate::lang_lock::CallLanguage,
        followup: OpeningFollowup,
        serial: &str,
        pending_turn_bump: bool,
    ) -> bool {
        let switched = self.record_caller_turn(call_language, &followup.caller_text, serial);
        if switched || self.drift_owed.is_some() {
            return switched;
        }
        for reply in &followup.replies {
            if call_language.reply_matches_opening_followup(&followup.caller_text, reply) {
                continue;
            }
            if let Some(mut drift) = call_language.check_drift(reply, "") {
                if pending_turn_bump {
                    drift.turn = drift.turn.saturating_add(1);
                }
                self.drift_owed = Some(PendingLangDrift { drift, retry_after: None });
                break;
            }
        }
        false
    }

    /// Deliver any owed switch or drift note in a safe pause. Returns
    /// `(switch_told, drift_told)`. Failed sends stay owed with backoff and
    /// do not consume a drift reminder slot.
    #[allow(clippy::too_many_arguments)]
    async fn flush(
        &mut self,
        sink: &mut LiveSink,
        serial: &str,
        prompt_lang: crate::locale::Lang,
        cantonese: bool,
        call_region: Option<crate::country_profile::Region>,
        call_language: &mut crate::lang_lock::CallLanguage,
        can_tell: bool,
    ) -> (bool, bool) {
        if !can_tell {
            return (false, false);
        }
        let now = tokio::time::Instant::now();
        if let Some(to) = self.switch_owed {
            if self.switch_retry_at.is_some_and(|t| now < t) {
                return (false, false);
            }
            if send_language_switch(sink, serial, prompt_lang, to, cantonese, call_region).await {
                self.switch_owed = None;
                self.switch_retry_at = None;
                self.drift_owed = None;
                return (true, false);
            }
            self.switch_retry_at = Some(tokio::time::Instant::now() + LANG_NOTE_RETRY_WAIT);
            return (false, false);
        }
        if let Some(owed) = self.drift_owed.as_mut() {
            if owed.retry_after.is_some_and(|t| now < t) {
                return (false, false);
            }
            if call_language.lang() != Some(owed.drift.call) || !call_language.can_send_drift() {
                self.drift_owed = None;
                return (false, false);
            }
            let drift = owed.drift;
            if send_language_drift(sink, serial, prompt_lang, drift, cantonese, call_region).await {
                call_language.record_drift_sent();
                self.drift_owed = None;
                return (false, true);
            }
            owed.retry_after = Some(tokio::time::Instant::now() + LANG_NOTE_RETRY_WAIT);
        }
        (false, false)
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_closing_language(
    call_language: &crate::lang_lock::CallLanguage,
    closing_sm: &mut crate::closing::ClosingMachine,
    closing_lang_opened: &'static str,
    persona: bool,
    errand_is_none: bool,
    goodbye_hangup_delay_ms: u64,
    hangup_delay_ms: &mut u64,
    hangup_timer: &mut Option<crate::closing::HangupTimer>,
    serial: &str,
) {
    // The closing follows the call's language, and so
    // does the goodbye clock when the SIM's country has none.
    let lang = crate::closing::closing_lang(call_language.lang(), closing_lang_opened);
    closing_sm.follow_lang(lang);
    if persona && errand_is_none {
        let t = crate::closing::hangup_timer(
            goodbye_hangup_delay_ms,
            crate::call_sim_country(serial).as_deref(),
            lang,
        );
        *hangup_delay_ms = t.ms;
        *hangup_timer = Some(t);
    }
}

/// A transcription fragment tidied ([`tidy_cjk_spaces`]) that keeps the space
/// the STT put at its start (" bye") and at its end ("Okay ") as one space, as
/// long as the letter next to it is not Chinese or Japanese: the break between
/// two words is at the end of one fragment or the start of the next. None for
/// a blank fragment.
fn spaced_snippet(raw: &str) -> Option<String> {
    let t = tidy_cjk_spaces(raw);
    let (first, last) = (t.chars().next()?, t.chars().next_back()?);
    let lead = if raw.starts_with(char::is_whitespace) && !is_cjk(first) { " " } else { "" };
    let trail = if raw.ends_with(char::is_whitespace) && !is_cjk(last) { " " } else { "" };
    Some(format!("{lead}{t}{trail}"))
}

/// A snippet for the session's windows: the space its stream's previous
/// snippet ended with (`held`) becomes this one's leading space, and its own
/// trailing space is held back, so no window ends with a space for the checks
/// that read its end.
fn tx_carry(held: &mut bool, raw: &str) -> String {
    let piece = raw.trim_end();
    if piece.is_empty() {
        return String::new();
    }
    let lead = if *held && !piece.starts_with(char::is_whitespace) { " " } else { "" };
    *held = raw.ends_with(char::is_whitespace);
    format!("{lead}{piece}")
}

/// The space to put between a window and the piece that follows it. The STT
/// sends words in pieces and puts the break between two words at the start of
/// the next piece (" bye") or at the end of the window (a trailing space, see
/// [`push_tx_window`]): one space unless a side is Chinese or Japanese. A piece
/// that starts a word right after punctuation gets one too: a letter after a
/// comma, a capital (or a letter of a script without capitals) after the end of
/// a sentence ("for you." + "Cheers."). Never a digit ("3." + "5", "1," + "000")
/// nor a small letter after a full stop ("example." + "com"). A piece without a
/// leading space after a letter continues its word ("Hal" + "lo").
fn tx_gap(window: &str, piece: &str) -> &'static str {
    let Some(first) = piece.trim_start().chars().next() else {
        return "";
    };
    let Some(last) = window.chars().next_back() else {
        return "";
    };
    if last.is_whitespace() || is_cjk(first) || is_cjk(last) {
        return "";
    }
    let lead = piece.starts_with(char::is_whitespace);
    let after_mark = match last {
        ',' | ';' | ':' => first.is_alphabetic(),
        '.' | '!' | '?' | '…' => first.is_alphabetic() && !first.is_lowercase(),
        _ => false,
    };
    if lead || after_mark {
        " "
    } else {
        ""
    }
}

/// Rolling window so streaming partials still match 再見 across chunks.
/// `piece` may start with a space (a new word) or end with one (the next piece
/// is a new word): it is compared and added trimmed, with [`tx_gap`] between,
/// and a trailing space (not after Chinese or Japanese) is left at the end of
/// the window for that next piece. Session windows are fed through
/// [`tx_carry`] instead, so none of them ends with a space.
fn push_tx_window(window: &mut String, piece: &str, cap: usize) {
    let gap = tx_gap(window, piece);
    let trailing = piece.ends_with(char::is_whitespace);
    let piece = piece.trim();
    if piece.is_empty() {
        if trailing && window.chars().next_back().is_some_and(|c| !c.is_whitespace() && !is_cjk(c)) {
            window.push(' ');
        }
        return;
    }
    // A longer piece sent again whole is a re-send. A short one is new words,
    // even when the same: 「掰」+「掰」, 「爸」+「爸」, 「…失礼し」+「ます」.
    if piece.chars().count() >= 4 && window.trim_end().ends_with(piece) {
        return;
    }
    // A cumulative update (longer, holding all so far) replaces the window.
    let held = window.trim_end();
    if piece.len() > held.len() && piece.contains(held) && !held.is_empty() {
        *window = piece.to_string();
        if trailing && !piece.chars().next_back().is_some_and(is_cjk) {
            window.push(' ');
        }
        return;
    }
    window.push_str(gap);
    window.push_str(piece);
    if trailing && !piece.chars().next_back().is_some_and(is_cjk) {
        window.push(' ');
    }
    if window.len() > cap {
        // Byte cap on CJK text: never cut inside a character (a long
        // stall call panicked on `is_char_boundary` here).
        let mut drop = window.len() - cap;
        while !window.is_char_boundary(drop) {
            drop += 1;
        }
        window.drain(..drop);
    }
}

/// A connection on key `at` failed with `why`: the next key to try, at once
/// ([`KeyRing::fail_over`]). `None` when another key would fail the same way,
/// none is left, or less than [`KEY_TRY_MIN`] is left until `by` (the whole
/// attempt's limit; the failed key still rests). The log names the keys by
/// their place, never the key.
fn switch_key(
    keys: &KeyRing,
    at: usize,
    why: &str,
    tried: &mut Tried,
    by: tokio::time::Instant,
    serial: &str,
    phase: &str,
) -> Option<usize> {
    let now = tokio::time::Instant::now();
    let (next, trouble) = keys.fail_over(at, why, tried, now)?;
    if by.saturating_duration_since(now) < KEY_TRY_MIN {
        warn!(
            "Gemini Live key switch skipped serial={serial} phase={phase} from={} why={} — out of time",
            keys.label(at),
            trouble.as_str()
        );
        return None;
    }
    warn!(
        "Gemini Live key switch serial={serial} phase={phase} from={} to={} why={}",
        keys.label(at),
        keys.label(next),
        trouble.as_str()
    );
    Some(next)
}

/// How long one try may take: `per`, cut to what is left until `by` (the whole
/// attempt's limit), never under [`KEY_TRY_MIN`].
fn key_try_limit(by: tokio::time::Instant, per: Duration) -> Duration {
    by.saturating_duration_since(tokio::time::Instant::now())
        .max(KEY_TRY_MIN)
        .min(per)
}

/// The session in use closed or sent an error saying `why`: when that is the
/// key's limit or a refused key, the key rests, so the fresh session that
/// carries the call on goes on the next ready key at once.
fn rest_key_in_use(keys: &KeyRing, why: &str, serial: &str) {
    if let Some(trouble @ (KeyTrouble::Limit | KeyTrouble::Key)) = KeyTrouble::of(why) {
        keys.rest(keys.current(), trouble, tokio::time::Instant::now());
        warn!(
            "Gemini Live key rests serial={serial} key={} why={}",
            keys.label(keys.current()),
            trouble.as_str()
        );
    }
}

fn ws_url(api_key: &str) -> String {
    #[cfg(test)]
    if let Some(base) = replay_tests::TEST_WS_BASE.lock().ok().and_then(|b| b.clone()) {
        return format!("{base}?key={}", urlencoding_key(api_key.trim()));
    }
    format!("{WS_BASE}?key={}", urlencoding_key(api_key.trim()))
}

/// `text` (the error of a connection on `key`) with the key cut out, as
/// written and as the address carries it, before it is logged or passed on.
fn without_key(text: &str, key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        return text.to_string();
    }
    let mut out = text.replace(key, "***");
    let in_url = urlencoding_key(key);
    if in_url != key {
        out = out.replace(&in_url, "***");
    }
    out
}

fn urlencoding_key(k: &str) -> String {
    k.chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => c.to_string(),
            _ => format!("%{:02X}", c as u8),
        })
        .collect()
}

/// The next message of the session: what a hold let go first ([`offer_hold`]).
async fn next_message(stream: &mut LiveStream, let_go: &mut std::collections::VecDeque<String>) -> Option<Result<WsMessage, tokio_tungstenite::tungstenite::Error>> {
    match let_go.pop_front() {
        Some(t) => Some(Ok(WsMessage::text(t))),
        None => stream.next().await,
    }
}

fn text_from_ws(msg: WsMessage) -> Option<String> {
    match msg {
        WsMessage::Text(t) => Some(t.to_string()),
        WsMessage::Binary(b) => String::from_utf8(b.to_vec()).ok(),
        _ => None,
    }
}

fn pcm_rms_s16le(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut acc = 0f64;
    for i in 0..n {
        let s = i16::from_le_bytes([pcm[2 * i], pcm[2 * i + 1]]) as f64;
        acc += s * s;
    }
    (acc / n as f64).sqrt() as f32
}

/// Advance local VAD on one uplink frame.
///
/// Before `activity_open`, sub-threshold frames do not instantly zero `voiced_ms`
/// (quiet PSTN RMS dips would never reach `LOCAL_MIN_VOICE_MS`). Only a run of
/// `LOCAL_PRE_ACTIVITY_HANGOVER_MS` continuous sub-threshold silence resets it.
fn tick_local_vad(
    is_voice: bool,
    activity_open: bool,
    frame_ms: u32,
    voiced_ms: &mut u32,
    silence_ms: &mut u32,
) {
    if is_voice {
        *voiced_ms = voiced_ms.saturating_add(frame_ms);
        *silence_ms = 0;
        return;
    }
    *silence_ms = silence_ms.saturating_add(frame_ms);
    if !activity_open && *silence_ms >= LOCAL_PRE_ACTIVITY_HANGOVER_MS {
        *voiced_ms = 0;
    }
}

/// Setup `realtimeInputConfig`. Server VAD: the caller's line streams
/// continuously and Gemini decides when the turn ends. Otherwise the local VAD
/// below sends activityStart/End (cloud VAD used to wait too long or need a
/// second phrase on quiet PSTN audio with the older Live models).
fn realtime_input_config(server_vad: bool, silence_ms: u32) -> Value {
    let detection = if server_vad {
        json!({ "disabled": false, "silenceDurationMs": silence_ms })
    } else {
        json!({ "disabled": true })
    };
    json!({
        "automaticActivityDetection": detection,
        "activityHandling": "START_OF_ACTIVITY_INTERRUPTS",
        "turnCoverage": "TURN_INCLUDES_ONLY_ACTIVITY"
    })
}

/// Open caller turn is over: the usual pause after a phrase, or a longer one
/// after a lone short word (see `LOCAL_SHORT_TURN_EOU_SILENCE_MS`).
fn local_turn_complete(voiced_ms: u32, silence_ms: u32) -> bool {
    (voiced_ms >= LOCAL_MIN_TURN_VOICE_MS && silence_ms >= LOCAL_EOU_SILENCE_MS)
        || (voiced_ms >= LOCAL_MIN_VOICE_MS && silence_ms >= LOCAL_SHORT_TURN_EOU_SILENCE_MS)
}

/// AGC quiet VoLTE frames so Gemini ASR gets usable level (no soft/muffled uplink).
fn agc_uplink_frame(pcm: &[u8]) -> Vec<u8> {
    let rms = pcm_rms_s16le(pcm);
    if rms < 40.0 || rms > 12_000.0 {
        return pcm.to_vec();
    }
    let gain = (UPLINK_TARGET_RMS / rms).clamp(1.0, UPLINK_GAIN_MAX);
    if gain < 1.12 {
        return pcm.to_vec();
    }
    let mut out = pcm.to_vec();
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
    out
}

/// Mild peak lift on Gemini → phone downlink (24 kHz resample path often soft).
fn boost_downlink_for_phone(pcm: &[u8]) -> Vec<u8> {
    let rms = pcm_rms_s16le(pcm);
    if rms < 80.0 || rms > 9000.0 {
        return pcm.to_vec();
    }
    let gain = (5200.0 / rms).clamp(1.0, 3.5);
    if gain < 1.08 {
        return pcm.to_vec();
    }
    let mut out = pcm.to_vec();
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
    out
}

/// Run one Live session until cancel, goodbye, timeout, or WS close.
///
/// - `uplink_rx`: phone PCM s16le mono @ `phone_sr` (usually 16000)
/// - `api_keys`: the main key, then the backup keys ([`KeyRing`]). A key whose
///   limit is reached or that fails is set aside for a while and the session
///   goes on at once on the next ready one, at the start and on every fresh
///   session; only when none is left does it end as with one key.
/// - `on_downlink`: play PCM to phone (already at `phone_sr`)
/// - `transcript_out`: optional shared buffer for input/output transcription (for the notification)
/// - `audio_open`: **false** during ConnectAtAnswer warm-up; set true on UnmuteAfterGreet
///   so greet WAV can finish before any Gemini speech hits telephony. Greets kick is held
///   until this flips. Wall-clock talk timers start after unmute.
/// - `setup_ready`: set true when WS setupComplete (or first server audio during warm).
/// - `voice_name`: prebuilt voice (Aoede/Kore/…); empty → default.
/// - `goodbye_hangup_delay_ms`: after player drain + idle, wait before clone WAV (default 2000).
/// - `force_hangup`: set true only after the current turn has fully played so agent
///   can WS-hangup while Live session is still tearing down (cancel-race safe).
/// - `delivered_bytes`: successful Gemini PCM bytes written into the phone media WS.
/// - `play_head`: paced player occupancy; hangup WAV is gated on drain, not STT.
/// - `persona_max_secs`: persona-mode cap on a normal call's AI talk (setting
///   `persona_normal_max_min`); a call judged sales / scam switches to `StallCfg::max_secs`.
/// - `server_vad`: Gemini decides when the caller's turn ends (setting
///   `gemini_server_vad`); false = local activityStart/End.
/// - `barge_in`: set by the call's echo check (echo-free line + setting
///   `gemini_barge_in`): the caller is heard while the AI talks and cutting in
///   stops our playback.
/// - `thinking_level`: setting `gemini_thinking_level`, sent only to models that
///   need it (see [`live_thinking_level`]).
/// - `intl_caller`: asked at pickup whether this call opens with the carrier's
///   international-call warning — persona mode then holds the opening for it (see
///   [`INTL_OPENING_HOLD`]). Asked at pickup, not at setup: a ring prewarm starts
///   before the phone knows which SIM the call came in on.
/// - `lang_plan`: the call's languages ([`call_lang_plan`]). Persona mode with an
///   opening language: the opening line is said in it. Every call's system prompt
///   (the stall session's too) gets the note to answer in the caller's language
///   ([`session_prompt`]). Its speech-to-text hints go into the setup for the
///   caller's side; the AI's side gets the opening and the setting's language.
///
/// On success, returns why the session ended so the agent can play goodbye WAV.
pub async fn run_session(
    api_keys: &[String],
    model: &str,
    system_prompt: &str,
    phone_sr: u32,
    mut uplink_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    mut on_downlink: impl FnMut(Vec<u8>) + Send,
    cancel: Arc<AtomicBool>,
    serial: &str,
    transcript_out: Option<Arc<std::sync::Mutex<String>>>,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
    setup_ready: Arc<AtomicBool>,
    voice_name: &str,
    goodbye_hangup_delay_ms: u64,
    force_hangup: Option<Arc<AtomicBool>>,
    delivered_bytes: Arc<AtomicU64>,
    play_head: Arc<DownlinkPlayHead>,
    persona: bool,
    persona_max_secs: u64,
    stall: Option<StallCfg>,
    server_vad: bool,
    barge_in: Arc<AtomicBool>,
    thinking_level: &str,
    intl_caller: IntlPromptCheck,
    appointments: Option<crate::appointments::ApptSession>,
    lang_plan: CallLangPlan,
    callback: bool,
    errand: Option<Arc<crate::errands::CallHooks>>,
    user_prompt_chars: usize,
    reply_metrics: Arc<crate::TrtcTalkMetrics>,
) -> Result<SessionEndReason> {
    // The phone's live screens (built-in Bageo only): this call's words, and
    // when the AI's voice goes out.
    crate::live_feed::bind_words(serial, &transcript_out);
    let live_serial = serial.to_string();
    let mut on_downlink = move |pcm: Vec<u8>| {
        crate::live_feed::ai_audio(&live_serial, pcm.len(), phone_sr);
        on_downlink(pcm)
    };
    let outbound = Outbound::of(callback, errand.is_some());
    let vad_silence_ms = if outbound == Outbound::Errand { ERRAND_VAD_SILENCE_MS } else { SERVER_VAD_SILENCE_MS };
    let errand_as_owner = errand.as_ref().is_some_and(|e| e.as_owner());
    let errand_spoken = errand.as_ref().and_then(|h| h.spoken());
    let errand_lang = errand.as_ref().map(|h| h.script_lang()).unwrap_or_else(crate::locale::current);
    // A universal errand (plan of 2026-12-21 §4.3): check_proposal, its voicemail
    // permission at the gate. Read once: the call keeps what it started with.
    let errand_brief = errand.as_ref().and_then(|h| h.brief());
    // A late or incomplete media hello must not change the language of an
    // already written script. Older hooks can still use the media plan.
    let lang_plan = errand.as_ref().and_then(|h| h.script_plan.clone()).unwrap_or(lang_plan);
    // The owner chose Cantonese: an errand's script says so itself; a call that
    // came in and a call-back get the note ([`with_cantonese_note`]).
    let cantonese = lang_plan.cantonese || errand_spoken.is_some();
    let opening_lang = lang_plan.opening.filter(|_| persona);
    // Every mid-call note names the call's language, with its spoken variety's
    // way into it; an errand's notes stay as they are.
    let call_dialect = lang_plan.dialect.filter(|_| errand.is_none());
    // The language the call's prompts are written in, and — a persona call that
    // came in — what they are scoped to: the SIM's region, decided before pickup
    // (a table lookup; the ring prewarm has it too). Mid-call reminders on a
    // call that came in are written in it; a call the phone dials keeps the
    // setting's words and an English note, the language of its script.
    let prompt_lang = lang_plan.prompt_lang.unwrap_or_else(crate::locale::current);
    let kick_lang = kick_body_lang(outbound, prompt_lang);
    let note_lang = note_pack_lang(outbound, prompt_lang);
    // The note that the call's language changed: an errand's in English, the
    // language its script is written in.
    let switch_note_lang = if errand.is_some() { note_lang } else { prompt_lang };
    let call_region = lang_plan.region;
    let in_spoken_language =
        move |payload: String, spoken: Option<crate::lang_lock::Spoken>| in_spoken_language(payload, spoken, call_dialect, note_lang, cantonese, call_region);
    // The talk style and the local ways: built-in prompt only (Active::talk_style).
    let active = crate::locale::active();
    // Answering as the owner's assistant: as the call began, for its notes too.
    let owner_note_assistant = active.assistant;
    let scope = (persona && outbound == Outbound::Incoming).then(|| crate::prompts::Scope {
        region: lang_plan.region,
        carrier_note: carrier_note_due(&lang_plan, crate::locale::current() == crate::locale::Lang::ZhTw),
        style: active.talk_style.map(|level| crate::prompts::StyleSel { level, assistant: active.assistant }),
        stall: false,
        owner: active.caller_owner(prompt_lang),
        dialect: lang_plan.dialect,
    });
    let scoped = |p: &str| -> String {
        match scope {
            Some(s) => crate::prompts::scope_to_region(p, prompt_lang, s),
            None => p.to_string(),
        }
    };
    let scope_region = scope.and_then(|s| s.region);
    let prompt_log = PromptLog::new(&lang_plan, prompt_lang, scope_region, user_prompt_chars);
    let stall = stall.filter(|_| persona).map(|mut c| {
        // Stalling keeps the local rules and swaps the talk style for the
        // region's stalling snags.
        let p = session_prompt(c.system_prompt.as_str(), outbound, errand_spoken);
        let p = match scope {
            Some(s) => crate::prompts::scope_to_region(&p, prompt_lang, crate::prompts::Scope { stall: true, style: None, ..s }),
            None => p,
        };
        c.system_prompt = with_cantonese_note(&p, cantonese, outbound, prompt_lang);
        c
    });
    // Appointments: persona calls only (setting `appointment_mode`).
    let mut appt = appointments.filter(|_| persona);
    let mut keys = KeyRing::new(api_keys);
    if keys.is_empty() {
        bail!("empty Gemini API key");
    }
    let model = {
        let m = model.trim();
        if m.is_empty() {
            DEFAULT_MODEL
        } else {
            m
        }
    };
    let model_path = if model.starts_with("models/") {
        model.to_string()
    } else {
        format!("models/{model}")
    };
    // The key this connection tries, and those tried since the last that worked.
    let mut key_at = keys.start_at(tokio::time::Instant::now());
    let mut keys_tried = Tried::default();
    info!(
        "Gemini Live connecting serial={serial} model={model_path} phone_sr={phone_sr} key={} key_len={}",
        keys.label(key_at),
        keys.key(key_at).len()
    );

    if cancel.load(Ordering::Relaxed) {
        return Ok(SessionEndReason::Cancelled);
    }

    let voice = {
        let v = voice_name.trim();
        if v.is_empty() {
            default_voice_name()
        } else {
            v
        }
    };
    // Persona: the hangup timer of the call's region — the SIM's country, then the
    // call's language ([`crate::closing::hangup_timer`]); the owner's setting wins.
    let call_lang = lang_plan
        .opening
        .or(lang_plan.prompt_lang)
        .unwrap_or_else(crate::locale::current)
        .code();
    // The closing goes by the language the call is held in
    // ([`crate::closing::closing_lang`]): the opening's, or the local way it opened
    // (Italy, Thailand…), then what the caller is heard to speak — not the owner's
    // setting for a call held in another language.
    let closing_lang_opened = lang_plan
        .opening
        .map(|l| l.code())
        .or(lang_plan.local_hello.as_ref().filter(|_| persona).and_then(|h| crate::locale::Lang::parse_any(&h.code)).map(|l| l.code()))
        .unwrap_or(call_lang);
    // AI errands keep the old timer (the regional one is for answered calls).
    let mut hangup_timer = (persona && errand.is_none()).then(|| {
        crate::closing::hangup_timer(goodbye_hangup_delay_ms, crate::call_sim_country(serial).as_deref(), closing_lang_opened)
    });
    let mut hangup_delay_ms = hangup_timer
        .as_ref()
        .map_or_else(|| goodbye_hangup_delay_ms.clamp(200, 15_000), |t| t.ms);
    // The stored prompt stays as it is; appointments add their part after it
    // (with the current local time), and the tools.
    // The older flow (Traditional Chinese only, an answered call) gets no region
    // part; in another place than Taiwan its Taiwan wording goes and the
    // region's identity line goes in front.
    let legacy_region = lang_plan.region.filter(|_| !persona && outbound == Outbound::Incoming);
    let base_prompt = match scope {
        Some(_) => scoped(&session_prompt(system_prompt, outbound, errand_spoken)),
        None => crate::prompts::scope_plain(&session_prompt(system_prompt, outbound, errand_spoken), prompt_lang, legacy_region),
    };
    let base_prompt = with_cantonese_note(&base_prompt, cantonese, outbound, prompt_lang);
    // An answered persona call: the AI may end it itself (end_call) and is told
    // how to pick up and close; never an errand or a call-back.
    let fam = live_family(model);
    let explicit_blocking = fam.explicit_blocking();
    let end_call_on = persona && outbound == Outbound::Incoming && !END_CALL_REFUSED[fam.idx()].load(Ordering::Relaxed);
    let mut base_prompt = if end_call_on {
        format!("{base_prompt}{}", crate::prompts::pack(prompt_lang).end_call_note)
    } else {
        base_prompt
    };
    let prompt_made = appt_now(appt.as_ref());
    // With appointments their part has the date ([`crate::appointments::ApptSession::opening`]).
    if persona && outbound == Outbound::Incoming && appt.is_none() {
        base_prompt.push_str(&crate::appointments::date_line(prompt_made.naive_local()));
        base_prompt.push_str(&crate::spoken_clock::note(prompt_lang));
    }
    let system_prompt = call_system_prompt(&base_prompt, appt.as_ref(), prompt_made, false);
    let thinking = live_thinking_level(model, thinking_level);
    // Low-latency turn-taking: high EOU sensitivity + short silence.
    let build_setup = |non_blocking: bool, end_call: bool| -> Value {
        let mut setup = json!({
            "setup": {
                "model": model_path,
                "generationConfig": {
                    "responseModalities": ["AUDIO"],
                    "speechConfig": {
                        "voiceConfig": {
                            "prebuiltVoiceConfig": {
                                "voiceName": voice
                            }
                        }
                    }
                },
                "systemInstruction": {
                    "parts": [{ "text": system_prompt.as_str() }]
                },
                // Capture speech-to-text for the post-call summary. Language hints:
                // auto-detect read a short Chinese "hello?" as German / Hindi / Korean,
                // and stall / carrier-prompt / bye detection all read this STT; a caller
                // from abroad gets their own language first (or auto-detect).
                // An appointment's call-back: no vocabulary for its callee (Outbound::other_side_stt).
                "inputAudioTranscription": with_cantonese_stt(outbound.other_side_stt_in(
                    lang_plan.caller_stt.as_deref(),
                    lang_plan.opening,
                    lang_plan.caller_other_stt,
                    lang_plan.region,
                    &crate::locale::active(),
                ), cantonese),
                "outputAudioTranscription": with_cantonese_stt(stt_ai_config_in(lang_plan.region, opening_lang, lang_plan.caller_other_stt), cantonese),
                "realtimeInputConfig": realtime_input_config(server_vad, vad_silence_ms)
            }
        });
        if let Some(level) = thinking {
            tools::set_thinking(&mut setup, Some(level));
        }
        with_call_tools(&mut setup, appt.as_ref(), non_blocking, explicit_blocking);
        if end_call {
            crate::end_call::add_to_setup(&mut setup, non_blocking, explicit_blocking);
        }
        if errand.is_some() {
            with_errand_tools(&mut setup, explicit_blocking, errand_as_owner);
            if let Some(b) = &errand_brief {
                crate::errands::name_allowed_actions(&mut setup, &b.outbound_context().allowed_actions);
                if b.visit.is_some() && !crate::errands::universal::ai_may_decide() {
                    crate::errands::hand_over_what_is_added(&mut setup);
                }
            }
        }
        setup
    };
    // Appointments: propose_appointment goes NON_BLOCKING unless the API refused
    // that before; a setup that fails with it is sent once more without it.
    // end_call too goes NON_BLOCKING (its closing line is not held up), and
    // without end_call when a setup with it is refused.
    let mut non_blocking = (appt.is_some() || end_call_on) && !NON_BLOCKING_REFUSED[fam.idx()].load(Ordering::Relaxed);
    let mut end_call_tool = end_call_on;
    let mut debug_raw_left = debug_raw_budget();
    // Every key tried takes no longer, together, than one key could.
    let open_by = tokio::time::Instant::now() + OPEN_KEYS_BUDGET;
    // The part of the day the model was last told.
    let mut hour_told;
    let (mut sink, mut stream, mut setup, mut conn_opened_at, setup_ok) = 'connect: loop {
        let connect_fut = tokio_tungstenite::connect_async(ws_url(keys.key(key_at)));
        let connect_limit = key_try_limit(open_by, CONNECT_TIMEOUT);
        let (ws, resp) = match tokio::time::timeout(connect_limit, connect_fut).await {
            Ok(Ok(x)) => x,
            Ok(Err(e)) => {
                let why = without_key(&format!("gemini live ws connect: {e:#}"), keys.key(key_at));
                if let Some(next) = switch_key(
                    &keys,
                    key_at,
                    &why,
                    &mut keys_tried,
                    open_by,
                    serial,
                    "connect",
                ) {
                    key_at = next;
                    continue 'connect;
                }
                bail!("{why}")
            }
            Err(_) => {
                let why = format!(
                    "gemini live ws connect timeout after {}s",
                    connect_limit.as_secs()
                );
                if let Some(next) = switch_key(
                    &keys,
                    key_at,
                    &why,
                    &mut keys_tried,
                    open_by,
                    serial,
                    "connect",
                ) {
                    key_at = next;
                    continue 'connect;
                }
                bail!("{why}")
            }
        };
        info!(
            "Gemini Live ws open serial={serial} status={:?} (ConnectAtAnswer / cold)",
            resp.status()
        );
        let (mut sink, mut stream) = ws.split();
        let setup = build_setup(non_blocking, end_call_tool);
        hour_told = hour::now_part(errand.as_deref());
        // Same setup for every call (stalling included): long calls rotate to a fresh
        // session every ~8 min instead (rotation setups add `historyConfig`).
        if let Err(e) = send_text_before_deadline(
            &mut sink,
            hour::with_part(&setup, hour_told, switch_note_lang).to_string(),
            tokio::time::Instant::now() + key_try_limit(open_by, SETUP_SEND_TIMEOUT),
            "gemini setup send",
        )
        .await
        {
            // The line, not the key: one more key may still carry the call.
            let why = format!("gemini live ws error on setup send: {e:#}");
            if let Some(next) = switch_key(
                &keys,
                key_at,
                &why,
                &mut keys_tried,
                open_by,
                serial,
                "setup_send",
            ) {
                key_at = next;
                continue 'connect;
            }
            bail!("{why}");
        }
        info!(
            "Gemini Live setup sent serial={serial} voice={voice} stall={} max_s={} server_vad={server_vad} thinking={} appointments={} non_blocking={non_blocking} end_call={end_call_tool}",
            stall.is_some(),
            if persona { persona_max_secs } else { LIVE_MAX_SECS },
            thinking.unwrap_or("-"),
            appt.as_ref().map_or("off", |a| a.mode.as_str())
        );
        prompt_log.log(system_prompt.chars().count(), false);
        let conn_opened_at = tokio::time::Instant::now();

        let setup_deadline = tokio::time::Instant::now() + key_try_limit(open_by, SETUP_TIMEOUT);
        let mut setup_ok = false;
        let mut failed: Option<String> = None;
        while tokio::time::Instant::now() < setup_deadline {
            if cancel.load(Ordering::Relaxed) {
                info!("Gemini Live setup aborted (hangup) serial={serial}");
                let _ = sink.close().await;
                return Ok(SessionEndReason::Cancelled);
            }
            match tokio::time::timeout(Duration::from_millis(100), stream.next()).await {
                Ok(Some(Ok(msg))) => {
                    if let WsMessage::Close(frame) = &msg {
                        failed = Some(format!("gemini ws closed before setup: {frame:?}"));
                        break;
                    }
                    if let Some(t) = text_from_ws(msg) {
                        if t.contains("setupComplete") || t.contains("setup_complete") {
                            setup_ok = true;
                            note_live_model_effective(&model_path);
                            info!("Gemini Live setupComplete serial={serial}");
                            break;
                        }
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            if let Some(err) = v.get("error") {
                                failed = Some(format!("gemini setup error: {err}"));
                                break;
                            }
                            append_transcriptions(&v, &transcript_out);
                            // Never forward model audio during setup / pre-unmute warm.
                            let mut discard = |_: Vec<u8>| {};
                            if handle_server_msg(&v, phone_sr, &mut discard) > 0 {
                                setup_ok = true;
                                info!("Gemini Live setup voice marker serial={serial} (discarded; mute until UnmuteAfterGreet)");
                                break;
                            }
                        }
                    }
                }
                Ok(Some(Err(e))) => {
                    failed = Some(format!("gemini ws error during setup: {e}"));
                    break;
                }
                Ok(None) => {
                    failed = Some("gemini ws closed (none) before setup".to_string());
                    break;
                }
                Err(_) => continue,
            }
        }
        if let Some(why) = failed {
            // The model itself is not there: no function declaration is to blame, and
            // the caller may try the call on another model (per_call_fallback_model).
            if model_gone(&why) {
                bail!("gemini model unavailable: {why}");
            }
            // Only a failure naming the declarations is sent again here, without
            // them; a limit, a bad key or a dropped line would fail the same way
            // on this key, so the next ready key is tried at once.
            if !setup_retry_without_declarations(&why) {
                if let Some(next) = switch_key(
                    &keys,
                    key_at,
                    &why,
                    &mut keys_tried,
                    open_by,
                    serial,
                    "setup",
                ) {
                    key_at = next;
                    continue 'connect;
                }
                bail!("{why}");
            }
            if non_blocking {
                // Maybe the model / API does not take NON_BLOCKING: the old way once
                // more (propose_appointment blocking, its answer still silent).
                note_declaration_refused(&NON_BLOCKING_REFUSED, fam, &why);
                warn!(
                    "Gemini Live setup with a NON_BLOCKING function failed serial={serial} ({why}) — sending it again without"
                );
                non_blocking = false;
                continue 'connect;
            }
            if end_call_tool {
                // The API may not take end_call at all: once more without it.
                note_declaration_refused(&END_CALL_REFUSED, fam, &why);
                warn!(
                    "Gemini Live setup with end_call failed serial={serial} ({why}) — sending it again without"
                );
                end_call_tool = false;
                continue 'connect;
            }
            bail!("{why}");
        }
        break 'connect (sink, stream, setup, conn_opened_at, setup_ok);
    };
    keys.settle(key_at);
    if !setup_ok {
        warn!("Gemini Live no setupComplete yet serial={serial} — warm hold still; setup_ready left false until later msg");
    } else {
        setup_ready.store(true, Ordering::Relaxed);
    }

    // Greets kick payload: warm pre-gen buffers audio; cold path kicks after open.
    // Persona folds the desk note into the prompt softly (no forced first line).
    let owner_status = if persona {
        String::new()
    } else {
        extract_owner_status(&system_prompt)
    };
    // An AI call-back (`callback`): the phone dialed, so the line rings first
    // and nobody is there to greet; the model speaks once the callee has
    // spoken, and no opening is asked for.
    let greets_kick_text = kick::choose_greets_kick(
        errand.is_some(),
        callback,
        persona,
        opening_lang,
        lang_plan.sim_local,
        lang_plan.cantonese,
        lang_plan.local_hello.as_ref(),
        || intl_caller(),
        prompt_lang,
        scope_region,
        &owner_status,
        legacy_region,
    );
    info!(
        "Gemini Live greets kick ready serial={serial} persona={persona} owner_status_chars={} opening_lang={}",
        owner_status.chars().count(),
        if cantonese {
            CANTONESE_STT
        } else {
            opening_lang
                .map(|l| l.code())
                .or(lang_plan.local_hello.as_ref().filter(|_| persona).map(|h| h.code.as_str()))
                .unwrap_or("-")
        }
    );
    // 20s of this phone's rate, mono s16le, held until UnmuteAfterGreet.
    // The bytes stored are already at `phone_sr`, so a 48 kHz phone is 20s too.
    let prebuf_cap = (phone_sr as usize).saturating_mul(2).saturating_mul(20);
    let mut greets_kicked = callback;
    let mut prebuf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut prebuf_chunks: u64 = 0;
    let mut prebuf_flushed_bytes: u64 = 0;
    // Warm opening answered with text only (no audio): re-kicks so far, and
    // whether they ran out before the dialogue opened.
    let mut warm_rekicks: u32 = 0;
    let mut warm_text_only = false;
    // The held opening's turn ended while it rang: the first turn after pickup
    // is a new one (its audio is counted from there).
    let mut warm_opening_done = false;
    // Transcript length before the held opening (cut back if it is never played).
    let mut opening_mark: Option<usize> = None;
    // Set when an international hold ends on line voice (the carrier's prompt).
    let mut carrier_prompt_until: Option<tokio::time::Instant> = None;
    // How long the warning of the SIM's carrier lasts and the quiet that ends it.
    let carrier_timing = carrier_prompt_timing(lang_plan.sim_country.as_deref());

    // ConnectAtAnswer warmhold: generate first AI turn *silently* while period WAV plays.
    // Buffer model audio here; flush to telephony only when audio_open (UnmuteAfterGreet).
    if !audio_open.load(Ordering::Relaxed) {
        info!(
            "Gemini Live ConnectAtAnswer warmhold serial={serial} (pre-gen greets muted until UnmuteAfterGreet)"
        );
        // Only the opening turn lands in the transcript while held (no caller audio
        // goes up yet), so a text-only opening can be cut back to here.
        let warm_transcript_mark = transcript_out
            .as_ref()
            .and_then(|b| b.lock().ok().map(|g| g.len()))
            .unwrap_or(0);
        opening_mark = Some(warm_transcript_mark);
        // Where the current turn's words start in the transcript and how much
        // audio was held before it: a later turn that adds no audio is cut back.
        let mut warm_turn_mark = warm_transcript_mark;
        let mut warm_turn_prebuf = 0usize;
        // The held opening's words, on a call that opens in another language than
        // English; None once it was asked for again ([`kick::opening_slips`]).
        let mut warm_said = (!callback && opening_lang.unwrap_or(prompt_lang) != crate::locale::Lang::En && lang_plan.local_hello.is_none())
            .then(String::new);
        let mut warm_drop = kick::WarmDrop::default();
        if !greets_kicked && setup_ready.load(Ordering::Relaxed) {
            if send_kick(
                &mut sink,
                greets_kick_text.clone(),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini warm greets kick send",
            )
            .await
            .is_ok()
            {
                greets_kicked = true;
                info!("Gemini Live warm greets kick sent serial={serial} (buffered until unmute)");
            }
        }
        while !audio_open.load(Ordering::Relaxed) {
            if cancel.load(Ordering::Relaxed) {
                info!("Gemini Live warmhold cancelled serial={serial}");
                let _ = sink.close().await;
                return Ok(SessionEndReason::Cancelled);
            }
            // Drop any buffered uplink frames (should be empty while phase != LiveAi).
            while uplink_rx.try_recv().is_ok() {}
            match tokio::time::timeout(Duration::from_millis(40), stream.next()).await {
                Ok(Some(Ok(msg))) => {
                    if matches!(msg, WsMessage::Close(_)) {
                        bail!("gemini ws closed during warmhold");
                    }
                    if let Some(t) = text_from_ws(msg) {
                        if t.contains("setupComplete") || t.contains("setup_complete") {
                            if !setup_ready.load(Ordering::Relaxed) {
                                setup_ready.store(true, Ordering::Relaxed);
                                note_live_model_effective(&model_path);
                                info!(
                                    "Gemini Live setupComplete (during warmhold) serial={serial}"
                                );
                            }
                            if !greets_kicked {
                                if send_kick(
                                    &mut sink,
                                    greets_kick_text.clone(),
                                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                    "gemini warm greets kick after setup send",
                                )
                                .await
                                .is_ok()
                                {
                                    greets_kicked = true;
                                    info!(
                                        "Gemini Live warm greets kick sent serial={serial} (after setupComplete)"
                                    );
                                }
                            }
                            continue;
                        }
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            if debug_raw_left > 0 {
                                debug_raw_left -= 1;
                                info!(
                                    "Gemini Live raw serial={serial} phase=warm msg={}",
                                    redact_long_strings(&v)
                                );
                            }
                            if let Some(err) = v.get("error") {
                                bail!("gemini warmhold error: {err}");
                            }
                            let ended = |p: &str| v.pointer(p).and_then(Value::as_bool) == Some(true);
                            let said_now = output_transcription_text(&v);
                            if warm_drop.drops(
                                server_msg_has_audio(&v) || said_now.is_some(),
                                ended("/serverContent/interrupted"),
                                ended("/serverContent/turnComplete"),
                            ) {
                                continue;
                            }
                            // "Halo? Let's hear it.", "Yes, I can hear you.": nobody has
                            // heard it yet, so it is asked for again while the phone
                            // rings. Once.
                            if let (Some(all), Some(now)) = (warm_said.as_mut(), said_now) {
                                all.push_str(now);
                                if kick::opening_slips(all) {
                                    let dropped = warm_said.take().unwrap_or_default();
                                    let note = crate::prompts::opening_redo_note(prompt_lang, opening_lang.unwrap_or(prompt_lang), cantonese);
                                    let again = send_kick(
                                        &mut sink,
                                        crate::prompts::client_turn(&note),
                                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                        "gemini warm opening language re-kick send",
                                    )
                                    .await;
                                    match again {
                                        Ok(()) => {
                                            truncate_transcript(&transcript_out, warm_transcript_mark);
                                            prebuf.clear();
                                            prebuf_chunks = 0;
                                            (warm_opening_done, warm_turn_mark, warm_turn_prebuf) = (false, warm_transcript_mark, 0);
                                            warm_drop.begin();
                                            info!(
                                                "Gemini Live warm opening in English or as if answering serial={serial} out_stt={:?} — asked for again before pickup",
                                                Said(&dropped)
                                            );
                                            continue;
                                        }
                                        Err(e) => warn!("Gemini Live warm opening language re-kick failed serial={serial}: {e:#}"),
                                    }
                                }
                            }
                            // The held opening is the first audio played once the call opens.
                            if prebuf.is_empty() && server_msg_has_audio(&v) {
                                play_head.mark_reply(crate::said_at::ai_reply(serial, &transcript_out));
                            }
                            append_transcriptions(&v, &transcript_out);
                            let mut capture = |pcm: Vec<u8>| {
                                if pcm.is_empty() {
                                    return;
                                }
                                if prebuf.len() >= prebuf_cap {
                                    return;
                                }
                                let room = prebuf_cap.saturating_sub(prebuf.len());
                                let take = pcm.len().min(room);
                                prebuf.extend_from_slice(&pcm[..take]);
                                prebuf_chunks = prebuf_chunks.saturating_add(1);
                            };
                            let _ = handle_server_msg(&v, phone_sr, &mut capture);
                            let warm_turn_done = v
                                .pointer("/serverContent/turnComplete")
                                .and_then(|x| x.as_bool())
                                == Some(true);
                            // A turn after the held opening that brought no audio (the
                            // model went on in text only while it rang): never heard, so
                            // not written down either.
                            if warm_turn_done && !prebuf.is_empty() && prebuf.len() == warm_turn_prebuf {
                                let dropped = truncate_transcript(&transcript_out, warm_turn_mark);
                                if !dropped.is_empty() {
                                    warn!(
                                        "Gemini Live warm turn without audio serial={serial} out_stt={dropped:?} — left out of the transcript",
                                        dropped = Said(&dropped)
                                    );
                                }
                            }
                            // Opening answered with text only (in one run, 4 of 6
                            // openings): ask again now, while the phone still rings,
                            // instead of after pickup. The unheard line leaves the transcript.
                            if greets_kicked
                                && !callback
                                && prebuf.is_empty()
                                && v.pointer("/serverContent/turnComplete")
                                    .and_then(|x| x.as_bool())
                                    == Some(true)
                            {
                                let dropped = truncate_transcript(&transcript_out, warm_transcript_mark);
                                if warm_rekicks < WARM_TEXT_ONLY_REKICKS {
                                    warm_rekicks += 1;
                                    match send_kick(
                                        &mut sink,
                                        greets_kick_text.clone(),
                                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                        "gemini warm text-only re-kick send",
                                    )
                                    .await
                                    {
                                        Ok(()) => warn!(
                                            "Gemini Live warm opening text-only (0 audio) serial={serial} out_stt={dropped:?} — re-kick n={warm_rekicks} before pickup",
                                            dropped = Said(&dropped)
                                        ),
                                        Err(e) => warn!(
                                            "Gemini Live warm text-only re-kick failed serial={serial}: {e:#}"
                                        ),
                                    }
                                } else if !warm_text_only {
                                    warm_text_only = true;
                                    warn!(
                                        "Gemini Live warm opening text-only {warm_rekicks}x serial={serial} out_stt={dropped:?} — kick again when the dialogue opens",
                                        dropped = Said(&dropped)
                                    );
                                }
                            }
                            if warm_turn_done {
                                warm_opening_done |= !prebuf.is_empty();
                                warm_turn_mark = transcript_out
                                    .as_ref()
                                    .and_then(|b| b.lock().ok().map(|g| g.len()))
                                    .unwrap_or(0);
                                warm_turn_prebuf = prebuf.len();
                            }
                        }
                    }
                }
                Ok(Some(Err(e))) => bail!("gemini ws error during warmhold: {e}"),
                Ok(None) => bail!("gemini ws closed (none) during warmhold"),
                Err(_) => {
                    if !greets_kicked && setup_ready.load(Ordering::Relaxed) {
                        if send_kick(
                            &mut sink,
                            greets_kick_text.clone(),
                            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                            "gemini warm greets kick ready send",
                        )
                        .await
                        .is_ok()
                        {
                            greets_kicked = true;
                            info!(
                                "Gemini Live warm greets kick sent serial={serial} (setup already ready)"
                            );
                        }
                    }
                }
            }
        }
        info!(
            "Gemini Live UnmuteAfterGreet serial={serial} — dialogue open prebuf_bytes={} chunks={} warm_rekicks={warm_rekicks}",
            prebuf.len(),
            prebuf_chunks
        );
        if prebuf.is_empty() && warm_text_only {
            // Every held opening came back text-only: kick right away below (the
            // live loop then re-kicks / opens a fresh session if it repeats).
            greets_kicked = false;
        }
    } else if !setup_ready.load(Ordering::Relaxed) {
        // Cold path: open immediately after setup attempt; allow dialogue if WS is up.
        setup_ready.store(true, Ordering::Relaxed);
    }
    // International call (asked now, at unmute: a ring prewarm starts before the
    // phone knows which SIM the call came in on): whatever the model says first —
    // the opening prepared while it rang, or the one it says now — waits for the
    // carrier's warning (see IntlGate).
    // A call-back dials out: no carrier prompt comes, and the callee's first
    // words must not be taken for one.
    let intl_call = persona && !callback && intl_caller();
    let mut intl_gate = intl_gate_at_unmute(persona, intl_call, tokio::time::Instant::now());
    if intl_gate != IntlGate::Open {
        if opening_mark.is_none() {
            opening_mark = transcript_out
                .as_ref()
                .and_then(|b| b.lock().ok().map(|g| g.len()));
        }
        info!(
            "Gemini Live intl caller serial={serial} — first AI audio held up to {}ms for the carrier's international-call prompt (prebuf_bytes={})",
            INTL_OPENING_HOLD.as_millis(),
            prebuf.len()
        );
    } else if callback {
        // A call-back: nothing the model said before pickup is for anyone.
        prebuf.clear();
        prebuf_chunks = 0;
    } else if !prebuf.is_empty() {
        // Flush held first-turn audio immediately (caller already heard full IVR greet).
        prebuf_flushed_bytes = prebuf.len() as u64;
        on_downlink(std::mem::take(&mut prebuf));
        info!(
            "Gemini Live prebuf flush serial={serial} chunks={} (first AI without re-RTT)",
            prebuf_chunks
        );
    }

    // Start at the actual unmute, even if a warm kick send was already stalled
    // (an international opening hold restarts it when the hold ends).
    let mut first_delivery_window_start = first_delivery_window_start(&audio_opened_at);
    let mut first_delivery_deadline = first_delivery_window_start + FIRST_DELIVERY_TIMEOUT;

    // The prompt was made when the phone began to ring. Picked up after midnight,
    // "tomorrow" is another day: the AI is told before the caller can say it. One
    // still at its held opening is told in the pause after that, with the
    // appointment rules (a note now would cut the opening off).
    let mut new_day = appt.as_ref().is_some_and(|a| a.now().date_naive() != prompt_made.date_naive());
    if let Some(a) = appt.as_ref().filter(|_| new_day && (!greets_kicked || warm_opening_done || callback)) {
        match send_text_before_deadline(
            &mut sink,
            crate::stall_script::client_note(&a.new_day_note()),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini new day note send",
        )
        .await
        {
            Ok(()) => {
                info!("Gemini Live told of the new day serial={serial}: it rang past midnight");
                new_day = false;
            }
            Err(e) => warn!("Gemini Live new day note failed serial={serial}: {e:#}"),
        }
    }
    // The line had dropped and this session goes on with the call: the AI is told what the
    // part it did not hear came to, here or, as with the day, in the pause after the opening.
    let mut line_back_told = false;
    let mut earlier_checked = tokio::time::Instant::now();
    if let Some(a) = appt.as_ref().filter(|a| a.book.came_back() && (!greets_kicked || warm_opening_done)) {
        line_back_told = tell_line_back(&mut sink, a, |note| note, serial).await;
    }

    // Cold path (or warm without kick yet): force first greets after audio is open.
    if !greets_kicked {
        send_kick(
            &mut sink,
            greets_kick_text.clone(),
            first_delivery_deadline,
            "gemini post-unmute greets kick send",
        )
        .await?;
        greets_kicked = true;
        info!("Gemini Live dialog greets kick sent serial={serial} (post-unmute)");
    } else if callback {
        info!("Gemini Live call-back serial={serial} — no opening; the AI waits for the callee to speak");
    } else {
        info!("Gemini Live dialog greets already pre-kicked serial={serial}");
    }
    let _ = greets_kicked;

    let chunk_target = (16_000usize * UPLINK_CHUNK_MS as usize / 1000) * 2;
    let mut uplink_buf: Vec<u8> = Vec::with_capacity(chunk_target * 4);
    let mut audio_chunks_out: u64 = 0;
    let mut audio_chunks_in: u64 = 0;
    // Reply latency per call (measurement only, see reply_latency.rs).
    let mut reply_clock = crate::reply_latency::ReplyClock::default();
    let mut turn_audio = crate::reply_latency::TurnAudio::default();
    let mut local_eou_sent: u64 = 0;

    // Manual activity: activityStart on first sustained voice, activityEnd after short silence.
    let mut voiced_ms: u32 = 0;
    let mut silence_ms: u32 = 0;
    let mut activity_open = false;
    let mut errand_short_finished = false;
    // The other side's words since their turn under way opened (an errand's short answer).
    let mut caller_words_this_turn = String::new();
    // Audio is only streamed inside an activity; before that the newest
    // LOCAL_PREROLL_MS is held and flushed right after activityStart.
    let preroll_cap = (16_000usize * LOCAL_PREROLL_MS as usize / 1000) * 2;
    let mut preroll: Vec<u8> = Vec::with_capacity(preroll_cap + chunk_target);
    let mut noise_floor = NoiseFloor::default();
    let mut activity_ms: u32 = 0;
    let mut turn_raw_max: f32 = 0.0;
    let mut uplink_frames: u64 = 0;
    let mut gated_frames: u64 = 0;
    // Goodbye armed by the caller's own farewell (not the model's closing).
    let mut bye_from_caller = false;
    let mut last_caller_eou_at: Option<tokio::time::Instant> = None;

    // Talk timers run from UnmuteAfterGreet (not ConnectAtAnswer).
    let session_start = first_delivery_window_start;
    let mut first_delivery_kick_retried = false;
    let mut first_downlink_at: Option<tokio::time::Instant> = None;
    if prebuf_flushed_bytes > 0 {
        // Prebuffer already represents first model audio (count for idle/no-voice timers).
        first_downlink_at = Some(session_start);
        audio_chunks_out = prebuf_chunks;
    }
    let mut last_caller_voice_at: Option<tokio::time::Instant> = None;
    // The call's record waits for this session when the caller hangs up right
    // after speaking ([`crate::caller_tail`]).
    let words_tail = transcript_out.as_ref().map(crate::caller_tail::of);
    if let (Some(a), Some(text)) = (appt.as_ref().filter(|a| a.looks_at_calendar()), &transcript_out) {
        a.book.follow(text.clone());
    }
    let words_tail_open = words_tail.as_ref().map(|t| t.open());
    let mut last_activity_at = session_start;
    let mut caller_had_voice = false;
    let mut goodbye_pending = false;
    // Play-clock start after player drain. Intent may be armed while this is None.
    let mut output_goodbye_at: Option<tokio::time::Instant> = None;
    // AI has said a COMPLETE relay (轉達) recap this session (output STT).
    let mut saw_relay_ack = false;
    // Asked once what to pass on (「請問要轉達什麼事？」) after a backchannel / matter-less recap.
    let mut asked_clarify = false;
    // Downlink chunk count at last caller activityEnd (detect recap audio after caller).
    let mut chunks_at_last_caller_eou: u64 = 0;
    let mut downlink_pcm_bytes: u64 = prebuf_flushed_bytes;
    let mut pcm_at_turn_start: u64 = 0;
    let mut stay_short = StayShort::default();
    let mut bytes_at_last_caller_eou: u64 = 0;
    let mut turn_base_bytes: u64 = prebuf_flushed_bytes;
    let mut out_tx_window = String::with_capacity(512);
    // The AI's words since its last turn ended: the first audio after the caller
    // finished keeps these, so a reply whose words came before its audio, or a turn
    // the caller's "mm" cut in two, is judged whole ("Baik, sampai nanti.").
    let mut out_tx_turn = String::with_capacity(512);
    let mut in_tx_window = String::with_capacity(512);
    // The AI spoke since the caller's last turn began; the caller's next turn
    // then starts with a break in `in_tx_window` (`mark_caller_turn`).
    let (mut ai_spoke_since_caller, mut caller_turn_break) = (false, false);
    // Whether the last output / input snippet ended with a space ([`tx_carry`]).
    let (mut out_space_held, mut in_space_held) = (false, false);
    let mut end_reason = SessionEndReason::WsClosed;
    // Desk-status opening must finish before caller barge-in can skip it.
    let mut opening_turn_complete = owner_status.is_empty();
    let mut status_opening_retried = false;
    // Persona: "I have to go" nudge sent; caller voice accumulated since the last arm.
    let mut wrap_up_sent = false;
    let mut voice_since_arm_ms: u32 = 0;
    let mut prev_goodbye_pending = false;
    // Persona: caller talked on after our closing — farewell or new content not decided yet.
    let mut post_arm_talk = false;
    // An errand: goodbyes after our own that were answered ([`errand_is_over`]).
    let mut errand_byes: u32 = 0;
    // The AI's goodbye came with its answer to a question of theirs (ANSWERED_BYE_WAIT).
    let mut asked_before_bye: Option<bool> = None;
    let mut post_arm_chunks: u64 = 0;
    let mut post_arm_turn: u64 = 0;
    let mut post_arm_at: Option<tokio::time::Instant> = None;
    // Persona: the caller's latest words end the call (bye / wrap-up), see caller_wraps_up.
    let mut caller_end_signal = false;
    // Their goodbye came in after the AI's last words, with no turn of theirs heard
    // in between (a short 「掰」「沒事了」): it answers those words, a question among
    // them too. Not when it is the transcript, come late, of what the AI answered:
    // it had none of their words then (`ai_had_their_words`).
    let mut bye_answers_reply = false;
    let mut ai_had_their_words = false;
    // Persona: Talking → PreClosing → Closing → Hangup, judged from each transcript
    // piece in memory (crate::closing); logs closing_state.
    let mut closing_sm = crate::closing::ClosingMachine::new(closing_lang_opened);
    // Logged once per arm: AI said bye, line held for the caller's.
    let mut await_bye_logged = false;
    let mut await_exchange_bye_logged = false;
    // Stalling: caller keyword hits so far; once engaged the stall prompt loads.
    let mut stall_hits: Vec<String> = Vec::new();
    // Words only scammers say were heard at some point (keywords are no longer
    // scored once stalling started): letting a stalled caller go checks this.
    let mut caller_hard_heard = false;
    // An everyday word on the scam list or an ask came up: their asks are counted from then on.
    let mut caller_named = false;
    // A turn of theirs ended after they said their own code did not come.
    let mut own_code_missing = false;
    let mut stall_score: u32 = 0;
    let mut stall_on = false;
    // The caller's words that got them stalled, for every later look at the call.
    let mut stalled_for = String::new();
    // Judged sales / scam, then taken for a recording: no look let them go.
    let mut judged_then_recording = false;
    // Stalling: the caller said bye — never a reason to hang up. `stall_keep_due`:
    // when the model is told to hold them unless it has answered by itself
    // (audio past `stall_keep_chunks`); `stall_keeps`: nudges sent so far.
    let mut stall_keep_due: Option<tokio::time::Instant> = None;
    let mut stall_keep_chunks: u64 = 0;
    let mut stall_keeps: u32 = 0;
    // Stalling: what the model said since its last keep nudge / the caller's last turn,
    // and a farewell cut whose keep nudge waits for that generation to end.
    let mut stall_tx = String::new();
    let mut stall_keep_after_turn = false;
    // Stalling: a keep nudge already answers the farewell of the current model
    // turn — one per turn (the leftover transcript of a cut farewell asked a
    // second time, and the AI said 「欸等一下」 twice). Cleared once the next
    // reply is heard.
    let mut stall_turn_kept = false;
    // This model turn's audio was held or dropped for the carrier's prompt (see
    // IntlGate) or a voice menu — its end is no turn for the checks.
    let mut intl_gated_turn = false;
    // The prompt ended while the turn kept off the line was still open: the
    // opening is asked for when that turn ends, if nothing was heard by then.
    let mut intl_kick_owed = false;
    // The carrier's prompt just ended: the model's answer to the prompt itself is
    // not played; the opening is asked for once instead.
    let mut prompt_reply_until: Option<tokio::time::Instant> = None;
    // The window opened while the prompt's tail was still on the line: since when,
    // and the caller's voice heard after the tail ended (only that ends the window).
    let mut prompt_tail_since: Option<tokio::time::Instant> = None;
    let mut prompt_reply_voice_ms: u32 = 0;
    // Whether any non-dropped model turn has spoken actual words (letters/digits),
    // and whether we already re-kicked once after a wordless ("...") turn that
    // answered the carrier's international-call prompt after the gate opened.
    let mut ai_said_words = false;
    let mut carrier_silence_rekicked = false;
    // Where the words of the model's current turn start in the transcript (its
    // first output transcription), and when its last turn ended: a turn that
    // ends without any audio played was never heard and leaves the transcript.
    let mut ai_turn_tx_mark: Option<usize> = None;
    let mut last_turn_complete_at: Option<tokio::time::Instant> = None;
    // The model's current reply: how much of it played when its voice was cut
    // off, so the transcript keeps only the words heard (crate::heard).
    let mut heard_turn = crate::heard::TurnHeard::default();
    // Stall quiet-line nudge: audio count when the last one went out (the next one
    // waits for the model's answer to it) and when.
    let mut stall_nudge_chunks: Option<u64> = None;
    let mut stall_nudge_at: Option<tokio::time::Instant> = None;
    // Caller follows up on the owner's own matter: never judged sales/scam.
    let mut own_matter = false;
    let mut idle_nudges: u32 = 0;
    // The no-caller-voice wait: where it runs from, and while a "still there?"
    // is being said, the turns done when it was asked for.
    let mut no_voice_from: Option<tokio::time::Instant> = None;
    let mut no_voice_tick = tokio::time::Instant::now();
    let mut still_there_turn: Option<u64> = None;
    // The caller's words since the AI last answered them, and whether those asked
    // us to hold on ("等一下，我去拿", "one moment"): a long quiet line is expected.
    let mut caller_recent = String::new();
    let mut caller_tx_finished = false;
    // Input STT can arrive after turnComplete. Keep the first follow-up until
    // its transcript finishes or the next caller activity begins.
    let mut opening_followup: Option<OpeningFollowup> = None;
    let mut caller_hold = false;
    // An errand call: wrapped up at 9:30, ended at 10 minutes.
    let (mut wrap_secs, mut wrap_force_secs, mut max_secs) = if errand.is_some() {
        (crate::errands::WRAP_UP_AT_SECS, crate::errands::WRAP_UP_AT_SECS + 10, crate::errands::CALL_MAX_SECS)
    } else {
        talk_limits(persona, persona_max_secs)
    };
    // Everything the caller said (input STT), for the carrier-prompt check.
    let mut caller_text_all = String::new();
    // The carrier's warning in it: swallowed, and its turn not the caller's.
    let mut carrier_filter = CarrierPromptFilter::default();
    // The language the call is held in (lang_lock), Bageo's to decide: the
    // opening's; one clear line moves it into another base language (the prompt's,
    // the SIM's, a local way of answering's), anything else needs it certain (two
    // whole clear turns, or a request), and never with the setting
    // `reply_in_caller_language` off. Every mid-call instruction names it.
    let mut call_language = call_language_for(&lang_plan, opening_lang, prompt_lang, persona, outbound, &system_prompt);
    info!(
        "call_language base={} follows_others={} serial={serial}",
        call_language
            .base()
            .iter()
            .map(|s| match s {
                crate::lang_lock::Spoken::Lang(l) => l.code(),
                crate::lang_lock::Spoken::Other => "other",
            })
            .collect::<Vec<_>>()
            .join(","),
        call_language.follows_others()
    );
    // Pending language switch and drift notes (sent in a safe pause, retried on
    // send failure).
    let mut lang_notes = LangNoteState::default();
    // A reply begun in the old language, to hold a caller who is leaving, or with
    // the caller's number wrong.
    let mut reply_redo = reply_redo::ReplyRedo::default();
    // An errand's reply in a language nobody speaks is being stopped. Looked for
    // only once the AI has talked in the call's language: until then the plan of
    // the call may be the one that is wrong.
    let mut stray_told = false;
    let mut ai_in_call_lang = false;
    // The AI's words of the turn under way as they came, a script the call does not use included.
    let mut raw_out_text = String::new();
    let mut hour_looked_at = tokio::time::Instant::now();
    // The call has changed its language before.
    let mut lang_moved = false;
    // The AI has said a line as the one who keeps this caller talking.
    let mut stall_played = false;
    // Hints for the AI's own voice. A caller found to speak Thai, Russian, Arabic or
    // Hindi adds theirs; the next rotated session carries it (`ai_stt_grown`).
    let mut ai_stt_codes = stt_ai_codes_in(lang_plan.region, opening_lang, lang_plan.caller_other_stt);
    if cantonese {
        ai_stt_codes.retain(|c| *c != CANTONESE_STT);
        ai_stt_codes.insert(0, CANTONESE_STT);
    }
    let mut ai_stt_grown = false;
    // An errand call: the scripts none of the AI's languages use that the other
    // side has spoken (the AI may speak them too).
    let mut caller_scripts: Vec<u32> = Vec::new();
    // Connection rotation for persona calls that outlive one Live socket (see
    // LIVE_ROTATE_AFTER_SECS). Once stalling engages, rotations carry its prompt
    // (first one right away).
    let mut rotate_setup: Option<Value> = None;
    let mut rotate_due: Option<tokio::time::Instant> = None;
    let mut rotate_retry_at: Option<tokio::time::Instant> = None;
    let mut ws_dead = false;
    let mut rotations: u32 = 0;
    // Rotations failed in a row while the old socket was still up (they only back off).
    let mut rotate_fails: u32 = 0;
    // Model owes a reply (activityEnd / kick sent, no turnComplete yet): not a safe switch point.
    let mut model_turn_pending = false;
    // Audio chunk count at the last rotation while its first turn is watched
    // for transcript-only output (see PostRotateTurn).
    let mut post_rotate_chunks: Option<u64> = None;
    let mut post_rotate_rekicked = false;
    // Output STT of the current model turn (cleared at each turnComplete).
    let mut turn_out_text = String::new();
    // This model turn's output STT leaked instructions: drop the rest of it.
    let mut out_leak_turn = false;
    // Billed tokens reported by the server (usageMetadata), summed over the session.
    let mut usage_prompt_tokens: u64 = 0;
    let mut usage_response_tokens: u64 = 0;
    // Of the prompt tokens, those billed as cached; None until the server says.
    let mut usage_cached_tokens: Option<u64> = None;
    // Barge-in: the model is still streaming this reply; after the caller cut in,
    // the rest of it is dropped (the player already flushed what was queued).
    let mut model_generating = false;
    // An AI turn has audio and its turnComplete has not come (generationComplete
    // ends model_generating sooner; a turn asked for before its end cuts it).
    let mut ai_turn_open = false;
    // A failed send of the owner's note waits this long before it is tried again.
    let mut owner_note_retry_at: Option<tokio::time::Instant> = None;
    let mut mute_model_audio = false;
    // `audio_chunks_out` at the last barge-in: one cut per AI turn.
    let mut barged_at_chunks: Option<u64> = None;
    let mut barge_ins: u32 = 0;
    // Echo-free line: caller audio held back from Gemini while our reply is
    // audible, and whether the caller has taken the floor for the rest of it.
    let mut overlap_hold = OverlapHold::default();
    let mut overlap_floor = false;
    let mut backchannels: u32 = 0;
    // First-audio watchdog paused while the caller talks (see FIRST_DELIVERY_CALLER_*).
    let mut fd_grace = Duration::ZERO;
    let mut fd_tick = tokio::time::Instant::now();
    // An AI call-back: still waiting for the callee to pick up and speak.
    let mut callback_waiting = callback;
    // An appointment's call-back says its answer once (Outbound::answers_once,
    // CallbackFloor); an errand's call is a conversation and goes without it.
    let cb_once = outbound.answers_once();
    // An AI call-back: a reply plays only once the callee has really spoken
    // (CallbackFloor); a held one's transcript mark (its lines come out if it is
    // dropped) and its words (a closing in them counts once it plays).
    let mut cb_floor = CallbackFloor::for_pickup();
    let mut cb_held_mark: Option<usize> = None;
    let mut cb_held_text = String::new();
    let mut cb_drop_now = false;
    let cb_hold_cap = (phone_sr as usize).max(8_000) * 2 * CALLBACK_HOLD_SECS;
    // An errand: the other side's voice (not a ringing tone) tells they picked
    // up even when no words of theirs were transcribed (a short 「喂喂喂」 was
    // not, and the AI only spoke 23 s later); when they have, and the model
    // says nothing, its cue goes at once instead of after the first-audio wait.
    let mut errand_callee = CalleeHeard { voice_only: true, ..Default::default() };
    let mut errand_heard_at: Option<tokio::time::Instant> = None;
    let mut errand_pickup_kicked = false;
    // An errand: what the owner types on the web console, a voice menu heard
    // (since when, and the AI's audio count then), the carrier's recording.
    // The owner's words wait here for a pause (owner_note::errand_may_send),
    // one at a time, in order.
    let mut errand_says = errand.as_ref().and_then(|e| e.take_says());
    let mut errand_says_waiting: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    // The owner's answer to a question they were still asked when the other side sounded as
    // if they were leaving, on its way to the AI.
    let mut errand_late_answer: Option<String> = None;
    // What the owner tells the AI from the phone (live_feed) waits there for a
    // pause (owner_note::may_send, checked on each pass of the loop); an errand
    // is woken by it here.
    let mut owner_wake = errand.as_ref().and_then(|_| crate::live_feed::attach(serial));
    // What the owner told the AI on this call (both ways, as sent): a long
    // call's fresh session gets it again (with_owner_notes).
    let mut owner_said: Vec<String> = Vec::new();
    // An errand: turns of the other side's the AI has answered (a person on
    // the line once there are ERRAND_PERSON_REPLIES), and the note owed to a
    // queue it was put through to after that (sent once; retried on failure).
    let mut errand_replies: u32 = 0;
    let mut errand_restate_owed = false;
    let mut errand_restate_sent = false;
    let mut errand_restate_retry_at: Option<tokio::time::Instant> = None;
    let mut errand_menu_since: Option<tokio::time::Instant> = None;
    let mut errand_menu_chunks: u64 = 0;
    // A menu or a message playing again answered (recording): what the AI says
    // to it stays off the line, and whoever comes on then is told it anew.
    let mut errand_rec = recording::Watch::default();
    let mut errand_words_at: Option<tokio::time::Instant> = None;
    let mut errand_person_due = false;
    let mut errand_carrier: Option<String> = None;
    // "Redial until answered": voicemail picked up (hung up, no message).
    let mut errand_voicemail = false;
    // Voicemail picked up and the AI leaves a message: the AI's audio count
    // when its greeting was heard. Once the message is over the line closes,
    // with no "are you still there?" to a recording.
    let mut errand_vm_at: Option<u64> = None;
    // Voicemail or a closed-hours recording, and no message was asked for: the
    // gate keeps the AI silent and the line closes once it is quiet.
    let mut errand_vm_silent = false;
    // What is said after such a greeting has been over for a while: someone may have picked up.
    let mut errand_vm_words: Option<String> = None;
    // An errand: the program's gate at the one exit of the model's audio to
    // the other side (errand_gate). Shared by the call's serial.
    let errand_gate: Option<errand_gate::GateHandle> = errand.as_ref().map(|_| errand_gate::attach(serial));
    let _errand_gate_detach = errand_gate.as_ref().map(|g| errand_gate::DetachOnDrop::new(serial, g));
    // A message on voicemail only when the owner asked for one (plan §10.7 #3).
    if let (Some(g), Some(b)) = (&errand_gate, &errand_brief) {
        errand_gate::with(g, |g| g.set_allow_voicemail(b.authority.allow_voicemail));
    }
    // The reply that may be a yes nobody gave waits a moment for the function
    // call that belongs before it (offer_hold); messages it lets go come first.
    let mut offer_hold = offer_hold::OfferHold::new(
        // The simple errand takes nothing of theirs: what the floor below lets out is all it needs.
        errand_brief.as_ref().filter(|b| !b.only_asks && !crate::errands::universal::ai_may_decide() && !crate::errands::simple::on()).map(|b| b.outbound_context().task).as_deref(),
    )
    .at_times(errand.as_ref().filter(|_| errand_brief.is_some()).map(|e| e.times_set()).unwrap_or_default())
    .for_visit(errand_brief.as_ref().is_some_and(|b| b.visit.is_some()))
    .on_day(errand.as_ref().and_then(|e| e.day_there()));
    // The floor of an errand's voice (voice_floor): off unless switched on.
    let mut voice_floor = errand.as_ref().filter(|_| crate::errands::consent::on() && !crate::errands::universal::ai_may_decide()).zip(errand_brief.as_ref().filter(|b| !b.only_asks)).map(|(e, b)| {
        crate::errands::consent::forget(serial);
        let mut known = voice_floor::Known::new(&b.outbound_context().task, e.times_open(), b.visit.is_some(), &b.public_facts.callback_number, e.own_number());
        known.judged_by = crate::errands::simple::errand_for_judge(&known.task, b);
        known.own_voice = errand_as_owner;
        known.today = e.day_there();
        voice_floor::VoiceFloor::new(known)
    });
    // The simple errand: what the floor asks the small model, and its answers.
    let judge = crate::errands::simple::judge::Judge::new(api_keys);
    let (judged_tx, mut judged_rx) = mpsc::unbounded_channel::<(u64, Option<crate::errands::simple::judge::Says>)>();
    // The questions in which the program put the other side's own words to the owner, and
    // that the next one it sends is such.
    let mut theirs_cards: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut theirs_card_next = false;
    // What each of the model's own questions showed the owner, by its numbers.
    let mut ask_shows: std::collections::HashMap<String, Vec<i128>> = std::collections::HashMap::new();
    // What the call hears when the owner pressed the yes, or the no, under the other side's
    // own words.
    use crate::errands::consent::{THEIRS_NO, THEIRS_YES};
    /// With the owner's yes: what the other side asked for while it was waited for.
    const WAITED_FOR: &str = "While this waited, the other side said: \"{theirs}\". In the same reply in which you tell them the answer, give them everything in those words they asked you for and have not been given, as far as you have it: the name, the telephone number, how it will be paid and the like. Do not say goodbye before they have it and have said that it is written down.";
    let mut let_go: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    // A reply to a new price came without its function call: the note that
    // asks for the call is due.
    let mut offer_first_due = false;
    // A question the program sends to the owner itself: its arguments, and the offer it is
    // about. And the cards out for an offer, the offers asked about a second time.
    let mut own_ask: Option<(Value, Option<(crate::errands::universal::OwnerQuestion, crate::errands::universal::Proposal)>)> = None;
    // That question stands in for a reply nobody heard; and what the AI is told once it is
    // with the owner: None, to say so; Some, to put right what it had made up.
    let mut own_ask_instead = false;
    // That question is with the owner and the AI is still to say so; the audio out when the
    // reply was dropped; and when it was told, until it has said it: the owner's answer waits.
    let mut instead_due: Option<(String, tokio::time::Instant)> = None;
    let mut instead_from = 0u64;
    let mut instead_told: Option<tokio::time::Instant> = None;
    let mut own_ask_notes: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    let mut ask_cards: std::collections::HashMap<String, crate::errands::universal::OwnerQuestion> = std::collections::HashMap::new();
    let mut offers_again: Vec<crate::errands::universal::Proposal> = Vec::new();
    // Words held back were dropped when the model called a function; the calls
    // whose answer has yet to say so.
    let mut offer_unheard = false;
    let mut unheard_calls: std::collections::HashSet<String> = std::collections::HashSet::new();
    // "Redial until answered": a queue's recording (hold, music, your place in
    // line): the AI stays on the line for a person (errand_menu_since times it).
    let mut errand_queue = false;
    let mut errand_queue_wait = Duration::ZERO;
    let mut errand_queue_time = ErrandQueueTime::default();
    // Testing only: rotate once after N s so it is testable without ~8 min.
    let test_rotate_after: Option<u64> = std::env::var("GEMINI_TEST_ROTATE_AFTER_SECS")
        .ok()
        .and_then(|v| v.trim().parse().ok());
    // Appointments: function calls being answered (each on its own task so the
    // audio loop never waits), the Live socket generation they belong to, and
    // when the last answer went up (see tool_turn_quiet).
    let (tool_tx, mut tool_rx) = mpsc::unbounded_channel::<ToolEvent>();
    let mut tool_open: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Non-blocking calls being answered (the model goes on talking meanwhile).
    let mut tool_bg: std::collections::HashSet<String> = std::collections::HashSet::new();
    // An errand's ask_owner calls whose answer has not come yet (still waited for
    // when the model dropped the call: the answer then goes as a note).
    let mut ask_waiting: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut ask_not_delivered: std::collections::HashSet<String> = std::collections::HashSet::new();
    // ask_owner calls the model dropped. A question that reached the owner is
    // not in tool_open, so this is the only mark that a reminder is owed.
    let mut ask_cancelled: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Reminders sent that a dropped ask is still unanswered (errands::still_asking_context).
    // The note at cancellation and the note after a later turn share this count.
    let mut still_asking_reminders: u32 = 0;
    let mut still_asking_at_eou: u64 = 0;
    // A delivered question, the shop just asked again, and the AI has been
    // quiet. One short reply per question, not counted with the reminders above.
    let mut shop_chase_at: Option<tokio::time::Instant> = None;
    let mut shop_chase_chunks: u64 = 0;
    let mut chase_sent: std::collections::HashSet<String> = std::collections::HashSet::new();
    // A question that reached the owner: the AI has had its turn to tell the
    // other side it is asking (`ask_told`), and its first note is still owed
    // after that turn (`ask_note_owed`). While it waits, a turn that says so
    // again or runs on is cut (`ask_cut_turn`: this turn's done).
    let mut ask_told = false;
    let mut ask_note_owed = false;
    // They said goodbye while a question is with the owner: until when the line
    // is kept for the answer, and whether they are still to be asked to stay.
    let mut ask_leaving_until: Option<tokio::time::Instant> = None;
    let mut ask_stay_due = false;
    // No answer came in that time: the AI's last words to them, until when they are
    // waited for and how much it had said before.
    let mut ask_reply_due: Option<(tokio::time::Instant, u64)> = None;
    let mut ask_cut_turn = false;
    let mut ask_wait_cuts: u32 = 0;
    // The offers whose questions wait for the owner, by the call that asked.
    let mut ask_offers: std::collections::HashMap<String, crate::errands::universal::Proposal> = std::collections::HashMap::new();
    // The offer the owner answered last in their own words, and what the call was
    // told: handed over again unchanged, it is not asked about again.
    // The last: said to have them asked something first, it is the answer until they speak.
    let mut offer_answered: Option<(crate::errands::universal::Proposal, Value, Option<u64>)> = None;
    // The AI telling them the same thing over and over, and what it owes for it.
    let mut same_line = crate::errands::SameLine::default();
    let mut circling = crate::errands::Circling::No;
    // The other side's words since the last model turn: a question mark here
    // is a chase. Cleared at each turnComplete, so "I'll wait" does not inherit
    // an earlier mark.
    let mut store_turn_text = String::new();
    // The owner's last answer to an errand's ask_owner, the other side's turn
    // count when it reached the model, and its question: the same question asked
    // again before they spoke gets that answer at once, once, and the owner is
    // not asked twice.
    let mut owner_answered: crate::errands::OwnerAnswered = None;
    // The question of each errand ask_owner call, by call.
    let mut ask_questions: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut tool_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    // Appointments: set once the model drops a call (what it has not written to
    // the calendar by then is not written), and what was done by calls whose
    // answer the model never got: told in the first pause.
    let mut tool_dropped: std::collections::HashMap<String, Arc<AtomicBool>> = std::collections::HashMap::new();
    let mut appt_late: std::collections::VecDeque<crate::appointments::LateAnswer> = std::collections::VecDeque::new();
    let mut appt_late_retry_at: Option<tokio::time::Instant> = None;
    let mut appt_unfinished_retry_at: Option<tokio::time::Instant> = None;
    // How much was written down when it was last looked at whether the AI said that a change is done.
    let mut said_done_seen = usize::MAX;
    let mut undecided_seen = 0;
    let mut line_back_retry_at: Option<tokio::time::Instant> = None;
    // The number the caller left, checked against the one they call from
    // (crate::said_number): how much of the call was read, and what the AI was told of.
    let mut number_read = 0usize;
    let mut numbers_told: Vec<String> = Vec::new();
    // The number they call from, once looked at; how often a reply was asked for with it
    // put right, after how many of their lines last, and whether the reply under way is
    // that one.
    let mut number_own: Option<Option<crate::said_number::Own>> = None;
    let mut number_slips = 0usize;
    let mut number_slip_at: Option<usize> = None;
    let mut number_reply = false;
    // An errand: the AI was told once that it read the number to call back out wrong.
    let mut number_aloud = false;
    // What the owner answered (or a number, or something said wrong) that the other side
    // has not heard whole yet, and the answers that wait while the AI tells them one.
    let mut answer_out = answer_out::AnswerOut::default();
    let mut answers_held: Vec<ToolDone> = Vec::new();
    let mut answers_held_since: Option<tokio::time::Instant> = None;
    // Bookings the model knows of: their start, and the audio delivered when it
    // was told (the caller hears of one in what plays after that).
    let mut appt_told: Vec<(String, u64)> = Vec::new();
    let mut tool_seq: u64 = 0;
    let mut live_gen: u32 = 0;
    let mut tool_answer_at: Option<tokio::time::Instant> = None;
    let mut tool_answer_chunks: u64 = 0;
    // Model turns completed, and the audio count when the current one began
    // (what the repeat guard and propose_appointment's caller compare against).
    let mut turns_done: u64 = 0;
    let mut chunks_at_turn_start: u64 = if warm_opening_done && prebuf_flushed_bytes > 0 { audio_chunks_out } else { 0 };
    // Model turns completed when the caller's last turn ended (cold-gap nudge).
    let mut turns_at_last_caller_eou: u64 = 0;
    // end_call accepted, waiting for our last words and the quiet after them.
    let mut end_call_pending: Option<crate::end_call::Pending> = None;
    // What a function's answer has the AI ask the caller, until they have answered.
    let mut ask_owed: Option<crate::end_call::Owed> = None;
    let mut cold_gap = crate::end_call::ColdGap::default();
    // Server STT can hear an entire quiet question below the local VAD
    // threshold. Keep this separate from actual activityEnd / latency pairs.
    let mut errand_soft_question: Option<(tokio::time::Instant, u64)> = None;
    let mut soft_gap_sent = false;
    // Notes sent after the AI asked the caller to wait ([`crate::end_call::asks_to_wait`]).
    let mut wait_notes: u32 = 0;
    // Errands: reminders sent after the AI made the other side wait without
    // asking the owner ([`crate::errands::wait_without_asking`]).
    let mut ask_not_sent_notes: u32 = 0;
    // An errand told to ask what the owner may have said already: the next
    // ask_owner before they speak again (their turns then) gets the owner's words
    // so far. And the goodbye that was put off for such a question.
    let mut told_with_answers: Option<u64> = None;
    let mut closing_put_off = false;
    // Errands: the AI has said more than greetings in a finished turn (its
    // greeting-goodbyes no longer open the call, [errand_ai_closing]).
    let mut errand_ai_opened = false;
    // When the owner's last answer to an ask_owner question went to the model,
    // and when the model's turn under way began to play (its first audio).
    let mut ask_answer_in: Option<tokio::time::Instant> = None;
    let mut turn_audio_from: Option<tokio::time::Instant> = None;
    // The turn (turns_done then) in which the model last called a function other than end_call.
    let mut last_tool_turn = None;
    let mut last_tool_at: Option<tokio::time::Instant> = None;
    // What the caller has said since the AI last started speaking (end_call's guard).
    let mut caller_turn_text = String::new();
    let mut turn_words = TurnWords::default();
    // What the AI has said since the caller's last turn ended (an end_call waits
    // when these words ask the caller something).
    let mut ai_reply_text = String::new();
    let mut repeat_guard = RepeatGuard::default();
    let mut said_again = SaidAgain::default();
    if errand.is_some() {
        let owner_ref = errand_brief.as_ref().map_or("", |b| b.public_facts.owner_ref.as_str());
        said_again.matter = Matter::of(errand_brief.as_ref(), &errand_opening_identity_line(errand_lang, errand_as_owner, owner_ref));
    }
    // An errand's function was called in the middle of a reply: what the model
    // says once it has its answer is a reply of its own in the record.
    let mut reply_goes_on = false;
    // Their turns when the AI's opening began, and whether how they picked up
    // was not in as words yet: what comes in late is no answer to the opening.
    let mut opening_eou: Option<u64> = None;
    let mut pickup_unheard: Option<bool> = None;
    let mut repeat_drops: u32 = 0;
    // The repeat guard is armed for our closing (closing_repeat_guard), not for
    // a propose_appointment: it is disarmed when the closing is called off.
    let mut closing_guard = false;
    // Sales / scam: the second look at a call the keywords flagged (stall_review)
    // runs on its own task and answers here; its "scam" verdict starts the
    // stalling at the top of the loop. The session is not told the caller's
    // number, only whether it is from abroad.
    let mut stall_review = StallReview::default();
    // Sales / scam stalling under way: the call's kind and pace (stall_script) —
    // bait, one move per AI turn, the last bait when the caller leaves.
    let mut stall_engine: Option<crate::stall_script::StallEngine> = None;
    // Ordinary calls: what the second look says the call is about (scenario),
    // its one short cue owed for the pause after the AI's turn.
    let mut scenario_router =
        crate::scenario::Router::new(crate::locale::Lang::parse(call_lang), appt.is_some())
            .with_calendar(appt.as_ref().is_some_and(|a| a.looks_at_calendar()))
            .as_assistant(owner_note_assistant);
    // Appointments: the call's prompt has their short part; the whole one goes in
    // as a note in the pause after the AI's turn once the caller talks times.
    let mut appt_block_due = new_day;
    let mut appt_block_sent = false;
    let (review_tx, mut review_rx) = mpsc::unbounded_channel::<(u32, crate::stall_review::Review)>();
    // A caller never looked at for sales / scam (trusted, or on the owner's own
    // matter): one look a call only for what it is about; its verdict is not used.
    let (scenario_look_tx, mut scenario_look_rx) = mpsc::unbounded_channel::<(u32, crate::stall_review::Review)>();
    let mut scenario_look_asked = false;
    let fallback_review_number: &'static str = if intl_call { "unknown (from abroad)" } else { "unknown" };
    let review_ctx = || -> crate::stall_review::CallerContext {
        if let Some(f) = stall.as_ref().and_then(|c| c.caller_context.as_ref()) {
            let mut ctx = (f.0)();
            if ctx.number.trim().is_empty() {
                ctx.number = fallback_review_number.to_string();
            }
            ctx
        } else {
            crate::stall_review::CallerContext {
                number: fallback_review_number.to_string(),
                ..crate::stall_review::CallerContext::default()
            }
        }
    };
    // A saved contact, a whitelisted number or one the owner marked safe is never
    // looked at for sales / scam and never stalled (the Stall list still wins).
    let trusted_caller =
        || -> bool { review_ctx().trusted(stall.as_ref().is_some_and(|c| c.force_start)) };
    // What the caller has said so far: turns with something in them, and how much.
    let caller_said = || -> (u32, usize) {
        transcript_out
            .as_ref()
            .and_then(|b| b.lock().ok().map(|g| caller_content(&merge_dialogue_fragments(&g))))
            .unwrap_or((0, 0))
    };
    // Stalling is on (setting persona_stall_spam). Off, a judged call is marked;
    // if it was given the question book, that block is taken out on one swap.
    let stall_play = stall.as_ref().is_some_and(|c| c.play_along || c.force_start);
    // Shop mode as this session started. Not the setting as it is now: a save
    // during the call is the next call's.
    let shop_call = stall.as_ref().is_some_and(|c| c.shop);
    let mut shop_told: (u32, u64) = (0, 0);
    // The AI's turn last looked at for what it said is done, and how often it was put right.
    let mut shop_claim_turn = 0u64;
    let mut shop_put_right: u32 = 0;
    let mut shop_put_right_retry_at: Option<tokio::time::Instant> = None;
    // The caller's turn whose answer was put right: the claim is still in the words
    // said since that turn, the correction after it.
    let mut shop_put_right_eou = None;
    // Calls no keyword flagged are looked at too (setting scam_review_without_keywords).
    let blind_looks = stall.as_ref().is_some_and(|c| c.review_without_keywords);
    let mut stall_engage_now: Option<crate::calls::ScamJudgement> = stall
        .as_ref()
        .filter(|c| c.force_start || c.engaged.load(Ordering::Relaxed))
        .map(|_| crate::calls::ScamJudgement {
            kind: "sales".into(),
            typology: "contact_stall_list".into(),
            confidence: "high".into(),
            source: "stall_list".into(),
            released: false,
            not_cleared: false,
        });
    let mut stall_release_now = false;
    let mut urgent_transfer_fired = false;
    // Whitelist urgent call: what the AI said since the caller's urgent words (a line
    // said twice there is its hold-on line even when the wording is not known).
    let mut ai_after_urgent = String::new();
    // Judged sales / scam with stalling off: marked, and not looked at again.
    let mut stall_detected = false;
    // The live socket runs the stall prompt (a rotation went through while stalling).
    let mut live_is_stall = false;
    // The caller is a recording or voice menu: why (to be acted on), and since when.
    let mut ivr_enter: Option<&'static str> = None;
    let mut ivr_since: Option<tokio::time::Instant> = None;

    // Whitelist urgent call: while the phone dials the owner, or once the owner is
    // on, the session must not hang up the call.
    let urgent_ctl = stall.as_ref().and_then(|c| c.urgent_call.clone());

    // Preserve farewell hangup when cancel races mid-drain (WS glitch vs true cancel).
    let resolve_cancel = |goodbye_pending: bool| -> SessionEndReason {
        if goodbye_pending {
            SessionEndReason::Goodbye
        } else {
            SessionEndReason::Cancelled
        }
    };

    let exit = loop {
        // Hangup / call_end sets cancel — leave ASAP (stop token burn).
        if cancel.load(Ordering::Relaxed) {
            let reason = resolve_cancel(goodbye_pending);
            if goodbye_pending {
                info!(
                    "Gemini Live cancel during goodbye serial={serial} — keep Goodbye hangup path"
                );
            } else {
                info!(
                    "Gemini Live cancel polled serial={serial} — closing WS now (stop API tokens)"
                );
            }
            break SessionExit {
                reason,
                force_hangup: goodbye_pending,
                wait_playout: None,
            };
        }

        // Whitelist urgent call: the owner is on the call now (the AI leaves), the
        // phone dials them (nothing from the AI meanwhile), or they did not answer
        // and the AI tells the caller.
        if let Some(ctl) = urgent_ctl.as_ref() {
            if ctl.is_handed() {
                info!("Whitelist urgent call merged serial={serial} — the AI leaves the call, no hangup");
                break SessionExit {
                    reason: SessionEndReason::Handed,
                    force_hangup: false,
                    wait_playout: None,
                };
            }
            if let Some(turn) = ctl.take_say() {
                model_turn_pending = true;
                reply_clock.disarm();
                // In the language the call is held in (lang_lock), not the setting's.
                let spoken = call_language.lang();
                info!(
                    "Whitelist urgent call: line for the AI serial={serial} caller_language={}",
                    spoken.map_or("unknown", |l| l.code())
                );
                let turn = crate::urgent_call::with_caller_language(&turn, spoken, cantonese);
                match send_text_before_deadline(
                    &mut sink,
                    turn,
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini urgent call line send",
                )
                .await
                {
                    Ok(()) => info!("Whitelist urgent call not merged serial={serial} — the AI tells the caller"),
                    Err(e) => warn!("Whitelist urgent call line failed serial={serial}: {e:#}"),
                }
                last_activity_at = tokio::time::Instant::now();
            }
            if ctl.is_paused() {
                last_activity_at = tokio::time::Instant::now();
            }
        }

        if let Some(a) = appt.as_ref().filter(|a| a.looks_at_calendar()) {
            a.book.note_talk(talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language));
        }
        // An errand: the owner cancelled it, the carrier's recording answered,
        // or a voice menu never brought a person on.
        if let Some(e) = &errand {
            if e.cancel_requested() {
                info!("Errand call cancelled by the owner serial={serial} — hang up");
                break SessionExit {
                    reason: SessionEndReason::Goodbye,
                    force_hangup: true,
                    wait_playout: None,
                };
            }
            if let Some(said) = errand_carrier.take() {
                e.note_carrier(&said);
                info!("Errand call reached the carrier's recording serial={serial} — hang up");
                break SessionExit {
                    reason: SessionEndReason::IvrHangup,
                    force_hangup: true,
                    wait_playout: None,
                };
            }
            if errand_voicemail {
                e.note_voicemail();
                info!("Errand call reached voicemail serial={serial} — hang up, dialed again later");
                break SessionExit {
                    reason: SessionEndReason::IvrHangup,
                    force_hangup: true,
                    wait_playout: None,
                };
            }
            if let Some(t0) = errand_menu_since {
                // Of a menu their own words tell (recording::Watch): the AI's voice is
                // no sign of a person.
                if errand_queue && audio_chunks_out > errand_menu_chunks {
                    errand_menu_since = None;
                    errand_queue = false;
                    let back = errand_queue_time.end(session_start.elapsed().as_secs());
                    wrap_secs = wrap_secs.saturating_sub(back);
                    wrap_force_secs = wrap_force_secs.saturating_sub(back);
                    max_secs = max_secs.saturating_sub(back);
                    e.note_menu(false);
                    info!("Errand call: the AI talks after the queue (a person came on) serial={serial} cap_s={max_secs}");
                } else if errand_queue {
                    if t0.elapsed() >= errand_queue_wait {
                        e.note_queue();
                        info!(
                            "Errand call: queue, no person within {}s serial={serial} — hang up",
                            errand_queue_wait.as_secs()
                        );
                        break SessionExit {
                            reason: SessionEndReason::IvrHangup,
                            force_hangup: true,
                            wait_playout: None,
                        };
                    }
                } else if t0.elapsed() >= crate::errands::MENU_WAIT {
                    info!(
                        "Errand call: voice menu, no person within {}s serial={serial} — hang up",
                        crate::errands::MENU_WAIT.as_secs()
                    );
                    break SessionExit {
                        reason: SessionEndReason::IvrHangup,
                        force_hangup: true,
                        wait_playout: None,
                    };
                }
            }
        }
        // An errand's question waits for the owner: the line is not idle.
        // In a queue too: no nudge and no idle hang-up while it plays.
        let errand_asking = errand.as_ref().is_some_and(|e| e.question_open()) || !ask_waiting.is_empty() || errand_queue;

        // The second look says sales / scam: the AI starts stalling (stalling off:
        // the call is marked, and the question book is taken out if this call had one).
        if let Some(judged) = stall_engage_now.as_ref().filter(|_| !own_matter && (ivr_since.is_some() || ivr_enter.is_some())) {
            judged_then_recording = true;
            if let Some(mut j) = stall.as_ref().and_then(|c| c.judgement.lock().ok()) {
                j.get_or_insert_with(|| crate::calls::ScamJudgement { released: true, not_cleared: true, ..judged.clone() });
            }
        }
        // A caller already saying goodbye is not started on: the call is marked
        // as judged, and keeping them begins only if they go on talking.
        let leaving = closing_sm.caller_closing() || end_call_pending.as_ref().is_some_and(|p| p.reason == "caller_finishing");
        let caller_leaving = leaving && stall.as_ref().is_some_and(|c| c.play_along && !c.force_start);
        if let Some(judged) = stall_engage_now.as_ref().filter(|_| !stall_on && caller_leaving) {
            if let Some(mut j) = stall.as_ref().and_then(|c| c.judgement.lock().ok()) {
                j.get_or_insert_with(|| judged.clone());
            }
        }
        if let Some(judged) = (if caller_leaving { None } else { stall_engage_now.take() })
            .filter(|_| {
                !stall_on
                    && !stall_detected
                    && (!own_matter || stall.as_ref().is_some_and(|c| c.force_start))
                    // A recording found meanwhile wins: it gets the voice-menu handling.
                    && ivr_since.is_none()
                    && ivr_enter.is_none()
            })
        {
            if let Some(c) = stall.as_ref() {
                if let Some(a) = &appt {
                    a.book.set_reviewed_normal(false);
                }
                if !c.play_along && !c.force_start {
                    stall_detected = true;
                    if let Ok(mut j) = c.judgement.lock() {
                        *j = Some(judged.clone());
                    }
                    // Stalling stays off. A call that was given the question book
                    // swaps once to the same prompt without that block and without
                    // the address exception. No book: no swap, the call is unchanged.
                    // History is the ordinary rotation note, which does not re-open.
                    if let Some((next, stripped)) = drop_faq_rotation(
                        &setup,
                        &base_prompt,
                        prompt_lang,
                        appt.as_ref(),
                        appt_now(appt.as_ref()),
                        appt_block_sent,
                    ) {
                        base_prompt = stripped;
                        setup = next.clone();
                        rotate_setup = Some(next);
                        rotate_due = Some(tokio::time::Instant::now() + Duration::from_secs(STALL_PROMPT_SWITCH_FORCE_SECS));
                        info!(
                            "Persona call judged {} ({}) serial={serial} source={} — stalling is off, question book withheld",
                            judged.kind, judged.typology, judged.source
                        );
                    } else {
                        info!(
                            "Persona call judged {} ({}) serial={serial} source={} — stalling is off, marked only",
                            judged.kind, judged.typology, judged.source
                        );
                    }
                } else {
                    stall_on = true;
                    stall_played = false;
                    stall_review.note_engaged(caller_said().1);
                    stalled_for = asking_part(&caller_side(&transcript_out));
                    c.engaged.store(true, Ordering::Relaxed);
                    // After the flag: the call record reads both, the flag first.
                    if let Ok(mut j) = c.judgement.lock() {
                        *j = Some(judged.clone());
                    }
                    repeat_guard.clear();
                    // What was agreed so far stays until the session ends: a caller let
                    // go again keeps it. Nothing new is agreed meanwhile.
                    // The normal call's wrap-up may have gone out while the call was being
                    // looked at: stalling has its own cap, and with the flag left set its
                    // quiet-line and keep nudges never went and the call ran to the hard cut.
                    let wrap_was_sent = std::mem::take(&mut wrap_up_sent);
                    // A closing armed before the verdict no longer counts.
                    if goodbye_pending {
                        goodbye_pending = false;
                        bye_from_caller = false;
                        output_goodbye_at = None;
                        end_reason = SessionEndReason::WsClosed;
                    }
                    // Stall session: its prompt (+ country-specific bait hooks when matched),
                    // and its own model (setting `gemini_stall_model`) — same voice, so the caller hears no change.
                    let ctx_now = review_ctx();
                    let full_prompt = match crate::scam_db::country_bait_addon(
                        &ctx_now.number,
                        &ctx_now.number_notes,
                        &judged.typology,
                        &stall_hits,
                        &caller_text_all,
                    ) {
                        Some(addon) if !c.system_prompt.trim().is_empty() => format!("{}\n\n{addon}", c.system_prompt),
                        _ => c.system_prompt.clone(),
                    };
                    // Only this kind of call's script (stall_script): the stall block's
                    // lists of every move and topic give way to it.
                    let (stall_prompt, script_lang) =
                        crate::stall_script::slim_stall_prompt(&full_prompt, &judged.typology);
                    // In another place than the one its language's prompts are written
                    // for, the script's home-place words go too (the locked block stays).
                    let stall_prompt = match script_lang {
                        Some(l) => crate::prompts::away_wording(&stall_prompt, l, scope_region),
                        None => stall_prompt,
                    };
                    let engine = crate::stall_script::StallEngine::new(
                        &judged.typology,
                        script_lang.unwrap_or_else(|| crate::locale::Lang::parse(call_lang)),
                    );
                    info!(
                        "stall_stage stage=free tactic=script:{} typology={} turn=0 prompt_chars={}->{} serial={serial}",
                        engine.family.id(),
                        engine.typology(),
                        full_prompt.chars().count(),
                        stall_prompt.chars().count()
                    );
                    stall_engine = Some(engine);
                    scenario_router.drop_pending();
                    // Judged by the words alone (no look answered): the call's scenario is a
                    // scam all the same, logged like a look's (a look logs its own line).
                    if judged.source != EngageWhy::Review.as_str() {
                        info!(
                            "scenario_route scenario=scam confidence=- ms=0 verdict=ScamOrSales action=stalling source={} serial={serial}",
                            judged.source
                        );
                    }
                    let next = stall_session_setup(&setup, &stall_prompt, &c.model, thinking_level);
                    if next != setup {
                        rotate_setup = Some(next);
                        rotate_due = Some(
                            tokio::time::Instant::now() + Duration::from_secs(STALL_PROMPT_SWITCH_FORCE_SECS),
                        );
                    }
                    // Stalling may run longer than a normal call.
                    (wrap_secs, wrap_force_secs, max_secs) = talk_limits(persona, c.max_secs);
                    info!(
                        "Persona stall engaged serial={serial} kind={} typology={} confidence={} source={} score={stall_score} hits={stall_hits:?} talk_s={} cap_s={max_secs} wrap_up_was_sent={wrap_was_sent} switch={} model={}",
                        judged.kind,
                        judged.typology,
                        judged.confidence,
                        judged.source,
                        session_start.elapsed().as_secs(),
                        rotate_setup.is_some(),
                        rotate_setup
                            .as_ref()
                            .and_then(|s| s.pointer("/setup/model"))
                            .and_then(|m| m.as_str())
                            .unwrap_or(model_path.as_str())
                    );
                }
            }
        }
        // The check after stalling started says an ordinary call, and is sure: if
        // the session already rotated to stalling, switch back to the normal
        // prompt, model and (when enabled) appointment tools at the next pause;
        // if not, cancel any pending stall rotation. Either way, restore the
        // normal call's cap without cutting an already longer call at once.
        if std::mem::take(&mut stall_release_now)
            && stall_on
            && !stall.as_ref().is_some_and(|c| c.force_start)
        {
            if let Some(c) = stall.as_ref() {
                stall_on = false;
                stall_engine = None;
                // What they said before was looked at: only new words count.
                stall_hits.retain(|h| !hard_alone(h));
                caller_hard_heard = false;
                in_tx_window.clear();
                let said = transcript_out.as_ref().and_then(|b| b.lock().ok().map(|g| g.len())).unwrap_or(0);
                stall_review.note_released(stall_score, said, caller_asks(&transcript_out, &in_tx_window));
                // Asked for a code, the ATM…: they may talk on, but what they agreed
                // to does not stand and this call takes no more appointments, however
                // ordinary the rest sounds.
                let asked_for_it = stall_review.asked_for_it;
                let no_more_appointments = asked_for_it && appt.is_some();
                if let Some(a) = &appt {
                    if no_more_appointments {
                        a.book.discard();
                    } else {
                        a.book.set_reviewed_normal(true);
                    }
                }
                if no_more_appointments {
                    appt = None;
                    appt_block_due = false;
                    scenario_router = crate::scenario::Router::new(crate::locale::Lang::parse(call_lang), false).as_assistant(owner_note_assistant);
                }
                if let Ok(mut j) = c.judgement.lock() {
                    if let Some(j) = j.as_mut() {
                        j.released = true;
                        j.not_cleared = asked_for_it;
                    }
                }
                crate::live_feed::released(serial);
                stall_keep_due = None;
                stall_keep_after_turn = false;
                stall_turn_kept = false;
                stall_nudge_chunks = None;
                stall_nudge_at = None;
                repeat_guard.clear();
                // A session that still has the appointment functions is replaced too.
                let (next_setup, need_rotate) = release_rotation(
                    live_is_stall || no_more_appointments,
                    &setup,
                    &base_prompt,
                    appt.as_ref(),
                    appt_now(appt.as_ref()),
                    appt_block_sent,
                    non_blocking,
                    explicit_blocking,
                );
                // The normal session's end_call comes back with it.
                let next_setup = next_setup.map(|mut s| {
                    if end_call_tool {
                        crate::end_call::add_to_setup(&mut s, non_blocking, explicit_blocking);
                    }
                    s
                });
                rotate_setup = next_setup;
                rotate_due = need_rotate
                    .then(|| tokio::time::Instant::now() + Duration::from_secs(STALL_PROMPT_SWITCH_FORCE_SECS));
                // The call may have talked past the normal cap while it was thought a stall:
                // it gets a normal wrap-up and goodbye, not an instant cut.
                (wrap_secs, wrap_force_secs, max_secs) =
                    released_talk_limits(persona, persona_max_secs, session_start.elapsed().as_secs());
                info!(
                    "Persona stall released serial={serial} talk_s={} switch_back={live_is_stall} cap_s={max_secs} — dialogue appears ordinary; caller identity unverified",
                    session_start.elapsed().as_secs()
                );
            }
        }
        // A recording or voice menu: the AI says nothing to it (its audio is dropped
        // too), no stalling, no nudges; we hang up below.
        if let Some(why) = ivr_enter.take() {
            if ivr_since.is_none() {
                let now = tokio::time::Instant::now();
                ivr_since = Some(now);
                // Judged a sales / scam call before it was known to be a recording:
                // nobody is there to keep talking, so the stalling ends here.
                if stall_on && !stall.as_ref().is_some_and(|c| c.force_start) {
                    if let Some(c) = stall.as_ref() {
                        stall_on = false;
                        judged_then_recording = true;
                        stall_engine = None;
                        c.engaged.store(false, Ordering::Relaxed);
                        if let Ok(mut j) = c.judgement.lock() {
                            if let Some(j) = j.as_mut() {
                                j.released = true;
                                j.not_cleared = true;
                            }
                        }
                        info!(
                            "Persona stall dropped serial={serial} talk_s={} — the caller is a recording ({why})",
                            session_start.elapsed().as_secs()
                        );
                    }
                }
                stall_keep_due = None;
                stall_keep_after_turn = false;
                repeat_guard.clear();
                if play_head.ai_audible(Duration::ZERO) {
                    note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                    play_head.request_flush();
                }
                play_head.set_generating(false);
                match send_text_before_deadline(
                    &mut sink,
                    if errand.is_some() {
                        crate::errands::note_client_content(crate::errands::Note::Recording)
                    } else {
                        persona_ivr_in(kick_lang)
                    },
                    now + KICK_SEND_TIMEOUT,
                    "gemini persona ivr send",
                )
                .await
                {
                    Ok(()) => info!(
                        "Persona caller is a recording / voice menu ({why}) serial={serial} talk_s={} stall={stall_on} — AI quiet, hang up after {}s of quiet line or {}s",
                        session_start.elapsed().as_secs(),
                        IVR_QUIET_END.as_secs(),
                        IVR_MAX.as_secs()
                    ),
                    Err(e) => warn!("Persona ivr instruction send failed serial={serial}: {e:#}"),
                }
            }
        }
        if let Some(t0) = ivr_since {
            let now = tokio::time::Instant::now();
            let quiet = (!activity_open)
                .then(|| last_caller_voice_at.map_or(Duration::MAX, |t| now.saturating_duration_since(t)));
            if ivr_hangs_up(now.saturating_duration_since(t0), quiet) {
                info!(
                    "Persona recording / voice menu serial={serial} event=ivr_hangup after_ms={} quiet_ms={} — hang up",
                    now.saturating_duration_since(t0).as_millis(),
                    quiet.map_or(0, |q| q.min(IVR_MAX).as_millis())
                );
                break SessionExit {
                    reason: SessionEndReason::IvrHangup,
                    force_hangup: true,
                    wait_playout: None,
                };
            }
        }

        // Persona calls may outlive a Live WebSocket (~10 min): switch to a fresh
        // session carrying the transcript — at a pause (caller silent, model done
        // and drained), or forced near the cut / after goAway / when the socket died.
        if persona && may_rotate(rotations, session_start.elapsed()) && (ws_dead || !goodbye_pending) {
            let now = tokio::time::Instant::now();
            let age = conn_opened_at.elapsed();
            let test_due = test_rotate_after
                .map_or(false, |n| rotations == 0 && age >= Duration::from_secs(n));
            let wanted = ws_dead
                || rotate_due.is_some()
                || test_due
                || age >= Duration::from_secs(LIVE_ROTATE_AFTER_SECS);
            let mid_reply = model_generating;
            let forced = ws_dead
                || rotate_due.map_or(false, |d| switch_forced(d, now, mid_reply))
                || age >= Duration::from_secs(LIVE_ROTATE_FORCE_SECS);
            let pause = !activity_open
                && !model_turn_pending
                && !goodbye_pending
                && tool_open.is_empty()
                && !errand_asking
                && play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES);
            let backoff = !ws_dead && rotate_retry_at.map_or(false, |t| now < t);
            if wanted && (pause || forced) && !backoff {
                // Counted only once it worked: failures back off instead (rotate_retry_after).
                let n = rotations + 1;
                let history = transcript_out
                    .as_ref()
                    .and_then(|b| b.lock().ok().map(|g| g.clone()))
                    .map(|t| {
                        if let Some(e) = &errand {
                            history_turns_noted(&e.for_history(&t).unwrap_or_default(), LIVE_HISTORY_MAX_CHARS, crate::errands::history_note(errand_as_owner))
                        } else {
                            history_turns_with_note(&t, LIVE_HISTORY_MAX_CHARS, stall_on, call_language.lang(), lang_plan.dialect, note_lang, cantonese, lang_plan.region)
                        }
                    })
                    // What the owner told the AI so far still holds on the new socket.
                    .map(|h| match &errand {
                        Some(e) => with_owner_notes_for(h, &owner_said.iter().filter_map(|n| e.for_history(n)).collect::<Vec<_>>(), e.brief().as_ref()),
                        None => with_owner_notes(h, &owner_said),
                    })
                    .unwrap_or_default();
                // Appointments: the new session gets the current time.
                let fresh_setup;
                let next_setup = match (rotate_setup.as_ref(), &appt) {
                    (Some(s), _) => s,
                    (None, Some(a)) => {
                        fresh_setup = setup_with_system_prompt(
                            &setup,
                            &call_system_prompt(&base_prompt, Some(a), a.now(), appt_block_sent),
                        );
                        &fresh_setup
                    }
                    (None, None) => &setup,
                };
                // The caller's language the AI's hints lacked (ai_stt_codes).
                let stt_setup;
                let next_setup = if ai_stt_grown {
                    stt_setup = with_ai_stt_codes(next_setup, &ai_stt_codes);
                    &stt_setup
                } else {
                    next_setup
                };
                let next_prompt_chars = setup_system_prompt(next_setup).chars().count();
                let next_hour = hour::now_part(errand.as_deref());
                let hour_setup = hour::with_part(next_setup, next_hour, switch_note_lang);
                let mut rotate_aborted = false;
                // A ready key first (the main key once its rest is over); a key that
                // fails here rests and the next one is tried at once.
                let mut key_try = keys.rotate_to(now);
                let mut keys_tried = Tried::default();
                // The sound waits while this runs: every key tried takes no longer,
                // together, than one key did.
                let rotate_by = tokio::time::Instant::now() + ROTATE_KEYS_BUDGET;
                let opened = loop {
                    let attempt = {
                        let try_url = ws_url(keys.key(key_try));
                        let rotate_fut = open_live_with_history(&try_url, &hour_setup, &history, serial);
                        tokio::pin!(rotate_fut);
                        let limit = key_try_limit(rotate_by, ROTATE_KEYS_BUDGET);
                        let deadline = tokio::time::sleep(limit);
                        tokio::pin!(deadline);
                        loop {
                            if cancel.load(Ordering::Relaxed) {
                                rotate_aborted = true;
                                break Err(anyhow::anyhow!("gemini rotate aborted (hangup)"));
                            }
                            tokio::select! {
                                r = &mut rotate_fut => break r,
                                _ = &mut deadline => break Err(anyhow::anyhow!("gemini rotate timed out after {}s", limit.as_secs())),
                                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                            }
                        }
                    };
                    match attempt {
                        Err(e) if !rotate_aborted => {
                            match switch_key(
                                &keys,
                                key_try,
                                &format!("{e:#}"),
                                &mut keys_tried,
                                rotate_by,
                                serial,
                                "rotate",
                            ) {
                                Some(next) => key_try = next,
                                None => break Err(e),
                            }
                        }
                        other => break other,
                    }
                };
                if rotate_aborted {
                    // Hung up while the new socket was opening: the old one is still
                    // up, so leave by the common end and read the caller's last words.
                    info!("Gemini Live rotate aborted (hangup) serial={serial}");
                    // Settled once, at the common end.
                    note_reply_cut(&mut heard_turn, &play_head, phone_sr, true);
                    break SessionExit {
                        reason: resolve_cancel(goodbye_pending),
                        force_hangup: false,
                        wait_playout: None,
                    };
                }
                match opened {
                    Ok((new_sink, new_stream)) => {
                        rotations = n;
                        rotate_fails = 0;
                        keys.settle(key_try);
                        prompt_log.log(next_prompt_chars, true);
                        // What the new socket runs (the release check switches back from it).
                        live_is_stall = stall_on;
                        let _ = tokio::time::timeout(Duration::from_millis(500), sink.close()).await;
                        sink = new_sink;
                        stream = new_stream;
                        // Nothing of the old connection is held, looked at or dropped on the new one.
                        offer_hold.reconnected();
                        if let (Some(floor), Some(e)) = (voice_floor.as_mut(), errand.as_ref()) {
                            e.with_consent(|c| floor.reconnected(c));
                        }
                        said_again.forget();
                        let_go.clear();
                        conn_opened_at = tokio::time::Instant::now();
                        let was_dead = ws_dead;
                        ws_dead = false;
                        rotate_due = None;
                        rotate_retry_at = None;
                        post_rotate_chunks = Some(audio_chunks_out);
                        post_rotate_rekicked = false;
                        hour_told = next_hour;
                        reply_redo.reconnected();
                        answer_out.reconnected();
                        reply_clock.disarm();
                        turn_out_text.clear();
                        turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                        // Calls asked on the old socket cannot be answered on this one.
                        live_gen += 1;
                        repeat_guard.interrupted();
                        // Nothing the old socket generated goes out on the new one.
                        if errand_gate.as_ref().is_some_and(|g| errand_gate::with(g, |g| g.on_barge_in_or_reconnect()))
                            && play_head.ai_audible(Duration::ZERO)
                        {
                            play_head.request_flush();
                        }
                        if !tool_open.is_empty() || !tool_bg.is_empty() {
                            info!(
                                "Gemini Live rotated with {} function call(s) open serial={serial} — their answers are dropped",
                                tool_open.len() + tool_bg.len()
                            );
                            tool_open.clear();
                            tool_bg.clear();
                        }
                        tool_answer_at = None;
                        // The new socket has no reply under way: nothing of the old one's
                        // turn is still streaming, muted, being cut or held back.
                        let keep_owed = std::mem::take(&mut stall_keep_after_turn) && stall_on && !wrap_up_sent;
                        model_generating = false;
                        ai_turn_open = false;
                        // An errand's recording heard during that turn: its end is now.
                        if errand_menu_chunks == AFTER_THIS_TURN {
                            errand_menu_chunks = audio_chunks_out;
                        }
                        if errand_vm_at == Some(AFTER_THIS_TURN) {
                            errand_vm_at = Some(audio_chunks_out);
                        }
                        // Still in the queue: the new socket never had its note.
                        if errand_queue && errand_restate_sent {
                            errand_restate_owed = true;
                        }
                        // Nor has it what the call had come to before its line dropped.
                        line_back_told = false;
                        turn_audio.turn_over();
                        out_tx_turn.clear();
                        mute_model_audio = false;
                        play_head.set_generating(false);
                        stall_tx.clear();
                        stall_turn_kept = false;
                        overlap_hold.reset();
                        overlap_floor = false;
                        out_leak_turn = false;
                        if activity_open {
                            // The caller is mid-sentence: reopen the turn on the new socket
                            // (server VAD hears the rest of the sentence on its own).
                            if !server_vad {
                                let start = json!({ "realtimeInput": { "activityStart": {} } });
                                let _ = send_text_before_deadline(
                                    &mut sink,
                                    start.to_string(),
                                    tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                    "gemini rotate activityStart send",
                                )
                                .await;
                            }
                        } else if keep_owed {
                            // The old socket went right after the AI's 掰掰 was cut: its
                            // turnComplete (and the keep nudge it waited for) never came.
                            // The new one holds the caller instead of resuming.
                            model_turn_pending = true;
                            reply_clock.disarm();
                            stall_turn_kept = true;
                            match send_text_before_deadline(
                                &mut sink,
                                in_spoken_language(persona_stall_keep_with_retain(true, &mut stall_engine, serial, kick_lang), Some(call_language.spoken())),
                                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                "gemini rotate stall keep send",
                            )
                            .await
                            {
                                Ok(()) => info!(
                                    "Persona stall keep nudge serial={serial} n={stall_keeps} why=farewell_cut_before_rotation"
                                ),
                                Err(e) => warn!("Persona stall keep send failed serial={serial}: {e:#}"),
                            }
                        } else if model_turn_pending {
                            // Forced switch while a reply was owed: ask for it on the new socket.
                            let _ = send_text_before_deadline(
                                &mut sink,
                                if errand.is_some() {
                                    crate::errands::resume_client_content()
                                } else {
                                    in_spoken_language(persona_resume_in(kick_lang), Some(call_language.spoken()))
                                },
                                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                "gemini rotate reply kick send",
                            )
                            .await;
                        }
                        info!(
                            "Gemini Live rotated serial={serial} n={rotations} took_ms={} was_dead={was_dead} forced={forced} activity_open={activity_open} pending={model_turn_pending} talk_s={} key={} model={}",
                            now.elapsed().as_millis(),
                            session_start.elapsed().as_secs(),
                            keys.label(key_try),
                            rotate_setup
                                .as_ref()
                                .unwrap_or(&setup)
                                .pointer("/setup/model")
                                .and_then(|m| m.as_str())
                                .unwrap_or("?")
                        );
                        if !stall_on {
                            rotate_setup = None;
                        }
                    }
                    Err(e) => {
                        rotate_fails += 1;
                        warn!(
                            "Gemini Live rotate failed serial={serial} n={n} fails={rotate_fails} dead={ws_dead}: {e:#}"
                        );
                        if ws_dead {
                            // `ws_dead` is only set when `!goodbye_pending` and
                            // immediately continues into this rotation block, so
                            // `goodbye_pending` cannot be armed here.
                            break SessionExit {
                                reason: end_reason,
                                force_hangup: false,
                                wait_playout: None,
                            };
                        }
                        // Old socket still up: try again a bit later.
                        rotate_retry_at = Some(tokio::time::Instant::now() + rotate_retry_after(rotate_fails));
                    }
                }
            }
        }

        // International call (persona mode): what the model says first is held
        // while the line stays quiet, and plays if it stays so; once the line talks
        // (the carrier's prompt) it is dropped, so is anything the model says during
        // the prompt, and the model's own 「喂？」 after it is the first thing heard.
        if let (Some(until), Some(since)) = (prompt_reply_until, prompt_tail_since) {
            let now = tokio::time::Instant::now();
            let quiet_for = (!activity_open)
                .then(|| last_caller_voice_at.map_or(Duration::MAX, |t| now.saturating_duration_since(t)));
            match prompt_tail_step(until, since, now, quiet_for, carrier_timing.quiet) {
                PromptTail::Talking(until) => prompt_reply_until = Some(until),
                PromptTail::Over(until) => {
                    prompt_reply_until = Some(until);
                    prompt_tail_since = None;
                    prompt_reply_voice_ms = 0;
                }
            }
        }
        if let Some(until) = prompt_reply_until {
            let now = tokio::time::Instant::now();
            if prompt_reply_step(until, now, model_generating || intl_gated_turn) == PromptReplyStep::Kick {
                prompt_reply_until = None;
                prompt_tail_since = None;
                let line_talking = activity_open
                    || last_caller_voice_at.is_some_and(|t| now.saturating_duration_since(t) < carrier_timing.quiet);
                let kick = kick_after_carrier_prompt(
                    false,
                    intl_kick_owed,
                    delivered_bytes.load(Ordering::Relaxed).max(downlink_pcm_bytes),
                    prebuf.is_empty(),
                    false,
                    first_delivery_kick_retried,
                    line_talking,
                );
                intl_kick_owed = false;
                if kick == PromptKick::Send {
                    match send_text_before_deadline(
                        &mut sink,
                        greets_kick_text.clone(),
                        now + KICK_SEND_TIMEOUT,
                        "gemini carrier-prompt greets kick send",
                    )
                    .await
                    {
                        Ok(()) => {
                            first_delivery_kick_retried = true;
                            info!("Gemini Live intl caller serial={serial} — nothing heard after the carrier prompt: greets kick sent");
                        }
                        Err(e) => warn!("Gemini Live carrier-prompt greets kick failed serial={serial}: {e:#}"),
                    }
                }
            }
        }
        if intl_gate != IntlGate::Open {
            let now = tokio::time::Instant::now();
            let quiet_for = (!activity_open)
                .then(|| last_caller_voice_at.map_or(Duration::MAX, |t| now.saturating_duration_since(t)));
            let step = intl_gate_step_quiet(intl_gate, now, caller_had_voice, quiet_for, carrier_timing.quiet);
            match step {
                IntlGateStep::Wait => {
                    first_delivery_deadline = first_delivery_deadline.max(now + FIRST_DELIVERY_TIMEOUT);
                }
                IntlGateStep::PromptStarted => {
                    carrier_prompt_until = Some(now + carrier_timing.span);
                    intl_gate = IntlGate::Prompt { until: now + carrier_timing.span };
                    let dropped_ms = pcm16_ms(prebuf.len() as u64, phone_sr);
                    prebuf.clear();
                    prebuf_chunks = 0;
                    let dropped = opening_mark
                        .map(|m| truncate_transcript(&transcript_out, m))
                        .unwrap_or_default();
                    out_tx_window.clear();
                    turn_out_text.clear();
                    turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                    first_delivery_deadline = first_delivery_deadline.max(now + FIRST_DELIVERY_TIMEOUT);
                    info!(
                        "Gemini Live intl caller serial={serial} — line talking before our opening (carrier prompt): dropped it ({dropped_ms}ms {dropped:?}); the model answers after the prompt",
                        dropped = Said(&dropped)
                    );
                }
                IntlGateStep::Play | IntlGateStep::PromptOver => {
                    intl_gate = IntlGate::Open;
                    let n = prebuf.len() as u64;
                    if n > 0 {
                        downlink_pcm_bytes = downlink_pcm_bytes.saturating_add(n);
                        on_downlink(std::mem::take(&mut prebuf));
                        first_downlink_at = Some(now);
                        audio_chunks_out = audio_chunks_out.saturating_add(prebuf_chunks);
                        last_activity_at = now;
                        // It was heard: its end is a turn like any other, its words stay.
                        intl_gated_turn = false;
                    }
                    prebuf_chunks = 0;
                    if step == IntlGateStep::Play {
                        info!(
                            "Gemini Live intl caller serial={serial} — no carrier prompt within {}ms: first AI audio played ({n} bytes)",
                            INTL_OPENING_HOLD.as_millis()
                        );
                    } else {
                        info!(
                            "Gemini Live intl caller serial={serial} — carrier prompt over (quiet={}ms): the model's audio plays",
                            quiet_for.map_or(0, |q| q.min(carrier_timing.span).as_millis())
                        );
                    }
                    // The first-audio watchdog starts now, not at pickup.
                    first_delivery_window_start = now;
                    first_delivery_deadline = now + FIRST_DELIVERY_TIMEOUT;
                    fd_grace = Duration::ZERO;
                    fd_tick = now;
                    if step == IntlGateStep::PromptOver {
                        // What the model made of the prompt never reached the line:
                        // nothing makes it speak again, so ask for the opening once.
                        // The span often runs out while the prompt's tail is still on the
                        // line: the model answers that tail when it ends, so the window
                        // opens anyway and lasts until the tail is over.
                        let line_talking = !quiet_for.is_some_and(|q| q >= carrier_timing.quiet);
                        let kick = kick_after_carrier_prompt(
                            true,
                            false,
                            delivered_bytes.load(Ordering::Relaxed).max(downlink_pcm_bytes),
                            n == 0,
                            model_generating || intl_gated_turn,
                            first_delivery_kick_retried,
                            false,
                        );
                        if kick != PromptKick::Skip {
                            prompt_reply_until = prompt_reply_window(step, now);
                            prompt_tail_since = line_talking.then_some(now);
                            prompt_reply_voice_ms = 0;
                            intl_kick_owed = true;
                            info!(
                                "Gemini Live intl caller serial={serial} — carrier prompt over (tail on the line={line_talking}, turn open={}): its answer is not played, greets kick follows",
                                kick == PromptKick::WaitForTurn
                            );
                        }
                    }
                }
            }
        }

        // The model cannot answer while the caller — or the carrier's international-
        // call prompt — is talking: pause the first-audio watchdog meanwhile instead
        // of killing a healthy socket (e.g. fresh session at 5 s, AI
        // first heard at 8.6 s).
        // An appointment's call-back: a reply the model generated before the
        // callee spoke plays once they do, or is dropped unheard (CallbackFloor).
        if cb_once {
            let now = tokio::time::Instant::now();
            let step = if std::mem::take(&mut cb_drop_now) {
                cb_floor.drop_step()
            } else {
                cb_floor.step(now)
            };
            match step {
                FloorStep::Wait => {}
                FloorStep::Play { over } => {
                    let n = prebuf.len() as u64;
                    if n > 0 {
                        downlink_pcm_bytes = downlink_pcm_bytes.saturating_add(n);
                        on_downlink(std::mem::take(&mut prebuf));
                        audio_chunks_out = audio_chunks_out.saturating_add(prebuf_chunks);
                        last_activity_at = now;
                        if first_downlink_at.is_none() {
                            first_downlink_at = Some(now);
                        }
                    }
                    prebuf_chunks = 0;
                    cb_held_mark = None;
                    if over {
                        // Its turnComplete went by while it was held.
                        model_turn_pending = false;
                    } else {
                        // The rest of this reply plays, and its end is a turn like any other.
                        intl_gated_turn = false;
                        play_head.set_generating(model_generating);
                    }
                    if persona && !goodbye_pending && caller_had_voice && looks_like_persona_closing(&cb_held_text) {
                        goodbye_pending = true;
                        end_reason = SessionEndReason::Goodbye;
                    }
                    info!(
                        "Gemini Live call-back serial={serial} — the callee spoke: the held reply plays ({}ms, ended={over}) n={} closing={goodbye_pending}",
                        pcm16_ms(n, phone_sr),
                        cb_floor.replies
                    );
                    cb_held_text.clear();
                }
                FloorStep::Drop { note } => {
                    let dropped_ms = pcm16_ms(prebuf.len() as u64, phone_sr);
                    prebuf.clear();
                    prebuf_chunks = 0;
                    let dropped = match (cb_held_mark.take(), transcript_out.as_ref()) {
                        (Some(mark), Some(buf)) => buf
                            .lock()
                            .map(|mut g| drop_ai_lines_after(&mut g, mark))
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    out_tx_window.clear();
                    turn_out_text.clear();
                    turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                    cb_held_text.clear();
                    // The model is told nobody heard it, so it does not count it as said.
                    let told = send_text_before_deadline(
                        &mut sink,
                        note,
                        now + KICK_SEND_TIMEOUT,
                        "gemini call-back unheard note send",
                    )
                    .await
                    .is_ok();
                    info!(
                        "Gemini Live call-back serial={serial} — the AI spoke with nobody speaking to it: dropped unheard ({dropped_ms}ms {dropped:?}) replies={} model_told={told}",
                        cb_floor.replies,
                        dropped = Said(&dropped)
                    );
                }
            }
        }
        // A call the phone dialed rings first; nobody for CALLBACK_RING_MAX ends
        // it. An appointment's call-back: Gemini hears silence until the callee
        // has picked up and spoken (their voice, not a ringing tone); then the
        // model gets its cue and the first-audio watchdog starts. An errand: the
        // other side's first words (a person, a voice menu or the carrier's
        // recording, which its script and checks tell apart) or the model
        // already answering them.
        if callback_waiting {
            let now = tokio::time::Instant::now();
            let kick = if cb_once { cb_floor.pickup() } else { None };
            let errand_heard = !cb_once
                && (!caller_text_all.trim().is_empty()
                    || delivered_bytes.load(Ordering::Relaxed) > 0
                    || (errand.is_some() && errand_callee.picked_up()));
            if kick.is_some() || errand_heard {
                callback_waiting = false;
                if errand_heard && errand.is_some() {
                    errand_heard_at = Some(now);
                }
                first_delivery_window_start = now;
                first_delivery_deadline = now + FIRST_DELIVERY_TIMEOUT;
                fd_grace = Duration::ZERO;
                if let Some(kick) = kick {
                    model_turn_pending = true;
                    reply_clock.disarm();
                    let sent = send_text_before_deadline(
                        &mut sink,
                        kick,
                        now + KICK_SEND_TIMEOUT,
                        "gemini call-back pickup kick send",
                    )
                    .await
                    .is_ok();
                    info!(
                        "Gemini Live call-back serial={serial} — the callee picked up and spoke: the AI says the answer now (cue sent={sent})"
                    );
                } else {
                    info!("Gemini Live call-back serial={serial} — the callee spoke; the AI may answer");
                }
                if let Some(e) = &errand {
                    e.picked_up();
                }
            } else if session_start.elapsed() >= CALLBACK_RING_MAX {
                info!(
                    "Gemini Live call-back serial={serial} — nobody spoke within {}s: no answer, hang up",
                    CALLBACK_RING_MAX.as_secs()
                );
                break SessionExit {
                    reason: SessionEndReason::CantCommunicate,
                    force_hangup: true,
                    wait_playout: None,
                };
            } else {
                first_delivery_deadline = now + FIRST_DELIVERY_TIMEOUT;
            }
        }
        // An errand's other side has picked up and spoken and the model is
        // still quiet: its cue now, once (it says to stay silent to a
        // recording), not 2.5 s later after the first-audio wait.
        // Output STT and the model's first (sometimes empty) audio packet
        // can both precede the first byte the paced player actually hands off.
        let opening_started = ai_turn_open || audio_chunks_out > 0 || !out_tx_window.trim().is_empty();
        let errand_busy =
            errand_menu_since.is_some() || errand_asking || !tool_open.is_empty() || goodbye_pending || errand_vm_silent;
        if let Some(at) = errand_heard_at.filter(|_| !opening_started && !errand_busy) {
            if errand_pickup_kick_due(
                last_caller_voice_at.unwrap_or(at).elapsed(),
                delivered_bytes.load(Ordering::Relaxed),
                activity_open,
                errand_pickup_kicked || first_delivery_kick_retried,
            ) {
                model_turn_pending = true;
                // Its reply gets the whole first-audio wait from here.
                first_delivery_window_start = tokio::time::Instant::now();
                first_delivery_deadline = first_delivery_window_start + FIRST_DELIVERY_TIMEOUT;
                fd_grace = Duration::ZERO;
                let sent = send_text_before_deadline(
                    &mut sink,
                    greets_kick_text.clone(),
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini errand pickup kick send",
                )
                .await
                .is_ok();
                errand_pickup_kicked = sent;
                if !sent {
                    errand_heard_at = None; // leave recovery to the bounded watchdog
                }
                info!("Gemini Live errand serial={serial} — they picked up and spoke, the AI is quiet: cue sent={sent}");
            }
        }
        let fd_now = tokio::time::Instant::now();
        if delivered_bytes.load(Ordering::Relaxed) == 0 && !callback_waiting {
            let caller_busy = first_delivery_paused(
                activity_open,
                last_caller_voice_at.map_or(false, |t| t.elapsed() < FIRST_DELIVERY_CALLER_HOLD),
                tool_open.len(),
            );
            if caller_busy && fd_grace < FIRST_DELIVERY_CALLER_GRACE_MAX {
                fd_grace = (fd_grace + fd_now.saturating_duration_since(fd_tick))
                    .min(FIRST_DELIVERY_CALLER_GRACE_MAX);
                first_delivery_deadline =
                    first_delivery_window_start + FIRST_DELIVERY_TIMEOUT + fd_grace;
            }
        }
        fd_tick = fd_now;
        // An errand on a voice menu, or a caller talking continuously: pause first-delivery kicks/timeouts.
        let caller_talking = activity_open
            || last_caller_voice_at.is_some_and(|t| t.elapsed() < FIRST_DELIVERY_CALLER_HOLD);
        let fd_action = if intl_gate != IntlGate::Open
            || callback_waiting
            || (errand.is_some() && errand_busy)
            || (delivered_bytes.load(Ordering::Relaxed) == 0 && caller_talking)
        {
            FirstDeliveryAction::Wait
        } else {
            first_delivery_action(
                delivered_bytes.load(Ordering::Relaxed),
                first_delivery_window_start.elapsed().saturating_sub(fd_grace),
                first_delivery_kick_retried || errand_pickup_kicked || (errand.is_some() && opening_started),
            )
        };
        match fd_action {
            FirstDeliveryAction::Wait => {}
            FirstDeliveryAction::RetryKick => {
                send_kick(
                    &mut sink,
                    greets_kick_text.clone(),
                    first_delivery_deadline,
                    "gemini first-delivery retry kick send",
                )
                .await?;
                first_delivery_kick_retried = true;
                warn!(
                    "Gemini Live no delivered audio after {}ms serial={serial} -- retry greets kick once (absolute fail at {}ms, caller grace {}ms)",
                    FIRST_DELIVERY_RETRY_AFTER.as_millis(),
                    FIRST_DELIVERY_TIMEOUT.as_millis(),
                    fd_grace.as_millis()
                );
            }
            FirstDeliveryAction::Fail => {
                bail!(
                    "gemini first delivered audio timeout after retry serial={serial} total_wait_ms={}",
                    (FIRST_DELIVERY_TIMEOUT + fd_grace).as_millis()
                );
            }
        }

        // Intent may be armed from STT mid-utterance; PLAY only after the paced
        // player has drained this turn (+ idle), then hangup_delay, then WAV.
        // Caller said bye first: let the model answer it (「好，掰掰」) before
        // the clock may run — it used to hang up ~1 s after the caller's bye,
        // cutting the AI's farewell. Same while a reply after
        // our closing is still undecided (farewell or new content).
        // A shop may hang up after saying goodbye without waiting for a
        // reply. Count the quiet while waiting for our model toward the delay
        // too. Fresh speech, a tool or any reply still requires a full drain.
        let await_errand_reply = errand.is_some() && bye_from_caller && !post_arm_talk
            && audio_chunks_out == chunks_at_last_caller_eou;
        let post_arm_replied = turns_done > post_arm_turn
            && audio_chunks_out > chunks_at_last_caller_eou.max(post_arm_chunks);
        let waiting_model_reply = goodbye_pending
            && !await_errand_reply
            && goodbye_waits_on_model(
                bye_from_caller,
                post_arm_talk,
                if post_arm_talk { post_arm_replied } else { audio_chunks_out > chunks_at_last_caller_eou },
                post_arm_at.or(last_caller_eou_at).map(|t| t.elapsed()),
            );
        // Persona: our own 掰掰 does not end the call — hold the line until the
        // caller says bye / wraps up, or stays quiet PERSONA_BYE_SILENCE after it.
        // An errand call is ours: the AI's own goodbye ends it.
        let quiet_after_bye = play_head.drained_for(PERSONA_BYE_SILENCE, PLAYER_DRAIN_SLACK_BYTES)
            && last_caller_voice_at.map_or(true, |t| t.elapsed() >= PERSONA_BYE_SILENCE);
        let awaiting_caller_bye = persona
            && errand.is_none()
            && goodbye_pending
            && !wrap_up_sent
            && awaits_caller_bye(caller_end_signal, quiet_after_bye);
        if awaiting_caller_bye && !await_bye_logged {
            await_bye_logged = true;
            info!(
                "Persona: AI said bye, caller has not — hold the line for their bye or {}s of silence serial={serial}",
                PERSONA_BYE_SILENCE.as_secs()
            );
        }
        // Farewells exchanged on the caller's announced end: their own bye
        // usually follows — the line stays open a moment for it, then the call
        // ends on the quiet (it used to end while their 「拜拜」 was on its way).
        let awaiting_exchange_bye = persona
            && errand.is_none()
            && goodbye_pending
            && !wrap_up_sent
            && closing_sm.awaits_caller_bye()
            && !(play_head.drained_for(PERSONA_EXCHANGE_BYE_WAIT, PLAYER_DRAIN_SLACK_BYTES)
                && last_caller_voice_at.map_or(true, |t| t.elapsed() >= PERSONA_EXCHANGE_BYE_WAIT));
        if awaiting_exchange_bye && !await_exchange_bye_logged {
            await_exchange_bye_logged = true;
            info!(
                "Persona: farewells exchanged, the caller's own bye not yet — hold the line up to {}ms of quiet for it serial={serial}",
                PERSONA_EXCHANGE_BYE_WAIT.as_millis()
            );
        }
        ask_reply_due = ask_reply_due.filter(|(until, said)| tokio::time::Instant::now() < *until && audio_chunks_out == *said);
        // An errand: what is still to be said goes first ([`answer_out`]), to a person.
        let owes_first = errand.is_some()
            && goodbye_pending
            && !wrap_up_sent
            && errand_menu_since.is_none()
            && errand_carrier.is_none()
            && !(errand_queue || errand_voicemail || errand_vm_silent)
            && answer_out.before_goodbye(bye_from_caller || caller_end_signal);
        let player_idle = goodbye_clock_may_run(
            play_head.drained_for(
                Duration::from_millis(RELAY_AUDIO_IDLE_MS),
                PLAYER_DRAIN_SLACK_BYTES,
            ),
            activity_open,
            // A function call open: the model still has something to say.
            waiting_model_reply || awaiting_caller_bye || awaiting_exchange_bye || !tool_open.is_empty() || errand_asking
                || (errand.is_some() && model_generating)
                || owes_first
                || ask_reply_due.is_some()
                // A reply to their price is held or asked for again: not closed on that quiet.
                || offer_hold.busy(tokio::time::Instant::now())
                // Nor is the goodbye asked for in place of a stopped reply cut off.
                || reply_redo.busy(tokio::time::Instant::now()),
        );
        let now = tokio::time::Instant::now();
        let clock_was = output_goodbye_at.is_some();
        // Our own bye ending the call on the quiet after it: that quiet counts.
        let hangup_delay = hangup_delay_left(
            Duration::from_millis(if await_errand_reply { hangup_delay_ms.max(1_500) } else { hangup_delay_ms }),
            persona && errand.is_none() && !wrap_up_sent && !caller_end_signal && !bye_from_caller && quiet_after_bye,
        );
        // They have it wrong as they leave, and the AI has just said so: their word on it counts.
        let put_right = errand.as_ref().filter(|_| goodbye_pending && bye_from_caller && !await_errand_reply && audio_chunks_out > chunks_at_last_caller_eou && !turn_ends_with_closing(&ai_reply_text));
        let hangup_delay = if put_right.is_some_and(|e| e.answers_goodbye_with_news()) { hangup_delay.max(PUT_RIGHT_WAIT) } else { hangup_delay };
        if !goodbye_pending {
            asked_before_bye = None;
        }
        let asked_first = errand.as_ref()
            .filter(|_| goodbye_pending && !bye_from_caller && !caller_end_signal && !wrap_up_sent && !post_arm_talk && errand_byes < 2)
            .is_some_and(|e| *asked_before_bye.get_or_insert_with(|| e.they_asked_last()));
        let hangup_delay = if asked_first { hangup_delay.max(ANSWERED_BYE_WAIT) } else { hangup_delay };
        let fire_wav = tick_goodbye_play_clock(
            goodbye_pending,
            player_idle,
            hangup_delay,
            now,
            &mut output_goodbye_at,
        );
        let errand_over = errand.is_some()
            && goodbye_pending
            && !owes_first
            && tool_open.is_empty()
            && !errand_asking
            && !model_generating
            && ask_reply_due.is_none()
            && errand_is_over(errand_byes, play_head.drained_for(Duration::from_millis(RELAY_AUDIO_IDLE_MS), PLAYER_DRAIN_SLACK_BYTES), activity_open || post_arm_talk);
        let fire_wav = fire_wav || errand_over;
        if goodbye_pending && !clock_was && output_goodbye_at.is_some() {
            info!(
                "Goodbye play clock start (player drained) serial={serial} queued={} — wait {}ms then WAV"
            , play_head.queued(), hangup_delay.as_millis());
            if let Some(t) = &hangup_timer {
                info!("closing_hangup_timer ms={} region={}", t.ms, t.region);
                if t.from_setting {
                    info!("Hangup timer is the owner's setting goodbye_hangup_delay_ms serial={serial} — the regional default is not used");
                }
            }
        } else if goodbye_pending && clock_was && output_goodbye_at.is_none() {
            info!(
                "Goodbye play clock reset (downlink playing / caller talking) serial={serial} queued={} outbound={} activity_open={activity_open}"
            , play_head.queued(), play_head.is_outbound());
        }
        if fire_wav
            && persona
            && !callback
            && !wrap_up_sent
            && !bye_from_caller
            && only_carrier_prompt_so_far(&caller_text_all, carrier_prompt_until, last_caller_voice_at)
        {
            // Input STT of the carrier prompt landed after the closing was armed.
            goodbye_pending = false;
            output_goodbye_at = None;
            end_reason = SessionEndReason::WsClosed;
            info!(
                "Persona hangup cancelled serial={serial} — caller only played the carrier international-call prompt"
            );
        } else if fire_wav
            && persona
            && errand.is_none()
            && !wrap_up_sent
            && (bye_from_caller || caller_end_signal)
            && !bye_answers_reply
            && audio_chunks_out > chunks_at_last_caller_eou
            && crate::end_call::ends_on_question(&ai_reply_text)
        {
            // The words of its question came in only after its turn had ended
            // (on_turn_complete reads them when they are in time).
            goodbye_pending = false;
            bye_from_caller = false;
            caller_end_signal = false;
            output_goodbye_at = None;
            end_reason = SessionEndReason::WsClosed;
            in_tx_window.clear();
            closing_sm.ai_asked();
            info!("Persona closing withdrawn (the AI's answer to it asks something) serial={serial} — wait for the caller's answer");
        } else if fire_wav
            && persona
            && !wrap_up_sent
            // The caller saying bye is leaving — hang up, unless the AI asked
            // them something (above).
            && !bye_from_caller
            && !caller_end_signal
            // No STT for the AI's turn yet: trust the closing that armed this.
            && !out_tx_window.trim().is_empty()
            && !turn_ends_with_closing(&out_tx_window)
        {
            // Armed on 「拜拜」/「先這樣」 mid-sentence (stalling, or a long call
            // with no time limit) — not a goodbye.
            goodbye_pending = false;
            bye_from_caller = false;
            output_goodbye_at = None;
            end_reason = SessionEndReason::WsClosed;
            let tail: String = out_tx_window
                .chars()
                .rev()
                .take(24)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            info!(
                "Persona: AI turn does not end on a farewell — keep talking serial={serial} stall={stall_on} tail={tail}",
                tail = Said(&tail)
            );
        } else if fire_wav {
            if persona {
                closing_sm.hangup(if caller_end_signal || bye_from_caller { "caller_closed_timer" } else { "ai_bye_quiet_timer" });
            }
            info!(
                "Gemini Live goodbye play clock elapsed serial={serial} queued={} outbound={} — hangup after player drain"
            , play_head.queued(), play_head.is_outbound());
            break SessionExit {
                reason: SessionEndReason::Goodbye,
                force_hangup: true,
                wait_playout: None,
            };
        }

        if goodbye_pending != prev_goodbye_pending {
            voice_since_arm_ms = 0;
            prev_goodbye_pending = goodbye_pending;
            if !goodbye_pending {
                post_arm_talk = false;
                errand_byes = 0;
                post_arm_chunks = 0;
                post_arm_turn = 0;
                post_arm_at = None;
                await_bye_logged = false;
                await_exchange_bye_logged = false;
            }
        }

        // end_call accepted: the line closes once our last words have played and
        // it has stayed quiet end_call::GRACE; the caller speaking again cancels it,
        // and so does the call turning out to be a sales or scam call to stall.
        if let Some(p) = end_call_pending {
            let caller_spoke = activity_open || local_eou_sent > p.eou_at_accept;
            let view = crate::end_call::PendingView {
                since_accept: p.accepted_at.elapsed(),
                caller_spoke,
                caller_talking: activity_open,
                caller_settled: last_caller_voice_at.map_or(true, |t| t.elapsed() >= crate::end_call::BYE_SETTLE),
                ai_busy: model_generating || reply_redo.awaited() || !play_head.speech_left(phone_sr).is_zero(),
                ai_spoke: p.spoke_before || audio_chunks_out > p.audio_at_accept,
                // An errand's question anywhere in its last words waits for the answer.
                ai_asked: if errand.is_some() {
                    crate::errands::asks_before_bye(&ai_reply_text)
                } else {
                    crate::end_call::ends_on_question(&ai_reply_text)
                },
                quiet_for_grace: play_head.drained_for(crate::end_call::GRACE, PLAYER_DRAIN_SLACK_BYTES),
                quiet_for_close: play_head.drained_for(crate::end_call::QUIET_CLOSE, PLAYER_DRAIN_SLACK_BYTES)
                    && last_caller_voice_at.map_or(true, |t| t.elapsed() >= crate::end_call::QUIET_CLOSE),
                // Their words after the accept count once a piece of their transcript has come
                // in since: the transcript can trail the voice detection.
                caller_done: crate::end_call::caller_done(
                    &closing_sm,
                    caller_spoke,
                    closing_sm.caller_updates() > p.transcripts_at_accept,
                ),
                stalling: stall_on || live_is_stall,
            };
            match crate::end_call::step(&view) {
                crate::end_call::Step::Wait => {}
                crate::end_call::Step::Withdraw => {
                    end_call_pending = None;
                    info!(
                        "end_call withdrawn serial={serial} reason={} after_ms={} — our last words ask the caller something, their answer comes first",
                        p.reason,
                        view.since_accept.as_millis()
                    );
                }
                crate::end_call::Step::Cancel => {
                    end_call_pending = None;
                    info!(
                        "end_call cancelled serial={serial} reason={} after_ms={} — the caller spoke again, the call goes on",
                        p.reason,
                        view.since_accept.as_millis()
                    );
                }
                crate::end_call::Step::Stalled => {
                    end_call_pending = None;
                    info!(
                        "end_call dropped serial={serial} reason={} after_ms={} — the call is being stalled now, the line stays open",
                        p.reason,
                        view.since_accept.as_millis()
                    );
                }
                crate::end_call::Step::HangUp => {
                    closing_sm.hangup("end_call");
                    break SessionExit {
                        reason: SessionEndReason::Goodbye,
                        force_hangup: true,
                        wait_playout: Some(PlayoutWaitLog::EndCall {
                            reason: p.reason,
                            after_ms: view.since_accept.as_millis(),
                            ai_spoke: view.ai_spoke,
                            caller_done: view.caller_done,
                            quiet_ms: if view.quiet_for_close {
                                crate::end_call::QUIET_CLOSE
                            } else {
                                crate::end_call::GRACE
                            }
                            .as_millis(),
                        }),
                    };
                }
            }
        }
        // The closing was called off (the caller spoke again, our words asked
        // something, the call is being stalled): the model's next turn is owed.
        if closing_guard && !goodbye_pending && end_call_pending.is_none() {
            closing_guard = false;
            repeat_guard.clear();
        }

        // Wall-clock max talk time → agent will play goodbye WAV (persona: plain hangup).
        // Not while the phone dials the owner for a whitelist urgent call.
        if session_start.elapsed() >= Duration::from_secs(max_secs)
            && !urgent_ctl.as_ref().is_some_and(|c| c.ai_quiet())
        {
            break SessionExit {
                reason: SessionEndReason::MaxDuration,
                force_hangup: true,
                wait_playout: Some(PlayoutWaitLog::MaxDuration { max_secs, stall_on }),
            };
        }

        // Persona: near the safety cap, tell the model to say it has other things
        // to do. Wait for a gap (caller not talking, model audio drained) unless
        // forced.
        if (persona || errand.is_some()) && !wrap_up_sent && !goodbye_pending {
            let talk = session_start.elapsed();
            let gap = !activity_open
                && play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES);
            if talk >= Duration::from_secs(wrap_force_secs)
                || (talk >= Duration::from_secs(wrap_secs) && gap)
            {
                wrap_up_sent = true;
                repeat_guard.clear();
                let nudge = if stall_on {
                    in_spoken_language(persona_stall_wrap_up_in(kick_lang, scope_region), Some(call_language.spoken()))
                } else if errand.is_some() {
                    crate::errands::wrap_up_client_content()
                } else {
                    in_spoken_language(persona_wrap_up_in(kick_lang), Some(call_language.spoken()))
                };
                model_turn_pending = true;
                reply_clock.disarm();
                match send_text_before_deadline(
                    &mut sink,
                    nudge,
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini persona wrap-up send",
                )
                .await
                {
                    Ok(()) => info!(
                        "Persona wrap-up nudge sent serial={serial} talk_s={} gap={gap} stall={stall_on}",
                        talk.as_secs()
                    ),
                    Err(e) => warn!("Persona wrap-up send failed serial={serial}: {e:#}"),
                }
                out_tx_window.clear();
                last_activity_at = tokio::time::Instant::now();
            }
        }
        // An errand going round in circles ([errands::SameLine]): told to say
        // goodbye; the same line once more after that ends the call.
        if circling != crate::errands::Circling::No {
            if wrap_up_sent || goodbye_pending || crate::errands::says_something_new(&store_turn_text) {
                circling = crate::errands::Circling::No;
            } else if !activity_open && !model_generating && play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES) {
                let over = std::mem::replace(&mut circling, crate::errands::Circling::No) == crate::errands::Circling::End;
                info!("Gemini Live errand going round in circles serial={serial} end={over}");
                if over {
                    break SessionExit { reason: SessionEndReason::Goodbye, force_hangup: true, wait_playout: None };
                }
                repeat_guard.clear();
                model_turn_pending = true;
                reply_clock.disarm();
                if let Err(e) = send_text_before_deadline(
                    &mut sink,
                    crate::errands::same_line_client_content(),
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini errand same-line send",
                )
                .await
                {
                    warn!("Gemini Live errand same-line note failed serial={serial}: {e:#}");
                }
                last_activity_at = tokio::time::Instant::now();
            }
        }
        // Stalling: the caller said bye. If the model answered by itself its turn is
        // checked at turnComplete; if it stays quiet it is told to hold them.
        if let Some(due) = stall_keep_due {
            if wrap_up_sent || ivr_since.is_some() || audio_chunks_out > stall_keep_chunks {
                stall_keep_due = None;
            } else if tokio::time::Instant::now() >= due
                && !activity_open
                && !model_generating
                && play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES)
            {
                stall_keep_due = None;
                if stall_keeps < STALL_KEEP_MAX {
                    stall_keeps += 1;
                    model_turn_pending = true;
                    reply_clock.disarm();
                    stall_tx.clear();
                    match send_text_before_deadline(
                        &mut sink,
                        in_spoken_language(persona_stall_keep_with_retain(false, &mut stall_engine, serial, kick_lang), Some(call_language.spoken())),
                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                        "gemini persona stall keep send",
                    )
                    .await
                    {
                        Ok(()) => info!(
                            "Persona stall keep nudge serial={serial} n={stall_keeps} why=caller_bye_unanswered"
                        ),
                        Err(e) => warn!("Persona stall keep send failed serial={serial}: {e:#}"),
                    }
                    last_activity_at = tokio::time::Instant::now();
                }
            }
        }
        // An appointment's call-back: the answer has been given and nobody has
        // said anything since (both sides quiet CALLBACK_DONE_QUIET; the answer
        // ends on a goodbye), or the last reply a call-back may have is over:
        // hang up. Never an errand's call (Outbound::answers_once).
        if let Some(quiet) = cb_floor.done_after().filter(|_| cb_once) {
            if !cb_floor.on_line
                && !activity_open
                && tool_open.is_empty()
                && play_head.drained_for(quiet, PLAYER_DRAIN_SLACK_BYTES)
                && last_caller_voice_at.map_or(true, |t| t.elapsed() >= quiet)
            {
                info!(
                    "Gemini Live call-back serial={serial} — answer given, line quiet {}ms replies={}: hang up",
                    quiet.as_millis(),
                    cb_floor.replies
                );
                break SessionExit {
                    reason: SessionEndReason::Goodbye,
                    force_hangup: true,
                    wait_playout: None,
                };
            }
        }
        // The quiet-line clocks run from when the phone has played our last words:
        // the model sends a reply faster than it is spoken, and the phone holds up
        // to ~1 s of it.
        let ai_playing = !play_head.speech_left(phone_sr).is_zero();
        if ai_playing {
            last_activity_at = tokio::time::Instant::now();
        }
        // No caller speech long after our words have played → cannot
        // communicate. Our "still there?" only pauses that wait: started over by
        // it, a dead line would be held far longer.
        let now = tokio::time::Instant::now();
        if still_there_turn.is_some_and(|n| turns_done > n && !ai_playing && !model_generating) {
            still_there_turn = None;
        }
        if let Some(t0) = first_downlink_at {
            let from = no_voice_from.get_or_insert(t0);
            if ai_playing {
                *from = match still_there_turn {
                    Some(_) => *from + now.saturating_duration_since(no_voice_tick),
                    None => now,
                };
            }
            if !caller_had_voice && from.elapsed() >= Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS) {
                break SessionExit {
                    reason: SessionEndReason::CantCommunicate,
                    force_hangup: true,
                    wait_playout: Some(PlayoutWaitLog::NoCallerVoice),
                };
            }
        }
        no_voice_tick = now;
        // Persona: a silent line ("let me transfer you, please hold", "let me check") gets
        // 「喂？還在嗎？」 first instead of a hangup. Stalling does not wait that long:
        // a few quiet seconds after our reply has played out and the model asks
        // the next question itself. The caller asked us to hold on: the question
        // waits longer, and stalling waits for them to speak again.
        let idle = last_activity_at.elapsed();
        let (quiet_nudge_secs, quiet_end_secs) = if caller_hold {
            (PERSONA_HOLD_NUDGE_SECS, PERSONA_HOLD_END_SECS)
        } else {
            (PERSONA_IDLE_NUDGE_SECS, PERSONA_IDLE_END_SECS)
        };
        // One at a time: the model has answered the last nudge and the line has
        // been quiet again since (they all went out at once on the first try).
        let stall_quiet = stall_on
            && !wrap_up_sent
            && !caller_hold
            && stall_keep_due.is_none()
            && !stall_keep_after_turn
            && idle_nudges < PERSONA_STALL_IDLE_NUDGES_MAX
            && stall_nudge_chunks.map_or(true, |c| audio_chunks_out > c)
            && stall_nudge_at
                .map_or(true, |t| t.elapsed() >= Duration::from_secs(PERSONA_STALL_IDLE_NUDGE_SECS))
            && !activity_open
            && !model_generating
            && play_head.drained_for(
                Duration::from_secs(PERSONA_STALL_IDLE_NUDGE_SECS + 1),
                PLAYER_DRAIN_SLACK_BYTES,
            )
            && last_caller_voice_at
                .map_or(true, |t| t.elapsed() >= Duration::from_secs(PERSONA_STALL_IDLE_NUDGE_SECS));
        // Our reply has played out and nothing is coming (stalling checks the same).
        let plain_quiet = !stall_on
            && idle_nudges < PERSONA_IDLE_NUDGES_MAX
            && idle >= Duration::from_secs(quiet_nudge_secs)
            && !activity_open
            && !model_generating
            && !ai_playing
            && play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES);
        // The caller finished a turn and the AI has said nothing: one light nudge
        // per turn to pick it up (stalling has its own above; the 15 s one below
        // is for a line where nobody speaks).
        let cold_view = crate::end_call::ColdView {
            on: persona && !cb_once,
            stalling: stall_on,
            busy: first_downlink_at.is_none()
                || activity_open
                || model_generating
                || ai_playing
                || goodbye_pending
                || end_call_pending.is_some()
                || wrap_up_sent
                || caller_hold
                || !tool_open.is_empty()
                || errand_asking
                // A reply is on its way and is being looked at: told to speak now, the model
                // dropped it half made and began again.
                || voice_floor.as_ref().is_some_and(voice_floor::VoiceFloor::holding)
                || (errand.is_some() && (ai_turn_open || errand_menu_since.is_some() || errand_vm_at.is_some()
                    || idle < crate::end_call::COLD_GAP || caller_turn_text.trim().is_empty()))
                || ivr_since.is_some()
                || urgent_ctl.as_ref().is_some_and(|c| c.ai_quiet())
                || !play_head.drained_for(Duration::from_millis(300), PLAYER_DRAIN_SLACK_BYTES),
            eou_n: local_eou_sent,
            since_eou: last_caller_eou_at.map(|t| t.elapsed()),
            ai_spoke_since_eou: audio_chunks_out > chunks_at_last_caller_eou,
            model_done_since_eou: turns_done > turns_at_last_caller_eou,
        };
        // A quiet question can only follow a reply, and expires on the
        // next voice activity or model audio. Use the same recovery clock
        // without consuming the next real VAD turn's sequence number.
        let soft = errand_soft_question.is_some();
        let cold_view = if let Some((at, turns)) = errand_soft_question {
            crate::end_call::ColdView {
                busy: cold_view.busy || soft_gap_sent,
                eou_n: local_eou_sent + 1,
                since_eou: Some(at.elapsed()),
                ai_spoke_since_eou: false,
                model_done_since_eou: turns_done > turns,
                ..cold_view
            }
        } else {
            cold_view
        };
        if cold_gap.due(&cold_view) {
            if soft {
                soft_gap_sent = true;
            } else {
                cold_gap.sent(local_eou_sent);
            }
            model_turn_pending = true;
            reply_clock.disarm();
            repeat_guard.clear();
            match send_text_before_deadline(
                &mut sink,
                if errand.is_some() {
                    // Without it a call in Lao was answered in the note's English.
                    in_spoken_language(crate::errands::resume_client_content(), Some(call_language.spoken()))
                } else {
                    in_spoken_language(persona_cold_in(kick_lang), Some(call_language.spoken()))
                },
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini persona cold-gap nudge send",
            )
            .await
            {
                Ok(()) => info!(
                    "Persona cold-gap nudge serial={serial} eou_n={local_eou_sent} gap_ms={} model_done={}",
                    cold_view.since_eou.map_or(0, |d| d.as_millis()),
                    cold_view.model_done_since_eou
                ),
                Err(e) => warn!("Persona cold-gap nudge failed serial={serial}: {e:#}"),
            }
            last_activity_at = tokio::time::Instant::now();
        }
        // An errand's voicemail: the AI has left its message and the line has
        // stayed quiet since — closed, not asked whether anyone is still there.
        // With no message to leave, nothing is said: closed once the recording is quiet.
        if errand_vm_at.is_some_and(|at| audio_chunks_out > at || errand_vm_silent)
            && !activity_open
            && !model_generating
            && !ai_playing
            && play_head.drained_for(ERRAND_VM_QUIET, PLAYER_DRAIN_SLACK_BYTES)
            && last_caller_voice_at.map_or(true, |t| t.elapsed() >= ERRAND_VM_QUIET)
            && !(answer_out.correcting(tokio::time::Instant::now()) || reply_redo.awaited())
        {
            if persona {
                closing_sm.hangup(if errand_vm_silent { "errand_voicemail_silent" } else { "errand_voicemail_left" });
            }
            if errand_vm_silent {
                // What the owner typed meanwhile reaches nobody (as on any voicemail below).
                errand_says_waiting.clear();
                owner_notes_drop(serial);
                info!("Errand call: voicemail, no message asked for and none left serial={serial} — hang up");
            } else {
                info!("Errand call: the message is left on voicemail serial={serial} — hang up");
            }
            break SessionExit {
                reason: SessionEndReason::Goodbye,
                force_hangup: true,
                wait_playout: None,
            };
        }
        // They are saying goodbye while the owner is asked: the line is kept for the
        // answer a few seconds, never longer. The question stays with the owner.
        if let Some(until) = ask_leaving_until {
            let open = errand.as_ref().is_some_and(|e| e.question_open());
            if !open || !goodbye_pending {
                // Answered, or they went on talking: the usual wait again.
                ask_leaving_until = None;
                ask_stay_due = false;
            } else if tokio::time::Instant::now() >= until {
                ask_leaving_until = None;
                ask_stay_due = false;
                if errand.as_ref().is_some_and(|e| e.close_question()) {
                    info!("Errand: no answer from the owner while the other side was leaving — closed serial={serial}");
                }
            } else if ask_stay_due && !activity_open {
                ask_stay_due = false;
                // The AI has already begun its own answer to their goodbye: the
                // script has told it to say that it is asking.
                if !model_generating && !ai_playing {
                    model_turn_pending = true;
                    reply_clock.disarm();
                    match send_text_before_deadline(
                        &mut sink,
                        crate::errands::stay_client_content(errand_as_owner),
                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                        "gemini errand stay note send",
                    )
                    .await
                    {
                        Ok(()) => info!("Gemini Live errand asked them to stay for the owner's answer serial={serial}"),
                        Err(e) => warn!("Gemini Live errand stay note failed serial={serial}: {e:#}"),
                    }
                }
            }
        }
        // A delivered question, the shop just asked again, and the AI has said
        // nothing for a few seconds: one short reply that it is asking the owner.
        // Not the quiet-line nudge, and not one of the eight still-asking notes.
        let chase_key = ask_waiting.iter().find(|k| !ask_not_delivered.contains(k.as_str())).cloned();
        if chase_key.is_none() {
            shop_chase_at = None;
        }
        let chase_quiet = shop_chase_at.map(|t| t.elapsed()).unwrap_or_default();
        let chase_spoke = shop_chase_at.is_some() && (audio_chunks_out > shop_chase_chunks || model_generating || ai_playing);
        if crate::errands::chase_reply_due(
            chase_key.is_some(),
            shop_chase_at.is_some(),
            false,
            chase_spoke,
            chase_quiet,
            chase_key.as_ref().is_some_and(|k| chase_sent.contains(k)),
        ) {
            if let Some(k) = chase_key {
                chase_sent.insert(k);
                shop_chase_at = None;
                model_turn_pending = true;
                reply_clock.disarm();
                match send_text_before_deadline(
                    &mut sink,
                    crate::errands::chase_reply_context(errand_as_owner, errand_lang),
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini errand chase reply send",
                )
                .await
                {
                    Ok(()) => info!("Gemini Live errand chase reply serial={serial} n={}", chase_sent.len()),
                    Err(e) => warn!("Gemini Live errand chase reply failed serial={serial}: {e:#}"),
                }
                last_activity_at = tokio::time::Instant::now();
            }
        }
        // A function call open (appointments) is not a quiet line; a recording gets no
        // nudge; nor does an appointment's call-back (the AI talks only when the
        // callee has). An errand's call does get one, but not on voicemail.
        if persona
            && !cb_once
            && first_downlink_at.is_some()
            && !goodbye_pending
            && tool_open.is_empty()
            && !errand_asking
            && errand_vm_at.is_none()
            && errand_menu_since.is_none()
            && ivr_since.is_none()
            && !urgent_ctl.as_ref().is_some_and(|c| c.ai_quiet())
            && (stall_quiet || plain_quiet)
        {
            idle_nudges += 1;
            still_there_turn = Some(turns_done);
            model_turn_pending = true;
            reply_clock.disarm();
            // The nudge asks for a turn: it is no repeat.
            repeat_guard.clear();
            stall_tx.clear();
            let nudge = if errand.is_some() {
                crate::errands::note_client_content(crate::errands::Note::Idle)
            } else if stall_quiet {
                stall_nudge_chunks = Some(audio_chunks_out);
                stall_nudge_at = Some(tokio::time::Instant::now());
                in_spoken_language(persona_stall_idle_in(kick_lang), Some(call_language.spoken()))
            } else {
                in_spoken_language(persona_idle_in(kick_lang), Some(call_language.spoken()))
            };
            match send_text_before_deadline(
                &mut sink,
                nudge,
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini persona idle nudge send",
            )
            .await
            {
                Ok(()) => info!(
                    "Persona idle nudge serial={serial} n={idle_nudges} idle_s={} stall={stall_on} caller_hold={caller_hold}",
                    idle.as_secs()
                ),
                Err(e) => warn!("Persona idle nudge failed serial={serial}: {e:#}"),
            }
            last_activity_at = tokio::time::Instant::now();
        }
        // Settle a deferred opening follow-up once its wait limit expires, and
        // deliver any owed language switch or drift reminder in a safe pause.
        if !model_generating {
            let now_lang = tokio::time::Instant::now();
            if let Some(mut followup) = opening_followup.take_if(|f| {
                f.settle_deadline.is_some_and(|due| now_lang >= due)
            }) {
                followup.collect(&mut caller_recent);
                caller_tx_finished = false;
                if lang_notes.settle_opening_followup(&mut call_language, followup, serial, false) {
                    sync_closing_language(
                        &call_language,
                        &mut closing_sm,
                        closing_lang_opened,
                        persona,
                        errand.is_none(),
                        goodbye_hangup_delay_ms,
                        &mut hangup_delay_ms,
                        &mut hangup_timer,
                        serial,
                    );
                }
            }
            let can_tell_now = persona
                && !model_turn_pending
                && !activity_open
                && !goodbye_pending
                && ivr_since.is_none();
            lang_notes
                .flush(&mut sink, serial, switch_note_lang, cantonese, call_region, &mut call_language, can_tell_now)
                .await;
            // Morning turned to afternoon, or the call goes on past midnight.
            if can_tell_now && turns_done > 0 && !ai_turn_open && tool_open.is_empty() && hour_looked_at.elapsed() >= HOUR_LOOK_EVERY {
                hour_looked_at = tokio::time::Instant::now();
                let part = hour::now_part(errand.as_deref());
                if let Some(p) = part.filter(|_| part != hour_told) {
                    // Told once: the next session has it too.
                    hour_told = part;
                    match send_text_before_deadline(
                        &mut sink,
                        crate::stall_script::client_note(&crate::prompts::hour_note(switch_note_lang, p)),
                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                        "gemini part of the day note send",
                    )
                    .await
                    {
                        Ok(()) => info!("Gemini Live told the part of the day serial={serial} part={p:?}"),
                        Err(e) => warn!("Gemini Live part of the day note failed serial={serial}: {e:#}"),
                    }
                }
            }
        }
        // The part of the call from before its line dropped, when the AI could not be told
        // of it before the opening, or is on a new socket: context only, between its turns
        // and before the caller speaks where that is possible.
        if !line_back_told
            && !stall_on
            && (turns_done > 0 || warm_opening_done || rotations > 0)
            && !model_generating
            && !ai_turn_open
            && !model_turn_pending
            && !activity_open
            && !goodbye_pending
            && tool_open.is_empty()
            && ivr_since.is_none()
            && line_back_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t)
        {
            if let Some(a) = appt.as_ref().filter(|a| a.book.came_back()) {
                line_back_told = tell_line_back(&mut sink, a, |note| in_spoken_language(note, Some(call_language.spoken())), serial).await;
                line_back_retry_at = (!line_back_told).then(|| tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
            }
        }
        // An earlier call of this number that was still being read when the prompt was
        // made: what it came to by now, context only, in a pause.
        if !stall_on
            && (turns_done > 0 || warm_opening_done || rotations > 0)
            && !model_generating
            && !ai_turn_open
            && !model_turn_pending
            && !activity_open
            && !goodbye_pending
            && tool_open.is_empty()
            && ivr_since.is_none()
            && earlier_checked.elapsed() >= EARLIER_CHECK_EVERY
        {
            earlier_checked = tokio::time::Instant::now();
            if let Some((a, (note, told))) = appt.as_ref().and_then(|a| a.earlier_news().map(|n| (a, n))) {
                let payload = in_spoken_language(crate::stall_script::client_note(&note), Some(call_language.spoken()));
                match send_text_before_deadline(&mut sink, payload, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, "gemini earlier calls note send").await {
                    Ok(()) => {
                        a.earlier_told(&told);
                        info!("Gemini Live told of what an earlier call came to since serial={serial}");
                    }
                    Err(e) => warn!("Gemini Live earlier calls note failed serial={serial}: {e:#}"),
                }
            }
        }
        // The number the caller left was heard a digit or two off the one they call from,
        // or is that one: context only, in the pause after the AI's answer to it, once its
        // late words are in. Read again only when more was said; told once for each number.
        if persona
            && outbound == Outbound::Incoming
            && !stall_on
            && !stall_detected
            && stall_engage_now.is_none()
            && numbers_told.len() < NUMBER_NOTES_MAX
            && !model_generating
            && !ai_turn_open
            && !model_turn_pending
            && !activity_open
            && !goodbye_pending
            && tool_open.is_empty()
            && ivr_since.is_none()
            && last_turn_complete_at.is_some_and(|t| t.elapsed() >= LATE_TRANSCRIPT_TAIL)
        {
            let written = transcript_out.as_ref().and_then(|b| b.lock().ok().filter(|g| g.len() != number_read).map(|g| g.clone()));
            if let Some(text) = written {
                number_read = text.len();
                let talk = who_said_what(&text);
                let caller = review_ctx();
                let found = (!caller.number_withheld)
                    .then(|| crate::contacts::number_note(&talk, &caller.number, crate::call_sim_country(serial).as_deref(), prompt_lang))
                    .flatten();
                if let Some((note, key)) = found.filter(|(_, key)| !numbers_told.contains(key)) {
                    let payload = in_spoken_language(crate::stall_script::client_note(&note), Some(call_language.spoken()));
                    match send_text_before_deadline(&mut sink, payload, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, "gemini number check note send").await {
                        Ok(()) => {
                            numbers_told.push(key);
                            info!("Gemini Live told how the number they left compares with the one they call from serial={serial} n={}", numbers_told.len());
                        }
                        Err(e) => warn!("Gemini Live number check note failed serial={serial}: {e:#}"),
                    }
                }
            }
        }
        // What the owner told the AI from the phone (live_feed): in the first
        // pause, a turn the AI speaks now — once its own turn has played out
        // and its late words are in (a goodbye in them closes the call), or on
        // a quiet line — never over the caller nor before the answer they are
        // owed. One at a time, in order. An errand's, typed on the web console
        // or the phone, the same way (owner_note::errand_may_send), also not
        // while it rings, a voice menu or queue plays or the owner is asked
        // something; on voicemail they are dropped. A failed send is tried
        // again OWNER_NOTE_RETRY_WAIT later, the note kept first in line.
        let owner_pause = crate::owner_note::Pause {
            persona,
            errand: errand.is_some(),
            tool_pending: !tool_open.is_empty() || errand_asking,
            model_turn_pending,
            ai_turn_open: model_generating || ai_turn_open,
            ai_turn_settling: last_turn_complete_at.is_some_and(|t| t.elapsed() < LATE_TRANSCRIPT_TAIL)
                || play_head.ai_audible(Duration::ZERO),
            caller_talking: crate::owner_note::caller_talking(activity_open, last_caller_voice_at.map(|t| t.elapsed())),
            // A call-back is picked up by the callee's voice (CallbackFloor),
            // which does not count as the caller's.
            before_caller: !(caller_had_voice || (callback && !callback_waiting)) || first_downlink_at.is_none(),
            goodbye_pending: goodbye_pending || wrap_up_sent || end_call_pending.is_some(),
            ivr: ivr_since.is_some() || errand_menu_since.is_some(),
            held: caller_hold
                || callback_waiting
                || (cb_once && cb_floor.held.is_some())
                || carrier_prompt_until.is_some()
                || stall_keep_due.is_some()
                || urgent_ctl.as_ref().is_some_and(|c| c.ai_quiet()),
        };
        let owner_note_due = owner_note_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t);
        if errand.is_some() && (errand_vm_at.is_some() || errand_voicemail) {
            // Voicemail: nothing the owner says reaches a person now.
            if !errand_says_waiting.is_empty() {
                info!("Errand call: voicemail — the owner's words are dropped serial={serial} n={}", errand_says_waiting.len());
                errand_says_waiting.clear();
            }
            owner_notes_drop(serial);
        } else if let Some(note) = errand.as_ref().filter(|_| crate::owner_note::errand_may_send(owner_pause) && owner_note_due).and_then(|e| {
            errand_late_answer = errand_late_answer.take().or_else(|| e.take_late_answer());
            errand_late_answer.clone()
        }) {
            match send_text_before_deadline(&mut sink, note, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, "gemini errand late answer send").await {
                Ok(()) => {
                    errand_late_answer = None;
                    owner_note_retry_at = None;
                    // As any answer of the owner's: what they decided is said next.
                    offer_hold.owner_decided();
                    ask_answer_in = Some(tokio::time::Instant::now());
                    model_turn_pending = true;
                    reply_clock.disarm();
                    repeat_guard.clear();
                    last_activity_at = tokio::time::Instant::now();
                    info!("Gemini Live errand answer to an earlier question sent as a note serial={serial}");
                }
                Err(e) => {
                    owner_note_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                    warn!("Gemini Live errand late answer send failed serial={serial} — tried again: {e:#}");
                }
            }
        } else if errand.is_some() && crate::owner_note::errand_may_send(owner_pause) && owner_note_due {
            // The web console's first (their order is the owner's), then the phone's.
            let next = match errand_says_waiting.front() {
                Some(text) => Some((None, text.clone())),
                None => owner_note_next(serial).map(|(nid, text)| (Some(nid), text)),
            };
            if let Some((nid, text)) = next {
                if let Some(e) = errand.as_ref().filter(|_| nid.is_some()) {
                    e.keep_apart(&text);
                }
                match send_text_before_deadline(
                    &mut sink,
                    crate::errands::owner_says_client_content(&text, errand_lang),
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini errand owner note send",
                )
                .await
                {
                    Ok(()) => {
                        owner_note_retry_at = None;
                        match &nid {
                            Some(nid) => owner_note_sent(serial, nid),
                            None => {
                                errand_says_waiting.pop_front();
                            }
                        }
                        owner_said.push(text.clone());
                        if let Some(e) = errand.as_ref().filter(|_| voice_floor.is_some()) {
                            e.with_consent(|c| c.owner_said(&text));
                        }
                        // They say something new: it may be about the offer they answered before.
                        offer_answered = None;
                        model_turn_pending = true;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = tokio::time::Instant::now();
                        info!(
                            "Errand call: the owner's words went to the AI serial={serial} from={} chars={}",
                            if nid.is_some() { "phone" } else { "web" },
                            text.chars().count()
                        );
                    }
                    Err(e) => {
                        owner_note_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                        warn!("Errand owner note send failed serial={serial} — tried again: {e:#}");
                    }
                }
            }
        } else if crate::owner_note::may_send(owner_pause) && owner_note_due {
            if let Some((nid, text)) = owner_note_next(serial) {
                let payload = in_spoken_language(
                    crate::owner_note::client_content(&text, prompt_lang, owner_note_assistant),
                    Some(call_language.spoken()),
                );
                match send_text_before_deadline(
                    &mut sink,
                    payload,
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini owner note send",
                )
                .await
                {
                    Ok(()) => {
                        owner_note_retry_at = None;
                        model_turn_pending = true;
                        if cb_once {
                            cb_floor.owner_turn();
                        }
                        reply_clock.disarm();
                        // Asked for: the turn it brings is no repeat.
                        repeat_guard.clear();
                        stall_tx.clear();
                        last_activity_at = tokio::time::Instant::now();
                        owner_note_sent(serial, &nid);
                        owner_said.push(text.clone());
                        info!("owner_note sent serial={serial} chars={}", text.chars().count());
                    }
                    Err(e) => {
                        owner_note_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                        warn!("Owner note send failed serial={serial}: {e:#}");
                    }
                }
            }
        }
        if let Some(a) = appt.as_ref().filter(|_| !appt_told.is_empty()) {
            note_appt_told(a, &mut appt_told, &delivered_bytes, &play_head, phone_sr);
        }
        // They have not decided after all: what was just set is taken back while they are
        // on the line, and the AI hears of it as of any late answer.
        if let Some(a) = appt.as_ref().filter(|a| tool_open.is_empty() && a.book.written() != undecided_seen) {
            undecided_seen = a.book.written();
            if a.book.is_undecided() {
                let (a, tx) = (a.clone(), tool_tx.clone());
                let talk = talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language);
                crate::call_snap::spawn_in_scope(async move {
                    if let Some(note) = a.take_back_undecided(&talk).await {
                        let _ = tx.send(ToolEvent::NotSet(note));
                    }
                });
            }
        }
        // An appointment was set, kept or taken off while the caller spoke over
        // the call's answer: the AI hears of it in the first pause, as it does
        // of an owner's late answer, and tells the caller.
        if !stall_on
            && !model_turn_pending
            && crate::owner_note::may_send(owner_pause)
            && appt_late_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t)
        {
            if let Some(late) = appt_late.front() {
                let payload = in_spoken_language(crate::prompts::client_turn(&late.text), Some(call_language.spoken()));
                match send_text_before_deadline(
                    &mut sink,
                    payload,
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini appointment late answer send",
                )
                .await
                {
                    Ok(()) => {
                        appt_late_retry_at = None;
                        if let Some(start) = appt_late.pop_front().and_then(|l| l.booked) {
                            appt_told.push((start, delivered_bytes.load(Ordering::Relaxed) + play_head.queued()));
                        }
                        model_turn_pending = true;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = tokio::time::Instant::now();
                        info!("Gemini Live appointment answer sent as a note serial={serial}");
                    }
                    Err(e) => {
                        appt_late_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                        warn!("Gemini Live appointment late answer send failed serial={serial}: {e:#}");
                    }
                }
            }
        }
        // A time is kept and was to be booked at the caller's yes; they have
        // spoken since, the AI has answered them and called nothing for it: it
        // may have taken their yes for the booking. Told once, in this pause.
        if !stall_on
            && appt_late.is_empty()
            && !model_turn_pending
            && crate::owner_note::may_send(owner_pause)
            && audio_chunks_out > chunks_at_last_caller_eou
            && turns_done > turns_at_last_caller_eou
            && appt_unfinished_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t)
        {
            // Told that a change is done which is not: put right even when the AI had just
            // called for it, that is where it was told otherwise.
            let written = appt.as_ref().map(|a| a.book.written()).filter(|n| *n != said_done_seen);
            let wrong = appt.as_ref().filter(|_| written.is_some()).and_then(|a| a.book.said_done().map(|matter| (a, matter)));
            said_done_seen = written.unwrap_or(said_done_seen);
            let is_wrong = wrong.is_some();
            // By the clock, not by turns: they can be done before the turnComplete of
            // the one they answer is here.
            let quiet = last_tool_at.is_none_or(|t| last_caller_eou_at.is_some_and(|end| t < end));
            let open = wrong.or_else(|| appt.as_ref().filter(|_| quiet).and_then(|a| a.book.open_matter(crate::appointments::Reminder::Pause).map(|matter| (a, matter))));
            // Sent back for their yes, and the AI said that it is noted instead of asking.
            let not_asked = open.is_none();
            let open = open.or_else(|| appt.as_ref().and_then(|a| a.book.not_asked_for().map(|matter| (a, matter))));
            if let Some((a, matter)) = open {
                let talk = talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language);
                let note = match (is_wrong, not_asked) {
                    (true, _) => a.said_done_note(&matter, &talk),
                    (_, true) => a.ask_now_note(&matter, &talk),
                    _ => a.matter_note(&matter, &talk),
                };
                let payload = in_spoken_language(crate::prompts::client_turn(&note), Some(call_language.spoken()));
                match send_text_before_deadline(
                    &mut sink,
                    payload,
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini appointment not booked note send",
                )
                .await
                {
                    Ok(()) => {
                        appt_unfinished_retry_at = None;
                        if is_wrong {
                            a.book.put_right(&matter);
                        } else {
                            a.book.matter_told(&matter, crate::appointments::Reminder::Pause);
                        }
                        model_turn_pending = true;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = tokio::time::Instant::now();
                        info!("Gemini Live appointment {}: the AI is told serial={serial}", if is_wrong { "said to be changed and is not" } else if not_asked { "not asked for" } else { "kept but not booked" });
                    }
                    Err(e) => {
                        said_done_seen = usize::MAX;
                        appt_unfinished_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                        warn!("Gemini Live appointment not booked note send failed serial={serial}: {e:#}");
                    }
                }
            }
        }
        // A shop's call that called no function: the AI has told the caller that
        // something is changed, confirmed, ready or free. It is to put that right
        // while they are still on the line.
        if shop_call
            && errand.is_none()
            && !stall_on
            && last_tool_turn.is_none()
            && !model_turn_pending
            && shop_put_right < SHOP_PUT_RIGHT_MAX
            && shop_claim_turn != turns_done
            && shop_put_right_eou != Some(local_eou_sent)
            && crate::owner_note::may_send(owner_pause)
            && audio_chunks_out > chunks_at_last_caller_eou
            && turns_done > turns_at_last_caller_eou
            && shop_put_right_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t)
        {
            shop_claim_turn = turns_done;
            if crate::shop_claims::says_done(&ai_reply_text, call_language.lang()) {
                let payload = in_spoken_language(crate::prompts::client_turn(&crate::prompts::shop_said_done(prompt_lang)), Some(call_language.spoken()));
                match send_text_before_deadline(&mut sink, payload, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, "gemini shop said done note send").await {
                    Ok(()) => {
                        shop_put_right_retry_at = None;
                        shop_put_right += 1;
                        shop_put_right_eou = Some(local_eou_sent);
                        model_turn_pending = true;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = tokio::time::Instant::now();
                        info!("Gemini Live shop call: said to be done and is not, the AI is told serial={serial} n={shop_put_right}");
                    }
                    Err(e) => {
                        shop_claim_turn = 0;
                        shop_put_right_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                        warn!("Gemini Live shop said done note send failed serial={serial}: {e:#}");
                    }
                }
            }
        }
        // Someone talks after a recording: what the AI had said to that never went
        // out, and the model takes it for said.
        if std::mem::take(&mut errand_person_due) {
            model_turn_pending = true;
            reply_clock.disarm();
            repeat_guard.clear();
            let sent = send_text_before_deadline(
                &mut sink,
                crate::prompts::client_turn(ERRAND_AFTER_RECORDING_NOTE),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini errand after recording note send",
            )
            .await
            .is_ok();
            last_activity_at = tokio::time::Instant::now();
            info!("Errand call: the AI is told that nobody has heard it yet serial={serial} sent={sent}");
        }
        // An errand put through to a queue after the other side had talked
        // with the AI: the person who comes on gets the matter again, not the
        // opening (ERRAND_QUEUE_RESTATE_NOTE). Context only, between the AI's turns.
        if errand_restate_owed
            && !model_generating
            && !ai_turn_open
            && !goodbye_pending
            && errand_restate_retry_at.is_none_or(|t| tokio::time::Instant::now() >= t)
        {
            match send_text_before_deadline(
                &mut sink,
                errand_queue_restate_note(),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini errand queue restate note send",
            )
            .await
            {
                Ok(()) => {
                    errand_restate_owed = false;
                    errand_restate_sent = true;
                    errand_restate_retry_at = None;
                    info!("Errand call: put through to a queue after talking — the AI restates the matter to whoever comes on serial={serial}");
                }
                Err(e) => {
                    errand_restate_retry_at = Some(tokio::time::Instant::now() + OWNER_NOTE_RETRY_WAIT);
                    warn!("Errand queue restate note failed serial={serial}: {e:#}");
                }
            }
        }
        let idle_end_secs = if persona { quiet_end_secs } else { LIVE_IDLE_SECS };

        // Idle after last real activity (caller voice or model audio).
        if first_downlink_at.is_some()
            && tool_open.is_empty()
            && !errand_asking
            && errand_menu_since.is_none()
            && last_activity_at.elapsed() >= Duration::from_secs(idle_end_secs)
        {
            let reason = if caller_had_voice {
                SessionEndReason::Goodbye
            } else {
                SessionEndReason::CantCommunicate
            };
            break SessionExit {
                reason,
                force_hangup: true,
                wait_playout: Some(PlayoutWaitLog::Idle { idle_end_secs, caller_hold }),
            };
        }

        // They began to talk while the turn after the opening was held: the
        // drop is over ([`RepeatGuard::caller_started`]).
        if said_again.holding() && !repeat_guard.is_dropping() {
            // Begun before they spoke, with the matter out: no answer to them.
            let known = said_again.matter_said();
            if let Some((held, about, again)) = said_again.settle() {
                let heard = !again && !known;
                info!("Gemini Live turn after our opening serial={serial} {about} — they began to talk, heard={heard}");
                if heard {
                    next_first(&mut let_go, held);
                } else if known {
                    repeat_guard.drop_to_the_end();
                }
            }
        }
        if opening_eou.is_none() && audio_chunks_out > 0 {
            opening_eou = Some(local_eou_sent);
        }
        // Told to hand it over first, it called nothing again. On real calls that reply went
        // out and made the answer up, or accepted a fee: what is for the owner to answer goes
        // to them from here, and the reply is not heard.
        let mut second_over = false;
        let mut words_awaited = false;
        if let Some((said, over, since)) = offer_hold.second() {
            let now = tokio::time::Instant::now();
            second_over = over;
            if over || now.duration_since(since) >= offer_hold::PRICE_WAIT {
                let free = !goodbye_pending && own_ask.is_none() && ask_waiting.is_empty();
                match errand.as_ref().filter(|_| !wrap_up_sent).map_or(crate::errands::unagreed::Instead::Go, |e| e.instead_of(&said, over || (offer_hold.owes_price() && now.duration_since(since) >= offer_hold::WORDS_WAIT), offer_hold.owes_price(), free)) {
                    crate::errands::unagreed::Instead::Ask(args) => {
                        info!("Gemini Live errand reply held serial={serial} — no function call again: dropped, never heard, the program asks the owner");
                        offer_hold.asked_instead(now);
                        own_ask = Some((args, None));
                        own_ask_instead = true;
                        instead_from = audio_chunks_out;
                        second_over = false;
                        model_turn_pending = true;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = now;
                    }
                    crate::errands::unagreed::Instead::Undecided => {
                        info!("Gemini Live errand reply held serial={serial} — a price nobody said yes to and nobody can be asked: dropped, never heard");
                        offer_hold.kept_back(now);
                        second_over = false;
                        model_turn_pending = send_errand_note(&mut sink, serial, crate::errands::unagreed::undecided_client_content(errand_as_owner), "gemini errand undecided send").await;
                        reply_clock.disarm();
                        repeat_guard.clear();
                        last_activity_at = now;
                    }
                    crate::errands::unagreed::Instead::Wait => words_awaited = !over && now.duration_since(since) < offer_hold::WORDS_WAIT,
                    crate::errands::unagreed::Instead::Go => {}
                }
            }
        }
        if !words_awaited && (second_over || offer_hold.due(tokio::time::Instant::now())) {
            match offer_hold.late(tokio::time::Instant::now()) {
                offer_hold::Late::Go(held) => {
                    info!("Gemini Live errand reply held serial={serial} — no function call, it goes out");
                    let_go.extend(held);
                }
                offer_hold::Late::Again => offer_first_due = true,
            }
        }
        // A reply to a new price came without its function call: not heard,
        // and the model is told to hand the offer over first.
        if std::mem::take(&mut offer_first_due) {
            info!("Gemini Live errand reply to a new price serial={serial} — no function call: dropped, never heard, the offer is asked for");
            model_turn_pending = true;
            reply_clock.disarm();
            repeat_guard.clear();
            let brief_now = errand.as_ref().and_then(|e| e.brief());
            let approved = brief_now.as_ref().is_some_and(|b| b.commit_guard.owner_approved);
            if let Err(e) = send_text_before_deadline(
                &mut sink,
                crate::errands::offer_first_client_content(errand_as_owner, approved, brief_now.is_some_and(|b| b.visit.is_some())),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini errand offer-first send",
            )
            .await
            {
                // Not told: the next reply is asked for the offer instead.
                offer_hold.not_told();
                warn!("Gemini Live errand offer-first note failed serial={serial}: {e:#}");
            }
            last_activity_at = tokio::time::Instant::now();
        }

        // An answer of the owner's that came while the AI was telling them the one before.
        let still_telling = model_generating || ai_turn_open || play_head.ai_audible(Duration::ZERO);
        if instead_told.is_some_and(|t| t.elapsed() >= INSTEAD_REPLY_WAIT) {
            instead_told = None;
        }
        if !answers_held.is_empty() && (!(still_telling || instead_told.is_some()) || answers_held_since.is_none_or(|t| t.elapsed() >= answer_out::HELD_MAX)) {
            for done in answers_held.drain(..) {
                let _ = tool_tx.send(ToolEvent::Done(done));
            }
        }
        if !(still_telling || instead_told.is_some()) && answers_held.is_empty() {
            answers_held_since = None;
        }

        // What broke off before the other side had heard it, or was said wrong: with their
        // next words, now on a quiet line, and before any goodbye of the AI's. Theirs ends
        // the call as ever.
        if let Some(e) = errand.as_ref().filter(|_| {
            answer_out.owes()
                && !still_telling
                && !wrap_up_sent
                && !model_turn_pending
                && tool_open.is_empty()
                && own_ask.is_none()
                && answers_held.is_empty()
                && !reply_redo.awaited()
                && !offer_hold.holding()
                && errand_menu_since.is_none()
                && errand_carrier.is_none()
                && !(errand_queue || errand_voicemail || errand_vm_silent)
                && !(goodbye_pending && (bye_from_caller || caller_end_signal) && !answer_out.before_goodbye(true))
        }) {
            answer_out.they_said(&store_turn_text, e.own_number().as_ref());
            let now = tokio::time::Instant::now();
            let quiet = !activity_open && last_caller_voice_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(600));
            if let Some(at_once) = answer_out.due(quiet, goodbye_pending, now) {
                let owed = answer_out.owed(e.number_to_give());
                match send_text_before_deadline(&mut sink, owed.content(at_once, goodbye_pending), now + KICK_SEND_TIMEOUT, "gemini errand owed note send").await {
                    Ok(()) => {
                        info!(
                            "errand_owed_note serial={serial} answer={} number={} fixes={} at_once={at_once} goodbye={goodbye_pending}",
                            owed.answer.is_some(),
                            owed.number.is_some(),
                            owed.fixes.len()
                        );
                        answer_out.told(at_once, goodbye_pending, now);
                        if at_once {
                            model_turn_pending = true;
                            reply_clock.disarm();
                            repeat_guard.clear();
                            last_activity_at = now;
                        }
                        if goodbye_pending {
                            goodbye_pending = false;
                            bye_from_caller = false;
                            caller_end_signal = false;
                            output_goodbye_at = None;
                            end_reason = SessionEndReason::WsClosed;
                            in_tx_window.clear();
                            out_tx_window.clear();
                        }
                    }
                    Err(err) => warn!("Errand owed note send failed serial={serial}: {err:#}"),
                }
            }
        }

        // The owner is asked by the program: the model said that it would and did not, or
        // they answered an offer with neither a yes nor a no. For the call it is a question
        // like one the model dropped: it hears that they are being asked, and their answer
        // comes as a note.
        if let Some((args, card)) = own_ask.take() {
            let instead = std::mem::take(&mut own_ask_instead);
            let made_up = args["said"].as_str().map(str::to_string);
            // Their words were to go to the owner, and the yes to them has come in the
            // meantime (pressed on the card this one would have followed): nothing to ask.
            let settled = theirs_card_next && card.is_none() && voice_floor.is_some() && errand.as_ref().is_some_and(|e| e.with_consent(|c| c.standing() == crate::errands::consent::Standing::Free));
            if settled {
                theirs_card_next = false;
            }
            if let Some(e) = errand.clone().filter(|_| !goodbye_pending && !wrap_up_sent && !settled) {
                match e.ask_send(&args, crate::errands::ASK_WAIT) {
                    Ok(ticket) => {
                        tool_seq += 1;
                        let key = format!("own#{tool_seq}");
                        if std::mem::take(&mut theirs_card_next) && card.is_none() {
                            theirs_cards.insert(key.clone());
                            // What they name or offer from here on is not on this card.
                            if voice_floor.is_some() {
                                e.with_consent(|c| c.card_sent(ticket.qid()));
                            }
                        }
                        let reached = ticket.reached_owner();
                        if let Some((q, p)) = card.as_ref() {
                            e.note_offer(&ticket, q, p);
                        }
                        info!("Gemini Live errand question sent by the program serial={serial} id={key} offer={} reached_owner={reached}", card.is_some());
                        let brief_now = e.brief();
                        let kept = match card.as_ref() {
                            Some((_, p)) => brief_now.as_ref().map(|b| crate::errands::universal::public_offer_summary(b, p)).unwrap_or_default(),
                            None => args["question"].as_str().unwrap_or_default().to_string(),
                        };
                        ask_waiting.insert(key.clone());
                        ask_questions.insert(key.clone(), kept);
                        if let Some((q, p)) = card.as_ref() {
                            // The model is about to say what they answered: a note now would
                            // cut that off. It is reminded after that turn.
                            ask_offers.insert(key.clone(), p.clone());
                            ask_cards.insert(key.clone(), q.clone());
                            (ask_told, ask_note_owed) = (false, true);
                        } else {
                            ask_cancelled.insert(key.clone());
                        }
                        if card.is_none() && (instead || made_up.is_some()) {
                            own_ask_notes.insert(key.clone(), made_up.clone());
                        }
                        if reached && instead {
                            own_ask_notes.remove(&key);
                            (ask_told, ask_note_owed) = (false, true);
                            instead_due = Some((key.clone(), tokio::time::Instant::now()));
                        } else if reached && card.is_none() {
                            if let Some(said) = own_ask_notes.remove(&key).flatten() {
                                send_errand_note(&mut sink, serial, crate::errands::unagreed::put_right_context(errand_as_owner, &said, true), "gemini errand put-right send").await;
                            }
                            ask_told = true;
                            let questions = delivered_questions(&ask_waiting, &ask_not_delivered, &ask_questions);
                            if send_still_asking_note(&mut sink, errand_as_owner, errand_lang, &questions, brief_now.as_ref(), &mut still_asking_reminders).await {
                                still_asking_at_eou = local_eou_sent;
                            }
                        }
                        if !reached {
                            ask_not_delivered.insert(key.clone());
                        }
                        let (tx, gen) = (tool_tx.clone(), live_gen);
                        tool_tasks.retain(|h| !h.is_finished());
                        tool_tasks.push(crate::call_snap::spawn_in_scope(async move {
                            let response = e
                                .ask_wait_with_delivery(ticket, || {
                                    let _ = tx.send(ToolEvent::AskDelivered { gen, key: key.clone(), id: String::new() });
                                })
                                .await;
                            let (name, response) = match card.as_ref() {
                                Some((q, p)) => (crate::errands::CHECK_PROPOSAL, e.proposal_answer(q, p, &response)),
                                None => (crate::errands::ASK_OWNER, response),
                            };
                            let _ = tx.send(ToolEvent::Done(ToolDone { gen, key, id: String::new(), name: name.to_string(), response, blocking: true, after_speech: None, calendar: false }));
                        }));
                    }
                    Err(refused) => {
                        info!("Gemini Live errand question of the program's not sent serial={serial}: {}", refused["error"]);
                        // The line is not left silent, nor what was made up as it is.
                        if instead {
                            model_turn_pending = send_errand_note(&mut sink, serial, crate::errands::unagreed::cannot_ask_client_content(errand_as_owner), "gemini errand cannot-ask send").await;
                        } else if let Some(said) = made_up {
                            send_errand_note(&mut sink, serial, crate::errands::unagreed::put_right_context(errand_as_owner, &said, false), "gemini errand put-right send").await;
                        }
                    }
                }
            }
        }

        // The question that stands in for a reply nobody heard is with the owner: the AI says
        // so, but never over anyone's words, its own or theirs. When it has answered them
        // since, it only has to know.
        if let Some((key, _)) = instead_due.take_if(|(_, from)| *from <= tokio::time::Instant::now() && !(model_generating || ai_turn_open || activity_open || reply_redo.awaited() || play_head.ai_audible(Duration::ZERO))) {
            if ask_waiting.contains(&key) && !wrap_up_sent {
                let brief_now = errand.as_ref().and_then(|e| e.brief());
                still_asking_at_eou = local_eou_sent;
                if audio_chunks_out > instead_from && !key.starts_with("own#") {
                    // Told with the answer to its own call, it has said so.
                } else if audio_chunks_out > instead_from {
                    let questions = delivered_questions(&ask_waiting, &ask_not_delivered, &ask_questions);
                    send_still_asking_note(&mut sink, errand_as_owner, errand_lang, &questions, brief_now.as_ref(), &mut still_asking_reminders).await;
                } else {
                    let note = crate::errands::asked_instead_note(errand_as_owner, errand_lang, ask_questions.get(&key).map(String::as_str).unwrap_or_default(), brief_now.as_ref());
                    model_turn_pending = send_errand_note(&mut sink, serial, note, "gemini errand asked-instead send").await;
                    instead_told = model_turn_pending.then(tokio::time::Instant::now);
                    reply_clock.disarm();
                    repeat_guard.clear();
                }
            }
        }

        // The reply under way began in the language the caller has just left, holds
        // one who is leaving, or has the caller's number wrong: what is queued is not
        // played, the rest is dropped, and the right one is asked for now. A number is
        // looked at to the end of the reply: then nothing more of it is coming.
        let under_way = model_generating || ai_turn_open;
        let still_coming = model_generating || (ai_turn_open && reply_redo.fix().is_none());
        if let Some(redo) = reply_redo.take_due(still_coming, !activity_open, tokio::time::Instant::now()) {
            if under_way {
                note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                // Nobody heard those few words: not left in the record as half a line.
                let mark = ai_turn_tx_mark.or(heard_turn.mark());
                if heard_turn.hardly_heard(reply_redo::HARDLY_HEARD_MS) {
                    if let (Some(mark), Some(mut g)) = (mark, transcript_out.as_ref().and_then(|b| b.lock().ok())) {
                        let _ = drop_ai_lines_after(&mut g, mark);
                    }
                }
            }
            if play_head.ai_audible(Duration::ZERO) {
                play_head.request_flush();
            }
            play_head.set_generating(false);
            turn_out_text.clear();
            out_tx_window.clear();
            stall_tx.clear();
            model_turn_pending = true;
            reply_clock.disarm();
            repeat_guard.clear();
            if errand.is_some() {
                // Said again, it is no repeat: nobody heard it.
                said_again.stopped();
            }
            let (what, payload) = match redo {
                reply_redo::Redo::Language(to) => {
                    let to = match to {
                        crate::lang_lock::Spoken::Lang(l) => Some(l),
                        crate::lang_lock::Spoken::Other => None,
                    };
                    let mut text = crate::prompts::language_redo_note(switch_note_lang, to, cantonese, call_region);
                    if errand.is_some() {
                        text.push_str(ERRAND_OPENING_AGAIN);
                    }
                    if let Some(fix) = reply_redo.fix() {
                        text = format!("{text}\n{fix}");
                    }
                    ("language", crate::prompts::client_turn(&text))
                }
                reply_redo::Redo::Number => {
                    let text = reply_redo.fix().unwrap_or_default();
                    ("number", in_spoken_language(crate::prompts::client_turn(text), Some(call_language.spoken())))
                }
                reply_redo::Redo::Stray => {
                    stray_told = false;
                    ("stray", in_spoken_language(crate::prompts::client_turn(ERRAND_STRAY_NOTE), Some(call_language.spoken())))
                }
                reply_redo::Redo::LetGo => {
                    let text = crate::prompts::let_go_note(prompt_lang);
                    ("let_go", in_spoken_language(crate::prompts::client_turn(&text), Some(call_language.spoken())))
                }
            };
            match send_text_before_deadline(
                &mut sink,
                payload,
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini reply redo send",
            )
            .await
            {
                Ok(()) => {
                    if matches!(redo, reply_redo::Redo::Language(_)) {
                        // Told with it.
                        lang_notes = LangNoteState::default();
                    }
                    info!(
                        "Gemini Live reply stopped and asked for again serial={serial} why={what} call={}",
                        call_language.lang().map_or("other", |l| l.code())
                    );
                }
                Err(e) => {
                    reply_redo.not_told();
                    warn!("Gemini Live reply redo failed serial={serial} why={what}: {e:#}");
                }
            }
            last_activity_at = tokio::time::Instant::now();
        }

        // The simple errand: what was asked of the small model has its answer, and the reply
        // that waited for it goes out or is stopped.
        if let (Some(floor), Some(e)) = (voice_floor.as_mut(), errand.as_ref().filter(|_| crate::errands::simple::on())) {
            while let Ok((id, says)) = judged_rx.try_recv() {
                floor.judged(id, says);
            }
            let take = if let_go.is_empty() { e.with_consent(|c| floor.step(!tool_open.is_empty(), c)) } else { voice_floor::Take::Kept };
            for ask in floor.take_asks() {
                let (judge, tx) = (judge.clone(), judged_tx.clone());
                crate::call_snap::spawn_in_scope(async move {
                    let _ = tx.send((ask.id, judge.says(&ask).await));
                });
            }
            if floor.take_flush() && play_head.ai_audible(Duration::ZERO) {
                note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                play_head.request_flush();
            }
            match take {
                voice_floor::Take::Go(held) => {
                    if floor.closed() {
                        goodbye_pending = true;
                        end_reason = SessionEndReason::Goodbye;
                    }
                    next_first(&mut let_go, held);
                }
                voice_floor::Take::Tell(note) => {
                    info!("Gemini Live errand reply serial={serial} — it takes or makes up something, or nobody can tell: not heard, the model is told what may be said");
                    send_errand_note(&mut sink, serial, note, "gemini errand floor send").await;
                    last_activity_at = tokio::time::Instant::now();
                }
                voice_floor::Take::HangUp => {
                    info!("Gemini Live errand reply serial={serial} — reply after reply could not go out: the call ends");
                    break SessionExit {
                        reason: SessionEndReason::Goodbye,
                        force_hangup: true,
                        wait_playout: None,
                    };
                }
                voice_floor::Take::Pass | voice_floor::Take::Kept => {}
            }
        }

        // Fast poll: hangup must cut Live billing within ~20ms, not wait on next audio frame.
        let cancel_tick = tokio::time::sleep(Duration::from_millis(20));
        tokio::pin!(cancel_tick);
        tokio::select! {
            biased;
            _ = &mut cancel_tick => {
                if cancel.load(Ordering::Relaxed) {
                    let reason = resolve_cancel(goodbye_pending);
                    if goodbye_pending {
                        info!(
                            "Gemini Live cancel tick during goodbye serial={serial} — keep Goodbye hangup path"
                        );
                    } else {
                        info!(
                            "Gemini Live cancel tick serial={serial} — closing WS now (stop API tokens)"
                        );
                    }
                    break SessionExit {
                        reason,
                        force_hangup: goodbye_pending,
                        wait_playout: None,
                    };
                }
            }
            msg = next_message(&mut stream, &mut let_go) => {
                if cancel.load(Ordering::Relaxed) {
                    let reason = resolve_cancel(goodbye_pending);
                    if !goodbye_pending {
                        info!(
                            "Gemini Live cancel mid-recv serial={serial} — closing WS now (stop API tokens)"
                        );
                    }
                    break SessionExit {
                        reason,
                        force_hangup: goodbye_pending,
                        wait_playout: None,
                    };
                }
                match msg {
                    Some(Ok(msg)) => {
                        if let WsMessage::Close(frame) = &msg {
                            rest_key_in_use(&keys, &format!("{frame:?}"), serial);
                            if persona && !goodbye_pending && may_rotate(rotations, session_start.elapsed()) {
                                info!(
                                    "Gemini Live ws closed serial={serial} talk_s={} — rotate to a fresh session",
                                    session_start.elapsed().as_secs()
                                );
                                ws_dead = true;
                                continue;
                            }
                            let (reason, force_hangup) =
                                if end_reason == SessionEndReason::WsClosed && goodbye_pending {
                                    (SessionEndReason::Goodbye, true)
                                } else {
                                    (end_reason, false)
                                };
                            info!(
                                "Gemini Live ws closed serial={serial} out={audio_chunks_out} in={audio_chunks_in} eou={local_eou_sent}"
                            );
                            break SessionExit {
                                reason,
                                force_hangup,
                                wait_playout: None,
                            };
                        }
                        if let Some(t) = text_from_ws(msg) {
                            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                                let flag = |p: &str| v.pointer(p).and_then(Value::as_bool) == Some(true);
                                let called = crate::appointments::parse_tool_calls(&v);
                                // Their goodbye is no exception: "900 then, it is
                                // booked, bye" got an "okay" as the line closed.
                                let offer_now = || offer_hold::Now {
                                    no_reply_to_them: wrap_up_sent || errand_menu_since.is_some() || errand_queue
                                        || errand_vm_at.is_some() || errand_voicemail || errand_carrier.is_some(),
                                    approved: errand.as_ref().and_then(|e| e.brief()).is_some_and(|b| b.commit_guard.owner_approved),
                                    their_turns: local_eou_sent,
                                    owes_answer: answer_out.answer_next(),
                                };
                                let (turn_complete, generation_complete) = (flag("/serverContent/turnComplete"), flag("/serverContent/generationComplete"));
                                let speech = server_msg_has_audio(&v) || output_transcription_text(&v).is_some();
                                // The turn after an errand's opening: the opening again, or
                                // the matter (SaidAgain)?
                                let their_words = !extract_transcription_snippets(&v).0.is_empty();
                                let cut_in = flag("/serverContent/interrupted");
                                if let (Some(floor), Some(e)) = (voice_floor.as_mut(), errand.as_ref()) {
                                    let asks = called.iter().find(|c| c.name == crate::errands::ASK_OWNER).map(|c| c.args.to_string());
                                    let offers = called.iter().any(|c| c.name == crate::errands::CHECK_PROPOSAL);
                                    let m = voice_floor::Message { raw: &t, audio: model_audio_bytes(&v), words: output_transcription_text(&v), turn_complete, generation_complete, cut: cut_in, called: !called.is_empty(), asks: asks.as_deref(), offers, busy: !tool_open.is_empty() };
                                    let took = crate::errands::consent::taken(serial);
                                    let take = e.with_consent(|c| {
                                        if took {
                                            c.taken_over();
                                        }
                                        floor.message(&m, c)
                                    });
                                    if floor.take_flush() && play_head.ai_audible(Duration::ZERO) {
                                        note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                        play_head.request_flush();
                                    }
                                    // The model handed what they named to nobody, or asked the owner about
                                    // something else: their own words go to the owner from here, with a
                                    // yes and a no to press. A question about something else gives way.
                                    let mut asks_itself = false;
                                    if let Some(theirs) = floor.take_ask().filter(|_| own_ask.is_none() && !goodbye_pending) {
                                        own_ask = e.their_words_card(&theirs).map(|q| (q, None));
                                        theirs_card_next = own_ask.is_some();
                                        asks_itself = own_ask.is_some();
                                        info!("Gemini Live errand serial={serial} — what they named was handed to nobody: the program asks the owner asked={}", own_ask.is_some());
                                    }
                                    match take {
                                        voice_floor::Take::Pass => {}
                                        voice_floor::Take::Kept => continue,
                                        voice_floor::Take::Go(held) => {
                                            if floor.closed() {
                                                goodbye_pending = true;
                                                end_reason = SessionEndReason::Goodbye;
                                            }
                                            next_first(&mut let_go, held);
                                            continue;
                                        }
                                        voice_floor::Take::Tell(note) => {
                                            // The program asks the owner itself now: the model is not
                                            // told to hand the same thing over as well.
                                            let note = if asks_itself { floor.asks_itself_note() } else { note };
                                            info!("Gemini Live errand reply serial={serial} — something of theirs waits for the owner's yes and the reply may not go out as it is: not heard, the model is told what may be said");
                                            send_errand_note(&mut sink, serial, note, "gemini errand floor send").await;
                                            last_activity_at = tokio::time::Instant::now();
                                            continue;
                                        }
                                        voice_floor::Take::HangUp => {
                                            info!("Gemini Live errand reply serial={serial} — reply after reply could not go out: the call ends");
                                            break SessionExit {
                                                reason: SessionEndReason::Goodbye,
                                                force_hangup: true,
                                                wait_playout: None,
                                            };
                                        }
                                    }
                                }
                                if server_msg_has_audio(&v) && pickup_unheard.is_none() {
                                    pickup_unheard = Some(errand.is_some() && callback && caller_text_all.trim().is_empty());
                                }
                                let pickup_words = their_words
                                    && pickup_unheard == Some(true)
                                    && !activity_open
                                    && opening_eou.is_none_or(|n| n == local_eou_sent)
                                    && first_downlink_at.is_some_and(|t| t.elapsed() < LATE_TRANSCRIPT_TAIL);
                                let their_words = their_words && !pickup_words;
                                if their_words && audio_chunks_out > 0 {
                                    said_again.they_answered();
                                }
                                // Nobody has answered an errand's opening yet; a recording, a
                                // menu or a queue goes its own way.
                                let unanswered = errand.is_some()
                                    && callback
                                    && !said_again.answered
                                    && !wrap_up_sent
                                    && errand_vm_at.is_none()
                                    && !errand_voicemail
                                    && errand_menu_since.is_none()
                                    && !errand_queue
                                    && errand_carrier.is_none();
                                if said_again.opened == Some(turns_done)
                                    && server_msg_has_audio(&v)
                                    && !their_words
                                    && !cut_in
                                    && called.is_empty()
                                    && repeat_guard.drops(
                                        true,
                                        turns_done,
                                        audio_chunks_out > chunks_at_turn_start,
                                        local_eou_sent,
                                        activity_open,
                                        tokio::time::Instant::now(),
                                    )
                                {
                                    said_again.hold(tokio::time::Instant::now());
                                }
                                if said_again.holding() {
                                    if cut_in {
                                        if let Some((_, about, again)) = said_again.settle() {
                                            info!("Gemini Live turn after our opening serial={serial} {about} repeat={again} — they cut in before any of it was heard");
                                        }
                                    } else if !called.is_empty() && said_again.matter_said() {
                                        // What the function brings is heard, what was said before it is not.
                                        let _ = said_again.settle();
                                        repeat_guard.let_through();
                                    } else if their_words || !called.is_empty() {
                                        if let Some((mut held, about, again)) = said_again.settle() {
                                            info!("Gemini Live turn after our opening serial={serial} {about} their_words={their_words} heard={}", !again);
                                            if !again && their_words {
                                                // Theirs first, then what may answer them.
                                                next_first(&mut let_go, held);
                                            } else if !again {
                                                repeat_guard.let_through();
                                                held.push(t);
                                                next_first(&mut let_go, held);
                                                continue;
                                            }
                                        }
                                    } else if speech || turn_complete || generation_complete {
                                        // Nothing of a turn that is not heard puts off the
                                        // reminder on a quiet line.
                                        let known = said_again.matter_said();
                                        if !known {
                                            last_activity_at = tokio::time::Instant::now();
                                        }
                                        let is = said_again.keep(&t, model_audio_bytes(&v), output_transcription_text(&v), turn_complete || generation_complete);
                                        let go = is == AfterOpening::New;
                                        if go || turn_complete || (known && is == AfterOpening::Again) {
                                            if let Some((held, about, _)) = said_again.settle() {
                                                if go {
                                                    repeat_guard.let_through();
                                                    info!("Gemini Live unasked turn after our opening serial={serial} {about} — not said before, it goes out");
                                                } else {
                                                    repeat_drops += 1;
                                                    repeat_guard.drop_to_the_end();
                                                    info!("Gemini Live unasked turn after our opening serial={serial} n={repeat_drops} {about} matter_said={known} — repeat dropped (not played, not transcribed)");
                                                }
                                                next_first(&mut let_go, held);
                                            }
                                        }
                                        continue;
                                    }
                                }
                                if called.is_empty()
                                    && !their_words
                                    && reply_redo.drops(speech, generation_complete, turn_complete, cut_in, tokio::time::Instant::now())
                                {
                                    continue;
                                }
                                let rest = if called.is_empty() {
                                    offer_hold.rest_of_dropped(speech, generation_complete, turn_complete, flag("/serverContent/interrupted"), tokio::time::Instant::now())
                                } else {
                                    offer_hold::Rest::No
                                };
                                if !called.is_empty() {
                                    // An offer handed over settles their numbers so far; a question
                                    // of the model's own only the numbers in it.
                                    let offer = called.iter().any(|c| c.name == crate::errands::CHECK_PROPOSAL);
                                    let handed: Vec<i128> = called.iter().flat_map(|c| crate::errands::universal::numbers_in(&c.args.to_string())).collect();
                                    let dropped = offer_hold.function_called(local_eou_sent, offer, &handed, offer_now().approved);
                                    let times = called.iter().filter(|c| c.name == crate::errands::CHECK_PROPOSAL).filter_map(|c| crate::errands::universal::parse_local(c.args["time_local"].as_str()?));
                                    times.for_each(|at| offer_hold.time_handed(at));
                                    called.iter().filter_map(|c| c.args["question"].as_str()).for_each(|q| offer_hold.times_asked(q));
                                    if dropped > 0 {
                                        info!("Gemini Live errand reply held serial={serial} — its function call came: dropped, never heard");
                                        offer_unheard = true;
                                    }
                                } else if rest == offer_hold::Rest::Dropped {
                                    // The rest of a reply the model was told is not heard, to its end.
                                    continue;
                                } else if rest == offer_hold::Rest::NoCall {
                                    // Told to ask the owner, it saw nothing to ask: the line is as it was.
                                    // Unless it had told them that it checks: then the program asks.
                                    model_turn_pending = false;
                                    if own_ask.is_none() && ask_waiting.is_empty() {
                                        // A goodbye that was put off for this stands, unless it had promised to ask.
                                        own_ask = errand.as_ref().and_then(|e| e.to_ask_itself(false, !closing_put_off)).map(|q| (q, None));
                                        closing_put_off &= own_ask.is_none();
                                    }
                                    if std::mem::take(&mut closing_put_off) && !activity_open {
                                        goodbye_pending = true;
                                        end_reason = SessionEndReason::Goodbye;
                                    }
                                    info!("Gemini Live errand: told to pass a question on, no function call serial={serial} — dropped, never heard");
                                    continue;
                                } else if rest == offer_hold::Rest::CutOff {
                                    // Cut off: the turn is over for the session too (below).
                                } else if flag("/serverContent/interrupted") {
                                    offer_hold.turn_over(audio_chunks_out > chunks_at_turn_start, local_eou_sent);
                                } else if offer_hold.holding() {
                                    if turn_complete || generation_complete || speech {
                                        // Its whole turn, and no function call in it: unless their
                                        // words are still waited for.
                                        if offer_hold.keep(&t, (turn_complete || generation_complete).then_some(turn_complete)) && offer_hold.second().is_none() {
                                            match offer_hold.late(tokio::time::Instant::now()) {
                                                offer_hold::Late::Go(held) => let_go.extend(held),
                                                offer_hold::Late::Again => offer_first_due = true,
                                            }
                                        }
                                        continue;
                                    }
                                } else if server_msg_has_audio(&v) && !model_generating && offer_hold.first_audio(&t, offer_now(), tokio::time::Instant::now()) {
                                    continue;
                                }
                                if debug_raw_left > 0 {
                                    debug_raw_left -= 1;
                                    info!(
                                        "Gemini Live raw serial={serial} phase=live t_ms={} msg={}",
                                        session_start.elapsed().as_millis(),
                                        redact_long_strings(&v)
                                    );
                                }
                                if let Some(err) = v.get("error") {
                                    warn!("Gemini Live server error serial={serial} err={err}");
                                    let why = err.to_string();
                                    rest_key_in_use(&keys, &why, serial);
                                    // Persona call under way: the socket is as good as closed —
                                    // carry the call over to a fresh one, as on a close. Before
                                    // the first sound only for the key's limit or a refused key
                                    // with another key ready (an errand or a call-back gets no
                                    // fresh session in main; an answered call still may).
                                    let other_key = matches!(KeyTrouble::of(&why), Some(KeyTrouble::Limit | KeyTrouble::Key))
                                        && keys.first_ready(tokio::time::Instant::now()).is_some_and(|i| i != keys.current());
                                    if persona
                                        && !goodbye_pending
                                        && may_rotate(rotations, session_start.elapsed())
                                        && (delivered_bytes.load(Ordering::Relaxed) > 0 || other_key)
                                    {
                                        info!(
                                            "Gemini Live server error mid-call serial={serial} talk_s={} — rotate to a fresh session",
                                            session_start.elapsed().as_secs()
                                        );
                                        ws_dead = true;
                                        continue;
                                    }
                                    bail!("gemini server error: {err}");
                                }
                                if let Some(u) = v.get("usageMetadata") {
                                    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                                    usage_prompt_tokens += n("promptTokenCount");
                                    usage_response_tokens += n("responseTokenCount");
                                    add_cached_tokens(&mut usage_cached_tokens, u);
                                }
                                if let Some(g) = v.get("goAway") {
                                    let left = g.get("timeLeft").and_then(parse_duration_secs);
                                    warn!(
                                        "Gemini Live goAway serial={serial} time_left_s={left:?} talk_s={} conn_age_s={} stall={stall_on}",
                                        session_start.elapsed().as_secs(),
                                        conn_opened_at.elapsed().as_secs()
                                    );
                                    if persona && rotate_due.is_none() {
                                        // Switch at the next pause; at the latest ~2 s before the cut.
                                        let lead = (left.unwrap_or(5.0) - 2.0).clamp(0.0, 60.0);
                                        rotate_due = Some(
                                            tokio::time::Instant::now()
                                                + Duration::from_secs_f64(lead),
                                        );
                                    }
                                }
                                // Hangup wins over STT drain — unless farewell already armed.
                                if cancel.load(Ordering::Relaxed) {
                                    let reason = resolve_cancel(goodbye_pending);
                                    if !goodbye_pending {
                                        info!(
                                            "Gemini Live cancel after msg serial={serial} — closing WS now (stop API tokens)"
                                        );
                                    }
                                    break SessionExit {
                                        reason,
                                        force_hangup: goodbye_pending,
                                        wait_playout: None,
                                    };
                                }
                                // Appointments: the model calls a function and waits for
                                // its answer (no audio meanwhile); each runs on its own task.
                                let tool_calls = crate::appointments::parse_tool_calls(&v);
                                if !tool_calls.is_empty() {
                                    closing_put_off = false;
                                    if errand.is_some() {
                                        repeat_guard.let_through();
                                    }
                                    let now = tokio::time::Instant::now();
                                    let active_before = std::mem::replace(&mut last_activity_at, now);
                                    let offer_unheard = std::mem::take(&mut offer_unheard);
                                    for call in tool_calls {
                                        tool_seq += 1;
                                        if call.name != crate::end_call::NAME {
                                            last_tool_turn = Some(turns_done);
                                            last_tool_at = Some(now);
                                        }
                                        let key = if call.id.is_empty() {
                                            format!("#{tool_seq}")
                                        } else {
                                            call.id.clone()
                                        };
                                        if offer_unheard {
                                            unheard_calls.insert(key.clone());
                                        }
                                        // end_call: answered here at once; whether it counts is
                                        // ours to decide (end_call::judge), not the model's.
                                        if call.name == crate::end_call::NAME && errand.is_none() {
                                            let reason = crate::end_call::reason_label(&call.args);
                                            let spoke = audio_chunks_out > chunks_at_last_caller_eou;
                                            info!(
                                                "end_call received serial={serial} id={key} reason={reason} talk_s={} ai_spoke={spoke} stall={stall_on}",
                                                session_start.elapsed().as_secs()
                                            );
                                            // A time the caller may take for booked is seen to first,
                                            // once; not while a call for it is under way.
                                            let open_matter = appt.as_ref().filter(|a| a.looks_at_calendar() && tool_open.is_empty()).and_then(|a| {
                                                a.book.note_talk(talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language));
                                                a.book.open_matter(crate::appointments::Reminder::EndCall).or_else(|| a.book.said_done()).map(|matter| (a, matter))
                                            });
                                            // They have answered, are leaving or have gone quiet: the
                                            // call may end like any other.
                                            let talk = talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language);
                                            ask_owed = ask_owed.take().filter(|o| !talk.answered_since(o.ai));
                                            let ask_open = ask_owed.is_some() && !closing_sm.caller_done() && idle_nudges == 0;
                                            let verdict = crate::end_call::judge(&crate::end_call::Check {
                                                stalling: stall_on || live_is_stall,
                                                since_answer: first_downlink_at.map(|t| t.elapsed()),
                                                caller_turn: &caller_turn_text,
                                                ai_spoke_since_caller: spoke,
                                                booking_open: matches!(open_matter, Some((_, crate::appointments::OpenMatter::Kept(_)))),
                                                change_open: matches!(open_matter, Some((_, crate::appointments::OpenMatter::Change { .. }))),
                                                ask_owed: ask_open,
                                            });
                                            let owed = ask_owed.as_ref().filter(|_| verdict == Err(crate::end_call::Refusal::AskFirst));
                                            if owed.is_some() {
                                                // Asking to end the call is no sign of life: a line that stays
                                                // quiet is still asked about, and closed, in time.
                                                last_activity_at = active_before;
                                            }
                                            let answer = owed.map_or_else(|| crate::end_call::response(&call.id, verdict, non_blocking, spoke), |o| o.response(&call.id));
                                            if let (Err(crate::end_call::Refusal::BookingOpen | crate::end_call::Refusal::ChangeOpen), Some((a, matter))) = (verdict, &open_matter) {
                                                if a.book.is_reminded(matter) {
                                                    a.book.put_right(matter);
                                                }
                                                a.book.matter_told(matter, crate::appointments::Reminder::EndCall);
                                            }
                                            match verdict {
                                                Ok(()) => {
                                                    end_call_pending = Some(crate::end_call::Pending {
                                                        accepted_at: now,
                                                        audio_at_accept: audio_chunks_out,
                                                        eou_at_accept: local_eou_sent,
                                                        transcripts_at_accept: closing_sm.caller_updates(),
                                                        spoke_before: spoke,
                                                        reason,
                                                    });
                                                    // Our last words are under way in this turn: the turn
                                                    // the model opens on its own after this answer is the
                                                    // same goodbye again (heard twice on a real call).
                                                    let line_under_way = spoke && audio_chunks_out > chunks_at_turn_start;
                                                    if closing_repeat_guard(true, persona, false, stall_on || live_is_stall, line_under_way) {
                                                        repeat_guard.arm(
                                                            CallTurn { turns_done, caller_eous: local_eou_sent },
                                                            turns_done,
                                                            audio_chunks_out > chunks_at_turn_start,
                                                            now,
                                                        );
                                                        closing_guard = true;
                                                        info!("Gemini Live repeat guard armed serial={serial} id={key} turns_done={turns_done} (end_call after our last words)");
                                                    }
                                                }
                                                Err(why) => info!(
                                                    "end_call refused serial={serial} id={key} why={} — the call goes on",
                                                    why.as_str()
                                                ),
                                            }
                                            // Silent only once our closing line has started: called
                                            // before it, the model still says its goodbye.
                                            if let Err(e) = send_text_before_deadline(
                                                &mut sink,
                                                answer.to_string(),
                                                tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                "gemini end_call toolResponse send",
                                            )
                                            .await
                                            {
                                                warn!("end_call toolResponse send failed serial={serial}: {e:#}");
                                            }
                                            continue;
                                        }
                                        // owner may take up to ASK_WAIT).
                                        if let Some(e) = errand.clone() {
                                            if model_generating || ai_turn_open {
                                                answer_out.called(&turn_out_text, !play_head.ai_audible(Duration::ZERO), e.own_number().as_ref());
                                            }
                                            // A universal errand's offer (plan §4.3, §5.1): the program
                                            // decides. Nothing of this turn goes out meanwhile; only an
                                            // offer the owner must decide goes on to them, as a question
                                            // in their language with the action named, and the call
                                            // never hears the limit, the difference or that question.
                                            let mut proposal: Option<(crate::errands::universal::OwnerQuestion, crate::errands::universal::Proposal)> = None;
                                            if call.name == crate::errands::CHECK_PROPOSAL && errand_brief.is_some() {
                                                if let Some(g) = &errand_gate {
                                                    errand_gate::with(g, |g| g.arm_auth_hold());
                                                    if play_head.ai_audible(Duration::ZERO) {
                                                        reply_goes_on |= note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                        play_head.request_flush();
                                                        answer_out.cut(&turn_out_text, heard_turn.share(), e.own_number().as_ref());
                                                    }
                                                }
                                                // The offer the owner already has a question about: no second card.
                                                let offer = e.offer_of(&call.args);
                                                let with_owner = ask_offers
                                                    .iter()
                                                    .find(|(k, p)| ask_waiting.contains(*k) && p.same_offer(&offer))
                                                    .map(|(k, _)| !ask_not_delivered.contains(k));
                                                offer_answered.take_if(|(_, _, until)| until.is_some_and(|at| at != local_eou_sent));
                                                let said = offer_answered.as_ref().filter(|(p, _, _)| with_owner.is_none() && p.same_offer(&offer)).map(|(p, r, _)| {
                                                    e.offer_is_back(p);
                                                    r.clone()
                                                });
                                                let checked = if with_owner.is_some() || said.is_some() { None } else { e.check_proposal(&call.args).await };
                                                #[cfg(test)]
                                                replay_tests::check_takes().await;
                                                let answer_now = match checked {
                                                    _ if said.is_some() => {
                                                        info!("Gemini Live check_proposal serial={serial} id={key} — the owner has answered this offer");
                                                        said
                                                    }
                                                    _ if with_owner.is_some() => {
                                                        info!("Gemini Live check_proposal serial={serial} id={key} — the owner already has this offer");
                                                        Some(crate::errands::own_voice(errand_as_owner, crate::errands::universal::same_offer_live_json(with_owner == Some(true))))
                                                    }
                                                    // The simple errand: no card for it, and no yes to come.
                                                    Some((verdict, p)) if crate::errands::simple::on() && !matches!(verdict, crate::errands::universal::ProposalVerdict::AsAsked | crate::errands::universal::ProposalVerdict::Allow { .. }) => {
                                                        use crate::errands::{simple, universal::{Clarify, ProposalVerdict}};
                                                        info!("Gemini Live check_proposal serial={serial} id={key} proposal={} verdict={} decision=not_agreed (nobody is asked on this call)", p.proposal_id, verdict.code());
                                                        let unclear = matches!(verdict, ProposalVerdict::ClarifyWithCallee(Clarify::Time | Clarify::StillClarifying));
                                                        Some(crate::errands::own_voice(errand_as_owner, if unclear { simple::unclear_time() } else { simple::not_agreed() }))
                                                    }
                                                    Some((crate::errands::universal::ProposalVerdict::AskOwner(ask), p)) => match e.proposal_question(&ask, &p) {
                                                        Some(q) => {
                                                            info!("Gemini Live check_proposal serial={serial} id={key} proposal={} decision=ask_owner", p.proposal_id);
                                                            proposal = Some((q, p));
                                                            None
                                                        }
                                                        None => Some(crate::errands::own_voice(errand_as_owner, crate::errands::universal::owner_reply_for_live(&Default::default(), &crate::errands::universal::OwnerReply::None))),
                                                    },
                                                    Some((verdict, p)) => {
                                                        info!("Gemini Live check_proposal serial={serial} id={key} proposal={} decision={}", p.proposal_id, verdict.code());
                                                        Some(crate::errands::own_voice(errand_as_owner, verdict.to_live_json()))
                                                    }
                                                    None => Some(json!({ "error": "unavailable" })),
                                                };
                                                if let Some(response) = answer_now {
                                                    // Decided: the turn made for this answer plays (never one from before it).
                                                    if let Some(g) = &errand_gate {
                                                        errand_gate::with(g, |g| g.release_for_new_turn());
                                                    }
                                                    model_turn_pending = true;
                                                    reply_clock.disarm();
                                                    let response = crate::errands::with_unheard(response, unheard_calls.remove(&key));
                                                    // The time to send counts from here, not from before the check: on a
                                                    // slow computer the answer was dropped, and the AI went silent.
                                                    if let Err(err) = send_text_before_deadline(
                                                        &mut sink,
                                                        crate::errands::check_proposal_answer(&call.id, response).to_string(),
                                                        tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                        "gemini check_proposal toolResponse send",
                                                    )
                                                    .await
                                                    {
                                                        warn!("Gemini Live check_proposal toolResponse send failed serial={serial}: {err:#}");
                                                    }
                                                    continue;
                                                }
                                            } else if call.name != crate::errands::ASK_OWNER {
                                                warn!(
                                                    "Gemini Live toolCall the errand call did not declare serial={serial} name={}",
                                                    call.name
                                                );
                                                let msg = crate::appointments::tool_response(
                                                    &call.id,
                                                    &call.name,
                                                    json!({ "error": "unavailable" }),
                                                    true,
                                                    false,
                                                );
                                                let _ = send_text_before_deadline(
                                                    &mut sink,
                                                    msg.to_string(),
                                                    tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                    "gemini toolResponse send",
                                                )
                                                .await;
                                                continue;
                                            }
                                            // The offer's question to the owner, or the model's own.
                                            let call_args = match proposal.as_ref() {
                                                Some((q, _)) => q.ask_args(),
                                                None => call.args.clone(),
                                            };
                                            let question =
                                                call_args.get("question").and_then(Value::as_str).unwrap_or("").to_string();
                                            let waiting = ask_questions.iter()
                                                .filter(|(k, _)| ask_waiting.contains(*k) && !ask_not_delivered.contains(*k))
                                                .map(|(_, q)| q);
                                            let so_far = told_with_answers.take_if(|at| *at == local_eou_sent && proposal.is_none()).and_then(|_| e.answer_so_far());
                                            let one_thing = proposal.is_none() && call_args["things"].as_array().is_none_or(|t| t.len() < 2);
                                            let at_hand = if one_thing { e.has_at_hand(&question) } else { None };
                                            let again = if proposal.is_some() {
                                                None
                                            } else if let Some(answer) = at_hand {
                                                Some((answer, "it is among the details the AI has"))
                                            } else if let Some(answer) = so_far {
                                                Some((answer, "what the owner has said so far"))
                                            } else {
                                                crate::errands::ask_again(&mut owner_answered, local_eou_sent, waiting, &question)
                                                    .or_else(|| e.answered_already(&question).map(|a| (a, "the owner has answered it on this call")))
                                            };
                                            if let Some((response, why)) = again {
                                                let response = crate::errands::with_unheard(response, unheard_calls.remove(&key));
                                                let msg = crate::errands::ask_response(&call.id, response, true);
                                                match send_text_before_deadline(
                                                    &mut sink,
                                                    msg.to_string(),
                                                    tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                    "gemini toolResponse send",
                                                )
                                                .await
                                                {
                                                    Ok(()) => {
                                                        ask_answer_in = Some(tokio::time::Instant::now());
                                                        info!(
                                                            "Gemini Live toolCall serial={serial} name={} id={key} — asked again: {why}",
                                                            call.name
                                                        )
                                                    }
                                                    Err(e) => warn!("Gemini Live toolResponse send failed serial={serial}: {e:#}"),
                                                }
                                                continue;
                                            }
                                            let ticket = match e.ask_send(&call_args, crate::errands::ASK_WAIT) {
                                                Ok(t) => t,
                                                Err(refused) => {
                                                    // An offer's question that cannot go out: no answer from the
                                                    // owner, never a yes; what was refused (it names the limit) stays here.
                                                    let msg = if proposal.is_some() {
                                                        if let Some(g) = &errand_gate {
                                                            errand_gate::with(g, |g| g.release_for_new_turn());
                                                        }
                                                        let none = crate::errands::universal::owner_reply_for_live(&Default::default(), &crate::errands::universal::OwnerReply::None);
                                                        crate::errands::check_proposal_answer(&call.id, crate::errands::own_voice(errand_as_owner, none))
                                                    } else {
                                                        crate::errands::ask_response(&call.id, refused, true)
                                                    };
                                                    let _ = send_text_before_deadline(
                                                        &mut sink,
                                                        msg.to_string(),
                                                        tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                        "gemini toolResponse send",
                                                    )
                                                    .await;
                                                    continue;
                                                }
                                            };
                                            // Blocking: the AI says nothing until the call is
                                            // answered. A question that has reached the owner is
                                            // answered at once with that news, and only then may
                                            // the AI say it is asking them (the errand exception:
                                            // never before the question has gone out); the owner's
                                            // answer follows as a note. One that cannot reach them
                                            // is answered at once with what to do instead.
                                            let blocking = true;
                                            // They said goodbye and have said nothing since: they do not
                                            // wait 40 s for the owner's answer (the call once did, on a
                                            // line the shop had left).
                                            // One that can reach the owner now is kept open a few seconds, and
                                            // they are asked to stay for it: the owner often answers within
                                            // five ([`crate::errands::LEAVING_HOLD`]).
                                            let leaving = goodbye_pending && bye_from_caller && !post_arm_talk;
                                            let reached = ticket.reached_owner();
                                            if let Some((q, p)) = proposal.as_ref() {
                                                e.note_offer(&ticket, q, p);
                                            }
                                            // What the owner sees of the model's own question: with the other
                                            // side's words that hold a number it left out. Shown that, they
                                            // have been asked about it.
                                            if proposal.is_none() {
                                                let shows = crate::errands::universal::numbers_in(ticket.sent());
                                                if let Some(floor) = voice_floor.as_mut() {
                                                    e.with_consent(|c| floor.asked_as_sent(&shows, c));
                                                }
                                                ask_shows.insert(key.clone(), shows);
                                            }
                                            if leaving {
                                                ask_leaving_until = Some(tokio::time::Instant::now() + crate::errands::LEAVING_HOLD);
                                            }
                                            info!(
                                                "Gemini Live toolCall serial={serial} name={} id={key} blocking={blocking} reached_owner={reached} leaving={leaving} (errand: ask the owner) talk_s={}",
                                                call.name,
                                                session_start.elapsed().as_secs()
                                            );
                                            model_turn_pending = true;
                                            reply_clock.disarm();
                                            // The question of the program's it takes the place of is no news any more:
                                            // said now, it would cut this one off.
                                            instead_due = None;
                                            ask_waiting.insert(key.clone());
                                            // An offer's question names the owner's limit: what a later
                                            // note may say of it is the offer alone (plan §4.3).
                                            let kept_question = match proposal.as_ref() {
                                                Some((_, p)) => e.brief().map(|b| crate::errands::universal::public_offer_summary(&b, p)).unwrap_or_default(),
                                                None => question,
                                            };
                                            ask_questions.insert(key.clone(), kept_question);
                                            if let Some((q, p)) = proposal.as_ref() {
                                                ask_offers.insert(key.clone(), p.clone());
                                                ask_cards.insert(key.clone(), q.clone());
                                            }
                                            // The gate: nothing more goes out until the question is
                                            // with the owner; what is queued now (an "I'll ask" said
                                            // before it got there) is not played (plan §4.3, P5).
                                            if let Some(g) = &errand_gate {
                                                errand_gate::with(g, |g| {
                                                    g.on_ask_owner_start(&key);
                                                    if reached {
                                                        g.on_ask_owner_result(&key, true);
                                                    }
                                                });
                                                // Not what the owner answered: that is heard to where it goes.
                                                if !reached && play_head.ai_audible(Duration::ZERO) && !answer_out.is_telling() {
                                                    reply_goes_on |= note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                    play_head.request_flush();
                                                    answer_out.cut(&turn_out_text, heard_turn.share(), errand.as_ref().and_then(|e| e.own_number()).as_ref());
                                                }
                                            }
                                            if reached {
                                                still_asking_at_eou = local_eou_sent;
                                                ask_told = false;
                                                ask_note_owed = true;
                                                // An offer's question with the owner: the call hears to hold off, never the question.
                                                let unheard = unheard_calls.remove(&key);
                                                let first = told_first(&answer_out, &e, ask_questions.get(&key).filter(|_| proposal.is_none()));
                                                let msg = match proposal.as_ref() {
                                                    Some(_) => crate::errands::check_proposal_answer(
                                                        &call.id,
                                                        crate::errands::told_right::with_first(crate::errands::with_goodbye(crate::errands::with_unheard(crate::errands::own_voice(errand_as_owner, crate::errands::universal::with_owner_live_json()), unheard), leaving), first),
                                                    ),
                                                    None => crate::errands::ask_response(&call.id, crate::errands::told_right::with_first(crate::errands::with_goodbye(crate::errands::with_unheard(crate::errands::ask_sent_response(), unheard), leaving), first), true),
                                                };
                                                match send_text_before_deadline(
                                                    &mut sink,
                                                    msg.to_string(),
                                                    tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                    "gemini toolResponse send",
                                                )
                                                .await
                                                {
                                                    Ok(()) => info!(
                                                        "Gemini Live errand question sent serial={serial} id={key} — the AI may say it is asking the owner"
                                                    ),
                                                    Err(e) => {
                                                        tool_open.insert(key.clone());
                                                        warn!("Gemini Live toolResponse send failed serial={serial}: {e:#}");
                                                    }
                                                }
                                            } else {
                                                tool_open.insert(key.clone());
                                                ask_not_delivered.insert(key.clone());
                                            }
                                            let tx = tool_tx.clone();
                                            let gen = live_gen;
                                            tool_tasks.retain(|h| !h.is_finished());
                                            tool_tasks.push(crate::call_snap::spawn_in_scope(async move {
                                                let response = e.ask_wait_with_delivery(ticket, || {
                                                    let _ = tx.send(ToolEvent::AskDelivered { gen, key: key.clone(), id: call.id.clone() });
                                                }).await;
                                                // The owner's reply to an offer: the next step, without the limit.
                                                let response = match proposal.as_ref() {
                                                    Some((q, p)) => e.proposal_answer(q, p, &response),
                                                    None => response,
                                                };
                                                #[cfg(test)]
                                                replay_tests::hold_tool_answer().await;
                                                let _ = tx.send(ToolEvent::Done(ToolDone {
                                                    gen,
                                                    key,
                                                    id: call.id,
                                                    name: call.name,
                                                    response,
                                                    blocking,
                                                    after_speech: None,
                                                    calendar: false,
                                                }));
                                            }));
                                            continue;
                                        }
                                        // No appointments with a sales / scam caller.
                                        let Some(a) = appt.clone().filter(|_| !stall_on) else {
                                            // No functions were declared: answer so it does not wait.
                                            warn!(
                                                "Gemini Live toolCall without appointments serial={serial} name={} stall={stall_on}",
                                                call.name
                                            );
                                            let msg = crate::appointments::tool_response(
                                                &call.id,
                                                &call.name,
                                                json!({ "error": "unavailable" }),
                                                true,
                                                false,
                                            );
                                            let _ = send_text_before_deadline(
                                                &mut sink,
                                                msg.to_string(),
                                                tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                                "gemini toolResponse send",
                                            )
                                            .await;
                                            continue;
                                        };
                                        let blocking = a.waits_for(&call.name, non_blocking);
                                        // Called after the model began its reply (see RepeatGuard).
                                        let after_speech = (call.name == crate::appointments::PROPOSE
                                            && spoke_since_caller(
                                                audio_chunks_out,
                                                chunks_at_turn_start,
                                                downlink_pcm_bytes,
                                                bytes_at_last_caller_eou,
                                            ))
                                            .then_some(CallTurn { turns_done, caller_eous: local_eou_sent });
                                        info!(
                                            "Gemini Live toolCall serial={serial} name={} id={key} blocking={blocking} after_speech={} stall={stall_on} talk_s={}",
                                            call.name,
                                            after_speech.is_some(),
                                            session_start.elapsed().as_secs()
                                        );
                                        if blocking {
                                            // The model waits for the answer: it owes a reply.
                                            model_turn_pending = true;
                                            reply_clock.disarm();
                                            tool_open.insert(key.clone());
                                        } else {
                                            tool_bg.insert(key.clone());
                                        }
                                        let talk = talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language);
                                        let tx = tool_tx.clone();
                                        let gen = live_gen;
                                        let dropped = Arc::new(AtomicBool::new(false));
                                        tool_dropped.insert(key.clone(), dropped.clone());
                                        tool_tasks.retain(|h| !h.is_finished());
                                        tool_tasks.push(crate::call_snap::spawn_in_scope(async move {
                                            let response = a.run_tool_unless(&call, &dropped, &talk).await;
                                            #[cfg(test)]
                                            replay_tests::hold_tool_answer().await;
                                            let _ = tx.send(ToolEvent::Done(ToolDone {
                                                gen,
                                                key,
                                                id: call.id,
                                                name: call.name,
                                                response,
                                                blocking,
                                                after_speech,
                                                calendar: a.looks_at_calendar(),
                                            }));
                                        }));
                                    }
                                }
                                for id in crate::appointments::parse_tool_cancellation(&v) {
                                    if let Some(dropped) = tool_dropped.get(&id) {
                                        dropped.store(true, Ordering::SeqCst);
                                    }
                                    let dropped_open = tool_open.remove(&id) || tool_bg.remove(&id);
                                    if dropped_open {
                                        info!(
                                            "Gemini Live toolCallCancellation serial={serial} id={id} — its answer will not be sent"
                                        );
                                    }
                                    // An errand's question still waits for the owner,
                                    // including one that already reached them (that one
                                    // is not in tool_open). The model dropped it: the AI
                                    // is told so, as context that asks for no reply, and
                                    // gets the answer as a note. Counted with the note
                                    // after later turns. The next one waits for them to
                                    // speak again.
                                    if ask_waiting.contains(&id) {
                                        ask_cancelled.insert(id.clone());
                                        let questions = delivered_questions(&ask_waiting, &ask_not_delivered, &ask_questions);
                                        let brief_now = errand.as_ref().and_then(|e| e.brief());
                                        if !ask_not_delivered.contains(&id)
                                            && send_still_asking_note(&mut sink, errand_as_owner, errand_lang, &questions, brief_now.as_ref(), &mut still_asking_reminders).await
                                        {
                                            still_asking_at_eou = local_eou_sent;
                                        }
                                    }
                                }
                                // Caller words in this message: what the model says next
                                // answers them — checked before the repeat guard, so a
                                // short 「嗯」 is not taken for nobody asking.
                                if their_words {
                                    repeat_guard.caller_words();
                                }
                                // A turn the model opened on its own to say again what it said
                                // before propose_appointment: not played, not written down.
                                // Only its audio starts that; a transcript alone is the end
                                // of the turn before and is written down as usual.
                                let has_audio = server_msg_has_audio(&v);
                                let model_output = has_audio || output_transcription_text(&v).is_some();
                                // A new reply: the one before, if cut off, keeps only the
                                // words heard (its late words are in by now). Before any
                                // mark of this reply is taken: the cut moves what follows.
                                // Nor does what was queued when a function was called and not
                                // played count against what came after its answer, in the
                                // same turn and heard whole.
                                if has_audio && (!model_generating || std::mem::take(&mut reply_goes_on)) {
                                    reply_goes_on = false;
                                    settle_reply_cut(&mut heard_turn, &transcript_out, serial, "next_reply");
                                    heard_turn.begin(play_head.handed_total());
                                    play_head.mark_reply(crate::said_at::ai_reply(serial, &transcript_out));
                                }
                                // An appointment's call-back: this reply of the model's is held
                                // off the line until the callee has really spoken (CallbackFloor).
                                let cb_hold = cb_once
                                    && if has_audio { !cb_floor.model_audio() } else { !cb_floor.on_line };
                                if cb_hold && has_audio && cb_held_mark.is_none() {
                                    cb_held_mark = transcript_out
                                        .as_ref()
                                        .and_then(|b| b.lock().ok().map(|g| g.len()));
                                }
                                let was_dropping = repeat_guard.is_dropping();
                                if was_dropping && cut_in {
                                    let (chars, alike) = said_again.dropped();
                                    info!("Gemini Live repeat drop cut short serial={serial} chars={chars} similar_pct={alike}");
                                }
                                let repeat_drop = model_output
                                    && repeat_guard.drops(
                                        has_audio,
                                        turns_done,
                                        audio_chunks_out > chunks_at_turn_start,
                                        local_eou_sent,
                                        activity_open,
                                        tokio::time::Instant::now(),
                                    );
                                if repeat_drop && !was_dropping {
                                    repeat_drops += 1;
                                    info!(
                                        "Gemini Live unasked turn after {} serial={serial} n={repeat_drops} — repeat dropped (not played, not transcribed)",
                                        if closing_guard { "our closing" } else { "propose_appointment" }
                                    );
                                }
                                if let Some(said) = output_transcription_text(&v) {
                                    said_again.words(said, has_audio || ai_turn_open, repeat_drop);
                                }
                                // The model's instructions, or its narration about the call after its
                                // last line ("The user confirmed…"): left out from there to the end
                                // of the turn; the words before it in this piece stay.
                                let mut leak_keep: Option<String> = None;
                                if !out_leak_turn {
                                    if let Some(t) = output_transcription_text(&v) {
                                        let keep = if looks_like_leaked_internals(t) || (errand.is_some() && reads_out_note(&format!("{raw_out_text}{t}"))) {
                                            Some(String::new())
                                        } else {
                                            narration_start(t).map(|i| t[..i].trim_end().to_string())
                                        };
                                        if let Some(keep) = keep {
                                            out_leak_turn = true;
                                            // Its transcript is the speech-to-text of its audio: the
                                            // narration is being spoken too. What is queued is not
                                            // played and the rest of this turn stays off the line.
                                            let cut = play_head.ai_audible(Duration::ZERO);
                                            if cut {
                                                play_head.request_flush();
                                            }
                                            if model_generating || has_audio {
                                                mute_model_audio = true;
                                                play_head.set_generating(false);
                                            }
                                            warn!(
                                                "Gemini Live output transcript leaked model instructions or narration serial={serial} kept_chars={} cut_playback={cut} — dropped and muted for the rest of this turn",
                                                keep.chars().count()
                                            );
                                            leak_keep = Some(keep).filter(|k| !k.is_empty());
                                        }
                                    }
                                }
                                // International call: the model's words during the carrier's
                                // prompt are not played, so not written down either; nor
                                // anything it says to a recording / voice menu.
                                let intl_drop = intl_drops_model_audio(intl_gate, prompt_reply_until, ivr_since.is_some());
                                // …and what it says before (held, maybe played later) is.
                                let intl_hold = matches!(intl_gate, IntlGate::Waiting { .. });
                                // An errand: the program's gate (errand_gate) decides here, before
                                // any of it is played or written down. Our closing accepted
                                // (goodbye armed) tells it a further turn is not played.
                                let gate_drop = match errand_gate.as_ref() {
                                    Some(g) if model_output => errand_gate::with(g, |g| {
                                        if !(goodbye_pending || end_call_pending.is_some()) {
                                            if g.closing_accepted() {
                                                g.on_end_call_withdrawn();
                                            }
                                        } else if !g.closing_accepted() {
                                            g.on_end_call_accepted(g.turn_passed_audio() && caller_turn_text.trim().is_empty());
                                        } else if has_audio && !caller_turn_text.trim().is_empty() {
                                            // Their words after our goodbye: the reply to them plays once.
                                            g.on_their_words_after_closing();
                                        }
                                        g.set_to_recording(!errand_queue && errand_vm_at.is_none() && errand_rec.to_recording());
                                        let drop = if has_audio { !g.admit_audio(model_audio_bytes(&v)) } else { !g.allows_audio() };
                                        if drop && has_audio {
                                            tracing::debug!("Gemini Live errand gate serial={serial} state={:?} — model audio kept off the line", g.state());
                                        }
                                        drop
                                    }),
                                    _ => false,
                                };
                                // An errand call: our own words read back in a script none of
                                // the AI's languages use are a speech-to-text slip (「七」 came
                                // back as 「सात」), left out of the captions and the record —
                                // unless the other side speaks that script (their Hebrew
                                // or Arabic is the call's; a slip in another script still goes).
                                if errand.is_some() {
                                    for s in extract_transcription_snippets(&v).0 {
                                        note_other_scripts(&s, &mut caller_scripts);
                                    }
                                    if let Some(b) = call_language.lang().and_then(sister_script).filter(|b| !caller_scripts.contains(b)) {
                                        caller_scripts.push(b);
                                    }
                                    if let Some(t) = output_transcription_text(&v) {
                                        note_own_scripts(t, &call_language, &mut caller_scripts);
                                    }
                                }
                                let ai_stt_slip = if errand.is_some() {
                                    output_transcription_text(&v)
                                        .filter(|t| has_unheard_script(t, &caller_scripts))
                                        .map(|t| (t.to_string(), without_unheard_scripts(t, &caller_scripts)))
                                } else {
                                    None
                                };
                                let v_clean;
                                let v_tx = if let Some(keep) = leak_keep.as_deref().filter(|_| !(repeat_drop || intl_drop || gate_drop)) {
                                    v_clean = with_output_transcription(&v, keep);
                                    &v_clean
                                } else if (out_leak_turn || repeat_drop || intl_drop || gate_drop) && output_transcription_text(&v).is_some() {
                                    v_clean = without_output_transcription(&v);
                                    &v_clean
                                } else if let Some((raw, fixed)) = &ai_stt_slip {
                                    info!("Errand: AI transcript in a script the call does not use serial={serial} raw={raw} kept={fixed:?}", raw = Said(raw), fixed = fixed.as_deref().map(Said));
                                    v_clean = match fixed {
                                        Some(t) => with_output_transcription(&v, t),
                                        None => without_output_transcription(&v),
                                    };
                                    &v_clean
                                } else {
                                    &v
                                };
                                // Its audio counts while its words are written down (a muted
                                // rest after a cut is, a dropped repeat or leak is not).
                                if has_audio && !(out_leak_turn || repeat_drop || intl_drop || gate_drop) {
                                    heard_turn.model_audio(model_audio_bytes(&v));
                                }
                                // Words that come in just after a turn ended with no new audio
                                // are that turn's late tail, not a new turn.
                                if ai_turn_tx_mark.is_none()
                                    && output_transcription_text(v_tx).is_some()
                                    && (has_audio || last_turn_complete_at.map_or(true, |t| t.elapsed() >= LATE_TRANSCRIPT_TAIL))
                                {
                                    ai_turn_tx_mark = transcript_out
                                        .as_ref()
                                        .and_then(|b| b.lock().ok().map(|g| g.len()));
                                }
                                // The caller's words often come in after the AI began
                                // answering them: written before that answer, unless the
                                // caller is talking now (then they cut in over it).
                                let caller_before = if activity_open { None } else { ai_turn_tx_mark.as_mut() };
                                if let Some(at) = append_transcriptions_ordered(v_tx, &transcript_out, caller_before) {
                                    heard_turn.words_at(at);
                                }
                                let (in_tx, out_tx) = extract_transcription_snippets(v_tx);
                                // An errand: live captions for the owner's web console.
                                if let Some(e) = &errand {
                                    for s in &in_tx {
                                        e.caption(true, s);
                                    }
                                    for s in &out_tx {
                                        e.caption(false, s);
                                    }
                                }
                                // The note before goodbye due now (the AI's turn is over): sent
                                // once the other side's words of this frame are read below, and
                                // not at all when they say goodbye there (plan §5.7).
                                // Prefer a COMPLETE recap (matter filled in) before any hangup.
                                // Greeting 「我幫您轉達」 and trailing 「關於」 must not arm.
                                // Arm as soon as STT shows a complete recap — do not wait for a
                                // later turnComplete (Live STT often arrives after generationComplete).
                                for s_raw in &out_tx {
                                    // The snippet as it came (a new word starts with a space) goes into
                                    // the windows; everything else reads it trimmed.
                                    let s = s_raw.trim();
                                    let s_raw = tx_carry(&mut out_space_held, s_raw);
                                    let s_raw = s_raw.as_str();
                                    push_tx_window(&mut out_tx_window, s_raw, 800);
                                    push_tx_window(&mut out_tx_turn, s_raw, 800);
                                    push_tx_window(&mut ai_reply_text, s_raw, 400);
                                    if let Some(o) = ask_owed.as_mut() {
                                        push_tx_window(&mut o.said, s_raw, 400);
                                    }
                                    push_tx_window(&mut turn_out_text, s_raw, 400);
                                    offer_hold.ai_words(&turn_out_text, crate::closing::says_more_than_greetings(&turn_out_text));
                                    // Whitelist urgent call: dialing is decided by the AI saying its hold-on
                                    // line ([crate::urgent_call::should_start_urgent_dial]); the keyword table
                                    // lets weak hold-on phrases ("hold on", "ちょっと待って") and a repeated
                                    // line count too.
                                    if let Some(ctl) = urgent_ctl.as_ref() {
                                        let caller_urgent = is_urgent_whitelist_turn(&in_tx_window);
                                        let hold = crate::urgent_call::should_start_urgent_dial(caller_urgent, &turn_out_text);
                                        if ctl.hold_said_at().is_none() && hold {
                                            info!("Whitelist urgent call: the AI said its hold-on line serial={serial}");
                                            ctl.note_hold_line_from(turn_base_bytes);
                                        }
                                        if caller_urgent {
                                            push_tx_window(&mut ai_after_urgent, s_raw, 800);
                                            if ctl.hold_said_at().is_none() && crate::urgent_call::repeats_a_line(&ai_after_urgent) {
                                                info!(
                                                    "Whitelist urgent call: the AI said the same line twice after the urgent words serial={serial} — taken as its hold-on line"
                                                );
                                                ctl.note_hold_line_from(turn_base_bytes);
                                            }
                                        }
                                        if ctl.hold_said_at().is_some() && !urgent_transfer_fired {
                                            urgent_transfer_fired = true;
                                            if let Some(ut) = stall.as_ref().and_then(|c| c.urgent_transfer.as_ref()) {
                                                let said = if !in_tx_window.trim().is_empty() {
                                                    in_tx_window.as_str()
                                                } else {
                                                    caller_text_all.as_str()
                                                };
                                                info!(
                                                    "Whitelist urgent call: AI hold-on line triggered urgent transfer/alert serial={serial} chars={}",
                                                    said.chars().count()
                                                );
                                                (ut.0)(said);
                                            }
                                        }
                                    } else if !urgent_transfer_fired {
                                        // Alert-only (no urgent call to the owner): checked once the AI
                                        // starts replying so the caller's full sentence is in `in_tx_window`.
                                        if let Some(ut) = stall.as_ref().and_then(|c| c.urgent_transfer.as_ref()) {
                                            if is_urgent_whitelist_turn(&in_tx_window) {
                                                urgent_transfer_fired = true;
                                                info!(
                                                    "Whitelist caller reported an urgent matter serial={serial} chars={} — triggering urgent transfer/alert",
                                                    in_tx_window.chars().count()
                                                );
                                                (ut.0)(&in_tx_window);
                                            }
                                        }
                                    }
                                    if cb_hold {
                                        // Its closing counts once it plays.
                                        if cb_floor.held.is_some() {
                                            push_tx_window(&mut cb_held_text, s_raw, 400);
                                        }
                                        continue;
                                    }
                                    if persona {
                                        // Words of a turn already over (the transcript lags the
                                        // audio): judged as that turn — the AI's 「晚點再打給你」
                                        // after the caller's wrap-up closes the call.
                                        if errand.is_none() && !model_generating {
                                            let ev = closing_sm.on_ai_late(s, turn_ends_with_closing, stall_on && !wrap_up_sent);
                                            if crate::log_text::enabled() {
                                                info!(
                                                    "closing_debug ai_late serial={serial} piece={:?} state={} event={ev:?}",
                                                    Said(s),
                                                    closing_sm.state().name()
                                                );
                                            }
                                            if ev == crate::closing::ClosingEvent::Withdrawn && goodbye_pending {
                                                goodbye_pending = false;
                                                caller_end_signal = false;
                                                output_goodbye_at = None;
                                                end_reason = SessionEndReason::WsClosed;
                                                info!(
                                                    "Persona closing withdrawn (the AI asked something after its closing words) serial={serial}"
                                                );
                                            } else if ev == crate::closing::ClosingEvent::FarewellsExchanged
                                                && arm_on_farewells_exchanged(
                                                    !callback,
                                                    &mut goodbye_pending,
                                                    &mut caller_end_signal,
                                                    &mut end_reason,
                                                )
                                            {
                                                info!(
                                                    "Persona farewells exchanged after the caller's pre-closing (AI words came after its turn) serial={serial} text={s} — hang up once our words have played",
                                                    s = Said(s)
                                                );
                                            }
                                        }
                                        // Natural closing from the model ends the call; no recap gate.
                                        // Never on the opening line (caller has not spoken yet).
                                        // An errand's words go with what it said before them: its
                                        // opening 「お忙しいところ失礼いたします」 is no farewell.
                                        // …and asked nothing before it: a question and a goodbye
                                        // in one breath wait for the answer.
                                        let closing = if errand.is_some() {
                                            let active_lang = (!call_language.is_other())
                                                .then(|| call_language.lang().unwrap_or(errand_lang));
                                            errand_closing_in(&out_tx_window, errand_ai_opened, active_lang)
                                                && !crate::errands::asks_before_bye(&ai_reply_text)
                                        } else {
                                            looks_like_persona_closing(s) || looks_like_persona_closing(&out_tx_window)
                                        };
                                        // Not before they have answered the opening: the shop
                                        // took it for the end of the call.
                                        if closing && unanswered {
                                            if (model_generating || has_audio) && !mute_model_audio {
                                                mute_model_audio = true;
                                                play_head.set_generating(false);
                                                info!("Persona closing ignored serial={serial} — nobody has answered the opening yet, the rest of the turn is not heard text={s}", s = Said(s));
                                                // Or the first words of a later turn close the call with it.
                                                out_tx_window.clear();
                                            }
                                            continue;
                                        }
                                        if closing
                                            && !callback
                                            && !wrap_up_sent
                                            && only_carrier_prompt_so_far(
                                                &caller_text_all,
                                                carrier_prompt_until,
                                                last_caller_voice_at,
                                            )
                                        {
                                            if !goodbye_pending {
                                                info!(
                                                    "Persona closing ignored serial={serial} — caller only played the carrier international-call prompt text={s}",
                                                    s = Said(s)
                                                );
                                            }
                                            continue;
                                        }
                                        // Stalling: our 掰掰 must not reach a sales / scam caller.
                                        // The transcript runs ahead of the phone's playout,
                                        // so the rest of this reply (the farewell) is dropped
                                        // and the model is told to hold them with a question.
                                        if stall_on && !wrap_up_sent {
                                            push_tx_window(&mut stall_tx, s_raw, 200);
                                            if ends_with_farewell(&stall_tx)
                                                && !stall_keep_after_turn
                                                && !stall_turn_kept
                                                && stall_keeps < STALL_KEEP_MAX
                                            {
                                                stall_keeps += 1;
                                                stall_turn_kept = true;
                                                stall_keep_due = None;
                                                let preview: String = stall_tx.chars().rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
                                                stall_tx.clear();
                                                let cut = play_head.ai_audible(Duration::ZERO);
                                                if cut || model_generating {
                                                    note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                }
                                                if cut {
                                                    play_head.request_flush();
                                                }
                                                if model_generating {
                                                    mute_model_audio = true;
                                                    play_head.set_generating(false);
                                                    stall_keep_after_turn = true;
                                                } else {
                                                    model_turn_pending = true;
                                                    reply_clock.disarm();
                                                    if let Err(e) = send_text_before_deadline(
                                                        &mut sink,
                                                        in_spoken_language(persona_stall_keep_with_retain(true, &mut stall_engine, serial, kick_lang), Some(call_language.spoken())),
                                                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                                        "gemini persona stall keep send",
                                                    )
                                                    .await
                                                    {
                                                        warn!("Persona stall keep send failed serial={serial}: {e:#}");
                                                    }
                                                }
                                                info!(
                                                    "Persona stall: AI started a farewell — cut={cut} keep nudge n={stall_keeps} {} serial={serial} text={preview}",
                                                    if stall_keep_after_turn { "after this generation" } else { "sent" },
                                                    preview = Said(&preview)
                                                );
                                            }
                                        }
                                        if closing && stall_on && !wrap_up_sent {
                                            continue;
                                        }
                                        if closing && (caller_had_voice || wrap_up_sent) {
                                            if !goodbye_pending {
                                                info!(
                                                    "Persona closing armed serial={serial} wrap_up={wrap_up_sent} text={s}",
                                                    s = Said(s)
                                                );
                                            }
                                            goodbye_pending = true;
                                            end_reason = SessionEndReason::Goodbye;
                                        }
                                        continue;
                                    }
                                    let complete = looks_like_complete_relay_ack(s)
                                        || looks_like_complete_relay_ack(&out_tx_window);
                                    let named = recap_names_matter(s)
                                        || recap_names_matter(&out_tx_window);
                                    if complete && (named || asked_clarify) {
                                        if !saw_relay_ack {
                                            info!(
                                                "Complete relay recap serial={serial} text={s}",
                                                s = Said(s)
                                            );
                                        }
                                        let first_arm = !goodbye_pending;
                                        saw_relay_ack = true;
                                        goodbye_pending = true;
                                        if first_arm {
                                            info!(
                                                "Goodbye armed (complete recap STT) serial={serial} — wait player drain+idle then {hangup_delay_ms}ms then WAV (do not cut Gemini)"
                                            );
                                        }
                                    } else if complete && !named && !asked_clarify {
                                        info!(
                                            "Matter-less recap — not arming hangup serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    } else if looks_like_incomplete_relay(s)
                                        || looks_like_incomplete_relay(&out_tx_window)
                                    {
                                        info!(
                                            "Incomplete recap trailing 關於 — not arming hangup serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    } else if looks_like_backchannel(s)
                                        || looks_like_backchannel(&out_tx_window)
                                    {
                                        info!(
                                            "Backchannel without recap — not arming hangup serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    }
                                    let farewell = looks_like_goodbye(s)
                                        || looks_like_goodbye(&out_tx_window);
                                    if farewell && !saw_relay_ack {
                                        info!(
                                            "Goodbye phrase without complete relay ack — not arming hangup serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    }
                                }
                                // An errand waiting for the owner's answer after the AI told
                                // them it is asking: a turn that runs on (its own answer to
                                // the question) is cut where it is; a line that it is still
                                // waiting plays whole. The note after the turn says how to
                                // answer meanwhile.
                                if errand.is_some()
                                    && !out_tx.is_empty()
                                    && !goodbye_pending
                                    && ask_waiting.iter().any(|k| !ask_not_delivered.contains(k))
                                    && waiting_turn_cut_due(ask_told, ask_cut_turn, &turn_out_text)
                                {
                                    ask_cut_turn = true;
                                    ask_wait_cuts += 1;
                                    let cut = play_head.ai_audible(Duration::ZERO);
                                    if cut || model_generating {
                                        note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                    }
                                    if cut {
                                        play_head.request_flush();
                                    }
                                    if model_generating {
                                        mute_model_audio = true;
                                        play_head.set_generating(false);
                                    }
                                    info!(
                                        "Gemini Live errand waiting for the owner serial={serial} n={ask_wait_cuts} cut_playback={cut} — the AI ran on: rest of the turn cut text={t}",
                                        t = Said(&turn_out_text)
                                    );
                                }
                                // Caller farewell also arms hangup (after model turn / idle).
                                for s_raw in &in_tx {
                                    let s = s_raw.trim();
                                    let s_raw = tx_carry(&mut in_space_held, s_raw);
                                    let s_raw = s_raw.as_str();
                                    if cb_once {
                                        cb_floor.callee.words(s_raw);
                                    }
                                    if caller_turn_break && !s_raw.trim().is_empty() {
                                        caller_turn_break = false;
                                        mark_caller_turn(&mut in_tx_window);
                                    }
                                    push_tx_window(&mut in_tx_window, s_raw, 800);
                                    push_tx_window(&mut caller_text_all, s_raw, 400);
                                    push_tx_window(&mut caller_recent, s_raw, 400);
                                    // A soft answer can have words but no local voice event.
                                    // Retire the previous question just as a local turn end
                                    // would. Never clear a question in the current AI turn.
                                    if errand.is_some() && !s.is_empty() {
                                        // The pickup check already accepts transcribed speech.
                                        // The no-voice timer and closing check must agree.
                                        caller_had_voice = true;
                                        last_activity_at = tokio::time::Instant::now();
                                        if ai_spoke_since_caller && !ai_turn_open && turn_out_text.is_empty() {
                                            ai_reply_text.clear();
                                        }
                                    }
                                    push_tx_window(&mut caller_turn_text, s_raw, 400);
                                    // Only the carrier's recorded warning so far: the caller has
                                    // not spoken. Its words (its "fraud" too, in any language)
                                    // count for nothing and are not left in the windows; the
                                    // caller's first words right after it are kept.
                                    let heard = carrier_filter.hear(persona && !callback, &caller_text_all, s_raw);
                                    if heard != CarrierHeard::Caller {
                                        in_tx_window.clear();
                                        caller_recent.clear();
                                        caller_turn_text.clear();
                                    }
                                    let first_words = match heard {
                                        CarrierHeard::Caller => String::new(),
                                        CarrierHeard::Warning => continue,
                                        CarrierHeard::WarningThenCaller(words) => {
                                            push_tx_window(&mut in_tx_window, &words, 800);
                                            push_tx_window(&mut caller_recent, &words, 400);
                                            push_tx_window(&mut caller_turn_text, &words, 400);
                                            words
                                        }
                                    };
                                    push_tx_window(&mut caller_words_this_turn, if first_words.is_empty() { s_raw } else { &first_words }, 400);
                                    let s = if first_words.is_empty() { s } else { first_words.trim() };
                                    store_turn_text.push_str(s);
                                    if errand.is_some() && crate::errands::store_chased(s) && ask_waiting.iter().any(|k| !ask_not_delivered.contains(k)) {
                                        shop_chase_at = Some(tokio::time::Instant::now());
                                        shop_chase_chunks = audio_chunks_out;
                                    }
                                    let offer_now = offer_hold::Now {
                                        no_reply_to_them: wrap_up_sent || errand_menu_since.is_some() || errand_queue
                                            || errand_vm_at.is_some() || errand_voicemail || errand_carrier.is_some(),
                                        approved: errand.as_ref().and_then(|e| e.brief()).is_some_and(|b| b.commit_guard.owner_approved),
                                        their_turns: local_eou_sent,
                                        owes_answer: answer_out.answer_next(),
                                    };
                                    answer_out.they_spoke();
                                    if let (Some(floor), Some(e)) = (voice_floor.as_mut().filter(|_| !pickup_words), errand.as_ref()) {
                                        match e.with_consent(|c| floor.their_words(s, !tool_open.is_empty(), c)) {
                                            Some(take) => {
                                                if play_head.ai_audible(Duration::ZERO) {
                                                    note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                    play_head.request_flush();
                                                }
                                                match take {
                                                    voice_floor::Take::Tell(note) => {
                                                        send_errand_note(&mut sink, serial, note, "gemini errand floor cut send").await;
                                                    }
                                                    voice_floor::Take::HangUp => {
                                                        goodbye_pending = true;
                                                        end_reason = SessionEndReason::Goodbye;
                                                    }
                                                    _ => {}
                                                }
                                            }
                                            None => {}
                                        }
                                    }
                                    match if pickup_words { offer_hold::Heard::Nothing } else { offer_hold.their_words(s, offer_now, tokio::time::Instant::now()) } {
                                        offer_hold::Heard::Go => let_go.extend(offer_hold.release()),
                                        // A price in words that came after the reply to them had begun
                                        // to go out: what is queued of it is not played, the rest is
                                        // dropped, and the offer is asked for.
                                        offer_hold::Heard::Cut => {
                                            if play_head.ai_audible(Duration::ZERO) {
                                                note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                play_head.request_flush();
                                            }
                                            offer_first_due = true;
                                        }
                                        offer_hold::Heard::Nothing => {}
                                    }
                                    // The caller speaks a language the AI's own
                                    // speech-to-text has no hint for: its goodbye in
                                    // it would go unnoticed. Added at the next pause.
                                    if persona && !cb_once {
                                        if let Some(code) = other_script_lang(&in_tx_window).filter(|c| !ai_stt_codes.contains(c)) {
                                            ai_stt_codes.push(code);
                                            ai_stt_grown = true;
                                            if rotate_due.is_none() {
                                                rotate_due = Some(tokio::time::Instant::now() + AI_STT_ROTATE_FORCE);
                                            }
                                            info!(
                                                "Caller speaks {code} serial={serial} — the AI's speech-to-text gets it at the next pause (now {})",
                                                ai_stt_codes.join(",")
                                            );
                                        }
                                    }
                                    if let Some(ctl) = urgent_ctl.as_ref() {
                                        if ctl.hold_said_at().is_none()
                                            && is_urgent_whitelist_turn(&in_tx_window)
                                            && crate::urgent_call::is_hold_line(&turn_out_text)
                                        {
                                            info!("Whitelist urgent call: the AI said its hold-on line serial={serial}");
                                            ctl.note_hold_line_from(turn_base_bytes);
                                            if !urgent_transfer_fired {
                                                urgent_transfer_fired = true;
                                                if let Some(ut) = stall.as_ref().and_then(|c| c.urgent_transfer.as_ref()) {
                                                    (ut.0)(&in_tx_window);
                                                }
                                            }
                                        }
                                    }
                                    // An errand: a voice menu waits for a person (MENU_WAIT);
                                    // the carrier's recording before the AI said anything ends it.
                                    if let Some(e) = &errand {
                                        // Only the words since our last reply can signal a new
                                        // menu, and only new words of theirs a person after it.
                                        let quiet_before = errand_words_at.replace(tokio::time::Instant::now()).map(|t| t.elapsed());
                                        if errand_queue || errand_vm_at.is_some() || errand_voicemail {
                                            errand_rec.not_a_menu();
                                            if errand_vm_silent && quiet_before.is_some_and(|q| q >= recording::PICKED_UP_AFTER) {
                                                errand_vm_words = Some(String::new());
                                            }
                                            if let Some(words) = errand_vm_words.as_mut().filter(|_| errand_vm_silent) {
                                                words.push_str(s_raw);
                                                if recording::asks(words) && !crate::errands::voicemail_message(words) {
                                                    // Somebody asks who is there: the AI may talk after all.
                                                    in_tx_window = errand_vm_words.take().unwrap_or_default();
                                                    (errand_vm_silent, errand_vm_at) = (false, None);
                                                    if let Some(g) = &errand_gate {
                                                        errand_gate::with(g, |g| g.on_person_after_recording());
                                                    }
                                                    e.note_recording(false, false);
                                                    errand_person_due = true;
                                                    let now = tokio::time::Instant::now();
                                                    // That asks for the opening: no second cue.
                                                    errand_heard_at = None;
                                                    first_delivery_window_start = now;
                                                    first_delivery_deadline = now + FIRST_DELIVERY_TIMEOUT;
                                                    fd_grace = Duration::ZERO;
                                                    info!("Errand call: someone picked up after the voicemail greeting serial={serial} — the AI answers them");
                                                }
                                            }
                                        } else {
                                            if quiet_before.is_some_and(|q| q >= recording::GAP) {
                                                errand_rec.gap();
                                            }
                                            match errand_rec.words(s_raw, ai_turn_open && !activity_open) {
                                                recording::Heard::Nothing => {}
                                                recording::Heard::Recording => {
                                                    errand_menu_since.get_or_insert_with(tokio::time::Instant::now);
                                                    // Someone who has talked with the AI is no voicemail.
                                                    if errand_rec.is_menu() || !errand_rec.person_spoke() {
                                                        e.note_recording(true, errand_rec.is_menu());
                                                    }
                                                    info!(
                                                        "Errand call: voice menu or recording serial={serial} menu={} — the AI waits up to {}s for a person",
                                                        errand_rec.is_menu(),
                                                        crate::errands::MENU_WAIT.as_secs()
                                                    );
                                                }
                                                recording::Heard::MaybePerson => {
                                                    errand_menu_since = None;
                                                    // The result is read from what was said, not put down as voicemail.
                                                    e.note_recording(false, false);
                                                    errand_person_due = errand_rec.take_refused();
                                                    // They have only now picked up: the waits for
                                                    // the AI's first words start here.
                                                    let now = tokio::time::Instant::now();
                                                    errand_heard_at = errand_heard_at.map(|_| now);
                                                    first_delivery_window_start = now;
                                                    first_delivery_deadline = now + FIRST_DELIVERY_TIMEOUT;
                                                    fd_grace = Duration::ZERO;
                                                    info!("Errand call: new words after the recording serial={serial} — the AI answers them (asked={errand_person_due})");
                                                }
                                                recording::Heard::Person => {
                                                    if errand_menu_since.take().is_some() {
                                                        errand_person_due = errand_rec.take_refused();
                                                    }
                                                    e.note_recording(false, true);
                                                    info!("Errand call: a person came on after the recording serial={serial}");
                                                }
                                            }
                                        }
                                        // The AI's turn under way when a recording is heard is
                                        // not its answer to it: the recording's state waits past it.
                                        let ai_mid_turn = model_generating || ai_turn_open;
                                        // A recording that ends the call can still come after the
                                        // AI spoke first (the pickup cue went at once): heard until
                                        // a person has talked with the AI (errand_replies).
                                        let recording_may_end = errand_recording_may_end(errand_replies);
                                        if errand_carrier.is_none()
                                            && recording_may_end
                                            && crate::errands::carrier_message(&in_tx_window)
                                        {
                                            errand_carrier = Some(in_tx_window.clone());
                                        }
                                        // "Redial until answered": a busy line's recording, or
                                        // voicemail, ends the call too (it is dialed again).
                                        if errand_carrier.is_none() && !errand_voicemail && recording_may_end && e.redial() {
                                            if crate::errands::voicemail_message(&in_tx_window) {
                                                errand_voicemail = true;
                                                // Hung up and dialed again: nothing is said into it.
                                                if errand_gate.as_ref().is_some_and(|g| errand_gate::with(g, |g| g.on_voicemail_detected(false))) {
                                                    if play_head.ai_audible(Duration::ZERO) {
                                                        note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                        play_head.request_flush();
                                                    }
                                                    play_head.set_generating(false);
                                                }
                                            } else if crate::errands::busy_message(&in_tx_window) {
                                                errand_carrier = Some(in_tx_window.clone());
                                            }
                                        }
                                        // Voicemail the AI leaves a message on: closed once it has.
                                        if errand_vm_at.is_none()
                                            && !errand_voicemail
                                            && errand_carrier.is_none()
                                            && recording_may_end
                                            && crate::errands::voicemail_message(&in_tx_window)
                                        {
                                            // No message unless this errand allows one (plan §10.7 #3):
                                            // the gate keeps the AI silent from here, what is queued
                                            // is not played, and the recording's words stay in the
                                            // transcript for the result.
                                            let silent = errand_gate.as_ref().is_some_and(|g| {
                                                errand_gate::with(g, |g| {
                                                    let allow = g.allow_voicemail();
                                                    g.on_voicemail_detected(allow)
                                                })
                                            });
                                            if silent {
                                                errand_vm_silent = true;
                                                // The result says voicemail, with what the recording said.
                                                e.note_voicemail_silent();
                                                errand_vm_at = Some(audio_chunks_out);
                                                if play_head.ai_audible(Duration::ZERO) {
                                                    note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                                    play_head.request_flush();
                                                }
                                                play_head.set_generating(false);
                                                info!("Errand call: voicemail greeting serial={serial} — no message asked for: the AI says nothing, the line closes once it is quiet");
                                            } else {
                                                errand_vm_at = Some(if ai_mid_turn { AFTER_THIS_TURN } else { audio_chunks_out });
                                                info!("Errand call: voicemail greeting serial={serial} — the line closes once the AI's message is over");
                                            }
                                        }
                                        // …while a queue's recording keeps it on the line: its
                                        // place is lost on hanging up. The call may run that long.
                                        // With or without "Redial until answered", and after the
                                        // AI spoke too: a person may put the call through to a
                                        // queue. A person's "one moment" is no queue (queue_message).
                                        if !errand_queue
                                            && errand_carrier.is_none()
                                            && !errand_voicemail
                                            && crate::errands::queue_message(&caller_turn_text)
                                        {
                                            // Put through to it after the other side had talked
                                            // with the AI: the person who comes on hears the
                                            // matter again, not the opening.
                                            if errand_replies > 0 && !errand_restate_sent {
                                                errand_restate_owed = true;
                                            }
                                            errand_queue = true;
                                            errand_queue_wait = e.queue_wait();
                                            e.note_menu(false);
                                            errand_menu_since = Some(tokio::time::Instant::now());
                                            errand_menu_chunks = if ai_mid_turn { AFTER_THIS_TURN } else { audio_chunks_out };
                                            let wait = errand_queue_wait.as_secs();
                                            if let Some(extra) =
                                                errand_queue_time.start(session_start.elapsed().as_secs(), wait)
                                            {
                                                wrap_secs += extra;
                                                wrap_force_secs += extra;
                                                max_secs += extra;
                                            }
                                            info!("Errand call: a queue — the AI stays on the line up to {wait}s for a person serial={serial} cap_s={max_secs}");
                                        }
                                    }
                                    let hold = crate::locale::asks_to_hold(&caller_recent);
                                    if hold != caller_hold {
                                        caller_hold = hold;
                                        info!(
                                            "Persona caller {} serial={serial} text={s}",
                                            if hold { "asked us to hold on — longer quiet line allowed" } else { "is back" },
                                            s = Said(s)
                                        );
                                    }
                                    let hard_now = said_hard(&in_tx_window);
                                    caller_hard_heard |= hard_now;
                                    stall_review.asked_for_it |= hard_now;
                                    let soft_now = soft_asks(&in_tx_window) > 0;
                                    if hard_now || soft_now || crate::scam_db::has_hard_hit(&in_tx_window) {
                                        if own_matter {
                                            own_matter = false;
                                            stall_score += stall_score_add(&caller_text_all, &mut stall_hits);
                                            info!(
                                                "Persona caller hit scam-only keywords after own-matter phrasing — re-enabling stall check serial={serial} text={s}",
                                                s = Said(s)
                                            );
                                        }
                                    } else if !own_matter && looks_like_own_matter(&in_tx_window) {
                                        own_matter = true;
                                        info!(
                                            "Persona caller follows up on the owner's own matter — no 拖延 this call serial={serial} stall={stall_on} text={s}",
                                            s = Said(s)
                                        );
                                    }
                                    // A recorded voice menu ("查帳單請按1，轉接專人請按9"), or a recorded
                                    // message playing again word for word: nobody to stall; the AI
                                    // goes quiet and we hang up.
                                    if persona && stall_play && ivr_since.is_none() && ivr_enter.is_none() {
                                        if crate::stall_review::ivr_cue(&in_tx_window) {
                                            ivr_enter = Some("menu words");
                                        } else if crate::stall_review::recording_replay(shop_call, &in_tx_window, &caller_turn_text) {
                                            ivr_enter = Some("message played again");
                                        }
                                    }
                                    // Sales / scam keywords: once they cross the line the call gets
                                    // a second look (stall_review) while the AI talks on; its verdict
                                    // decides whether the AI starts stalling.
                                    if sales_look_open(stall.is_some(), stall_on, stall_detected, own_matter, ivr_since.is_some(), trusted_caller()) {
                                        stall_score += stall_score_add(&in_tx_window, &mut stall_hits);
                                        let hard = caller_hard_heard || stall_hits.iter().any(|h| hard_alone(h));
                                        // A polite ask, or a thing named again by a caller let go
                                        // after asking for one: needs a look of its own.
                                        caller_named |= soft_now || times_named(&in_tx_window) > 0;
                                        let asks = if caller_named { caller_asks(&transcript_out, &in_tx_window) } else { CallerAsks::default() };
                                        let (soft, named_again, _) = stall_review.standing_asks(asks);
                                        let asked = soft || named_again;
                                        let flagged = hard
                                            || asked
                                            || (stall_engages(stall_score, &stall_hits)
                                                && !only_own_code(&transcript_out, &in_tx_window, stall_score, &stall_hits).resend);
                                        let protected = review_ctx().protected();
                                        // An everyday call the keywords alone would stall (or that was
                                        // let be only for being one): is it still one? Only an everyday
                                        // word heard (the ATM, a code) never stalls one alone.
                                        let everyday = if flagged && !hard && !asked && (stall_review.keyword_rule || stall_review.everyday_normal) {
                                            !score_engages(stall_score, &stall_hits)
                                                || everyday_for_keywords(
                                                    scenario_router.known(),
                                                    &caller_side(&transcript_out),
                                                    &stall_hits,
                                                    false,
                                                    review_ctx().owner_flagged,
                                                )
                                                .is_some()
                                        } else {
                                            false
                                        };
                                        stall_review.reopen_unless_everyday(everyday);
                                        if stall_engage_now.is_none()
                                            && stall_review.engage_hard_at_once(flagged, hard, protected)
                                        {
                                            stall_engage_now = Some(judgement_of(
                                                &crate::stall_review::Review::of(crate::stall_review::Verdict::Unavailable),
                                                &stall_hits,
                                                EngageWhy::HardWords,
                                            ));
                                            info!(
                                                "Persona stall by scam-only keywords at once serial={serial} score={stall_score} hits={stall_hits:?}"
                                            );
                                        } else if flagged
                                            && stall_review.keyword_rule
                                            && stall_engage_now.is_none()
                                            && (hard || (!protected && !everyday))
                                        {
                                            // The look kept failing: the keywords decide alone, as
                                            // before it existed (a contact only on words only
                                            // scammers say). An everyday call is looked at instead
                                            // (below), unless the keywords point to a pitch.
                                            stall_engage_now = Some(judgement_of(
                                                &crate::stall_review::Review::of(crate::stall_review::Verdict::Unavailable),
                                                &stall_hits,
                                                EngageWhy::KeywordRule,
                                            ));
                                            info!(
                                                "Persona stall by keywords alone (the second look kept failing) serial={serial} score={stall_score} hits={stall_hits:?}"
                                            );
                                        } else if flagged && stall_review.keyword_rule && (protected || stall_engage_now.is_some()) {
                                            // A contact or a call already judged: the keywords add nothing.
                                        } else if stall_review.should_ask_for_ask(asks) || stall_review.should_ask(flagged, stall_score) {
                                            stall_review.seen(caller_said().1);
                                            stall_review.asks_read = asks;
                                            spawn_stall_review(
                                                &review_tx,
                                                keys.in_use_first(),
                                                &transcript_out,
                                                &stalled_for,
                                                &stall_hits,
                                                review_ctx(),
                                                stall_score,
                                                crate::stall_review::Purpose::Keywords,
                                            );
                                            info!(
                                                "Persona stall flagged serial={serial} score={stall_score} hits={stall_hits:?} talk_s={} — second look n={} (the AI talks on meanwhile)",
                                                session_start.elapsed().as_secs(),
                                                stall_review.asked
                                            );
                                        }
                                    }
                                    // Persona: only how the caller's latest words END counts
                                    // (bye / wrap-up); assistant (relay) mode keeps the old window match.
                                    let mut stall_retain_event = false;
                                    let mut said_farewell = false;
                                    if appt.is_some() && !appt_block_sent && errand.is_none() && crate::appointments::time_talk(s) {
                                        appt_block_due = true;
                                    }
                                    if let Some(a) = appt.as_ref().filter(|a| a.listens()) {
                                        let talk = talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language);
                                        let piece: &str = if first_words.is_empty() { s_raw } else { &first_words };
                                        a.book.heard(turn_words.add(piece, &talk), &talk);
                                    }
                                    let caller_closing = if persona {
                                        // With this piece at the end even when the window skipped it.
                                        // The closing state machine adds the other languages'
                                        // goodbyes and keeps opening greetings from closing.
                                        let heard = with_latest(&in_tx_window, s);
                                        let state_before = closing_sm.state();
                                        // Stalling was decided while the AI still gave its ordinary
                                        // reply: a caller who leaves now was never kept, and is
                                        // not held from here on.
                                        let never_kept = stall_on
                                            && !stall_played
                                            && errand.is_none()
                                            && !wrap_up_sent
                                            && stall.as_ref().is_some_and(|c| !c.force_start);
                                        // AI errands keep the old rule (only caller_wraps_up),
                                        // the opening guarded as the machine guards it.
                                        let step = errand
                                            .is_none()
                                            .then(|| {
                                                let old_rules = caller_wraps_up(&heard) || (never_kept && stall::says_bye_otherwise(&heard));
                                                closing_sm.on_caller(&heard, s, old_rules, stall_on && !never_kept)
                                            });
                                        let leaves = step.as_ref().is_some_and(|st| {
                                            matches!(
                                                st.event,
                                                crate::closing::ClosingEvent::CallerPreClosing
                                                    | crate::closing::ClosingEvent::CallerFarewell
                                                    | crate::closing::ClosingEvent::CallerThanksWrap
                                            )
                                        });
                                        if let Some(c) = stall.as_ref().filter(|_| never_kept && leaves) {
                                            stall_on = false;
                                            stall_engine = None;
                                            stall_keep_due = None;
                                            stall_keep_after_turn = false;
                                            c.engaged.store(false, Ordering::Relaxed);
                                            // Still judged: it starts if they go on talking.
                                            stall_engage_now = c.judgement.lock().ok().and_then(|j| j.clone());
                                            (wrap_secs, wrap_force_secs, max_secs) =
                                                released_talk_limits(persona, persona_max_secs, session_start.elapsed().as_secs());
                                            if live_is_stall {
                                                reply_redo.let_go(tokio::time::Instant::now());
                                            } else {
                                                // Still on the ordinary prompt, which says goodbye
                                                // by itself: the switch is called off.
                                                rotate_setup = None;
                                                rotate_due = None;
                                            }
                                            info!(
                                                "Persona stall not begun serial={serial} talk_s={} — the caller leaves before a line of it: let go",
                                                session_start.elapsed().as_secs()
                                            );
                                        }
                                        if crate::log_text::enabled() {
                                            info!(
                                                "closing_debug caller serial={serial} piece={:?} heard_tail={:?} state={}->{} model_generating={model_generating} step={:?}",
                                                Said(s),
                                                Said(&debug_tail(&heard, 80)),
                                                state_before.name(),
                                                closing_sm.state().name(),
                                                step
                                            );
                                        }
                                        caller_end_signal = match &step {
                                            Some(step) => step.ends_call,
                                            // Not on the shop's opening (「お忙しいところ失礼いたします」).
                                            None => {
                                                // "The invoice needs another name, bye" after our own
                                                // goodbye: whatever it is, the AI answers it first, and
                                                // once: after that a goodbye is one ([`errand_is_over`]).
                                                let after_ours = goodbye_pending && !bye_from_caller;
                                                let says_more = after_ours && errand_byes == 0 && crate::closing::has_more_before_goodbye(&caller_turn_text);
                                                let closes = closing_sm.errand_caller_closes(&heard, caller_wraps_up(&heard)) && !says_more;
                                                let answers = !closes && after_ours && crate::closing::answers_goodbye(&caller_turn_text);
                                                if answers {
                                                    errand_byes = errand_byes.max(1);
                                                }
                                                closes || answers
                                            }
                                        };
                                        said_farewell = step.as_ref().is_some_and(|st| st.event == crate::closing::ClosingEvent::CallerFarewell);
                                        // Stalling: their pre-closing or bye is the moment for the
                                        // last bait (stall_script's retain stage); nothing hangs up.
                                        let retain_event = step.as_ref().map(|st| st.event).filter(|ev| {
                                            matches!(
                                                ev,
                                                crate::closing::ClosingEvent::CallerPreClosing
                                                    | crate::closing::ClosingEvent::CallerFarewell
                                            )
                                        });
                                        if let Some(event) = retain_event.filter(|_| stall_on) {
                                            stall_retain_event = true;
                                            if let Some(e) = stall_engine.as_mut() {
                                                if e.on_caller_closing() {
                                                    info!(
                                                        "stall_stage stage=retain tactic=pending typology={} turn={} trigger={:?} serial={serial}",
                                                        e.typology(),
                                                        e.turns(),
                                                        event
                                                    );
                                                }
                                            }
                                        }
                                        caller_end_signal
                                    } else {
                                        looks_like_goodbye(s) || looks_like_goodbye(&in_tx_window)
                                    };
                                    // The caller's goodbye was the start of a sentence (「那就先這樣」
                                    // then 「嗎？」; "That's all" then "for today, right?"): taken back,
                                    // or the AI answers the question and hangs up.
                                    if persona
                                        && !caller_end_signal
                                        && bye_from_caller
                                        && goodbye_pending
                                        && !wrap_up_sent
                                        && caller_withdraws_bye(&in_tx_window, s)
                                    {
                                        goodbye_pending = false;
                                        bye_from_caller = false;
                                        output_goodbye_at = None;
                                        end_reason = SessionEndReason::WsClosed;
                                        info!(
                                            "Persona caller's goodbye taken back (more words followed) serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    }
                                    if (caller_closing || stall_retain_event) && persona && stall_on && !wrap_up_sent {
                                        // A sales / scam caller saying bye
                                        // is not let go — the AI keeps asking.
                                        if stall_keep_due.is_none() {
                                            info!(
                                                "Persona stall: caller wants to leave — not hanging up, keep them on the line serial={serial} text={s}",
                                                s = Said(s)
                                            );
                                            stall_keep_due =
                                                Some(tokio::time::Instant::now() + STALL_KEEP_WAIT);
                                            stall_keep_chunks = audio_chunks_out;
                                        }
                                    } else if caller_closing {
                                        // A question still waits for the owner: little time is
                                        // left for it. They are asked once to stay, and after
                                        // LEAVING_HOLD the AI gets its answer (absent) and says
                                        // goodbye too.
                                        if errand.as_ref().is_some_and(|e| e.question_open()) && ask_leaving_until.is_none() {
                                            ask_leaving_until = Some(tokio::time::Instant::now() + crate::errands::LEAVING_HOLD);
                                            ask_stay_due = ask_waiting.iter().any(|k| !ask_not_delivered.contains(k));
                                            info!(
                                                "Errand: the other side says goodbye while a question waits for the owner — kept {}s serial={serial}",
                                                crate::errands::LEAVING_HOLD.as_secs()
                                            );
                                        }
                                        if post_arm_talk {
                                            // Their words after our closing are a farewell,
                                            // not new content: hang up once they finish.
                                            post_arm_talk = false;
                                            post_arm_at = None;
                                            info!(
                                                "Persona caller answered the closing with a farewell — hang up serial={serial}"
                                            );
                                        } else if !goodbye_pending {
                                            // Model has not closed yet: wait for its answer.
                                            bye_from_caller = true;
                                        }
                                        bye_answers_reply = audio_chunks_out > chunks_at_last_caller_eou && (said_farewell || ai_had_their_words);
                                        goodbye_pending = true;
                                        info!(
                                            "Goodbye detected text={s} → hangup serial={serial} source=input (wait model turn / delay)",
                                            s = Said(s)
                                        );
                                    } else if errand.is_some()
                                        && goodbye_pending
                                        && !bye_from_caller
                                        && !wrap_up_sent
                                        && !post_arm_talk
                                        && crate::closing::says_more_than_greetings(&caller_turn_text)
                                        && !crate::closing::is_backchannel(&caller_turn_text)
                                    {
                                        post_arm_talk = true;
                                        post_arm_chunks = audio_chunks_out;
                                        post_arm_turn = if ai_turn_open { turns_done + 1 } else { turns_done };
                                        post_arm_at = Some(tokio::time::Instant::now());
                                        output_goodbye_at = None;
                                        caller_end_signal = false;
                                        info!(
                                            "Errand callee spoke after our closing (transcript) — farewell or new content? serial={serial} text={s}",
                                            s = Said(s)
                                        );
                                    }
                                }
                                // Track `finished` only for the current caller utterance:
                                // new text without `finished` clears any stale marker from an
                                // earlier utterance, and a bare `finished` before any text
                                // arrives for this turn is a late marker from the previous one.
                                let got_input_finished = input_transcription_finished(v_tx);
                                let has_turn_text = !caller_recent.is_empty()
                                    || opening_followup.as_ref().is_some_and(|f| !f.caller_text.is_empty());
                                if !in_tx.is_empty() {
                                    caller_tx_finished = got_input_finished && has_turn_text;
                                } else if got_input_finished && has_turn_text {
                                    caller_tx_finished = true;
                                }
                                if errand.is_some() && (!in_tx.is_empty() || got_input_finished) {
                                    if activity_open && !server_vad {
                                        // This turn's own words only: a late, empty `finished` of
                                        // the turn before does not end the one under way.
                                        errand_short_finished = caller_tx_finished
                                            && !caller_words_this_turn.trim().is_empty()
                                            && errand_short_reply(&caller_words_this_turn);
                                    } else if server_vad && !activity_open && !ai_turn_open && audio_chunks_out > 0
                                        && audio_chunks_out > chunks_at_last_caller_eou
                                    {
                                        errand_soft_question = (caller_tx_finished
                                            && crate::end_call::ends_on_question(&caller_turn_text)
                                            && callee_said_words(&caller_turn_text))
                                            .then(|| (tokio::time::Instant::now(), turns_done));
                                    }
                                }
                                if v.pointer("/serverContent/interrupted").and_then(|x| x.as_bool())
                                    == Some(true)
                                {
                                    info!(
                                        "Gemini Live interrupted serial={serial} server_vad={server_vad} activity_open={activity_open} muted={mute_model_audio}"
                                    );
                                    instead_told = instead_told.filter(|_| !(model_generating || ai_turn_open));
                                    if let Some(e) = &errand {
                                        e.turn_done();
                                        if model_generating || ai_turn_open {
                                            // First how much of it was heard, or half a line passes for whole.
                                            if barge_in.load(Ordering::Relaxed) && play_head.ai_audible(OVERLAP_AUDIBLE_TAIL) {
                                                note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                            }
                                            answer_out.cut(&turn_out_text, heard_turn.share(), e.own_number().as_ref());
                                        }
                                    }
                                    model_generating = false;
                                    ai_turn_open = false;
                                    // No turnComplete for the cut turn: the next one starts its own clock.
                                    turn_audio_from = None;
                                    turn_audio.turn_over();
                                    play_head.set_generating(false);
                                    mute_model_audio = false;
                                    repeat_guard.interrupted();
                                    // Nothing of the cut turn is kept to go out later.
                                    if errand_gate.as_ref().is_some_and(|g| errand_gate::with(g, |g| g.on_barge_in_or_reconnect()))
                                        && play_head.ai_audible(Duration::ZERO)
                                    {
                                        play_head.request_flush();
                                    }
                                    // The caller's next turn began over our reply: not a plain reply.
                                    reply_clock.cut_in();
                                    // A call-back reply held off the line answered something
                                    // earlier: dropped (the model answers what comes now).
                                    if cb_once && cb_floor.interrupted() {
                                        cb_drop_now = true;
                                    }
                                    // The caller is talking: the model answers them instead.
                                    stall_keep_after_turn = false;
                                    // Gemini heard the caller start over a reply we had not
                                    // yet held their audio for (echo-free line): stop the
                                    // queued rest now, not after our own VAD.
                                    if barge_in.load(Ordering::Relaxed)
                                        && barged_at_chunks.map_or(true, |c| audio_chunks_out > c)
                                        && play_head.ai_audible(OVERLAP_AUDIBLE_TAIL)
                                    {
                                        barged_at_chunks = Some(audio_chunks_out);
                                        barge_ins += 1;
                                        note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                        play_head.request_flush();
                                        crate::live_feed::ai_cut(serial);
                                        info!(
                                            "Gemini Live barge-in serial={serial} source=server n={barge_ins} — caller cut in, stop our playback"
                                        );
                                    }
                                }
                                let new_turn_audio = has_audio && !model_generating;
                                if has_audio {
                                    if !model_generating {
                                        // A new turn: words coming in now are its own.
                                        ask_cut_turn = false;
                                        closing_sm.ai_started();
                                        ai_spoke_since_caller = true;
                                        ai_had_their_words = !caller_words_this_turn.trim().is_empty();
                                        caller_turn_text.clear();
                                        errand_rec.model_turn();
                                        errand_soft_question = None;
                                        soft_gap_sent = false;
                                    }
                                    model_generating = true;
                                    ai_turn_open = true;
                                    play_head.set_generating(
                                        !mute_model_audio && !repeat_drop && !intl_hold && !intl_drop && !cb_hold && !gate_drop,
                                    );
                                }
                                // After a barge-in, the rest of the cut reply is not played.
                                let n = if (mute_model_audio || repeat_drop || intl_drop || gate_drop) && has_audio {
                                    intl_gated_turn |= intl_drop;
                                    0
                                } else if cb_hold && has_audio {
                                    // A call-back: kept until the callee has spoken (CallbackFloor).
                                    intl_gated_turn = true;
                                    let mut capture = |pcm: Vec<u8>| {
                                        let take = pcm.len().min(cb_hold_cap.saturating_sub(prebuf.len()));
                                        if take > 0 {
                                            prebuf.extend_from_slice(&pcm[..take]);
                                            prebuf_chunks = prebuf_chunks.saturating_add(1);
                                        }
                                    };
                                    let _ = handle_server_msg(&v, phone_sr, &mut capture);
                                    0
                                } else if intl_hold && has_audio {
                                    // Kept until the carrier's prompt has come or not (IntlGate).
                                    intl_gated_turn = true;
                                    let mut capture = |pcm: Vec<u8>| {
                                        let take = pcm.len().min(prebuf_cap.saturating_sub(prebuf.len()));
                                        if take > 0 {
                                            prebuf.extend_from_slice(&pcm[..take]);
                                            prebuf_chunks = prebuf_chunks.saturating_add(1);
                                        }
                                    };
                                    let _ = handle_server_msg(&v, phone_sr, &mut capture);
                                    0
                                } else {
                                    handle_server_msg(&v, phone_sr, &mut on_downlink)
                                };
                                // Reply latency: the first audio of the turn that is heard
                                // (gemini-4-live's first part of a turn is one empty sample).
                                let first_heard = turn_audio.first_heard(new_turn_audio, n);
                                if has_audio && (n > 0 || gate_drop) && errand_rec.model_audio(n > 0) {
                                    errand_menu_since = None;
                                    if let Some(e) = &errand {
                                        e.note_recording(false, false);
                                    }
                                    info!("Errand call: the AI answers a word after the recording serial={serial}");
                                }
                                if n > 0 {
                                    reply_redo.begun();
                                    if first_heard || answer_out.goes_on() {
                                        answer_out.begun();
                                    }
                                    // A reply is heard: the next farewell may be cut again.
                                    stall_turn_kept = false;
                                    // Reply latency (measurement only): the first audio of a model
                                    // turn that answers a caller turn. The caller stopped
                                    // `silence_ms` before the local VAD decided (local count of
                                    // quiet frames), so wait_ms is that silence and model_ms is what
                                    // follows the decision. If the local turn is still open, Gemini's
                                    // server VAD ended it first: pair the reply with the silence
                                    // actually seen, not the configured window. A barge-in does not
                                    // drop that pair.
                                    if first_heard {
                                        // No model audio before this one is the opening: never a reply.
                                        let measured = if first_downlink_at.is_none() {
                                            reply_clock.disarm();
                                            None
                                        } else if server_vad && activity_open {
                                            let now = tokio::time::Instant::now();
                                            let window_ms = if live_is_stall { STALL_SERVER_VAD_SILENCE_MS } else { vad_silence_ms };
                                            reply_clock.caller_turn_ended(now, silence_ms, silence_ms == 0);
                                            reply_clock.audio_after_server_end(silence_ms, window_ms)
                                        } else {
                                            reply_clock.audio_after_local_end(tokio::time::Instant::now())
                                        };
                                        if let Some(m) = measured {
                                            #[cfg(test)]
                                            replay_tests::note_measured(m.timing.reply_ms, m.end_by.as_str(), m.timing.wait_ms);
                                            info!(
                                                "Gemini reply latency serial={serial} turn={} reply_ms={} wait_ms={} model_ms={} end={}",
                                                m.turn,
                                                m.timing.reply_ms,
                                                m.timing.wait_ms,
                                                m.timing.model_ms,
                                                m.end_by.as_str()
                                            );
                                            reply_metrics.record_reply(m.timing.reply_ms, serial);
                                        } else {
                                            reply_clock.note_unmeasured();
                                        }
                                    }
                                    if server_vad && activity_open {
                                        // Gemini ended the caller's turn before the local VAD
                                        // did: it is the one deciding, close ours to match.
                                        local_eou_sent += 1;
                                        model_turn_pending = true;
                                        chunks_at_last_caller_eou = audio_chunks_out;
                                        bytes_at_last_caller_eou = downlink_pcm_bytes;
                                        last_caller_eou_at = Some(tokio::time::Instant::now());
                                        turns_at_last_caller_eou = turns_done;
                                        ai_reply_text.clear();
                                        info!(
                                            "Gemini Live caller turn ended by server VAD serial={serial} silence_ms={silence_ms} voiced_ms={voiced_ms} activity_ms={activity_ms} n={local_eou_sent}"
                                        );
                                        activity_open = false;
                                        activity_ms = 0;
                                        voiced_ms = 0;
                                        silence_ms = 0;
                                    }
                                    audio_chunks_out += 1;
                                    turn_audio_from.get_or_insert_with(tokio::time::Instant::now);
                                    downlink_pcm_bytes = downlink_pcm_bytes.saturating_add(n);
                                    last_activity_at = tokio::time::Instant::now();
                                    // New model audio after the caller finished: this is the recap
                                    // turn. Drop leftover greeting STT so fallback hangup can fire
                                    // even if recap STT is empty/mangled.
                                    if caller_had_voice
                                        && (audio_chunks_out == chunks_at_last_caller_eou + 1
                                            || (errand.is_some() && new_turn_audio && !caller_recent.trim().is_empty()))
                                    {
                                        out_tx_window.clear();
                                        out_tx_window.push_str(&out_tx_turn);
                                        stall_tx.clear();
                                        // The caller's next words start a new utterance.
                                        // Their finished words tell the call's language (lang_lock).
                                        let caller_turn = std::mem::take(&mut caller_recent);
                                        // Nothing but the carrier's recorded warning came in:
                                        // not the caller's turn (it must not lock the call's
                                        // language or start a look at the call). A turn with
                                        // no words and no warning still is the caller's.
                                        let carrier_only = carrier_filter.turn_is_carrier_only(persona && !callback, &caller_turn);
                                        // Stalling: they are also kept, so a pitch that comes
                                        // round again is noticed (stall_script).
                                        let new_detail = stall_engine.as_mut().filter(|_| !carrier_only)
                                            .is_some_and(|e| e.on_caller_turn(&caller_turn));
                                        // Nor does a turn whose voice all came within the warning's
                                        // span tell the call's language, whatever its words.
                                        // An errand's voice menu, queue or voicemail greeting is a
                                        // recording: its words do not move the call's language either.
                                        let tells_language =
                                            turn_tells_language(carrier_only, carrier_prompt_until, last_caller_voice_at)
                                                && !(errand.is_some() && (errand_menu_since.is_some() || errand_vm_at.is_some()));
                                        if !carrier_only && !tells_language {
                                            info!(
                                                "call_language kept serial={serial} — the caller's turn came within the carrier prompt"
                                            );
                                        }
                                        // Fallback settlement if a previous follow-up reached
                                        // a new caller EOU without going through local VAD open.
                                        // An interrupted or tool-only reply has not finished an
                                        // audible reply yet and keeps collecting the same turn.
                                        if let Some(previous) = opening_followup.take_if(|f| f.ready_to_settle()) {
                                            if lang_notes.settle_opening_followup(&mut call_language, previous, serial, false) {
                                                sync_closing_language(
                                                    &call_language,
                                                    &mut closing_sm,
                                                    closing_lang_opened,
                                                    persona,
                                                    errand.is_none(),
                                                    goodbye_hangup_delay_ms,
                                                    &mut hangup_delay_ms,
                                                    &mut hangup_timer,
                                                    serial,
                                                );
                                            }
                                        }
                                        let defer_opening_followup = tells_language
                                            && persona
                                            && errand.is_none()
                                            && (opening_followup.is_some() || call_language.expects_opening_followup());
                                        let was_in = call_language.spoken();
                                        if tells_language && !defer_opening_followup
                                            && lang_notes.record_caller_turn(&mut call_language, &caller_turn, serial)
                                        {
                                            // On an errand, whose replies are held and gated of
                                            // their own, only the opening, begun in the language
                                            // of its script; not at a goodbye on a call that has
                                            // changed its language before.
                                            let opening = errand.is_some() && !errand_ai_opened && !offer_hold.holding();
                                            if persona
                                                && ((errand.is_none() && !callback) || opening)
                                                && tool_open.is_empty()
                                                && !(lang_moved && closing_sm.caller_closing())
                                            {
                                                reply_redo.moved(was_in, call_language.spoken());
                                            }
                                            lang_moved = true;
                                            sync_closing_language(
                                                &call_language,
                                                &mut closing_sm,
                                                closing_lang_opened,
                                                persona,
                                                errand.is_none(),
                                                goodbye_hangup_delay_ms,
                                                &mut hangup_delay_ms,
                                                &mut hangup_timer,
                                                serial,
                                            );
                                        }
                                        if !defer_opening_followup {
                                            caller_tx_finished = false;
                                        }
                                        info!(
                                            "Gemini Live new model turn after caller serial={serial} (clear recap STT window)"
                                        );
                                        // The caller's turn is over. A look put off until now (they
                                        // had only said who they were, the answer was unsure or did
                                        // not come) goes again; a look still under way saw only
                                        // part of this turn: noted, so its "too early" is asked
                                        // again as soon as it comes back. With no keyword so far, a
                                        // caller who is not a contact is looked at once they have
                                        // said what they want. Stalling: the check whether to let
                                        // them go.
                                        // What their words say the call is about (a courier, a
                                        // card desk, a notice): its cue goes in the pause after
                                        // this reply, for every caller.
                                        // Stalling sends no cue: the whole call is not read
                                        // again at every turn of an hours-long stall.
                                        if !carrier_only && persona && errand.is_none() && !stall_on {
                                            let guess = crate::scenario::guess_for_call(shop_call, &caller_side(&transcript_out));
                                            let action = scenario_router.on_local(
                                                guess,
                                                stall_on || stall_detected || stall_engage_now.is_some(),
                                            );
                                            if action == crate::scenario::RouteAction::Queued {
                                                info!(
                                                    "scenario_route scenario={} source=local action={} serial={serial}",
                                                    guess.as_str(),
                                                    action.as_str()
                                                );
                                            }
                                        }
                                        if carrier_only {
                                            // Not a caller's turn: nothing to look at.
                                        } else if sales_look_open(stall.is_some(), stall_on, stall_detected, own_matter, ivr_since.is_some(), trusted_caller()) {
                                            stall_review.note_caller_turn_end();
                                            let own = only_own_code(&transcript_out, &in_tx_window, stall_score, &stall_hits);
                                            let resend_only = own.resend;
                                            if resend_only {
                                                stall_review.after_turn = None;
                                            }
                                            // The turn that said so was looked at: the next look
                                            // waits for one after it.
                                            let wait = own.missing && !std::mem::replace(&mut own_code_missing, own.missing);
                                            if !wait && stall_review.should_ask_after_turn() {
                                                stall_review.asks_read = caller_asks(&transcript_out, &in_tx_window);
                                                spawn_stall_review(
                                                    &review_tx,
                                                    keys.in_use_first(),
                                                    &transcript_out,
                                                    &stalled_for,
                                                    &stall_hits,
                                                    review_ctx(),
                                                    stall_score,
                                                    stall_review.purpose(),
                                                );
                                                info!(
                                                    "Persona stall second look after the caller's turn serial={serial} score={stall_score} hits={stall_hits:?} talk_s={} n={} purpose={:?}",
                                                    session_start.elapsed().as_secs(),
                                                    stall_review.asked,
                                                    stall_review.purpose()
                                                );
                                            } else if blind_looks {
                                                let (turns, units) = caller_said();
                                                let ctx = review_ctx();
                                                // Once they talk of more than that, it is looked at like any call.
                                                let enough = !resend_only || units >= 2 * BLIND_FIRST_UNITS;
                                                if enough && !trusted_caller() && stall_review.should_ask_blind(units, turns, ctx.flagged_before) {
                                                    stall_review.asks_read = caller_asks(&transcript_out, &in_tx_window);
                                                    spawn_stall_review(
                                                        &review_tx,
                                                        keys.in_use_first(),
                                                        &transcript_out,
                                                        &stalled_for,
                                                        &stall_hits,
                                                        ctx,
                                                        stall_score,
                                                        crate::stall_review::Purpose::Content,
                                                    );
                                                    info!(
                                                        "Persona call looked at without keywords serial={serial} turns={turns} units={units} score={stall_score} talk_s={} n={}",
                                                        session_start.elapsed().as_secs(),
                                                        stall_review.asked
                                                    );
                                                }
                                            }
                                        } else if stall_on && !own_matter && ivr_since.is_none() {
                                            stall_review.note_caller_turn_end();
                                            let regular = stall_review.should_ask_confirm(caller_said().1, new_detail);
                                            // Asked whether it is an AI: one more check, since
                                            // the stalling prompt does not say so (the owner's
                                            // stall list is never let go: no check for it).
                                            let identity = !regular
                                                && !stall.as_ref().is_some_and(|c| c.force_start)
                                                && stall_review
                                                    .should_ask_confirm_for_identity(crate::stall_script::asks_if_ai(&caller_turn));
                                            if regular || identity {
                                                spawn_stall_review(
                                                    &review_tx,
                                                    keys.in_use_first(),
                                                    &transcript_out,
                                                    &stalled_for,
                                                    &stall_hits,
                                                    review_ctx(),
                                                    stall_score,
                                                    crate::stall_review::Purpose::Confirm,
                                                );
                                                info!(
                                                    "Persona stall check (let the caller go?) serial={serial} talk_s={} identity_question={identity}",
                                                    session_start.elapsed().as_secs()
                                                );
                                            }
                                        } else if persona
                                            && errand.is_none()
                                            && stall.is_some()
                                            && !stall_on
                                            && !stall_detected
                                            && ivr_since.is_none()
                                            && (trusted_caller() || own_matter)
                                        {
                                            let (turns, units) = caller_said();
                                            if scenario_look_due(scenario_look_asked, scenario_router.named(), blind_looks, turns, units) {
                                                scenario_look_asked = true;
                                                spawn_stall_review(
                                                    &scenario_look_tx,
                                                    keys.in_use_first(),
                                                    &transcript_out,
                                                    &stalled_for,
                                                    &stall_hits,
                                                    review_ctx(),
                                                    stall_score,
                                                    crate::stall_review::Purpose::Scenario,
                                                );
                                                info!(
                                                    "Persona call looked at only for what it is about serial={serial} turns={turns} units={units} talk_s={}",
                                                    session_start.elapsed().as_secs()
                                                );
                                            }
                                        }
                                        if defer_opening_followup {
                                            let followup = opening_followup.get_or_insert_with(OpeningFollowup::default);
                                            push_tx_window(&mut followup.caller_text, &caller_turn, 400);
                                        }
                                    }
                                    if first_downlink_at.is_none() {
                                        first_downlink_at = Some(tokio::time::Instant::now());
                                        info!("Gemini Live first downlink audio serial={serial}");
                                    }
                                }
                                let turn_done = v
                                    .pointer("/serverContent/turnComplete")
                                    .and_then(|x| x.as_bool())
                                    == Some(true)
                                    || v
                                        .pointer("/serverContent/generationComplete")
                                        .and_then(|x| x.as_bool())
                                        == Some(true);
                                // The number they left, a digit or two off the one they call from
                                // (crate::said_number): heard so in their words this reply is to
                                // answer, it is stopped before it reads that out; read out so, it
                                // is put right at once. The pause after it is too late: they have
                                // answered by then, or hung up.
                                if model_generating
                                    && number_slips < NUMBER_SLIPS_MAX
                                    && (new_turn_audio || their_words || turn_done || !out_tx.is_empty())
                                    && persona
                                    && (outbound == Outbound::Incoming || errand.is_some())
                                    && caller_had_voice
                                    && !stall_on
                                    && !stall_detected
                                    && stall_engage_now.is_none()
                                    && !activity_open
                                    && !(repeat_drop || mute_model_audio || out_leak_turn)
                                    && tool_open.is_empty()
                                    && ivr_since.is_none()
                                {
                                    let sim = crate::call_sim_country(serial);
                                    // On an errand it is the AI that gives the number: what it reads
                                    // out, once it is out to its end and as long as the number is (a
                                    // number half read, or in words not read here, is no mistake), and
                                    // what they have it down as once it has answered that. It is put
                                    // right after what the AI is saying, which nothing cuts off.
                                    if let Some((e, own)) = errand.as_ref().filter(|_| turn_done).and_then(|e| Some((e, e.own_number()?))) {
                                        let aloud = own.said_wrong(&turn_out_text, true).filter(|s| !number_aloud && own.as_long_as(&s.said)).map(|s| (s, true, 0));
                                        let found = aloud.or_else(|| e.number_taken_wrong(&own).filter(|(_, at)| number_slip_at != Some(*at)).map(|(s, at)| (s, false, at)));
                                        if let Some((slip, aloud, at)) = found {
                                            number_slips += 1;
                                            if aloud {
                                                number_aloud = true;
                                            } else {
                                                number_slip_at = Some(at);
                                            }
                                            e.number_is_put_right();
                                            info!("Gemini Live errand: the number to call back {} wrong serial={serial} n={number_slips}", if aloud { "read out" } else { "taken down" });
                                            let number = e.number_to_give().unwrap_or_else(|| slip.digits.clone());
                                            answer_out.number_wrong(crate::errands::told_right::number_fix(&slip, aloud, &number));
                                        }
                                    }
                                    let incoming = errand.is_none();
                                    let own = number_own.get_or_insert_with(|| {
                                        let caller = incoming.then(&review_ctx).filter(|c| !c.number_withheld)?;
                                        crate::said_number::Own::of(&caller.number, sim.as_deref())
                                    });
                                    let written = || transcript_out.as_ref().and_then(|b| b.lock().ok().map(|g| who_said_what(&g))).unwrap_or_default();
                                    let lines = |talk: &[(bool, String)]| talk.iter().filter(|(caller, _)| *caller).count();
                                    let mut found = None;
                                    if let Some(own) = own.as_ref() {
                                        if new_turn_audio || their_words {
                                            let talk = written();
                                            if number_slip_at != Some(lines(&talk)) {
                                                found = crate::said_number::misheard(&talk, own).map(|s| (s, false, lines(&talk)));
                                            }
                                        }
                                        // The reply that puts it right may name the wrong one first.
                                        if found.is_none() && (turn_done || !number_reply) {
                                            found = own.said_wrong(&turn_out_text, turn_done).and_then(|s| {
                                                let talk = written();
                                                let told = number_slip_at == Some(lines(&talk));
                                                (!own.is_what_they_left(&s, &talk, told)).then(|| (s, true, lines(&talk)))
                                            });
                                        }
                                    }
                                    if let Some((slip, aloud, at)) = found {
                                        if let Some(note) = crate::contacts::number_slip_note(&slip, aloud, &review_ctx().number, sim.as_deref(), prompt_lang) {
                                            number_slips += 1;
                                            number_slip_at = Some(at);
                                            number_reply = true;
                                            info!("Gemini Live the caller's number {} wrong serial={serial} n={number_slips}", if aloud { "read out" } else { "heard" });
                                            numbers_told.push(slip.said);
                                            reply_redo.number(note);
                                        }
                                    }
                                }
                                // They said the day of a message back as another one: before the AI agrees.
                                if new_turn_audio && !activity_open && tool_open.is_empty() && !reply_redo.awaited() && errand_vm_at.is_none() {
                                    if let Some(note) = errand.as_ref().and_then(|e| e.their_day_wrong()) {
                                        info!("Gemini Live errand: they have the day wrong serial={serial}");
                                        reply_redo.number(note);
                                    }
                                }
                                // The reply's words so far: in the language the caller has
                                // just moved the call to?
                                if model_generating {
                                    reply_redo.reply_goes(&turn_out_text);
                                }
                                // An errand's call: a reply in a language nobody speaks on it.
                                if new_turn_audio {
                                    raw_out_text.clear();
                                }
                                let said_now = output_transcription_text(&v).filter(|_| !(out_leak_turn || repeat_drop || gate_drop));
                                if let Some(s) = said_now {
                                    push_tx_window(&mut raw_out_text, s, 400);
                                    errand_rec.ai_said(s);
                                }
                                if errand.is_some()
                                    && ai_in_call_lang
                                    && said_now.is_some()
                                    && !stray_told
                                    && tool_open.is_empty()
                                    && !reply_redo.awaited()
                                    && (model_generating || ai_turn_open)
                                    && reply_redo::strays(&raw_out_text, &call_language)
                                    && reply_redo.strayed()
                                {
                                    stray_told = true;
                                    warn!("Errand call: a reply in a language nobody speaks on this call serial={serial} — stopped");
                                }
                                // Another reply is asked for in place of this one: its end is no
                                // end of a turn, and that one is still to come.
                                let redo_awaited = reply_redo.awaited();
                                if turn_done && errand.is_some() {
                                    ai_in_call_lang |= !redo_awaited && reply_redo::in_call_language(&raw_out_text, &call_language);
                                    if !ai_turn_open {
                                        errand_rec.model_turn();
                                    }
                                    if errand_rec.knock() {
                                        errand_person_due = true;
                                        info!("Errand call: two replies kept off the line serial={serial} — the next one is let through, once");
                                    }
                                }
                                if turn_done {
                                    reply_redo.turn_over();
                                    stall_played |= stall_on
                                        && live_is_stall
                                        && audio_chunks_out > chunks_at_turn_start
                                        && turn_out_text.chars().any(char::is_alphabetic);
                                    offer_hold.turn_over(audio_chunks_out > chunks_at_turn_start, local_eou_sent);
                                    model_generating = false;
                                    turn_audio.turn_over();
                                    play_head.set_generating(false);
                                    mute_model_audio = false;
                                    if let Some(g) = &errand_gate {
                                        errand_gate::with(g, |g| g.on_turn_end());
                                    }
                                    if let Some(e) = &errand {
                                        e.turn_done();
                                    }
                                }
                                // Opening turn finished with an output transcript but zero
                                // audio. A re-kick on the same socket sometimes speaks
                                // and sometimes does not (「喂？你好。」 twice → 5 s
                                // silence → hangup). So re-kick right away, and if that turn is
                                // text-only too, fail → main opens a fresh Live session.
                                // turnComplete only (generationComplete of the same turn
                                // arrives ~50 ms earlier and must not count as a second turn).
                                let turn_complete = v
                                    .pointer("/serverContent/turnComplete")
                                    .and_then(|x| x.as_bool())
                                    == Some(true);
                                if turn_complete {
                                    ai_turn_open = false;
                                }
                                // A dropped repeat said nothing: no turn for the checks below.
                                // Nor did one whose drop the caller's words ended after its
                                // audio was over: its reply is asked for again.
                                let turn_had_audio = audio_chunks_out > chunks_at_turn_start;
                                let owed_unheard = turn_complete && repeat_guard.reply_owed() && !turn_had_audio;
                                let dropped_turn = repeat_guard.is_dropping() || owed_unheard;
                                // Nor one held back or dropped for the carrier's prompt.
                                let gated_turn = turn_complete && intl_gated_turn;
                                let tool_quiet = dropped_turn || gated_turn || tool_turn_quiet(
                                    tool_open.len(),
                                    tool_answer_at.map(|t| t.elapsed()),
                                    audio_chunks_out > tool_answer_chunks,
                                );
                                let turn_tx_mark = if turn_complete { ai_turn_tx_mark.take() } else { None };
                                let turn_began_at = if turn_complete { turn_audio_from.take() } else { None };
                                let mut skip_opening_drift = false;
                                let audible_reply_done = turn_complete && !tool_quiet && turn_began_at.is_some();
                                if let Some(followup) = opening_followup.as_mut() {
                                    followup.collect(&mut caller_recent);
                                    if turn_complete {
                                        // Any AI turn produced while this opening follow-up is
                                        // deferred shares the single judgement instead of running
                                        // a separate drift check in `on_turn_complete`.
                                        skip_opening_drift = true;
                                        if audible_reply_done {
                                            followup.record_reply(&turn_out_text, tokio::time::Instant::now());
                                        }
                                    }
                                }
                                let now_settle = tokio::time::Instant::now();
                                if !model_generating {
                                    if let Some(mut followup) = opening_followup.take_if(|f| {
                                        f.ready_to_settle()
                                            && (caller_tx_finished
                                                || f.settle_deadline.is_some_and(|due| now_settle >= due))
                                    }) {
                                        followup.collect(&mut caller_recent);
                                        caller_tx_finished = false;
                                        let pending_turn_bump = audible_reply_done && !turn_out_text.trim().is_empty();
                                        if lang_notes.settle_opening_followup(
                                            &mut call_language,
                                            followup,
                                            serial,
                                            pending_turn_bump,
                                        ) {
                                            sync_closing_language(
                                                &call_language,
                                                &mut closing_sm,
                                                closing_lang_opened,
                                                persona,
                                                errand.is_none(),
                                                goodbye_hangup_delay_ms,
                                                &mut hangup_delay_ms,
                                                &mut hangup_timer,
                                                serial,
                                            );
                                        }
                                    }
                                }
                                if !turn_complete {
                                    let can_tell_now = persona
                                        && !model_generating
                                        && !model_turn_pending
                                        && !activity_open
                                        && !goodbye_pending
                                        && ivr_since.is_none();
                                    lang_notes
                                        .flush(&mut sink, serial, switch_note_lang, cantonese, call_region, &mut call_language, can_tell_now)
                                        .await;
                                }
                                if turn_complete {
                                    // Its words, with no audio played and none held to play
                                    // later (a held or dropped turn is handled on its own).
                                    if let Some(mark) = turn_tx_mark {
                                        if !turn_had_audio && !tool_quiet && prebuf.is_empty() {
                                            let dropped = transcript_out
                                                .as_ref()
                                                .and_then(|b| b.lock().ok().map(|mut g| drop_ai_lines_after(&mut g, mark)))
                                                .unwrap_or_default();
                                            if !dropped.is_empty() {
                                                warn!(
                                                    "Gemini Live turn without audio serial={serial} out_stt={dropped:?} — left out of the transcript",
                                                    dropped = Said(&dropped)
                                                );
                                            }
                                        }
                                    }
                                    if redo_awaited && errand.is_some() {
                                        said_again.stopped();
                                    } else if !dropped_turn {
                                        said_again.turn_over();
                                    }
                                    // A cue and an autonomous answer can cross in flight.
                                    // Guard every turn until they answer. A new voice,
                                    // transcript, tool request or owner note releases it.
                                    // Whether that turn is heard, SaidAgain says.
                                    if unanswered && turn_had_audio && !redo_awaited
                                        && !tool_quiet && !activity_open && !errand_asking && !goodbye_pending
                                        && last_tool_turn.is_none()
                                    {
                                        repeat_guard.arm(
                                            CallTurn { turns_done, caller_eous: local_eou_sent },
                                            turns_done, false, tokio::time::Instant::now(),
                                        );
                                        said_again.opened = Some(turns_done + 1);
                                    }
                                    last_turn_complete_at = Some(tokio::time::Instant::now());
                                    if turn_had_audio {
                                        instead_told = None;
                                    }
                                    turns_done += 1;
                                    chunks_at_turn_start = audio_chunks_out;
                                    // While a question that reached the owner waits, every
                                    // turn of theirs gets the note with that question (a model
                                    // told once, turns ago, answered it itself), and so does
                                    // the turn in which the AI told them it is asking; a
                                    // dropped ask too. Not on a turn that was dropped, gated,
                                    // or otherwise quiet (tool_quiet already includes those).
                                    // Once per turn of the other side's. This note and the one
                                    // at cancellation share the count, and only a send that
                                    // lands uses one.
                                    if let Some(e) = errand.as_ref().filter(|_| turn_had_audio && !tool_quiet && !redo_awaited) {
                                        let own = e.own_number();
                                        match heard_turn.share() {
                                            Some(s) => answer_out.cut(&turn_out_text, Some(s), own.as_ref()),
                                            None => answer_out.over(&turn_out_text, own.as_ref()),
                                        }
                                        // The simple errand gives no number for what it does not take: told to give it
                                        // and told not to, the AI fell silent for twenty seconds.
                                        let may = !crate::errands::simple::on() || e.with_consent(|c| c.standing()) == crate::errands::consent::Standing::Free;
                                        answer_out.wants_number(may && own.as_ref().is_some_and(|own| e.number_wanted(own)));
                                        if let Some(fix) = e.to_put_right(errand_vm_at.is_some()) {
                                            info!("errand_said_wrong_note serial={serial} at_once={}", fix.at_once);
                                            answer_out.fix(fix);
                                        }
                                    }
                                    let delivered = ask_waiting.iter().filter(|key| !ask_not_delivered.contains(*key));
                                    let waiting_now = delivered.clone().next().is_some();
                                    let told_now = waiting_now && !ask_told && turn_had_audio && !tool_quiet;
                                    if told_now {
                                        ask_told = true;
                                    }
                                    if !waiting_now {
                                        ask_told = false;
                                        ask_note_owed = false;
                                    }
                                    let chased = waiting_now && crate::errands::store_chased(&store_turn_text);
                                    if errand.is_some() {
                                        // The AI's voice answered words of the other side's.
                                        if turn_had_audio && !store_turn_text.trim().is_empty() {
                                            errand_replies = errand_replies.saturating_add(1);
                                        }
                                        // A recording heard during this turn counts the AI's
                                        // audio from its end.
                                        if errand_menu_chunks == AFTER_THIS_TURN {
                                            errand_menu_chunks = audio_chunks_out;
                                        }
                                        if errand_vm_at == Some(AFTER_THIS_TURN) {
                                            errand_vm_at = Some(audio_chunks_out);
                                        }
                                        if waiting_now || answer_out.owes() {
                                            same_line.clear();
                                        } else if turn_had_audio && !tool_quiet {
                                            circling = same_line.turn(&turn_out_text, &store_turn_text);
                                        }
                                    }
                                    store_turn_text.clear();
                                    if crate::errands::still_asking_after_turn(
                                        crate::errands::owner_answer_owed(delivered, &ask_cancelled) || chased || waiting_now,
                                        local_eou_sent > still_asking_at_eou || (told_now && ask_note_owed),
                                        tool_quiet,
                                        still_asking_reminders,
                                    ) {
                                        let questions = delivered_questions(&ask_waiting, &ask_not_delivered, &ask_questions);
                                        let brief_now = errand.as_ref().and_then(|e| e.brief());
                                        match send_text_before_deadline(
                                            &mut sink,
                                            crate::errands::still_asking_context_for(errand_as_owner, errand_lang, &questions, brief_now.as_ref()),
                                            tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                            "gemini errand still-asking reminder send",
                                        )
                                        .await
                                        {
                                            Ok(()) => {
                                                still_asking_reminders += 1;
                                                still_asking_at_eou = local_eou_sent;
                                                ask_note_owed = false;
                                                info!(
                                                    "Gemini Live errand still-asking reminder serial={serial} n={still_asking_reminders} told={ask_told}"
                                                );
                                            }
                                            Err(e) => warn!(
                                                "Gemini Live errand still-asking reminder failed serial={serial}: {e:#}"
                                            ),
                                        }
                                    }
                                    let turn_ms = u64::from(pcm16_ms(downlink_pcm_bytes.saturating_sub(pcm_at_turn_start), phone_sr));
                                    pcm_at_turn_start = downlink_pcm_bytes;
                                    if cb_once {
                                        cb_floor.turn_over(tokio::time::Instant::now());
                                    }
                                    let stay_short_on = persona
                                        && !cb_once
                                        && errand.is_none()
                                        && !stall_on
                                        && !live_is_stall
                                        && turn_had_audio
                                        && !redo_awaited
                                        && !tool_quiet;
                                    if stay_short.turn_over(turn_ms, stay_short_on) {
                                        model_turn_pending = true;
                                        reply_clock.disarm();
                                        repeat_guard.clear();
                                        match send_text_before_deadline(
                                            &mut sink,
                                            in_spoken_language(persona_stay_short_in(kick_lang), Some(call_language.spoken())),
                                            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                            "gemini stay-short nudge send",
                                        )
                                        .await
                                        {
                                            Ok(()) => info!("Persona stay-short nudge serial={serial} turn_ms={turn_ms}"),
                                            Err(e) => warn!("Persona stay-short nudge failed serial={serial}: {e:#}"),
                                        }
                                    }
                                }
                                if turn_complete && !redo_awaited {
                                    number_reply = false;
                                }
                                if turn_complete && redo_awaited {
                                    crate::live_feed::turn_done(serial);
                                    repeat_guard.turn_complete();
                                    model_turn_pending = true;
                                    turn_out_text.clear();
                                    turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                                    out_leak_turn = false;
                                } else if turn_complete && dropped_turn {
                                    let owed = repeat_guard.reply_owed();
                                    repeat_guard.turn_complete();
                                    model_turn_pending = owed;
                                    turn_out_text.clear();
                                    turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                                    out_leak_turn = false;
                                    if owed {
                                        // The caller spoke during it: it may have been their
                                        // answer — ask for the reply again, as after a switch.
                                        match send_text_before_deadline(
                                            &mut sink,
                                            if errand.is_some() {
                                                crate::errands::resume_client_content()
                                            } else {
                                                in_spoken_language(persona_resume_in(kick_lang), Some(call_language.spoken()))
                                            },
                                            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                            "gemini dropped-turn reply kick send",
                                        )
                                        .await
                                        {
                                            Ok(()) => info!(
                                                "Gemini Live dropped turn may have answered the caller serial={serial} — reply asked for again"
                                            ),
                                            Err(e) => warn!(
                                                "Gemini Live dropped-turn reply kick failed serial={serial}: {e:#}"
                                            ),
                                        }
                                    } else {
                                        let (chars, alike) = said_again.dropped();
                                        info!(
                                            "Gemini Live dropped repeat turn complete serial={serial} chars={chars} similar_pct={alike} — turn checks skipped"
                                        );
                                        // Nobody has answered yet: the next one is looked at too.
                                        if unanswered && !activity_open {
                                            repeat_guard.arm(
                                                CallTurn { turns_done: turns_done.saturating_sub(1), caller_eous: local_eou_sent },
                                                turns_done,
                                                false,
                                                tokio::time::Instant::now(),
                                            );
                                            said_again.opened = Some(turns_done);
                                        }
                                        // Our closing still stands: a further turn of the model's own
                                        // is the goodbye again too.
                                        if closing_guard && (goodbye_pending || end_call_pending.is_some()) {
                                            repeat_guard.arm(
                                                CallTurn { turns_done: turns_done.saturating_sub(1), caller_eous: local_eou_sent },
                                                turns_done,
                                                false,
                                                tokio::time::Instant::now(),
                                            );
                                        }
                                    }
                                } else if gated_turn {
                                    intl_gated_turn = false;
                                    // Dropped, not held to play later: its words were never heard.
                                    if prebuf.is_empty() {
                                        if let Some(mark) = turn_tx_mark {
                                            if let Some(b) = transcript_out.as_ref() {
                                                if let Ok(mut g) = b.lock() {
                                                    let _ = drop_ai_lines_after(&mut g, mark);
                                                }
                                            }
                                        }
                                    }
                                    turn_out_text.clear();
                                    turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                                    out_leak_turn = false;
                                    info!(
                                        "Gemini Live turnComplete of a turn kept off the line serial={serial} gate={intl_gate:?} voice_menu={} — turn checks skipped",
                                        ivr_since.is_some()
                                    );
                                    // The answer to the carrier's prompt is over: the window asks for
                                    // the opening once it ends (prompt_reply_step), not here.
                                    if prompt_reply_until.is_none() {
                                        // The prompt ended meanwhile and nothing was heard: the opening is asked for now.
                                        let line_talking = activity_open
                                            || last_caller_voice_at.is_some_and(|t| t.elapsed() < carrier_timing.quiet);
                                        let kick = kick_after_carrier_prompt(
                                            false,
                                            intl_kick_owed,
                                            delivered_bytes.load(Ordering::Relaxed).max(downlink_pcm_bytes),
                                            prebuf.is_empty(),
                                            false,
                                            first_delivery_kick_retried,
                                            line_talking,
                                        );
                                        intl_kick_owed = false;
                                        if kick == PromptKick::Send {
                                            match send_text_before_deadline(
                                                &mut sink,
                                                greets_kick_text.clone(),
                                                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                                                "gemini carrier-prompt greets kick send",
                                            )
                                            .await
                                            {
                                                Ok(()) => {
                                                    first_delivery_kick_retried = true;
                                                    info!("Gemini Live intl caller serial={serial} — nothing heard after the carrier prompt: greets kick sent");
                                                }
                                                Err(e) => warn!("Gemini Live carrier-prompt greets kick failed serial={serial}: {e:#}"),
                                            }
                                        }
                                    }
                                } else if turn_complete && tool_quiet {
                                    info!(
                                        "Gemini Live turnComplete with a function call open serial={serial} open={} — reply still owed, turn checks skipped",
                                        tool_open.len()
                                    );
                                } else if turn_complete {
                                    let mut own_ask_args = None;
                                    on_turn_complete(TurnCompleteCtx {
                                        serial,
                                        sink: &mut sink,
                                        transcript_out: &transcript_out,
                                        delivered_bytes: delivered_bytes.as_ref(),
                                        persona,
                                        callback,
                                        errand: errand.as_ref(),
                                        appt: appt.as_ref(),
                                        urgent_ctl_active: urgent_ctl.is_some(),
                                        greets_kick_text: &greets_kick_text,
                                        call_dialect,
                                        note_lang,
                                        cantonese,
                                        call_region,
                                        prompt_lang,
                                        kick_lang,
                                        errand_lang,
                                        activity_open,
                                        audio_chunks_out,
                                        chunks_at_last_caller_eou,
                                        turns_done,
                                        turn_tx_mark,
                                        turn_began_at,
                                        carrier_prompt_active: carrier_prompt_until.is_some(),
                                        ivr_active: ivr_since.is_some(),
                                        wrap_up_sent,
                                        stall_on,
                                        stall_detected,
                                        stall_engage_now_some: stall_engage_now.is_some(),
                                        caller_recent: &caller_recent,
                                        skip_opening_drift,
                                        tool_open_empty: tool_open.is_empty(),
                                        ask_waiting_nonempty: !ask_waiting.is_empty(),
                                        ask_answer_in,
                                        last_tool_turn,
                                        model_turn_pending: &mut model_turn_pending,
                                        repeat_guard: &mut repeat_guard,
                                        turn_out_text: &mut turn_out_text,
                                        ai_said_words: &mut ai_said_words,
                                        intl_kick_owed: &mut intl_kick_owed,
                                        out_tx_window: &mut out_tx_window,
                                        in_tx_window: &mut in_tx_window,
                                        carrier_silence_rekicked: &mut carrier_silence_rekicked,
                                        first_delivery_kick_retried: &mut first_delivery_kick_retried,
                                        post_rotate_chunks: &mut post_rotate_chunks,
                                        post_rotate_rekicked: &mut post_rotate_rekicked,
                                        reply_clock: &mut reply_clock,
                                        post_arm_talk: &mut post_arm_talk,
                                        errand_byes: &mut errand_byes,
                                        post_arm_chunks,
                                        post_arm_turn,
                                        post_arm_at: &mut post_arm_at,
                                        goodbye_pending: &mut goodbye_pending,
                                        bye_from_caller: &mut bye_from_caller,
                                        caller_end_signal: &mut caller_end_signal,
                                        bye_answers_reply,
                                        output_goodbye_at: &mut output_goodbye_at,
                                        end_reason: &mut end_reason,
                                        closing_sm: &mut closing_sm,
                                        stall_keep_after_turn: &mut stall_keep_after_turn,
                                        stall_turn_kept: &mut stall_turn_kept,
                                        stall_keeps: &mut stall_keeps,
                                        stall_keep_due: &mut stall_keep_due,
                                        stall_tx: &mut stall_tx,
                                        stall_engine: &mut stall_engine,
                                        scenario_router: &mut scenario_router,
                                        shop_call,
                                        shop_told: &mut shop_told,
                                        appt_block_due: &mut appt_block_due,
                                        appt_block_sent: &mut appt_block_sent,
                                        call_language: &mut call_language,
                                        lang_notes: &mut lang_notes,
                                        calendar: appt.as_ref().is_some_and(|a| a.looks_at_calendar()),
                                        wait_notes: &mut wait_notes,
                                        ask_not_sent_notes: &mut ask_not_sent_notes,
                                        offer_hold: &mut offer_hold,
                                        number_wrong: answer_out.number_is_wrong(),
                                        told_with_answers: &mut told_with_answers,
                                        closing_put_off: &mut closing_put_off,
                                        errand_as_owner,
                                        local_eou_sent,
                                        errand_ai_opened: &mut errand_ai_opened,
                                        turn_base_bytes: &mut turn_base_bytes,
                                        out_leak_turn: &mut out_leak_turn,
                                        own_ask: &mut own_ask_args,
                                    })
                                    .await;
                                    if let Some(q) = own_ask_args {
                                        own_ask = Some((q, None));
                                    }
                                }
                                if is_transcript_only_turn(
                                    turn_complete && !tool_quiet,
                                    audio_chunks_out,
                                    delivered_bytes.load(Ordering::Relaxed),
                                    &out_tx_window,
                                ) {
                                    let stt_preview: String =
                                        out_tx_window.chars().take(80).collect();
                                    if first_delivery_kick_retried {
                                        bail!(
                                            "gemini transcript-only turn (0 audio) after re-kick serial={serial} out_stt={stt_preview}",
                                            stt_preview = Said(&stt_preview)
                                        );
                                    }
                                    out_tx_window.clear();
                                    send_kick(
                                        &mut sink,
                                        greets_kick_text.clone(),
                                        first_delivery_deadline,
                                        "gemini transcript-only re-kick send",
                                    )
                                    .await?;
                                    first_delivery_kick_retried = true;
                                    warn!(
                                        "Gemini Live opening turn text-only (0 audio) serial={serial} out_stt={stt_preview} -- re-kick now (fresh session if it repeats)",
                                        stt_preview = Said(&stt_preview)
                                    );
                                }
                                if turn_done && !tool_quiet && !redo_awaited {
                                    on_turn_done(TurnDoneCtx {
                                        serial,
                                        sink: &mut sink,
                                        delivered_bytes: delivered_bytes.as_ref(),
                                        first_delivery_deadline,
                                        phone_sr,
                                        owner_status: &owner_status,
                                        out_tx_window: &out_tx_window,
                                        downlink_pcm_bytes,
                                        bytes_at_last_caller_eou,
                                        caller_had_voice,
                                        audio_chunks_out,
                                        chunks_at_last_caller_eou,
                                        activity_open,
                                        turn_complete,
                                        turn_had_audio,
                                        saw_relay_ack,
                                        persona,
                                        has_errand: errand.is_some(),
                                        stall_active: stall_on || live_is_stall,
                                        end_call_pending: end_call_pending.is_some(),
                                        hangup_delay_ms,
                                        turns_done,
                                        local_eou_sent,
                                        opening_turn_complete: &mut opening_turn_complete,
                                        status_opening_retried: &mut status_opening_retried,
                                        last_activity_at: &mut last_activity_at,
                                        goodbye_pending: &mut goodbye_pending,
                                        end_reason: &mut end_reason,
                                        asked_clarify: &mut asked_clarify,
                                        repeat_guard: &mut repeat_guard,
                                        closing_guard: &mut closing_guard,
                                    })
                                    .await;
                                }
                            }
                        }
                    }
                    ws_end @ (Some(Err(_)) | None) => {
                        if let Some(Err(e)) = ws_end {
                            #[cfg(test)]
                            replay_tests::note_ws_end("error");
                            warn!("Gemini Live ws error serial={serial} err={e}");
                        } else {
                            // Unreachable on tokio-tungstenite 0.26 client sockets
                            // (a Close frame or read error always breaks or rotates
                            // before the stream is polled again); folded here for
                            // exhaustive matching on Option.
                            #[cfg(test)]
                            replay_tests::note_ws_end("eof");
                            info!("Gemini Live ws stream end serial={serial}");
                        }
                        if persona && !goodbye_pending && may_rotate(rotations, session_start.elapsed()) {
                            ws_dead = true;
                            continue;
                        }
                        let (reason, force_hangup) = if goodbye_pending {
                            (SessionEndReason::Goodbye, true)
                        } else {
                            (end_reason, false)
                        };
                        break SessionExit {
                            reason,
                            force_hangup,
                            wait_playout: None,
                        };
                    }
                }
            }
            event = tool_rx.recv() => {
                let mut done = match event {
                    Some(ToolEvent::Done(done)) => done,
                    Some(ToolEvent::NotSet(note)) => {
                        appt_late.push_back(note);
                        continue;
                    }
                    Some(ToolEvent::AskDelivered { gen, key, id }) => {
                        ask_not_delivered.remove(&key);
                        if let Some(e) = errand.as_ref().filter(|_| voice_floor.is_some()) {
                            let shows = ask_shows.get(&key).cloned().unwrap_or_else(|| ask_questions.get(&key).map(|q| crate::errands::universal::numbers_in(q)).unwrap_or_default());
                            e.with_consent(|c| c.delivered(shows, theirs_cards.contains(&key)));
                        }
                        // With the owner now: a turn that starts from here may say so.
                        if let Some(g) = &errand_gate {
                            errand_gate::with(g, |g| g.on_ask_owner_result(&key, true));
                        }
                        if gen != live_gen || !ask_waiting.contains(&key) {
                            continue;
                        }
                        ask_told = false;
                        ask_note_owed = true;
                        let own_note = own_ask_notes.remove(&key);
                        if own_note == Some(None) {
                            instead_due = Some((key, tokio::time::Instant::now()));
                        } else if ask_cancelled.contains(&key) {
                            if let Some(said) = own_note.flatten() {
                                send_errand_note(&mut sink, serial, crate::errands::unagreed::put_right_context(errand_as_owner, &said, true), "gemini errand put-right send").await;
                            }
                            let questions = delivered_questions(&ask_waiting, &ask_not_delivered, &ask_questions);
                            let brief_now = errand.as_ref().and_then(|e| e.brief());
                            if send_still_asking_note(&mut sink, errand_as_owner, errand_lang, &questions, brief_now.as_ref(), &mut still_asking_reminders).await {
                                still_asking_at_eou = local_eou_sent;
                            }
                        } else if tool_open.contains(&key) {
                            // An offer's question is answered as check_proposal, with what to tell them.
                            let unheard = unheard_calls.remove(&key);
                            let leaving = ask_leaving_until.is_some();
                            let first = errand.as_ref().and_then(|e| told_first(&answer_out, e, ask_questions.get(&key).filter(|_| !ask_offers.contains_key(&key))));
                            let told = |r: Value| crate::errands::told_right::with_first(crate::errands::with_goodbye(crate::errands::with_unheard(r, unheard), leaving), first);
                            let msg = if ask_offers.contains_key(&key) {
                                crate::errands::check_proposal_answer(&id, told(crate::errands::own_voice(errand_as_owner, crate::errands::universal::with_owner_live_json())))
                            } else {
                                crate::errands::ask_response(&id, told(crate::errands::ask_sent_response()), true)
                            };
                            match send_text_before_deadline(
                                &mut sink,
                                msg.to_string(),
                                tokio::time::Instant::now() + API_SEND_TIMEOUT,
                                "gemini toolResponse send",
                            ).await {
                                Ok(()) => {
                                    tool_open.remove(&key);
                                    still_asking_at_eou = local_eou_sent;
                                    info!(id = key.as_str(), "Gemini Live accepted errand notification status");
                                    // It began to answer them, was not heard, and now says nothing: told
                                    // once more to speak rather than left silent until the owner answers.
                                    if unheard && !leaving {
                                        instead_from = audio_chunks_out;
                                        instead_due = Some((key.clone(), tokio::time::Instant::now() + UNHEARD_SPEAKS_WITHIN));
                                    }
                                }
                                // The final answer still owes this tool a response.
                                Err(_) => warn!(id = key.as_str(), "Gemini Live errand notification status send failed"),
                            }
                        }
                        continue;
                    }
                    None => continue,
                };
                // The AI is telling them the owner's last answer or that they are being asked, or
                // reading the number out: a note now would cut that off. It goes in once they
                // have heard it.
                if errand.is_some()
                    && (still_telling || instead_told.is_some())
                    && !goodbye_pending
                    && ask_waiting.contains(&done.key)
                    && (done.gen != live_gen || !tool_open.contains(&done.key))
                    && done.response.get("superseded").is_none()
                    && answers_held_since.is_none_or(|t| t.elapsed() < answer_out::HELD_MAX)
                    && (instead_told.is_some() || answer_out.is_telling() || errand.as_ref().and_then(|e| e.own_number()).is_some_and(|own| own.broken_off(&turn_out_text)))
                {
                    answers_held_since.get_or_insert_with(tokio::time::Instant::now);
                    info!("Gemini Live errand answer waits for the end of the AI's turn serial={serial} id={}", done.key);
                    answers_held.push(done);
                    continue;
                }
                tool_dropped.remove(&done.key);
                // A question that never reached the owner is settled now (its answer
                // tells the model what to do instead). One that did is not in the gate.
                // An offer's question is the owner's question too (check_proposal).
                let owner_ask = done.name == crate::errands::ASK_OWNER || done.name == crate::errands::CHECK_PROPOSAL;
                // A question that gave way to a newer one has no answer and ends no waiting.
                let gave_way = done.response.get("superseded").and_then(Value::as_bool) == Some(true);
                // Something of theirs waited for the owner when this answer came: an offer's
                // card, their own words, or a question the answer settles.
                let waited_for = done.name == crate::errands::CHECK_PROPOSAL || errand.as_ref().filter(|_| voice_floor.is_some()).is_some_and(|e| e.with_consent(|c| c.standing() != crate::errands::consent::Standing::Free));
                if let Some(e) = errand.as_ref().filter(|_| voice_floor.is_some() && done.name == crate::errands::ASK_OWNER && !gave_way) {
                    let theirs = theirs_cards.remove(&done.key);
                    // A question about something else is over. What the owner answered is theirs:
                    // an amount they say yes to by name is agreed, the rest is no yes to an offer.
                    match done.response["answer"].as_str().map(str::to_string) {
                        // The other side's own words, put to them by the program: the yes or
                        // the no they pressed is one to just those words.
                        Some(words) if theirs => {
                            let pressed = crate::errands::universal::card_choice(&words, crate::locale::notify_lang());
                            e.with_consent(|c| c.theirs_answered(pressed, &words));
                            if let Some(yes) = pressed {
                                let told = if yes { THEIRS_YES } else { THEIRS_NO };
                                done.response["instruction"] = json!(if errand_as_owner { crate::errands::universal::in_own_voice(told) } else { told.to_string() });
                            }
                        }
                        Some(words) => e.with_consent(|c| c.owner_answered(None, None, &words)),
                        None => e.with_consent(|c| c.answer(None, crate::errands::consent::Reply::Expired)),
                    }
                    // Their answer says nothing of the amount the question showed them ("fish
                    // instead is fine"): it has no yes, and nobody would ask about it again.
                    // The program does, once, with their words; the answer itself goes to
                    // the model as it is.
                    let left = voice_floor.as_mut().filter(|_| done.response["answer"].is_string()).and_then(|floor| e.with_consent(|c| floor.owner_answered(c)));
                    if let Some(theirs) = left.filter(|_| own_ask.is_none() && !goodbye_pending) {
                        own_ask = e.their_words_card(&theirs).map(|q| (q, None));
                        theirs_card_next = own_ask.is_some();
                        info!("Gemini Live errand serial={serial} — the owner's answer left what they named with no yes: the program asks once more asked={}", own_ask.is_some());
                    }
                }
                // The yes is there: what they asked for while it waited goes out with it, and
                // before any goodbye.
                if let (Some(floor), Some(e)) = (voice_floor.as_ref(), errand.as_ref().filter(|_| !gave_way && (done.name == crate::errands::ASK_OWNER || done.name == crate::errands::CHECK_PROPOSAL))) {
                    let answered = done.response["answer"].is_string() || done.response["decision"] == "owner_approved";
                    let free = e.with_consent(|c| c.standing() == crate::errands::consent::Standing::Free);
                    if let Some(waited) = floor.waited().filter(|_| answered && free && waited_for) {
                        let told = WAITED_FOR.replace("{theirs}", &waited.replace(['«', '»', '"'], "'"));
                        let told = if errand_as_owner { crate::errands::universal::in_own_voice(&told) } else { told };
                        let before = done.response["instruction"].as_str().unwrap_or_default().to_string();
                        done.response["instruction"] = json!(format!("{before} {told}").trim());
                    }
                }
                if owner_ask {
                    if let Some(g) = &errand_gate {
                        errand_gate::with(g, |g| {
                            g.on_ask_owner_result(&done.key, false);
                            // The program has the owner's decision on the offer (or their
                            // silence): the turn made for it plays, nothing from before it.
                            if done.name == crate::errands::CHECK_PROPOSAL {
                                g.release_for_new_turn();
                            }
                        });
                    }
                }
                let open = if done.blocking {
                    tool_open.remove(&done.key)
                } else {
                    tool_bg.remove(&done.key)
                };
                let asked = owner_ask && ask_waiting.remove(&done.key);
                if asked {
                    ask_cancelled.remove(&done.key);
                    ask_not_delivered.remove(&done.key);
                    // It never reached the owner.
                    if let Some(said) = own_ask_notes.remove(&done.key).flatten() {
                        send_errand_note(&mut sink, serial, crate::errands::unagreed::put_right_context(errand_as_owner, &said, false), "gemini errand put-right send").await;
                    }
                }
                let card = ask_cards.remove(&done.key);
                let offer = ask_offers.remove(&done.key);
                match (done.response["decision"].as_str(), offer.as_ref()) {
                    // What they said to an earlier card is over: the choice they picked stands.
                    (Some("owner_approved"), _) => offer_answered = None,
                    (Some("owner_declined"), Some(p)) => offer_answered = Some((p.clone(), done.response.clone(), None)),
                    _ => {}
                }
                if let Some(p) = offer.filter(|_| done.response["decision"] == "owner_replied" && done.response["answer"].is_string()) {
                    // Their words were no answer to the offer: the same card once more.
                    if let Some(q) = card.filter(|q| !offers_again.iter().any(|o| o.same_offer(&p)) && crate::errands::universal::ask_offer_again(&done.response, q, &p)) {
                        offers_again.push(p.clone());
                        own_ask = Some((crate::errands::universal::asked_again(&q, crate::locale::notify_lang()), Some((q, p.clone()))));
                    }
                    let p = errand.as_ref().map_or_else(|| p.clone(), |e| e.offer_agreed_to(&p));
                    let until = (done.response["put_to_them"] == true).then_some(local_eou_sent);
                    offer_answered = Some((p, done.response.clone(), until));
                }
                let asked_question = ask_questions.remove(&done.key).unwrap_or_default();
                let superseded = done.response.get("superseded").and_then(Value::as_bool) == Some(true);
                if let Some(answer) = done.response["answer"].as_str().filter(|_| asked && !superseded) {
                    answer_out.given(answer);
                    offer_hold.prices_agreed(&crate::errands::unagreed::prices_agreed(answer));
                }
                if asked && done.response.get("answer").is_some_and(Value::is_string) {
                    owner_answered = Some((done.response.clone(), local_eou_sent, asked_question));
                }
                // They were asked to stay for this: with an answer the call goes on until
                // it is said and taken; without one the AI's last words are waited for.
                if asked && !superseded && goodbye_pending && bye_from_caller {
                    if done.response.get("answer").is_some_and(Value::is_string) || matches!(done.response["decision"].as_str(), Some("owner_approved" | "owner_declined" | "owner_replied")) {
                        goodbye_pending = false;
                        bye_from_caller = false;
                        caller_end_signal = false;
                        output_goodbye_at = None;
                        end_reason = SessionEndReason::WsClosed;
                        in_tx_window.clear();
                        info!("Errand: the owner answered while the other side was leaving — the call goes on serial={serial}");
                    } else {
                        ask_reply_due = Some((tokio::time::Instant::now() + ASK_REPLY_WAIT, audio_chunks_out));
                    }
                }
                if asked && (done.gen != live_gen || !open) {
                    // The older question ending must not clear the newer one's hold.
                    if superseded {
                        info!(
                            "Gemini Live errand question asked again serial={serial} id={} — no note for the older one",
                            done.key
                        );
                        continue;
                    }
                    // The owner's decision (or their silence) is what the AI says next:
                    // a reply asked for again and not yet answered is asked for no longer.
                    offer_hold.owner_decided();
                    // The model dropped the call (the other side spoke over the
                    // wait) or the socket changed: the owner's answer still
                    // reaches the AI, as a note.
                    let now = tokio::time::Instant::now();
                    model_turn_pending = true;
                    reply_clock.disarm();
                    last_activity_at = now;
                    match send_text_before_deadline(
                        &mut sink,
                        crate::errands::late_answer_client_content(&done.response),
                        now + API_SEND_TIMEOUT,
                        "gemini errand late answer send",
                    )
                    .await
                    {
                        Ok(()) => {
                            ask_answer_in = Some(tokio::time::Instant::now());
                            info!(
                                "Gemini Live errand answer sent as a note serial={serial} id={} response={}",
                                done.key,
                                Said(&done.response.to_string())
                            )
                        }
                        Err(e) => warn!("Gemini Live errand late answer send failed serial={serial}: {e:#}"),
                    }
                    continue;
                }
                if asked && !superseded {
                    // The owner's decision (or their silence) is what the AI says next:
                    // a reply asked for again and not yet answered is asked for no longer.
                    // A superseded older question does not clear the newer one's hold.
                    offer_hold.owner_decided();
                }
                if done.gen != live_gen || !open {
                    info!(
                        "Gemini Live function answer dropped serial={serial} name={} id={} (cancelled or older session)",
                        done.name, done.key
                    );
                    appt_late.extend(appt.as_ref().and_then(|a| a.late_answer(&done.response)));
                    continue;
                }
                let now = tokio::time::Instant::now();
                // propose_appointment: silent only when the model spoke before calling it.
                let spoke_first = done.after_speech.is_some();
                let scheduling = if done.calendar {
                    crate::appointments::calendar_answer_scheduling(&done.name, &done.response)
                } else {
                    crate::appointments::answer_scheduling(&done.name, &done.response, done.blocking, spoke_first)
                };
                let silent = !owner_ask && scheduling == Some("SILENT");
                let msg = if done.name == crate::errands::ASK_OWNER {
                    crate::errands::ask_response(&done.id, done.response.clone(), done.blocking)
                } else if done.name == crate::errands::CHECK_PROPOSAL {
                    crate::errands::check_proposal_answer(&done.id, done.response.clone())
                } else {
                    tools::function_response(&done.id, &done.name, done.response.clone(), scheduling)
                };
                match send_text_before_deadline(
                    &mut sink,
                    msg.to_string(),
                    now + API_SEND_TIMEOUT,
                    "gemini toolResponse send",
                )
                .await
                {
                    Ok(()) => {
                        if asked {
                            ask_answer_in = Some(tokio::time::Instant::now());
                        }
                        // Only booking or changing a time may replace or clear what the
                        // caller is still to be asked. A lookup of another slot, or any
                        // other tool, must not let the AI hang up before that question.
                        if errand.is_none()
                            && matches!(done.name.as_str(), crate::appointments::PROPOSE | crate::appointments::MANAGE)
                        {
                            ask_owed = crate::appointments::to_ask_caller(&done.response)
                                .map(|ask| crate::end_call::Owed { ask, ai: audio_chunks_out, said: String::new() });
                            if ask_owed.is_some() && end_call_pending.is_some() && !closing_sm.caller_done() {
                                end_call_pending = None;
                                info!("end_call withdrawn serial={serial} — the caller is to be asked first");
                            }
                        }
                        if let Some(start) = crate::appointments::booked_start(&done.response).filter(|_| done.calendar) {
                            appt_told.push((start, delivered_bytes.load(Ordering::Relaxed) + play_head.queued()));
                        }
                        info!(
                            "Gemini Live toolResponse serial={serial} name={} id={} blocking={} response={}",
                            done.name,
                            done.key,
                            done.blocking,
                            Said(&done.response.to_string())
                        )
                    }
                    Err(e) => warn!("Gemini Live toolResponse send failed serial={serial}: {e:#}"),
                }
                last_activity_at = now;
                // Said before the call and answered silently: a turn of its own
                // right after would be the same line again. Not once the call is
                // judged sales / scam: the stalling kicks own every turn then.
                if let Some(call) = done.after_speech.filter(|_| !stall_on && silent) {
                    repeat_guard.arm(call, turns_done, audio_chunks_out > chunks_at_turn_start, now);
                    info!(
                        "Gemini Live repeat guard armed serial={serial} id={} turns_done={turns_done}",
                        done.key
                    );
                }
                if tool_answer_owes_reply(done.blocking, silent) {
                    // The model speaks after a blocking answer (not after a silent one).
                    model_turn_pending = true;
                    reply_clock.disarm();
                    tool_answer_at = Some(now);
                    tool_answer_chunks = audio_chunks_out;
                }
                if (done.name == crate::appointments::PROPOSE || done.calendar) && !appt_block_sent {
                    if let Some(a) = appt.as_ref() {
                        appt_block_sent = true;
                        let note = a.prompt_note(a.now());
                        let payload = in_spoken_language(
                            crate::stall_script::client_note(&note),
                            Some(call_language.spoken()),
                        );
                        if let Err(e) = send_text_before_deadline(
                            &mut sink,
                            payload,
                            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                            "gemini propose_appointment fallback note send",
                        )
                        .await
                        {
                            warn!("Persona propose_appointment fallback note failed serial={serial}: {e:#}");
                        }
                    }
                }
            }
            // An errand: what the owner typed on the web console during the call.
            said = async {
                match errand_says.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending::<Option<String>>().await,
                }
            } => {
                // Passed on in the first pause (the loop's owner_note check).
                match said {
                    Some(text) => {
                        errand_says_waiting.push_back(text);
                        info!("Errand call: the owner's words wait for a pause serial={serial} waiting={}", errand_says_waiting.len());
                    }
                    None => errand_says = None,
                }
            }
            // An errand: what the owner told the AI from the phone waits in
            // live_feed; this only wakes the loop, whose pause check sends it.
            woke = async {
                match owner_wake.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending::<Option<()>>().await,
                }
            } => {
                if woke.is_none() {
                    owner_wake = None;
                }
            }
            looked = scenario_look_rx.recv() => {
                // A look only for what the call is about: never a sales / scam verdict.
                let Some((_, review)) = looked else { continue };
                if persona && errand.is_none() {
                    let action = scenario_router.on_scenario(
                        review.scenario,
                        review.confidence,
                        stall_on || stall_detected || stall_engage_now.is_some(),
                    );
                    info!(
                        "scenario_route scenario={} confidence={} ms={} source=scenario_look action={} serial={serial}",
                        review.scenario.as_str(),
                        review.confidence.as_str(),
                        review.ms,
                        action.as_str()
                    );
                    crate::live_feed::scenario(serial, review.scenario, review.confidence);
                }
            }
            verdict = review_rx.recv() => {
                let Some((score, review)) = verdict else { continue };
                if persona && errand.is_none() {
                    let action = scenario_router.on_review(
                        review.scenario,
                        review.verdict,
                        review.confidence,
                        stall_on || stall_detected || stall_engage_now.is_some(),
                    );
                    info!(
                        "scenario_route scenario={} confidence={} ms={} verdict={:?} action={} serial={serial}",
                        // A sales / scam verdict reads as its own scenario in the log.
                        if review.verdict == crate::stall_review::Verdict::ScamOrSales {
                            "scam"
                        } else {
                            review.scenario.as_str()
                        },
                        review.confidence.as_str(),
                        review.ms,
                        review.verdict,
                        action.as_str()
                    );
                    if review.verdict != crate::stall_review::Verdict::ScamOrSales {
                        crate::live_feed::scenario(serial, review.scenario, review.confidence);
                    }
                }
                if (stall_on || stall_detected) && stall_review.origin != LookOrigin::Confirm {
                    stall_review.pending = false;
                    stall_review.turn_ended = false;
                    if review.verdict == crate::stall_review::Verdict::IvrRecording && stall_play {
                        ivr_enter.get_or_insert("review");
                    }
                    continue;
                }
                let ctx = review_ctx();
                // Every verdict reads the whole call: words only scammers say
                // while stalling (not scored then) are not in the hits.
                let hard_hit = hard_words_since(&stall_hits, caller_hard_heard, &transcript_out, stall_review.released_at);
                let asks = caller_asks(&transcript_out, &in_tx_window);
                let (soft_ask, named_again, ask_unseen) = stall_review.standing_asks(asks);
                let asked = soft_ask || named_again;
                let own = if hard_hit || asked { OwnCode::default() } else { only_own_code(&transcript_out, &in_tx_window, stall_score, &stall_hits) };
                let crossed = asked || stall_engages(stall_score, &stall_hits);
                let flagged = crossed && !own.missing;
                let facts = StallFacts {
                    flagged,
                    hard_hit,
                    soft_ask,
                    named_again,
                    ask_unseen,
                    everyday_only: crossed && !hard_hit && !asked && !score_engages(stall_score, &stall_hits),
                    resend_only: own.resend,
                    protected: ctx.protected(),
                    owner_flagged: ctx.owner_flagged,
                    ordinary: ordinary_call(scenario_router.known(), &caller_side(&transcript_out), hard_hit, ctx.owner_flagged),
                    sales_hits: hits_point_to_sales(&stall_hits),
                };
                let step = stall_review.decide(&review, score, stall_score, facts);
                info!(
                    "Persona stall review serial={serial} verdict={:?} typology={:?} confidence={} score_asked={score} score_now={stall_score} reviews={} facts={facts:?} → {step:?}",
                    review.verdict,
                    review.typology,
                    review.confidence.as_str(),
                    stall_review.asked
                );
                match step {
                    StallVerdictStep::Engage => {
                        if let Some(a) = &appt {
                            a.book.set_reviewed_normal(false);
                        }
                        scenario_router.drop_pending();
                        stall_engage_now = Some(judgement_of(&review, &stall_hits, stall_review.why));
                        crate::live_feed::judged(serial, stall_engage_now.as_ref());
                    }
                    StallVerdictStep::Release => stall_release_now = true,
                    StallVerdictStep::KeepForHardWords => {
                        // It stays a stall; the record says why.
                        if let Some(c) = stall.as_ref() {
                            if let Ok(mut j) = c.judgement.lock() {
                                if let Some(j) = j.as_mut() {
                                    j.source = EngageWhy::HardWords.as_str().to_string();
                                }
                            }
                        }
                        info!(
                            "Persona stall kept serial={serial} talk_s={} — the check found an ordinary call, but the caller said words only scammers say: one more check has to agree",
                            session_start.elapsed().as_secs()
                        );
                    }
                    StallVerdictStep::Ivr if stall_play => {
                        ivr_enter.get_or_insert("review");
                    }
                    StallVerdictStep::Ivr => {}
                    // The caller finished that turn (or said more) meanwhile: what the
                    // look saw was only its start. Look again now, at all of it.
                    StallVerdictStep::AskAgain if sales_look_open(stall.is_some(), stall_on, stall_detected, own_matter, ivr_since.is_some(), trusted_caller()) => {
                        stall_review.asks_read = asks;
                        spawn_stall_review(
                            &review_tx,
                            keys.in_use_first(),
                            &transcript_out,
                            &stalled_for,
                            &stall_hits,
                            ctx,
                            stall_score,
                            stall_review.purpose(),
                        );
                        info!(
                            "Persona stall second look again at once (the caller's turn ended or more keywords came meanwhile) serial={serial} score={stall_score} hits={stall_hits:?} talk_s={} n={}",
                            session_start.elapsed().as_secs(),
                            stall_review.asked
                        );
                    }
                    // Stalling started, the caller's own matter or a voice menu: nothing to look at.
                    StallVerdictStep::AskAgain => stall_review.pending = false,
                    StallVerdictStep::Carry => {
                        if let Some(a) = &appt {
                            a.book.set_reviewed_normal(true);
                        }
                    }
                    StallVerdictStep::AfterTurn => {}
                }
            }
            up = uplink_rx.recv() => {
                if cancel.load(Ordering::Relaxed) {
                    let reason = resolve_cancel(goodbye_pending);
                    if !goodbye_pending {
                        info!(
                            "Gemini Live cancel mid-uplink serial={serial} — closing WS now (stop API tokens)"
                        );
                    }
                    break SessionExit {
                        reason,
                        force_hangup: goodbye_pending,
                        wait_playout: None,
                    };
                }
                match up {
                    Some(_) if urgent_ctl.as_ref().is_some_and(|c| c.ai_quiet()) => {
                        // Whitelist urgent call: the phone is dialing the owner (or the
                        // owner is on): what the line carries is not for the model.
                    }
                    Some(_) if !opening_turn_complete => {
                        // Drop caller barge-in until the desk-status opening has been spoken.
                    }
                    Some(pcm) if !pcm.is_empty() => {
                        let pcm16 = if phone_sr == 16_000 {
                            pcm
                        } else {
                            resample_s16le_mono_pub(&pcm, phone_sr, 16_000)
                        };
                        let frame_ms = ((pcm16.len() / 2) as u32 * 1000 / 16_000).max(1);
                        // Raw level before AGC: VAD compares it with the line-noise floor.
                        let raw_rms = pcm_rms_s16le(&pcm16);
                        // main.rs swaps our own echo for digital zeros.
                        let gated = raw_rms < 1.0;
                        uplink_frames += 1;
                        if gated {
                            gated_frames += 1;
                        }
                        // Min-statistics floor: speech always has near-floor gaps within
                        // the window, so it keeps tracking during a turn too — a turn
                        // opened by line noise at call start must still be able to end.
                        if !gated {
                            noise_floor.push(raw_rms, frame_ms);
                        }
                        let raw_thr = noise_floor.voice_threshold();
                        // AGC before VAD + send: the phone earpiece is pinned to min (no
                        // local audio), so the far end arrives at ≈ −40 dBFS. Only lift
                        // speech-like frames — boosting line noise between words 16× made
                        // Gemini hear hiss.
                        let pcm16 = if raw_rms >= raw_thr {
                            agc_uplink_frame(&pcm16)
                        } else {
                            pcm16
                        };
                        let rms = pcm_rms_s16le(&pcm16);
                        // Greeting sidetone is not the caller. Hold VAD while downlink is
                        // playing plus a short echo tail (echo armed a fake turn).
                        let downlink_echo = !play_head.drained_for(
                            Duration::from_millis(DOWNLINK_ECHO_HOLD_MS),
                            PLAYER_DRAIN_SLACK_BYTES,
                        );
                        // Echo-free line (barge-in on): the caller is heard over our audio.
                        let overlap = barge_in.load(Ordering::Relaxed);
                        let frame_voice = rms >= LOCAL_VAD_RMS && raw_rms >= raw_thr;
                        // …but while our reply is in their ear, what they say stays here
                        // (Gemini gets silence) until it is clearly more than an "mm":
                        // people do not stop mid-word for a backchannel.
                        let ai_audible = overlap && play_head.ai_audible(OVERLAP_AUDIBLE_TAIL);
                        let mut hold_frame = false;
                        let mut frame_in_hold = false;
                        if server_vad && overlap {
                            let now = tokio::time::Instant::now();
                            if ai_audible && !activity_open && !overlap_floor {
                                hold_frame = true;
                                frame_in_hold = true;
                                if frame_voice {
                                    last_caller_voice_at = Some(now);
                                    last_activity_at = now;
                                    // Held words count too: they reach Gemini once the hold ends.
                                    if let Some(t) = &words_tail {
                                        t.voice();
                                    }
                                }
                                if let Some((held, run_ms)) =
                                    overlap_hold.push(&pcm16, frame_voice, frame_ms, now)
                                {
                                    // They mean it: Gemini hears them from their first
                                    // syllable, and we stop like a person who gets cut off.
                                    hold_frame = false;
                                    overlap_floor = true;
                                    uplink_buf.extend_from_slice(&held);
                                    voiced_ms = run_ms.saturating_sub(frame_ms);
                                    silence_ms = 0;
                                    if persona && goodbye_pending {
                                        voice_since_arm_ms =
                                            voice_since_arm_ms.saturating_add(voiced_ms);
                                    }
                                    let left = play_head.speech_left(phone_sr);
                                    if barged_at_chunks.map_or(true, |c| audio_chunks_out > c) {
                                        barged_at_chunks = Some(audio_chunks_out);
                                        reply_clock.cut_in();
                                        if model_generating
                                            || left > Duration::from_millis(BARGE_IN_FINISH_MS)
                                        {
                                            barge_ins += 1;
                                            note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                                            play_head.request_flush();
                                            play_head.set_generating(false);
                                            mute_model_audio = model_generating;
                                            crate::live_feed::ai_cut(serial);
                                            info!(
                                                "Gemini Live barge-in serial={serial} voiced_ms={run_ms} raw_rms={raw_rms:.0} generating={model_generating} left_ms={} n={barge_ins} — caller cut in, stop our playback",
                                                left.as_millis()
                                            );
                                        } else {
                                            info!(
                                                "Gemini Live caller cut in serial={serial} voiced_ms={run_ms} left_ms={} — let it finish",
                                                left.as_millis()
                                            );
                                        }
                                    }
                                }
                            } else {
                                if !overlap_hold.is_idle() {
                                    // Our audio is over. A word that landed on its end is
                                    // the caller's answer; an earlier "mm" was not for us.
                                    match overlap_hold.end(now) {
                                        OverlapEnd::Answer { held, voiced_ms: said_ms, open } => {
                                            uplink_buf.extend_from_slice(&held);
                                            caller_had_voice = true;
                                            if let Some(t) = &words_tail {
                                                t.voice();
                                            }
                                            if persona && goodbye_pending {
                                                voice_since_arm_ms =
                                                    voice_since_arm_ms.saturating_add(said_ms);
                                            }
                                            if let Some((run_ms, quiet_ms)) = open {
                                                // Still talking: the local turn opens with it.
                                                voiced_ms = run_ms;
                                                silence_ms = quiet_ms;
                                            } else {
                                                local_eou_sent += 1;
                                                model_turn_pending = true;
                                                reply_clock.disarm();
                                                chunks_at_last_caller_eou = audio_chunks_out;
                                                bytes_at_last_caller_eou = downlink_pcm_bytes;
                                                turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                                                if !model_generating {
                                                    out_tx_turn.clear();
                                                }
                                                last_caller_eou_at = Some(now);
                                                turns_at_last_caller_eou = turns_done;
                                                ai_reply_text.clear();
                                            }
                                            info!(
                                                "Gemini Live caller spoke over the end of our reply serial={serial} voiced_ms={said_ms} held_ms={} — passed on",
                                                pcm16_ms(held.len() as u64, 16_000)
                                            );
                                        }
                                        OverlapEnd::Backchannel { voiced_ms: said_ms } => {
                                            backchannels += 1;
                                            info!(
                                                "Gemini Live backchannel over our reply serial={serial} voiced_ms={said_ms} n={backchannels} — not an interruption"
                                            );
                                        }
                                        OverlapEnd::Nothing => {}
                                    }
                                }
                                if !ai_audible {
                                    overlap_floor = false;
                                }
                            }
                        }
                        let is_voice = frame_voice
                            && !hold_frame
                            && (!downlink_echo || activity_open || overlap);

                        if hold_frame || (downlink_echo && !activity_open && !overlap) {
                            voiced_ms = 0;
                            silence_ms = 0;
                        }

                        tick_local_vad(
                            is_voice,
                            activity_open,
                            frame_ms,
                            &mut voiced_ms,
                            &mut silence_ms,
                        );
                        if cb_once {
                            let cb_voiced = is_voice
                                || (!cb_floor.picked
                                    && frame_voice
                                    && delivered_bytes.load(Ordering::Relaxed) == 0);
                            cb_floor.line_frame(&pcm16, cb_voiced, frame_ms);
                        } else if errand.is_some() && callback_waiting {
                            let voiced = (is_voice || frame_voice) && !ringback_like(&pcm16);
                            errand_callee.frame(voiced, frame_ms);
                        }
                        // Caller already talking when our reply started (or local VAD
                        // mode): stop our playback like a person who gets interrupted
                        // (once per AI turn; a short "mm" does not).
                        if overlap
                            && is_voice
                            && voiced_ms >= BARGE_IN_VOICE_MS
                            && barged_at_chunks.map_or(true, |c| audio_chunks_out > c)
                            && ai_audible
                        {
                            barged_at_chunks = Some(audio_chunks_out);
                            barge_ins += 1;
                            reply_clock.cut_in();
                            note_reply_cut(&mut heard_turn, &play_head, phone_sr, false);
                            play_head.request_flush();
                            play_head.set_generating(false);
                            mute_model_audio = model_generating;
                            crate::live_feed::ai_cut(serial);
                            info!(
                                "Gemini Live barge-in serial={serial} voiced_ms={voiced_ms} raw_rms={raw_rms:.0} generating={model_generating} n={barge_ins} — caller cut in, stop our playback"
                            );
                        }
                        if is_voice {
                            errand_short_finished = false;
                            last_caller_voice_at = Some(tokio::time::Instant::now());
                            if let Some(t) = &words_tail {
                                t.voice();
                            }
                            last_activity_at = tokio::time::Instant::now();
                            idle_nudges = 0;
                            stall_nudge_chunks = None;
                            if persona && goodbye_pending {
                                voice_since_arm_ms = voice_since_arm_ms.saturating_add(frame_ms);
                            }
                            // The caller speaks after the carrier's prompt: the model answers
                            // them, so nothing is dropped and no opening is added.
                            if prompt_reply_until.is_some() && prompt_tail_since.is_none() {
                                prompt_reply_voice_ms = prompt_reply_voice_ms.saturating_add(frame_ms);
                            }
                            if caller_spoke_in_reply_window(prompt_reply_until.is_some(), prompt_tail_since.is_some(), prompt_reply_voice_ms) {
                                prompt_reply_until = None;
                                prompt_reply_voice_ms = 0;
                                intl_kick_owed = false;
                                info!("Gemini Live intl caller serial={serial} — the caller spoke after the carrier prompt: the model's answer plays");
                            }
                            // An appointment's call-back not picked up yet: a ringing tone is nobody.
                            if voiced_ms >= LOCAL_MIN_VOICE_MS && (!cb_once || cb_floor.turn_may_open()) {
                                caller_had_voice = true;
                                // Persona: a short 「掰掰」 back must not cancel the hangup, but
                                // real new content after the closing ("oh, by the way…") keeps talking.
                                // After the safety-cap wrap-up the call ends regardless.
                                if persona {
                                    // A long reply after the closing is a polite farewell
                                    // (thanks, good wishes, 拜拜) or something new —
                                    // decided by their words or the model's next turn.
                                    if goodbye_pending
                                        && !wrap_up_sent
                                        && !post_arm_talk
                                        && voice_since_arm_ms >= PERSONA_POST_ARM_VOICE_MS
                                    {
                                        post_arm_talk = true;
                                        post_arm_chunks = audio_chunks_out;
                                        post_arm_turn = if ai_turn_open { turns_done + 1 } else { turns_done };
                                        post_arm_at = None;
                                        in_tx_window.clear();
                                        caller_end_signal = false;
                                        info!(
                                            "Persona caller kept talking {voice_since_arm_ms}ms after the closing — farewell or new content? serial={serial}"
                                        );
                                    }
                                } else if goodbye_pending && !saw_relay_ack {
                                    goodbye_pending = false;
                                    bye_from_caller = false;
                                    output_goodbye_at = None;
                                    info!(
                                        "Goodbye disarmed (caller speaking, no complete recap) serial={serial}"
                                    );
                                }
                            }
                            // Before a call-back's callee has picked up no turn opens
                            // (no activityStart either): Gemini hears silence.
                            if !activity_open
                                && voiced_ms >= LOCAL_MIN_VOICE_MS
                                && (!cb_once || cb_floor.turn_may_open())
                            {
                                // A new caller utterance settles any completed opening follow-up
                                // before `activityStart` goes out, so a genuine drift reminder
                                // lands in the quiet boundary rather than getting dropped.
                                if let Some(mut followup) = opening_followup.take_if(|f| f.ready_to_settle()) {
                                    followup.collect(&mut caller_recent);
                                    caller_tx_finished = false;
                                    if lang_notes.settle_opening_followup(&mut call_language, followup, serial, false) {
                                        sync_closing_language(
                                            &call_language,
                                            &mut closing_sm,
                                            closing_lang_opened,
                                            persona,
                                            errand.is_none(),
                                            goodbye_hangup_delay_ms,
                                            &mut hangup_delay_ms,
                                            &mut hangup_timer,
                                            serial,
                                        );
                                    }
                                    let can_tell_now = persona
                                        && !model_generating
                                        && !model_turn_pending
                                        && !goodbye_pending
                                        && ivr_since.is_none();
                                    lang_notes
                                        .flush(&mut sink, serial, switch_note_lang, cantonese, call_region, &mut call_language, can_tell_now)
                                        .await;
                                }
                                // Server VAD: the local turn is bookkeeping only (bye /
                                // idle / rotation logic) — Gemini already hears the line.
                                let opened = server_vad || {
                                    let start = json!({ "realtimeInput": { "activityStart": {} } });
                                    send_text_before_deadline(
                                        &mut sink,
                                        start.to_string(),
                                        api_send_deadline(
                                            delivered_bytes.as_ref(),
                                            first_delivery_deadline,
                                        ),
                                        "gemini activityStart send",
                                    )
                                    .await
                                    .is_ok()
                                };
                                if opened {
                                    activity_open = true;
                                    errand_soft_question = None;
                                    caller_tx_finished = false;
                                    caller_words_this_turn.clear();
                                    activity_ms = 0;
                                    turn_raw_max = 0.0;
                                    // Where the caller's words start in the recording.
                                    crate::said_at::caller_voice(serial, &transcript_out, u64::from(voiced_ms));
                                    // A new caller turn after the AI spoke: their words start apart.
                                    if std::mem::take(&mut ai_spoke_since_caller) {
                                        caller_turn_break = true;
                                    }
                                    // The caller talks: whatever the model says next is for them,
                                    // never a repeat to drop.
                                    let was_dropping = repeat_guard.is_dropping();
                                    repeat_guard.caller_started();
                                    if was_dropping && !repeat_guard.is_dropping() {
                                        info!("Gemini Live caller started talking serial={serial} — repeat drop ended");
                                    }
                                    // The syllables VAD needed to confirm voice go first.
                                    let pre = std::mem::take(&mut preroll);
                                    let preroll_ms = pcm16_ms(pre.len() as u64, 16_000);
                                    uplink_buf.extend_from_slice(&pre);
                                    info!(
                                        "Gemini Live {} serial={serial} voiced_ms={voiced_ms} rms={rms:.0} raw_rms={raw_rms:.0} floor={:.0} thr={raw_thr:.0} preroll_ms={preroll_ms}",
                                        if server_vad { "caller voice (server VAD)" } else { "activityStart" },
                                        noise_floor.floor()
                                    );
                                }
                            }
                        }

                        // If goodbye already heard and caller is silent, still allow a short drain.
                        if goodbye_pending
                            && !activity_open
                            && last_caller_voice_at
                                .map(|t| t.elapsed() >= Duration::from_millis(900))
                                .unwrap_or(true)
                        {
                            // Wait for model turnComplete in other branch; if model already done, end.
                        }

                        if activity_open {
                            activity_ms = activity_ms.saturating_add(frame_ms);
                            if is_voice {
                                turn_raw_max = turn_raw_max.max(raw_rms);
                            }
                        }
                        if server_vad {
                            // Gemini hears the line continuously. Our own playback (+ echo
                            // tail) goes as silence so it is never taken for the caller —
                            // except on an echo-free line, where the caller may cut in.
                            if hold_frame || (downlink_echo && !activity_open && !overlap) {
                                uplink_buf.resize(uplink_buf.len() + pcm16.len(), 0);
                            } else if cb_once && !cb_floor.line_audio(activity_open) {
                                // An appointment's call-back: Gemini hears silence until the callee has
                                // picked up, then their voice only (from its onset, the
                                // preroll sent when their turn opens) — never the ringing
                                // or a quiet line it could take for words.
                                uplink_buf.resize(uplink_buf.len() + pcm16.len(), 0);
                                push_preroll(&mut preroll, &pcm16, preroll_cap);
                            } else if !frame_in_hold {
                                uplink_buf.extend_from_slice(&pcm16);
                            }
                        } else if activity_open {
                            uplink_buf.extend_from_slice(&pcm16);
                        }
                        if server_vad || activity_open {
                            while uplink_buf.len() >= chunk_target {
                                let take: Vec<u8> = uplink_buf.drain(..chunk_target).collect();
                                let b64 = B64.encode(&take);
                                let msg = json!({
                                    "realtimeInput": {
                                        "audio": {
                                            "data": b64,
                                            "mimeType": "audio/pcm;rate=16000"
                                        }
                                    }
                                });
                                if send_text_before_deadline(
                                    &mut sink,
                                    msg.to_string(),
                                    api_send_deadline(
                                        delivered_bytes.as_ref(),
                                        first_delivery_deadline,
                                    ),
                                    "gemini realtime audio send",
                                )
                                .await
                                .is_err()
                                {
                                    break;
                                }
                                audio_chunks_in += 1;
                            }
                        } else {
                            // Manual activity: audio outside activityStart/End is not part of
                            // any turn. Hold the newest slice so the next turn keeps its onset.
                            push_preroll(&mut preroll, &pcm16, preroll_cap);
                        }

                        // End user turn only after EOU silence **and** enough speech in turn
                        // (a lone short word waits a bit longer), or after
                        // LOCAL_MAX_ACTIVITY_MS so noise cannot stall the turn.
                        let force_end = activity_open && activity_ms >= LOCAL_MAX_ACTIVITY_MS;
                        if activity_open
                            && (outbound.turn_complete(server_vad, voiced_ms, silence_ms, errand_short_finished) || force_end)
                        {
                            if !server_vad && !uplink_buf.is_empty() {
                                let take = std::mem::take(&mut uplink_buf);
                                let b64 = B64.encode(&take);
                                let msg = json!({
                                    "realtimeInput": {
                                        "audio": {
                                            "data": b64,
                                            "mimeType": "audio/pcm;rate=16000"
                                        }
                                    }
                                });
                                if send_text_before_deadline(
                                    &mut sink,
                                    msg.to_string(),
                                    api_send_deadline(
                                        delivered_bytes.as_ref(),
                                        first_delivery_deadline,
                                    ),
                                    "gemini realtime audio flush send",
                                )
                                .await
                                .is_ok()
                                {
                                    audio_chunks_in += 1;
                                }
                            }
                            // Server VAD: Gemini ends the turn itself; this only keeps the
                            // local bookkeeping in step.
                            let ended = server_vad || {
                                let end = json!({ "realtimeInput": { "activityEnd": {} } });
                                send_text_before_deadline(
                                    &mut sink,
                                    end.to_string(),
                                    api_send_deadline(
                                        delivered_bytes.as_ref(),
                                        first_delivery_deadline,
                                    ),
                                    "gemini activityEnd send",
                                )
                                .await
                                .is_ok()
                            };
                            if ended {
                                local_eou_sent += 1;
                                model_turn_pending = true;
                                chunks_at_last_caller_eou = audio_chunks_out;
                                bytes_at_last_caller_eou = downlink_pcm_bytes;
                                turn_base_bytes = delivered_bytes.load(Ordering::Relaxed);
                                if !model_generating {
                                    out_tx_turn.clear();
                                }
                                last_caller_eou_at = Some(tokio::time::Instant::now());
                                turns_at_last_caller_eou = turns_done;
                                ai_reply_text.clear();
                                reply_clock.caller_turn_ended(tokio::time::Instant::now(), silence_ms, server_vad && force_end);
                                info!(
                                    "Gemini Live {} serial={serial} silence_ms={silence_ms} voiced_ms={voiced_ms} activity_ms={activity_ms} forced={force_end} short={} raw_max={turn_raw_max:.0} floor={:.0} n={local_eou_sent} chunks_out={audio_chunks_out}",
                                    if server_vad { "caller voice end (local)" } else { "activityEnd" },
                                    voiced_ms < LOCAL_MIN_TURN_VOICE_MS,
                                    noise_floor.floor()
                                );
                            }
                            activity_open = false;
                            activity_ms = 0;
                            voiced_ms = 0;
                            silence_ms = 0;
                        }
                    }
                    Some(_) => {}
                    None => {
                        // Uplink sender dropped = hangup / session teardown.
                        info!("Gemini Live uplink closed serial={serial} — stopping WS");
                        break SessionExit {
                            reason: SessionEndReason::Cancelled,
                            force_hangup: false,
                            wait_playout: None,
                        };
                    }
                }
            }
        }
    };
    if let Some(a) = appt.as_ref().filter(|a| a.looks_at_calendar()) {
        a.book.note_talk(talk_now(audio_chunks_out, chunks_at_last_caller_eou, local_eou_sent, activity_open, &call_language));
    }
    // Judged a sales / scam caller and never let go by a look: nothing they agreed to stands.
    if let Some(a) = appt.as_ref().filter(|_| stall_on || stall_detected || judged_then_recording || stall_engage_now.is_some()) {
        a.book.discard();
    }
    finish_session(
        exit,
        SessionFinish {
            serial,
            play_head: &play_head,
            phone_sr,
            cancel: &cancel,
            force_hangup: force_hangup.as_ref(),
            urgent_ctl: urgent_ctl.as_ref(),
            heard_turn: &mut heard_turn,
            transcript_out: &transcript_out,
            ws_dead,
            last_caller_voice_at,
            activity_open,
            sink: &mut sink,
            stream: &mut stream,
            uplink_buf: &mut uplink_buf,
            server_vad,
            words_tail_open,
            urgent_transfer_fired,
            stall: stall.as_ref(),
            in_tx_window: &in_tx_window,
            errand: errand.as_ref(),
            tool_tasks,
            appt: appt.as_ref(),
            appt_told: &mut appt_told,
            delivered_bytes: &delivered_bytes,
            reply_clock: &reply_clock,
            audio_chunks_out,
            audio_chunks_in,
            local_eou_sent,
            uplink_frames,
            gated_frames,
            noise_floor: noise_floor.floor(),
            stall_on,
            stall_hits: &stall_hits,
            own_matter,
            idle_nudges,
            rotations,
            barge_in: &barge_in,
            barge_ins,
            backchannels,
            usage_prompt_tokens,
            usage_response_tokens,
            usage_cached_tokens,
            session_start,
        },
    )
    .await
}

/// All of the caller's latest turn, for the bookings: words of the turn before are
/// not carried into it, whenever the AI's voice came in between.
#[derive(Default)]
struct TurnWords {
    caller: u64,
    /// [`crate::appointments::Talk::ai`] at the last piece.
    ai: u64,
    text: String,
}

impl TurnWords {
    fn add(&mut self, piece: &str, talk: &crate::appointments::Talk) -> &str {
        if self.caller != talk.caller {
            self.text.clear();
        }
        if self.text.is_empty() || self.ai == talk.ai {
            // Long enough never to lose its beginning, which would make all of it new.
            push_tx_window(&mut self.text, piece, 4_000);
        } else {
            // The same words said again after the AI spoke are new ones.
            self.text.push(' ');
            self.text.push_str(piece.trim());
        }
        (self.caller, self.ai) = (talk.caller, talk.ai);
        &self.text
    }
}

/// The most numbers of a call the AI is told of ([`crate::contacts::number_note`]).
const NUMBER_NOTES_MAX: usize = 3;

/// The most replies of a call asked for with the caller's number put right
/// ([`crate::contacts::number_slip_note`]).
const NUMBER_SLIPS_MAX: usize = 2;

/// The lines of a transcript: whose (true: the caller's), and the words.
fn who_said_what(text: &str) -> Vec<(bool, String)> {
    dialogue_runs(text).into_iter().map(|r| (r.caller, r.line.split_once('：').map(|(_, t)| t.to_string()).unwrap_or_default())).collect()
}

/// How often a call looks whether the part of the day has changed.
const HOUR_LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// How often a call looks whether an earlier one of its number has come to more.
const EARLIER_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// Where the talk stands ([`crate::appointments::Talk`]). A turn of the
/// caller's still open counts: with Gemini deciding when it ends, a function
/// call can come before our own voice detection has closed it.
fn talk_now(ai: u64, ai_at_last_caller_turn: u64, caller_turns: u64, caller_talking: bool, call: &crate::lang_lock::CallLanguage) -> crate::appointments::Talk {
    crate::appointments::Talk {
        ai,
        ai_at_caller: if caller_talking { ai } else { ai_at_last_caller_turn },
        caller: caller_turns + u64::from(caller_talking),
        // A language without wording of its own: English, said in theirs.
        lang: Some(call.lang().unwrap_or(crate::locale::Lang::En)),
    }
}

/// This session goes on with a call whose line had dropped: the AI is told what the part it
/// did not hear came to ([`crate::appointments::ApptSession::line_back_note`]), as a note
/// that asks for no reply; `worded` adds the call's language. True: told, or nothing to tell.
async fn tell_line_back(sink: &mut LiveSink, a: &crate::appointments::ApptSession, worded: impl Fn(String) -> String, serial: &str) -> bool {
    let Some(note) = a.line_back_note() else {
        return true;
    };
    let payload = worded(crate::stall_script::client_note(&note));
    match send_text_before_deadline(sink, payload, tokio::time::Instant::now() + KICK_SEND_TIMEOUT, "gemini line back note send").await {
        Ok(()) => {
            info!("Gemini Live told of the part of the call before the line dropped serial={serial} times={}", note.lines().count().saturating_sub(2));
            true
        }
        Err(e) => {
            warn!("Gemini Live line back note failed serial={serial}: {e:#}");
            false
        }
    }
}

/// What the owner told the AI from the phone, next to pass on on `serial`'s
/// call (`nid`, text): [`crate::live_feed`], a replay's own in tests.
fn owner_note_next(serial: &str) -> Option<(String, String)> {
    #[cfg(test)]
    if let Some(n) = replay_tests::owner_note_next(serial) {
        return Some(n);
    }
    crate::live_feed::next_note(serial)
}

/// The owner's note `nid` reached the AI: the phone shows it passed on.
fn owner_note_sent(serial: &str, nid: &str) {
    #[cfg(test)]
    replay_tests::owner_note_sent(serial, nid);
    crate::live_feed::note_sent(serial, nid);
}

/// The owner's notes still waiting on `serial`'s call are dropped (an errand
/// reached voicemail): the phone shows them not passed on.
fn owner_notes_drop(serial: &str) {
    #[cfg(test)]
    replay_tests::owner_notes_drop(serial);
    crate::live_feed::drop_notes(serial, "not_live");
}

struct TurnCompleteCtx<'a> {
    serial: &'a str,
    sink: &'a mut LiveSink,
    transcript_out: &'a Option<Arc<std::sync::Mutex<String>>>,
    delivered_bytes: &'a AtomicU64,
    persona: bool,
    callback: bool,
    errand: Option<&'a Arc<crate::errands::CallHooks>>,
    appt: Option<&'a crate::appointments::ApptSession>,
    urgent_ctl_active: bool,
    greets_kick_text: &'a str,
    call_dialect: Option<crate::prompts::Dialect>,
    note_lang: crate::locale::Lang,
    cantonese: bool,
    call_region: Option<crate::country_profile::Region>,
    prompt_lang: crate::locale::Lang,
    kick_lang: crate::locale::Lang,
    errand_lang: crate::locale::Lang,
    activity_open: bool,
    audio_chunks_out: u64,
    chunks_at_last_caller_eou: u64,
    turns_done: u64,
    turn_tx_mark: Option<usize>,
    turn_began_at: Option<tokio::time::Instant>,
    carrier_prompt_active: bool,
    ivr_active: bool,
    wrap_up_sent: bool,
    stall_on: bool,
    stall_detected: bool,
    stall_engage_now_some: bool,
    caller_recent: &'a str,
    skip_opening_drift: bool,
    tool_open_empty: bool,
    ask_waiting_nonempty: bool,
    ask_answer_in: Option<tokio::time::Instant>,
    last_tool_turn: Option<u64>,
    model_turn_pending: &'a mut bool,
    repeat_guard: &'a mut RepeatGuard,
    turn_out_text: &'a mut String,
    ai_said_words: &'a mut bool,
    intl_kick_owed: &'a mut bool,
    out_tx_window: &'a mut String,
    in_tx_window: &'a mut String,
    carrier_silence_rekicked: &'a mut bool,
    first_delivery_kick_retried: &'a mut bool,
    post_rotate_chunks: &'a mut Option<u64>,
    post_rotate_rekicked: &'a mut bool,
    reply_clock: &'a mut crate::reply_latency::ReplyClock,
    post_arm_talk: &'a mut bool,
    errand_byes: &'a mut u32,
    post_arm_chunks: u64,
    post_arm_turn: u64,
    post_arm_at: &'a mut Option<tokio::time::Instant>,
    goodbye_pending: &'a mut bool,
    bye_from_caller: &'a mut bool,
    caller_end_signal: &'a mut bool,
    bye_answers_reply: bool,
    output_goodbye_at: &'a mut Option<tokio::time::Instant>,
    end_reason: &'a mut SessionEndReason,
    closing_sm: &'a mut crate::closing::ClosingMachine,
    stall_keep_after_turn: &'a mut bool,
    stall_turn_kept: &'a mut bool,
    stall_keeps: &'a mut u32,
    stall_keep_due: &'a mut Option<tokio::time::Instant>,
    stall_tx: &'a mut String,
    stall_engine: &'a mut Option<crate::stall_script::StallEngine>,
    scenario_router: &'a mut crate::scenario::Router,
    shop_call: bool,
    shop_told: &'a mut (u32, u64),
    appt_block_due: &'a mut bool,
    appt_block_sent: &'a mut bool,
    call_language: &'a mut crate::lang_lock::CallLanguage,
    lang_notes: &'a mut LangNoteState,
    /// The call looks at the phone's calendar.
    calendar: bool,
    wait_notes: &'a mut u32,
    ask_not_sent_notes: &'a mut u32,
    offer_hold: &'a mut offer_hold::OfferHold,
    number_wrong: bool,
    told_with_answers: &'a mut Option<u64>,
    closing_put_off: &'a mut bool,
    errand_as_owner: bool,
    local_eou_sent: u64,
    errand_ai_opened: &'a mut bool,
    turn_base_bytes: &'a mut u64,
    out_leak_turn: &'a mut bool,
    /// An errand's question for the owner that the program is to send itself.
    own_ask: &'a mut Option<Value>,
}

async fn send_language_switch(
    sink: &mut LiveSink,
    serial: &str,
    prompt_lang: crate::locale::Lang,
    to: crate::lang_lock::Spoken,
    cantonese: bool,
    region: Option<crate::country_profile::Region>,
) -> bool {
    let to_lang = match to {
        crate::lang_lock::Spoken::Lang(l) => Some(l),
        crate::lang_lock::Spoken::Other => None,
    };
    let note = crate::prompts::language_switch_note(prompt_lang, to_lang, cantonese, region);
    match send_text_before_deadline(
        sink,
        crate::stall_script::client_note(&note),
        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
        "gemini persona language switch note send",
    )
    .await
    {
        Ok(()) => {
            info!("language_switch call={} serial={serial}", to_lang.map_or("other", |l| l.code()));
            true
        }
        Err(e) => {
            warn!("Persona language switch note send failed serial={serial}: {e:#}");
            false
        }
    }
}

async fn send_language_drift(
    sink: &mut LiveSink,
    serial: &str,
    prompt_lang: crate::locale::Lang,
    drift: crate::lang_lock::Drift,
    cantonese: bool,
    region: Option<crate::country_profile::Region>,
) -> bool {
    let note = crate::prompts::language_drift_note(prompt_lang, drift.call, cantonese, region);
    match send_text_before_deadline(
        sink,
        crate::stall_script::client_note(&note),
        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
        "gemini persona language drift note send",
    )
    .await
    {
        Ok(()) => {
            info!(
                "language_drift ai={} call={} turn={} serial={serial}",
                drift.ai.code(),
                drift.call.code(),
                drift.turn
            );
            true
        }
        Err(e) => {
            warn!("Persona language drift note send failed serial={serial}: {e:#}");
            false
        }
    }
}

async fn on_turn_complete(ctx: TurnCompleteCtx<'_>) {
    let serial = ctx.serial;
    let in_spoken = |payload: String, spoken: Option<crate::lang_lock::Spoken>| {
        in_spoken_language(
            payload,
            spoken,
            ctx.call_dialect,
            ctx.note_lang,
            ctx.cantonese,
            ctx.call_region,
        )
    };
    *ctx.model_turn_pending = false;
    *ctx.closing_put_off = false;
    // They went on after our goodbye, and this turn answered them.
    let after_goodbye = *ctx.post_arm_talk;
    // The phone's live screens: the AI's line (and the caller's before it) is done.
    crate::live_feed::turn_done(serial);
    // Heard (or no drop at all): nothing is owed any more.
    ctx.repeat_guard.turn_complete();
    if ctx.turn_out_text.chars().any(char::is_alphanumeric) {
        *ctx.ai_said_words = true;
        *ctx.intl_kick_owed = false;
    } else if silence_turn_after_carrier_prompt(
        ctx.carrier_prompt_active,
        *ctx.ai_said_words,
        ctx.turn_out_text,
        *ctx.carrier_silence_rekicked,
        ctx.activity_open,
    ) {
        if let Some(mark) = ctx.turn_tx_mark {
            if let Some(b) = ctx.transcript_out.as_ref() {
                if let Ok(mut g) = b.lock() {
                    let _ = drop_ai_lines_after(&mut g, mark);
                }
            }
        }
        let silent_stt = std::mem::take(ctx.turn_out_text);
        ctx.out_tx_window.clear();
        *ctx.carrier_silence_rekicked = true;
        *ctx.first_delivery_kick_retried = true;
        *ctx.intl_kick_owed = false;
        match send_text_before_deadline(
            ctx.sink,
            ctx.greets_kick_text.to_string(),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini carrier-prompt silence turn greets kick send",
        )
        .await
        {
            Ok(()) => info!(
                "Gemini Live intl caller serial={serial} — wordless turn after the carrier prompt ({:?}): greets kick sent",
                Said(&silent_stt)
            ),
            Err(e) => warn!("Gemini Live carrier-prompt silence turn greets kick failed serial={serial}: {e:#}"),
        }
    }
    if let Some(c0) = *ctx.post_rotate_chunks {
        match post_rotate_turn(
            ctx.audio_chunks_out > c0,
            ctx.turn_out_text,
            *ctx.post_rotate_rekicked,
            ctx.activity_open,
        ) {
            PostRotateTurn::Rekick => {
                *ctx.post_rotate_rekicked = true;
                *ctx.model_turn_pending = true;
                ctx.reply_clock.disarm();
                let preview: String = ctx.turn_out_text.chars().take(60).collect();
                match send_text_before_deadline(
                    ctx.sink,
                    if ctx.errand.is_some() {
                        crate::errands::note_client_content(crate::errands::Note::Repeat)
                    } else {
                        in_spoken(persona_repeat_in(ctx.kick_lang), Some(ctx.call_language.spoken()))
                    },
                    tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                    "gemini post-rotate re-kick send",
                )
                .await
                {
                    Ok(()) => warn!(
                        "Gemini Live text-only turn after rotation (0 audio) serial={serial} out_stt={preview} — asked to say it again",
                        preview = Said(&preview)
                    ),
                    Err(e) => warn!(
                        "Gemini Live post-rotate re-kick failed serial={serial}: {e:#}"
                    ),
                }
            }
            PostRotateTurn::Spoke | PostRotateTurn::GiveUp => {
                *ctx.post_rotate_chunks = None;
            }
        }
    }
    // The model answered what the caller said after our
    // closing: closing again → hang up; anything else →
    // it was new content, keep talking.
    if *ctx.post_arm_talk
        && ctx.turns_done >= ctx.post_arm_turn
        && ctx.audio_chunks_out > ctx.chunks_at_last_caller_eou.max(ctx.post_arm_chunks)
    {
        *ctx.post_arm_talk = false;
        *ctx.post_arm_at = None;
        let preview: String = ctx.turn_out_text.chars().take(40).collect();
        if ctx.turn_out_text.trim().is_empty() {
            // No transcript of the reply (it lags or never came):
            // nothing says the caller added anything — keep the close.
            info!(
                "Persona closing kept (reply had no transcript) serial={serial}"
            );
        } else if looks_like_persona_closing(ctx.turn_out_text)
            || (ctx.errand.is_some()
                && errand_closing_in(
                    ctx.turn_out_text,
                    *ctx.errand_ai_opened,
                    (!ctx.call_language.is_other())
                        .then(|| ctx.call_language.lang().unwrap_or(ctx.errand_lang)),
                ))
        {
            info!(
                "Persona closing kept (model closed again) serial={serial} text={preview}",
                preview = Said(&preview)
            );
            *ctx.errand_byes += u32::from(ctx.errand.is_some());
        } else {
            *ctx.goodbye_pending = false;
            *ctx.bye_from_caller = false;
            *ctx.caller_end_signal = false;
            *ctx.output_goodbye_at = None;
            *ctx.end_reason = SessionEndReason::WsClosed;
            ctx.out_tx_window.clear();
            ctx.in_tx_window.clear();
            info!(
                "Persona closing disarmed (caller added something new) serial={serial} text={preview}",
                preview = Said(&preview)
            );
        }
    }
    // Stalling: a farewell was cut from this reply — now that its
    // generation is over, the model holds the caller — or the
    // reply ended on a closing the transcript check missed
    // (「先這樣」): have the model take that back. Once per turn.
    if ctx.persona && ctx.errand.is_none() {
        let state_before = ctx.closing_sm.state();
        let ev = ctx.closing_sm.on_ai_turn(
            ctx.turn_out_text,
            turn_ends_with_closing(ctx.turn_out_text),
            ctx.stall_on && !ctx.wrap_up_sent,
        );
        if crate::log_text::enabled() {
            info!(
                "closing_debug ai_turn serial={serial} said={:?} ends_with_closing={} state={}->{} event={ev:?}",
                Said(ctx.turn_out_text),
                turn_ends_with_closing(ctx.turn_out_text),
                state_before.name(),
                ctx.closing_sm.state().name()
            );
        }
        // The caller announced the end, the AI answered with its
        // farewell: their latest words close the call now.
        if ev == crate::closing::ClosingEvent::FarewellsExchanged
            && arm_on_farewells_exchanged(
                !ctx.callback,
                ctx.goodbye_pending,
                ctx.caller_end_signal,
                ctx.end_reason,
            )
        {
            info!(
                "Persona farewells exchanged after the caller's pre-closing serial={serial} — hang up once our words have played"
            );
        }
        // The caller's words closed the call, and the AI's answer to them asks
        // something (「我想先這樣訂」 → 「好的，請問您貴姓？」): their answer comes first.
        if *ctx.goodbye_pending
            && (*ctx.bye_from_caller || *ctx.caller_end_signal)
            && !ctx.bye_answers_reply
            && !ctx.wrap_up_sent
            && !*ctx.post_arm_talk
            && ctx.audio_chunks_out > ctx.chunks_at_last_caller_eou
            && crate::end_call::ends_on_question(ctx.turn_out_text)
        {
            *ctx.goodbye_pending = false;
            *ctx.bye_from_caller = false;
            *ctx.caller_end_signal = false;
            *ctx.output_goodbye_at = None;
            *ctx.end_reason = SessionEndReason::WsClosed;
            ctx.in_tx_window.clear();
            ctx.closing_sm.ai_asked();
            info!("Persona closing withdrawn (the AI's answer to it asks something) serial={serial} — wait for the caller's answer");
        }
    }
    let keep = stall_keep_at_turn_end(
        *ctx.stall_keep_after_turn,
        *ctx.stall_turn_kept,
        ctx.persona
            && ctx.stall_on
            && !ctx.wrap_up_sent
            && *ctx.stall_keeps < STALL_KEEP_MAX
            && turn_ends_with_closing(ctx.stall_tx),
    );
    *ctx.stall_keep_after_turn = false;
    if let Some(why) = keep {
        if why == StallKeepAtTurnEnd::AiSaidBye {
            *ctx.stall_keeps += 1;
            *ctx.stall_keep_due = None;
        }
        *ctx.stall_turn_kept = true;
        *ctx.model_turn_pending = true;
        ctx.reply_clock.disarm();
        let preview: String = ctx.stall_tx.chars().take(40).collect();
        ctx.stall_tx.clear();
        match send_text_before_deadline(
            ctx.sink,
            in_spoken(
                persona_stall_keep_with_retain(true, ctx.stall_engine, serial, ctx.kick_lang),
                Some(ctx.call_language.spoken()),
            ),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini persona stall keep send",
        )
        .await
        {
            Ok(()) => info!(
                "Persona stall keep nudge serial={serial} n={} why={why:?} text={preview}",
                *ctx.stall_keeps,
                preview = Said(&preview)
            ),
            Err(e) => warn!(
                "Persona stall keep send failed serial={serial}: {e:#}"
            ),
        }
    }
    // Stalling: the call's situation is in the stall prompt and the AI
    // finds its own way, so a hint (stall_script, asks for no reply)
    // goes in only to change course: the talk going round in circles,
    // or a leaving caller to keep. A note with every turn of every
    // stalled call slowed its replies; a hint with each reply only
    // while the caller repeats themselves did not (measured on
    // 15-minute calls). The caller already talking: a course hint
    // waits (a note mid-utterance holds up the reply to it); the keep
    // hint goes out regardless.
    if keep.is_none()
        && ctx.persona
        && ctx.stall_on
        && !ctx.wrap_up_sent
        && !ctx.ivr_active
        && !*ctx.model_turn_pending
        && ctx.errand.is_none()
    {
        if let Some(e) = ctx.stall_engine.as_mut() {
            if let Some(cue) = e.on_ai_turn(ctx.turn_out_text) {
                let typology = e.typology().to_string();
                let retain = cue.stage == crate::stall_script::Stage::Retain;
                if !(cue.looped || retain) || (ctx.activity_open && !retain) {
                    info!(
                        "stall_stage stage={} tactic={} typology={typology} turn={} held={} serial={serial}",
                        cue.stage.name(),
                        cue.tactic,
                        cue.turn,
                        if cue.looped || retain { "caller_talking" } else { "script_in_prompt" }
                    );
                } else {
                    match send_text_before_deadline(
                        ctx.sink,
                        in_spoken(
                            crate::stall_script::client_note(&cue.text),
                            Some(ctx.call_language.spoken()),
                        ),
                        tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                        "gemini persona stall cue send",
                    )
                    .await
                    {
                        Ok(()) => info!(
                            "stall_stage stage={} tactic={} typology={typology} turn={} loop={} serial={serial}",
                            cue.stage.name(),
                            cue.tactic,
                            cue.turn,
                            cue.looped
                        ),
                        Err(e) => warn!("Persona stall cue send failed serial={serial}: {e:#}"),
                    }
                }
            }
        }
    }
    // An ordinary call's scenario cue (crate::scenario), once, and —
    // times came up — the appointment rules, once: one note that asks
    // for no reply, in this pause while the caller is quiet (a note
    // mid-utterance holds up the reply to it); never while stalling.
    if keep.is_none()
        && ctx.persona
        && ctx.errand.is_none()
        && !ctx.stall_on
        && !ctx.stall_detected
        && !ctx.wrap_up_sent
        && !ctx.ivr_active
        && !*ctx.model_turn_pending
        && !ctx.activity_open
    {
        // In the language the call is held in (lang_lock, memory only);
        // a language without a setting (Thai, Italian…) gets the note in
        // English, marked to be said in theirs.
        let spoken = ctx.call_language.lang();
        let other = ctx.call_language.is_other();
        let scenario_cue =
            ctx.scenario_router.take_pending(ctx.stall_engage_now_some, spoken, other);
        if let Some((scenario, _)) = &scenario_cue {
            if matches!(scenario, crate::scenario::Scenario::ScheduleInvite | crate::scenario::Scenario::WorkRequest) && !*ctx.appt_block_sent {
                *ctx.appt_block_due = ctx.appt.is_some();
            }
        }
        let appt_note = match ctx.appt {
            Some(a) if *ctx.appt_block_due && !*ctx.appt_block_sent => {
                *ctx.appt_block_sent = true;
                Some(a.prompt_note(a.now()))
            }
            _ => None,
        };
        // A shop's call with no function to book or change anything, once the caller
        // has been answered and again every few turns.
        let answered = ctx.chunks_at_last_caller_eou > 0 && ctx.audio_chunks_out > ctx.chunks_at_last_caller_eou;
        let shop_note = (ctx.shop_call && ctx.appt.is_none() && answered && shop_note_due(*ctx.shop_told, ctx.turns_done)).then(|| {
            *ctx.shop_told = (ctx.shop_told.0 + 1, ctx.turns_done);
            crate::prompts::shop_only_notes(ctx.prompt_lang)
        });
        let note = scenario_cue
            .iter()
            .map(|(_, cue)| cue.as_str())
            .chain(appt_note.as_deref())
            .chain(shop_note.as_deref())
            .collect::<Vec<_>>()
            .join("\n");
        if !note.is_empty() {
            match send_text_before_deadline(
                ctx.sink,
                in_spoken(
                    crate::stall_script::client_note(&note),
                    Some(ctx.call_language.spoken()),
                ),
                tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
                "gemini persona scenario / appointment note send",
            )
            .await
            {
                Ok(()) => {
                    if let Some((scenario, cue)) = &scenario_cue {
                        info!(
                            "scenario_route scenario={} action=injected turn={} chars={} serial={serial}",
                            scenario.as_str(),
                            ctx.turns_done,
                            cue.chars().count()
                        );
                    }
                    if shop_note.is_some() {
                        info!("shop_note sent n={} turn={} serial={serial}", ctx.shop_told.0, ctx.turns_done);
                    }
                    if let Some(n) = &appt_note {
                        info!(
                            "appointment_note sent chars={} turn={} serial={serial}",
                            n.chars().count(),
                            ctx.turns_done
                        );
                    }
                }
                Err(e) => warn!("Persona scenario / appointment note send failed serial={serial}: {e:#}"),
            }
        }
    }
    // The call's language changed (lang_lock): the model switches
    // only on this note, sent in this pause; it asks for no reply.
    // Its turn just now answered before it knew: no drift.
    let lang_can_tell = ctx.persona
        && keep.is_none()
        && !*ctx.model_turn_pending
        && !ctx.activity_open
        && !*ctx.goodbye_pending
        && !ctx.ivr_active;
    let (lang_switch_told, lang_drift_told) = ctx
        .lang_notes
        .flush(
            ctx.sink,
            serial,
            if ctx.errand.is_some() { ctx.note_lang } else { ctx.prompt_lang },
            ctx.cantonese,
            ctx.call_region,
            ctx.call_language,
            lang_can_tell,
        )
        .await;
    // What the owner told the AI from the phone (live_feed) is passed on by
    // the session's loop right after this, once the turn's notes are in and
    // a closing it armed is known (owner_note::may_send).
    // The AI's turn came out in another language than the call's
    // though Bageo did not switch it: a short reminder in this
    // pause, asking for no reply (lang_lock, at most three times a call).
    if ctx.persona && ctx.errand.is_none() && !ctx.turn_out_text.trim().is_empty() {
        let can_tell = lang_can_tell && !lang_switch_told && !lang_drift_told && !ctx.skip_opening_drift;
        ctx.call_language.note_ai_turn();
        // The caller's words that came in after this turn began
        // (their speech-to-text lags) count as what it answers.
        if can_tell {
            if let Some(drift) = ctx.call_language.check_drift(ctx.turn_out_text, ctx.caller_recent) {
                if send_language_drift(ctx.sink, serial, ctx.prompt_lang, drift, ctx.cantonese, ctx.call_region).await {
                    ctx.call_language.record_drift_sent();
                } else {
                    ctx.lang_notes.drift_owed = Some(PendingLangDrift {
                        drift,
                        retry_after: Some(tokio::time::Instant::now() + LANG_NOTE_RETRY_WAIT),
                    });
                }
            }
        }
    }
    // The AI asked the caller to wait or said it would look something up
    // (the prompt says it cannot; the model still slips, in any language):
    // a short note in this pause, asking for no reply, at most twice a
    // call. Not while stalling, nor where a hold-on line is meant (a
    // whitelist urgent call) or the turn really looked something up (a
    // function called in it, like the appointments' calendar check).
    if ctx.persona
        && ctx.errand.is_none()
        && !ctx.stall_on
        && !ctx.wrap_up_sent
        && keep.is_none()
        && !*ctx.model_turn_pending
        && !*ctx.goodbye_pending
        && !ctx.ivr_active
        && !ctx.urgent_ctl_active
        && ctx.tool_open_empty
        && ctx.last_tool_turn.map_or(true, |t| t + 1 < ctx.turns_done)
        && *ctx.wait_notes < WAIT_NOTES_MAX
        && crate::end_call::asks_to_wait(ctx.turn_out_text)
    {
        *ctx.wait_notes += 1;
        match send_text_before_deadline(
            ctx.sink,
            crate::stall_script::client_note(&crate::prompts::no_wait_note_with(ctx.prompt_lang, ctx.calendar)),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini persona no-wait note send",
        )
        .await
        {
            Ok(()) => info!("no_wait_note n={} turn={} serial={serial}", *ctx.wait_notes, ctx.turns_done),
            Err(e) => warn!("Persona no-wait note send failed serial={serial}: {e:#}"),
        }
    }
    // An errand: they asked what only the owner knows, the AI said it does not
    // have it and called nothing (on half of the real calls), and the owner can
    // be asked: it is told to ask now. That turn is heard from the function call
    // on: a model told so spoke first, and one that had answered said it all again.
    let question_out = crate::errands::question_out_in_turn(ctx.ask_waiting_nonempty, ctx.ask_answer_in, ctx.turn_began_at);
    let tool_in_turn = ctx.last_tool_turn.is_some_and(|t| t + 1 >= ctx.turns_done);
    // A wrong phone number is put right first ([`answer_out`]).
    let line_free = !ctx.activity_open && !*ctx.goodbye_pending && !*ctx.model_turn_pending && !ctx.number_wrong;
    let heard = ctx.errand.filter(|_| ctx.turn_began_at.is_some() && !ctx.wrap_up_sent && !ctx.ivr_active && line_free);
    // They said the address back as another one, or read the number back and heard a
    // yes alone: it is said again now.
    let address = heard.and_then(|e| e.to_say_address()).map(|a| crate::errands::say_address_client_content(&a));
    let read_back = address.or_else(|| heard.and_then(|e| e.to_read_back()).map(|n| crate::errands::read_back_client_content(&n)));
    if let Some(note) = &read_back {
        match send_text_before_deadline(
            ctx.sink,
            note.clone(),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini errand read-back note send",
        )
        .await
        {
            Ok(()) => {
                *ctx.model_turn_pending = true;
                ctx.reply_clock.disarm();
                ctx.repeat_guard.clear();
                info!("errand_read_back_note turn={} serial={serial}", ctx.turns_done);
            }
            Err(e) => warn!("Errand read-back note send failed serial={serial}: {e:#}"),
        }
    }
    // A question of theirs after our goodbye, answered with "I will pass it on,
    // goodbye": the goodbye waits for the owner's answer. Theirs never does.
    let put_off = ctx.errand.filter(|_| {
        after_goodbye && *ctx.goodbye_pending && !*ctx.bye_from_caller && !*ctx.caller_end_signal
            && ctx.turn_began_at.is_some() && !ctx.wrap_up_sent && !ctx.ivr_active && !ctx.activity_open && !*ctx.model_turn_pending
    });
    // Told already to hand it over and it did not, or told to ask and it says again that
    // it checks: the program asks the owner itself.
    let unheeded = ctx.offer_hold.take_unheeded();
    let told = unheeded.is_some() || *ctx.ask_not_sent_notes > 0;
    let itself = heard.filter(|_| told && read_back.is_none() && !question_out && !tool_in_turn).and_then(|e| e.to_ask_itself(unheeded == Some(true), true));
    // It said that it asks and asked nobody, or told them what nobody had told it, also
    // right after an answer that covers only a part: asked in the same turn.
    let now = heard
        .filter(|_| itself.is_none() && read_back.is_none() && !ctx.ask_waiting_nonempty)
        .and_then(|e| e.to_ask_now(!question_out && !tool_in_turn));
    let (itself, alone) = match now {
        Some((Some(ask), said)) => {
            let mut ask = ask;
            if let Some(said) = said {
                ask["said"] = serde_json::json!(said);
            }
            (Some(ask), None)
        }
        Some((None, said)) => (itself, said),
        None => (itself, None),
    };
    if let Some(said) = &alone {
        let note = crate::errands::unagreed::put_right_context(ctx.errand_as_owner, said, false);
        send_errand_note(ctx.sink, serial, note, "gemini errand put-right send").await;
    }
    // On a call that only asks it took or agreed to something, or it turned down what the
    // owner has not: put right now.
    let take_back = heard.filter(|_| read_back.is_none() && itself.is_none()).and_then(|e| e.to_take_back(question_out));
    if let Some(said) = &take_back {
        match send_text_before_deadline(
            ctx.sink,
            said.client_content(ctx.errand_as_owner),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini errand take-back note send",
        )
        .await
        {
            Ok(()) => {
                *ctx.model_turn_pending = true;
                ctx.reply_clock.disarm();
                ctx.repeat_guard.clear();
                info!("errand_take_back_note turn={} serial={serial}", ctx.turns_done);
            }
            Err(e) => warn!("Errand take-back note send failed serial={serial}: {e:#}"),
        }
    }
    let mine = itself.is_some() || take_back.is_some() || alone.is_some();
    if itself.is_some() {
        *ctx.own_ask = itself;
    }
    let pass_on = heard.or(put_off).filter(|_| !mine && read_back.is_none() && !question_out && !tool_in_turn).and_then(|e| e.to_pass_on());
    if pass_on.is_some() && *ctx.goodbye_pending {
        *ctx.goodbye_pending = false;
        *ctx.output_goodbye_at = None;
        *ctx.end_reason = SessionEndReason::WsClosed;
        ctx.out_tx_window.clear();
        *ctx.closing_put_off = true;
        info!("Errand closing put off serial={serial} — they still ask what the owner knows");
    }
    if let Some(p) = &pass_on {
        match send_text_before_deadline(
            ctx.sink,
            crate::errands::pass_on_client_content(ctx.errand_as_owner, ctx.errand_lang, p),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini errand pass-on note send",
        )
        .await
        {
            Ok(()) => {
                *ctx.model_turn_pending = true;
                ctx.reply_clock.disarm();
                ctx.repeat_guard.clear();
                ctx.offer_hold.call_wanted(ctx.local_eou_sent, tokio::time::Instant::now());
                *ctx.told_with_answers = (!p.answers.is_empty()).then_some(ctx.local_eou_sent);
                info!("errand_pass_on_note turn={} answers={} serial={serial}", ctx.turns_done, p.answers.len());
            }
            Err(e) => {
                if std::mem::take(ctx.closing_put_off) {
                    *ctx.goodbye_pending = true;
                    *ctx.end_reason = SessionEndReason::Goodbye;
                }
                warn!("Errand pass-on note send failed serial={serial}: {e:#}");
            }
        }
    }
    // An errand: the AI made the other side wait (said it was asking,
    // or "one moment") in a turn heard on the line, but called no
    // ask_owner in it and no question was out while it spoke (an
    // answer that reached the model only after the turn began still
    // counts: its "one moment" was said before it knew). A note for
    // its next turn: ask now and settle nothing meanwhile. Its words
    // went out as they came (nothing held back); not while they talk,
    // the call closes or a reply is already asked for.
    if ctx.errand.is_some()
        && !mine
        && pass_on.is_none()
        && read_back.is_none()
        && ctx.turn_began_at.is_some()
        && !ctx.wrap_up_sent
        && !ctx.ivr_active
        && crate::errands::wait_without_asking(
            ctx.turn_out_text,
            question_out,
            tool_in_turn,
            line_free,
            *ctx.ask_not_sent_notes,
        )
    {
        *ctx.ask_not_sent_notes += 1;
        match send_text_before_deadline(
            ctx.sink,
            crate::errands::ask_not_sent_context(ctx.errand_lang),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini errand ask-not-sent note send",
        )
        .await
        {
            Ok(()) => info!("errand_ask_not_sent_note n={} turn={} serial={serial}", *ctx.ask_not_sent_notes, ctx.turns_done),
            Err(e) => warn!("Errand ask-not-sent note send failed serial={serial}: {e:#}"),
        }
    } else if let Some((theirs, said)) = heard.filter(|_| !mine && pass_on.is_none() && read_back.is_none() && !question_out && !tool_in_turn).and_then(|e| e.answered_unsourced()) {
        // It answered them with what nobody told it.
        match send_text_before_deadline(
            ctx.sink,
            crate::errands::unagreed::unsourced_context(ctx.errand_as_owner, &theirs, &said),
            tokio::time::Instant::now() + KICK_SEND_TIMEOUT,
            "gemini errand unsourced note send",
        )
        .await
        {
            Ok(()) => info!("errand_unsourced_note turn={} serial={serial}", ctx.turns_done),
            Err(e) => warn!("Errand unsourced note send failed serial={serial}: {e:#}"),
        }
    }
    // An errand turn heard on the line that read out the question
    // written for the owner: logged only, its words are out by now.
    if ctx.turn_began_at.is_some()
        && ctx.errand
            .and_then(|e| e.open_question())
            .is_some_and(|q| crate::errands::question_read_out(ctx.turn_out_text, &q))
    {
        info!("errand_question_read_out turn={} serial={serial}", ctx.turns_done);
    }
    if ctx.errand.is_some() && crate::closing::says_more_than_greetings(ctx.turn_out_text) {
        *ctx.errand_ai_opened = true;
    }
    ctx.turn_out_text.clear();
    *ctx.turn_base_bytes = ctx.delivered_bytes.load(Ordering::Relaxed);
    *ctx.out_leak_turn = false;
}

struct TurnDoneCtx<'a> {
    serial: &'a str,
    sink: &'a mut LiveSink,
    delivered_bytes: &'a AtomicU64,
    first_delivery_deadline: tokio::time::Instant,
    phone_sr: u32,
    owner_status: &'a str,
    out_tx_window: &'a str,
    downlink_pcm_bytes: u64,
    bytes_at_last_caller_eou: u64,
    caller_had_voice: bool,
    audio_chunks_out: u64,
    chunks_at_last_caller_eou: u64,
    activity_open: bool,
    turn_complete: bool,
    turn_had_audio: bool,
    saw_relay_ack: bool,
    persona: bool,
    has_errand: bool,
    stall_active: bool,
    end_call_pending: bool,
    hangup_delay_ms: u64,
    turns_done: u64,
    local_eou_sent: u64,
    opening_turn_complete: &'a mut bool,
    status_opening_retried: &'a mut bool,
    last_activity_at: &'a mut tokio::time::Instant,
    goodbye_pending: &'a mut bool,
    end_reason: &'a mut SessionEndReason,
    asked_clarify: &'a mut bool,
    repeat_guard: &'a mut RepeatGuard,
    closing_guard: &'a mut bool,
}

async fn on_turn_done(ctx: TurnDoneCtx<'_>) {
    let serial = ctx.serial;
    if !*ctx.opening_turn_complete {
        let covered = output_covers_owner_status(ctx.out_tx_window, ctx.owner_status);
        let stt_empty = ctx.out_tx_window.trim().is_empty();
        let audio_ms = pcm16_ms(ctx.downlink_pcm_bytes, ctx.phone_sr);
        let stt_preview: String = ctx.out_tx_window.chars().take(80).collect();
        if covered {
            *ctx.opening_turn_complete = true;
            info!(
                "Owner-status opening covered by STT serial={serial}"
            );
        } else if stt_empty && audio_ms >= 2800 {
            *ctx.opening_turn_complete = true;
            info!(
                "Owner-status opening STT empty audio_ms={audio_ms} — release barge-in serial={serial}"
            );
        } else if !*ctx.status_opening_retried {
            *ctx.status_opening_retried = true;
            let kick = status_retry_kick_client_content(ctx.owner_status);
            if send_text_before_deadline(
                ctx.sink,
                kick,
                api_send_deadline(ctx.delivered_bytes, ctx.first_delivery_deadline),
                "gemini owner-status retry kick send",
            )
            .await
            .is_ok()
            {
                info!(
                    "Owner-status missing in opening stt={stt_preview} audio_ms={audio_ms} — retry kick serial={serial}",
                    stt_preview = Said(&stt_preview)
                );
            } else {
                *ctx.opening_turn_complete = true;
                warn!(
                    "Owner-status retry kick failed — release barge-in serial={serial}"
                );
            }
        } else {
            *ctx.opening_turn_complete = true;
            warn!(
                "Owner-status still missing after retry stt={stt_preview} — release barge-in serial={serial}",
                stt_preview = Said(&stt_preview)
            );
        }
    }
    let model_spoke_after_caller =
        ctx.caller_had_voice && ctx.audio_chunks_out > ctx.chunks_at_last_caller_eou;
    let post_ms = pcm16_ms(
        ctx.downlink_pcm_bytes
            .saturating_sub(ctx.bytes_at_last_caller_eou),
        ctx.phone_sr,
    );
    let stt_preview: String = ctx.out_tx_window.chars().take(120).collect();
    // Both ends of a turn come here: generationComplete, then
    // turnComplete once the server reckons its audio has played
    // (seconds later on a long line). The checks below are the
    // same on both.
    info!(
        "Gemini Live turnComplete serial={serial} out={} goodbye_pending={} complete_recap={} after_caller={model_spoke_after_caller} post_ms={post_ms} activity_open={} event={} out_stt={stt_preview}",
        ctx.audio_chunks_out,
        *ctx.goodbye_pending,
        ctx.saw_relay_ack,
        ctx.activity_open,
        if ctx.turn_complete { "turnComplete" } else { "generationComplete" },
        stt_preview = Said(&stt_preview)
    );
    *ctx.last_activity_at = tokio::time::Instant::now();
    // Complete recap (with or without spoken 再見): arm hangup
    // after delay so clone WAV cannot cut the recap (「關於…」).
    // Caller 再見: wait for this model turn, then hangup.
    // STT miss: recap-length model audio after the caller (not 「好的」).
    // Persona has no recap ritual: only a closing / caller bye ends it.
    let fallback = !ctx.persona
        && post_caller_model_turn_should_hangup(
            ctx.caller_had_voice,
            model_spoke_after_caller,
            ctx.out_tx_window,
            post_ms,
            ctx.activity_open,
            *ctx.asked_clarify,
        );
    if ctx.saw_relay_ack || *ctx.goodbye_pending || fallback {
        let first_arm = !*ctx.goodbye_pending;
        *ctx.goodbye_pending = true;
        *ctx.end_reason = SessionEndReason::Goodbye;
        if first_arm {
            let why = if ctx.saw_relay_ack {
                "turnComplete+complete_recap"
            } else if fallback {
                "turnComplete+post_caller_recap"
            } else {
                "turnComplete+caller_farewell"
            };
            info!(
                "Goodbye armed ({why}) serial={serial} complete_recap={} — wait player drain+idle then {}ms then WAV",
                ctx.saw_relay_ack,
                ctx.hangup_delay_ms
            );
        }
    } else if !ctx.persona
        && !*ctx.asked_clarify
        && ctx.caller_had_voice
        && model_spoke_after_caller
        && !ctx.activity_open
        && !looks_like_clarifying_question(ctx.out_tx_window)
        && !recap_names_matter(ctx.out_tx_window)
    {
        *ctx.asked_clarify = true;
        let kick = clarify_or_recap_kick_text();
        if send_text_before_deadline(
            ctx.sink,
            kick,
            api_send_deadline(ctx.delivered_bytes, ctx.first_delivery_deadline),
            "gemini clarify/recap kick send",
        )
        .await
        .is_ok()
        {
            info!(
                "Clarify/recap kick sent serial={serial} (caller spoke, no matter recap; do not goodbye)"
            );
        }
    }
    // Our closing is under way and this turn said our last words
    // after the caller's: a turn the model opens on its own after it
    // is the goodbye again (RepeatGuard).
    if ctx.turn_complete
        && closing_repeat_guard(
            *ctx.goodbye_pending || ctx.end_call_pending,
            ctx.persona,
            ctx.has_errand,
            ctx.stall_active,
            ctx.turn_had_audio && model_spoke_after_caller,
        )
    {
        ctx.repeat_guard.arm(
            CallTurn {
                turns_done: ctx.turns_done.saturating_sub(1),
                caller_eous: ctx.local_eou_sent,
            },
            ctx.turns_done,
            false,
            tokio::time::Instant::now(),
        );
        if !*ctx.closing_guard {
            info!(
                "Gemini Live repeat guard armed serial={serial} turns_done={} (our closing line ended)",
                ctx.turns_done
            );
        }
        *ctx.closing_guard = true;
    }
}

/// How the live loop decided to end the session. Each exit site keeps its own
/// decision in place and passes this into [`finish_session`].
struct SessionExit {
    reason: SessionEndReason,
    force_hangup: bool,
    wait_playout: Option<PlayoutWaitLog>,
}

/// Which playout-wait exit ran, so [`finish_session`] keeps the exact original
/// `"waited …ms"` log line after `let_the_phone_finish`.
enum PlayoutWaitLog {
    EndCall {
        reason: &'static str,
        after_ms: u128,
        ai_spoke: bool,
        caller_done: bool,
        quiet_ms: u128,
    },
    MaxDuration {
        max_secs: u64,
        stall_on: bool,
    },
    NoCallerVoice,
    Idle {
        idle_end_secs: u64,
        caller_hold: bool,
    },
}

struct SessionFinish<'a> {
    serial: &'a str,
    play_head: &'a DownlinkPlayHead,
    phone_sr: u32,
    cancel: &'a AtomicBool,
    force_hangup: Option<&'a Arc<AtomicBool>>,
    urgent_ctl: Option<&'a Arc<crate::urgent_call::CallCtl>>,
    heard_turn: &'a mut crate::heard::TurnHeard,
    transcript_out: &'a Option<Arc<std::sync::Mutex<String>>>,
    ws_dead: bool,
    last_caller_voice_at: Option<tokio::time::Instant>,
    activity_open: bool,
    sink: &'a mut LiveSink,
    stream: &'a mut LiveStream,
    uplink_buf: &'a mut Vec<u8>,
    server_vad: bool,
    words_tail_open: Option<crate::caller_tail::Open>,
    urgent_transfer_fired: bool,
    stall: Option<&'a StallCfg>,
    in_tx_window: &'a str,
    errand: Option<&'a Arc<crate::errands::CallHooks>>,
    tool_tasks: Vec<tokio::task::JoinHandle<()>>,
    appt: Option<&'a crate::appointments::ApptSession>,
    appt_told: &'a mut Vec<(String, u64)>,
    delivered_bytes: &'a AtomicU64,
    reply_clock: &'a crate::reply_latency::ReplyClock,
    audio_chunks_out: u64,
    audio_chunks_in: u64,
    local_eou_sent: u64,
    uplink_frames: u64,
    gated_frames: u64,
    noise_floor: f32,
    stall_on: bool,
    stall_hits: &'a [String],
    own_matter: bool,
    idle_nudges: u32,
    rotations: u32,
    barge_in: &'a AtomicBool,
    barge_ins: u32,
    backchannels: u32,
    usage_prompt_tokens: u64,
    usage_response_tokens: u64,
    usage_cached_tokens: Option<u64>,
    session_start: tokio::time::Instant,
}

/// This much of the AI's voice after it was told of a booking: the caller heard it.
const APPT_TOLD_SECS: u64 = 1;

/// The bookings of `told` the caller has heard of by now are marked so; the
/// others stay on the list (the owner is told of those the call ends with).
fn note_appt_told(
    appt: &crate::appointments::ApptSession,
    told: &mut Vec<(String, u64)>,
    delivered: &AtomicU64,
    play_head: &DownlinkPlayHead,
    phone_sr: u32,
) {
    let second = u64::from(phone_sr.max(8_000)) * 2;
    let on_phone = play_head.speech_left(phone_sr).as_millis() as u64 * second / 1000;
    let heard = delivered.load(Ordering::Relaxed).saturating_sub(on_phone);
    told.retain(|(start, from)| {
        let done = heard >= from + second * APPT_TOLD_SECS;
        if done {
            appt.book.mark_told(start);
        }
        !done
    });
}

async fn finish_session(exit: SessionExit, ctx: SessionFinish<'_>) -> Result<SessionEndReason> {
    let serial = ctx.serial;
    let waited = if exit.wait_playout.is_some() {
        Some(let_the_phone_finish(ctx.play_head, ctx.phone_sr, ctx.cancel).await)
    } else {
        None
    };
    if exit.force_hangup {
        if ctx.urgent_ctl.is_some_and(|c| c.blocks_hangup()) {
            info!("Whitelist urgent call in progress serial={serial} — hangup not signaled");
        } else if let Some(flag) = ctx.force_hangup {
            flag.store(true, Ordering::Relaxed);
        }
    }
    if let (Some(log), Some(waited)) = (exit.wait_playout, waited) {
        match log {
            PlayoutWaitLog::EndCall { reason, after_ms, ai_spoke, caller_done, quiet_ms } => {
                info!(
                    "end_call hangup serial={serial} reason={reason} talk_s={} after_ms={after_ms} ai_spoke={ai_spoke} caller_done={caller_done} — our last words played, line quiet {quiet_ms}ms (waited {}ms)",
                    ctx.session_start.elapsed().as_secs(),
                    waited.as_millis()
                );
            }
            PlayoutWaitLog::MaxDuration { max_secs, stall_on } => {
                info!(
                    "Gemini Live max duration {max_secs}s serial={serial} stall={stall_on} — end for goodbye (waited {}ms for the phone to play our last words)",
                    waited.as_millis()
                );
            }
            PlayoutWaitLog::NoCallerVoice => {
                info!(
                    "Gemini Live no caller voice {}s serial={serial} — end for goodbye (waited {}ms for playout)",
                    LIVE_NO_CALLER_VOICE_SECS,
                    waited.as_millis()
                );
            }
            PlayoutWaitLog::Idle { idle_end_secs, caller_hold } => {
                info!(
                    "Gemini Live idle {idle_end_secs}s serial={serial} reason={} caller_hold={caller_hold} — end for goodbye (waited {}ms for playout)",
                    exit.reason.as_str(),
                    waited.as_millis()
                );
            }
        }
    }
    let end_reason = exit.reason;
    if let Some(a) = ctx.appt {
        note_appt_told(a, ctx.appt_told, ctx.delivered_bytes, ctx.play_head, ctx.phone_sr);
    }
    // The call is gone while the AI still spoke: the rest of its reply was never
    // heard. Done before anything else, so the record reads it cut.
    if end_reason == SessionEndReason::Cancelled {
        note_reply_cut(ctx.heard_turn, ctx.play_head, ctx.phone_sr, true);
    }
    settle_reply_cut(ctx.heard_turn, ctx.transcript_out, serial, "session_end");
    // The caller hung up right after speaking (or while): their last words'
    // speech-to-text is still on its way. Read on a moment for it (nothing is
    // played or answered) before the socket closes; a quiet caller's hangup
    // closes at once.
    let hung_up = ctx.cancel.load(Ordering::Relaxed) || end_reason == SessionEndReason::Cancelled;
    if hung_up && !ctx.ws_dead && crate::caller_tail::recent(ctx.last_caller_voice_at, ctx.activity_open) {
        let t0 = tokio::time::Instant::now();
        let ended = end_caller_audio(ctx.sink, ctx.uplink_buf, ctx.server_vad, ctx.activity_open).await;
        let mark = ctx.transcript_out.as_ref().and_then(|b| b.lock().ok().map(|g| g.len()));
        let got = read_last_words(ctx.stream, ctx.transcript_out, crate::caller_tail::WAIT, crate::caller_tail::QUIET).await;
        if let (Some(e), Some(mark)) = (ctx.errand, mark) {
            let late = ctx.transcript_out.as_ref().and_then(|b| b.lock().ok().and_then(|g| g.get(mark..).map(str::to_string))).unwrap_or_default();
            for piece in late.lines().filter_map(|l| l.strip_prefix("對方：")) {
                e.caption(true, piece);
            }
        }
        info!(
            "Gemini Live read on for the caller's last words after hangup serial={serial} pieces={} why={} turn_end_sent={ended} waited_ms={}",
            got.pieces,
            got.why,
            t0.elapsed().as_millis()
        );
    }
    // Immediate close on hangup — stops Gemini Live token burn.
    let _ = ctx.sink.send(WsMessage::Close(None)).await;
    let _ = ctx.sink.close().await;
    drop(ctx.words_tail_open);
    if ctx.urgent_ctl.is_none() && !ctx.urgent_transfer_fired {
        if let Some(ut) = ctx.stall.and_then(|c| c.urgent_transfer.as_ref()) {
            if is_urgent_whitelist_turn(ctx.in_tx_window) {
                info!(
                    "Whitelist caller reported an urgent matter before hangup serial={serial} text={in_tx_window} — triggering urgent transfer/alert",
                    in_tx_window = Said(ctx.in_tx_window)
                );
                (ut.0)(ctx.in_tx_window);
            }
        }
    }
    // An errand's question still waiting for the owner is not answered now.
    if let Some(e) = ctx.errand {
        e.end_questions();
    }
    // A function call may still be writing to the calendar: let it finish (at
    // most TOOL_WAIT) so the end of the call sees the event it wrote.
    let mut tool_tasks = ctx.tool_tasks;
    tool_tasks.retain(|h| !h.is_finished());
    if !tool_tasks.is_empty() {
        let n = tool_tasks.len();
        let done = tokio::time::timeout(
            crate::appointments::TOOL_WAIT,
            futures_util::future::join_all(tool_tasks),
        )
        .await
        .is_ok();
        info!("Gemini Live waited for {n} function call(s) at session end serial={serial} finished={done}");
    }
    let replies = ctx.reply_clock.summary();
    info!(
        "Gemini reply latency summary serial={serial} replies={} avg_ms={} median_ms={} max_ms={} unmeasured={}",
        replies.count,
        replies.avg_ms,
        replies.median_ms,
        replies.max_ms,
        ctx.reply_clock.unmeasured()
    );
    info!(
        "Gemini Live session end serial={serial} reason={} out={} in={} eou={} uplink_frames={} gated_frames={} floor={:.0} stall={} stall_hits={:?} own_matter={} idle_nudges={} rotations={} server_vad={} barge_in={} barge_ins={} backchannels={} tokens_in={} tokens_out={}{} talk_s={} (API closed)",
        end_reason.as_str(),
        ctx.audio_chunks_out,
        ctx.audio_chunks_in,
        ctx.local_eou_sent,
        ctx.uplink_frames,
        ctx.gated_frames,
        ctx.noise_floor,
        ctx.stall_on,
        ctx.stall_hits,
        ctx.own_matter,
        ctx.idle_nudges,
        ctx.rotations,
        ctx.server_vad,
        ctx.barge_in.load(Ordering::Relaxed),
        ctx.barge_ins,
        ctx.backchannels,
        ctx.usage_prompt_tokens,
        ctx.usage_response_tokens,
        cached_tokens_text(ctx.usage_cached_tokens),
        ctx.session_start.elapsed().as_secs()
    );
    Ok(end_reason)
}

/// Cut the transcript back to `mark` (a text-only opening nobody heard);
/// returns what was removed.
fn truncate_transcript(transcript_out: &Option<Arc<std::sync::Mutex<String>>>, mark: usize) -> String {
    let Some(buf) = transcript_out else {
        return String::new();
    };
    let Ok(mut g) = buf.lock() else {
        return String::new();
    };
    if mark >= g.len() || !g.is_char_boundary(mark) {
        return String::new();
    }
    let dropped = g[mark..].trim().to_string();
    g.truncate(mark);
    dropped
}

/// Model audio in a server message (bytes at 24 kHz), counted without decoding it.
fn model_audio_bytes(v: &Value) -> u64 {
    ["/serverContent/modelTurn/parts", "/modelTurn/parts"]
        .iter()
        .filter_map(|p| v.pointer(p).and_then(Value::as_array))
        .flatten()
        .filter_map(|part| part.pointer("/inlineData/data").and_then(Value::as_str))
        .map(crate::heard::b64_len)
        .sum()
}

/// The AI's current reply stops playing now: how much of it was heard is
/// noted ([`crate::heard`]). `call_gone`: the call is over, so not even what
/// the phone still holds plays. False: no reply to cut, or it was cut already.
fn note_reply_cut(
    turn: &mut crate::heard::TurnHeard,
    play_head: &DownlinkPlayHead,
    phone_sr: u32,
    call_gone: bool,
) -> bool {
    let left = play_head.speech_left(phone_sr);
    // After a cut the phone drops its queue; what its player holds still plays.
    let left = if call_gone { left } else { left.saturating_sub(crate::AMBIENCE_PHONE_BUFFER) };
    let left_bytes = (left.as_millis() as u64).saturating_mul(u64::from(phone_sr.max(8_000)) * 2) / 1000;
    turn.cut(play_head.handed_total(), left_bytes.max(play_head.queued()), phone_sr)
}

/// A reply that was cut off keeps only the words heard ([`crate::heard`]); the
/// rest is kept apart for the call's record (shown greyed in the console).
fn settle_reply_cut(
    turn: &mut crate::heard::TurnHeard,
    transcript_out: &Option<Arc<std::sync::Mutex<String>>>,
    serial: &str,
    when: &str,
) {
    let Some((mark, share)) = turn.take() else {
        return;
    };
    let Some(buf) = transcript_out.as_ref() else {
        return;
    };
    let Some(cut) = buf.lock().ok().and_then(|mut g| crate::heard::cut_ai_words(&mut g, mark, share)) else {
        return;
    };
    info!(
        "Gemini Live AI words cut to what was heard serial={serial} heard_share={share:.2} dropped_chars={} at={when}",
        cut.unheard.chars().count()
    );
    if cut.marked {
        crate::live_text::note_unheard(serial, buf, cut.unheard);
    }
}

/// How long after a turn ended the model's words are still taken as that
/// turn's late tail (its speech-to-text can trail the audio).
const LATE_TRANSCRIPT_TAIL: Duration = Duration::from_millis(1500);

/// Returns where the AI's words of `v` start in the transcript (None: none).
fn append_transcriptions(v: &Value, transcript_out: &Option<Arc<std::sync::Mutex<String>>>) -> Option<usize> {
    let Some(buf) = transcript_out else {
        return None;
    };
    let mut pieces: Vec<String> = Vec::new();
    for (path, label) in [
        ("/serverContent/inputTranscription/text", "對方"),
        ("/serverContent/outputTranscription/text", "接聽"),
        // Alternate shapes
        ("/inputTranscription/text", "對方"),
        ("/outputTranscription/text", "接聽"),
    ] {
        let raw = v.pointer(path).and_then(|x| x.as_str());
        let piece = if label == "接聽" {
            raw.and_then(output_transcript_text)
        } else {
            raw.and_then(spaced_snippet)
        };
        if let Some(t) = piece {
            // The STT puts the break between two words at the end of one
            // fragment or the start of the next; kept as one space so the merged
            // line keeps word spaces (Korean, accented Latin): see join_fragment.
            // As heard: the owner's reading form is applied once the fragments
            // are joined into lines (merge_dialogue_fragments).
            pieces.push(format!("{label}：{t}"));
        }
    }
    if pieces.is_empty() {
        return None;
    }
    let mut ai_at = None;
    if let Ok(mut g) = buf.lock() {
        for p in pieces {
            if ai_at.is_none() && p.starts_with("接聽：") {
                ai_at = Some(g.len());
            }
            if let Some((label, t)) = p.split_once('：') {
                crate::said_at::piece(buf, label == "對方", t, g.is_empty());
                crate::live_feed::piece(buf, label == "對方", t);
            }
            if !g.is_empty() {
                g.push('\n');
            }
            g.push_str(&p);
        }
    }
    ai_at
}

/// [append_transcriptions], with the caller's words (`對方：`) put in at
/// `caller_before` (where the AI's current turn starts, moved on past them)
/// instead of at the end. None, or a turn that starts the transcript: at the end.
/// Returns where the AI's words of `v` start (None: none).
fn append_transcriptions_ordered(
    v: &Value,
    transcript_out: &Option<Arc<std::sync::Mutex<String>>>,
    caller_before: Option<&mut usize>,
) -> Option<usize> {
    let Some(at) = caller_before.filter(|at| **at > 0) else {
        return append_transcriptions(v, transcript_out);
    };
    let Some(buf) = transcript_out else {
        return None;
    };
    let (input, output) = extract_transcription_snippets(v);
    let mut ai_at = None;
    if let Ok(mut g) = buf.lock() {
        for t in &input {
            crate::said_at::piece(buf, true, t, false);
            crate::live_feed::piece(buf, true, t);
        }
        if *at <= g.len() && g.is_char_boundary(*at) {
            for t in &input {
                let line = format!("\n對方：{t}");
                g.insert_str(*at, &line);
                *at += line.len();
            }
        } else {
            for t in &input {
                g.push_str(&format!("\n對方：{t}"));
            }
        }
        for t in &output {
            if ai_at.is_none() {
                ai_at = Some(g.len());
            }
            crate::said_at::piece(buf, false, t, g.is_empty());
            crate::live_feed::piece(buf, false, t);
            if !g.is_empty() {
                g.push('\n');
            }
            g.push_str(&format!("接聽：{t}"));
        }
    }
    ai_at
}

/// The line is gone: the caller's audio still held goes to Gemini, then the end
/// of their turn (server VAD: the end of the audio stream; local VAD: the end
/// of their open activity), so the speech-to-text of their last words comes
/// without waiting for silence that never will. True when the end went.
async fn end_caller_audio<S>(sink: &mut S, held: &mut Vec<u8>, server_vad: bool, activity_open: bool) -> bool
where
    S: futures_util::Sink<WsMessage> + Unpin,
    S::Error: std::fmt::Display,
{
    if !server_vad && !activity_open {
        return false;
    }
    let deadline = tokio::time::Instant::now() + LAST_WORDS_SEND_TIMEOUT;
    if !held.is_empty() {
        let msg = json!({
            "realtimeInput": {
                "audio": {
                    "data": B64.encode(std::mem::take(held)),
                    "mimeType": "audio/pcm;rate=16000"
                }
            }
        });
        if send_text_before_deadline(sink, msg.to_string(), deadline, "gemini last words audio send").await.is_err() {
            return false;
        }
    }
    let end = if server_vad {
        json!({ "realtimeInput": { "audioStreamEnd": true } })
    } else {
        json!({ "realtimeInput": { "activityEnd": {} } })
    };
    send_text_before_deadline(sink, end.to_string(), deadline, "gemini last words end send").await.is_ok()
}

/// How long sending the caller's last audio and the end of their turn may take.
const LAST_WORDS_SEND_TIMEOUT: Duration = Duration::from_millis(300);

/// What reading on for the caller's last words found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LastWords {
    /// Pieces of their words written into the transcript.
    pieces: usize,
    /// Why the reading stopped: `quiet` (their words came, then no more),
    /// `turn_complete`, `cap` (`wait` was up) or `closed`.
    why: &'static str,
}

/// Reads the socket on (at most `wait`) after the line went, for the
/// speech-to-text of the caller's last words: only those are written into the
/// transcript. The model's audio, words and function calls are let go — nobody
/// hears them, and nothing is sent back. Ends early once their words came and
/// `quiet` passed with no more, or the turn completed after them.
async fn read_last_words<S, E>(
    stream: &mut S,
    transcript_out: &Option<Arc<std::sync::Mutex<String>>>,
    wait: Duration,
    quiet: Duration,
) -> LastWords
where
    S: futures_util::Stream<Item = Result<WsMessage, E>> + Unpin,
{
    let cap = tokio::time::Instant::now() + wait;
    let mut until = cap;
    let mut pieces = 0;
    loop {
        let msg = match tokio::time::timeout_at(until, stream.next()).await {
            Err(_) => return LastWords { pieces, why: if until < cap { "quiet" } else { "cap" } },
            Ok(Some(Ok(m))) => m,
            Ok(_) => return LastWords { pieces, why: "closed" },
        };
        if matches!(msg, WsMessage::Close(_)) {
            return LastWords { pieces, why: "closed" };
        }
        let Some(v) = text_from_ws(msg).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            continue;
        };
        if v.get("error").is_some() {
            return LastWords { pieces, why: "closed" };
        }
        for path in ["/serverContent/inputTranscription/text", "/inputTranscription/text"] {
            let Some(text) = v.pointer(path).and_then(Value::as_str) else {
                continue;
            };
            if spaced_snippet(text).is_none() {
                continue;
            }
            append_transcriptions(&json!({ "serverContent": { "inputTranscription": { "text": text } } }), transcript_out);
            pieces += 1;
            until = (tokio::time::Instant::now() + quiet).min(cap);
        }
        if pieces > 0 && v.pointer("/serverContent/turnComplete").and_then(Value::as_bool) == Some(true) {
            return LastWords { pieces, why: "turn_complete" };
        }
    }
}

#[cfg(test)]
pub(crate) mod replay_tests;

/// Locks the opening text for an answer, a call-back and an errand.
/// Expected strings are written here, not read back from the prompt book.
#[cfg(test)]
mod kick_golden_tests {
    use super::*;
    use crate::locale::Lang;

    const ZH_TW_ANSWER: &str = "【系統指令·不是對方說的話】電話剛接起來。像平常接電話一樣只說一句很短的開頭，例如「喂？」或「喂，你好。」，說完就停，等對方開口。不要自我介紹，不要問有什麼事，不要說再見。";
    const ZH_CN_ANSWER: &str = "【系统指令·不是对方说的话】电话刚接起来。像平常接电话一样只说一句很短的开头，例如“喂？”或“喂，你好。”，说完就停，等对方开口。不要自我介绍，不要问有什么事，不要说再见。";
    const CALLBACK: &str = "[System note, not said by the other person] They have picked up and spoken (their words did not reach you). Start the call now as your instructions say: who is calling and why, the answer, then one goodbye — all of it, once.";
    const ERRAND: &str = "[System note, not said by the other person] You placed this call and it is connected: someone has picked up and spoken. If it is a person, start as your instructions say: greet them in the language your instructions name, say who is calling, why, and for which day and time if the task has them, all in one go; if you already began, do not start over, say what is still unsaid. If it is a recording, a voice menu or music, stay silent.";

    fn en_answer(hello: &str) -> String {
        format!(
            "[System instruction — not something the caller said] The call has just been picked up. Say one very short opening the way people answer the phone, such as \"{hello}\", then stop and wait for the caller. Do not introduce yourself, do not ask what the call is about, do not say goodbye."
        )
    }

    fn zh_local(lang: &str, hello: &str, again: &str) -> String {
        format!(
            "【系統指令·不是對方說的話】電話剛接起來：開場這一句改用{lang}，不照【接起來】寫的開頭。像平常接電話一樣只說一句很短的開頭，例如「{hello}」，說完就停，等對方開口。對方只回喂或聽起來不確定，就用{lang}再說一次，例如「{again}」。之後就用{lang}講；對方整句清楚地講中文，就改用中文；其他語言照【對方講別的語言】那段和系統提示換，只回一兩個字、打招呼或聽不清楚都不算。不要自我介紹，不要問有什麼事，不要說再見。"
        )
    }

    fn turn_text(payload: &str) -> String {
        let v: Value = serde_json::from_str(payload).unwrap();
        v.pointer("/clientContent/turns/0/parts/0/text")
            .and_then(Value::as_str)
            .unwrap()
            .to_string()
    }

    fn answer(lang: Lang) -> String {
        persona_kick_text(lang, false, None, None, false, None, lang)
    }

    #[test]
    fn kick_golden() {
        let answers = [
            (Lang::ZhTw, ZH_TW_ANSWER.to_string()),
            (Lang::ZhCn, ZH_CN_ANSWER.to_string()),
            (Lang::En, en_answer("Hello?")),
            (Lang::Ja, en_answer("もしもし？")),
            (Lang::Ko, en_answer("여보세요?")),
            (Lang::Es, en_answer("¿Sí? ¿Diga?")),
            (Lang::Fr, en_answer("Allô ?")),
            (Lang::De, en_answer("Hallo?")),
            (Lang::Pt, en_answer("Alô?")),
        ];
        for (lang, expect) in answers {
            assert_eq!(answer(lang), expect, "{lang:?} answer");
            assert_eq!(turn_text(&callback_kick_client_content()), CALLBACK, "{lang:?} callback");
            assert_eq!(turn_text(&crate::errands::kick_client_content()), ERRAND, "{lang:?} errand");
        }
        let local = [
            ("it", "義大利文", "Pronto?", "Pronto, mi sente?"),
            ("th", "泰文", "ฮัลโหล", "ฮัลโหล ได้ยินไหม"),
            ("vn", "越南文", "A lô?", "A lô, nghe rõ không?"),
        ];
        for (country, name, hello, again) in local {
            let h = crate::prompts::local_hello(country).unwrap_or_else(|| panic!("no local hello {country}"));
            assert_eq!((h.name_tw.as_str(), h.hello.as_str(), h.hello_again.as_str()), (name, hello, again), "{country}");
            let got = persona_kick_text(Lang::ZhTw, false, None, Some(&h), false, None, Lang::ZhTw);
            assert_eq!(got, zh_local(name, hello, again), "{country} answer");
            assert_eq!(turn_text(&callback_kick_client_content()), CALLBACK, "{country} callback");
            assert_eq!(turn_text(&crate::errands::kick_client_content()), ERRAND, "{country} errand");
        }
        let yue = crate::prompts::cantonese_hello();
        assert_eq!(
            (yue.name_tw.as_str(), yue.hello.as_str(), yue.hello_again.as_str()),
            ("粵語（香港）", "喂，你好", "喂？聽唔聽到？")
        );
        let got = persona_kick_text(Lang::ZhTw, false, None, Some(&yue), false, None, Lang::ZhTw);
        assert_eq!(got, zh_local("粵語（香港）", "喂，你好", "喂？聽唔聽到？"), "cantonese answer");
        assert_eq!(turn_text(&callback_kick_client_content()), CALLBACK, "cantonese callback");
        assert_eq!(turn_text(&crate::errands::kick_client_content()), ERRAND, "cantonese errand");
    }
}

/// Locks Live tool setup and tool answers. System text is the fixed `"sys"`;
/// expected JSON is written here, not stored as a prompt file.
#[cfg(test)]
mod setup_tools_golden_tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Incoming,
        Callback,
        ErrandAssistant,
        ErrandOwner,
    }

    impl Kind {
        fn errand(self) -> Option<bool> {
            match self {
                Kind::ErrandAssistant => Some(false),
                Kind::ErrandOwner => Some(true),
                Kind::Incoming | Kind::Callback => None,
            }
        }

        fn incoming(self) -> bool {
            matches!(self, Kind::Incoming)
        }
    }

    fn shell(id: &str, name: &str, response: Value, scheduling: Option<&str>) -> Value {
        let mut item = json!({ "id": id, "name": name, "response": response });
        if let Some(s) = scheduling {
            item["scheduling"] = json!(s);
        }
        json!({ "toolResponse": { "functionResponses": [item] } })
    }

    fn pair(name: &str, behavior: Option<&str>) -> (String, Option<String>) {
        (name.to_string(), behavior.map(str::to_string))
    }

    fn pairs(setup: &Value) -> Vec<(String, Option<String>)> {
        setup
            .pointer("/setup/tools/0/functionDeclarations")
            .and_then(Value::as_array)
            .map(|fns| {
                fns.iter()
                    .map(|f| {
                        (
                            f["name"].as_str().unwrap_or("").to_string(),
                            f.get("behavior").and_then(Value::as_str).map(str::to_string),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What the session's tool assembly must declare. Errand replaces the rest.
    /// Order is check_availability, propose_appointment, end_call.
    fn expect_pairs(appts: bool, end_call: bool, errand: Option<bool>, nb: bool, eb: bool) -> Vec<(String, Option<String>)> {
        let wait = |non_blocking: bool| {
            if non_blocking {
                Some("NON_BLOCKING")
            } else if eb {
                Some("BLOCKING")
            } else {
                None
            }
        };
        if errand.is_some() {
            let behavior = eb.then_some("BLOCKING");
            return vec![pair("ask_owner", behavior), pair("check_proposal", behavior)];
        }
        let mut out = Vec::new();
        if appts {
            out.push(pair("check_availability", if eb { Some("BLOCKING") } else { None }));
            out.push(pair("propose_appointment", wait(nb)));
        }
        if end_call {
            out.push(pair("end_call", wait(nb)));
        }
        out
    }

    /// Tools value from the declaration functions, not from the setup assemblers.
    fn expected_tools(appts: bool, end_call: bool, errand: Option<bool>, nb: bool, eb: bool) -> Option<Value> {
        if let Some(as_owner) = errand {
            return Some(crate::errands::universal_tool_declarations(eb, as_owner));
        }
        if appts {
            let mut tools = crate::appointments::tool_declarations(nb, eb);
            if end_call {
                tools[0]["functionDeclarations"]
                    .as_array_mut()
                    .expect("functionDeclarations")
                    .push(crate::end_call::declaration(nb, eb));
            }
            return Some(tools);
        }
        if end_call {
            return Some(json!([{ "functionDeclarations": [crate::end_call::declaration(nb, eb)] }]));
        }
        None
    }

    fn apply(setup: &mut Value, appts: bool, end_call: bool, errand: Option<bool>, nb: bool, eb: bool) {
        with_appointment_tools(setup, appts, nb, eb);
        if end_call {
            crate::end_call::add_to_setup(setup, nb, eb);
        }
        if let Some(owner) = errand {
            with_errand_tools(setup, eb, owner);
        }
    }

    fn base(server_vad: bool, cantonese: bool) -> Value {
        json!({
            "setup": {
                "model": "models/other-thinking",
                "generationConfig": { "responseModalities": ["AUDIO"] },
                "systemInstruction": { "parts": [{ "text": "sys" }] },
                "inputAudioTranscription": with_cantonese_stt(json!({ "languageCodes": ["en-US"] }), cantonese),
                "outputAudioTranscription": with_cantonese_stt(json!({ "languageCodes": ["en-US"] }), cantonese),
                "realtimeInputConfig": realtime_input_config(server_vad, SERVER_VAD_SILENCE_MS)
            }
        })
    }

    fn assert_vad_stt(setup: &Value, server_vad: bool, cantonese: bool) {
        let detection = if server_vad {
            json!({ "disabled": false, "silenceDurationMs": 700 })
        } else {
            json!({ "disabled": true })
        };
        assert_eq!(
            setup.pointer("/setup/realtimeInputConfig/automaticActivityDetection"),
            Some(&detection)
        );
        assert_eq!(
            setup.pointer("/setup/realtimeInputConfig/activityHandling"),
            Some(&json!("START_OF_ACTIVITY_INTERRUPTS"))
        );
        assert_eq!(
            setup.pointer("/setup/realtimeInputConfig/turnCoverage"),
            Some(&json!("TURN_INCLUDES_ONLY_ACTIVITY"))
        );
        let codes = if cantonese {
            json!(["yue-HK", "en-US"])
        } else {
            json!(["en-US"])
        };
        assert_eq!(setup.pointer("/setup/inputAudioTranscription/languageCodes"), Some(&codes));
        assert_eq!(setup.pointer("/setup/outputAudioTranscription/languageCodes"), Some(&codes));
        assert_eq!(setup.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
    }

    fn assert_assembled(appts: bool, end_call: bool, errand: Option<bool>, nb: bool, eb: bool, vad: bool, yue: bool) {
        let before = base(vad, yue);
        assert_vad_stt(&before, vad, yue);
        let mut setup = before.clone();
        apply(&mut setup, appts, end_call, errand, nb, eb);
        assert_eq!(setup.pointer("/setup/systemInstruction"), before.pointer("/setup/systemInstruction"));
        assert_eq!(setup.pointer("/setup/generationConfig"), before.pointer("/setup/generationConfig"));
        assert_eq!(setup.pointer("/setup/realtimeInputConfig"), before.pointer("/setup/realtimeInputConfig"));
        assert_eq!(setup.pointer("/setup/inputAudioTranscription"), before.pointer("/setup/inputAudioTranscription"));
        assert_eq!(setup.pointer("/setup/outputAudioTranscription"), before.pointer("/setup/outputAudioTranscription"));
        assert_eq!(setup.pointer("/setup/model"), before.pointer("/setup/model"));
        assert_eq!(setup.pointer("/setup/tools"), expected_tools(appts, end_call, errand, nb, eb).as_ref());
        assert_eq!(pairs(&setup), expect_pairs(appts, end_call, errand, nb, eb));
        let stalled = stall_session_setup(&setup, "sys", "other-thinking", "high");
        assert!(stalled.pointer("/setup/tools").is_none());
        assert_eq!(stalled.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        assert_eq!(
            stalled.pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"),
            Some(&json!("high"))
        );
        assert_eq!(stalled.pointer("/setup/model"), Some(&json!("models/other-thinking")));
        if vad {
            assert_eq!(
                stalled.pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs"),
                Some(&json!(950))
            );
        } else {
            assert!(
                stalled
                    .pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs")
                    .is_none()
            );
        }
    }

    fn retry_steps(mut nb: bool, end_call: bool) -> Vec<(bool, bool)> {
        let mut steps = vec![(nb, end_call)];
        if nb {
            nb = false;
            steps.push((nb, end_call));
        }
        if end_call {
            steps.push((false, false));
        }
        steps
    }

    fn assert_response_shells() {
        let ending = json!({ "status": "ending" });
        for nb in [false, true] {
            assert_eq!(
                crate::end_call::response("fc-1", Ok(()), nb, true),
                shell("fc-1", "end_call", ending.clone(), Some("SILENT"))
            );
        }
        assert_eq!(
            crate::end_call::response("fc-1", Ok(()), false, false),
            shell("fc-1", "end_call", ending.clone(), None)
        );
        assert_eq!(
            crate::end_call::response("fc-1", Ok(()), true, false),
            shell("fc-1", "end_call", ending, Some("WHEN_IDLE"))
        );
        for refusal in [
            crate::end_call::Refusal::Stalling,
            crate::end_call::Refusal::TooEarly,
            crate::end_call::Refusal::UnansweredQuestion,
        ] {
            for nb in [false, true] {
                for spoke in [false, true] {
                    let got = crate::end_call::response("fc-2", Err(refusal), nb, spoke);
                    let item = &got["toolResponse"]["functionResponses"][0];
                    assert_eq!(item["scheduling"], "WHEN_IDLE");
                    assert_eq!(item["response"]["status"], "not_ended");
                    assert_eq!(item["response"]["reason"], refusal.as_str());
                    assert!(item["response"].get("scheduling").is_none());
                    let response = item["response"].clone();
                    assert_eq!(got, shell("fc-2", "end_call", response, Some("WHEN_IDLE")));
                }
            }
        }
        let free = json!({ "free": true });
        for blocking in [false, true] {
            for spoke in [false, true] {
                assert_eq!(
                    crate::appointments::tool_response("fc-1", crate::appointments::CHECK, free.clone(), blocking, spoke),
                    shell("fc-1", "check_availability", free.clone(), None)
                );
            }
        }
        let kept = json!({ "status": "pending_owner_confirmation" });
        let err = json!({ "error": "bad_weekday" });
        for spoke in [false, true] {
            for blocking in [false, true] {
                assert_eq!(
                    crate::appointments::tool_response("fc-2", crate::appointments::PROPOSE, err.clone(), blocking, spoke),
                    shell("fc-2", "propose_appointment", err.clone(), Some("WHEN_IDLE"))
                );
            }
        }
        assert_eq!(
            crate::appointments::tool_response("fc-2", crate::appointments::PROPOSE, kept.clone(), true, true),
            shell("fc-2", "propose_appointment", kept.clone(), Some("SILENT"))
        );
        assert_eq!(
            crate::appointments::tool_response("fc-2", crate::appointments::PROPOSE, kept.clone(), false, true),
            shell("fc-2", "propose_appointment", kept.clone(), Some("SILENT"))
        );
        assert_eq!(
            crate::appointments::tool_response("fc-2", crate::appointments::PROPOSE, kept.clone(), true, false),
            shell("fc-2", "propose_appointment", kept.clone(), None)
        );
        assert_eq!(
            crate::appointments::tool_response("fc-2", crate::appointments::PROPOSE, kept.clone(), false, false),
            shell("fc-2", "propose_appointment", kept, Some("WHEN_IDLE"))
        );
        let sent = json!({ "sent": true });
        assert_eq!(
            crate::errands::ask_response("fc-3", sent.clone(), true),
            shell("fc-3", "ask_owner", sent.clone(), None)
        );
        assert_eq!(
            crate::errands::ask_response("fc-3", sent, false),
            shell("fc-3", "ask_owner", json!({ "sent": true }), Some("WHEN_IDLE"))
        );
    }

    fn assert_literal_retries() {
        let explicit = [
            (
                true,
                true,
                vec![
                    pair("check_availability", Some("BLOCKING")),
                    pair("propose_appointment", Some("NON_BLOCKING")),
                    pair("end_call", Some("NON_BLOCKING")),
                ],
            ),
            (
                false,
                true,
                vec![
                    pair("check_availability", Some("BLOCKING")),
                    pair("propose_appointment", Some("BLOCKING")),
                    pair("end_call", Some("BLOCKING")),
                ],
            ),
            (
                false,
                false,
                vec![
                    pair("check_availability", Some("BLOCKING")),
                    pair("propose_appointment", Some("BLOCKING")),
                ],
            ),
        ];
        for (nb, end_call, expect) in explicit {
            let mut setup = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
            apply(&mut setup, true, end_call, None, nb, true);
            assert_eq!(pairs(&setup), expect);
            assert_eq!(setup.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        }
        let plain = [
            (
                true,
                true,
                vec![
                    pair("check_availability", None),
                    pair("propose_appointment", Some("NON_BLOCKING")),
                    pair("end_call", Some("NON_BLOCKING")),
                ],
            ),
            (
                false,
                true,
                vec![
                    pair("check_availability", None),
                    pair("propose_appointment", None),
                    pair("end_call", None),
                ],
            ),
            (false, false, vec![pair("check_availability", None), pair("propose_appointment", None)]),
        ];
        for (nb, end_call, expect) in plain {
            let mut setup = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
            apply(&mut setup, true, end_call, None, nb, false);
            assert_eq!(pairs(&setup), expect);
        }
        let mut only = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
        apply(&mut only, false, true, None, true, true);
        assert_eq!(pairs(&only), vec![pair("end_call", Some("NON_BLOCKING"))]);
        apply(&mut only, false, true, None, false, true);
        assert_eq!(pairs(&only), vec![pair("end_call", Some("BLOCKING"))]);
        apply(&mut only, false, false, None, false, true);
        assert!(only.pointer("/setup/tools").is_none());
        for owner in [false, true] {
            let mut errand = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
            apply(&mut errand, true, true, Some(owner), true, false);
            assert_eq!(pairs(&errand), vec![pair("ask_owner", None), pair("check_proposal", None)]);
            apply(&mut errand, false, false, Some(owner), false, true);
            assert_eq!(pairs(&errand), vec![pair("ask_owner", Some("BLOCKING")), pair("check_proposal", Some("BLOCKING"))]);
        }
    }

    fn assert_add_to_setup_edges() {
        let mut twice = json!({ "setup": { "model": "m", "systemInstruction": { "parts": [{ "text": "sys" }] } } });
        crate::end_call::add_to_setup(&mut twice, true, true);
        crate::end_call::add_to_setup(&mut twice, false, true);
        assert_eq!(pairs(&twice), vec![pair("end_call", Some("BLOCKING"))]);
        let mut not_array = json!({ "setup": { "tools": "nope", "systemInstruction": { "parts": [{ "text": "sys" }] } } });
        crate::end_call::add_to_setup(&mut not_array, false, false);
        assert_eq!(pairs(&not_array), vec![pair("end_call", None)]);
        let mut extra = json!({
            "setup": {
                "tools": [{ "other": 1 }],
                "systemInstruction": { "parts": [{ "text": "sys" }] }
            }
        });
        crate::end_call::add_to_setup(&mut extra, true, false);
        assert_eq!(extra["setup"]["tools"].as_array().expect("tools").len(), 2);
        assert_eq!(extra["setup"]["tools"][0]["other"], 1);
        assert_eq!(extra["setup"]["tools"][1]["functionDeclarations"][0]["name"], "end_call");
        assert_eq!(extra["setup"]["tools"][1]["functionDeclarations"][0]["behavior"], "NON_BLOCKING");
        let mut ask = json!({
            "setup": { "tools": [{ "functionDeclarations": [{ "name": "ask_owner" }] }] }
        });
        crate::end_call::add_to_setup(&mut ask, false, true);
        assert_eq!(pairs(&ask), vec![pair("ask_owner", None), pair("end_call", Some("BLOCKING"))]);
    }

    fn assert_stall_literals() {
        let with_tools = |vad: bool| {
            json!({
                "setup": {
                    "model": "models/other-thinking",
                    "generationConfig": {
                        "responseModalities": ["AUDIO"],
                        "thinkingConfig": { "thinkingLevel": "low" }
                    },
                    "systemInstruction": { "parts": [{ "text": "sys" }] },
                    "tools": [{ "functionDeclarations": [{ "name": "end_call" }] }],
                    "realtimeInputConfig": realtime_input_config(vad, SERVER_VAD_SILENCE_MS)
                }
            })
        };
        let kept = stall_session_setup(&with_tools(true), "", " ", "high");
        assert!(kept.pointer("/setup/tools").is_none());
        assert_eq!(kept.pointer("/setup/model"), Some(&json!("models/other-thinking")));
        assert_eq!(kept.pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"), Some(&json!("low")));
        assert_eq!(kept.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        assert_eq!(
            kept.pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs"),
            Some(&json!(950))
        );
        let cleared = stall_session_setup(&with_tools(false), "sys", "gemini-4-live", "high");
        assert_eq!(cleared.pointer("/setup/model"), Some(&json!("models/gemini-4-live")));
        assert!(cleared.pointer("/setup/generationConfig/thinkingConfig").is_none());
        assert!(cleared.pointer("/setup/tools").is_none());
        assert_eq!(cleared.pointer("/setup/generationConfig/responseModalities/0"), Some(&json!("AUDIO")));
        assert!(
            cleared
                .pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs")
                .is_none()
        );
        let high = stall_session_setup(&with_tools(true), "sys", "other-thinking", "high");
        assert_eq!(high, json!({
            "setup": {
                "model": "models/other-thinking",
                "generationConfig": {
                    "responseModalities": ["AUDIO"],
                    "thinkingConfig": { "thinkingLevel": "high" }
                },
                "systemInstruction": { "parts": [{ "text": "sys" }] },
                "realtimeInputConfig": {
                    "automaticActivityDetection": { "disabled": false, "silenceDurationMs": 950 },
                    "activityHandling": "START_OF_ACTIVITY_INTERRUPTS",
                    "turnCoverage": "TURN_INCLUDES_ONLY_ACTIVITY"
                }
            }
        }));
        assert_eq!(
            stall_session_setup(&with_tools(true), "sys", "other-thinking", "medium")
                .pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"),
            Some(&json!("medium"))
        );
        assert_eq!(
            stall_session_setup(&with_tools(true), "sys", "other-thinking", "LOW")
                .pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"),
            Some(&json!("low"))
        );
        assert_eq!(
            stall_session_setup(&with_tools(true), "sys", "models/gemini-4-live", "low")
                .pointer("/setup/model"),
            Some(&json!("models/gemini-4-live"))
        );
        assert!(
            stall_session_setup(&with_tools(true), "sys", "other-plain", "high")
                .pointer("/setup/generationConfig/thinkingConfig")
                .is_none()
        );
        let bare = json!({
            "setup": {
                "model": "models/other-thinking",
                "systemInstruction": { "parts": [{ "text": "sys" }] }
            }
        });
        let bare_out = stall_session_setup(&bare, "sys", "other-thinking", "high");
        assert!(bare_out.pointer("/setup/generationConfig").is_none());
        assert_eq!(bare_out.pointer("/setup/model"), Some(&json!("models/other-thinking")));
        assert!(bare_out.pointer("/setup/tools").is_none());
        assert_eq!(bare_out.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
    }

    /// end_call is appended to the appointment declarations `with_appointment_tools`
    /// already produced. Those objects stay byte-for-byte, including when the
    /// end_call flags differ from the appointment flags.
    fn assert_end_call_appended_onto_appointment_tools() {
        for appt_nb in [false, true] {
            for appt_eb in [false, true] {
                for end_nb in [false, true] {
                    for end_eb in [false, true] {
                        let mut setup = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
                        with_appointment_tools(&mut setup, true, appt_nb, appt_eb);
                        let before = setup.pointer("/setup/tools").expect("appointment tools").clone();
                        crate::end_call::add_to_setup(&mut setup, end_nb, end_eb);
                        let after = setup.pointer("/setup/tools").expect("tools");
                        let before_fns = before[0]["functionDeclarations"].as_array().expect("before");
                        let after_fns = after[0]["functionDeclarations"].as_array().expect("after");
                        assert_eq!(after_fns.len(), before_fns.len() + 1);
                        assert_eq!(&after_fns[..before_fns.len()], before_fns.as_slice());
                        assert_eq!(after_fns.last().expect("end_call"), &crate::end_call::declaration(end_nb, end_eb));
                        assert_eq!(setup.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
                    }
                }
            }
        }
    }

    /// Stall, release and the refusal retry, each from the official function,
    /// on the setup this combination already built. persona, VAD and Cantonese
    /// are independent arguments.
    #[allow(clippy::too_many_arguments)]
    fn stall_release_retry(
        setup: &Value,
        persona: bool,
        kind: Kind,
        appointments: bool,
        end_call: bool,
        nb: bool,
        eb: bool,
        vad: bool,
        yue: bool,
        appt: Option<&crate::appointments::ApptSession>,
    ) {
        let codes = if yue { json!(["yue-HK", "en-US"]) } else { json!(["en-US"]) };
        assert_eq!(setup.pointer("/setup/inputAudioTranscription/languageCodes"), Some(&codes));
        assert_eq!(setup.pointer("/setup/outputAudioTranscription/languageCodes"), Some(&codes));
        assert_eq!(setup.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        let stall_model = if persona { "other-thinking" } else { LIVE4_MODEL };
        let stalled = stall_session_setup(setup, "sys", stall_model, "high");
        assert!(stalled.pointer("/setup/tools").is_none());
        assert_eq!(stalled.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        assert_eq!(stalled.pointer("/setup/inputAudioTranscription/languageCodes"), Some(&codes));
        if persona {
            assert_eq!(stalled.pointer("/setup/model"), Some(&json!("models/other-thinking")));
            assert_eq!(
                stalled.pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"),
                Some(&json!("high"))
            );
        } else {
            assert_eq!(stalled.pointer("/setup/model"), Some(&json!(format!("models/{LIVE4_MODEL}"))));
            assert!(stalled.pointer("/setup/generationConfig/thinkingConfig").is_none());
        }
        if vad {
            assert_eq!(
                stalled.pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs"),
                Some(&json!(950))
            );
        } else {
            assert!(
                stalled
                    .pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs")
                    .is_none()
            );
        }
        let now = chrono::Local::now();
        assert_eq!(release_rotation(false, setup, "sys", appt, now, false, nb, eb), (None, false));
        let (back, need) = release_rotation(true, setup, "sys", appt, now, false, nb, eb);
        assert!(need);
        let back = back.expect("rotate back");
        assert_eq!(back.pointer("/setup/generationConfig"), setup.pointer("/setup/generationConfig"));
        assert_eq!(back.pointer("/setup/realtimeInputConfig"), setup.pointer("/setup/realtimeInputConfig"));
        assert_eq!(back.pointer("/setup/model"), setup.pointer("/setup/model"));
        assert_eq!(back.pointer("/setup/inputAudioTranscription"), setup.pointer("/setup/inputAudioTranscription"));
        assert_eq!(back.pointer("/setup/tools"), expected_tools(appointments, false, None, nb, eb).as_ref());
        let mut restored = back;
        if end_call {
            crate::end_call::add_to_setup(&mut restored, nb, eb);
        }
        assert_eq!(restored.pointer("/setup/tools"), expected_tools(appointments, end_call, None, nb, eb).as_ref());
        if appointments {
            let (full, need) = release_rotation(true, setup, "sys", appt, now, true, nb, eb);
            assert!(need);
            let full = full.expect("full note");
            let text = full.pointer("/setup/systemInstruction/parts/0/text").and_then(Value::as_str).unwrap_or("");
            assert!(text.starts_with("sys\n\n[Appointments"), "appointment note keeps the fixed system prefix");
        }
        for (step_nb, step_end) in retry_steps(nb, end_call) {
            let mut retried = setup.clone();
            if let Some(obj) = retried.pointer_mut("/setup").and_then(Value::as_object_mut) {
                obj.remove("tools");
            }
            with_appointment_tools(&mut retried, appointments, step_nb, eb);
            if step_end {
                crate::end_call::add_to_setup(&mut retried, step_nb, eb);
            }
            if let Some(owner) = kind.errand() {
                with_errand_tools(&mut retried, eb, owner);
            }
            assert_eq!(pairs(&retried), expect_pairs(appointments, step_end, kind.errand(), step_nb, eb));
            assert_eq!(retried.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
            assert_eq!(retried.pointer("/setup/realtimeInputConfig"), setup.pointer("/setup/realtimeInputConfig"));
            assert_eq!(retried.pointer("/setup/inputAudioTranscription/languageCodes"), Some(&codes));
        }
    }

    #[test]
    fn setup_tools_golden() {
        assert_response_shells();
        assert_literal_retries();
        assert_add_to_setup_edges();
        assert_end_call_appended_onto_appointment_tools();
        assert_stall_literals();
        let kinds = [Kind::Incoming, Kind::Callback, Kind::ErrandAssistant, Kind::ErrandOwner];
        let appt = {
            let mut rt = crate::settings_store::RuntimeSettings::from_base(&crate::config::Settings::from_env());
            rt.appointment_mode = "confirm".into();
            crate::appointments::ApptSession::for_call(&rt, "555-0100").expect("fixture caller")
        };
        for persona in [false, true] {
            for kind in kinds {
                for appointments in [false, true] {
                    for end_call in [false, true] {
                        for nb in [false, true] {
                            for eb in [false, true] {
                                for vad in [false, true] {
                                    for yue in [false, true] {
                                        assert_assembled(appointments, end_call, kind.errand(), nb, eb, vad, yue);
                                        let mut setup = base(vad, yue);
                                        apply(&mut setup, appointments, end_call, kind.errand(), nb, eb);
                                        stall_release_retry(
                                            &setup,
                                            persona,
                                            kind,
                                            appointments,
                                            end_call,
                                            nb,
                                            eb,
                                            vad,
                                            yue,
                                            if appointments { Some(&appt) } else { None },
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        for persona in [false, true] {
            for kind in kinds {
                for appointments in [false, true] {
                    for eb in [false, true] {
                        for nb_refused in [false, true] {
                            for ec_refused in [false, true] {
                                for vad in [false, true] {
                                    for yue in [false, true] {
                                        let end_call = persona && kind.incoming() && !ec_refused;
                                        let nb = (appointments || end_call) && !nb_refused;
                                        let mut setup = base(vad, yue);
                                        apply(&mut setup, appointments, end_call, kind.errand(), nb, eb);
                                        stall_release_retry(
                                            &setup,
                                            persona,
                                            kind,
                                            appointments,
                                            end_call,
                                            nb,
                                            eb,
                                            vad,
                                            yue,
                                            if appointments { Some(&appt) } else { None },
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "gemini_live/tests.rs"]
mod tests;

/// Returns phone-rate PCM bytes forwarded (0 if no model audio).
/// Debugging only: `GEMINI_DEBUG_RAW=N` logs the shape of the first N server messages
/// of every session (audio / long strings elided).
fn debug_raw_budget() -> u32 {
    std::env::var("GEMINI_DEBUG_RAW")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn redact_long_strings(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() > 120 => Value::String(format!("<{} chars>", s.len())),
        Value::Array(a) => Value::Array(a.iter().map(redact_long_strings).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), redact_long_strings(x)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Server message carries model audio (any part with `inlineData`).
fn server_msg_has_audio(v: &Value) -> bool {
    ["/serverContent/modelTurn/parts", "/modelTurn/parts"].iter().any(|p| {
        v.pointer(p)
            .and_then(|x| x.as_array())
            .is_some_and(|parts| parts.iter().any(|part| part.pointer("/inlineData/data").is_some()))
    })
}

fn handle_server_msg(v: &Value, phone_sr: u32, on_downlink: &mut impl FnMut(Vec<u8>)) -> u64 {
    let mut bytes = 0u64;
    if let Some(parts) = v
        .pointer("/serverContent/modelTurn/parts")
        .and_then(|p| p.as_array())
    {
        for part in parts {
            if let Some(data_b64) = part.pointer("/inlineData/data").and_then(|x| x.as_str()) {
                if let Ok(raw) = B64.decode(data_b64) {
                    let out = if phone_sr == 24_000 {
                        raw
                    } else {
                        resample_s16le_mono_pub(&raw, 24_000, phone_sr.max(8000))
                    };
                    if !out.is_empty() {
                        let boosted = boost_downlink_for_phone(&out);
                        bytes = bytes.saturating_add(boosted.len() as u64);
                        on_downlink(boosted);
                    }
                }
            }
        }
    }
    if let Some(parts) = v.pointer("/modelTurn/parts").and_then(|p| p.as_array()) {
        for part in parts {
            if let Some(data_b64) = part.pointer("/inlineData/data").and_then(|x| x.as_str()) {
                if let Ok(raw) = B64.decode(data_b64) {
                    let out = resample_s16le_mono_pub(&raw, 24_000, phone_sr.max(8000));
                    if !out.is_empty() {
                        let boosted = boost_downlink_for_phone(&out);
                        bytes = bytes.saturating_add(boosted.len() as u64);
                        on_downlink(boosted);
                    }
                }
            }
        }
    }
    bytes
}

/// 2026-11-17 acceptance run (9832627): Italian, Russian, Indonesian, Filipino and
/// Indian couriers on their own SIMs heard 「喂，你好」 first.
#[cfg(test)]
#[path = "gemini_live/local_hello_opening.rs"]
mod local_hello_opening;

/// Every country of the data pack: a call on a SIM of it opens in a language of
/// that country, of the caller's country or the setting's, never a third one, and
/// only in a Gemini Live language. (A French SIM's 「Allô ?」 and a Vietnamese
/// SIM's 「A lô?」 were once reported as Spanish "¿Aló?": that was the caller
/// bot's speech-to-text of a short greeting, the openings were right.)
#[cfg(test)]
#[path = "gemini_live/opening_language_by_country.rs"]
mod opening_language_by_country;

/// The AI's own goodbye in the languages the shipped translations carry: the
/// farewells of their call speech, once their examples pass.
#[cfg(test)]
#[path = "gemini_live/translated_ai_goodbyes.rs"]
mod translated_ai_goodbyes;

#[cfg(test)]
#[path = "gemini_live/caller_turn_break.rs"]
mod caller_turn_break;

#[cfg(test)]
#[path = "gemini_live/caller_turn_break_review.rs"]
mod caller_turn_break_review;

#[cfg(test)]
#[path = "gemini_live/review_probe_tests.rs"]
mod review_probe_tests;

/// The languages a call is held in, from its plan and prompt (lang_lock).
#[cfg(test)]
#[path = "gemini_live/call_language_tests.rs"]
mod call_language_tests;

#[cfg(test)]
#[path = "gemini_live/caller_goodbye_tests.rs"]
mod caller_goodbye_tests;

#[cfg(test)]
#[path = "gemini_live/call_words_langs.rs"]
mod call_words_langs;

#[cfg(test)]
#[path = "gemini_live/scam_ask_tests.rs"]
mod scam_ask_tests;
#[cfg(test)]
mod usage_tests {
    #[test]
    fn faq_cached_tokens_are_logged_only_when_the_server_says() {
        let mut sum = None;
        super::add_cached_tokens(&mut sum, &serde_json::json!({"promptTokenCount": 9}));
        assert_eq!((sum, super::cached_tokens_text(sum).as_str()), (None, ""));
        super::add_cached_tokens(&mut sum, &serde_json::json!({"cachedContentTokenCount": 4}));
        super::add_cached_tokens(&mut sum, &serde_json::json!({"cachedContentTokenCount": 0}));
        assert_eq!(super::cached_tokens_text(sum), " tokens_cached=4");
    }
}
#[cfg(test)]
#[path = "gemini_live/scam_guard_tests.rs"]
mod scam_guard_tests;

#[cfg(test)]
#[path = "gemini_live/words_pack.rs"]
mod words_pack;
#[cfg(test)] mod lang_matrix_tests;

/// "Tell the AI" on a call that came in: when a note goes, and in what order.
#[cfg(test)]
#[path = "gemini_live/owner_note_tests.rs"]
mod owner_note_tests;
