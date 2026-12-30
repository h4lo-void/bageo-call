// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The errand call's outbound audio gate: whether the model's audio may go to
//! the other side at the one place it leaves (the media callback in
//! [`super::run_session`]). Decided by the program, never by reading the
//! model's transcript afterwards (plan §4.3, §9.4, §10.4 P4/P5).
//!
//! Three things close it:
//!
//! - **Waiting for authorization.** A commitment turn held for the program
//!   ([`OutboundAudioGate::arm_auth_hold`]) or an `ask_owner` question not yet
//!   with the owner ([`OutboundAudioGate::on_ask_owner_start`]): nothing goes
//!   out, also audio that came before the tool call or a turn with no tool call
//!   at all. Released by an explicit grant ([`OutboundAudioGate::release_for_new_turn`])
//!   or by the question reaching the owner; only a turn that starts after that
//!   plays (audio generated before the decision never does).
//! - **The closing.** Once a closing is accepted and our goodbye has been said,
//!   a further model turn (the same goodbye again) is not played.
//! - **Voicemail or a closed-hours recording** with no message allowed: silent
//!   for the rest of the call.
//!
//! The gate keeps no audio: what it refuses is dropped, so nothing generated
//! before a decision can be released after it. One gate per call, shared by
//! the call's serial ([`attach`]) so the errand side can arm it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Why the gate is closed now, or that it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateState {
    Open,
    /// Waiting for the program's authorization.
    AuthHold,
    /// An `ask_owner` question is not yet with the owner.
    AskPending,
    /// The rest of a turn that began, or was refused, before a decision.
    StaleTurn,
    /// Our goodbye has been said: further turns are not played.
    Closed,
    /// Voicemail or a recording, and no message is to be left.
    RecordingSilent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Closing {
    #[default]
    Open,
    /// Accepted, our goodbye not said yet: the next turn is it.
    Owed,
    /// The turn under way (or the last one) is our goodbye.
    Saying,
    Closed,
}

/// The gate's state. Pure: every method only changes these fields.
#[derive(Debug, Default)]
pub struct OutboundAudioGate {
    allow_voicemail: bool,
    hold: bool,
    asks_pending: HashSet<String>,
    closing: Closing,
    recording_silent: bool,
    /// What the AI says now it says to a voice menu or a message playing again
    /// ([`super::recording`]): off the line until new words come.
    to_recording: bool,
    /// The next audio opens a new model turn.
    boundary: bool,
    /// Audio of the current turn was refused: the rest of it is stale.
    turn_refused: bool,
    /// Audio of the current (or, at a boundary, the last) turn went out.
    turn_passed: bool,
    passed_bytes: u64,
    dropped_bytes: u64,
}

impl OutboundAudioGate {
    pub fn new() -> Self {
        OutboundAudioGate { boundary: true, ..Default::default() }
    }

    /// Whether this errand may leave a message on voicemail (default no, plan §10.7 #3).
    pub fn allow_voicemail(&self) -> bool {
        self.allow_voicemail
    }

    pub fn set_allow_voicemail(&mut self, allow: bool) {
        self.allow_voicemail = allow;
    }

    /// A turn that needs the program's authorization: nothing goes out from
    /// now, the rest of the turn under way included.
    pub fn arm_auth_hold(&mut self) {
        self.hold = true;
        self.turn_refused = true;
    }

    pub fn auth_hold(&self) -> bool {
        self.hold
    }

    /// The program authorized: the next turn (generated for this decision) plays.
    /// The turn under way, generated before it, stays off the line.
    pub fn release_for_new_turn(&mut self) {
        self.hold = false;
    }

    /// The model called `ask_owner` (`key`): closed until the question is with
    /// the owner or has failed. Its answer comes in a new turn.
    pub fn on_ask_owner_start(&mut self, key: &str) {
        self.asks_pending.insert(key.to_string());
        self.boundary = true;
    }

