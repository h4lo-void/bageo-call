// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Call start: greet a normal call, turn away a hidden number, announce a blocked number.
//! Moved out of the crate root. Function bodies are unchanged.

use super::super::*;

/// Hidden number while "answer hidden numbers" is off: one short line, then
/// hang up — no Gemini Live. The line is the owner's own recording when
/// `IVR_REJECT_UNKNOWN_WAV` is set, else the same "cannot be reached"
/// announcement blocked numbers get, in the AI's voice and the agent's language
/// (made beforehand, never during the call). Neither ready: hang up at once.
pub(crate) async fn start_unknown_caller_reject(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    prompt_cancel: &Arc<AtomicBool>,
) {
    if is_isolated_screening_serial(serial) {
        info!("unknown-caller reject skipped isolated screening serial={serial}");
        return;
    }
    prompt_cancel.store(true, Ordering::Relaxed);
    if matches!(*phase.lock().unwrap_or_else(|e| e.into_inner()), IvrPhase::Goodbye | IvrPhase::Done) {
        return;
    }
    if !state
        .media_play
        .claim(serial, MediaPlayKind::Reject, prompt_cancel)
        .await
    {
        warn!("unknown-caller reject skipped exclusive serial={serial}");
        return;
    }
    let already_ended = {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*p, IvrPhase::Goodbye | IvrPhase::Done) {
            true
        } else {
            *p = IvrPhase::Goodbye;
            false
        }
    };
    if already_ended {
        state.media_play.release(serial).await;
        return;
    }
    stop_hold_loop(hold_cancel);
    if busy.try_lock().is_err() {
        state.media_play.release(serial).await;
        warn!("unknown-caller reject skipped busy serial={serial}");
        return;
    }
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let active_call = active_call.clone();
    let busy = busy.clone();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        // Same post-answer settle hard-cap as period greeting (WAV already trimmed).
        let delay_ms = state
            .settings
            .ivr_start_delay_ms
            .min(config::IVR_FIRST_AUDIO_DELAY_CAP_MS);
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(u64::from(delay_ms))).await;
        }
        {
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::Goodbye {
                return;
            }
        }
        let announce = voice_preview::reject_announce_text().to_string();
        let (source, tts_pcm, spoken) = if let Some(pcm) = state.ivr_reject_unknown_pcm.clone() {
            let own = state.settings.ivr_reject_unknown_text.trim();
            let spoken = if own.is_empty() { announce } else { own.to_string() };
            ("ivr_reject_unknown_wav", pcm.as_ref().clone(), spoken)
        } else {
            let rt = state.settings_store.snapshot();
            // The owner's own words once recorded, else the language's sentence:
            // made earlier, else the recording that comes with the program (no key needed).
            match state.previews.reject_clip_for(&rt, state.settings.sample_rate) {
                Some((pcm, words)) => ("reject_unknown_announce", pcm, words),
                None => {
                    // No recording for this voice and not made yet: have it for the next one.
                    let st = state.clone();
                    tokio::spawn(async move {
                        prepare_reject_clip(&st).await;
                    });
                    ("reject_unknown_none", Vec::new(), String::new())
                }
            }
        };
        info!(
            "unknown-caller reject serial={serial} source={source} pcm_bytes={} text={spoken:?}",
            tts_pcm.len()
        );
        if !tts_pcm.is_empty() {
            if let Some(c) = active_call.lock().await.as_mut() {
                c.push_event("reject_unknown_play");
            }
            let _ = send_json(
                &sink,
                json!({"type":"reply_text","text": spoken, "source": source}),
            )
            .await;
            let _ = send_tts_pcm(&sink, &state, &tts_pcm, &active_call, source, None).await;
        }
        send_hangup_with_retries(&sink, &serial, "unknown_caller_reject", 3, None).await;
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::Done;
        info!("unknown-caller reject hangup sent serial={serial}");
    });
}

