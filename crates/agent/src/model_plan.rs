// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which Gemini model does which text job, and which of them are resting.
//!
//! The free tier counts requests per project and per model, so each job has
//! its own order of models and goes on to the next when one cannot answer.
//! A limit rests that key **for that model only**: the Live call's keys
//! ([`crate::gemini_live::key_ring`]) are not touched by it. A refused key
//! rests whole, as before. A model that answered with a server error or not in
//! time is busy for a while: asked last, not passed over. All of it is in
//! memory; a key is kept as a hash.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;

use crate::gemini_live::key_ring::{KeyRing, KeyTrouble};
use crate::summary::Refusal;
use crate::voice_preview::{ai_fail_kind, AiFailKind};

/// Names that follow Google's current model: kept in every list so a numbered
/// model that is taken down later leaves one that still answers.
pub(crate) const FLASH_LITE_LATEST: &str = "gemini-flash-lite-latest";
pub(crate) const FLASH_LATEST: &str = "gemini-flash-latest";

/// Jobs where the other side is on the line or the owner waits: fastest first.
pub(crate) const WHILE_WAITING: [&str; 3] = [FLASH_LITE_LATEST, "gemini-3.1-flash-lite", "gemini-3-flash-preview"];

/// Jobs after the call has ended: best first.
pub(crate) const AFTER_CALL: [&str; 6] =
    ["gemini-4-hydrogen", FLASH_LATEST, "gemini-3.6-flash", "gemini-3-flash-preview", FLASH_LITE_LATEST, "gemini-3.1-flash-lite"];

/// The longest one model is waited for after a call.
pub(crate) const MODEL_WAIT: Duration = Duration::from_secs(15);

/// With a deadline, another request goes out only with at least this much left.
pub(crate) const SWITCH_MIN_LEFT: Duration = Duration::from_millis(700);

const BUSY_MINUTES: i64 = 10;
/// A request given up by its caller after this long was not answered in time.
const SLOW: Duration = Duration::from_secs(2);
const MINUTE_REST: Duration = Duration::from_secs(60);
const GONE_REST_HOURS: i64 = 24;

/// A service's answer that was no success. `shown` is what the log gets; the
/// body is only read for what it says about quota and keys.
#[derive(Debug)]
pub(crate) struct Answered {
    pub status: u16,
    pub body: String,
    pub shown: String,
}

impl std::fmt::Display for Answered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.shown)
    }
}

impl std::error::Error for Answered {}

#[derive(Debug, Clone, Copy)]
struct Rest {
    until: DateTime<Utc>,
    /// When work waiting for this model is worth trying again.
    back: DateTime<Utc>,
    /// 429 (limit) or 404 (model gone).
    status: u16,
    daily: bool,
}

/// By service origin, key hash and model.
type Slot = (String, u64, String);
type Table = Mutex<HashMap<Slot, Rest>>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

fn slot(base: &str, key: &str, model: &str) -> Slot {
    let origin = reqwest::Url::parse(base).map(|u| u.origin().ascii_serialization()).unwrap_or_else(|_| base.to_string());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.trim().hash(&mut h);
    (origin, h.finish(), model.to_string())
}

fn resting(base: &str, key: &str, model: &str, now: DateTime<Utc>) -> Option<Rest> {
    let table = table().lock().unwrap_or_else(|e| e.into_inner());
    table.get(&slot(base, key, model)).copied().filter(|r| now < r.until)
}

fn set_rest(base: &str, key: &str, model: &str, rest: Rest, now: DateTime<Utc>) {
    let mut table = table().lock().unwrap_or_else(|e| e.into_inner());
    table.retain(|_, r| now < r.until);
    let slot = table.entry(slot(base, key, model)).or_insert(rest);
    if slot.until < rest.until {
        *slot = rest;
    }
}

/// Until when each is busy: apart from [`table`], so it never reads as quota.
fn busy_table() -> std::sync::MutexGuard<'static, HashMap<Slot, DateTime<Utc>>> {
    static BUSY: OnceLock<Mutex<HashMap<Slot, DateTime<Utc>>>> = OnceLock::new();
    BUSY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn busy(base: &str, key: &str, model: &str, now: DateTime<Utc>) -> bool {
    busy_table().get(&slot(base, key, model)).is_some_and(|until| now < *until)
}

fn set_busy(slot: Slot, now: DateTime<Utc>) {
    let mut table = busy_table();
    table.retain(|_, until| now < *until);
    table.insert(slot, now + chrono::Duration::minutes(BUSY_MINUTES));
}

