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
//! The readers move onto the snapshot step by step (prompts, scam data,
//! regions and call wording); a function that reads data then takes a
//! `&CallSnap`. Until a part has moved, its field here is empty and the
//! modules still read their own tables.

use std::sync::{Arc, LazyLock, RwLock};

use cretula::frozen::pack::Frozen;

/// The data a call reads, as it was published when the call started.
#[derive(Clone)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct CallSnap {
    /// The pack built into the program.
    pub(crate) builtin: &'static Frozen,
    /// The downloaded pack (bageo-update.vpk) when one is installed: its
    /// tables newer than the built-in ones are read instead.
    pub(crate) update: Option<Arc<Frozen>>,
    /// Scam types, keywords, country cards, number rules and the owner's own
    /// scam words.
    pub(crate) scams: Arc<ScamSet>,
    /// Call wording of the core languages and of the extra languages installed.
    pub(crate) locales: Arc<LocaleSet>,
    /// Which publish this is: 0 for the first one, one more for each after.
    pub(crate) generation: u64,
}

/// The scam data of a snapshot, built from the packs' scam tables and the
/// owner's scam words file. Empty until scam data moves onto the snapshot.
#[derive(Default)]
pub(crate) struct ScamSet {}

/// The call wording of a snapshot: the core languages from the packs merged
/// with the extra languages installed. Empty until call wording moves onto
/// the snapshot.
#[derive(Default)]
pub(crate) struct LocaleSet {}

impl CallSnap {
    fn first() -> Self {
        Self {
            builtin: crate::core_pack::builtin(),
            update: None,
            scams: Arc::default(),
            locales: Arc::default(),
            generation: 0,
        }
    }
}

static PUBLISHED: LazyLock<RwLock<Arc<CallSnap>>> = LazyLock::new(|| RwLock::new(Arc::new(CallSnap::first())));

/// The snapshot a call (or an operation) starting now uses to its end.
pub(crate) fn for_this_call() -> Arc<CallSnap> {
    PUBLISHED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Publishes a new snapshot: the one in use with `change` applied. Calls
/// already going on keep theirs; the next call takes this one.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn publish(change: impl FnOnce(&mut CallSnap)) -> Arc<CallSnap> {
    let mut published = PUBLISHED.write().unwrap_or_else(|e| e.into_inner());
    let mut next = CallSnap::clone(&published);
    change(&mut next);
    next.generation = published.generation + 1;
    let next = Arc::new(next);
    *published = next.clone();
    next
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
}