/// Blocked number: play the cached announcement in the AI's voice, then hang up. No
/// Gemini session and no summary; the record keeps the number, the clip and a
/// fixed note ([`save_reject_list_notes`]).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn start_reject_list_announce(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    caller_id: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    hold_cancel: &mut Option<Arc<AtomicBool>>,
    active_call: &ActiveCallSlot,
    prompt_cancel: &Arc<AtomicBool>,
) {
    if is_isolated_screening_serial(serial) {
        return;
    }
    prompt_cancel.store(true, Ordering::Relaxed);
    state.ring_prewarm.cancel(serial, None, "拒接號碼");
    if let Some(c) = active_call.lock().await.as_mut() {
        // A record taken up again after a decline already says so.
        if !c.has_event("reject_list") {
            c.push_event("reject_list");
        }
    }
    if !state
        .media_play
        .claim(serial, MediaPlayKind::Reject, prompt_cancel)
        .await
    {
        warn!("拒接號碼 skipped exclusive serial={serial}");
        return;
    }
    {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*p, IvrPhase::Goodbye | IvrPhase::Done) {
            return;
        }
        *p = IvrPhase::Goodbye;
    }
    stop_hold_loop(hold_cancel);
    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let caller = caller_id.to_string();
    let phase = phase.clone();
    let active_call = active_call.clone();
    let busy = busy.clone();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        let delay_ms = state
            .settings
            .ivr_start_delay_ms
            .min(config::IVR_FIRST_AUDIO_DELAY_CAP_MS);
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(u64::from(delay_ms))).await;
        }
        let rt = state.settings_store.snapshot();
        let voice = voice_preview::reject_voice(&rt).to_string();
        match state.previews.reject_clip_for(&rt, state.settings.sample_rate) {
            Some((pcm, words)) => {
                info!(
                    "拒接號碼 serial={serial} caller={} → 「{words}」 voice={voice} audio_ms={} (no AI)",
                    urgent_call::masked(&caller),
                    pcm.len() * 1000 / (state.settings.sample_rate as usize * 2).max(1)
                );
                let _ = send_json(
                    &sink,
                    json!({"type":"reply_text","text": words, "source": "reject_list"}),
                )
                .await;
                let _ = send_tts_pcm(&sink, &state, &pcm, &active_call, "reject_list", None).await;
            }
            None => {
                warn!(
                    "拒接號碼 serial={serial} caller={} announcement not ready voice={voice} — hang up without it",
                    urgent_call::masked(&caller)
                );
                let st = state.clone();
                tokio::spawn(async move {
                    prepare_reject_clip(&st).await;
                });
            }
        }
        send_hangup_with_retries(&sink, &serial, "reject_list", 3, None).await;
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::Done;
    });
}