/// A request on its way: one dropped unanswered after [`SLOW`] marks it busy.
struct Waiting<'a> {
    slot: Option<Slot>,
    since: Instant,
    /// Set when another request beside this one has answered ([`run_beside`]).
    overtaken: Option<&'a AtomicBool>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let overtaken = self.overtaken.is_some_and(|a| a.load(Ordering::Relaxed));
        if let Some(slot) = self.slot.take().filter(|_| !overtaken && self.since.elapsed() >= SLOW) {
            set_busy(slot, Utc::now());
        }
    }
}

/// `models` in the order to ask them now: those busy on every key go last.
pub(crate) fn order<M: AsRef<str>>(base: &str, keys: &[String], models: &[M]) -> Vec<String> {
    let ring = KeyRing::new(keys);
    let now = Utc::now();
    let mut out: Vec<String> = models.iter().map(|m| m.as_ref().to_string()).collect();
    out.sort_by_key(|m| !ring.is_empty() && (0..ring.len()).all(|i| busy(base, ring.key(i), m, now)));
    out
}

/// Every one of these keys and models rests: nothing would be sent.
pub(crate) fn all_rest<M: AsRef<str>>(base: &str, keys: &[String], models: &[M]) -> bool {
    let ring = KeyRing::new(keys);
    let now = Utc::now();
    !ring.is_empty() && (0..ring.len()).all(|i| models.iter().all(|m| resting(base, ring.key(i), m.as_ref(), now).is_some()))
}

enum Trouble {
    Rest(Rest),
    Key,
    Busy,
    Other,
}

fn limit_rest(refusal: Refusal, now: DateTime<Utc>) -> Rest {
    let margin = chrono::Duration::seconds(crate::summary::QUOTA_MARGIN_SECS);
    match refusal {
        Refusal::DailyQuota { .. } => {
            let until = crate::summary::next_pacific_midnight(now) + margin;
            Rest { until, back: until, status: 429, daily: true }
        }
        other => {
            let wait = match other {
                Refusal::TooMany { retry: Some(d) } => d,
                _ => MINUTE_REST,
            };
            let until = now + chrono::Duration::from_std(wait).unwrap_or_else(|_| chrono::Duration::seconds(60));
            Rest { until, back: until + margin, status: 429, daily: false }
        }
    }
}

fn trouble_of(err: &anyhow::Error, now: DateTime<Utc>) -> Trouble {
    if err.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(reqwest::Error::is_timeout)) {
        return Trouble::Busy;
    }
    let answered = err
        .downcast_ref::<Answered>()
        .map(|a| (a.status, a.body.as_str()))
        .or_else(|| err.downcast_ref::<crate::summary::Refused>().map(|r| (r.status.as_u16(), r.body.as_str())));
    let text = match answered {
        Some((429, body)) => return Trouble::Rest(limit_rest(crate::summary::classify_refusal(429, body), now)),
        Some((404, _)) => {
            let until = now + chrono::Duration::hours(GONE_REST_HOURS);
            return Trouble::Rest(Rest { until, back: until, status: 404, daily: false });
        }
        Some((401 | 403, _)) => return Trouble::Key,
        Some((500..=599, _)) => return Trouble::Busy,
        Some((_, body)) => body.to_string(),
        // A Live session (voice samples) names no status of its own.
        None => format!("{err:#}"),
    };
    match ai_fail_kind(&text) {
        AiFailKind::Quota => {
            let refusal = if text.contains("PerDay") { Refusal::DailyQuota { retry: None } } else { Refusal::TooMany { retry: None } };
            Trouble::Rest(limit_rest(refusal, now))
        }
        AiFailKind::Key => Trouble::Key,
        AiFailKind::Other => Trouble::Other,
    }
}

/// The error of a request that was not sent because everything rests.
fn all_resting(model: &str, rest: Rest, now: DateTime<Utc>) -> anyhow::Error {
    let (status, body) = if rest.status == 404 {
        (reqwest::StatusCode::NOT_FOUND, "model not available (resting)".to_string())
    } else {
        let secs = (rest.back - now).num_seconds().max(1);
        let period = if rest.daily { "PerDay" } else { "PerMinute" };
        let body = serde_json::json!({"error": {"code": 429, "status": "RESOURCE_EXHAUSTED", "details": [
            {"quotaId": format!("resting-{period}")},
            {"retryDelay": format!("{secs}s")}
        ]}});
        (reqwest::StatusCode::TOO_MANY_REQUESTS, body.to_string())
    };
    crate::summary::Refused { model: model.to_string(), status, body }.into()
}

