// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Voice-menu hand-off: claim the line, start the AI segment, hang up, or open voicemail.
//! Moved out of the crate root. Function bodies are unchanged.

use super::super::*;

/// The call goes to the AI now (`LiveAi`): only from the wait after the greeting
/// (or already there); never while the greeting plays, in voicemail, or once over.
pub(crate) fn claim_live_ai(phase: &std::sync::Mutex<IvrPhase>) -> bool {
    let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(*p, IvrPhase::WaitDtmf | IvrPhase::LiveAi) {
        return false;
    }
    *p = IvrPhase::LiveAi;
    true
}

/// A cold start's AI segment begins: marked on the call's record, which gives
/// the caller's number (what the hello reported) for the session.
pub(crate) async fn start_ai_segment(active_call: &ActiveCallSlot) -> String {
    let mut slot = active_call.lock().await;
    match slot.as_mut() {
        Some(c) => {
            c.set_ai_segment_active(true);
            c.caller().to_string()
        }
        None => String::new(),
    }
}

pub(crate) fn start_ivr_stub_hangup(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    spoken: String,
    reason: &'static str,
    prefer_fail_wav: bool,
    prefer_goodbye_wav: bool,
    rt: &Arc<RuntimeSettings>,
) {
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        // Allow hangup from TrtcAi (silence supervisor / DTMF end). Reject only
        // terminal or hold-music phases to avoid double hangup.
        if matches!(
            *p,
            IvrPhase::Goodbye | IvrPhase::Done
        ) {
            return;
        }
        *p = IvrPhase::Goodbye;
    }
    stop_hold_loop(hold_cancel);
    // Stop TRTC AI / Chromium before goodbye audio — remote hangup and local
    // goodbye must not leave StartAIConversation billing until max idle.
    let trtc_cfg = state.settings.trtc();
    if trtc_cfg.configured() || trtc_bridge::peek_ai_task_id(serial).is_some() {
        trtc_bridge::make_bridge(&trtc_cfg, state.http.clone()).leave(serial, reason);
    }
    if busy.try_lock().is_err() {
        warn!("IVR hangup stub skipped busy serial={serial} reason={reason}");
        return;
    }
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let active_call = active_call.clone();
    let busy = busy.clone();
    let rt = rt.clone();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        // Resource-consumption line right before the goodbye clip (default OFF).
        play_shaming_if_enabled(&sink, &state, &rt, &active_call).await;
        // Clone WAV only — never Piper female synth on hangup path.
        let (source, tts_pcm) = if prefer_fail_wav {
            if let Some(pcm) = state.ivr_fail_pcm.clone() {
                ("ivr_fail_wav", pcm.as_ref().clone())
            } else {
                ("ivr_fail_missing", Vec::new())
            }
        } else if prefer_goodbye_wav {
            if let Some(pcm) = state.ivr_goodbye_pcm.clone() {
                ("ivr_goodbye_wav", pcm.as_ref().clone())
            } else {
                ("ivr_goodbye_empty", Vec::new())
            }
        } else {
            (reason, Vec::new())
        };
        info!(
            "IVR hangup path serial={serial} reason={reason} source={source} pcm_bytes={} text={spoken:?}",
            tts_pcm.len()
        );
        let _ = send_json(
            &sink,
            json!({"type":"reply_text","text": spoken, "source": source}),
        )
        .await;
        if !tts_pcm.is_empty() {
            let _ = send_tts_pcm(&sink, &state, &tts_pcm, &active_call, source, None).await;
        }
        ended_by::note_hangup_sent(&serial, reason);
        let _ = send_json(
            &sink,
            json!({"type":"hangup","reason": reason, "serial": serial}),
        )
        .await;
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::Done;
        info!("IVR hangup sent serial={serial} reason={reason}");
    });
}

/// After AI fail or optional DTMF 2: play voicemail intro (WAV) + beep, then
/// `VoicemailRecord` — the session loop captures the caller's message.
pub(crate) fn start_voicemail_intro(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
) {
    start_voicemail_intro_guarded(sink, state, serial, phase, busy, active_call, None);
}
