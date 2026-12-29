// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The data one call reads, fixed when the call starts ([CallSnap]).
//!
//! A downloaded update or a language installed during a call must not change
//! the data under it halfway. So the data in use is published as one
//! snapshot ([publish]); a call takes the snapshot of the moment it starts
//! ([for_this_call]) and keeps it to the end, whatever is published after:
//!
//! - ringing: taken before the ring prewarm reads anything
//!   (`start_ring_prewarm`), kept with the prewarmed session;
//! - pickup: the call takes the prewarm's snapshot when it adopts the session,
//!   else the one taken when its record started;
//! - reconnect: the parked call keeps its snapshot;
//! - the summary after the call (also the one after a lost connection) runs on
//!   the call's snapshot.
//!
//! Work outside calls (console, errands, call-backs) is to take one when an
//! operation starts. The word lists and OpenCC tables are read from the
//! built-in pack directly ([crate::core_pack]): they never change while the
//! program runs.
//!
//! Code that has the call's snapshot in hand reads with it (`Text::in_`).
//! Code that does not (most of the prompt building) reads [current]: the
//! snapshot of the call it runs for, set around the call's work with [scope]
//! (a task) or [sync_scope] (a stretch of plain code), else the one published
//! last. A task a call's code starts is spawned with [spawn_in_scope] so it
//! keeps the call's snapshot; one spawned with plain `tokio::spawn` reads the
//! one published last.
//!
//! Every part of a snapshot is owned by the snapshots that hold it (`Arc`):
//! data a download or a language pack replaced is freed once the last call
//! that started with it has ended. The data of the built-in pack is kept for
//! the life of the program.
//!
//! A task of a call's code is spawned with [spawn_in_scope]; a plain
//! `tokio::spawn` in `gemini_live.rs` is refused by CI.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock};

use cretula::frozen::pack::Frozen;

/// The data a call reads, as it was published when the call started.
#[derive(Clone)]
pub(crate) struct CallSnap {
    /// The pack built into the program.
    pub(crate) builtin: &'static Frozen,
    /// The data pack download in use (bageo-update.vpk,
    /// [crate::update_pack]); None while only the built-in data is.
    pub(crate) update: Option<Arc<crate::update_pack::Update>>,
    /// The downloaded prompt texts laid over the built-in ones
    /// ([crate::prompt_book]); empty when the built-in texts are in use.
    pub(crate) prompts: Arc<crate::prompt_book::Overrides>,
    /// Scam types, keywords, country cards, number rules and the owner's own
    /// scam words.
    pub(crate) scams: Arc<ScamSet>,
    /// The call wording of the other languages ([crate::locales_store]): the
    /// built-in or downloaded translations with the language packs installed
    /// laid over them. The core languages' own wording is a word list of the
    /// built-in pack (`locale_phrases`).
    pub(crate) locales: Arc<crate::locales_store::LocaleTable>,
    /// The region data in use ([crate::packs_store]): the built-in one or a
    /// newer one downloaded.
    pub(crate) regions: Arc<crate::packs_store::Table>,
    /// The call prompts of each language, made from this snapshot's texts
    /// and wording the first time a call asks ([crate::prompts::pack]).
    pub(crate) packs: Arc<crate::prompts::PackCache>,
    /// Which publish this is: 0 for the first one, one more for each after.
    pub(crate) generation: u64,
    /// The opening a call uses, fixed when the settings that choose it are
    /// saved. A call keeps the one it started with: a save during the call
    /// is the next call's. `set` is false until settings have published one
    /// (the first snapshot, and tests that never saved settings).
    pub(crate) opening: Opening,
    /// "Things people ask" and the time off, as last saved. Empty unless this
    /// is the phone-only build ([attach_faq]).
    pub(crate) faq: Arc<FaqSnap>,
}

/// What the book gives a call. A save, an import or a restore during the call
/// is the next call's.
#[derive(Debug, Default)]
pub(crate) struct FaqSnap {
    /// The data folder it was read from; None: the book is not read.
    root: Option<PathBuf>,
    pub(crate) book: crate::faq::Faq,
    pub(crate) closures: Vec<crate::faq::ClosureNote>,
}

impl FaqSnap {
    fn read(root: PathBuf) -> Self {
        Self {
            book: crate::faq::Store::new(&root).load().for_call(),
            closures: crate::closures::notes(&root.join("config").join(crate::closures::FILE_NAME)),
            root: Some(root),
        }
    }
}