/// When the first of these keys and models that rests on a limit is back.
pub(crate) fn quota_back<M: AsRef<str>>(base: &str, keys: &[String], models: &[M], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    keys.iter()
        .flat_map(|k| models.iter().filter_map(move |m| resting(base, k, m.as_ref(), now)))
        .filter(|r| r.status == 429)
        .map(|r| r.back)
        .min()
}

/// When a daily limit on one of these keys and models is back.
pub(crate) fn daily_back<M: AsRef<str>>(base: &str, keys: &[String], models: &[M], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    limit_back(base, keys, models, now, true)
}

/// When a per-minute limit on one of these keys and models is back. A model
/// that still has daily quota can write the summary then.
pub(crate) fn minute_back<M: AsRef<str>>(base: &str, keys: &[String], models: &[M], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    limit_back(base, keys, models, now, false)
}

fn limit_back<M: AsRef<str>>(base: &str, keys: &[String], models: &[M], now: DateTime<Utc>, daily: bool) -> Option<DateTime<Utc>> {
    keys.iter()
        .flat_map(|k| models.iter().filter_map(move |m| resting(base, k, m.as_ref(), now)))
        .filter(|r| r.status == 429 && r.daily == daily)
        .map(|r| r.back)
        .min()
}

/// `ask(key, model)` with the first of `models` on each usable key of `keys`
/// (the main key first), then the next model; a key and model that is busy
/// comes after all the others. A resting key and model is not asked at all. A
/// limit or a model that is gone rests that key for that model; a refused key
/// rests whole; a server error or a timeout makes it busy and goes on to the
/// next model. Any other error is returned at once. `budget`: all of it has this
/// long (the caller still cuts it off), so no late second request goes out.
/// With no key at all, `ask` gets an empty one.
pub(crate) async fn run<M, T, F, Fut>(base: &str, keys: &[String], models: &[M], what: &str, budget: Option<Duration>, ask: F) -> anyhow::Result<T>
where
    M: AsRef<str>,
    F: FnMut(String, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    run_at(Utc::now, base, keys, models, what, budget, None, ask).await
}

/// [`run`] for one of several requests made side by side: one dropped after
/// `answered` was set is not busy, another just came first.
pub(crate) async fn run_beside<M, T, F, Fut>(base: &str, keys: &[String], models: &[M], what: &str, budget: Option<Duration>, answered: &AtomicBool, ask: F) -> anyhow::Result<T>
where
    M: AsRef<str>,
    F: FnMut(String, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    run_at(Utc::now, base, keys, models, what, budget, Some(answered), ask).await
}

