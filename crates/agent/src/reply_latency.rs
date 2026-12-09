//! Reply latency: how long a caller waits between the end of their sentence and
//! the first sound of the AI's answer. Measurement only. The functions here are
//! pure arithmetic; `ReplyClock` keeps a few numbers per call and never waits.

use std::time::Duration;
use tokio::time::Instant;

/// One measured reply, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyTiming {
    /// The caller's last voiced frame → the first audio of the model's turn.
    pub reply_ms: u64,
    /// Part of `reply_ms` spent waiting to be sure the caller was done (the silence window).
    pub wait_ms: u64,
    /// Part of `reply_ms` after the end was decided: model thinking plus network.
    pub model_ms: u64,
}

/// Who decided the caller's turn was over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndBy {
    /// The local VAD (also the only one when the server VAD is off).
    Local,
    /// Gemini's server VAD, ahead of the local one.
    Server,
    /// Gemini's server VAD, while the local VAD still heard the caller less than
    /// the server's window ago (noise it took for speech): the number is a lower bound.
    ServerEstimate,
}

impl EndBy {
    pub fn as_str(self) -> &'static str {
        match self {
            EndBy::Local => "local",
            EndBy::Server => "server",
            EndBy::ServerEstimate => "server_est",
        }
    }
}

/// A reply that was measured: its number in the call and its timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measured {
    pub turn: usize,
    pub timing: ReplyTiming,
    pub end_by: EndBy,
}

/// The local VAD ended the turn after `silence_ms` of quiet (counted back from
/// that decision, so the caller stopped `silence_ms` before it), and the first
/// audio came `decided_to_audio_ms` after the decision.
pub fn timing_after_local_end(silence_ms: u32, decided_to_audio_ms: u64) -> ReplyTiming {
    let wait_ms = u64::from(silence_ms);
    ReplyTiming {
        reply_ms: wait_ms.saturating_add(decided_to_audio_ms),
        wait_ms,
        model_ms: decided_to_audio_ms,
    }
}

/// The first audio arrived while the local turn was still open, so the server
/// VAD ended the turn. `silence_ms` is how long ago the local VAD last heard the
/// caller: that is the wait they actually had, not the configured window.
/// Gemini 4 often answers inside the window, so a shorter count is still a
/// measurement (the whole of it is the wait; the model's own time is not
/// separable). The split at `window_ms` is used only once the count reaches it.
/// `None` when the local count is zero: nothing was observed
/// (see [`estimate_after_server_end`]).
pub fn timing_after_server_end(silence_ms: u32, window_ms: u32) -> Option<ReplyTiming> {
    if silence_ms == 0 {
        return None;
    }
    let reply_ms = u64::from(silence_ms);
    let wait_ms = u64::from(window_ms).min(reply_ms);
    Some(ReplyTiming { reply_ms, wait_ms, model_ms: reply_ms - wait_ms })
}

/// The server VAD ended the turn and the local count saw no silence, so there
/// is no observation to measure from. The server's window is then only a lower
/// bound (the model's own time is not known). A non-zero local count is not
/// this case: it is measured by [`timing_after_server_end`].
pub fn estimate_after_server_end(window_ms: u32) -> ReplyTiming {
    let wait_ms = u64::from(window_ms);
    ReplyTiming { reply_ms: wait_ms, wait_ms, model_ms: 0 }
}

/// Median of the samples (the mean of the two middle ones for an even count); 0 when empty.
pub fn median(samples: &[u64]) -> u64 {
    if samples.is_empty() {
        return 0;
    }
    let mut s = samples.to_vec();
    s.sort_unstable();
    let mid = s.len() / 2;
    if s.len() % 2 == 1 {
        s[mid]
    } else {
        (s[mid - 1] / 2) + (s[mid] / 2) + ((s[mid - 1] % 2 + s[mid] % 2) / 2)
    }
}

/// What a call's replies add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub count: usize,
    pub avg_ms: u64,
    pub median_ms: u64,
    pub max_ms: u64,
}

/// Count, mean, median and maximum of `reply_ms` samples (all 0 when there are none).
pub fn summarize(samples: &[u64]) -> Summary {
    let count = samples.len();
    let sum: u64 = samples.iter().fold(0u64, |a, &x| a.saturating_add(x));
    Summary {
        count,
        avg_ms: if count == 0 { 0 } else { sum / count as u64 },
        median_ms: median(samples),
        max_ms: samples.iter().copied().max().unwrap_or(0),
    }
}

/// Finds the first audio of a model turn that reaches the line, where a reply
/// is measured. gemini-4-live opens a turn with an audio part of one sample
/// ("AAA="), which comes out empty at the phone's rate: the turn has begun but
/// nothing is heard until the next part.
#[derive(Default)]
pub struct TurnAudio {
    waiting: bool,
}