pub(crate) async fn start_ivr_prompt(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    phase: &Arc<std::sync::Mutex<IvrPhase>>,
    busy: &Arc<Mutex<()>>,
    active_call: &ActiveCallSlot,
    arm_auto_ai: &Arc<AtomicBool>,
    auto_ai_wake: &Arc<Notify>,
    menu_plays: &Arc<AtomicU32>,
    prompt_cancel: &Arc<AtomicBool>,
    apply_start_delay: bool,
    dtmf_ignore_until: Option<Arc<std::sync::Mutex<Option<tokio::time::Instant>>>>,
) {
    if is_isolated_screening_serial(serial) {
        info!("IVR prompt skipped isolated screening serial={serial}");
        return;
    }
    if *phase.lock().unwrap_or_else(|e| e.into_inner()) != IvrPhase::WaitDtmf {
        return;
    }
    if !state
        .media_play
        .claim(serial, MediaPlayKind::Greet, prompt_cancel)
        .await
    {
        warn!("IVR prompt skipped exclusive serial={serial} (reject/twin already playing)");
        return;
    }
    let not_wait = {
        let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
        // Greeting may only start from idle wait (not during voicemail/hold/goodbye).
        if *p != IvrPhase::WaitDtmf {
            true
        } else {
            *p = IvrPhase::PlayPrompt;
            false
        }
    };
    if not_wait {
        state.media_play.release(serial).await;
        return;
    }
    if busy.try_lock().is_err() {
        *phase.lock().unwrap_or_else(|e| e.into_inner()) = IvrPhase::WaitDtmf;
        state.media_play.release(serial).await;
        warn!("IVR prompt skipped busy serial={serial}");
        return;
    }

    let sink = sink.clone();
    let mut state = state.clone();
    let serial = serial.to_string();
    let phase = phase.clone();
    let active_call = active_call.clone();
    let arm_auto_ai = arm_auto_ai.clone();
    let auto_ai_wake = auto_ai_wake.clone();
    let menu_plays = menu_plays.clone();
    let prompt_cancel = prompt_cancel.clone();
    let busy = busy.clone();
    let dtmf_ignore_until = dtmf_ignore_until;
    let hello_at = tokio::time::Instant::now();
    tokio::spawn(async move {
        let _guard = busy.lock().await;
        // Bail if already moved out of PlayPrompt (barge-in).
        {
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::PlayPrompt || prompt_cancel.load(Ordering::Relaxed) {
                return;
            }
        }
        // Honor latest web-console overrides (hot-swap) for this play cycle.
        // A to-do's call-back, or an appointment's (or an errand's) call, going out
        // on this phone is our call: no greeting for a call coming in, the AI
        // follows its call-back script.
        let persona = {
            let rt = state.settings_store.snapshot();
            state.settings = rt.effective(&state.settings);
            rt.persona_flow_active()
                || fulfill::voicemail_callback_pending(&serial)
                || appointments::callback_pending_on(&serial)
        };
        // Persona mode: no period greeting WAV, no post-greet wait — after the short
        // settle, hand the line straight to Gemini (it answers 「喂？」 itself).
        if persona {
            let settle_ms = if apply_start_delay {
                u64::from(
                    state
                        .settings
                        .ivr_start_delay_ms
                        .min(config::IVR_FIRST_AUDIO_DELAY_CAP_MS),
                )
            } else {
                0
            };
            let remain = settle_ms.saturating_sub(hello_at.elapsed().as_millis() as u64);
            if remain > 0 {
                tokio::time::sleep(Duration::from_millis(remain)).await;
            }
            drop(_guard);
            if prompt_cancel.load(Ordering::Relaxed) {
                info!("Persona answer cancelled (hangup) serial={serial} — skip AI");
                return;
            }
            let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
            if *p == IvrPhase::PlayPrompt {
                *p = IvrPhase::WaitDtmf;
                menu_plays.fetch_add(1, Ordering::Relaxed);
                arm_auto_ai.store(true, Ordering::Relaxed);
                auto_ai_wake.notify_one();
                if let Some(ref until) = dtmf_ignore_until {
                    *until.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(tokio::time::Instant::now() + Duration::from_millis(120));
                }
                info!(
                    "Persona answer → arm_auto_ai serial={serial} (no greeting WAV) hello_to_arm_ms={}",
                    hello_at.elapsed().as_millis()
                );
            } else {
                info!("Persona answer ignored (phase moved) serial={serial} phase={p:?}");
            }
            return;
        }
        // Hard ceiling: answer→first PCM ≤ IVR_FIRST_AUDIO_DELAY_CAP_MS (env/UI may still claim 800).
        // post_greet_ai_delay_ms is untouched (after full greet, before auto-AI).
        let delay_ms = if apply_start_delay {
            state
                .settings
                .ivr_start_delay_ms
                .min(config::IVR_FIRST_AUDIO_DELAY_CAP_MS)
        } else {
            0
        };
        let text = config::format_ivr_menu_spoken(&state.settings.ivr_prompt_text);
        // Prefer full period clone WAV (greeting + auto-transfer body). No menu AI.
        // Resolve from preloaded RAM first so settle sleep is the only wait before first PCM.
        let mut segs: Vec<IvrSegment> = Vec::new();
        let hour = config::ivr_menu_now_plus8().hour();
        let candidates: Vec<&str> = {
            let primary = config::ivr_menu_full_wav_basename(hour);
            let mut v = vec![primary];
            for alt in [
                "ivr_menu_full_evening.wav",
                "ivr_menu_full_afternoon.wav",
                "ivr_menu_full_morning.wav",
                "ivr_menu_full_noon.wav",
            ] {
                if alt != primary {
                    v.push(alt);
                }
            }
            v
        };
        for name in &candidates {
            if let Some((_, pcm)) = state
                .ivr_menu_full_pcm
                .iter()
                .find(|(n, _)| n.as_str() == *name)
            {
                info!(
                    "IVR greeting full WAV preloaded serial={serial} hour={hour} file={name} pcm_bytes={}",
                    pcm.len()
                );
                segs.push(IvrSegment {
                    label: name.trim_end_matches(".wav").to_string(),
                    path: PathBuf::from(config::asset_path(name)),
                    pcm: pcm.as_ref().clone(),
                });
                break;
            }
        }
        if segs.is_empty() {
            for name in &candidates {
                let full_path = PathBuf::from(config::asset_path(name));
                if let Some(pcm) =
                    load_fail_wav_pcm(full_path.to_str().unwrap_or(""), state.settings.sample_rate)
                {
                    let (pcm, ms) =
                        trim_leading_silence_s16le(&pcm, state.settings.sample_rate, 80.0, 20);
                    info!(
                        "IVR greeting full WAV loaded serial={serial} hour={hour} file={name} pcm_bytes={} trim_lead_ms={ms}",
                        pcm.len()
                    );
                    segs.push(IvrSegment {
                        label: name.trim_end_matches(".wav").to_string(),
                        path: full_path,
                        pcm,
                    });
                    break;
                }
            }
        }
        if segs.is_empty() {
            let greet_path = PathBuf::from(config::asset_path(config::ivr_greet_wav_basename(hour)));
            if let Some(pcm) = load_fail_wav_pcm(
                greet_path.to_str().unwrap_or(""),
                state.settings.sample_rate,
            ) {
                segs.push(IvrSegment {
                    label: format!("ivr_greet_{hour}"),
                    path: greet_path,
                    pcm,
                });
                let body_path = PathBuf::from(&state.settings.ivr_menu_body_wav);
                if let Some(pcm) = load_fail_wav_pcm(
                    &state.settings.ivr_menu_body_wav,
                    state.settings.sample_rate,
                ) {
                    segs.push(IvrSegment {
                        label: "ivr_menu_body".into(),
                        path: body_path,
                        pcm,
                    });
                }
            }
        }
        if segs.is_empty() && !state.ivr_prompt_segments.is_empty() {
            segs = state.ivr_prompt_segments.iter().cloned().collect();
        }
        if segs.len() == 1 && segs[0].label.starts_with("ivr_greet_") {
            if !state.ivr_prompt_segments.is_empty() {
                segs = state.ivr_prompt_segments.iter().cloned().collect();
            } else {
                segs.clear();
            }
        }
        // Settle after load so disk fallback overlaps the same wait window.
        if delay_ms > 0 {
            let spent_ms = hello_at.elapsed().as_millis() as u64;
            let remain = (delay_ms as u64).saturating_sub(spent_ms);
            if remain > 0 {
                info!(
                    "IVR start delay serial={serial} ms={remain} (cap={delay_ms} after_load={spent_ms}ms)"
                );
                tokio::time::sleep(Duration::from_millis(remain)).await;
            } else {
                info!(
                    "IVR start delay serial={serial} skipped (load already took {spent_ms}ms >= {delay_ms})"
                );
            }
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::PlayPrompt || prompt_cancel.load(Ordering::Relaxed) {
                return;
            }
        }
        {
            let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
            if p != IvrPhase::PlayPrompt || prompt_cancel.load(Ordering::Relaxed) {
                return;
            }
        }
        let segments: Arc<Vec<IvrSegment>> = Arc::new(segs);

        // Greeting never starts AI itself — auto-AI only after full play below.
        let play_source_tag = if segments.is_empty() {
            "ivr_menu_missing"
        } else {
            "ivr_menu_wav"
        };
        info!(
            "IVR greeting local path serial={serial} source={play_source_tag} segments={} hello_to_ready_ms={} (auto-AI only after full PCM)",
            segments.len(),
            hello_at.elapsed().as_millis()
        );
        // Product hard rule: play greet to last frame of phone playout (not just last WS send),
        // then post_greet_ai_delay; only then arm_auto_ai / UnmuteAfterGreet.
        // `greet_fully_done` is set only after every segment's send_tts_pcm returns Ok
        // (which now wall-clock pads for head-burst queue lag).
        let mut greet_fully_done = false;
        let mut greet_total_pcm: usize = 0;
        let greet_wall_t0 = tokio::time::Instant::now();
        if segments.is_empty() {
            error!(
                "IVR greeting clone WAV missing serial={serial} — skip Piper; text only for UI: {text:?}"
            );
            let _ = send_json(
                &sink,
                json!({"type":"reply_text","text": text, "source": play_source_tag}),
            )
            .await;
            // No audio — still hand off to AI (or VM if Gemini off).
            greet_fully_done = true;
        } else {
            info!(
                "IVR PlayPrompt serial={serial} source={play_source_tag} segments={} total_pcm={} order={:?} text={text:?}",
                segments.len(),
                segments.iter().map(|s| s.pcm.len()).sum::<usize>(),
                segments.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
            );
            let _ = send_json(
                &sink,
                json!({
                    "type": "reply_text",
                    "text": text,
                    "source": play_source_tag,
                    "segments": segments.iter().map(|s| s.label.clone()).collect::<Vec<_>>(),
                }),
            )
            .await;
            let mut all_ok = true;
            for (idx, seg) in segments.iter().enumerate() {
                {
                    let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
                    if p != IvrPhase::PlayPrompt || prompt_cancel.load(Ordering::Relaxed) {
                        info!(
                            "IVR greeting aborted mid-cycle serial={serial} after_seg={} phase={p:?} cancelled={} — NO auto-AI",
                            seg.label,
                            prompt_cancel.load(Ordering::Relaxed)
                        );
                        all_ok = false;
                        break;
                    }
                }
                let secs = seg.pcm.len() as f64 / (state.settings.sample_rate as f64 * 2.0);
                info!(
                    "IVR segment play serial={serial} idx={}/{} label={} pcm_bytes={} (~{secs:.1}s) via={play_source_tag} hello_to_first_pcm_ms={} (schedule before first WS binary byte)",
                    idx + 1,
                    segments.len(),
                    seg.label,
                    seg.pcm.len(),
                    hello_at.elapsed().as_millis()
                );
                // cancel is hangup-only for greet (DTMF blocked in PlayPrompt).
                if let Err(e) = send_tts_pcm(
                    &sink,
                    &state,
                    &seg.pcm,
                    &active_call,
                    &seg.label,
                    Some(&prompt_cancel),
                )
                .await
                {
                    error!(
                        "IVR segment TTS failed serial={serial} label={}: {e:#} — NO auto-AI",
                        seg.label
                    );
                    all_ok = false;
                    break;
                }
                greet_total_pcm = greet_total_pcm.saturating_add(seg.pcm.len());
                if prompt_cancel.load(Ordering::Relaxed) {
                    info!(
                        "IVR greeting hangup cancel serial={serial} after label={} — NO auto-AI",
                        seg.label
                    );
                    all_ok = false;
                    break;
                }
            }
            greet_fully_done = all_ok;
        }
        // Release busy before arming AI so Live never overlaps greet path lock.
        drop(_guard);
        if greet_fully_done && !prompt_cancel.load(Ordering::Relaxed) {
            // Align wall clock to full greet playback duration (belt+suspenders vs send_tts pad).
            let sr = state.settings.sample_rate.max(8000) as u64;
            let full_ms = if greet_total_pcm > 0 {
                (greet_total_pcm as u64).saturating_mul(1000) / (sr.saturating_mul(2)).max(1)
            } else {
                0
            };
            let elapsed_ms = greet_wall_t0.elapsed().as_millis() as u64;
            let remain_play_ms = full_ms.saturating_sub(elapsed_ms);
            if remain_play_ms > 0 {
                info!(
                    "IVR greet wall-align serial={serial} remain_play_ms={remain_play_ms} full_ms={full_ms} elapsed_ms={elapsed_ms}"
                );
                tokio::time::sleep(Duration::from_millis(remain_play_ms)).await;
            }
            let post_ms = u64::from(state.settings.post_greet_ai_delay_ms).min(15_000);
            info!(
                "IVR greet_fully_done serial={serial} hello_to_done_ms={} full_pcm_ms={full_ms} post_greet_delay_ms={post_ms} (zero Gemini inject until unmute)",
                hello_at.elapsed().as_millis()
            );
            if post_ms > 0 && !prompt_cancel.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(post_ms)).await;
                info!(
                    "IVR post_greet_delay done serial={serial} waited_ms={post_ms} hello_to_post_done_ms={}",
                    hello_at.elapsed().as_millis()
                );
            }
            if prompt_cancel.load(Ordering::Relaxed) {
                info!("IVR greeting post-delay cancelled (hangup) serial={serial} — skip auto-AI");
            } else {
                let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
                if *p == IvrPhase::PlayPrompt {
                    *p = IvrPhase::WaitDtmf;
                    let n = menu_plays.fetch_add(1, Ordering::Relaxed) + 1;
                    // ★ GATE: greet fully played + post delay → main loop starts Gemini (or VM).
                    arm_auto_ai.store(true, Ordering::Relaxed);
                    auto_ai_wake.notify_one();
                    if let Some(ref until) = dtmf_ignore_until {
                        *until.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(tokio::time::Instant::now() + Duration::from_millis(120));
                    }
                    info!(
                        "IVR greeting FULLY done → arm_auto_ai serial={serial} menu_plays={n} hello_to_arm_ms={} (no race)",
                        hello_at.elapsed().as_millis()
                    );
                } else {
                    info!("IVR greeting done ignored (phase moved) serial={serial} phase={p:?}");
                }
            }
        } else {
            info!(
                "IVR greeting incomplete serial={serial} full={greet_fully_done} cancel={} — skip auto-AI",
                prompt_cancel.load(Ordering::Relaxed)
            );
            let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
            if *p == IvrPhase::PlayPrompt {
                *p = IvrPhase::WaitDtmf;
            }
        }
    });
}