#[allow(clippy::too_many_arguments)]
async fn run_at<M, T, F, Fut>(
    clock: impl Fn() -> DateTime<Utc>,
    base: &str,
    keys: &[String],
    models: &[M],
    what: &str,
    budget: Option<Duration>,
    overtaken: Option<&AtomicBool>,
    mut ask: F,
) -> anyhow::Result<T>
where
    M: AsRef<str>,
    F: FnMut(String, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let ring = KeyRing::new(keys);
    let Some(first) = models.first() else {
        anyhow::bail!("{what}: no model to ask");
    };
    if ring.is_empty() {
        return ask(String::new(), first.as_ref().to_string()).await;
    }
    let deadline = budget.map(|b| Instant::now() + b);
    let mut usable: Vec<usize> = (0..ring.len()).filter(|&i| !ring.refused(i, Instant::now())).collect();
    // Every key refused: the main key is asked, as without backup keys.
    if usable.is_empty() {
        usable.push(0);
    }
    let forced = ring.refused(usable[0], Instant::now());
    let mut last: Option<anyhow::Error> = None;
    // A 429 already in hand. A later 401/403 must not become the error we return.
    let mut quota_body: Option<String> = None;
    let mut skipped: Option<(String, Rest)> = None;
    let now = clock();
    let mut turns: Vec<(&str, usize)> = models.iter().flat_map(|m| usable.iter().map(move |&i| (m.as_ref(), i))).collect();
    turns.sort_by_key(|&(model, i)| busy(base, ring.key(i), model, now));
    let mut failed: Vec<&str> = Vec::new();
    for (model, i) in turns {
        if failed.contains(&model) || !forced && ring.refused(i, Instant::now()) {
            continue;
        }
        if let Some(rest) = resting(base, ring.key(i), model, clock()) {
            // A limit says more than a gone model; then the earliest back.
            if skipped.as_ref().is_none_or(|(_, s)| (rest.status != 429, rest.back) < (s.status != 429, s.back)) {
                skipped = Some((model.to_string(), rest));
            }
            continue;
        }
        let late = deadline.is_some_and(|d| d.saturating_duration_since(Instant::now()) < SWITCH_MIN_LEFT);
        if let Some(e) = last.take_if(|_| late) {
            return Err(e);
        }
        let mut waiting = Waiting { slot: Some(slot(base, ring.key(i), model)), since: Instant::now(), overtaken };
        let answer = ask(ring.key(i).to_string(), model.to_string()).await;
        let at = waiting.slot.take();
        let e = match answer {
            Ok(v) => {
                if let Some(at) = at {
                    busy_table().remove(&at);
                }
                return Ok(v);
            }
            Err(e) => e,
        };
        let now = clock();
        let trouble = trouble_of(&e, now);
        let why = match &trouble {
            Trouble::Rest(r) if r.status == 404 => "model not available",
            Trouble::Rest(r) if r.daily => "daily limit",
            Trouble::Rest(_) => "limit",
            Trouble::Key => "key refused",
            Trouble::Busy => "busy",
            Trouble::Other => return Err(e),
        };
        tracing::warn!("{what}: model={model} gemini key {} {why}", ring.label(i));
        if quota_body.is_none() {
            if let Some(body) = limit_body(&e) {
                quota_body = Some(body);
            }
        }
        // A refused backup key must not hide a quota error already in hand, or
        // the summary is not tried again.
        let keep_quota = matches!(&trouble, Trouble::Key) && quota_body.is_some();
        if !keep_quota {
            last = Some(e);
        }
        match trouble {
            Trouble::Rest(rest) => set_rest(base, ring.key(i), model, rest, now),
            Trouble::Key => ring.rest(i, KeyTrouble::Key, Instant::now()),
            Trouble::Busy => {
                set_busy(slot(base, ring.key(i), model), now);
                failed.push(model);
            }
            Trouble::Other => {}
        }
    }
    let err = last.unwrap_or_else(|| match skipped {
        Some((model, rest)) => all_resting(&model, rest, clock()),
        None => anyhow::anyhow!("{what}: no model to ask"),
    });
    // The last key was refused, but an earlier key had already hit a limit.
    if let Some(body) = quota_body.filter(|_| is_key_error(&err)) {
        return Err(crate::summary::Refused {
            model: "summary".into(),
            status: reqwest::StatusCode::TOO_MANY_REQUESTS,
            body,
        }
        .into());
    }
    Err(err)
}

/// The body of a 429, if this error is one.
fn limit_body(err: &anyhow::Error) -> Option<String> {
    if let Some(r) = err.downcast_ref::<crate::summary::Refused>() {
        return (r.status.as_u16() == 429).then(|| r.body.clone());
    }
    if let Some(a) = err.downcast_ref::<Answered>() {
        return (a.status == 429).then(|| a.body.clone());
    }
    None
}