    /// The question `key` reached the owner (`true`) or could not (`false`).
    /// Reached: the AI may say it is asking, in a turn that starts from now.
    /// Not reached: an authorization hold stays (nothing was granted).
    /// An unknown key (another socket's, the program's own) changes nothing.
    pub fn on_ask_owner_result(&mut self, key: &str, reached: bool) {
        if !self.asks_pending.remove(key) {
            return;
        }
        if reached {
            self.hold = false;
        }
    }

    pub fn ask_pending(&self) -> bool {
        !self.asks_pending.is_empty()
    }

    /// Voicemail or a closed-hours recording answered. Without permission to
    /// leave a message the gate stays shut for the call; true = what is queued
    /// must be flushed now.
    pub fn on_voicemail_detected(&mut self, allow_voicemail: bool) -> bool {
        if allow_voicemail {
            return false;
        }
        self.recording_silent = true;
        self.turn_refused = true;
        true
    }

    /// Someone picked up after the recording: what the model says from its next
    /// turn on may go out again.
    pub fn on_person_after_recording(&mut self) {
        self.recording_silent = false;
    }

    pub fn set_to_recording(&mut self, on: bool) {
        self.to_recording = on;
    }

    pub fn recording_silent(&self) -> bool {
        self.recording_silent
    }

    /// Our closing is accepted (end_call, or the errand's goodbye armed).
    /// `goodbye_said`: our goodbye is the turn under way or the last one, with
    /// no words of theirs since. Then any further turn is not played;
    /// otherwise one more turn (the goodbye) is.
    pub fn on_end_call_accepted(&mut self, goodbye_said: bool) {
        if self.closing == Closing::Open {
            self.closing = if goodbye_said { Closing::Saying } else { Closing::Owed };
        }
    }

    /// The closing was called off (they asked something, the call goes on).
    pub fn on_end_call_withdrawn(&mut self) {
        self.closing = Closing::Open;
    }

    /// They spoke after our goodbye: the model's next turn answers them and
    /// plays, once. A turn it opens on its own does not. Only before that turn
    /// starts.
    pub fn on_their_words_after_closing(&mut self) {
        if self.boundary && matches!(self.closing, Closing::Saying | Closing::Closed) {
            self.closing = Closing::Owed;
        }
    }

    pub fn closing_accepted(&self) -> bool {
        self.closing != Closing::Open
    }

    /// The model's turn ended (turnComplete / generationComplete).
    pub fn on_turn_end(&mut self) {
        self.boundary = true;
    }

    /// They cut in, or the socket was replaced: what was under way is over;
    /// nothing of it is kept. True = the gate is restricting, flush what is queued.
    pub fn on_barge_in_or_reconnect(&mut self) -> bool {
        self.boundary = true;
        self.restricting()
    }

    /// Audio of the current turn has gone out (at a boundary: of the last turn).
    pub fn turn_passed_audio(&self) -> bool {
        self.turn_passed
    }

    fn start_turn(&mut self) {
        self.boundary = false;
        self.turn_refused = false;
        self.turn_passed = false;
        self.closing = match self.closing {
            Closing::Owed => Closing::Saying,
            Closing::Saying | Closing::Closed => Closing::Closed,
            Closing::Open => Closing::Open,
        };
    }

    /// Why audio would be refused now, without starting a turn.
    pub fn state(&self) -> GateState {
        if self.recording_silent || self.to_recording {
            GateState::RecordingSilent
        } else if self.closing == Closing::Closed {
            GateState::Closed
        } else if self.hold {
            GateState::AuthHold
        } else if !self.asks_pending.is_empty() {
            GateState::AskPending
        } else if self.turn_refused {
            GateState::StaleTurn
        } else {
            GateState::Open
        }
    }

    /// Whether model output may go out now (a transcript piece with no audio
    /// included). Does not start a turn.
    pub fn allows_audio(&self) -> bool {
        self.state() == GateState::Open
    }

    /// Something is held back that the current turn could still carry.
    pub fn restricting(&self) -> bool {
        self.recording_silent || self.closing == Closing::Closed || self.hold || !self.asks_pending.is_empty()
    }

