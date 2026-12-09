// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Whitelist urgent call: dial the owner, keep the line, or hand it back.
//! Moved out of the crate root. Function bodies are unchanged.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tracing::{info, warn};

use super::super::{
    call_sim_country, canonical_device_serial, contacts, display_caller_id, gemini_live, locale, notify, push_call_events,
    send_gemini_media_json, send_hangup_with_retries, urgent_call, ActiveCallSlot, AppState, MediaCallGuard, WsSink,
};

fn urgent_call_failed_events(reason: &str) -> Vec<String> {
    vec![
        "whitelist_urgent_call_failed".to_string(),
        format!("whitelist_urgent_call_failed:{reason}"),
    ]
}

/// Whitelist urgent call: something the AI cannot fix (it dropped off while the
/// owner was dialed, or the caller is stuck on hold): tell the owner at once.
pub(crate) async fn send_urgent_call_alert(state: &AppState, serial: &str, caller_num: &str, alert: urgent_call::Alert) {
    let http = state.http.clone();
    let rt = state.settings_store.snapshot();
    let settings = rt.effective(&state.settings);
    let sim = call_sim_country(serial);
    let ct_name = contacts::lookup(caller_num, sim.as_deref()).map(|c| c.name);
    let caller_disp = contacts::named_number(&display_caller_id(caller_num), ct_name.as_deref());
    let lang = locale::notify_lang();
    let p = locale::words(lang);
    let title = urgent_call::alert_title(lang);
    let text = format!(
        "{title}\n{}: {caller_disp}\n{}: {}\n{}",
        p.s_caller,
        p.n_phone,
        notify::device_label(serial),
        urgent_call::alert_line(alert, lang)
    );
    info!("Whitelist urgent call: alert {alert:?} serial={serial}");
    tokio::spawn(async move {
        let _ = notify::send_text_alert(&http, &settings, "whitelist_urgent_transfer", title, &text).await;
    });
}

/// Whitelist urgent call (`whitelist_mode` emergency with the owner's number set). Dials only once the
/// AI has said its hold-on line (from its own words) and that line has played
/// (hold cuts this call's audio for the caller); the owner's number must pass the
/// errands check. Then the phone dials from this call's SIM and merges; the call
/// is handed over, or the AI comes back (the owner did not answer / will call
/// back), or the owner is alerted when the AI cannot talk. Nothing here hangs the
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrgentCallOutcome {
    Pending,
    Merged,
    StillOnHold,
    Failed,
}

#[derive(Clone)]
pub(crate) struct UrgentCallCoord {
    tx: tokio::sync::watch::Sender<UrgentCallOutcome>,
}

impl UrgentCallCoord {
    pub(crate) fn new() -> Self {
        let (tx, _) = tokio::sync::watch::channel(UrgentCallOutcome::Pending);
        Self { tx }
    }

