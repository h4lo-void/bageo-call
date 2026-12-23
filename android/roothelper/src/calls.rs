// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Whether the phone is in a call, as the helper sees it for itself (never from the
//! app): the call state the telephony registry keeps per SIM, from
//! `dumpsys telephony.registry`.
//!
//! The dump (`TelephonyRegistry.dump`, the same in Android 10 to 16) starts like this,
//! indented by two spaces per level:
//!
//! ```text
//! last known state:
//!   Phone Id=0
//!     mCallState=0
//!     mRingingCallState=0
//!     ...
//!   Phone Id=1
//!     mCallState=2
//!     ...
//!   mCarrierNetworkChangeState=...      (Android 10; later versions: another line)
//! ```
//!
//! `mCallState` is 0 idle, 1 ringing, 2 off the hook. Only that layout is read: the first
//! line, then one block per SIM numbered from 0 whose first line is its call state, up
//! to the first line back at the block level. Reading stops there: what follows holds text
//! other apps chose (the names they registered with, line breaks included) and can be of
//! any length, so neither its content nor its being cut off matters. Anything else
//! (another first line, a SIM out of order, a state that is not 0, 1 or 2, no SIM, no end
//! of the SIM blocks) is [`CallStatus::Unknown`]. A call counts only while some SIM is off
//! the hook.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStatus {
    InCall,
    NotInCall,
    /// The state could not be read or understood.
    Unknown,
}

const HEADER: &str = "last known state:";
const PHONE: &str = "  Phone Id=";
const STATE: &str = "    mCallState=";

/// The SIM blocks must end within this much of the output.
pub const HEAD_MAX: usize = 1 << 20;

/// [`status_from_registry`] for the command's raw output, which may be cut off anywhere
/// past the SIM blocks and may hold anything there, bytes that are not text included.
pub fn status_from_output(out: &[u8]) -> CallStatus {
    let head = &out[..out.len().min(HEAD_MAX)];
    let text = match std::str::from_utf8(head) {
        Ok(t) => t,
        Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).unwrap_or_default(),
    };
    status_from_registry(text)
}

pub fn status_from_registry(text: &str) -> CallStatus {
    // Whole lines only: the start of a cut line could pass for the end of the SIM blocks.
    let mut lines = text.split_inclusive('\n').map_while(|l| l.strip_suffix('\n'));
    if lines.next() != Some(HEADER) {
        return CallStatus::Unknown;
    }
    let mut phones = 0u32;
    let mut in_call = false;
    while let Some(line) = lines.next() {
        if line.is_empty() || line.starts_with("    ") {
            // Inside a SIM's block (or a line of one of its values).
            if phones == 0 {
                return CallStatus::Unknown;
            }
            continue;
        }
        if let Some(id) = line.strip_prefix(PHONE) {
            if id != phones.to_string() {
                return CallStatus::Unknown;
            }
            match lines.next().and_then(|l| l.strip_prefix(STATE)) {
                Some("0") | Some("1") => {}
                Some("2") => in_call = true,
                _ => return CallStatus::Unknown,
            }
            phones += 1;
            continue;
        }
        // The SIM blocks are over.
        return match (phones, in_call) {
            (0, _) => CallStatus::Unknown,
            (_, true) => CallStatus::InCall,
            (_, false) => CallStatus::NotInCall,
        };
    }
    CallStatus::Unknown
}

/// How many checks must find no call, with none in between that found one, before a call
/// counts as over.
pub const END_AFTER: u32 = 2;

/// How many checks in a row that could not tell also count as the end, so that a call
/// state that stays unreadable cannot keep the streams and changed settings forever. The
/// helper checks every 2 seconds and a check gives up after 3 to 4: five in a row are 10
/// seconds when the command fails at once and about 30 when it hangs each time. One to
/// four are ridden out.
pub const UNKNOWN_END_AFTER: u32 = 5;

#[derive(Default)]
pub struct CallEnd {
    misses: u32,
    unknowns: u32,
}

impl CallEnd {
    /// Takes one check; true once the call counts as over.
    pub fn observe(&mut self, s: CallStatus) -> bool {
        match s {
            CallStatus::InCall => *self = CallEnd::default(),
            CallStatus::NotInCall => {
                self.misses += 1;
                self.unknowns = 0;
            }
            CallStatus::Unknown => self.unknowns += 1,
        }
        self.misses >= END_AFTER || self.unknowns >= UNKNOWN_END_AFTER
    }
}