/// Said once at start-up: the data folder whose book calls read, or None where
/// there is none (every build but the phone-only one).
pub(crate) fn attach_faq(root: Option<PathBuf>) {
    publish(|s| s.faq = Arc::new(root.map(FaqSnap::read).unwrap_or_default()));
}

/// This build reads the book into calls. The page and the API use this, not
/// [`crate::config::is_embedded`], so a test can try both.
pub(crate) fn reads_faq() -> bool {
    latest().faq.root.is_some()
}

/// The book or the time off under `root` was written: read it for the next
/// call. Nothing for a folder calls do not read.
pub(crate) fn faq_changed(root: &Path) {
    if latest().faq.root.as_deref() == Some(root) {
        publish(|s| s.faq = Arc::new(FaqSnap::read(root.to_path_buf())));
    }
}

/// The first line a call was given, and the shop name shop mode uses, as they
/// were when settings last changed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// The owner's own first line, already cleaned. Empty: the built-in opening.
    pub line: String,
    /// Shop mode's switch, not [`crate::settings_store::RuntimeSettings::shop`].
    pub shop: bool,
    /// Shop name as it goes into a prompt, when shop mode is on.
    pub shop_name: String,
    /// Assistant, as the switch was.
    pub assistant: bool,
    /// The setting `language`, frozen with the line.
    pub lang: crate::locale::Lang,
    /// Settings have published this. False: the kick still reads
    /// [`crate::locale::active`], so a test that never saved settings is unchanged.
    pub set: bool,
}

impl Default for Opening {
    fn default() -> Self {
        Self {
            line: String::new(),
            shop: false,
            shop_name: String::new(),
            assistant: false,
            lang: crate::locale::Lang::ZhTw,
            set: false,
        }
    }
}

/// The scam data of a snapshot, built from the packs' scam tables and the
/// owner's scam words file.
pub(crate) use crate::scam_db::ScamSet;

impl CallSnap {
    fn first() -> Self {
        let mut s = Self {
            builtin: crate::core_pack::builtin(),
            update: None,
            prompts: Arc::default(),
            scams: Arc::default(),
            locales: crate::locales_store::builtin(),
            regions: crate::packs_store::builtin(),
            packs: Arc::default(),
            generation: 0,
            opening: Opening::default(),
            faq: Arc::default(),
        };
        if !cfg!(test) {
            crate::update_pack::put(&mut s, crate::update_pack::load_at_start());
        }
        s
    }
}

static PUBLISHED: LazyLock<RwLock<Arc<CallSnap>>> = LazyLock::new(|| RwLock::new(Arc::new(CallSnap::first())));

/// Held while the data on disk changes together with what is published: a
/// download installed or restored, a language pack installed or removed.
static DATA_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn data_lock() -> MutexGuard<'static, ()> {
    DATA_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
thread_local! {
    /// Tests publish for their own thread only, so tests running side by side
    /// do not read each other's data.
    static TEST_PUBLISHED: std::cell::RefCell<Option<Arc<CallSnap>>> = const { std::cell::RefCell::new(None) };
}

tokio::task_local! {
    /// The snapshot of the call the code runs for ([scope], [sync_scope]).
    static IN_CALL: Arc<CallSnap>;
}

/// The snapshot a call (or an operation) starting now uses to its end.
pub(crate) fn for_this_call() -> Arc<CallSnap> {
    // The owner's scam words file, read again when it changed.
    crate::scam_db::refresh_local();
    latest()
}

