// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Calls whose summary waits for the summary service's quota
//! ([`crate::summary::quota_back_at`]). Kept in `summary_retry.json` next to
//! the call records (a restart loses none); once the quota is back they are
//! summarized again one by one, a few seconds apart, the notes are updated and
//! the owner gets the summary as a notification of its own.
//!
//! A call is given up on after [`MAX_TRIES`] tries, or when it is more than
//! [`MAX_AGE_HOURS`] old; a call the owner deleted is dropped.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

/// Tries after the first summary, at most.
pub const MAX_TRIES: u32 = 3;
/// A call older than this is not summarized again.
pub const MAX_AGE_HOURS: i64 = 48;
/// Between two calls summarized again, so a quota just back is not used up at once.
pub const GAP: Duration = Duration::from_secs(8);
/// After a try that failed for another reason (no answer in time, a server error).
pub(crate) const FAILED_WAIT_MINUTES: i64 = 30;
/// The longest the worker sleeps without looking (the clock may have been
/// changed or the computer asleep).
pub const IDLE: Duration = Duration::from_secs(300);

/// A call waiting for its summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub call_id: String,
    pub caller: String,
    pub serial: String,
    /// What the summary model reads ([`crate::summary::build_summary_input`]),
    /// as the call's end built it.
    pub input: String,
    /// The caller is a contact, a Whitelist number or marked safe.
    #[serde(default)]
    pub trusted: bool,
    /// The stand-in summary in the notes; the summary takes its place.
    pub stand_in: String,
    /// Send the summary as a notification once written.
    #[serde(default)]
    pub notify: bool,
    /// The AI's call-back with an appointment's answer (its own title).
    #[serde(default)]
    pub callback: bool,
    /// The notice at the end of the call marked this sales / scam
    /// (`judged || stalled`). An older queue file has no field: an ordinary summary.
    #[serde(default)]
    pub scam: bool,
    /// ISO country of the SIM that notice looked the contact up with: this
    /// call's `sim_country`, else the SIM the phone reported last. None when
    /// neither was known. An older queue file has no field: looked up with no SIM.
    #[serde(default)]
    pub sim_country: Option<String>,
    /// When the call ended.
    #[serde(with = "stamp")]
    pub call_at: DateTime<Utc>,
    /// When to try next.
    #[serde(with = "stamp")]
    pub due: DateTime<Utc>,
    /// Tries made so far (not counting the summary at the end of the call).
    #[serde(default)]
    pub tries: u32,
    /// A daily quota is still out until this time. Missing on an older queue
    /// file. Written only when set, so an older program ignores the field.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "stamp::opt")]
    pub daily_until: Option<DateTime<Utc>>,
}

impl Pending {
    /// The SIM country passed to the contact lookup. None when this call had
    /// none, or the queue file is from before the field was kept.
    pub fn contact_region(&self) -> Option<&str> {
        self.sim_country.as_deref()
    }
}

/// A time on disk as RFC 3339 text.
mod stamp {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&t.to_rfc3339_opts(SecondsFormat::Secs, true))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let text = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&text)
            .map(|t| t.with_timezone(&Utc))
            .map_err(serde::de::Error::custom)
    }

    /// [`Option<DateTime>`] the same way. Absent or null is none.
    pub mod opt {
        use super::*;

        pub fn serialize<S: Serializer>(t: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
            match t {
                Some(t) => {
                    let text = t.to_rfc3339_opts(SecondsFormat::Secs, true);
                    s.serialize_some(&text)
                }
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DateTime<Utc>>, D::Error> {
            match Option::<String>::deserialize(d)? {
                None => Ok(None),
                Some(text) => DateTime::parse_from_rfc3339(&text)
                    .map(|t| Some(t.with_timezone(&Utc)))
                    .map_err(serde::de::Error::custom),
            }
        }
    }
}

/// How one try went.
#[derive(Debug, Clone, PartialEq)]
pub enum Attempt {
    /// A model wrote this summary.
    Done(String),
    /// The quota is still out: back at this time.
    Quota(DateTime<Utc>),
    /// No summary for another reason.
    Failed,
}

/// What becomes of the call after a try.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Done(String),
    Later(DateTime<Utc>),
    /// Wait until `at` without using up the last try. A daily quota is still
    /// out, so one try is kept for after it comes back.
    Hold(DateTime<Utc>),
    GiveUp(&'static str),
}

/// Why a call is not tried again at all: too old, or tried enough.
pub fn give_up_before(p: &Pending, now: DateTime<Utc>) -> Option<&'static str> {
    if now - p.call_at > chrono::Duration::hours(MAX_AGE_HOURS) {
        Some("older than 48 hours")
    } else if p.tries >= MAX_TRIES {
        Some("tried 3 times")
    } else {
        None
    }
}

