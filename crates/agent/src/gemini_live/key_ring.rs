// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The Gemini keys a call may use (the main key, then the backup keys) and
//! which of them are resting after a reached limit or a failure. A key that
//! fails is set aside for a while and the call goes on at once on the next
//! one; the resting times are shared by every call of this Bageo, and by
//! every other request to Gemini ([`with_keys`]: summaries, translations,
//! the pre-dial check, voice samples, contact files, chat commands).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::time::Instant;

use super::model::{model_gone, non_blocking_refused};

/// How long a key rests after its limit was reached or its line failed.
pub(crate) const LIMIT_REST: Duration = Duration::from_secs(60);
/// How long a key the service refused (not valid, no permission) rests.
pub(crate) const KEY_REST: Duration = Duration::from_secs(600);

/// What went wrong with a key, told from the error (never the key itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyTrouble {
    /// Quota, rate or spending limit (429, `RESOURCE_EXHAUSTED`).
    Limit,
    /// The key is not valid, expired or has no permission.
    Key,
    /// The connection failed, timed out or closed before the session was up.
    Line,
}

impl KeyTrouble {
    /// The trouble an error of a Live connection tells, or `None` when another
    /// key would fail the same way (a model that is gone, a refused declaration).
    pub(crate) fn of(why: &str) -> Option<Self> {
        if model_gone(why) {
            return None;
        }
        match crate::voice_preview::ai_fail_kind(why) {
            crate::voice_preview::AiFailKind::Quota => return Some(KeyTrouble::Limit),
            crate::voice_preview::AiFailKind::Key => return Some(KeyTrouble::Key),
            crate::voice_preview::AiFailKind::Other => {}
        }
        if non_blocking_refused(why) {
            return None;
        }
        let w = why.to_ascii_lowercase();
        ["ws connect", "connect timeout", "timed out", "timeout", "ws closed", "ws error", "connection reset", "connection refused", "broken pipe"]
            .iter()
            .any(|k| w.contains(k))
            .then_some(KeyTrouble::Line)
    }

    /// The trouble the error of a request (not a Live connection) tells: only
    /// the key's limit or a refused key. A failed line, a model that is gone or
    /// a request the service did not take would fail the same on another key.
    pub(crate) fn of_reply(why: &str) -> Option<Self> {
        Self::of(why).filter(|t| *t != KeyTrouble::Line)
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            KeyTrouble::Limit => "limit",
            KeyTrouble::Key => "key",
            KeyTrouble::Line => "line",
        }
    }

    fn rest(self) -> Duration {
        match self {
            KeyTrouble::Limit | KeyTrouble::Line => LIMIT_REST,
            KeyTrouble::Key => KEY_REST,
        }
    }
}

/// A failed line is seldom the key's: it moves to one more key, no further,
/// and the key does not rest for it.
const LINE_MOVES: u32 = 1;

/// The keys tried on one attempt to open a session, and how many of them
/// failed on the line rather than on the key.
#[derive(Debug, Default)]
pub(crate) struct Tried {
    keys: Vec<usize>,
    lines: u32,
}

/// Until when each key rests, by a hash of the key (the key is not kept here).
type RestTable = Arc<Mutex<HashMap<u64, Instant>>>;

fn shared_table() -> RestTable {
    static TABLE: OnceLock<RestTable> = OnceLock::new();
    TABLE.get_or_init(Default::default).clone()
}