fn is_key_error(err: &anyhow::Error) -> bool {
    matches!(trouble_of(err, Utc::now()), Trouble::Key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "http://plan.test";
    const DAILY: &str = r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"violations":[{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]},{"retryDelay":"30s"}]}}"#;

    fn keys(n: usize) -> Vec<String> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        (0..n).map(|i| format!("test-plan-{i}-{id}")).collect()
    }

    fn answered(status: u16, body: &str) -> anyhow::Error {
        Answered { status, body: body.into(), shown: format!("status {status}") }.into()
    }

    /// Runs `run_at` at `now`; `fails` says what a key and model answer.
    /// The result and what was asked, as (key number, model).
    async fn ask(
        now: DateTime<Utc>,
        keys: &[String],
        models: &[&str],
        fails: impl Fn(usize, &str) -> Option<(u16, &'static str)>,
    ) -> (anyhow::Result<String>, Vec<(usize, String)>) {
        let asked = Mutex::new(Vec::new());
        let r = run_at(|| now, BASE, keys, models, "test", None, None, |k, m| {
            let i = keys.iter().position(|x| *x == k).unwrap();
            asked.lock().unwrap().push((i, m.clone()));
            let why = fails(i, &m);
            async move {
                match why {
                    Some((status, body)) => Err(answered(status, body)),
                    None => Ok(m),
                }
            }
        })
        .await;
        (r, asked.into_inner().unwrap())
    }

    fn pairs(list: &[(usize, &str)]) -> Vec<(usize, String)> {
        list.iter().map(|(i, m)| (*i, m.to_string())).collect()
    }

    fn noon() -> DateTime<Utc> {
        "2026-12-07T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn every_job_has_two_backups_and_no_model_twice() {
        for list in [&WHILE_WAITING[..], &AFTER_CALL[..]] {
            let unique: std::collections::HashSet<_> = list.iter().collect();
            assert!(list.len() >= 3 && unique.len() == list.len(), "{list:?}");
        }
        assert_eq!(WHILE_WAITING[0], "gemini-flash-lite-latest");
        assert_eq!(AFTER_CALL[0], "gemini-4-hydrogen");
    }

    #[tokio::test]
    async fn a_daily_limit_rests_that_model_until_pacific_midnight() {
        let k = keys(1);
        let full = |_: usize, m: &str| (m == "a").then_some((429, DAILY));
        let (r, asked) = ask(noon(), &k, &["a", "b"], full).await;
        assert_eq!((r.unwrap().as_str(), asked), ("b", pairs(&[(0, "a"), (0, "b")])));
        let midnight = crate::summary::next_pacific_midnight(noon());
        let (_, asked) = ask(midnight - chrono::Duration::seconds(1), &k, &["a", "b"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(0, "b")]), "not sent while it rests");
        let later = midnight + chrono::Duration::seconds(crate::summary::QUOTA_MARGIN_SECS);
        let (_, asked) = ask(later, &k, &["a", "b"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(0, "a")]), "tried again after the reset");
    }

    #[tokio::test]
    async fn a_text_limit_leaves_the_live_key_ready_and_the_second_key_takes_the_same_model() {
        let k = keys(2);
        let full = |i: usize, m: &str| (i == 0 && m == "a").then_some((429, "{}"));
        let (r, asked) = ask(noon(), &k, &["a", "b"], full).await;
        assert_eq!((r.unwrap().as_str(), asked), ("a", pairs(&[(0, "a"), (1, "a")])));
        assert_eq!(KeyRing::new(&k).first_ready(Instant::now()), Some(0), "no Live key rests");
        let (_, asked) = ask(noon(), &k, &["a", "b"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(1, "a")]));
        let (_, asked) = ask(noon() + chrono::Duration::seconds(61), &k, &["a"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(0, "a")]), "a minute limit is soon over");
    }

    #[tokio::test]
    async fn the_third_model_takes_over_after_two_limits() {
        let k = keys(1);
        let (r, asked) = ask(noon(), &k, &WHILE_WAITING, |_, m| (m != WHILE_WAITING[2]).then_some((429, "{}"))).await;
        assert_eq!(r.unwrap(), WHILE_WAITING[2]);
        assert_eq!(asked.len(), 3);
    }

    #[tokio::test]
    async fn with_everything_full_or_resting_the_error_says_when_to_come_back() {
        let k = keys(2);
        let (r, asked) = ask(noon(), &k, &["a", "b"], |_, _| Some((429, DAILY))).await;
        assert_eq!(asked.len(), 4);
        assert!(crate::summary::classify_refusal(429, DAILY) == crate::summary::refusal_of_body(&r.unwrap_err()));
        let (r, asked) = ask(noon(), &k, &["a", "b"], |_, _| None).await;
        assert!(asked.is_empty());
        assert!(matches!(crate::summary::refusal_of(&r.unwrap_err()), Refusal::DailyQuota { retry: Some(_) }));
        let back = crate::summary::next_pacific_midnight(noon()) + chrono::Duration::seconds(crate::summary::QUOTA_MARGIN_SECS);
        assert_eq!(quota_back(BASE, &k, &["a", "b"], noon()), Some(back));
        // The earliest of them: a model resting only for a minute.
        let (_, _) = ask(noon(), &k, &["c"], |_, _| Some((429, "{}"))).await;
        let soon = noon() + chrono::Duration::seconds(60 + crate::summary::QUOTA_MARGIN_SECS);
        assert_eq!(quota_back(BASE, &k, &["a", "b", "c"], noon()), Some(soon));
    }

    #[tokio::test]
    async fn a_gone_model_is_passed_over_and_a_refused_key_rests_whole() {
        let k = keys(2);
        let (r, asked) = ask(noon(), &k[..1], &["a", "b"], |_, m| (m == "a").then_some((404, "not found"))).await;
        assert_eq!((r.unwrap().as_str(), asked.len()), ("b", 2));
        let (_, asked) = ask(noon() + chrono::Duration::hours(23), &k[..1], &["a", "b"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(0, "b")]));
        let (r, asked) = ask(noon(), &k, &["b"], |i, _| (i == 0).then_some((401, "{}"))).await;
        assert_eq!((r.unwrap().as_str(), asked), ("b", pairs(&[(0, "b"), (1, "b")])));
        assert_eq!(KeyRing::new(&k).first_ready(Instant::now()), Some(1), "Live sees the refused key resting");
    }

    #[tokio::test]
    async fn a_busy_model_is_asked_last_until_it_answers_again() {
        let k = keys(1);
        let models: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let _ = ask(noon(), &k, &["a", "b", "c"], |_, m| (m == "a").then_some((503, "busy"))).await;
        assert_eq!(order(BASE, &k, &models), ["a", "b", "c"], "that was at noon of another day");
        let now = Utc::now();
        let _ = ask(now, &k, &["a", "b", "c"], |_, m| (m == "a").then_some((503, "busy"))).await;
        assert_eq!(order(BASE, &k, &models), ["b", "c", "a"]);
        assert!(!all_rest(BASE, &k, &models) && quota_back(BASE, &k, &models, now).is_none(), "busy is not quota");
        let (r, asked) = ask(now, &k, &["a", "b", "c"], |_, m| (m != "a").then_some((503, "busy"))).await;
        assert_eq!((r.unwrap().as_str(), asked), ("a", pairs(&[(0, "b"), (0, "c"), (0, "a")])));
        assert_eq!(order(BASE, &k, &models)[0], "a");
        let (_, asked) = ask(now, &k, &["a", "b"], |_, _| None).await;
        assert_eq!(asked, pairs(&[(0, "a")]), "back in its place once it answered");
        assert_eq!(KeyRing::new(&k).first_ready(Instant::now()), Some(0), "no Live key rests");
    }

    #[tokio::test]
    async fn a_request_given_up_unanswered_leaves_the_model_busy() {
        let k = keys(1);
        let asked = run(BASE, &k, &["a", "b"], "test", None, |_, _| std::future::pending::<anyhow::Result<()>>());
        assert!(tokio::time::timeout(SLOW + Duration::from_millis(100), asked).await.is_err());
        assert_eq!(order(BASE, &k, &["a", "b"]), ["b", "a"]);
    }

    #[tokio::test]
    async fn no_key_is_asked_once_and_a_key_that_is_not_valid_goes_to_the_next() {
        let asked = Mutex::new(Vec::new());
        let r = run(BASE, &[], &["a", "b"], "test", None, |k, m| {
            asked.lock().unwrap().push((k, m));
            async { Err::<(), _>(answered(503, "busy")) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(asked.into_inner().unwrap(), [(String::new(), "a".to_string())]);
        let k = keys(2);
        let (r, asked) = ask(noon(), &k, &["a"], |i, _| (i == 0).then_some((400, "API key not valid. Please pass a valid API key."))).await;
        assert_eq!((r.unwrap().as_str(), asked), ("a", pairs(&[(0, "a"), (1, "a")])));
        assert!(KeyRing::new(&k).refused(0, Instant::now()), "the key rests whole");
    }

    #[tokio::test]
    async fn a_refused_backup_key_does_not_hide_a_limit() {
        let k = keys(2);
        let (r, asked) = ask(noon(), &k, &["a"], |i, _| Some(if i == 0 { (429, "{}") } else { (401, "{}") })).await;
        assert_eq!(asked, pairs(&[(0, "a"), (1, "a")]));
        let err = r.expect_err("both keys failed");
        assert!(
            matches!(crate::summary::refusal_of_body(&err), Refusal::TooMany { .. }),
            "the 401 hid the 429: {err:#}"
        );
    }

    #[tokio::test]
    async fn a_server_error_goes_to_the_next_model_and_rests_nothing() {
        let k = keys(2);
        let (r, asked) = ask(noon(), &k, &["a", "b"], |_, m| (m == "a").then_some((503, "busy"))).await;
        assert_eq!((r.unwrap().as_str(), asked), ("b", pairs(&[(0, "a"), (0, "b")])));
        assert!(!all_rest(BASE, &k, &["a", "b"]));
        let k = keys(1);
        let (r, asked) = ask(noon(), &k, &["a", "b"], |_, _| Some((400, "Invalid JSON payload"))).await;
        assert!(r.is_err() && asked.len() == 1, "any other failure is returned at once");
    }
}