/// Product AI entry: Gemini Live when ready; otherwise automatic voicemail.
/// Must only be called after greeting fully finished (arm_auto_ai gate),
/// except DTMF-1 fallback. Prefer UnmuteAfterGreet when ConnectAtAnswer already warmed.
pub(crate) fn enter_gemini_or_voicemail(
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
    gemini_prewarmed: &mut bool,
    media_call_guard: &MediaCallGuard,
) {
    if !media_call_guard.is_current() {
        info!("IVR AI entry skipped for stale media call serial={serial}");
        return;
    }
    {
        let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
        // Hard rule: never ungate AI speech while greet still playing.
        if matches!(p, IvrPhase::PlayPrompt) {
            warn!("IVR AI blocked serial={serial} phase=PlayPrompt — greet must finish first");
            return;
        }
        if matches!(
            p,
            IvrPhase::LiveAi
                | IvrPhase::VoicemailIntro
                | IvrPhase::VoicemailRecord
                | IvrPhase::Goodbye
                | IvrPhase::Done
        ) {
            warn!("IVR AI skipped serial={serial} phase={p:?}");
            return;
        }
    }

    // ★ UnmuteAfterGreet: ConnectAtAnswer already running (muted dialogue).
    // If warmhold died (phone WS reset / Gemini Close during greet), do not dump
    // to VM — cold-start a fresh Live session. VM remains the fallback if that fails.
    if *gemini_prewarmed {
        if gemini_connect_failed.load(Ordering::Relaxed) {
            warn!(
                "IVR UnmuteAfterGreet skipped serial={serial} (prewarm failed) → cold-start Gemini"
            );
            *gemini_prewarmed = false;
            stop_hold_loop(hold_cancel);
            // The cold start below reads the fallback model itself (call_live_model),
            // and a call we placed its script (appointments::callback_again).
            let _ = take_prewarm_cold_cfg(serial);
        } else {
            info!("IVR UnmuteAfterGreet serial={serial} (prewarmed Gemini)");
            unmute_gemini_after_greet(
                sink,
                state,
                serial,
                phase,
                busy,
                hold_started,
                hold_cancel,
                active_call,
                gemini_transcript,
                gemini_uplink_tx,
                sample_rate,
                gemini_audio_open,
                gemini_audio_opened_at,
                gemini_setup_ready,
                gemini_connect_failed,
                gemini_prewarmed,
                media_call_guard,
            );
            return;
        }
    }

    let use_gemini = rt.gemini_live_enabled && rt.gemini_key_set();
    if !use_gemini {
        warn!(
            "IVR AI unavailable → auto voicemail serial={serial} enabled={} key_set={}",
            rt.gemini_live_enabled,
            rt.gemini_key_set()
        );
        stop_hold_loop(hold_cancel);
        {
            let mut p = phase.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*p, IvrPhase::PlayPrompt) {
                *p = IvrPhase::WaitDtmf;
            }
        }
        start_voicemail_intro_for_gemini(
            sink,
            state,
            serial,
            phase,
            busy,
            active_call,
            media_call_guard,
        );
        return;
    }
    if let Ok(mut g) = gemini_transcript.lock() {
        g.clear();
    }
    live_text::started(serial, gemini_transcript);
    // Cold path (no ConnectAtAnswer): open audio immediately.
    if let Ok(mut opened_at) = gemini_audio_opened_at.lock() {
        *opened_at = Some(tokio::time::Instant::now());
    }
    gemini_audio_open.store(true, Ordering::Relaxed);
    gemini_setup_ready.store(false, Ordering::Relaxed);
    gemini_connect_failed.store(false, Ordering::Relaxed);
    start_gemini_live_after_choice(
        sink,
        state,
        serial,
        phase,
        busy,
        hold_started,
        hold_cancel,
        active_call,
        rt,
        gemini_transcript,
        gemini_uplink_tx,
        sample_rate,
        play_connect_wait,
        gemini_audio_open,
        gemini_audio_opened_at,
        gemini_setup_ready,
        gemini_connect_failed,
        false, // not a prewarm-only spawn
        media_call_guard,
    );
}