impl TurnAudio {
    /// A model message: `new_turn`, the first one with audio of a turn; `played`,
    /// the bytes of it that went to the line. True once per turn: this message
    /// brought its first audio heard. A turn none of whose audio is played (muted,
    /// held, dropped) gives none.
    pub fn first_heard(&mut self, new_turn: bool, played: u64) -> bool {
        if new_turn {
            self.waiting = true;
        }
        if played > 0 && self.waiting {
            self.waiting = false;
            return true;
        }
        false
    }

    /// The model's turn ended, was cut off or its connection switched.
    pub fn turn_over(&mut self) {
        self.waiting = false;
    }
}

/// The caller's end-of-turn decision that no reply has answered yet.
#[derive(Clone, Copy)]
struct Armed {
    decided_at: Instant,
    silence_ms: u32,
}

/// Per-call state of the measurement. A reply counts only when it answers a
/// caller turn that ended: an opening, or anything Bageo prompts the model for
/// by itself, has no such turn and is never measured. A caller who cut in
/// still gets the reply to the sentence they then finished: cutting in drops
/// only the end that was already armed, not the turn that is starting.
#[derive(Default)]
pub struct ReplyClock {
    armed: Option<Armed>,
    samples: Vec<u64>,
    /// Model turns that began with no caller turn to answer (openings, Bageo's
    /// own prompts), so were not measured.
    unmeasured: usize,
}

impl ReplyClock {
    /// Record the locally observed end of speech. A bookkeeping cut while
    /// server VAD still owns the turn provides no end time to measure from.
    /// An end already armed is replaced: the latest stop is the one this
    /// reply answers.
    pub fn caller_turn_ended(&mut self, now: Instant, silence_ms: u32, bookkeeping_only: bool) {
        self.armed = (!bookkeeping_only).then_some(Armed { decided_at: now, silence_ms });
    }

    /// Nothing is owed any more as a reply to the caller: Bageo prompted the model
    /// itself, the connection was switched, or the caller's turn went unmeasurable.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// The caller cut in on the AI. The end already armed belonged to the turn
    /// they interrupted, so it is not paired with the reply to the sentence
    /// they are starting. That sentence, once they stop, is still measured.
    pub fn cut_in(&mut self) {
        self.armed = None;
    }

    /// First audio of a model turn, the local VAD having ended the caller's turn.
    pub fn audio_after_local_end(&mut self, now: Instant) -> Option<Measured> {
        let armed = self.armed.take()?;
        let gap: Duration = now.saturating_duration_since(armed.decided_at);
        let gap_ms = u64::try_from(gap.as_millis()).unwrap_or(u64::MAX);
        Some(self.keep(timing_after_local_end(armed.silence_ms, gap_ms), EndBy::Local))
    }

    /// First audio of a model turn while the local turn is still open: the server
    /// VAD ended it. Uses an end just recorded ([`Self::caller_turn_ended`]) when
    /// there is one, otherwise `silence_ms`. A count shorter than the server's
    /// window is still this turn's measurement, not a fixed window. A zero count
    /// is the only estimate. A cut-in does not drop the pair.
    pub fn audio_after_server_end(&mut self, silence_ms: u32, window_ms: u32) -> Option<Measured> {
        let observed = self.armed.take().map(|a| a.silence_ms).unwrap_or(silence_ms);
        Some(match timing_after_server_end(observed, window_ms) {
            Some(timing) => self.keep(timing, EndBy::Server),
            None => self.keep(estimate_after_server_end(window_ms), EndBy::ServerEstimate),
        })
    }

    /// A model turn began and no reply was measured for it.
    pub fn note_unmeasured(&mut self) {
        self.unmeasured += 1;
    }

    /// How many model turns were not measured (see [`Self::note_unmeasured`]).
    pub fn unmeasured(&self) -> usize {
        self.unmeasured
    }

    fn keep(&mut self, timing: ReplyTiming, end_by: EndBy) -> Measured {
        self.samples.push(timing.reply_ms);
        Measured { turn: self.samples.len(), timing, end_by }
    }