    pub(crate) fn set(&self, outcome: UrgentCallOutcome) {
        self.tx.send_if_modified(|cur| {
            if *cur == outcome {
                false
            } else {
                *cur = outcome;
                true
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn outcome(&self) -> UrgentCallOutcome {
        *self.tx.borrow()
    }

    fn subscribe(&self) -> tokio::sync::watch::Receiver<UrgentCallOutcome> {
        self.tx.subscribe()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrgentEndAction {
    Usual,
    Handed,
    StillOnHold,
    AlertAiEnded,
}

pub(crate) const URGENT_END_MERGE_GRACE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrgentFailureDisposition {
    StillOnHold,
    SessionGoneHangup,
    ResumeAi,
}

pub(crate) async fn handle_urgent_call_failure_disposition(
    sink: &WsSink,
    serial: &str,
    reason: &str,
    ctl: &urgent_call::CallCtl,
    cancel: &AtomicBool,
    urgent_coord: &UrgentCallCoord,
    media_call_guard: &MediaCallGuard,
) -> UrgentFailureDisposition {
    if reason == "unhold_failed" {
        urgent_coord.set(UrgentCallOutcome::StillOnHold);
        cancel.store(true, Ordering::Relaxed);
        return UrgentFailureDisposition::StillOnHold;
    }
    if ctl.session_gone() && reason != "call_ended" {
        urgent_coord.set(UrgentCallOutcome::Failed);
        cancel.store(true, Ordering::Relaxed);
        send_hangup_with_retries(
            sink,
            serial,
            "urgent_call_ai_gone",
            2,
            Some(media_call_guard),
        )
        .await;
        return UrgentFailureDisposition::SessionGoneHangup;
    }
    UrgentFailureDisposition::ResumeAi
}

pub(crate) async fn finish_urgent_session_end(
    ctl: Option<&urgent_call::CallCtl>,
    urgent_coord: &UrgentCallCoord,
    grace: Duration,
) -> UrgentEndAction {
    let Some(ctl) = ctl else {
        return UrgentEndAction::Usual;
    };
    let end = urgent_call::on_session_end(Some(ctl));
    if end == urgent_call::SessionEnd::Usual {
        return UrgentEndAction::Usual;
    }
    if end == urgent_call::SessionEnd::LeaveUp {
        return UrgentEndAction::Handed;
    }
    let mut rx = urgent_coord.subscribe();
    let deadline = tokio::time::Instant::now() + grace;
    loop {
        if ctl.is_handed() || *rx.borrow() == UrgentCallOutcome::Merged {
            ctl.hand_over();
            return UrgentEndAction::Handed;
        }
        if *rx.borrow() == UrgentCallOutcome::StillOnHold {
            return UrgentEndAction::StillOnHold;
        }
        match urgent_call::on_session_end(Some(ctl)) {
            urgent_call::SessionEnd::Usual => return UrgentEndAction::Usual,
            urgent_call::SessionEnd::LeaveUp => return UrgentEndAction::Handed,
            urgent_call::SessionEnd::LeaveUpAndAlert => {}
        }
        if *rx.borrow() == UrgentCallOutcome::Failed || tokio::time::Instant::now() >= deadline {
            break;
        }
        if tokio::time::timeout_at(deadline, rx.changed()).await.is_err() {
            break;
        }
    }
    if ctl.is_handed() || *rx.borrow() == UrgentCallOutcome::Merged {
        ctl.hand_over();
        return UrgentEndAction::Handed;
    }
    if *rx.borrow() == UrgentCallOutcome::StillOnHold {
        return UrgentEndAction::StillOnHold;
    }
    if urgent_call::on_session_end(Some(ctl)) == urgent_call::SessionEnd::Usual {
        return UrgentEndAction::Usual;
    }
    ctl.mark_session_gone();
    UrgentEndAction::AlertAiEnded
}

/// Standalone phone local urgent prompt: waits for the AI's hold-on line, pauses AI
/// audio, and asks the local phone UI to pop up an urgent takeover screen.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_local_urgent_prompt(
    sink: WsSink,
    serial: String,
    caller_num: String,
    caller_name: String,
    reason: String,
    ctl: Arc<urgent_call::CallCtl>,
    active_call: ActiveCallSlot,
    media_call_guard: MediaCallGuard,
    play_head: Arc<gemini_live::DownlinkPlayHead>,
    delivered_bytes: Arc<AtomicU64>,
    on_fail: String,
    on_callback: String,
    urgent_coord: UrgentCallCoord,
    transcript: Arc<std::sync::Mutex<String>>,
) {
    let scam_words = || {
        transcript
            .lock()
            .map(|g| urgent_call::scam_words_stop_dial(&g))
            .unwrap_or(false)
    };
    let canon = canonical_device_serial(&serial);
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !media_call_guard.is_current() || urgent_call::is_takeover_active(&canon) {
            if urgent_call::is_takeover_active(&canon) {
                ctl.hand_over();
                urgent_coord.set(UrgentCallOutcome::Merged);
            } else {
                urgent_coord.set(UrgentCallOutcome::Failed);
            }
            return;
        }
        if ctl.dial_blocked() {
            urgent_coord.set(UrgentCallOutcome::Failed);
            return;
        }
        let Some((said_at, base_bytes)) = ctl.hold_said() else {
            continue;
        };
        let since_said = said_at.elapsed();
        if since_said >= urgent_call::HOLD_LINE_MAX_WAIT {
            break;
        }
        if since_said < Duration::from_millis(600) {
            continue;
        }
        let spoke = delivered_bytes.load(Ordering::Relaxed) > base_bytes;
        if spoke && !play_head.generating() && !play_head.ai_audible(Duration::from_millis(400)) {
            break;
        }
    }
    if scam_words() {
        ctl.block_dial();
        urgent_coord.set(UrgentCallOutcome::Failed);
        push_call_events(&active_call, &media_call_guard, &urgent_call_failed_events(urgent_call::SCAM_WORDS)).await;
        ctl.resume_with(on_callback);
        return;
    }
    if !ctl.block_dial() {
        urgent_coord.set(UrgentCallOutcome::Failed);
        return;
    }
    ctl.pause();
    let id = format!("urgent-local-{}", chrono::Utc::now().timestamp_millis());
    let mut rx = urgent_call::register(&id);
    info!("Standalone urgent call prompt id={id} serial={serial} caller={}", urgent_call::masked(&caller_num));
    let payload = urgent_call::local_urgent_prompt_payload(&id, &caller_num, &caller_name, &reason);
    let sent = send_gemini_media_json(&sink, payload, "owner_urgent_prompt", &media_call_guard).await;
    let outcome = match sent {
        Err(e) => {
            warn!("Standalone owner_urgent_prompt send failed id={id}: {e:#}");
            Err("send_failed".to_string())
        }
        Ok(()) => {
            let deadline = tokio::time::Instant::now() + urgent_call::OWNER_ANSWER_TIMEOUT;
            loop {
                if !media_call_guard.is_current() {
                    break Err("call_ended".to_string());
                }
                if urgent_call::is_takeover_active(&canon) {
                    break Ok(());
                }
                if scam_words() {
                    break Err(urgent_call::SCAM_WORDS.to_string());
                }
                if tokio::time::Instant::now() >= deadline {
                    break Err("no_answer".to_string());
                }
                match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                    Ok(Some(urgent_call::Report::Merged)) => break Ok(()),
                    Ok(Some(urgent_call::Report::Failed(r))) => break Err(r),
                    Ok(Some(_)) => {}
                    Ok(None) => break Err("no_answer".to_string()),
                    Err(_) => {}
                }
            }
        }
    };
    urgent_call::unregister(&id);
    match outcome {
        Ok(()) => {
            ctl.hand_over();
            urgent_coord.set(UrgentCallOutcome::Merged);
            push_call_events(&active_call, &media_call_guard, &["whitelist_urgent_local_takeover".to_string()]).await;
            info!("Standalone urgent prompt taken over by owner id={id} serial={serial}");
        }
        Err(reason_err) => {
            if reason_err != "call_ended" && media_call_guard.is_current() && !urgent_call::is_takeover_active(&canon) {
                push_call_events(&active_call, &media_call_guard, &urgent_call_failed_events(&reason_err)).await;
                ctl.resume_with(if reason_err == urgent_call::SCAM_WORDS { on_callback } else { on_fail });
            }
            urgent_coord.set(UrgentCallOutcome::Failed);
        }
    }
}

/// call up.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_urgent_call(
    sink: WsSink,
    state: AppState,
    serial: String,
    caller_num: String,
    number: String,
    ctl: Arc<urgent_call::CallCtl>,
    active_call: ActiveCallSlot,
    media_call_guard: MediaCallGuard,
    play_head: Arc<gemini_live::DownlinkPlayHead>,
    delivered_bytes: Arc<AtomicU64>,
    on_fail: String,
    on_callback: String,
    cancel: Arc<AtomicBool>,
    urgent_coord: UrgentCallCoord,
    transcript: Arc<std::sync::Mutex<String>>,
) {
    // Words only scammers say anywhere in the call (a spoofed saved number asking
    // for a code): no call to the owner, or the one ringing is called off.
    let scam_words = || {
        transcript
            .lock()
            .map(|g| urgent_call::scam_words_stop_dial(&g))
            .unwrap_or(false)
    };
    // Wait until the AI has said its hold-on line (whenever in the call that happens),
    // and that line has finished playing out on the phone.
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !media_call_guard.is_current() {
            urgent_coord.set(UrgentCallOutcome::Failed);
            info!("Whitelist urgent call: call over before dialing serial={serial}");
            return;
        }
        if ctl.dial_blocked() {
            urgent_coord.set(UrgentCallOutcome::Failed);
            info!("Whitelist urgent call: no call any more on this call serial={serial}");
            return;
        }
        let Some((said_at, base_bytes)) = ctl.hold_said() else {
            continue;
        };
        let since_said = said_at.elapsed();
        if since_said >= urgent_call::HOLD_LINE_MAX_WAIT {
            info!(
                "Whitelist urgent call: hold-on line said {}s ago, dialing now serial={serial}",
                since_said.as_secs()
            );
            break;
        }
        if since_said < Duration::from_millis(600) {
            continue;
        }
        let spoke = delivered_bytes.load(Ordering::Relaxed) > base_bytes;
        if spoke && !play_head.generating() && !play_head.ai_audible(Duration::from_millis(400)) {
            info!(
                "Whitelist urgent call: hold-on line said and played ({}ms after hold-on) serial={serial}",
                since_said.as_millis()
            );
            break;
        }
    }
    if scam_words() {
        warn!("Whitelist urgent call: the caller said words only scammers say serial={serial} — no call to the owner");
        ctl.block_dial();
        urgent_coord.set(UrgentCallOutcome::Failed);
        push_call_events(&active_call, &media_call_guard, &urgent_call_failed_events(urgent_call::SCAM_WORDS)).await;
        // The AI said its hold-on line and is waiting for the next instruction.
        ctl.resume_with(on_callback);
        return;
    }
    let sim = call_sim_country(&serial);
    // SIM unknown: a number without a country code reads as the owner's country's.
    let home_code = state.settings_store.snapshot().effective_country_code();
    let number = match urgent_call::check_owner_number(&number, sim.as_deref(), &home_code) {
        Ok(n) => n,
        Err(why) => {
            warn!(
                "Whitelist urgent call: owner number {} not dialable ({why}) serial={serial} — alert only",
                urgent_call::masked(&number)
            );
            ctl.block_dial();
            urgent_coord.set(UrgentCallOutcome::Failed);
            push_call_events(&active_call, &media_call_guard, &urgent_call_failed_events("bad_number")).await;
            // The AI said its hold-on line and is waiting for the next instruction.
            ctl.resume_with(on_callback);
            return;
        }
    };
    if !ctl.block_dial() {
        urgent_coord.set(UrgentCallOutcome::Failed);
        return;
    }
    ctl.pause();
    // Any new media hello / ring on this phone is the merge at work, not a new call.
    urgent_call::mark_owner_on_call(&canonical_device_serial(&serial));
    let id = format!("urgent-{}", chrono::Utc::now().timestamp_millis());
    let mut rx = urgent_call::register(&id);
    let mut tracker = urgent_call::Tracker::default();
    info!(
        "Whitelist urgent call: add_call id={id} serial={serial} number={} — AI paused",
        urgent_call::masked(&number)
    );
    let sent = send_gemini_media_json(&sink, urgent_call::add_call_payload(&id, &number), "add_call", &media_call_guard).await;
    let mut step = match sent {
        Err(e) => {
            warn!("Whitelist urgent call: add_call not sent id={id} serial={serial}: {e:#}");
            urgent_call::Step::Failed("send_failed".to_string())
        }
        Ok(()) => {
            let start = tokio::time::Instant::now();
            let deadline = start + urgent_call::RESULT_WAIT;
            let mut heard = false;
            loop {
                if !media_call_guard.is_current() {
                    break urgent_call::Step::Failed("call_ended".to_string());
                }
                // Not merged yet: words only scammers say call it off.
                if scam_words() {
                    warn!("Whitelist urgent call: the caller said words only scammers say id={id} serial={serial} — calling it off");
                    break urgent_call::Step::Failed(urgent_call::SCAM_WORDS.to_string());
                }
                let now = tokio::time::Instant::now();
                if !heard && now >= start + urgent_call::DIAL_ACK_WAIT {
                    warn!(
                        "Whitelist urgent call: nothing from the phone in {}s id={id} serial={serial} — its app does not dial (older version?)",
                        urgent_call::DIAL_ACK_WAIT.as_secs()
                    );
                    tracker.on_timeout();
                    break urgent_call::Step::Failed("no_dial_ack".to_string());
                }
                if now >= deadline {
                    break tracker.on_timeout();
                }
                match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                    Ok(Some(report)) => {
                        heard = true;
                        info!("Whitelist urgent call: id={id} serial={serial} phone says {report:?}");
                        match tracker.on_report(report) {
                            urgent_call::Step::Wait => {}
                            settled => break settled,
                        }
                    }
                    Ok(None) => break tracker.on_timeout(),
                    Err(_) => {}
                }
            }
        }
    };
    // No final result: the phone ends its second call and takes this one off hold
    // (merged already: it says so).
    let unsettled = matches!(&step, urgent_call::Step::Failed(r)
        if matches!(r.as_str(), "no_dial_ack" | "no_result" | "merge_timeout" | "phone_no_reply") || r == urgent_call::SCAM_WORDS);
    if unsettled && media_call_guard.is_current() {
        if let Err(e) = send_gemini_media_json(&sink, urgent_call::abort_payload(&id), "add_call_abort", &media_call_guard).await {
            warn!("Whitelist urgent call: add_call_abort not sent id={id}: {e:#}");
        }
        let until = tokio::time::Instant::now() + urgent_call::ABORT_WAIT;
        while let Ok(Some(report)) = tokio::time::timeout_at(until, rx.recv()).await {
            info!("Whitelist urgent call: id={id} serial={serial} after abort phone says {report:?}");
            match report {
                urgent_call::Report::Merged => {
                    step = urgent_call::Step::Merged;
                    break;
                }
                urgent_call::Report::Failed(r) if r == "unhold_failed" => {
                    step = urgent_call::Step::Failed(r);
                    break;
                }
                urgent_call::Report::Failed(_) => break,
                _ => {}
            }
        }
    }
    let reason = match &step {
        urgent_call::Step::Merged => None,
        urgent_call::Step::Failed(r) => Some(r.clone()),
        urgent_call::Step::Wait => Some("unknown".to_string()),
    };
    // Not merged (the caller hung up, the caller is still on hold, the AI's
    // session is gone, or the AI is back): this phone's next calls are the AI's
    // again, not the owner's call for up to three hours.
    settle_owner_mark(&canonical_device_serial(&serial), reason.as_deref());
    match reason {
        None => {
            // Mark handed/merged before any .await so a concurrent Gemini WS close
            // cannot emit a false Alert::AiEnded.
            ctl.hand_over();
            urgent_coord.set(UrgentCallOutcome::Merged);
            urgent_call::unregister(&id);
            push_call_events(&active_call, &media_call_guard, &["whitelist_urgent_call_merged".to_string()]).await;
            info!("Whitelist urgent call merged id={id} serial={serial} — the AI leaves, the call stays up");
        }
        Some(reason) if reason == "call_ended" => {
            urgent_coord.set(UrgentCallOutcome::Failed);
            urgent_call::unregister(&id);
            info!("Whitelist urgent call: call over id={id} serial={serial}");
        }
        Some(reason) => {
            if reason == "unhold_failed" {
                urgent_coord.set(UrgentCallOutcome::StillOnHold);
                cancel.store(true, Ordering::Relaxed);
            }
            push_call_events(&active_call, &media_call_guard, &urgent_call_failed_events(&reason)).await;
            match handle_urgent_call_failure_disposition(
                &sink,
                &serial,
                &reason,
                &ctl,
                &cancel,
                &urgent_coord,
                &media_call_guard,
            )
            .await
            {
                UrgentFailureDisposition::StillOnHold => {
                    // The AI would talk into a held call: it stays quiet, the owner is told.
                    urgent_call::unregister(&id);
                    warn!("Whitelist urgent call: caller still on hold id={id} serial={serial} — owner alerted, AI stays quiet");
                    send_urgent_call_alert(&state, &serial, &caller_num, urgent_call::Alert::StillOnHold).await;
                    return;
                }
                UrgentFailureDisposition::SessionGoneHangup => {
                    urgent_call::unregister(&id);
                    info!("Whitelist urgent call failed id={id} serial={serial} reason={reason} — no AI left (owner was alerted), sent hangup");
                    return;
                }
                UrgentFailureDisposition::ResumeAi => {}
            }
            info!("Whitelist urgent call failed id={id} serial={serial} reason={reason} — the AI is back");
            // Not dialed through (no answer from the phone, or called off for words
            // only scammers say): the owner will call back, not "did not answer".
            ctl.resume_with(if reason == "no_dial_ack" || reason == urgent_call::SCAM_WORDS { on_callback } else { on_fail });
            urgent_coord.set(UrgentCallOutcome::Failed);
            // A merge the agent did not hear in time still hands the call over.
            if unsettled {
                let until = tokio::time::Instant::now() + urgent_call::LATE_MERGE_WAIT;
                while let Ok(Some(report)) = tokio::time::timeout_at(until, rx.recv()).await {
                    if report == urgent_call::Report::Merged && media_call_guard.is_current() {
                        warn!("Whitelist urgent call: late merge id={id} serial={serial} — the AI leaves, the call stays up");
                        ctl.hand_over();
                        urgent_coord.set(UrgentCallOutcome::Merged);
                        urgent_call::mark_owner_on_call(&canonical_device_serial(&serial));
                        push_call_events(&active_call, &media_call_guard, &["whitelist_urgent_call_merged".to_string()]).await;
                        break;
                    }
                }
            }
            urgent_call::unregister(&id);
        }
    }
}

/// After a whitelist urgent call settles on `phone`: merged (`reason` None)
/// keeps the owner-on-call mark until the phone is idle; any other end clears
/// it, so the phone's next ring goes to the AI again.
pub(crate) fn settle_owner_mark(phone: &str, reason: Option<&str>) {
    if let Some(reason) = reason {
        if urgent_call::clear_owner_on_call(phone) {
            info!("Whitelist urgent call over ({reason}) serial={phone} — owner-on-call mark cleared");
        }
    }
}