/// Which system instruction the three-way in [`start_gemini_session_core`] picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemKind {
    /// `force_stall && persona &&` no errand and not a call-back: the stall prompt.
    Stall,
    /// `persona &&` no errand and not a call-back: [`contacts::with_caller`] on `system`.
    WithCaller,
    /// A call-back, an errand, or not a persona call: `system` unchanged.
    AsGiven,
}

/// The instruction and which arm of the three-way produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SystemPick {
    pub(crate) kind: SystemKind,
    pub(crate) system: String,
}

/// Which system instruction a session starts with.
///
/// A call-back's script is already `system` (substituted before this choice).
/// `is_callback` is the call site's flag (`callback_cfg.is_some()`): a call-back
/// keeps that script, and does not take the stall prompt or [`contacts::with_caller`].
/// `errand` is `errand.is_some()` at the call site. Answering and errands are unchanged.
/// With setting `gemini_caller_number` off no digit of the other side's number is in it,
/// also where a contact's name or note has it; an errand's brief is the owner's own words.
#[allow(clippy::too_many_arguments)]
pub(crate) fn session_system(
    rt: &RuntimeSettings,
    serial: &str,
    force_stall: bool,
    persona: bool,
    errand: bool,
    is_callback: bool,
    system: &str,
    prompt_lang: Option<locale::Lang>,
    caller_id: &str,
    urgent: Option<(urgent_call::TransferWho, bool)>,
) -> SystemPick {
    let mut pick = if force_stall && persona && !errand && !is_callback {
        SystemPick {
            kind: SystemKind::Stall,
            system: rt.persona_stall_system_prompt_in(prompt_lang),
        }
    } else if persona && !errand && !is_callback {
        let sim = call_sim_country(serial).or_else(|| phone_region::last_sim(&canonical_device_serial(serial)));
        let lang = prompt_lang.unwrap_or_else(|| rt.lang());
        SystemPick {
            kind: SystemKind::WithCaller,
            system: contacts::with_caller_number(
                &contacts::with_caller(system, rt, caller_id, sim.as_deref(), lang, urgent),
                caller_id,
                sim.as_deref(),
                lang,
                rt.gemini_caller_number,
            ),
        }
    } else {
        SystemPick {
            kind: SystemKind::AsGiven,
            system: system.to_string(),
        }
    };
    if !rt.gemini_caller_number && !errand {
        pick.system = said_number::without_caller(&pick.system, caller_id);
    }
    pick
}
