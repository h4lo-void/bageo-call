// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The caller's last words on a call they hang up on right after saying them.
//!
//! Gemini's speech-to-text of the caller's words comes in a few hundred ms
//! after they stop; a caller who says goodbye and hangs up at once is gone
//! before it does. The Live session then reads on a moment for those words
//! (in the background: nothing is played or answered any more), and the call's
//! record, made from the transcript, waits for that session to close
//! ([`pending`], [`settled`]). A caller who was quiet when the line went costs
//! no wait.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

/// The caller spoke this recently (or still does) when the line went: their
/// last words may still be on their way.
pub const RECENT: Duration = Duration::from_secs(2);
/// The longest the session reads on for them. A poor line can take a few
/// seconds. Kept shorter than the same-number reconnect window, so a redial
/// in this time still joins the parked call before that call is settled.
pub const WAIT: Duration = Duration::from_millis(4000);
/// After a piece of their words, this long with no more ends the wait.
pub const QUIET: Duration = Duration::from_millis(300);
/// The longest the record waits for the session ([`WAIT`] and the socket's close).
/// Shorter than the same-number reconnect window, for the same reason as [`WAIT`].
pub const RECORD_WAIT: Duration = Duration::from_millis(5000);

/// What is known of the sessions writing into one transcript.
pub struct Tail {
    words: Weak<Mutex<String>>,
    /// When the caller's voice was last heard.
    voice: Mutex<Option<Instant>>,
    /// How many sessions write into it now.
    open: watch::Sender<usize>,
}

/// A session writing into the transcript; dropped when it closes.
pub struct Open(Arc<Tail>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.send_modify(|n| *n = n.saturating_sub(1));
    }
}

impl Tail {
    /// A session starts writing into the transcript.
    pub fn open(self: &Arc<Self>) -> Open {
        self.open.send_modify(|n| *n += 1);
        Open(self.clone())
    }

    /// The caller's voice is heard now.
    pub fn voice(&self) {
        if let Ok(mut g) = self.voice.lock() {
            *g = Some(Instant::now());
        }
    }

    fn last_voice(&self) -> Option<Instant> {
        self.voice.lock().ok().and_then(|g| *g)
    }
}

fn book() -> &'static Mutex<HashMap<usize, Arc<Tail>>> {
    static BOOK: OnceLock<Mutex<HashMap<usize, Arc<Tail>>>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(words: &Arc<Mutex<String>>) -> usize {
    Arc::as_ptr(words) as *const () as usize
}

/// The tail of the transcript `words`, new when there is none (or the one at
/// its address belonged to a transcript since freed).
pub fn of(words: &Arc<Mutex<String>>) -> Arc<Tail> {
    let mut b = book().lock().unwrap_or_else(|e| e.into_inner());
    let k = key(words);
    if let Some(t) = b.get(&k).filter(|t| t.words.strong_count() > 0) {
        return t.clone();
    }
    b.retain(|_, t| t.words.strong_count() > 0);
    let t = Arc::new(Tail {
        words: Arc::downgrade(words),
        voice: Mutex::new(None),
        open: watch::Sender::new(0),
    });
    b.insert(k, t.clone());
    t
}

fn find(words: &Arc<Mutex<String>>) -> Option<Arc<Tail>> {
    let b = book().lock().ok()?;
    b.get(&key(words)).filter(|t| t.words.strong_count() > 0).cloned()
}

/// The caller still speaks, or spoke within [`RECENT`].
pub fn recent(last_voice: Option<Instant>, speaking: bool) -> bool {
    speaking || last_voice.is_some_and(|t| t.elapsed() <= RECENT)
}

/// The record of the call writing into `words` should wait for it: a session
/// still writes into it and the caller spoke just now.
pub fn pending(words: &Arc<Mutex<String>>) -> bool {
    find(words).is_some_and(|t| *t.open.borrow() > 0 && recent(t.last_voice(), false))
}

/// Waits (at most `cap`) until no session writes into `words`; how long it took.
pub async fn settled(words: &Arc<Mutex<String>>, cap: Duration) -> Duration {
    let start = Instant::now();
    if let Some(t) = find(words) {
        let mut rx = t.open.subscribe();
        let _ = tokio::time::timeout(cap, rx.wait_for(|n| *n == 0)).await;
    }
    start.elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Arc<Mutex<String>> {
        Arc::new(Mutex::new(String::new()))
    }

    /// A quiet caller, or one heard long ago: the record does not wait.
    #[tokio::test]
    async fn no_wait_when_the_caller_was_quiet() {
        let w = words();
        assert!(!pending(&w), "no session");
        let tail = of(&w);
        let open = tail.open();
        assert!(!pending(&w), "the caller never spoke");
        *tail.voice.lock().unwrap() = Instant::now().checked_sub(RECENT + Duration::from_millis(50));
        assert!(!pending(&w), "spoke more than {RECENT:?} ago");
        assert!(settled(&w, Duration::from_millis(50)).await >= Duration::from_millis(40));
        drop(open);
        assert!(settled(&w, RECORD_WAIT).await < Duration::from_millis(50), "closed: no wait");
    }

    /// The caller just spoke: the record waits for the session to close, no
    /// longer than its cap.
    #[tokio::test]
    async fn the_record_waits_for_the_session_then_no_longer_than_the_cap() {
        let w = words();
        let tail = of(&w);
        let open = tail.open();
        tail.voice();
        assert!(pending(&w));
        let closer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(open);
        });
        let waited = settled(&w, RECORD_WAIT).await;
        closer.await.unwrap();
        assert!(waited >= Duration::from_millis(150) && waited < Duration::from_secs(1), "{waited:?}");
        assert!(!pending(&w), "closed");

        // A session that never closes does not hold the record past the cap.
        let stuck = tail.open();
        tail.voice();
        let waited = settled(&w, Duration::from_millis(300)).await;
        assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(1), "{waited:?}");
        drop(stuck);
    }

    /// Two sessions on one transcript (a fresh retry): both have to close.
    /// Another call's transcript is not this one.
    #[tokio::test]
    async fn every_session_on_the_transcript_counts_and_only_its_own() {
        let w = words();
        let other = words();
        let tail = of(&w);
        let (a, b) = (tail.open(), tail.open());
        tail.voice();
        assert!(Arc::ptr_eq(&tail, &of(&w)));
        assert!(!pending(&other));
        drop(a);
        assert!(pending(&w));
        drop(b);
        assert!(!pending(&w));
        assert!(recent(None, true), "still speaking");
        assert!(!recent(None, false));
    }
}
