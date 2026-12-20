// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The checklist frozen onto one errand. Absent on an old record: the caller
//! keeps the path it had before this field existed.

use serde::{Deserialize, Serialize};

use super::parse::Val;
use super::DoneRule;

/// One errand's frozen spec, owner values and attempt. `schema` is 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checklist {
    pub schema: u32,
    pub spec: String,
    pub spec_version: u64,
    pub region: String,
    pub overlay_version: u64,
    pub overlay_derived: bool,
    pub done: DoneRule,
    pub owner_frozen_at: String,
    pub attempt: u32,
    /// Evidence of this attempt was written at hangup. A restart with this
    /// false does not treat a heard item as confirmed.
    pub sealed: bool,
    pub items: Vec<ItemState>,
    pub past: Vec<AttemptSnap>,
}

/// One item, with the owner's value and the other side's value kept apart.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemState {
    pub id: String,
    pub role: String,
    pub need: String,
    pub share: String,
    pub owner: Option<Val>,
    pub owner_from: String,
    pub theirs: Option<Val>,
    /// The previous attempt's value from the other side. A reference only:
    /// it is not this attempt's confirmation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prior: String,
    pub quote: String,
    pub quote_seq: u64,
    pub state: String,
    pub unanswered: bool,
}

/// A finished attempt, kept so a later try does not reuse its evidence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttemptSnap {
    pub attempt: u32,
    pub sealed: bool,
}

impl Default for Checklist {
    fn default() -> Self {
        Self {
            schema: 1,
            spec: String::new(),
            spec_version: 0,
            region: String::new(),
            overlay_version: 0,
            overlay_derived: true,
            done: DoneRule::default(),
            owner_frozen_at: String::new(),
            attempt: 1,
            sealed: false,
            items: Vec::new(),
            past: Vec::new(),
        }
    }
}

impl Default for ItemState {
    fn default() -> Self {
        Self {
            id: String::new(),
            role: String::new(),
            need: String::new(),
            share: String::new(),
            owner: None,
            owner_from: String::new(),
            theirs: None,
            prior: String::new(),
            quote: String::new(),
            quote_seq: 0,
            state: "open".into(),
            unanswered: false,
        }
    }
}

impl Checklist {
    pub fn item_mut(&mut self, id: &str) -> Option<&mut ItemState> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// A grab redial that nobody answered. A new attempt, no dialogue to
    /// carry. A value that may be said only this once is dropped, so the next
    /// try asks again.
    pub fn begin_redial(&mut self) {
        self.archive();
        for item in &mut self.items {
            item.clear_dialogue();
            if item.share == "each_time" {
                item.clear_owner();
            }
        }
    }

    /// The owner's "call again". Owner values of a normal share stay. A value
    /// that may be said only this once does not. The other side's last value
    /// is kept as a reference, not as this attempt's confirmation.
    pub fn begin_retry(&mut self) {
        self.archive();
        for item in &mut self.items {
            if let Some(theirs) = item.theirs.take() {
                if item.prior.is_empty() {
                    item.prior = theirs.text;
                }
            }
            item.quote.clear();
            item.quote_seq = 0;
            item.unanswered = false;
            if item.share == "each_time" {
                item.clear_owner();
            } else if item.owner.is_some() {
                item.state = if item.role == "decide" { "decided".into() } else { "given".into() };
            } else {
                item.state = "open".into();
            }
        }
    }

    /// The agent stopped before this attempt was sealed.
    ///
    /// plan_final.md §3.9 line 416: when this attempt's full evidence is not
    /// there, `heard` stays `heard` and is not promoted to confirmed. The plan
    /// does not demote an unsealed `confirmed`, so that state is left as stored.
    pub fn on_restart(&mut self) {
        let _ = self.sealed;
    }

    /// A finished errand must not keep a document number. The value is dropped,
    /// not masked in place, so `errands.json` has no plaintext left.
    pub fn clear_id_number(&mut self) {
        let Some(item) = self.item_mut("id_number") else {
            return;
        };
        item.owner = None;
        item.theirs = None;
        item.prior.clear();
        item.quote.clear();
        item.owner_from.clear();
    }

    fn archive(&mut self) {
        self.past.push(AttemptSnap { attempt: self.attempt, sealed: self.sealed });
        self.attempt = self.attempt.saturating_add(1);
        self.sealed = false;
    }
}

impl std::fmt::Debug for ItemState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hide = matches!(self.id.as_str(), "address" | "birth_date" | "id_number");
        let owner = redacted_val(hide, &self.owner);
        let theirs = redacted_val(hide, &self.theirs);
        let prior: &dyn std::fmt::Debug = if hide && !self.prior.is_empty() { &"set" } else { &self.prior };
        let quote: &dyn std::fmt::Debug = if hide && !self.quote.is_empty() { &"set" } else { &self.quote };
        f.debug_struct("ItemState")
            .field("id", &self.id)
            .field("role", &self.role)
            .field("need", &self.need)
            .field("share", &self.share)
            .field("owner", &owner)
            .field("owner_from", &self.owner_from)
            .field("theirs", &theirs)
            .field("prior", prior)
            .field("quote", quote)
            .field("quote_seq", &self.quote_seq)
            .field("state", &self.state)
            .field("unanswered", &self.unanswered)
            .finish()
    }
}

/// `set` stands in for a value that must not appear in logs. The real text is
/// not formatted at all.
fn redacted_val(hide: bool, val: &Option<super::parse::Val>) -> String {
    match (hide, val) {
        (true, Some(_)) => "set".into(),
        (_, Some(v)) => format!("{v:?}"),
        (_, None) => "None".into(),
    }
}

impl ItemState {
    fn clear_dialogue(&mut self) {
        self.theirs = None;
        self.quote.clear();
        self.quote_seq = 0;
        self.unanswered = false;
        if self.state == "heard" || self.state == "confirmed" || self.state == "declined" || self.state == "told" {
            self.state = if self.owner.is_some() {
                if self.role == "decide" { "decided".into() } else { "given".into() }
            } else {
                "open".into()
            };
        }
    }

    fn clear_owner(&mut self) {
        self.owner = None;
        self.owner_from.clear();
        self.state = "open".into();
        self.unanswered = false;
    }
}