/// Checks the call every `every` until it is over (then runs `on_end` once) or it is
/// told to stop. It does not end by itself while the call goes on, so a stream opened
/// later in the same session is watched too.
pub struct Watch {
    stop: Arc<AtomicBool>,
    done: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start<C, E>(every: Duration, mut check: C, on_end: E) -> std::io::Result<Watch>
    where
        C: FnMut() -> CallStatus + Send + 'static,
        E: FnOnce() + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, done) = mpsc::channel();
        let s2 = Arc::clone(&stop);
        let thread = thread::Builder::new().name("call-watch".into()).spawn(move || {
            let mut end = CallEnd::default();
            'watch: loop {
                let next = Instant::now() + every;
                while Instant::now() < next {
                    if s2.load(Ordering::SeqCst) {
                        break 'watch;
                    }
                    thread::sleep(Duration::from_millis(20).min(every));
                }
                let status = check();
                if s2.load(Ordering::SeqCst) {
                    break;
                }
                if end.observe(status) {
                    on_end();
                    break;
                }
            }
            let _ = tx.send(());
        })?;
        Ok(Watch { stop, done, thread: Some(thread) })
    }

    /// Whether it still watches (false once the call ended or it was stopped).
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Stops it and waits at most `wait` (a check in progress can take a few seconds);
    /// false: it had not finished by then and is left to end on its own.
    pub fn stop(mut self, wait: Duration) -> bool {
        self.stop.store(true, Ordering::SeqCst);
        if self.done.recv_timeout(wait).is_ok() || self.thread.as_ref().is_some_and(|t| t.is_finished()) {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn dump(states: &[&str]) -> String {
        let mut s = String::from("last known state:\n");
        for (i, st) in states.iter().enumerate() {
            s.push_str(&format!(
                "  Phone Id={i}\n    mCallState={st}\n    mRingingCallState=0\n    mCallIncomingNumber=\n    \
                 mServiceState={{mVoiceRegState=0(IN_SERVICE), mCallState=2 says nothing}}\n"
            ));
        }
        s.push_str("  mCarrierNetworkChangeState=false\n  mPhoneCapability=null\nlocal logs:\n  notifyCallState: mCallState=2\n");
        s
    }

    #[test]
    fn reads_each_sim_in_its_place() {
        assert_eq!(status_from_registry(&dump(&["0"])), CallStatus::NotInCall);
        assert_eq!(status_from_registry(&dump(&["0", "0"])), CallStatus::NotInCall);
        assert_eq!(status_from_registry(&dump(&["1", "0"])), CallStatus::NotInCall, "ringing is not a call yet");
        assert_eq!(status_from_registry(&dump(&["0", "2"])), CallStatus::InCall);
        assert_eq!(status_from_registry(&dump(&["2"])), CallStatus::InCall);
    }

    #[test]
    fn values_of_other_fields_do_not_count() {
        // "mCallState=2" inside another value, a later section or the log is not a state.
        let idle = dump(&["0", "0"]);
        assert!(idle.matches("mCallState=2").count() >= 2);
        assert_eq!(status_from_registry(&idle), CallStatus::NotInCall);
        // A value spread over several lines (each one indented by the dump) is skipped.
        let multi = idle.replace("    mRingingCallState=0\n", "    mCellInfo=[a,\n    b]\n\n    mRingingCallState=0\n");
        assert_eq!(status_from_registry(&multi), CallStatus::NotInCall);
    }

    #[test]
    fn anything_unclear_is_unknown() {
        for bad in [
            String::new(),
            "Can't find service: telephony.registry\n".to_string(),
            "Permission Denial: can't dump TelephonyRegistry\n".to_string(),
            "  mCallState=2\n".to_string(),
            dump(&["0"]).replacen("last known state:\n", "", 1),
            dump(&["0", "2"]).replace("Phone Id=1", "Phone Id=2"),
            dump(&["0", "0"]).replace("Phone Id=1", "Phone Id=0"),
            dump(&["20"]),
            dump(&["2 "]),
            dump(&["x"]),
            "last known state:\n  mCarrierNetworkChangeState=false\n".to_string(),
            "last known state:\n    mCallState=2\n  Phone Id=0\n    mCallState=0\n  x=1\n".to_string(),
            // The state is not the first line of its block.
            dump(&["0"]).replace("    mCallState=0\n    mRingingCallState=0\n", "    mRingingCallState=0\n    mCallState=0\n"),
            // Cut off inside the SIM blocks: their end was never seen.
            "last known state:\n  Phone Id=0\n    mCallState=0\n    mRingingCallState=0\n".to_string(),
        ] {
            assert_eq!(status_from_registry(&bad), CallStatus::Unknown, "{bad:?}");
        }
    }

    #[test]
    fn what_other_apps_registered_does_not_matter() {
        for (state, want) in [("0", CallStatus::NotInCall), ("2", CallStatus::InCall)] {
            for tail in [
                "  Phone Id=\n",
                "  Phone Id=1\n    mCallState=2\n",
                "  Phone Id=1\n    mCallState=0\n",
                "last known state:\n  Phone Id=0\n    mCallState=x\n",
            ] {
                let text = format!("{}{tail}", dump(&[state]));
                assert_eq!(status_from_registry(&text), want, "{state} {tail:?}");
            }
        }
    }

    #[test]
    fn output_of_any_length_is_read_by_its_opening() {
        for (states, want) in [(["0", "0"], CallStatus::NotInCall), (["0", "2"], CallStatus::InCall)] {
            let mut out = dump(&states).into_bytes();
            while out.len() <= HEAD_MAX + 100_000 {
                out.extend_from_slice("  {callingPackage=com.example.app tag=名字}\n".as_bytes());
            }
            assert_eq!(status_from_output(&out), want);
            out.truncate(HEAD_MAX);
            assert_eq!(status_from_output(&out), want, "cut off");
            out.extend_from_slice(b"\xff\xfe\n");
            assert_eq!(status_from_output(&out), want, "not text at the end");
        }
        // SIM blocks that do not end in time are not guessed at.
        let endless = format!("last known state:\n  Phone Id=0\n    mCallState=0\n{}  x=1\n", "    a=1\n".repeat(HEAD_MAX / 8));
        assert_eq!(status_from_output(endless.as_bytes()), CallStatus::Unknown);
    }

    #[test]
    fn a_cut_inside_the_sim_blocks_never_hides_a_sim() {
        let text = dump(&["0", "2"]);
        let end = text.find("  mCarrierNetworkChangeState=false\n").unwrap() + "  mCarrierNetworkChangeState=false\n".len();
        for cut in 0..text.len() {
            let want = if cut < end { CallStatus::Unknown } else { CallStatus::InCall };
            assert_eq!(status_from_output(&text.as_bytes()[..cut]), want, "cut at {cut}");
        }
    }

    #[test]
    fn never_knowing_for_long_ends_the_call_but_a_few_failed_checks_do_not() {
        use CallStatus::*;
        let mut e = CallEnd::default();
        for _ in 0..3 {
            assert!(!e.observe(InCall));
            for _ in 1..UNKNOWN_END_AFTER {
                assert!(!e.observe(Unknown), "the call may well go on");
            }
        }
        assert!(e.observe(Unknown));
        let mut e = CallEnd::default();
        assert!(!e.observe(NotInCall));
        for _ in 1..UNKNOWN_END_AFTER {
            assert!(!e.observe(Unknown));
        }
        assert!(e.observe(Unknown));
    }

    #[test]
    fn the_watch_ends_a_call_whose_state_stays_unreadable() {
        use CallStatus::*;
        let mut seq = vec![InCall, Unknown, Unknown, InCall];
        seq.extend([Unknown; UNKNOWN_END_AFTER as usize]);
        let checks = seq.len();
        let (check, count) = scripted(seq);
        let (tx, rx) = mpsc::channel();
        let w = Watch::start(Duration::from_millis(5), check, move || tx.send(()).unwrap()).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).expect("the call end is seen");
        assert_eq!(*count.lock().unwrap(), checks);
        assert!(w.stop(Duration::from_secs(1)));
    }

    #[test]
    fn a_call_ends_after_two_clear_misses_in_a_row() {
        use CallStatus::*;
        let mut e = CallEnd::default();
        assert!(!e.observe(InCall));
        assert!(!e.observe(NotInCall));
        assert!(!e.observe(Unknown), "a failed check changes nothing");
        assert!(!e.observe(InCall), "the call went on");
        assert!(!e.observe(NotInCall));
        assert!(!e.observe(Unknown));
        assert!(e.observe(NotInCall));
    }

    fn scripted(seq: Vec<CallStatus>) -> (impl FnMut() -> CallStatus + Send + 'static, Arc<Mutex<usize>>) {
        let n = Arc::new(Mutex::new(0usize));
        let n2 = Arc::clone(&n);
        let f = move || {
            let mut i = n2.lock().unwrap();
            let s = seq.get(*i).copied().unwrap_or(CallStatus::InCall);
            *i += 1;
            s
        };
        (f, n)
    }

    #[test]
    fn the_watch_ends_the_call_once_and_only_when_it_is_over() {
        use CallStatus::*;
        let (check, count) = scripted(vec![InCall, Unknown, NotInCall, Unknown, InCall, NotInCall, NotInCall, InCall]);
        let (tx, rx) = mpsc::channel();
        let w = Watch::start(Duration::from_millis(5), check, move || tx.send(()).unwrap()).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).expect("the call end is seen");
        assert_eq!(*count.lock().unwrap(), 7, "ended at the second miss in a row");
        let start = Instant::now();
        while w.is_running() && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!w.is_running());
        assert!(rx.try_recv().is_err(), "once");
        assert!(w.stop(Duration::from_millis(100)));
    }

    #[test]
    fn a_stopped_watch_does_nothing_more() {
        let (check, count) = scripted(vec![]);
        let (tx, rx) = mpsc::channel::<()>();
        let w = Watch::start(Duration::from_millis(5), check, move || tx.send(()).unwrap()).unwrap();
        thread::sleep(Duration::from_millis(40));
        assert!(w.is_running(), "it keeps watching while the call goes on");
        assert!(w.stop(Duration::from_secs(1)));
        let seen = *count.lock().unwrap();
        thread::sleep(Duration::from_millis(30));
        assert_eq!(*count.lock().unwrap(), seen);
        assert!(rx.try_recv().is_err());
    }
}