/// The snapshot published last.
fn latest() -> Arc<CallSnap> {
    #[cfg(test)]
    {
        if let Some(s) = TEST_PUBLISHED.with(|t| t.borrow().clone()) {
            return s;
        }
    }
    PUBLISHED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The snapshot to read now: the call's, inside [scope] or [sync_scope];
/// else the one a call starting now would take.
pub(crate) fn current() -> Arc<CallSnap> {
    IN_CALL.try_with(Arc::clone).unwrap_or_else(|_| for_this_call())
}

/// The call's snapshot, only inside [scope] or [sync_scope]. Outside a call
/// this is None, so a test that never entered a call still reads
/// [`crate::locale::active`] and is not affected by a snapshot another test
/// on the same thread published.
pub(crate) fn in_call() -> Option<Arc<CallSnap>> {
    IN_CALL.try_with(Arc::clone).ok()
}

/// Publishes `opening` when it is not the one published last. A save that
/// does not change the opening does not publish.
pub(crate) fn publish_opening(opening: Opening) -> bool {
    let now = latest();
    if now.opening.set && now.opening == opening {
        return false;
    }
    publish(|s| s.opening = opening);
    true
}

/// `fut` reads `snap` ([current]) to its end, whatever is published meanwhile.
/// It is boxed: a call's task is a large future, and the scope around it is
/// compiled once per output type, not once per task.
pub(crate) fn scope<'a, T: 'a>(snap: Arc<CallSnap>, fut: impl Future<Output = T> + Send + 'a) -> impl Future<Output = T> + Send + 'a {
    let fut: Pin<Box<dyn Future<Output = T> + Send + 'a>> = Box::pin(fut);
    IN_CALL.scope(snap, fut)
}

/// `tokio::spawn` for work of a call: the task reads the snapshot the code
/// spawning it reads ([current]), so a task a call starts keeps the call's
/// data. Outside a call it is the one published last, as with `tokio::spawn`.
pub(crate) fn spawn_in_scope<T: Send + 'static>(fut: impl Future<Output = T> + Send + 'static) -> tokio::task::JoinHandle<T> {
    tokio::spawn(scope(current(), fut))
}

/// `f` reads `snap` ([current]).
pub(crate) fn sync_scope<R>(snap: Arc<CallSnap>, f: impl FnOnce() -> R) -> R {
    IN_CALL.sync_scope(snap, f)
}

/// The snapshot after `published`: `change` applied, the call prompts made
/// anew from it.
fn next_of(published: &CallSnap, change: impl FnOnce(&mut CallSnap)) -> Arc<CallSnap> {
    let mut next = CallSnap::clone(published);
    change(&mut next);
    next.packs = Arc::default();
    next.generation = published.generation + 1;
    Arc::new(next)
}

/// Publishes a new snapshot: the one in use with `change` applied. Calls
/// already going on keep theirs; the next call takes this one. What no
/// snapshot holds any more is freed.
pub(crate) fn publish(change: impl FnOnce(&mut CallSnap)) -> Arc<CallSnap> {
    #[cfg(test)]
    {
        let next = next_of(&latest(), change);
        TEST_PUBLISHED.with(|t| *t.borrow_mut() = Some(next.clone()));
        next
    }
    #[cfg(not(test))]
    {
        let mut published = PUBLISHED.write().unwrap_or_else(|e| e.into_inner());
        let next = next_of(&published, change);
        *published = next.clone();
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_keeps_its_snapshot_when_a_new_one_is_published() {
        let call = for_this_call();
        assert!(std::ptr::eq(call.builtin, crate::core_pack::builtin()));
        let next = publish(|s| s.scams = Arc::new(ScamSet::default()));
        assert!(next.generation > call.generation);
        assert!(!Arc::ptr_eq(&next.scams, &call.scams));
        assert!(Arc::ptr_eq(&next.locales, &call.locales), "parts not changed stay shared");
        assert!(for_this_call().generation >= next.generation);
        // The call still reads what it started with.
        assert!(Arc::ptr_eq(&call.scams, &call.clone().scams));
    }

    #[test]
    fn code_in_a_calls_scope_reads_that_calls_snapshot() {
        let call = for_this_call();
        let next = publish(|_| {});
        assert!(Arc::ptr_eq(&current(), &next), "outside any call: the one published last");
        let inner = sync_scope(call.clone(), || {
            publish(|_| {});
            current()
        });
        assert!(Arc::ptr_eq(&inner, &call));
        assert!(current().generation > next.generation);
    }

    #[tokio::test]
    async fn a_calls_task_reads_its_snapshot_across_awaits() {
        let call = for_this_call();
        let seen = scope(call.clone(), async {
            let before = current();
            tokio::task::yield_now().await;
            publish(|_| {});
            tokio::task::yield_now().await;
            (before, current())
        })
        .await;
        assert!(Arc::ptr_eq(&seen.0, &call) && Arc::ptr_eq(&seen.1, &call));
        assert!(current().generation > call.generation);
    }

    #[tokio::test]
    async fn a_task_a_call_spawns_keeps_the_calls_snapshot() {
        let call = for_this_call();
        let (kept, plain) = scope(call.clone(), async {
            publish(|_| {});
            let kept = spawn_in_scope(async { current() }).await.unwrap();
            let plain = tokio::spawn(async { current() }).await.unwrap();
            (kept, plain)
        })
        .await;
        assert!(Arc::ptr_eq(&kept, &call));
        assert!(plain.generation > call.generation, "plain tokio::spawn reads the one published last");
        // Outside a call: the one published last, as tokio::spawn.
        let outside = spawn_in_scope(async { current() }).await.unwrap();
        assert!(Arc::ptr_eq(&outside, &for_this_call()));
    }
}