    /// The call's replies so far.
    pub fn summary(&self) -> Summary {
        summarize(&self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_vad_bookkeeping_cut_is_not_a_speech_end_sample() {
        let now = Instant::now();
        let mut clock = ReplyClock::default();
        clock.caller_turn_ended(now, 0, true);
        assert!(clock.audio_after_local_end(now + Duration::from_secs(8)).is_none());
        clock.caller_turn_ended(now, 950, false);
        let m = clock.audio_after_local_end(now + Duration::from_millis(220)).unwrap();
        assert_eq!(m.timing.reply_ms, 1_170);
    }

    fn at(ms: u64, base: Instant) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn local_end_counts_the_silence_wait_back_from_the_decision() {
        let t = timing_after_local_end(720, 480);
        assert_eq!(t, ReplyTiming { reply_ms: 1200, wait_ms: 720, model_ms: 480 });
        assert_eq!(t.wait_ms + t.model_ms, t.reply_ms);
    }

    #[test]
    fn server_end_splits_the_local_silence_at_the_servers_window() {
        assert_eq!(
            timing_after_server_end(1100, 700),
            Some(ReplyTiming { reply_ms: 1100, wait_ms: 700, model_ms: 400 })
        );
        assert_eq!(
            timing_after_server_end(700, 700),
            Some(ReplyTiming { reply_ms: 700, wait_ms: 700, model_ms: 0 })
        );
        // Gemini 4 answered inside the window: the total is the silence seen,
        // not the configured window.
        assert_eq!(
            timing_after_server_end(300, 700),
            Some(ReplyTiming { reply_ms: 300, wait_ms: 300, model_ms: 0 })
        );
        // No local silence at all: nothing observed, so only the lower bound.
        assert_eq!(timing_after_server_end(0, 700), None);
        assert_eq!(
            estimate_after_server_end(700),
            ReplyTiming { reply_ms: 700, wait_ms: 700, model_ms: 0 }
        );
    }

    #[test]
    fn median_and_summary() {
        assert_eq!(median(&[]), 0);
        assert_eq!(median(&[900]), 900);
        assert_eq!(median(&[1500, 900, 1200]), 1200);
        assert_eq!(median(&[1000, 2000, 4000, 1001]), 1500);
        assert_eq!(median(&[u64::MAX, u64::MAX]), u64::MAX);
        assert_eq!(
            summarize(&[1000, 2000, 6000]),
            Summary { count: 3, avg_ms: 3000, median_ms: 2000, max_ms: 6000 }
        );
        assert_eq!(
            summarize(&[]),
            Summary { count: 0, avg_ms: 0, median_ms: 0, max_ms: 0 }
        );
    }

    #[test]
    fn only_a_reply_to_a_caller_turn_is_measured() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        // An opening (or a prompt of our own): no caller turn ended, nothing measured.
        assert_eq!(c.audio_after_local_end(at(0, base)), None);
        c.caller_turn_ended(at(1000, base), 700, false);
        let m = c.audio_after_local_end(at(1600, base)).unwrap();
        assert_eq!(m.turn, 1);
        assert_eq!(m.end_by, EndBy::Local);
        assert_eq!(m.timing, ReplyTiming { reply_ms: 1300, wait_ms: 700, model_ms: 600 });
        // The rest of the same model turn is not a second reply.
        assert_eq!(c.audio_after_local_end(at(1700, base)), None);
        assert_eq!(c.summary().count, 1);
    }

    #[test]
    fn bageos_own_prompts_and_rotations_drop_the_pending_turn() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        c.caller_turn_ended(at(0, base), 700, false);
        c.disarm();
        assert_eq!(c.audio_after_local_end(at(16_000, base)), None);
        assert_eq!(c.summary().count, 0);
    }

