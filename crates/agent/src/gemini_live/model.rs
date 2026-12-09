// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which Live model a call is on, and the per-model refusal flags.

use std::sync::atomic::{AtomicBool, Ordering};

pub const LIVE4_MODEL: &str = "gemini-4-live";

/// The Live models Bageo knows by name; any other name is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveFamily {
    Live4,
    Other,
}

/// Which Live model a model setting names: spaces, a `models/` prefix and case
/// do not count; only [`LIVE4_MODEL`] is known. Empty = the default model.
pub fn live_family(model: &str) -> LiveFamily {
    let m = model.trim().to_ascii_lowercase();
    let m = m.strip_prefix("models/").unwrap_or(&m).trim();
    match if m.is_empty() { LIVE4_MODEL } else { m } {
        LIVE4_MODEL => LiveFamily::Live4,
        _ => LiveFamily::Other,
    }
}

impl LiveFamily {
    /// The functions whose answer the model waits for say `"behavior": "BLOCKING"`
    /// (`NON_BLOCKING` is the default). [`LiveFamily::Live4`] says so; other
    /// models are left as they were.
    pub fn explicit_blocking(self) -> bool {
        matches!(self, LiveFamily::Live4)
    }

    /// Its slot in the per-model refusal flags.
    pub(super) fn idx(self) -> usize {
        match self {
            LiveFamily::Live4 => 0,
            LiveFamily::Other => 1,
        }
    }
}

/// `generationConfig.thinkingConfig.thinkingLevel` for a Live model that takes
/// it. [`LIVE4_MODEL`] never gets it, whatever level is stored: it runs in its
/// fast mode on calls. Other models: those named "thinking" get it.
pub fn live_thinking_level(model: &str, level: &str) -> Option<&'static str> {
    match live_family(model) {
        LiveFamily::Live4 => return None,
        LiveFamily::Other => {
            if !model.to_ascii_lowercase().contains("thinking") {
                return None;
            }
        }
    }
    Some(match level.trim().to_ascii_lowercase().as_str() {
        "medium" => "medium",
        "high" => "high",
        _ => "low",
    })
}

/// The error says the model does not exist or is not served for Live (seen as
/// a close before setup: "models/… is not found for API version v1beta, or is
/// not supported for bidiGenerateContent"). A key, quota or network error never is.
pub fn model_gone(why: &str) -> bool {
    let w = why.to_ascii_lowercase();
    w.contains("is not found for api version") || w.contains("not supported for bidigeneratecontent")
}

/// The model the same call tries again on after a failed session (None: the
/// configured one, as before). Only that call: the setting is not changed.
/// [`LIVE4_MODEL`] names itself: the session opened when a pickup session failed
/// goes on it too. Any other name is left alone.
pub fn per_call_fallback_model(configured: &str, why: &str) -> Option<&'static str> {
    // The reason no longer picks the model: a known one retries itself.
    let _ = why;
    match live_family(configured) {
        LiveFamily::Live4 => Some(LIVE4_MODEL),
        LiveFamily::Other => None,
    }
}

/// What a per-call fallback is logged as (never the error's own text).
pub fn per_call_fallback_kind(why: &str, no_audio: bool) -> &'static str {
    if model_gone(why) {
        "model_gone"
    } else if crate::voice_preview::ai_fail_kind(why) == crate::voice_preview::AiFailKind::Quota {
        "quota"
    } else if no_audio {
        "no_audio"
    } else {
        "setup"
    }
}

static LIVE_MODEL_EFFECTIVE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(super) fn note_live_model_effective(model_path: &str) {
    let m = model_path.trim().trim_start_matches("models/").to_string();
    *LIVE_MODEL_EFFECTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
}

/// The model of the last call session that got its setupComplete.
pub fn live_model_effective() -> Option<String> {
    LIVE_MODEL_EFFECTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Set (per model, [`LiveFamily`]) once a setup with a `NON_BLOCKING` function
/// was refused for that reason: later calls on that model declare
/// propose_appointment blocking (its answer stays silent).
pub(super) static NON_BLOCKING_REFUSED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

/// Set (per model) once a setup declaring end_call was refused for its function
/// declaration: later calls on that model go without it (the closing words
/// still end them).
pub(super) static END_CALL_REFUSED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

/// The setup failure names the function declaration (not a network hiccup):
/// stop asking for `NON_BLOCKING` until the agent restarts. Asked only once
/// [`model_gone`] has said no.
pub(super) fn non_blocking_refused(why: &str) -> bool {
    let w = why.to_ascii_lowercase();
    ["behavior", "non_blocking", "function_declarations", "functiondeclarations", "invalid argument", "invalid json", "unknown name"]
        .iter()
        .any(|k| w.contains(k))
}

/// A function answer after which the model owes a reply (the reply clock waits
/// for it): a blocking one, unless it went `SILENT`.
pub(super) fn tool_answer_owes_reply(blocking: bool, silent: bool) -> bool {
    blocking && !silent
}

/// A setup failure worth sending again on the same model without the declarations:
/// one that names them ([`non_blocking_refused`]). A gone model, a reached limit, a
/// key that does not work or a dropped line go straight to the caller, which may
/// try the call on another model ([`per_call_fallback_model`]).
pub(super) fn setup_retry_without_declarations(why: &str) -> bool {
    !model_gone(why) && non_blocking_refused(why) && crate::voice_preview::ai_fail_kind(why) == crate::voice_preview::AiFailKind::Other
}

/// A setup refused for a function declaration sets that model's flag only
/// ([`NON_BLOCKING_REFUSED`], [`END_CALL_REFUSED`]); a gone model sets none.
pub(super) fn note_declaration_refused(flags: &[AtomicBool; 2], fam: LiveFamily, why: &str) {
    if !model_gone(why) && non_blocking_refused(why) {
        flags[fam.idx()].store(true, Ordering::Relaxed);
    }
}