fn fingerprint(key: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

/// The keys of one call, in the order they are tried, and the one in use.
pub(crate) struct KeyRing {
    keys: Vec<String>,
    at: usize,
    table: RestTable,
}

impl KeyRing {
    /// `keys`: the main key first, then the backup keys (trimmed, each once,
    /// none empty). Resting times are those of every call.
    pub(crate) fn new(keys: &[String]) -> Self {
        Self::with_table(keys, shared_table())
    }

    fn with_table(keys: &[String], table: RestTable) -> Self {
        const MAX_RING_KEYS: usize = 17;
        let mut out: Vec<String> = Vec::with_capacity(keys.len().min(MAX_RING_KEYS));
        let mut seen = std::collections::HashSet::new();
        for k in keys {
            let k = k.trim();
            if !k.is_empty() && seen.insert(k) {
                out.push(k.to_string());
                if out.len() >= MAX_RING_KEYS {
                    break;
                }
            }
        }
        KeyRing { keys: out, at: 0, table }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    pub(crate) fn key(&self, i: usize) -> &str {
        &self.keys[i]
    }

    /// The key the call is on now.
    pub(crate) fn current(&self) -> usize {
        self.at
    }

    /// The key in use now: what the call's other requests (the second look at
    /// sales / scam) go on, so they follow the call when it moves to a backup.
    pub(crate) fn in_use(&self) -> &str {
        &self.keys[self.at]
    }

    pub(crate) fn resting(&self, i: usize, now: Instant) -> bool {
        let table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.get(&fingerprint(&self.keys[i])).is_some_and(|until| now < *until)
    }

    /// The first key in order (the main key first) that is not resting.
    pub(crate) fn first_ready(&self, now: Instant) -> Option<usize> {
        let table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        (0..self.keys.len()).find(|&i| {
            !table.get(&fingerprint(&self.keys[i])).is_some_and(|until| now < *until)
        })
    }

    /// The key a call starts on: the first ready one; when all rest, the main
    /// key, as without backup keys.
    pub(crate) fn start_at(&self, now: Instant) -> usize {
        self.first_ready(now).unwrap_or(0)
    }

    /// The key a fresh session of the call goes on: the first ready one;
    /// when all rest, the one in use, as without backup keys.
    pub(crate) fn rotate_to(&self, now: Instant) -> usize {
        self.first_ready(now).unwrap_or(self.at)
    }

    /// Key `i` opened a session: the call is on it, and it rests no more.
    pub(crate) fn settle(&mut self, i: usize) {
        self.at = i;
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.remove(&fingerprint(&self.keys[i]));
    }

    /// Key `i` rests for what `trouble` asks (a longer rest already set stays).
    pub(crate) fn rest(&self, i: usize, trouble: KeyTrouble, now: Instant) {
        let until = now + trouble.rest();
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.retain(|_, t| now < *t);
        let slot = table.entry(fingerprint(&self.keys[i])).or_insert(until);
        if *slot < until {
            *slot = until;
        }
    }

    /// Key `at` failed with `why`: when the failure is the key's limit or a
    /// refused key ([`KeyTrouble::of`]) it rests, and the next key that was not
    /// tried on this attempt (`tried`) and is not resting is given at once, with
    /// the trouble. A failed line moves on [`LINE_MOVES`] time on an attempt
    /// and rests no key. `None`: the failure is not the key's, or no key is left.
    pub(crate) fn fail_over(
        &self,
        at: usize,
        why: &str,
        tried: &mut Tried,
        now: Instant,
    ) -> Option<(usize, KeyTrouble)> {
        let trouble = KeyTrouble::of(why)?;
        self.fail_over_for(at, trouble, tried, now)
    }

    /// [`Self::fail_over`] with the trouble already told.
    fn fail_over_for(&self, at: usize, trouble: KeyTrouble, tried: &mut Tried, now: Instant) -> Option<(usize, KeyTrouble)> {
        if !tried.keys.contains(&at) {
            tried.keys.push(at);
        }
        if trouble == KeyTrouble::Line {
            tried.lines += 1;
            if tried.lines > LINE_MOVES {
                return None;
            }
        } else {
            self.rest(at, trouble, now);
        }
        let table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let next = (0..self.keys.len()).find(|i| {
            !tried.keys.contains(i)
                && !table.get(&fingerprint(&self.keys[*i])).is_some_and(|until| now < *until)
        })?;
        Some((next, trouble))
    }

    /// `n/len` for the log (never the key).
    pub(crate) fn label(&self, i: usize) -> String {
        format!("{}/{}", i + 1, self.keys.len())
    }
}

/// `ask` with the first key of `keys` (the main key first, then the backup
/// keys) that is not resting. When that key's limit is reached or the key is
/// refused ([`KeyTrouble::of_reply`]), it rests and `ask` goes on at once with
/// the next key that is neither tried nor resting. Any other error, or no key
/// left: that error, as with one key. With every key resting the main key is
/// asked, as without backup keys; with no key at all, `ask` gets an empty one.
/// `what` names the request in the log (the keys never show, only `n/len`).
pub(crate) async fn with_keys<T, F, Fut>(keys: &[String], what: &str, mut ask: F) -> anyhow::Result<T>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let mut ring = KeyRing::new(keys);
    if ring.is_empty() {
        return ask(String::new()).await;
    }
    let mut tried = Tried::default();
    let mut at = ring.start_at(Instant::now());
    loop {
        match ask(ring.key(at).to_string()).await {
            Ok(v) => {
                ring.settle(at);
                return Ok(v);
            }
            Err(e) => {
                let next = KeyTrouble::of_reply(&format!("{e:#}")).and_then(|t| ring.fail_over_for(at, t, &mut tried, Instant::now()));
                let Some((next, trouble)) = next else {
                    return Err(e);
                };
                tracing::warn!("{what}: gemini key {} {}, on to key {}", ring.label(at), trouble.as_str(), ring.label(next));
                at = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUOTA: &str = "gemini setup error: {\"code\":429,\"message\":\"Resource has been exhausted (e.g. check quota).\",\"status\":\"RESOURCE_EXHAUSTED\"}";

    fn ring(keys: &[&str]) -> KeyRing {
        KeyRing::with_table(&keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(), RestTable::default())
    }

    #[test]
    fn the_main_key_comes_first_and_each_key_once() {
        let r = ring(&[" test-key-a ", "", "test-key-b", "test-key-a", "test-key-c"]);
        assert_eq!(r.len(), 3);
        assert_eq!((r.key(0), r.key(1), r.key(2)), ("test-key-a", "test-key-b", "test-key-c"));
        assert_eq!(r.label(1), "2/3");
        assert!(ring(&["", "  "]).is_empty());
    }

    #[test]
    fn a_reached_limit_goes_to_the_next_key_at_once() {
        let r = ring(&["test-key-a", "test-key-b", "test-key-c"]);
        let now = Instant::now();
        let mut tried = Tried::default();
        assert_eq!(r.fail_over(0, QUOTA, &mut tried, now), Some((1, KeyTrouble::Limit)));
        assert!(r.resting(0, now) && !r.resting(1, now));
        // No wait: the same instant gives the next key, and it is ready.
        assert_eq!(r.first_ready(now), Some(1));
        assert_eq!(r.fail_over(1, "gemini live ws connect: IO error: Connection refused (os error 111)", &mut tried, now), Some((2, KeyTrouble::Line)));
        assert_eq!(r.fail_over(2, "gemini setup error: {\"code\":403,\"status\":\"PERMISSION_DENIED\"}", &mut tried, now), None, "no key left");
        assert!(r.resting(2, now));
        assert_eq!(r.first_ready(now), Some(1), "a failed line rests no key");
    }

    /// A line that fails or is slow is seldom the key's: one more key, not every key.
    #[test]
    fn a_failed_line_moves_to_one_more_key_only() {
        let r = ring(&["test-key-a", "test-key-b", "test-key-c", "test-key-d"]);
        let now = Instant::now();
        let mut tried = Tried::default();
        assert_eq!(
            r.fail_over(0, "gemini rotate timed out after 10s", &mut tried, now),
            Some((1, KeyTrouble::Line))
        );
        assert_eq!(
            r.fail_over(
                1,
                "gemini live ws connect timeout after 12s",
                &mut tried,
                now
            ),
            None
        );
        assert_eq!(r.first_ready(now), Some(0), "no key rests for the line");
        // A limit on the key after that still moves on, to a key not tried yet.
        assert_eq!(
            r.fail_over(1, QUOTA, &mut tried, now),
            Some((2, KeyTrouble::Limit))
        );
        // A new attempt has its own line move.
        let mut again = Tried::default();
        assert_eq!(
            r.fail_over(0, "gemini ws closed (none) before setup", &mut again, now),
            Some((2, KeyTrouble::Line))
        );
    }

    #[test]
    fn the_key_in_use_follows_the_call() {
        let mut r = ring(&["test-key-a", "test-key-b"]);
        assert_eq!(r.in_use(), "test-key-a");
        r.settle(1);
        assert_eq!(r.in_use(), "test-key-b");
    }

    #[test]
    fn a_rested_key_is_back_once_its_rest_is_over() {
        let mut r = ring(&["test-key-a", "test-key-b"]);
        let t0 = Instant::now();
        r.rest(0, KeyTrouble::Limit, t0);
        assert_eq!(r.start_at(t0), 1, "the main key rests: the backup first");
        assert_eq!(r.rotate_to(t0 + LIMIT_REST - Duration::from_secs(1)), 1);
        assert_eq!(r.rotate_to(t0 + LIMIT_REST), 0, "back on the main key once it rested");
        r.rest(1, KeyTrouble::Key, t0);
        assert!(r.resting(1, t0 + LIMIT_REST), "a refused key rests longer");
        assert!(!r.resting(1, t0 + KEY_REST));
        // A key that opened a session rests no more.
        r.rest(0, KeyTrouble::Limit, t0);
        r.settle(0);
        assert!(!r.resting(0, t0));
        assert_eq!(r.current(), 0);
    }

    #[test]
    fn with_every_key_resting_the_call_goes_on_as_before() {
        let mut r = ring(&["test-key-a", "test-key-b"]);
        let now = Instant::now();
        r.rest(0, KeyTrouble::Limit, now);
        r.rest(1, KeyTrouble::Limit, now);
        assert_eq!(r.first_ready(now), None);
        assert_eq!(r.start_at(now), 0, "a new call tries the main key, as without backups");
        r.settle(1);
        r.rest(1, KeyTrouble::Limit, now);
        assert_eq!(r.rotate_to(now), 1, "a fresh session tries the key in use");
        assert_eq!(
            r.fail_over(1, QUOTA, &mut Tried::default(), now),
            None,
            "and the call ends as before when it fails"
        );
    }

    #[test]
    fn rest_times_are_shared_by_every_call() {
        let table = RestTable::default();
        let keys = vec!["test-key-a".to_string(), "test-key-b".to_string()];
        let one = KeyRing::with_table(&keys, table.clone());
        let now = Instant::now();
        one.fail_over(0, QUOTA, &mut Tried::default(), now);
        let next_call = KeyRing::with_table(&keys, table);
        assert_eq!(next_call.start_at(now), 1);
    }

    /// Keys of their own: [`with_keys`] rests them in the table every call shares.
    fn own_keys(tag: &str) -> Vec<String> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        ["a", "b", "c"].iter().map(|k| format!("test-{tag}-{k}-{id}")).collect()
    }

    /// Asks with `keys`, failing with `fails(key)` when that says so; the keys asked, in order.
    async fn ask_with(keys: &[String], fails: impl Fn(&str) -> Option<&'static str>) -> (anyhow::Result<String>, Vec<String>) {
        let asked = Mutex::new(Vec::new());
        let r = with_keys(keys, "test", |k| {
            asked.lock().unwrap().push(k.clone());
            let why = fails(&k);
            async move {
                match why {
                    Some(why) => Err(anyhow::anyhow!("{why}")),
                    None => Ok(k),
                }
            }
        })
        .await;
        (r, asked.into_inner().unwrap())
    }

    #[tokio::test]
    async fn a_request_goes_on_at_once_with_a_backup_key_when_the_main_key_is_at_its_limit() {
        let keys = own_keys("limit");
        let main = keys[0].clone();
        let limit = |k: &str| (k == main).then_some("summary model=m status 429 Too Many Requests: {\"error\":{\"status\":\"RESOURCE_EXHAUSTED\"}}");
        let (r, asked) = ask_with(&keys, limit).await;
        assert_eq!(r.unwrap(), keys[1]);
        assert_eq!(asked, [keys[0].clone(), keys[1].clone()]);
        // The main key rests for every request now: the next one starts on the backup.
        let (r, asked) = ask_with(&keys, |_| None).await;
        assert_eq!((r.unwrap(), asked.len()), (keys[1].clone(), 1));
        assert!(KeyRing::new(&keys).resting(0, Instant::now()), "the rest is the one Live calls see too");
    }

    #[tokio::test]
    async fn a_refused_key_goes_to_the_next_and_a_main_key_left_empty_starts_on_the_backup() {
        let keys = own_keys("refused");
        for why in [
            "Gemini answered status 400 Bad Request: {\"error\":{\"message\":\"API key not valid. Please pass a valid API key.\"}}",
            "summary model=m status 401 Unauthorized: {}",
            "summary model=m status 403 Forbidden: {\"error\":{\"status\":\"PERMISSION_DENIED\"}}",
        ] {
            let keys = own_keys("refused-each");
            let first = keys[0].clone();
            let (r, _) = ask_with(&keys, |k| (k == first).then_some(why)).await;
            assert_eq!(r.unwrap(), keys[1], "{why}");
        }
        // No main key, only backups: the first backup is asked.
        let backups = vec![String::new(), keys[1].clone(), keys[2].clone()];
        let (r, asked) = ask_with(&backups, |_| None).await;
        assert_eq!((r.unwrap(), asked), (keys[1].clone(), vec![keys[1].clone()]));
    }

    #[tokio::test]
    async fn a_failure_that_is_not_the_keys_stays_on_the_key() {
        for why in [
            "summary model=m status 400 Bad Request: {\"error\":{\"message\":\"Invalid JSON payload received.\"}}",
            "summary model=gemini-x status 404 Not Found: models/gemini-x is not found for API version v1beta",
            "summary chat request: operation timed out",
            "summary model=m status 503 Service Unavailable: overloaded",
        ] {
            let keys = own_keys("other");
            let (r, asked) = ask_with(&keys, |_| Some(why)).await;
            assert_eq!(format!("{:#}", r.unwrap_err()), why);
            assert_eq!(asked, [keys[0].clone()], "{why}: no other key tried");
            assert_eq!(KeyRing::new(&keys).first_ready(Instant::now()), Some(0), "{why}: no key rests");
        }
    }

    #[tokio::test]
    async fn with_every_key_at_its_limit_a_request_fails_as_with_one_key_and_then_tries_the_main_key() {
        let keys = own_keys("all");
        let quota = |_: &str| Some("summary model=m status 429 Too Many Requests: quota");
        let (r, asked) = ask_with(&keys, quota).await;
        assert!(format!("{:#}", r.unwrap_err()).contains("429"));
        assert_eq!(asked, keys, "each key once");
        let (r, asked) = ask_with(&keys, |_| None).await;
        assert_eq!((r.unwrap(), asked.len()), (keys[0].clone(), 1), "all resting: the main key, as before");
        // No key at all: asked once with none.
        let (r, asked) = ask_with(&[], |_| None).await;
        assert_eq!((r.unwrap(), asked), (String::new(), vec![String::new()]));
    }

    #[test]
    fn only_a_failure_of_the_key_moves_to_another() {
        for why in [
            QUOTA,
            "gemini server error: {\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\"}",
            "gemini ws closed before setup: Some(CloseFrame { code: Error, reason: \"You exceeded your current quota\" })",
            "gemini setup error: {\"code\":429,\"message\":\"invalid argument: quota exceeded\"}",
        ] {
            assert_eq!(KeyTrouble::of(why), Some(KeyTrouble::Limit), "{why}");
        }
        assert_eq!(KeyTrouble::of("gemini setup error: {\"code\":400,\"message\":\"API key not valid.\"}"), Some(KeyTrouble::Key));
        for why in [
            "gemini live ws connect timeout after 12s",
            "gemini rotate connect: IO error: Connection reset by peer",
            "gemini rotate timed out after 10s",
            "gemini ws closed (none) before setup",
        ] {
            assert_eq!(KeyTrouble::of(why), Some(KeyTrouble::Line), "{why}");
        }
        for why in [
            "gemini ws closed before setup: models/gemini-x is not found for API version v1beta, or is not supported for bidiGenerateContent",
            "gemini setup error: {\"code\":400,\"message\":\"Invalid JSON payload received. Unknown name \\\"behavior\\\"\"}",
        ] {
            assert_eq!(KeyTrouble::of(why), None, "{why}");
        }
    }
}