/// The step after a try (`p.tries` not yet counting it).
pub fn after(p: &Pending, attempt: Attempt, now: DateTime<Utc>) -> Step {
    let tries = p.tries + 1;
    // The short tries may run out while a daily quota is still out. Keep one
    // try for after it comes back, instead of giving up.
    let hold = p.daily_until.filter(|d| now < *d);
    match attempt {
        Attempt::Done(text) => Step::Done(text),
        _ if tries >= MAX_TRIES && hold.is_some() => Step::Hold(hold.unwrap()),
        _ if tries >= MAX_TRIES => Step::GiveUp("tried 3 times"),
        Attempt::Quota(at) => Step::Later(at.max(now)),
        Attempt::Failed => Step::Later(now + chrono::Duration::minutes(FAILED_WAIT_MINUTES)),
    }
}

/// The calls waiting, kept on disk.
#[derive(Clone)]
pub struct Store {
    path: PathBuf,
    list: Arc<Mutex<Vec<Pending>>>,
    wake: Arc<tokio::sync::Notify>,
}

impl Store {
    /// The list kept in `path`, read now (a missing or unreadable file is an empty list).
    pub fn open(path: PathBuf) -> Store {
        let list: Vec<Pending> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !list.is_empty() {
            info!("summary retry: {} call(s) waiting for their summary", list.len());
        }
        Store { path, list: Arc::new(Mutex::new(list)), wake: Arc::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pending>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, list: &[Pending]) {
        let path = &self.path;
        let tmp = tmp_path(path);
        let body = match serde_json::to_vec(list) {
            Ok(b) => b,
            Err(e) => {
                warn!("summary retry list not saved: {e}");
                return;
            }
        };
        if let Err(e) = crate::private_file::write_atomic(path, &tmp, &body) {
            warn!("summary retry list not saved: {e}");
        }
    }

    /// Wait for a call's summary (one already waiting is replaced).
    pub fn add(&self, p: Pending) {
        {
            let mut list = self.lock();
            list.retain(|x| x.call_id != p.call_id);
            info!("summary retry queued call_id={} due={}", p.call_id, p.due.to_rfc3339());
            list.push(p);
            self.save(&list);
        }
        self.wake.notify_one();
    }

    #[cfg(test)]
    pub fn list(&self) -> Vec<Pending> {
        self.lock().clone()
    }

    /// When the next call is due.
    pub fn next_due(&self) -> Option<DateTime<Utc>> {
        self.lock().iter().map(|p| p.due).min()
    }

    /// The call due first, if one is due at `now`.
    pub fn first_due(&self, now: DateTime<Utc>) -> Option<Pending> {
        self.lock().iter().filter(|p| p.due <= now).min_by_key(|p| p.due).cloned()
    }

    pub fn remove(&self, call_id: &str) {
        let mut list = self.lock();
        let before = list.len();
        list.retain(|x| x.call_id != call_id);
        if list.len() != before {
            self.save(&list);
        }
    }

    /// After a try that did not write the summary: counted, and the call (and
    /// every other one due before `at`: the quota is the same) waits until `at`.
    fn later(&self, call_id: &str, at: DateTime<Utc>, quota: bool) {
        let mut list = self.lock();
        for p in list.iter_mut() {
            if p.call_id == call_id {
                p.tries += 1;
                p.due = at;
            } else if quota && p.due < at {
                p.due = at;
            }
        }
        self.save(&list);
    }

    /// The last try is kept for after a daily quota comes back: the due moves,
    /// the try is not counted.
    fn hold(&self, call_id: &str, at: DateTime<Utc>) {
        let mut list = self.lock();
        for p in list.iter_mut() {
            if p.call_id == call_id {
                p.due = at;
            }
        }
        self.save(&list);
    }

    /// Woken when a call is added.
    pub async fn woken(&self) {
        self.wake.notified().await
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

static STORE: OnceLock<Store> = OnceLock::new();

/// The running agent's list (set once at startup).
pub fn install(store: Store) {
    let _ = STORE.set(store);
}

pub fn current() -> Option<&'static Store> {
    STORE.get()
}

/// What the retry needs from the rest of Bageo.
pub(crate) trait Redo {
    /// The call's record is still there (the owner did not delete it).
    async fn exists(&self, call_id: &str) -> bool;
    async fn summarize(&self, p: &Pending) -> Attempt;
    /// Put the summary in the notes and send it.
    async fn finish(&self, p: &Pending, summary: &str);
    /// Put a plain stand-in in the notes (no more "the summary will come").
    async fn give_up(&self, p: &Pending);
}

/// Try the call due first, if one is due. `None`: nothing due.
pub(crate) async fn run_one<R: Redo>(store: &Store, redo: &R, now: DateTime<Utc>) -> Option<Step> {
    let p = store.first_due(now)?;
    if !redo.exists(&p.call_id).await {
        info!("summary retry skipped call_id={}: the call was deleted", p.call_id);
        store.remove(&p.call_id);
        return Some(Step::GiveUp("deleted"));
    }
    if let Some(why) = give_up_before(&p, now) {
        warn!("summary retry given up call_id={}: {why}", p.call_id);
        redo.give_up(&p).await;
        store.remove(&p.call_id);
        return Some(Step::GiveUp(why));
    }
    let attempt = redo.summarize(&p).await;
    let quota = matches!(attempt, Attempt::Quota(_));
    let step = after(&p, attempt, now);
    match &step {
        Step::Done(text) => {
            info!("summary retry done call_id={} try={}", p.call_id, p.tries + 1);
            redo.finish(&p, text).await;
            store.remove(&p.call_id);
        }
        Step::Later(at) => {
            info!("summary retry later call_id={} try={} quota={quota} due={}", p.call_id, p.tries + 1, at.to_rfc3339());
            store.later(&p.call_id, *at, quota);
        }
        Step::Hold(at) => {
            info!("summary retry held call_id={} try={} due={}", p.call_id, p.tries, at.to_rfc3339());
            store.hold(&p.call_id, *at);
        }
        Step::GiveUp(why) => {
            warn!("summary retry given up call_id={}: {why}", p.call_id);
            redo.give_up(&p).await;
            store.remove(&p.call_id);
        }
    }
    Some(step)
}

/// How long the worker sleeps before it looks again.
pub fn wait_from(store: &Store, now: DateTime<Utc>) -> Duration {
    store
        .next_due()
        .map(|at| (at - now).to_std().unwrap_or(Duration::ZERO))
        .unwrap_or(IDLE)
        .min(IDLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    fn temp_file(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("bageo-summary-retry-{tag}-{}", uuid::Uuid::new_v4().simple()))
            .join("summary_retry.json")
    }

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn pending(id: &str, call_at: &str, due: &str) -> Pending {
        Pending {
            call_id: id.into(),
            caller: "+15555550123".into(),
            serial: "phone-1".into(),
            input: "Caller: Hello, I have a parcel for you.".into(),
            trusted: false,
            stand_in: "About: \"Hello, I have a parcel for you.\"".into(),
            notify: true,
            callback: false,
            scam: false,
            sim_country: None,
            call_at: t(call_at),
            due: t(due),
            tries: 0,
            daily_until: None,
        }
    }

    /// A made-up Bageo: the answers given in turn, what it was asked to do.
    #[derive(Default)]
    struct Fake {
        answers: Mutex<VecDeque<Attempt>>,
        deleted: HashSet<String>,
        finished: Mutex<Vec<(String, String)>>,
        given_up: Mutex<Vec<String>>,
        asked: Mutex<u32>,
    }

    impl Redo for Fake {
        async fn exists(&self, call_id: &str) -> bool {
            !self.deleted.contains(call_id)
        }
        async fn summarize(&self, _p: &Pending) -> Attempt {
            *self.asked.lock().unwrap() += 1;
            self.answers.lock().unwrap().pop_front().unwrap_or(Attempt::Failed)
        }
        async fn finish(&self, p: &Pending, summary: &str) {
            self.finished.lock().unwrap().push((p.call_id.clone(), summary.to_string()));
        }
        async fn give_up(&self, p: &Pending) {
            self.given_up.lock().unwrap().push(p.call_id.clone());
        }
    }

    fn fake(answers: Vec<Attempt>) -> Fake {
        Fake { answers: Mutex::new(answers.into()), ..Default::default() }
    }

    #[test]
    fn the_list_is_kept_on_disk_and_read_back_after_a_restart() {
        let path = temp_file("disk");
        let store = Store::open(path.clone());
        assert!(store.list().is_empty());
        let a = pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z");
        let b = pending("c2", "2026-12-07T05:10:00Z", "2026-12-07T08:02:00Z");
        store.add(a.clone());
        store.add(b.clone());
        // The same call again replaces the first.
        let mut a2 = a.clone();
        a2.due = t("2026-12-07T09:00:00Z");
        store.add(a2.clone());
        drop(store);
        let again = Store::open(path.clone());
        let mut got = again.list();
        got.sort_by(|x, y| x.call_id.cmp(&y.call_id));
        assert_eq!(got, vec![a2, b.clone()]);
        again.remove("c1");
        assert_eq!(Store::open(path.clone()).list(), vec![b]);
        // A broken file is an empty list, not a stop.
        std::fs::write(&path, b"{not json").unwrap();
        assert!(Store::open(path.clone()).list().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_steps_after_a_try() {
        let now = t("2026-12-07T08:05:00Z");
        let p = pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z");
        assert_eq!(after(&p, Attempt::Done("About: parcel".into()), now), Step::Done("About: parcel".into()));
        let back = t("2026-12-08T08:02:00Z");
        assert_eq!(after(&p, Attempt::Quota(back), now), Step::Later(back));
        // The kind and the SIM do not change when a call is tried again.
        let marked = Pending { scam: true, sim_country: Some("us".into()), ..p.clone() };
        assert_eq!(after(&marked, Attempt::Quota(back), now), after(&p, Attempt::Quota(back), now));
        assert_eq!(after(&marked, Attempt::Failed, now), after(&p, Attempt::Failed, now));
        assert_eq!(after(&p, Attempt::Failed, now), Step::Later(now + chrono::Duration::minutes(30)));
        let last = Pending { tries: MAX_TRIES - 1, ..p.clone() };
        assert_eq!(after(&last, Attempt::Quota(back), now), Step::GiveUp("tried 3 times"));
        assert_eq!(after(&last, Attempt::Done("ok".into()), now), Step::Done("ok".into()));
        assert_eq!(give_up_before(&p, now), None);
        assert_eq!(give_up_before(&p, t("2026-12-09T05:00:01Z")), Some("older than 48 hours"));
    }

    #[tokio::test]
    async fn a_due_call_is_summarized_again_and_sent() {
        let path = temp_file("done");
        let store = Store::open(path.clone());
        store.add(pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z"));
        let redo = fake(vec![Attempt::Done("Caller: Lee\nAbout: a parcel".into())]);
        // Not yet due: nothing is tried.
        assert_eq!(run_one(&store, &redo, t("2026-12-07T08:00:00Z")).await, None);
        assert_eq!(*redo.asked.lock().unwrap(), 0);
        let step = run_one(&store, &redo, t("2026-12-07T08:03:00Z")).await;
        assert_eq!(step, Some(Step::Done("Caller: Lee\nAbout: a parcel".into())));
        assert_eq!(redo.finished.lock().unwrap().clone(), vec![("c1".to_string(), "Caller: Lee\nAbout: a parcel".to_string())]);
        assert!(Store::open(path.clone()).list().is_empty());
        // Already sent: a later look does not send it again.
        assert_eq!(run_one(&store, &redo, t("2026-12-07T08:03:00Z")).await, None);
        assert_eq!(redo.finished.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_older_queue_file_loads_and_the_sim_is_kept_for_the_lookup() {
        let path = temp_file("old-queue");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A queue file from before the kind and the SIM were kept.
        let old = r#"[{
            "call_id":"c-old",
            "caller":"+15555550199",
            "serial":"phone-fictional",
            "input":"Caller: Hello, this is a made-up call.",
            "trusted":false,
            "stand_in":"About: hello",
            "notify":true,
            "callback":false,
            "call_at":"2026-12-07T05:00:00Z",
            "due":"2026-12-07T08:02:00Z",
            "tries":0
        }]"#;
        std::fs::write(&path, old).unwrap();
        let got = Store::open(path.clone()).list();
        assert_eq!(got.len(), 1);
        assert!(!got[0].scam && !got[0].callback);
        assert_eq!(got[0].contact_region(), None);
        assert_eq!(got[0].caller, "+15555550199");
        assert_eq!(got[0].daily_until, None, "an older queue file has no daily hold");

        let marked = Pending {
            call_id: "c-new".into(),
            scam: true,
            sim_country: Some("us".into()),
            callback: true,
            ..got[0].clone()
        };
        assert_eq!(marked.contact_region(), Some("us"));
        Store::open(path.clone()).add(marked.clone());
        let again = Store::open(path.clone()).list();
        let found = again.iter().find(|p| p.call_id == "c-new").expect("kept");
        assert!(found.scam && found.callback);
        assert_eq!(found.contact_region(), Some("us"));
        let old_still = again.iter().find(|p| p.call_id == "c-old").expect("old file still loads");
        assert_eq!(old_still.contact_region(), None);
        assert!(!old_still.scam);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn the_quota_still_out_moves_every_waiting_call_to_the_next_time() {
        let path = temp_file("later");
        let store = Store::open(path.clone());
        store.add(pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z"));
        store.add(pending("c2", "2026-12-07T05:30:00Z", "2026-12-07T08:02:00Z"));
        let back = t("2026-12-08T08:02:00Z");
        let redo = fake(vec![Attempt::Quota(back)]);
        let now = t("2026-12-07T08:03:00Z");
        assert_eq!(run_one(&store, &redo, now).await, Some(Step::Later(back)));
        // Only one request went out; the other call waits too, its tries untouched.
        assert_eq!(*redo.asked.lock().unwrap(), 1);
        assert_eq!(run_one(&store, &redo, now).await, None);
        let list = Store::open(path.clone()).list();
        assert!(list.iter().all(|p| p.due == back), "{list:?}");
        let tries: Vec<u32> = list.iter().map(|p| p.tries).collect();
        assert_eq!(tries.iter().sum::<u32>(), 1, "{tries:?}");
        assert!(redo.finished.lock().unwrap().is_empty());
        assert_eq!(wait_from(&store, now), IDLE);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn a_call_is_given_up_after_three_tries_or_two_days_and_skipped_when_deleted() {
        let path = temp_file("give-up");
        let store = Store::open(path.clone());
        store.add(pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z"));
        let redo = fake(vec![
            Attempt::Quota(t("2026-12-07T09:00:00Z")),
            Attempt::Failed,
            Attempt::Quota(t("2026-12-07T11:00:00Z")),
        ]);
        let mut now = t("2026-12-07T08:02:00Z");
        let mut steps = Vec::new();
        while let Some(at) = store.next_due() {
            now = now.max(at);
            steps.push(run_one(&store, &redo, now).await.unwrap());
        }
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert_eq!(steps[2], Step::GiveUp("tried 3 times"));
        assert_eq!(redo.given_up.lock().unwrap().clone(), vec!["c1".to_string()]);
        assert_eq!(*redo.asked.lock().unwrap(), MAX_TRIES);

        // Two days old: given up without a request.
        store.add(pending("old", "2026-12-01T05:00:00Z", "2026-12-07T08:02:00Z"));
        let redo = fake(vec![Attempt::Done("x".into())]);
        assert_eq!(run_one(&store, &redo, t("2026-12-07T08:03:00Z")).await, Some(Step::GiveUp("older than 48 hours")));
        assert_eq!(*redo.asked.lock().unwrap(), 0);

        // Deleted by the owner: dropped, nothing written.
        store.add(pending("gone", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z"));
        let mut redo = fake(vec![Attempt::Done("x".into())]);
        redo.deleted.insert("gone".into());
        assert_eq!(run_one(&store, &redo, t("2026-12-07T08:03:00Z")).await, Some(Step::GiveUp("deleted")));
        assert_eq!(*redo.asked.lock().unwrap(), 0);
        assert!(redo.given_up.lock().unwrap().is_empty() && redo.finished.lock().unwrap().is_empty());
        assert!(Store::open(path.clone()).list().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A call left waiting is still tried after the process starts again.
    #[tokio::test]
    async fn summary_retry_gap_restart_continues() {
        let path = temp_file("restart");
        let store = Store::open(path.clone());
        store.add(pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:02:00Z"));
        drop(store);
        let store = Store::open(path.clone());
        assert_eq!(store.list().len(), 1, "the queue is read back");
        let redo = fake(vec![Attempt::Failed, Attempt::Done("About: parcel".into())]);
        let now = t("2026-12-07T08:03:00Z");
        assert_eq!(run_one(&store, &redo, now).await, Some(Step::Later(now + chrono::Duration::minutes(FAILED_WAIT_MINUTES))));
        drop(store);
        let store = Store::open(path.clone());
        let again = store.list();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].tries, 1);
        assert_eq!(again[0].due, now + chrono::Duration::minutes(FAILED_WAIT_MINUTES));
        let later = again[0].due;
        assert_eq!(run_one(&store, &redo, later).await, Some(Step::Done("About: parcel".into())));
        assert!(store.list().is_empty(), "a finished call is not tried twice");
        assert_eq!(redo.finished.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Three short quota failures, then one try after the daily quota comes
    /// back, then give up. A success on an early try ends it instead.
    #[tokio::test]
    async fn summary_retry_gap_three_short_tries_then_one_after_the_daily_reset() {
        let path = temp_file("hold");
        let store = Store::open(path.clone());
        let soon = t("2026-12-07T08:05:00Z");
        let daily = t("2026-12-08T08:02:00Z");
        let mut p = pending("c1", "2026-12-07T05:00:00Z", "2026-12-07T08:05:00Z");
        p.daily_until = Some(daily);
        store.add(p);
        let redo = fake(vec![
            Attempt::Quota(soon),
            Attempt::Quota(soon),
            Attempt::Quota(soon),
            Attempt::Quota(soon),
        ]);
        let mut now = soon;
        let mut steps = Vec::new();
        for _ in 0..5 {
            let Some(due) = store.next_due() else { break };
            now = now.max(due);
            steps.push((now, run_one(&store, &redo, now).await.unwrap()));
        }
        assert_eq!(
            steps,
            vec![
                (soon, Step::Later(soon)),
                (soon, Step::Later(soon)),
                (soon, Step::Hold(daily)),
                (daily, Step::GiveUp("tried 3 times")),
            ],
            "times: {steps:?}"
        );
        assert_eq!(*redo.asked.lock().unwrap(), 4, "three short tries, then one after the reset");
        assert!(store.list().is_empty());

        // The early retry succeeding ends it; the daily hold is not waited for.
        let mut p = pending("c2", "2026-12-07T05:00:00Z", "2026-12-07T08:05:00Z");
        p.daily_until = Some(daily);
        store.add(p);
        let redo = fake(vec![Attempt::Done("About: parcel".into())]);
        assert_eq!(run_one(&store, &redo, soon).await, Some(Step::Done("About: parcel".into())));
        assert!(store.list().is_empty());
        assert_eq!(redo.finished.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