    #[test]
    fn a_turn_that_began_by_cutting_in_is_measured_once_it_ends() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        c.cut_in();
        c.caller_turn_ended(at(0, base), 700, false);
        let m = c.audio_after_local_end(at(900, base)).unwrap();
        assert_eq!((m.turn, m.end_by), (1, EndBy::Local));
        assert_eq!(m.timing.reply_ms, 1_600);
        c.caller_turn_ended(at(5000, base), 700, false);
        assert_eq!(c.audio_after_local_end(at(5500, base)).unwrap().turn, 2);
        // Cutting in while a reply is owed drops that pending end: it answered
        // the turn they interrupted, not the sentence they are starting.
        c.caller_turn_ended(at(8000, base), 700, false);
        c.cut_in();
        assert_eq!(c.audio_after_local_end(at(8500, base)), None);
        c.caller_turn_ended(at(9000, base), 700, false);
        assert_eq!(c.audio_after_local_end(at(9400, base)).unwrap().turn, 3);
    }

    #[test]
    fn a_server_ended_turn_is_measured_from_the_local_silence() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        c.caller_turn_ended(at(0, base), 700, false);
        // The turn is still open locally when audio comes. A count inside the
        // window is the silence actually seen, not a fixed 700. The armed end
        // is the observation used.
        let m = c.audio_after_server_end(300, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (1, EndBy::Server));
        assert_eq!(m.timing, ReplyTiming { reply_ms: 700, wait_ms: 700, model_ms: 0 });
        assert_eq!(c.audio_after_local_end(at(900, base)), None);
        let m = c.audio_after_server_end(1000, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (2, EndBy::Server));
        assert_eq!(m.timing.model_ms, 300);
        assert_eq!(c.summary().count, 2);
        // A cut-in does not drop the reply to the sentence that follows.
        c.cut_in();
        let m = c.audio_after_server_end(1000, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (3, EndBy::Server));
        assert_eq!(m.timing.model_ms, 300);
    }

    /// Gemini 4 server VAD ends the turn before the local window. Each caller
    /// turn pairs with one reply, and the number is the silence seen, not 700.
    #[test]
    fn server_vad_pairs_turns() {
        let mut c = ReplyClock::default();
        let m = c.audio_after_server_end(540, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (1, EndBy::Server));
        assert_eq!(m.timing, ReplyTiming { reply_ms: 540, wait_ms: 540, model_ms: 0 });
        assert_ne!(m.end_by, EndBy::ServerEstimate);
        let m = c.audio_after_server_end(420, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (2, EndBy::Server));
        assert_eq!(m.timing.reply_ms, 420);
        // Past the window the split is unchanged, and it is the next turn.
        let m = c.audio_after_server_end(1_100, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (3, EndBy::Server));
        assert_eq!(m.timing, ReplyTiming { reply_ms: 1_100, wait_ms: 700, model_ms: 400 });
        // No observation at all stays an estimate, and does not steal a turn number
        // from a later real stop... it is still a sample, kept apart from a pair
        // that had a count. A zero count is the lower bound, not a second 540.
        let m = c.audio_after_server_end(0, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (4, EndBy::ServerEstimate));
        assert_eq!(m.timing.reply_ms, 700);
        assert_eq!((c.unmeasured(), c.summary().count), (0, 4));
    }

    /// Cutting in drops only the end already armed. The sentence that started
    /// over the AI, once the caller stops, still pairs — on the local path and
    /// when the server ends it first.
    #[test]
    fn barge_in_keeps_pairing() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        c.caller_turn_ended(at(0, base), 720, false);
        c.cut_in();
        c.caller_turn_ended(at(1_000, base), 700, false);
        let m = c.audio_after_local_end(at(1_400, base)).unwrap();
        assert_eq!((m.turn, m.end_by), (1, EndBy::Local));
        assert_eq!(m.timing, ReplyTiming { reply_ms: 1_100, wait_ms: 700, model_ms: 400 });
        c.cut_in();
        let m = c.audio_after_server_end(480, 700).unwrap();
        assert_eq!((m.turn, m.end_by), (2, EndBy::Server));
        assert_eq!(m.timing.reply_ms, 480);
        assert_ne!(m.timing.reply_ms, 700);
        c.caller_turn_ended(at(3_000, base), 700, false);
        assert_eq!(c.audio_after_local_end(at(3_500, base)).unwrap().turn, 3);
        assert_eq!((c.unmeasured(), c.summary().count), (0, 3));
    }

    /// gemini-4-live: the turn's first part is one sample ("AAA="), nothing to
    /// play; the reply is measured at the next part, the first heard.
    #[test]
    fn a_turn_that_opens_with_an_empty_audio_part_is_measured_at_its_first_heard_audio() {
        let base = Instant::now();
        let mut c = ReplyClock::default();
        let mut t = TurnAudio::default();
        c.caller_turn_ended(at(0, base), 720, false);
        // "AAA=": the turn begins, 0 bytes played.
        assert!(!t.first_heard(true, 0));
        // Its next parts: the first heard is the reply; later ones are not.
        assert!(t.first_heard(false, 3_200));
        let m = c.audio_after_local_end(at(470, base)).unwrap();
        assert_eq!(m.timing, ReplyTiming { reply_ms: 1_190, wait_ms: 720, model_ms: 470 });
        assert!(!t.first_heard(false, 15_360));
        t.turn_over();
        // gemini-3.8-live: the first part is heard at once.
        assert!(t.first_heard(true, 7_680));
        assert!(!t.first_heard(false, 7_680));
    }

    #[test]
    fn a_turn_never_heard_gives_no_first_audio_and_leaves_the_next_turn_alone() {
        let mut t = TurnAudio::default();
        // Muted or dropped all through: nothing played.
        assert!(!t.first_heard(true, 0));
        assert!(!t.first_heard(false, 0));
        t.turn_over();
        // A later message of no new turn (late audio after the end) is no first audio.
        assert!(!t.first_heard(false, 640));
        assert!(t.first_heard(true, 640));
    }

    #[test]
    fn turns_not_measured_are_counted_apart() {
        let mut c = ReplyClock::default();
        c.note_unmeasured();
        c.note_unmeasured();
        assert_eq!((c.unmeasured(), c.summary().count), (2, 0));
    }
}
