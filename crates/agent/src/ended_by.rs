// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Who ended a call: the other side, Bageo, or not known.
//!
//! Bageo knows when it hangs up itself: every hangup it asks the phone for is
//! noted here per phone ([`note_hangup_sent`]). A call the phone then reports
//! ended without such a note was ended by the other side. The phone app does
//! not say why a call ended, so a call the owner ended on the phone itself
//! counts as the other side's, and one whose connection to the phone was lost
//! is not known.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The other side hung up.
pub const REMOTE: &str = "remote";
/// Bageo hung up (or turned the call away).
pub const BAGEO: &str = "bageo";
/// Not known: the connection to the phone was lost, or the owner was on the call.
pub const UNKNOWN: &str = "unknown";

/// How the call's end reached Bageo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnd {
    /// The phone said the call ended.
    PhoneSaid,
    /// The connection to the phone went and did not come back.
    ConnectionLost,
}

type Sent = HashMap<String, Vec<(Instant, String)>>;

fn sent() -> &'static Mutex<Sent> {
    static SENT: OnceLock<Mutex<Sent>> = OnceLock::new();
    SENT.get_or_init(Default::default)
}

/// Notes of calls long over are not kept.
const KEEP_SECS: u64 = 6 * 3600;

/// Bageo asked `serial`'s phone to hang up (`reason` as sent to the phone).
pub fn note_hangup_sent(serial: &str, reason: &str) {
    let now = Instant::now();
    let mut m = sent().lock().unwrap_or_else(|e| e.into_inner());
    for list in m.values_mut() {
        list.retain(|(at, _)| now.duration_since(*at).as_secs() < KEEP_SECS);
    }
    m.retain(|_, list| !list.is_empty());
    m.entry(serial.to_string()).or_default().push((now, reason.to_string()));
}

/// The first hangup Bageo asked for on `serial` since the call began (`since`);
/// the phone's notes are cleared.
pub fn take_hangup_sent(serial: &str, since: Instant) -> Option<String> {
    let list = sent().lock().unwrap_or_else(|e| e.into_inner()).remove(serial)?;
    list.into_iter().find(|(at, _)| *at >= since).map(|(_, reason)| reason)
}

/// Why Bageo hung up, from the reason it sent to the phone: `wrap_up` (the AI
/// said goodbye), `time_limit`, `rejected`, `cant_communicate`, `recording`
/// (a recording or phone menu), `ai_fail`, `message_done`; None: not said.
pub fn why(reason: &str) -> Option<&'static str> {
    let r = reason.trim().to_ascii_lowercase();
    let r = r.strip_prefix("gemini_live_").unwrap_or(&r);
    Some(match r {
        "goodbye" => "wrap_up",
        "max_duration" => "time_limit",
        "cant_communicate" => "cant_communicate",
        "ivr_hangup" => "recording",
        "unknown_caller_reject" | "reject_list" => "rejected",
        "persona_ai_unavailable" | "urgent_call_ai_gone" => "ai_fail",
        _ if r.starts_with("vm_done") => "message_done",
        _ => return None,
    })
}

/// Who ended the call and, for Bageo, why: `ours` is the hangup Bageo sent
/// during it ([`take_hangup_sent`]), `events` the record's events.
pub fn decide(how: LineEnd, ours: Option<&str>, events: &[String]) -> (&'static str, Option<&'static str>) {
    let has = |e: &str| events.iter().any(|x| x == e);
    if let Some(reason) = ours {
        return (BAGEO, why(reason));
    }
    // Turned away while ringing, by Bageo's own rule.
    if has("reject_list_declined") || has("call_waiting_rejected") {
        return (BAGEO, Some("rejected"));
    }
    // The owner was put on the call: they may have hung up on their own phone.
    if has("whitelist_urgent_call_merged") {
        return (UNKNOWN, None);
    }
    match how {
        LineEnd::PhoneSaid => (REMOTE, None),
        LineEnd::ConnectionLost => (UNKNOWN, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// The call of 2026-12-03: judged a sales call and kept talking, then the
    /// phone reported the call ended with no hangup of ours: the other side's.
    #[test]
    fn a_call_we_did_not_hang_up_was_ended_by_the_other_side() {
        let events = ev(&["ringing", "active", "gemini_unmute_after_greet", "persona_stall_spam", "ai_segment_end"]);
        assert_eq!(decide(LineEnd::PhoneSaid, None, &events), (REMOTE, None));
        assert_eq!(decide(LineEnd::ConnectionLost, None, &events), (UNKNOWN, None));
    }

    #[test]
    fn our_hangups_say_why() {
        let cases = [
            ("gemini_live_goodbye", Some("wrap_up")),
            ("gemini_live_max_duration", Some("time_limit")),
            ("gemini_live_cant_communicate", Some("cant_communicate")),
            ("gemini_live_ivr_hangup", Some("recording")),
            ("gemini_live_ws_closed", None),
            ("reject_list", Some("rejected")),
            ("unknown_caller_reject", Some("rejected")),
            ("persona_ai_unavailable", Some("ai_fail")),
            ("urgent_call_ai_gone", Some("ai_fail")),
            ("vm_done_reply_phone", Some("message_done")),
            ("errand_cancelled", None),
        ];
        for (reason, want) in cases {
            assert_eq!(decide(LineEnd::PhoneSaid, Some(reason), &[]), (BAGEO, want), "{reason}");
            // Ours even when the connection went right after.
            assert_eq!(decide(LineEnd::ConnectionLost, Some(reason), &[]).0, BAGEO, "{reason}");
        }
    }

    #[test]
    fn turned_away_while_ringing_and_the_owner_on_the_call() {
        assert_eq!(decide(LineEnd::PhoneSaid, None, &ev(&["reject_list", "reject_list_declined"])), (BAGEO, Some("rejected")));
        assert_eq!(decide(LineEnd::PhoneSaid, None, &ev(&["call_waiting_rejected"])), (BAGEO, Some("rejected")));
        assert_eq!(decide(LineEnd::PhoneSaid, None, &ev(&["whitelist_urgent_call_merged"])), (UNKNOWN, None));
    }

    /// Only a hangup sent during this call counts, once; the first of a call stands.
    #[test]
    fn a_hangup_counts_for_the_call_it_was_sent_in() {
        let serial = "ended-by-test-1";
        let before = Instant::now();
        note_hangup_sent(serial, "gemini_live_goodbye");
        note_hangup_sent(serial, "gemini_live_ws_closed");
        assert_eq!(take_hangup_sent(serial, before).as_deref(), Some("gemini_live_goodbye"));
        assert_eq!(take_hangup_sent(serial, before), None, "once");
        // Sent before this call began: an earlier call's.
        note_hangup_sent(serial, "reject_list");
        let later = Instant::now() + std::time::Duration::from_millis(5);
        assert_eq!(take_hangup_sent(serial, later), None);
        // Another phone's hangup is not this one's.
        note_hangup_sent("ended-by-test-2", "reject_list");
        assert_eq!(take_hangup_sent("ended-by-test-3", before), None);
        assert_eq!(take_hangup_sent("ended-by-test-2", before).as_deref(), Some("reject_list"));
    }
}
