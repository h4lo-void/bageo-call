// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Run a started session to its end: goodbye, an AI failure, or voicemail.
//! Moved out of the crate root. Function bodies are unchanged.

use super::super::*;

/// Paced player, hangup watcher and end-of-session handling (voicemail, fresh
/// retry, goodbye) for a started session.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_gemini_session_to_end(
    core: GeminiSessionCore,
    sink: WsSink,
    state: AppState,
    serial: String,
    active_call: ActiveCallSlot,
    cancel: Arc<AtomicBool>,
    gemini_uplink_tx: Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    gemini_transcript: Arc<std::sync::Mutex<String>>,
    retry_cfg: Option<GeminiRetryCfg>,
    sample_rate: u32,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: GeminiAudioOpenedAt,
    setup_ready: Arc<AtomicBool>,
    connect_failed: Arc<AtomicBool>,
    prewarm: bool,
    fail_vm: Option<(Arc<std::sync::Mutex<IvrPhase>>, Arc<Mutex<()>>)>,
    goodbye_hangup_delay_ms: u64,
    media_call_guard: MediaCallGuard,
    persona: bool,
) {
    let GeminiSessionCore {
        session,
        dl_rx,
        force_hangup,
        delivered_bytes,
        play_head,
        stall_engaged,
        stall_judgement,
        appointments,
        urgent_reason,
        urgent_call: urgent_ctl,
        caller,
        scam_defence,
        ..
    } = core;
    let caller_at_end = caller.clone();
    if !scam_defence {
        if let Some(_lease) = media_call_guard.lease_current().await {
            let id = {
                let mut slot = active_call.lock().await;
                if let Some(c) = slot.as_mut() {
                    c.push_event(SCAM_DEFENCE_OFF);
                    Some(c.id.clone())
                } else {
                    None
                }
            };
            // In the index at connect, not only in memory: a hard stop still
            // knows this call was not defended.
            if let Some(id) = id {
                state.calls.note_live(&id, SCAM_DEFENCE_OFF).await;
            }
        }
    }
    // What the caller agrees to goes with this call's record.
    if let Some(book) = &appointments {
        book.spoken_into(gemini_transcript.clone());
    }
    if let Some(_lease) = media_call_guard.lease_current().await {
        if let Some(c) = active_call.lock().await.as_mut() {
            c.said_into(gemini_transcript.clone());
            if let Some(book) = appointments {
                c.set_appointments(book);
            }
        }
    }
    // Persona mode: the model's own closing is the goodbye — no clone goodbye WAV.
    let play_goodbye_wav = !persona;
    let hangup_sent = Arc::new(AtomicBool::new(false));
    let session_done = Arc::new(AtomicBool::new(false));

    let play = {
        let sink = sink.clone();
        let state = state.clone();
        let active_call = active_call.clone();
        let cancel = cancel.clone();
        let delivered_bytes = delivered_bytes.clone();
        let play_head = play_head.clone();
        let serial = serial.clone();
        let media_call_guard = media_call_guard.clone();
        let urgent_ctl = urgent_ctl.clone();
        tokio::spawn(async move {
            stream_gemini_downlink_pcm(
                &sink,
                &state,
                dl_rx,
                &active_call,
                &cancel,
                &delivered_bytes,
                &play_head,
                &serial,
                &media_call_guard,
                urgent_ctl.as_deref(),
            )
            .await
        })
    };

    let urgent_coord = UrgentCallCoord::new();

    // Concurrent hangup watcher: fire WS hangup after gemini arms force_hangup
    // (player already drained). Does not wait for Live WS fully closed / cancel race.
    let hangup_watch = {
        let sink = sink.clone();
        let state = state.clone();
        let active_call = active_call.clone();
        let serial = serial.clone();
        let force_hangup = force_hangup.clone();
        let hangup_sent = hangup_sent.clone();
        let cancel = cancel.clone();
        let session_done = session_done.clone();
        let play_head = play_head.clone();
        let media_call_guard = media_call_guard.clone();
        let stall_engaged = stall_engaged.clone();
        let stall_judgement = stall_judgement.clone();
        let urgent_reason = urgent_reason.clone();
        let urgent_ctl = urgent_ctl.clone();
        let urgent_coord_w = urgent_coord.clone();
        let delivered_bytes = delivered_bytes.clone();
        let transcript_w = gemini_transcript.clone();
        let audio_open_w = audio_open.clone();
        // The call's data: the urgent call's turns (`urgent_call::*_turn`) are made here.
        call_snap::spawn_in_scope(async move {
            let mut stall_recorded = false;
            let mut urgent_recorded = false;
            let mut judged_seen: Option<calls::ScamJudgement> = None;
            // `forward_when` ring: when the AI's audio first reached the call.
            let mut audio_seen_at: Option<std::time::Instant> = None;
            let mut at_once_asked = false;
            loop {
                if !media_call_guard.is_current() {
                    info!("Gemini hangup watcher invalidated serial={serial}");
                    break;
                }
                // The phone's forward_number with `forward_when` ring: once the
                // greeting has played (or a few seconds after the AI's audio
                // opened), the AI asks the caller to hold on and that line counts
                // as the hold-on line: the phone dials once it has played.
                if !at_once_asked {
                    if let Some(ctl) = urgent_ctl.as_ref().filter(|c| c.at_once() && !c.dial_blocked()) {
                        if audio_seen_at.is_none() && audio_open_w.load(Ordering::Relaxed) {
                            audio_seen_at = Some(std::time::Instant::now());
                        }
                        let greeted = delivered_bytes.load(Ordering::Relaxed) > 0
                            && !play_head.generating()
                            && !play_head.ai_audible(Duration::from_millis(400));
                        if audio_seen_at.is_some_and(|t| greeted || t.elapsed() >= urgent_call::AT_ONCE_GREETING_WAIT) {
                            at_once_asked = true;
                            let rt = state.settings_store.snapshot();
                            ctl.resume_with(urgent_call::put_through_turn(rt.lang(), rt.is_assistant_style(), rt.caller_owner(rt.lang())));
                            ctl.note_hold_line_from(delivered_bytes.load(Ordering::Relaxed));
                            info!("Forward at once serial={serial}: the AI asks the caller to hold on, the phone dials next");
                        }
                    }
                }
                // Whitelist urgent call: when the AI says its strong hold-on line, it
                // triggers the urgent alert and dial even if the caller's phrasing was
                // not in the keyword table.
                if !urgent_recorded {
                    if let Some(ctl) = urgent_ctl.as_ref() {
                        if ctl.hold_said_at().is_some() {
                            let said = transcript_w.lock().map(|g| g.clone()).unwrap_or_default();
                            let tail: String = {
                                let chars: Vec<char> = said.trim().chars().collect();
                                chars[chars.len().saturating_sub(200)..].iter().collect()
                            };
                            if let Ok(mut g) = urgent_reason.lock() {
                                if g.as_deref().unwrap_or("").trim().is_empty() && !tail.is_empty() {
                                    *g = Some(tail);
                                } else if g.is_none() {
                                    *g = Some(String::new());
                                }
                            }
                        }
                    }
                }
                // A call judged sales / scam (stalling started, or a judgement that
                // stands): no urgent alert and no call to the owner, whoever calls.
                // A call to the owner already dialing goes on.
                if !urgent_recorded
                    && urgent_reason.lock().is_ok_and(|g| g.is_some())
                    && urgent_call::urgent_blocked_by_scam(
                        stall_engaged.load(Ordering::Relaxed),
                        stall_judgement.lock().ok().and_then(|g| g.clone()).as_ref(),
                    )
                {
                    urgent_recorded = true;
                    if let Some(ctl) = urgent_ctl.as_ref() {
                        ctl.block_dial();
                    }
                    info!("urgent matter on a call judged sales / scam serial={serial} — no alert, no call to the owner");
                }
                if !urgent_recorded {
                    if let Some(reason) = urgent_reason.lock().ok().and_then(|g| g.clone()) {
                        urgent_recorded = true;
                        let caller_num = caller.lock().ok().map(|g| g.clone()).unwrap_or_default();
                        if let Some(_lease) = media_call_guard.lease_current().await {
                            let mut slot = active_call.lock().await;
                            if let Some(c) = slot.as_mut() {
                                c.push_event("whitelist_urgent_transfer");
                            }
                        }
                        let http = state.http.clone();
                        let rt = state.settings_store.snapshot();
                        let settings = rt.effective(&state.settings);
                        let sim = call_sim_country(&serial);
                        let ct_name = contacts::lookup(&caller_num, sim.as_deref()).map(|c| c.name);
                        let caller_disp = contacts::named_number(
                            &display_caller_id(&caller_num),
                            ct_name.as_deref(),
                        );
                        let dev = notify::device_label(&serial);
                        let fwd = rt.whitelist_forward_number.trim().to_string();
                        let lang = locale::notify_lang();
                        let p = locale::words(lang);
                        let urg_title = urgent_call::alert_title(lang);
                        let (urg_label, fwd_label, urg_footer) = match lang {
                            locale::Lang::ZhTw => ("緊急內容", "轉接號碼", "請立即回電或接手處理！"),
                            locale::Lang::ZhCn => ("紧急内容", "转接号码", "请立即回电或接手处理！"),
                            locale::Lang::Ja => ("緊急の用件", "転送先番号", "直ちに折り返すか対応してください！"),
                            locale::Lang::Ko => ("긴급 내용", "전환 번호", "즉시 회신하거나 확인해 주세요!"),
                            locale::Lang::Es => ("Detalle urgente", "Número de desvío", "¡Por favor devuelve la llamada o atiende de inmediato!"),
                            locale::Lang::Fr => ("Urgence", "Numéro de transfert", "Veuillez rappeler ou prendre le relais immédiatement !"),
                            locale::Lang::De => ("Dringendes Anliegen", "Weiterleitungsnummer", "Bitte sofort zurückrufen oder übernehmen!"),
                            locale::Lang::Pt => ("Assunto urgente", "Número de transferência", "Por favor, retorne a ligação ou assuma imediatamente!"),
                            locale::Lang::En | locale::Lang::Ext(_) => ("Urgent matter", "Forwarding number", "Please call back or take over immediately!"),
                        };
                        let fwd_line = if fwd.is_empty() {
                            String::new()
                        } else {
                            format!("\n{fwd_label}: {fwd}")
                        };
                        let alert = format!(
                            "{urg_title}\n{}: {caller_disp}\n{}: {dev}\n{urg_label}: {reason}{fwd_line}\n{urg_footer}",
                            p.s_caller, p.n_phone
                        );
                        // Put through at once (`forward_when` ring): nothing urgent was said.
                        if !urgent_ctl.as_ref().is_some_and(|c| c.at_once()) {
                            tokio::spawn(async move {
                                let _ = notify::send_text_alert(&http, &settings, "whitelist_urgent_transfer", urg_title, &alert).await;
                            });
                        }
                        // `whitelist_mode` emergency with the owner's number set (or standalone
                        // `urgent_prompt` local takeover): handle urgent call prompt/transfer.
                        if let Some(ctl) = urgent_ctl.clone().filter(|c| !c.dial_blocked()) {
                            let on_fail = urgent_call::not_answered_turn(rt.lang(), rt.is_assistant_style(), rt.caller_owner(rt.lang()));
                            let on_callback = urgent_call::callback_turn(rt.lang(), rt.is_assistant_style(), rt.caller_owner(rt.lang()));
                            let use_local_prompt = ctl.takeover_here();
                            let can_allow = ctl
                                .limit_key()
                                .is_none_or(|k| urgent_call::stranger_dials().take(k, std::time::Instant::now()));
                            if use_local_prompt {
                                if can_allow {
                                    call_snap::spawn_in_scope(run_local_urgent_prompt(
                                        sink.clone(),
                                        serial.clone(),
                                        caller_num.clone(),
                                        ct_name.clone().unwrap_or_default(),
                                        reason.clone(),
                                        ctl,
                                        active_call.clone(),
                                        media_call_guard.clone(),
                                        play_head.clone(),
                                        delivered_bytes.clone(),
                                        on_fail,
                                        on_callback,
                                        urgent_coord_w.clone(),
                                        transcript_w.clone(),
                                    ));
                                } else {
                                    info!("Standalone urgent prompt: stranger dial limit active serial={serial} — alert only");
                                    ctl.block_dial();
                                    if ctl.hold_said_at().is_some() {
                                        ctl.resume_with(on_callback);
                                    }
                                }
                            } else {
                                match urgent_call::number_to_call(&rt) {
                                    // A number not in the contacts: its allowance is used now.
                                    Some(number) if can_allow => {
                                        call_snap::spawn_in_scope(run_urgent_call(
                                            sink.clone(),
                                            state.clone(),
                                            serial.clone(),
                                            caller_num.clone(),
                                            number,
                                            ctl,
                                            active_call.clone(),
                                            media_call_guard.clone(),
                                            play_head.clone(),
                                            delivered_bytes.clone(),
                                            on_fail,
                                            on_callback,
                                            cancel.clone(),
                                            urgent_coord_w.clone(),
                                            transcript_w.clone(),
                                        ));
                                    }
                                    Some(_) => {
                                        info!("Urgent call: this number was put through less than 30 minutes ago serial={serial} — alert only");
                                        ctl.block_dial();
                                        if ctl.hold_said_at().is_some() {
                                            ctl.resume_with(on_callback);
                                        }
                                    }
                                    None => {
                                        info!("Whitelist urgent call turned off during the call serial={serial} — no call");
                                        ctl.block_dial();
                                        if ctl.hold_said_at().is_some() {
                                            ctl.resume_with(on_callback);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Record while the call is live: the summary notification is built at call_end.
                if !stall_recorded && stall_engaged.load(Ordering::Relaxed) {
                    stall_recorded = true;
                    if let Some(_lease) = media_call_guard.lease_current().await {
                        let mut slot = active_call.lock().await;
                        if let Some(c) = slot.as_mut() {
                            c.push_event("persona_stall_spam");
                        }
                    }
                }
                // How it was judged (kind of call, let go again), and judged with
                // stalling off: the record says so too.
                let judged_now = stall_judgement.lock().ok().and_then(|g| g.clone());
                let mut published: Option<(String, calls::ScamJudgement)> = None;
                if judged_now != judged_seen {
                    if let Some(j) = judged_now.clone() {
                        if let Some(_lease) = media_call_guard.lease_current().await {
                            let mut slot = active_call.lock().await;
                            if let Some(c) = slot.as_mut() {
                                if !stall_engaged.load(Ordering::Relaxed) && !c.has_event("persona_scam_detected") {
                                    c.push_event("persona_scam_detected");
                                }
                                if j.released && !c.has_event("persona_stall_released") {
                                    c.push_event("persona_stall_released");
                                }
                                c.set_scam(j.clone());
                                published = Some((c.id.clone(), j));
                            }
                        }
                    }
                    judged_seen = judged_now;
                }
                if let Some((id, j)) = published {
                    crate::live_feed::remember(&id, &j);
                    let _ = state.calls.set_live_scam(&id, &j).await;
                    send_call_verdict(&state.control, &serial, &crate::live_feed::notice(&id, &j))
                        .await;
                }
                if force_hangup.load(Ordering::Relaxed)
                    && !urgent_ctl.as_ref().is_some_and(|c| c.blocks_hangup())
                    && !urgent_call::is_takeover_active(&canonical_device_serial(&serial))
                {
                    do_gemini_goodbye_hangup(
                        &sink,
                        &state,
                        &serial,
                        &active_call,
                        &cancel,
                        &hangup_sent,
                        "goodbye",
                        play_goodbye_wav, // farewell WAV once (off in persona mode)
                        &media_call_guard,
                        &play_head,
                    )
                    .await;
                    break;
                }
                if session_done.load(Ordering::Relaxed) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
    };

    let result = match session.await {
        Ok(r) => r,
        Err(e) => Err(anyhow::anyhow!("gemini session join: {e}")),
    };
    session_done.store(true, Ordering::Relaxed);
    let delivery = match play.await {
        Ok(r) => r,
        Err(e) => Err(anyhow::anyhow!("gemini player join: {e}")),
    };
    let _ = hangup_watch.await;

    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = None;
    }
    if !media_call_guard.is_current() {
        info!("Gemini completion ignored for stale media call serial={serial}");
        return;
    }
    if urgent_call::is_takeover_active(&canonical_device_serial(&serial)) {
        info!("Gemini Live ended on owner_takeover serial={serial} — leaving call up");
        return;
    }
    // Whitelist urgent call: the phone dials the owner (or the owner is on). No
    // voicemail, fresh retry or hangup may touch this call now; a session that
    // ended while dialing leaves nobody to talk to the caller: the owner is told,
    // except when a concurrent merge or StillOnHold already resolved it.
    match finish_urgent_session_end(
        urgent_ctl.as_deref(),
        &urgent_coord,
        URGENT_END_MERGE_GRACE,
    )
    .await
    {
        UrgentEndAction::Usual => {}
        UrgentEndAction::Handed => {
            let reason = match &result {
                Ok(r) => r.as_str().to_string(),
                Err(e) => format!("{e:#}"),
            };
            info!(
                "Gemini Live ended during a whitelist urgent call serial={serial} handed=true reason={reason} — no hangup, voicemail or retry"
            );
            return;
        }
        UrgentEndAction::StillOnHold => {
            info!(
                "Gemini Live ended after unhold_failed during a whitelist urgent call serial={serial} — owner already alerted (StillOnHold), no duplicate AiEnded"
            );
            return;
        }
        UrgentEndAction::AlertAiEnded => {
            let reason = match &result {
                Ok(r) => r.as_str().to_string(),
                Err(e) => format!("{e:#}"),
            };
            info!(
                "Gemini Live ended during a whitelist urgent call serial={serial} handed=false reason={reason} — no hangup, voicemail or retry"
            );
            push_call_events(&active_call, &media_call_guard, &["whitelist_urgent_call_ai_ended".to_string()]).await;
            let caller_num = caller_at_end.lock().map(|g| g.clone()).unwrap_or_default();
            send_urgent_call_alert(&state, &serial, &caller_num, urgent_call::Alert::AiEnded).await;
            return;
        }
    }
    // A Gemini session that got through its setup is not the failure an earlier one left.
    if setup_ready.load(Ordering::Relaxed) {
        forget_ai_fail(&serial);
    }
    match (result, delivery) {
        (_, Err(e)) => {
            warn!(
                "Gemini Live delivery failed serial={serial} err={e:#} -> auto voicemail (prewarm={prewarm})"
            );
            clear_gemini_delivery_state(
                &active_call,
                &media_call_guard,
                "gemini_delivery_fail_to_voicemail",
            )
            .await;
            if let Some((phase, busy)) = fail_vm.as_ref() {
                if !media_call_guard.is_current() {
                    return;
                }
                let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
                if !matches!(p, IvrPhase::Done | IvrPhase::Goodbye) {
                    start_voicemail_intro_for_gemini(
                        &sink,
                        &state,
                        &serial,
                        phase,
                        busy,
                        &active_call,
                        &media_call_guard,
                    );
                }
            }
        }
        (Ok(reason), Ok(stats)) if stats.bytes == 0 => {
            let was_open = audio_open.load(Ordering::Relaxed);
            if !was_open {
                // Same hand-off as a failed pickup session (the error arm below): the
                // greeting's wait may start the fallback model instead of voicemail.
                let configured = match retry_cfg.as_ref() {
                    Some(c) => c.model.clone(),
                    None => state.settings_store.snapshot().gemini_live_model.clone(),
                };
                if let (Some(to), Some(cfg)) = (note_prewarm_fallback(&serial, &configured, reason.as_str()), retry_cfg.clone()) {
                    keep_prewarm_cold_cfg(&serial, GeminiRetryCfg { model: to.to_string(), ..cfg });
                }
                connect_failed.store(true, Ordering::Relaxed);
                warn!(
                    "Gemini Live ConnectAtAnswer ended without delivered audio serial={serial} reason={} -- soft until UnmuteAfterGreet",
                    reason.as_str()
                );
            } else {
                warn!(
                    "Gemini Live ended without delivered audio serial={serial} reason={} frames={} turns={} -> auto voicemail",
                    reason.as_str(), stats.frames, stats.turns
                );
                let ours = outbound_skips_fail_announcement(&active_call).await;
                if let Some(cfg) = retry_cfg.clone().filter(|_| !ours) {
                    if spawn_gemini_fresh_retry(
                        &sink,
                        &state,
                        &serial,
                        &active_call,
                        &cancel,
                        &gemini_uplink_tx,
                        &gemini_transcript,
                        cfg,
                        sample_rate,
                        &audio_open,
                        &audio_opened_at,
                        &setup_ready,
                        &connect_failed,
                        fail_vm.clone(),
                        goodbye_hangup_delay_ms,
                        &media_call_guard,
                        persona,
                        reason.as_str(),
                        true,
                        true,
                    ) {
                        return;
                    }
                }
                clear_gemini_delivery_state(
                    &active_call,
                    &media_call_guard,
                    "gemini_zero_delivery_to_voicemail",
                )
                .await;
                if let Some((phase, busy)) = fail_vm.as_ref() {
                    if !media_call_guard.is_current() {
                        return;
                    }
                    let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
                    if !matches!(p, IvrPhase::Done | IvrPhase::Goodbye) {
                        start_voicemail_intro_for_gemini(
                            &sink,
                            &state,
                            &serial,
                            phase,
                            busy,
                            &active_call,
                            &media_call_guard,
                        );
                    }
                }
            }
        }
        (Ok(reason), Ok(stats)) => {
            info!(
                "Gemini Live session ok serial={serial} reason={} delivered_bytes={} frames={} turns={}",
                reason.as_str(),
                stats.bytes,
                stats.frames,
                stats.turns
            );
            if reason == gemini_live::SessionEndReason::IvrHangup {
                let mut slot = active_call.lock().await;
                if let Some(c) = slot.as_mut() {
                    c.push_event("ivr_hangup");
                }
            }
            // Always hangup on agent-initiated end — even if cancel raced mid-drain.
            // (Old gate `!cancel` skipped hangup after WS glitch during the goodbye, leaving line open.)
            // Whitelist urgent call: the owner is on (or being dialed): never hang up.
            let urgent_hold = urgent_ctl.as_ref().is_some_and(|c| c.blocks_hangup());
            if urgent_hold {
                info!(
                    "Gemini Live ended during a whitelist urgent call serial={serial} reason={} — call left up",
                    reason.as_str()
                );
            }
            if reason.should_play_goodbye() && !urgent_hold {
                do_gemini_goodbye_hangup(
                    &sink,
                    &state,
                    &serial,
                    &active_call,
                    &cancel,
                    &hangup_sent,
                    reason.as_str(),
                    play_goodbye_wav,
                    &media_call_guard,
                    &play_head,
                )
                .await;
            }
        }
        (Err(e), Ok(stats)) => {
            warn!(
                "Gemini Live error delivery stats serial={serial} delivered_bytes={} frames={} turns={}",
                stats.bytes, stats.frames, stats.turns
            );
            // A reached limit or a key that does not work is told apart here, where the
            // error's text is; the hangup that may follow writes it into the record.
            remember_ai_fail(&serial, &format!("{e:#}"));
            let was_open = audio_open.load(Ordering::Relaxed);
            if !was_open {
                warn!(
                    "Gemini Live ConnectAtAnswer fail serial={serial} err={e:#} — soft until UnmuteAfterGreet"
                );
                // The session opened at pickup may go on another model; one that fails
                // while the greeting's wait is on goes there too (unmute_gemini_after_greet).
                // Noted before connect_failed, which that wait reads.
                let configured = match retry_cfg.as_ref() {
                    Some(c) => c.model.clone(),
                    None => state.settings_store.snapshot().gemini_live_model.clone(),
                };
                let to = note_prewarm_fallback(&serial, &configured, &format!("{e:#}"));
                if let Some(cfg) = retry_cfg.clone() {
                    match to {
                        Some(to) => keep_prewarm_cold_cfg(&serial, GeminiRetryCfg { model: to.to_string(), ..cfg }),
                        // A call we placed is tried again on the model it has, whatever broke.
                        None if outbound_skips_fail_announcement(&active_call).await => keep_prewarm_cold_cfg(&serial, cfg),
                        None => {}
                    }
                }
                connect_failed.store(true, Ordering::Relaxed);
            } else if !cancel.load(Ordering::Relaxed) {
                warn!(
                    "Gemini Live session failed serial={serial} err={e:#} → auto voicemail (prewarm={prewarm})"
                );
                if stats.bytes == 0 {
                    if let Some(cfg) = retry_cfg.clone() {
                        let why = format!("{e:#}");
                        if spawn_gemini_fresh_retry(
                            &sink,
                            &state,
                            &serial,
                            &active_call,
                            &cancel,
                            &gemini_uplink_tx,
                            &gemini_transcript,
                            cfg,
                            sample_rate,
                            &audio_open,
                            &audio_opened_at,
                            &setup_ready,
                            &connect_failed,
                            fail_vm.clone(),
                            goodbye_hangup_delay_ms,
                            &media_call_guard,
                            persona,
                            &why,
                            false,
                            true,
                        ) {
                            return;
                        }
                    }
                }
                clear_gemini_delivery_state(
                    &active_call,
                    &media_call_guard,
                    "gemini_fail_to_voicemail",
                )
                .await;
                if let Some((phase, busy)) = fail_vm.as_ref() {
                    if !media_call_guard.is_current() {
                        return;
                    }
                    start_voicemail_intro_for_gemini(
                        &sink,
                        &state,
                        &serial,
                        phase,
                        busy,
                        &active_call,
                        &media_call_guard,
                    );
                }
            }
        }
    }
}

/// One fresh Live socket after a session that never delivered audio.
///
/// Seen on a real call: Gemini answered the kick with a 「喂？你好。」 transcript and
/// 0 audio, the same-socket re-kick did the same, and persona mode hung up after 5 s
/// of silence. A new session a few minutes later worked —
/// so retry once on a new WS (same call, same cancel flag + uplink slot, so a
/// hangup still tears it down). Returns false when the call is no longer in
/// LiveAi (caller hung up / goodbye) — the caller then runs the old fallback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_gemini_fresh_retry(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    active_call: &ActiveCallSlot,
    cancel: &Arc<AtomicBool>,
    gemini_uplink_tx: &Arc<std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    gemini_transcript: &Arc<std::sync::Mutex<String>>,
    cfg: GeminiRetryCfg,
    sample_rate: u32,
    audio_open: &Arc<AtomicBool>,
    audio_opened_at: &GeminiAudioOpenedAt,
    setup_ready: &Arc<AtomicBool>,
    connect_failed: &Arc<AtomicBool>,
    fail_vm: Option<(Arc<std::sync::Mutex<IvrPhase>>, Arc<Mutex<()>>)>,
    goodbye_hangup_delay_ms: u64,
    media_call_guard: &MediaCallGuard,
    persona: bool,
    why: &str,
    no_audio: bool,
    pick_model: bool,
) -> bool {
    if cancel.load(Ordering::Relaxed) || !media_call_guard.is_current() {
        return false;
    }
    let Some((phase, busy)) = fail_vm else {
        return false;
    };
    {
        let p = *phase.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(p, IvrPhase::LiveAi) {
            info!("Gemini fresh retry skipped serial={serial} phase={p:?}");
            return false;
        }
    }
    let (up_tx, up_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    if let Ok(mut g) = gemini_uplink_tx.lock() {
        *g = Some(up_tx);
    }
    // The dead session's transcript is text the caller never heard.
    if let Ok(mut g) = gemini_transcript.lock() {
        g.clear();
    }
    // Cold path on the new socket: dialogue open immediately, kick after setup.
    setup_ready.store(false, Ordering::Relaxed);
    connect_failed.store(false, Ordering::Relaxed);
    if let Ok(mut t) = audio_opened_at.lock() {
        *t = Some(tokio::time::Instant::now());
    }
    audio_open.store(true, Ordering::Relaxed);
    // The try goes on another model for this call only when a known model failed
    // (gemini_live::per_call_fallback_model: 4 → 3.8 while 3.8 is offered, else
    // 4 again; a gone 3.8 → 4, the extended-thinking model → 3.8: it answers the
    // opening with text only more often). A model Bageo does not know by name
    // keeps the old rule: a thinking one's last try goes on the stall model.
    // `pick_model` false: the caller already picked it (a failed pickup
    // session's fallback).
    let mut cfg = cfg;
    match pick_model.then(|| gemini_live::per_call_fallback_model(&cfg.model, why)) {
        None => {}
        Some(Some(to)) => {
            log_per_call_model(serial, &cfg.model, to, gemini_live::per_call_fallback_kind(why, no_audio));
            cfg.model = to.to_string();
        }
        Some(None) if gemini_live::live_family(&cfg.model) == gemini_live::LiveFamily::Other => {
            let fallback = state.settings_store.snapshot().gemini_stall_model.trim().to_string();
            if gemini_live::live_thinking_level(&cfg.model, "").is_some() && !fallback.is_empty() {
                cfg.model = fallback;
            }
        }
        Some(None) => {}
    }
    warn!(
        "Gemini Live no audio delivered serial={serial} why={why} → fresh Live session (1 retry, new WS) model={}",
        cfg.model
    );

    let sink = sink.clone();
    let state = state.clone();
    let serial = serial.to_string();
    let active_call = active_call.clone();
    let cancel = cancel.clone();
    let gemini_uplink_tx = gemini_uplink_tx.clone();
    let gemini_transcript = gemini_transcript.clone();
    let audio_open = audio_open.clone();
    let audio_opened_at = audio_opened_at.clone();
    let setup_ready = setup_ready.clone();
    let connect_failed = connect_failed.clone();
    let media_call_guard = media_call_guard.clone();
    let fut = async move {
        {
            let Some(_lease) = media_call_guard.lease_current().await else {
                return;
            };
            let mut slot = active_call.lock().await;
            if let Some(c) = slot.as_mut() {
                c.set_tts_outbound_active(false);
                c.set_ai_segment_active(true);
                c.push_event("gemini_zero_audio_reconnect");
            }
        }
        spawn_gemini_session_tasks(
            sink,
            state,
            serial,
            active_call,
            cancel,
            up_rx,
            gemini_uplink_tx,
            gemini_transcript,
            cfg.api_key,
            cfg.model,
            Some(cfg.system),
            sample_rate,
            audio_open,
            audio_opened_at,
            setup_ready,
            connect_failed,
            false, // not a prewarm: audio already open
            Some((phase, busy)),
            cfg.voice_name,
            goodbye_hangup_delay_ms,
            media_call_guard,
            persona,
            false, // no second retry → old fallback (persona-mode hangup + notification)
            cfg.caller_id,
        )
        .await;
    };
    // Boxed + Send: this fn is reached from inside `spawn_gemini_session_tasks`.
    let fut: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> = Box::pin(fut);
    // The retry goes on with the call's data (this runs in the call's scope).
    call_snap::spawn_in_scope(fut);
    true
}

pub(crate) async fn clear_gemini_delivery_state(
    active_call: &ActiveCallSlot,
    media_call_guard: &MediaCallGuard,
    event: &str,
) {
    let Some(_lease) = media_call_guard.lease_current().await else {
        return;
    };
    let mut slot = active_call.lock().await;
    if let Some(call) = slot.as_mut() {
        call.set_tts_outbound_active(false);
        call.set_ai_segment_active(false);
        call.push_event(event);
    }
}

pub(crate) async fn wait_play_head_drain(play_head: &gemini_live::DownlinkPlayHead, serial: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if play_head.is_drained_slack(gemini_live::PLAYER_DRAIN_SLACK_BYTES) {
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            warn!(
                "Goodbye WAV drain wait timeout serial={serial} queued={} outbound={} — playing WAV anyway"
            , play_head.queued(), play_head.is_outbound());
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Clone goodbye WAV (optional) + WS hangup ×3. Idempotent via `hangup_sent`.
/// Waits for the Gemini player to drain the current turn before WAV / hangup.
pub(crate) async fn do_gemini_goodbye_hangup(
    sink: &WsSink,
    state: &AppState,
    serial: &str,
    active_call: &ActiveCallSlot,
    cancel: &Arc<AtomicBool>,
    hangup_sent: &Arc<AtomicBool>,
    end_reason: &str,
    play_wav: bool,
    media_call_guard: &MediaCallGuard,
    play_head: &Arc<gemini_live::DownlinkPlayHead>,
) {
    if !media_call_guard.is_current() {
        info!("Gemini goodbye skipped for stale media call serial={serial}");
        return;
    }
    if hangup_sent.swap(true, Ordering::Relaxed) {
        return;
    }
    wait_play_head_drain(play_head.as_ref(), serial).await;
    if !media_call_guard.is_current() {
        return;
    }
    cancel.store(true, Ordering::Relaxed);
    let bye = state
        .ivr_goodbye_pcm
        .as_ref()
        .map(|p| p.as_ref().clone())
        .unwrap_or_default();
    let spoken = state.settings.ivr_goodbye_text.clone();
    info!(
        "Goodbye detected → hangup serial={serial} reason={end_reason} play_wav={play_wav} pcm_bytes={}",
        bye.len()
    );
    if play_wav {
        let _ = send_gemini_media_json(
            sink,
            json!({
                "type": "reply_text",
                "text": spoken,
                "source": "gemini_end_goodbye",
                "end_reason": end_reason,
            }),
            "goodbye reply_text",
            media_call_guard,
        )
        .await;
    }
    if !media_call_guard.is_current() {
        return;
    }
    if play_wav && !bye.is_empty() {
        let _ = send_tts_pcm_guarded(
            sink,
            state,
            &bye,
            active_call,
            "ivr_goodbye_wav",
            None,
            Some(media_call_guard),
        )
        .await;
    }
    if !media_call_guard.is_current() {
        return;
    }
    // Hangup always (3 retries) — Android LiveAi must receive disconnect.
    let hangup_reason = format!("gemini_live_{end_reason}");
    send_hangup_with_retries(sink, serial, &hangup_reason, 3, Some(media_call_guard)).await;
}

/// Send WS hangup several times (bridge / phone may drop one packet).
pub(crate) async fn send_hangup_with_retries(
    sink: &WsSink,
    serial: &str,
    reason: &str,
    attempts: u32,
    media_call_guard: Option<&MediaCallGuard>,
) {
    let attempts = attempts.max(1);
    for i in 1..=attempts {
        if media_call_guard
            .map(|guard| !guard.is_current())
            .unwrap_or(false)
        {
            info!("hangup retries stopped for stale media call serial={serial} reason={reason}");
            return;
        }
        if i == 1 {
            // Noted before it goes: the phone's call_end can come right after.
            ended_by::note_hangup_sent(serial, reason);
        }
        let payload = json!({
            "type": "hangup",
            "reason": reason,
            "serial": serial,
            "attempt": i,
        });
        let sent = if media_call_guard.is_some() {
            send_gemini_media_json(
                sink,
                payload,
                "hangup",
                media_call_guard.expect("guarded hangup"),
            )
            .await
        } else {
            send_json(sink, payload).await
        };
        match sent {
            Ok(()) => {
                info!("hangup sent serial={serial} reason={reason} attempt={i}/{attempts}");
            }
            Err(e) => {
                warn!("hangup send fail serial={serial} attempt={i}/{attempts}: {e:#}");
            }
        }
        if i < attempts {
            tokio::time::sleep(Duration::from_millis(280)).await;
        }
    }
}

/// A call's label goes to that call's phone only (its control connection, by
/// the call's serial or the app it belongs to), and never to a connection that
/// did not prove itself. False: that phone is not there.
pub(crate) async fn send_call_verdict(
    control: &ControlRegistry,
    serial: &str,
    notice: &Value,
) -> bool {
    if control.send_control_json_to(serial, notice).await {
        return true;
    }
    let own = canonical_device_serial(serial);
    own != serial && control.send_control_json_to(&own, notice).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callback::test_socket;

    #[tokio::test]
    async fn a_call_verdict_goes_to_its_own_checked_phone_only() {
        let reg = ControlRegistry::default();
        let (mine, mut my_phone) = test_socket::phone_socket().await;
        let (other, mut other_phone) = test_socket::phone_socket().await;
        let (unchecked, mut unchecked_phone) = test_socket::phone_socket().await;
        reg.register_phone("pixel-verdict-a".into(), mine, true)
            .await;
        reg.register_phone("pixel-verdict-b".into(), other, true)
            .await;
        reg.register_phone("pixel-verdict-c".into(), unchecked, false)
            .await;
        let j = calls::ScamJudgement {
            kind: "scam".into(),
            ..Default::default()
        };
        let notice = crate::live_feed::notice("call-1", &j);
        assert!(send_call_verdict(&reg, "pixel-verdict-a", &notice).await);
        let got = test_socket::next_json(&mut my_phone, Duration::from_secs(2))
            .await
            .expect("its verdict");
        assert_eq!(got["type"], "call_verdict");
        assert_eq!(got["call_id"], "call-1");
        assert!(
            test_socket::next_json(&mut other_phone, Duration::from_millis(80))
                .await
                .is_none()
        );
        assert!(
            test_socket::next_json(&mut unchecked_phone, Duration::from_millis(80))
                .await
                .is_none()
        );
        assert!(!send_call_verdict(&reg, "pixel-verdict-c", &notice).await);
        assert!(
            test_socket::next_json(&mut unchecked_phone, Duration::from_millis(80))
                .await
                .is_none()
        );
        assert!(
            test_socket::next_json(&mut other_phone, Duration::from_millis(80))
                .await
                .is_none()
        );
        assert!(!send_call_verdict(&reg, "pixel-not-here", &notice).await);
    }

    /// The screening side of a phone (`pixel-10…`) reaches the app's own connection.
    #[tokio::test]
    async fn a_call_verdict_from_the_screening_side_reaches_its_app() {
        let reg = ControlRegistry::default();
        let (app, mut app_phone) = test_socket::phone_socket().await;
        reg.register_phone("pixel-10254".into(), app, true).await;
        let notice = crate::live_feed::notice(
            "call-2",
            &calls::ScamJudgement {
                kind: "sales".into(),
                ..Default::default()
            },
        );
        assert!(send_call_verdict(&reg, "pixel-1010254", &notice).await);
        let got = test_socket::next_json(&mut app_phone, Duration::from_secs(2))
            .await
            .expect("verdict");
        assert_eq!(got["call_id"], "call-2");
    }
}