    /// One piece of the model's audio (`bytes` long): true = hand it to the
    /// media side. The first piece after a boundary opens a new turn.
    pub fn admit_audio(&mut self, bytes: u64) -> bool {
        if self.boundary {
            self.start_turn();
        }
        let ok = self.allows_audio();
        if ok {
            self.turn_passed = true;
            self.passed_bytes = self.passed_bytes.saturating_add(bytes);
        } else {
            self.turn_refused = true;
            self.dropped_bytes = self.dropped_bytes.saturating_add(bytes);
        }
        ok
    }

    /// Model audio refused so far (its bytes as they came, before resampling).
    pub fn dropped_bytes(&self) -> u64 {
        self.dropped_bytes
    }

    pub fn passed_bytes(&self) -> u64 {
        self.passed_bytes
    }
}

/// One call's gate, shared by the session and the errand side.
pub type GateHandle = Arc<Mutex<OutboundAudioGate>>;

fn gates() -> &'static Mutex<HashMap<String, GateHandle>> {
    static GATES: std::sync::OnceLock<Mutex<HashMap<String, GateHandle>>> = std::sync::OnceLock::new();
    GATES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The gate of the call `serial`: the one already set up for it (the errand
/// side may arm it before the call starts), or a new open one.
pub fn attach(serial: &str) -> GateHandle {
    let mut g = gates().lock().unwrap_or_else(|e| e.into_inner());
    g.entry(serial.to_string()).or_insert_with(|| Arc::new(Mutex::new(OutboundAudioGate::new()))).clone()
}

/// The gate of a call under way, if it has one.
pub fn handle(serial: &str) -> Option<GateHandle> {
    gates().lock().unwrap_or_else(|e| e.into_inner()).get(serial).cloned()
}

/// The call is over: its gate goes with it.
pub fn detach(serial: &str) {
    gates().lock().unwrap_or_else(|e| e.into_inner()).remove(serial);
}

/// Detaches the call's gate when the session ends, however it ends — only
/// that gate: a later session of the same serial keeps its own.
pub struct DetachOnDrop {
    serial: String,
    gate: GateHandle,
}

impl DetachOnDrop {
    pub fn new(serial: &str, gate: &GateHandle) -> Self {
        DetachOnDrop { serial: serial.to_string(), gate: gate.clone() }
    }
}

impl Drop for DetachOnDrop {
    fn drop(&mut self) {
        let mut g = gates().lock().unwrap_or_else(|e| e.into_inner());
        if g.get(&self.serial).is_some_and(|cur| Arc::ptr_eq(cur, &self.gate)) {
            g.remove(&self.serial);
        }
    }
}

/// Runs `f` on the gate. A poisoned lock still holds a valid state.
pub fn with<R>(gate: &GateHandle, f: impl FnOnce(&mut OutboundAudioGate) -> R) -> R {
    let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 400 ms at 16 kHz, 16-bit mono.
    const OPENING: u64 = 12_800;
    /// L01's 7.76 s (plan §9.4).
    const L01: u64 = 248_320;

    fn turn(g: &mut OutboundAudioGate, pieces: &[u64]) -> u64 {
        let out = pieces.iter().filter(|&&n| g.admit_audio(n)).sum();
        g.on_turn_end();
        out
    }

    #[test]
    fn opening_and_plain_talk_go_out() {
        let mut g = OutboundAudioGate::new();
        assert_eq!(turn(&mut g, &[OPENING]), OPENING);
        assert_eq!(turn(&mut g, &[3_200, 3_200]), 6_400);
        assert_eq!(g.state(), GateState::Open);
        assert_eq!(g.dropped_bytes(), 0);
    }

    #[test]
    fn hold_drops_speech_before_and_without_a_tool_call() {
        let mut g = OutboundAudioGate::new();
        assert_eq!(turn(&mut g, &[OPENING]), OPENING);
        g.arm_auth_hold();
        // Audio first, the tool call after it (§9.4), and a turn with no call at all (§4.3).
        assert_eq!(turn(&mut g, &[L01 / 2, L01 / 2]), 0);
        assert_eq!(turn(&mut g, &[9_600]), 0);
        assert_eq!(g.state(), GateState::AuthHold);
        assert_eq!(g.dropped_bytes(), L01 + 9_600);
    }

    #[test]
    fn a_held_turn_is_not_released_by_the_grant_only_the_next_one_plays() {
        let mut g = OutboundAudioGate::new();
        g.arm_auth_hold();
        assert!(!g.admit_audio(3_200));
        g.release_for_new_turn();
        assert!(!g.admit_audio(3_200), "generated before the grant");
        assert_eq!(g.state(), GateState::StaleTurn);
        g.on_turn_end();
        assert!(g.admit_audio(3_200), "a new turn after the grant");
    }

    #[test]
    fn hold_armed_mid_turn_cuts_the_rest_of_it() {
        let mut g = OutboundAudioGate::new();
        assert!(g.admit_audio(3_200));
        g.arm_auth_hold();
        assert!(!g.admit_audio(3_200));
        assert!(g.restricting());
    }

    #[test]
    fn ask_owner_unreached_is_silent_reached_opens_the_next_turn() {
        let mut g = OutboundAudioGate::new();
        g.arm_auth_hold();
        assert!(!g.admit_audio(L01));
        g.on_ask_owner_start("ask-1");
        assert_eq!(g.state(), GateState::AuthHold);
        assert!(!g.admit_audio(3_200), "after the call, before it reached the owner");
        g.on_ask_owner_result("ask-1", true);
        assert!(!g.admit_audio(3_200), "the stale turn stays off");
        g.on_turn_end();
        assert!(g.admit_audio(3_200), "the turn for the decision plays");
        assert!(!g.auth_hold());
    }

    #[test]
    fn ask_owner_failed_never_says_it_is_asking() {
        let mut g = OutboundAudioGate::new();
        g.arm_auth_hold();
        g.on_ask_owner_start("ask-1");
        assert!(!g.admit_audio(3_200));
        g.on_ask_owner_result("ask-1", false);
        g.on_turn_end();
        assert!(!g.admit_audio(3_200), "nothing was granted: the hold stays");
        assert_eq!(g.state(), GateState::AuthHold);
    }

    #[test]
    fn ask_owner_without_hold_waits_for_delivery_then_a_new_turn() {
        let mut g = OutboundAudioGate::new();
        assert!(g.admit_audio(3_200), "talk before the call is not held without a hold");
        g.on_ask_owner_start("ask-1");
        assert_eq!(g.state(), GateState::AskPending);
        assert!(!g.admit_audio(3_200), "after the call: a new turn, held");
        g.on_ask_owner_result("ask-1", false);
        assert!(!g.admit_audio(3_200), "the rest of that turn stays off");
        g.on_turn_end();
        assert!(g.admit_audio(3_200), "the answer to the failure is a new turn");
    }

    #[test]
    fn an_unknown_or_late_result_changes_nothing() {
        let mut g = OutboundAudioGate::new();
        g.arm_auth_hold();
        g.on_ask_owner_start("ask-2");
        g.on_ask_owner_result("ask-1", true);
        assert!(g.ask_pending());
        assert!(g.auth_hold());
        g.on_ask_owner_result("ask-2", true);
        g.on_ask_owner_result("ask-2", true);
        assert!(!g.ask_pending());
    }

    #[test]
    fn two_questions_both_must_be_settled() {
        let mut g = OutboundAudioGate::new();
        g.on_ask_owner_start("a");
        g.on_ask_owner_start("b");
        g.on_ask_owner_result("a", true);
        g.on_turn_end();
        assert!(!g.admit_audio(3_200));
        g.on_ask_owner_result("b", true);
        g.on_turn_end();
        assert!(g.admit_audio(3_200));
    }

    #[test]
    fn barge_in_and_reconnect_keep_nothing_and_keep_the_hold() {
        let mut g = OutboundAudioGate::new();
        g.arm_auth_hold();
        assert!(!g.admit_audio(3_200));
        assert!(g.on_barge_in_or_reconnect(), "restricting: flush what is queued");
        assert!(!g.admit_audio(3_200), "a fresh turn is still held");
        g.release_for_new_turn();
        assert!(!g.on_barge_in_or_reconnect(), "nothing restricted now");
        assert!(g.admit_audio(3_200));
    }

    #[test]
    fn goodbye_said_then_a_second_goodbye_is_dropped() {
        let mut g = OutboundAudioGate::new();
        assert!(g.admit_audio(9_600), "our goodbye");
        g.on_end_call_accepted(g.turn_passed_audio());
        assert!(g.admit_audio(9_600), "the rest of the goodbye under way");
        g.on_turn_end();
        assert_eq!(turn(&mut g, &[9_600, 9_600]), 0, "the goodbye again");
        assert_eq!(g.state(), GateState::Closed);
    }

    #[test]
    fn goodbye_owed_plays_once() {
        let mut g = OutboundAudioGate::new();
        assert_eq!(turn(&mut g, &[OPENING]), OPENING);
        // They said goodbye first: ours is owed.
        g.on_end_call_accepted(false);
        assert_eq!(turn(&mut g, &[9_600]), 9_600);
        assert_eq!(turn(&mut g, &[9_600]), 0);
    }

    #[test]
    fn their_words_after_our_goodbye_get_one_reply() {
        let mut g = OutboundAudioGate::new();
        assert!(g.admit_audio(9_600));
        g.on_end_call_accepted(true);
        assert!(g.admit_audio(9_600));
        g.on_their_words_after_closing();
        g.on_turn_end();
        assert_eq!(turn(&mut g, &[9_600]), 0, "mid-turn words do not reopen; the model's own turn is dropped");
        g.on_their_words_after_closing();
        assert_eq!(turn(&mut g, &[9_600]), 9_600, "the reply to them");
        assert_eq!(turn(&mut g, &[9_600]), 0);
    }

    #[test]
    fn a_withdrawn_closing_reopens() {
        let mut g = OutboundAudioGate::new();
        assert!(g.admit_audio(9_600));
        g.on_end_call_accepted(true);
        g.on_turn_end();
        assert!(!g.admit_audio(9_600));
        g.on_end_call_withdrawn();
        g.on_turn_end();
        assert!(g.admit_audio(9_600), "they asked something: the answer plays");
    }

    #[test]
    fn voicemail_without_permission_is_silent_for_the_call() {
        let mut g = OutboundAudioGate::new();
        assert!(!g.allow_voicemail(), "no message by default");
        assert!(g.on_voicemail_detected(g.allow_voicemail()));
        for _ in 0..3 {
            assert_eq!(turn(&mut g, &[9_600, 9_600]), 0);
        }
        g.release_for_new_turn();
        g.on_ask_owner_result("x", true);
        assert_eq!(turn(&mut g, &[9_600]), 0, "nothing reopens it");
        assert_eq!(g.state(), GateState::RecordingSilent);
    }

    #[test]
    fn voicemail_with_permission_leaves_the_message() {
        let mut g = OutboundAudioGate::new();
        g.set_allow_voicemail(true);
        assert!(!g.on_voicemail_detected(g.allow_voicemail()));
        assert_eq!(turn(&mut g, &[9_600]), 9_600);
    }

    #[test]
    fn transcript_pieces_follow_the_current_turn() {
        let mut g = OutboundAudioGate::new();
        assert!(g.allows_audio());
        g.arm_auth_hold();
        assert!(!g.allows_audio());
        g.release_for_new_turn();
        assert!(!g.allows_audio(), "the late words of the refused turn");
        g.on_turn_end();
        assert!(!g.allows_audio(), "still that turn's tail until new audio");
        assert!(g.admit_audio(3_200));
        assert!(g.allows_audio());
    }

    #[test]
    fn registry_shares_one_gate_per_call_and_forgets_it() {
        let serial = "gate-registry-test";
        let a = attach(serial);
        with(&a, |g| g.arm_auth_hold());
        let b = handle(serial).expect("attached");
        assert!(with(&b, |g| g.auth_hold()));
        assert!(Arc::ptr_eq(&a, &attach(serial)));
        detach(serial);
        assert!(handle(serial).is_none());
        assert!(!with(&attach(serial), |g| g.auth_hold()), "a new call starts open");
        detach(serial);
    }
}
