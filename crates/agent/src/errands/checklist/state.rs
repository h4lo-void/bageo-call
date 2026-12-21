// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The checklist kept in an errand: one state per item, the owner's value and
//! theirs kept apart. Nothing in the call path reads this yet.
//!
//! [State::Confirmed] is reached only through [ItemState::confirm], which
//! takes an [evidence::Proof](super::evidence::Proof). Only the evidence rules
//! make one, so a model report can take an item no further than
//! [State::Heard].
//!
//! A value that does not read back (an unknown state, role or type in a saved
//! errand) reads as the most careful one instead of failing the whole errand.

use serde::de::Deserializer;
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::evidence::Proof;
use super::parse::Val;
use super::{DoneRule, Need, Resolved, Role, Share, ValueType};

/// Format version of [Checklist].
pub const SCHEMA: u32 = 1;

/// Warning code: the AI itself offered, and the other side took, something
/// outside what the owner allowed.
pub const AI_OUT_OF_RANGE: &str = "ai_out_of_range";

/// Model reports kept per attempt, at most.
const NOTES_MAX: usize = 200;

/// Where an item stands (plan §3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Open,
    /// A detail to give, and the owner gave it.
    Given,
    /// The AI said the owner's value.
    Told,
    /// Sent to the owner as a question.
    Asked,
    /// The owner decided.
    Decided,
    /// They said it; not confirmed.
    Heard,
    /// Only the evidence rules set this.
    Confirmed,
    /// They said no or that they are full.
    Declined,
    NotNeeded,
}

impl State {
    /// Whether `self` may move to `to` (plan §3.6). Staying put is allowed.
    /// Nothing moves back to [State::Open]: that is [ItemState::reset_evidence].
    pub fn may_become(self, to: State) -> bool {
        use State::*;
        if self == to {
            return true;
        }
        match (self, to) {
            (_, Open) => false,
            (Open, _) => true,
            (Given, Told) => true,
            (Asked, Given | Decided) => true,
            (Heard, Confirmed | Declined) => true,
            (Confirmed, Heard | Declined) => true,
            (Declined, Heard | Confirmed) => true,
            _ => false,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            State::Open => "open",
            State::Given => "given",
            State::Told => "told",
            State::Asked => "asked",
            State::Decided => "decided",
            State::Heard => "heard",
            State::Confirmed => "confirmed",
            State::Declined => "declined",
            State::NotNeeded => "not_needed",
        }
    }

    /// An unknown name is [State::Open]: never read back as confirmed.
    pub fn from_name(s: &str) -> State {
        match s {
            "given" => State::Given,
            "told" => State::Told,
            "asked" => State::Asked,
            "decided" => State::Decided,
            "heard" => State::Heard,
            "confirmed" => State::Confirmed,
            "declined" => State::Declined,
            "not_needed" => State::NotNeeded,
            _ => State::Open,
        }
    }
}

impl Serialize for State {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for State {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(State::from_name(&String::deserialize(d)?))
    }
}

/// One item of the checklist of one attempt.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemState {
    pub id: String,
    #[serde(with = "role_name")]
    pub role: Role,
    #[serde(with = "need_name")]
    pub need: Need,
    #[serde(with = "share_name")]
    pub share: Share,
    #[serde(with = "type_name")]
    pub ty: ValueType,
    /// The owner's value: the task, answers before dialling, an answer or a
    /// word during the call.
    #[serde(with = "opt_val", skip_serializing_if = "Option::is_none")]
    pub owner: Option<Val>,
    /// `task`, `answers`, `ask_owner`, `say` or `earlier`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub owner_from: String,
    /// `deposit` only: the owner's answer (`ask_owner`) to the payment terms
    /// heard on this attempt, kept while those terms stand. The amount the
    /// owner gave before dialling is `owner` and agrees to nothing.
    #[serde(with = "opt_val", skip_serializing_if = "Option::is_none")]
    pub(super) deposit_reply: Option<Val>,
    /// `deposit` only: the payment terms the owner was last asked about on
    /// this attempt. Their answer holds only while the terms heard are these.
    #[serde(with = "opt_val", skip_serializing_if = "Option::is_none")]
    pub(super) asked_terms: Option<Val>,
    /// What else the owner accepts ("7 to 8 is fine").
    #[serde(with = "opt_val", skip_serializing_if = "Option::is_none")]
    pub range: Option<Val>,
    /// What they said.
    #[serde(with = "opt_val", skip_serializing_if = "Option::is_none")]
    pub theirs: Option<Val>,
    /// Their words, and the number of the line they start on in this attempt.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quote: String,
    pub quote_seq: u64,
    pub state: State,
    /// The question sent to the owner.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub qid: String,
    pub unanswered: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at: String,
}

impl Default for ItemState {
    fn default() -> Self {
        Self {
            id: String::new(),
            role: Role::Get,
            need: Need::Optional,
            share: Share::EachTime,
            ty: ValueType::Text,
            owner: None,
            owner_from: String::new(),
            deposit_reply: None,
            asked_terms: None,
            range: None,
            theirs: None,
            quote: String::new(),
            quote_seq: 0,
            state: State::Open,
            qid: String::new(),
            unanswered: false,
            at: String::new(),
        }
    }
}

impl ItemState {
    /// Move to `to` when §3.6 allows it. [State::Confirmed] is refused here:
    /// that takes [ItemState::confirm]. False when nothing changed.
    pub fn go(&mut self, to: State) -> bool {
        if to == State::Confirmed || !self.state.may_become(to) {
            return false;
        }
        self.state = to;
        true
    }

    /// Confirmed, on the evidence rules' word.
    pub fn confirm(&mut self, _proof: &Proof) -> bool {
        if !self.state.may_become(State::Confirmed) {
            return false;
        }
        self.state = State::Confirmed;
        true
    }

    /// The owner's value. A detail to give becomes [State::Given], a choice the
    /// owner makes becomes [State::Decided]; a request keeps its state until
    /// they answer it. A deposit is decided only by the owner's answer to the
    /// terms heard on this call (plan §14.0 question 2); an amount given
    /// before dialling stays open.
    pub fn set_owner(&mut self, value: Val, from: &str) {
        if self.id == "deposit" {
            if from == "ask_owner" {
                // The terms asked about stand for the ones heard when their
                // words named none the program reads (plan §5.4).
                if self.theirs.is_none() {
                    self.theirs.clone_from(&self.asked_terms);
                }
                if self.theirs.is_some() && matches!(self.state, State::Heard | State::Asked | State::Decided) {
                    self.deposit_reply = Some(value);
                    self.state = State::Decided;
                }
            } else {
                self.owner = Some(value);
                self.owner_from = from.to_string();
            }
            return;
        }
        self.owner = Some(value);
        self.owner_from = from.to_string();
        let to = match self.role {
            Role::Give => State::Given,
            Role::Decide => State::Decided,
            Role::Request | Role::Get => return,
        };
        self.go(to);
    }

    /// Back to where the owner's side left it, before the call's words are read
    /// again: what they said, and anything heard, confirmed or declined, goes.
    pub fn reset_evidence(&mut self) {
        if matches!(self.state, State::Heard | State::Confirmed | State::Declined) {
            self.state = if self.role == Role::Give && self.owner.is_some() { State::Given } else { State::Open };
        }
        self.theirs = None;
        self.quote.clear();
        self.quote_seq = 0;
    }

    /// Their value, words and line.
    pub fn hear(&mut self, theirs: Val, quote: &str, seq: u64) {
        self.theirs = Some(theirs);
        self.quote = crate::errands::take_graphemes(quote.trim(), QUOTE_MAX);
        self.quote_seq = seq;
    }

    /// A new attempt starts. What the last call heard, the question it sent
    /// the owner and whether that went unanswered go; so does "the AI said
    /// it". The owner's values stay.
    fn begin_attempt(&mut self) {
        self.clear_deposit_reply();
        self.asked_terms = None;
        self.reset_evidence();
        self.qid.clear();
        self.unanswered = false;
        self.at.clear();
        if matches!(self.state, State::Asked | State::Told) {
            self.state = match (self.role, self.owner.is_some()) {
                (Role::Give, true) => State::Given,
                (Role::Decide, true) => State::Decided,
                _ => State::Open,
            };
        }
    }

    /// Payment terms they said. Other terms than the ones the owner answered
    /// take the answer away: the owner is asked again. The same terms said
    /// another way ([same_terms]) keep it, and keep the words that said them
    /// whole (when to pay, a refund); a mention without an amount after one
    /// with an amount is other terms.
    fn record_deposit_terms(&mut self, terms: Val, quote: &str, seq: u64) {
        let same = self.theirs.as_ref().is_some_and(|t| same_terms(t, &terms));
        if !same {
            self.clear_deposit_reply();
        }
        let terms = match self.theirs.take() {
            Some(old) if same => old,
            _ => terms,
        };
        self.hear(terms, quote, seq);
        if !matches!(self.state, State::Asked | State::Decided) {
            self.state = State::Heard;
        }
    }

    /// The owner's answer of `before`, when the terms read again are the
    /// ones it answered.
    pub(super) fn restore_deposit_reply(&mut self, before: &Self) {
        let same = matches!((&before.theirs, &self.theirs), (Some(b), Some(now)) if same_terms(b, now));
        if before.deposit_reply.is_some() && same {
            self.deposit_reply.clone_from(&before.deposit_reply);
            self.state = State::Decided;
        }
    }

    /// The payment terms heard on this attempt, when the owner's answer to
    /// them was a yes.
    pub(super) fn agreed_terms(&self) -> Option<Val> {
        self.deposit_reply.as_ref().filter(|r| says_yes(r)).and(self.theirs.clone())
    }

    /// The payment terms heard now are other than the ones the owner was
    /// last asked about: an answer to that question is for terms that no
    /// longer stand.
    pub fn terms_moved(&self) -> bool {
        matches!((&self.asked_terms, &self.theirs), (Some(asked), Some(now)) if !same_terms(asked, now))
    }

    /// After their words are read again: terms asked about whose words the
    /// program reads as none stay the terms heard, so the owner's answer to
    /// them stands ([ItemState::restore_deposit_reply]).
    pub(super) fn keep_asked_terms(&mut self) {
        if self.theirs.is_none() && self.asked_terms.is_some() {
            self.theirs.clone_from(&self.asked_terms);
            if self.state == State::Open {
                self.state = State::Heard;
            }
        }
    }

    /// The owner's answer to payment terms goes: a new attempt, other terms,
    /// or the words read again from the start.
    pub(super) fn clear_deposit_reply(&mut self) {
        self.deposit_reply = None;
        if self.id == "deposit" {
            // Old snapshots used the owner field for both terms and consent.
            if self.owner_from == "ask_owner" {
                self.clear_owner();
            }
            if self.state == State::Decided {
                self.state = State::Open;
            }
        }
    }

    /// The owner's value, theirs and their words, gone. Kept in an earlier
    /// attempt for an item that may be said only this once.
    fn mask_values(&mut self) {
        self.owner = None;
        self.range = None;
        self.theirs = None;
        self.quote.clear();
        self.quote_seq = 0;
    }

    /// Drop the owner's value. Used when a value may be said only this once.
    pub fn clear_owner(&mut self) {
        self.owner = None;
        self.owner_from.clear();
        self.range = None;
        if matches!(self.state, State::Given | State::Decided | State::Told) {
            self.state = State::Open;
        }
    }
}

impl std::fmt::Debug for ItemState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hide = matches!(self.id.as_str(), "address" | "birth_date" | "id_number");
        f.debug_struct("ItemState")
            .field("id", &self.id)
            .field("role", &self.role)
            .field("need", &self.need)
            .field("share", &self.share)
            .field("ty", &self.ty)
            .field("owner", &redacted(hide, &self.owner))
            .field("owner_from", &self.owner_from)
            .field("asked_terms", &redacted(hide, &self.asked_terms))
            .field("range", &redacted(hide, &self.range))
            .field("theirs", &redacted(hide, &self.theirs))
            .field("quote", &redacted_text(hide, &self.quote))
            .field("quote_seq", &self.quote_seq)
            .field("state", &self.state)
            .field("qid", &self.qid)
            .field("unanswered", &self.unanswered)
            .field("at", &self.at)
            .finish()
    }
}

fn redacted(hide: bool, val: &Option<Val>) -> String {
    match (hide, val) {
        (true, Some(_)) => "set".into(),
        (_, Some(v)) => format!("{v:?}"),
        (_, None) => "None".into(),
    }
}

fn redacted_text(hide: bool, text: &str) -> String {
    if hide && !text.is_empty() { "set".into() } else { text.to_string() }
}

/// Graphemes of their words kept with an item.
pub const QUOTE_MAX: usize = 80;

/// Graphemes of their words kept with payment terms.
pub const TERMS_MAX: usize = 400;

/// A refused detail (card, code, ID) and when.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Blocked {
    /// `blocked_card`, `blocked_code` or `blocked_id`.
    pub code: String,
    pub at: String,
}

/// Something the owner should see with the result.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Warning {
    /// `ai_number`, `ai_answered`, `role_swap` or `ai_out_of_range`.
    pub code: String,
    pub item: String,
}

/// One `note_item` report from the model, kept so the evidence can be read
/// again with it at the end of the call.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub attempt: u32,
    pub item: String,
    /// `they_agreed`, `they_declined`, `they_said`, `they_offered`,
    /// `they_asked` or `i_gave`.
    pub event: String,
    pub value: String,
    pub norm: String,
    pub their_words: String,
}

/// An earlier attempt's items, kept when a new attempt starts. A detail
/// given only for this errand ([Checklist::private_item]) is kept without
/// its value, theirs or their words.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AttemptSummary {
    pub attempt: u32,
    pub items: Vec<ItemState>,
    pub warnings: Vec<Warning>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<Blocked>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub call_at: String,
}

/// The checklist of one errand, frozen when it is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checklist {
    pub schema: u32,
    /// `place.action`.
    pub spec: String,
    pub spec_version: u64,
    pub region: String,
    pub overlay_version: u64,
    pub overlay_derived: bool,
    #[serde(with = "done_rule")]
    pub done: DoneRule,
    /// When the owner's values were frozen, RFC 3339 in the destination's
    /// clock: the today a relative day ("明天", "後天") is counted from.
    pub owner_frozen_at: String,
    /// When this attempt's call went out, RFC 3339 in the destination's
    /// clock: the today their "今天" and "明天" are counted from. Empty until
    /// it dials ([Checklist::set_call_at]); then `owner_frozen_at` is used.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub call_at: String,
    pub attempt: u32,
    pub items: Vec<ItemState>,
    pub blocked: Vec<Blocked>,
    pub warnings: Vec<Warning>,
    pub past: Vec<AttemptSummary>,
    pub notes: Vec<Note>,
    /// Over and sealed ([Checklist::seal]): true when the seal cleared a
    /// value given only for this errand. None while under way; one saved
    /// over by an earlier build is marked when read ([Checklist::mark_sealed_before]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sealed: Option<bool>,
}

impl Default for Checklist {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            spec: String::new(),
            spec_version: 0,
            region: String::new(),
            overlay_version: 0,
            overlay_derived: false,
            done: empty_done(),
            owner_frozen_at: String::new(),
            call_at: String::new(),
            attempt: 0,
            items: Vec::new(),
            blocked: Vec::new(),
            warnings: Vec::new(),
            past: Vec::new(),
            notes: Vec::new(),
            sealed: None,
        }
    }
}

/// The owner's details no model reads ([Checklist::redact_for_model]), with
/// every value given only for this errand.
const MODEL_PRIVATE: [&str; 4] = ["address", "birth_date", "id_number", "phone"];

fn empty_done() -> DoneRule {
    DoneRule { accept: Vec::new(), heard: Vec::new(), or_heard: Vec::new(), calendar: false }
}

impl Checklist {
    /// Every item of `r`, open, with no owner values yet.
    pub fn from_spec(r: &Resolved) -> Self {
        let items = r
            .items
            .iter()
            .map(|i| ItemState { id: i.id.clone(), role: i.role, need: i.need, share: i.share, ty: i.ty, ..ItemState::default() })
            .collect();
        Self {
            spec: format!("{}.{}", r.spec.place, r.spec.action),
            spec_version: r.version,
            done: r.done.clone(),
            attempt: 1,
            items,
            ..Self::default()
        }
    }

    pub fn item(&self, id: &str) -> Option<&ItemState> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut ItemState> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// The item their yes is kept on: `accepted`, else `cancel_ok`, else `held`.
    pub fn commit_item(&self) -> Option<&str> {
        ["accepted", "cancel_ok", "held"].into_iter().find(|id| self.item(id).is_some())
    }

    /// A detail given only for this errand (`each_time`, plan §14.0) or an ID
    /// number: no report on it keeps its words.
    pub fn private_item(&self, id: &str) -> bool {
        id == "id_number" || self.item(id).is_some_and(|i| i.share == Share::EachTime)
    }

    /// The owner gave a value of a [Checklist::private_item]: a seal clears it.
    pub fn holds_once_values(&self) -> bool {
        self.items.iter().any(|i| i.owner.is_some() && self.private_item(&i.id))
    }

    /// The owner gave a value a model may not read ([Checklist::redact_for_model]):
    /// their address, birth date, document or phone number, or one given only for this errand.
    pub fn holds_model_values(&self) -> bool {
        self.items.iter().any(|i| i.owner.is_some() && (MODEL_PRIVATE.contains(&i.id.as_str()) || i.share == Share::EachTime))
    }

    /// Saved over and sealed by an earlier build, which did not say whether
    /// its seal cleared a value: taken as cleared when it could have been.
    pub fn mark_sealed_before(&mut self) {
        if self.sealed.is_none() {
            self.sealed = Some(self.items.iter().any(|i| self.private_item(&i.id)));
        }
    }

    /// The owner's values of the [Checklist::private_item]s, folded to
    /// lower-case letters and digits, a date in each way it is said; the
    /// shortest are left out ([private_values]).
    fn private_values(&self) -> Vec<Private> {
        private_values(&self.items)
    }

    /// `text` as a model may read it, and as a model's words about the call
    /// are kept (plan §14.0 question 4): the owner's address, birth date,
    /// document number and phone number, and any value given only for this
    /// errand, masked where said ([Matchers::spans]: in any case, a number
    /// also with spaces or dashes in it or split over lines, a phone number
    /// also with or without its country code or trunk 0, a date said another
    /// way, its year and all); the rest of the line stays.
    pub fn redact_for_model(&self, text: &str) -> String {
        let found = self.model_matchers().spans(text);
        replace_spans(text, &found, |_| super::outcome::MASK.to_string())
    }

    /// What finds, for a model, the owner's address, birth date, document
    /// number and phone number, and every value given only for this errand.
    fn model_matchers(&self) -> Matchers {
        let hidden: Vec<ItemState> = self
            .items
            .iter()
            .filter(|i| MODEL_PRIVATE.contains(&i.id.as_str()) || i.share == Share::EachTime)
            .map(|i| ItemState { share: Share::EachTime, ..i.clone() })
            .collect();
        Matchers::of(&hidden)
    }

    /// Their value, words and line on `id`, without any of this errand's
    /// [Checklist::private_values] in them: a quote that carries one is not
    /// kept, nor is the value's text or norm that does (plan §14.0).
    pub(super) fn hear(&mut self, id: &str, value: Val, quote: &str, seq: u64) {
        let (value, quote) = self.unprivate(value, quote, QUOTE_MAX);
        if let Some(item) = self.item_mut(id) {
            item.hear(value, &quote, seq);
        }
    }

    /// Payment terms they said, kept on `deposit` like [Checklist::hear]; their
    /// words whole up to [TERMS_MAX] (when to pay and what a cancellation
    /// costs come last, plan §14.0 question 2).
    pub(super) fn deposit_terms(&mut self, terms: Val, quote: &str, seq: u64) {
        let (terms, quote) = self.unprivate(terms, quote, TERMS_MAX);
        if let Some(item) = self.item_mut("deposit") {
            item.record_deposit_terms(terms, &quote, seq);
        }
    }

    /// The payment terms the owner is asked about now (`terms`, their words
    /// when the program read none), kept with `deposit` for this attempt.
    pub fn ask_terms(&mut self, terms: Val) {
        let (terms, _) = self.unprivate(terms, "", TERMS_MAX);
        if let Some(item) = self.item_mut("deposit") {
            item.asked_terms = Some(terms);
        }
    }

    fn unprivate(&self, mut value: Val, quote: &str, max: usize) -> (Val, String) {
        let private = self.private_values();
        redact_value(&mut value, &private);
        value.text = crate::errands::take_graphemes(value.text.trim(), max);
        let quote = if carries_private(quote, &private) { String::new() } else { quote.to_string() };
        (value, quote)
    }

    /// Keeps a model report of this attempt. One of another attempt is dropped.
    /// A report on a [Checklist::private_item], or one whose words carry such
    /// an item's value under another item, is kept without its value and
    /// words: `notes` is saved with the errand as it is.
    pub fn keep_note(&mut self, mut note: Note) -> bool {
        if note.attempt != self.attempt || self.notes.len() >= NOTES_MAX {
            return false;
        }
        let private = self.private_values();
        let private_item = self.private_item(&note.item);
        redact_note(&mut note, &private, private_item);
        self.notes.push(note);
        true
    }

    /// Adds a warning once.
    pub fn warn(&mut self, code: &str, item: &str) {
        if !self.warnings.iter().any(|w| w.code == code && w.item == item) {
            self.warnings.push(Warning { code: code.to_string(), item: item.to_string() });
        }
    }

    /// A refused detail ([Blocked]) once an attempt; true when it is new.
    pub fn block(&mut self, code: &str, at: &str) -> bool {
        if self.blocked.iter().any(|b| b.code == code) {
            return false;
        }
        self.blocked.push(Blocked { code: code.to_string(), at: at.to_string() });
        true
    }

    /// The time this attempt's call went out, RFC 3339 in the destination's
    /// clock. The errand's dial sets it each time it places a call (the
    /// first, a redial, "call again"); a caller that places the call another
    /// way (E1-5) sets it the same way before the call's words are read.
    pub fn set_call_at(&mut self, at: &str) {
        self.call_at = at.trim().to_string();
    }

    /// A grab redial that nobody answered. A new attempt, no dialogue to carry.
    /// A value that may be said only this once is dropped, so the next try asks again.
    pub fn begin_redial(&mut self) {
        self.next_attempt();
    }

    /// The owner's "call again". Owner values of a normal share stay. A value
    /// that may be said only this once does not. The other side's last value
    /// stays in [Checklist::past], not as this attempt's confirmation.
    pub fn begin_retry(&mut self) {
        self.next_attempt();
    }

    /// The attempt so far goes to [Checklist::past]; its warnings, refused
    /// details, questions to the owner and call time do not stay on the new
    /// one. The new attempt's call time is set when it dials.
    fn next_attempt(&mut self) {
        self.archive_attempt();
        for item in &mut self.items {
            item.begin_attempt();
            if item.share == Share::EachTime {
                item.clear_owner();
            }
        }
        self.warnings.clear();
        self.blocked.clear();
        self.call_at.clear();
        self.sealed = None;
    }

    /// plan_final.md §3.9 line 416: a restart that lacks this attempt's full
    /// evidence leaves `heard` as `heard` and does not promote it. The plan
    /// does not demote `confirmed`, so nothing here rewrites item states.
    pub fn on_restart(&mut self) {}

    /// An errand that is over (done, failed, cancelled, restarted) keeps no
    /// value of a detail given only for this errand (a document number, a
    /// birth date, an address: plan §14.0 question 4), in this attempt, in
    /// an earlier one or in a report.
    pub fn seal(&mut self) {
        // Whether a seal cleared a value: once it did, that stays.
        let cleared = self.holds_once_values();
        self.sealed = Some(self.sealed.unwrap_or(false) || cleared);
        let private = self.private_values();
        scrub_items(&mut self.items, &private);
        let once: Vec<String> = self.items.iter().filter(|i| self.private_item(&i.id)).map(|i| i.id.clone()).collect();
        for id in &once {
            if let Some(item) = self.item_mut(id) {
                item.clear_owner();
                item.mask_values();
            }
        }
        for note in &mut self.notes {
            let private_item = note.item == "id_number" || once.contains(&note.item);
            redact_note(note, &private, private_item);
        }
        for past in &mut self.past {
            let mut private = private.clone();
            private.extend(private_values(&past.items));
            scrub_items(&mut past.items, &private);
            for item in &mut past.items {
                if item.id == "id_number" || item.share == Share::EachTime {
                    item.mask_values();
                }
            }
        }
    }

    fn archive_attempt(&mut self) {
        let mut items = self.items.clone();
        scrub_items(&mut items, &self.private_values());
        for item in &mut items {
            if self.private_item(&item.id) {
                item.mask_values();
            }
        }
        self.past.push(AttemptSummary {
            attempt: self.attempt,
            items,
            warnings: std::mem::take(&mut self.warnings),
            blocked: std::mem::take(&mut self.blocked),
            call_at: std::mem::take(&mut self.call_at),
        });
        self.attempt = self.attempt.saturating_add(1);
        self.notes.clear();
    }
}

/// The whole amount of payment terms (`{"amount": "50.00"}` is 50).
pub(super) fn amount_of(terms: &Val) -> Option<u64> {
    terms.norm.get("amount").and_then(Value::as_str)?.split('.').next()?.trim().parse().ok()
}

/// The amount of payment terms in cents (`{"amount": "50.99"}` is 5099).
fn cents_of(terms: &Val) -> Option<u64> {
    let amount = terms.norm.get("amount").and_then(Value::as_str)?.trim();
    let (whole, part) = amount.split_once('.').unwrap_or((amount, ""));
    let part = format!("{part:0<2}");
    if part.len() > 2 || !part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    whole.parse::<u64>().ok()?.checked_mul(100)?.checked_add(part.parse().ok()?)
}

/// Payment terms said again are the same terms: the same amount to the cent
/// (and currency, when the first named one), or two mentions with no amount.
/// Another amount, an amount where there was none, a currency where there
/// was none, or a later mention whose amount was not read ("eighty
/// dollars", "$80" said with the time) is new terms, and so is a kind of
/// term the first did not name ("in full", "a cancellation fee", "a card on
/// file", "non-refundable"): the owner is asked again.
pub(super) fn same_terms(heard: &Val, again: &Val) -> bool {
    let currency = |v: &Val| v.norm.get("currency").and_then(Value::as_str).map(str::to_ascii_uppercase);
    // A currency named where there was none ("500" then "500 USD") is new terms;
    // the same amount said again without one is not.
    let amount = match (cents_of(heard), cents_of(again)) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a == b
                && match (currency(heard), currency(again)) {
                    (Some(x), Some(y)) => x == y,
                    (None, Some(_)) => false,
                    _ => true,
                }
        }
        _ => false,
    };
    // When to pay: a later mention that says it otherwise ("今天付款", then
    // "明天中午前付款"), or says it where the first did not, is new terms; one
    // that does not say it again leaves it as it was.
    let when_same = match (pay_when_of(heard), pay_when_of(again)) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(a), Some(b)) => a == b,
    };
    amount && when_same && !super::evidence::new_kind_of_terms(&heard.text, &again.text)
}

/// When payment terms say to pay ([super::evidence::pay_when]), None when they do not.
fn pay_when_of(terms: &Val) -> Option<Vec<&str>> {
    let when: Vec<&str> = terms.norm.get("when")?.as_array()?.iter().filter_map(Value::as_str).collect();
    (!when.is_empty()).then_some(when)
}

/// Payment terms the owner can decide on (plan §14.0 question 2): how much
/// and by when are said. Without either they are not asked: the AI asks
/// them first, and an answer to such terms decides nothing.
pub fn terms_complete(terms: &Val) -> bool {
    cents_of(terms).is_some() && pay_when_of(terms).is_some()
}

/// The owner's answer to payment terms is a yes.
fn says_yes(reply: &Val) -> bool {
    const YES: &[&str] = &["yes", "y", "ok", "okay", "agree", "agreed", "accept", "true", "同意", "可以", "好", "好的", "はい", "네", "sí", "si", "oui", "ja", "sim"];
    reply.norm == Value::Bool(true) || std::iter::once(reply.text.as_str()).chain(reply.norm.as_str()).any(|s| YES.contains(&s.trim().to_lowercase().as_str()))
}

/// Every string of a norm: `{"text": ...}`, a date, each part of an object.
fn norm_strings(value: &Value) -> Box<dyn Iterator<Item = &str> + '_> {
    match value {
        Value::String(s) => Box::new(std::iter::once(s.as_str())),
        Value::Object(o) => Box::new(o.values().flat_map(norm_strings)),
        Value::Array(a) => Box::new(a.iter().flat_map(norm_strings)),
        _ => Box::new(std::iter::empty()),
    }
}

/// A value given only for this errand, folded to lower-case letters and
/// digits, as it is looked for in other words.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Private {
    folded: String,
    find: Find,
}

/// How a [Private] value is found in other words ([Matchers::spans]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Find {
    /// Four letters and digits or more: anywhere.
    Anywhere,
    /// Shorter, Latin letters with digits ("A12"): only as whole words, not
    /// inside another ("a12" is not in "ka123").
    Word,
    /// Shorter, digits only ("123"): only as all a line says, never inside
    /// other words ("123" is not in "總價123元" nor in "12時").
    Line,
    /// A date said another way: not inside a longer number or word.
    Date,
    /// The month and day without the year ("3月4日"): not after a year
    /// ("2027年3月4日" is another date) nor beside other digits.
    MonthDay,
    /// A date with a two-digit year ("07年3月4日"): not after a digit nor
    /// after an era's name ("令和7年3月4日", "民國7年" are other years).
    ShortYear,
}

/// The last character of an era's name before its year (令和, 平成, 昭和,
/// 民國, 大正, 明治): a two-digit year after it is that era's ([Find::ShortYear]).
const ERA_ENDS: &str = "和成國国正治";

/// See [Checklist::private_values]. A date ("1990-05-12") is looked for in
/// the ways it is said too ("May 12, 1990", "1990年5月12日", "民國79年5月12日").
/// A value shorter than four letters and digits is found as a word of its
/// own (Latin letters and digits), as all a line says (digits only), or as
/// it is (CJK, "忠孝路"); the line around it stays.
fn private_values(items: &[ItemState]) -> Vec<Private> {
    let mut out: Vec<Private> = Vec::new();
    let strings = items
        .iter()
        .filter(|i| i.id == "id_number" || i.share == Share::EachTime)
        .filter_map(|i| i.owner.as_ref())
        .flat_map(|v| std::iter::once(v.text.as_str()).chain(norm_strings(&v.norm)));
    for s in strings {
        let folded = super::evidence::fold(s);
        let find = match folded.chars().count() {
            0 => None,
            4.. => Some(Find::Anywhere),
            _ if folded.chars().all(|c| c.is_ascii_digit()) => Some(Find::Line),
            _ if folded.chars().any(|c| c.is_ascii_alphanumeric()) => Some(Find::Word),
            _ => Some(Find::Anywhere),
        };
        let forms = find.map(|find| Private { folded, find }).into_iter().chain(date_forms(s).into_iter().map(|(folded, find)| Private { folded, find }));
        for p in forms {
            if !out.iter().any(|o| o.folded == p.folded) {
                out.push(p);
            }
        }
    }
    out
}

/// The ways a date `YYYY-MM-DD` is said, folded: digits in each order with
/// and without leading zeros, the month's English name with the day as a
/// number or an ordinal ("May 2nd", "2nd of May", "May 02"), and the CJK
/// forms with the year as written, of the Republic of China ("79/05/12" too)
/// or of the Japanese era, the day with 日 or 號, in digits or in CJK
/// numerals ("一九九零年五月十二日", "民國七十九年五月十二號"); the month
/// named in French, German, Spanish, Portuguese, Italian or Dutch, with the
/// day before or after it ("12 mai 1990", "12. Mai 1990", "12 de mayo de
/// 1990", "1er mai 1990"); the month and day alone in CJK ("3月4日",
/// [Find::MonthDay]); a two-digit year ("87年3月4日", [Find::ShortYear]).
fn date_forms(s: &str) -> Vec<(String, Find)> {
    let t = s.trim();
    let (Some(y), Some(m), Some(d)) = (t.get(..4), t.get(5..7), t.get(8..10)) else { return Vec::new() };
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) else { return Vec::new() };
    if !matches!(t.as_bytes().get(4), Some(b'-' | b'/' | b'.')) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Vec::new();
    }
    const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    const DAY_MARKS: [&str; 3] = ["日", "號", "号"];
    let name = MONTHS[(m - 1) as usize];
    let short = &name[..3];
    let ordinal = match d {
        1 | 21 | 31 => "st",
        2 | 22 => "nd",
        3 | 23 => "rd",
        _ => "th",
    };
    let roc = y.checked_sub(1911).filter(|r| *r > 0);
    let mut v = Vec::new();
    for (mm, dd) in [(format!("{m:02}"), format!("{d:02}")), (m.to_string(), d.to_string())] {
        v.extend([format!("{y}{mm}{dd}"), format!("{mm}{dd}{y}"), format!("{dd}{mm}{y}"), format!("{y}년{mm}월{dd}일")]);
        for mark in DAY_MARKS {
            v.push(format!("{y}年{mm}月{dd}{mark}"));
            v.extend(roc.map(|r| format!("{r}年{mm}月{dd}{mark}")));
        }
        v.extend(roc.map(|r| format!("{r}{mm}{dd}")));
    }
    for n in [name, short, "sept"].into_iter().take(if m == 9 { 3 } else { 2 }) {
        for day in [d.to_string(), format!("{d:02}")] {
            for o in ["", ordinal, "th"] {
                v.extend([format!("{n}{day}{o}{y}"), format!("{day}{o}{n}{y}"), format!("{day}{o}of{n}{y}")]);
            }
        }
    }
    for n in month_names(m) {
        for day in [d.to_string(), format!("{d:02}")] {
            v.extend([format!("{day}{n}{y}"), format!("{n}{day}{y}"), format!("{day}de{n}de{y}"), format!("{y}{n}{day}")]);
            if d == 1 {
                v.push(format!("{day}er{n}{y}"));
            }
        }
    }
    if let Some((from, e)) = [(2019, "令和"), (1989, "平成"), (1926, "昭和")].into_iter().find(|(from, _)| y >= *from) {
        v.push(format!("{e}{}年{m}月{d}日", y - from + 1));
        if y == from {
            v.push(format!("{e}元年{m}月{d}日"));
        }
    }
    // A two-digit year ("87年3月4日"), and the month and day alone ("3月4日"):
    // this birthday's, not after another year.
    let yy = y % 100;
    let mut month_day = Vec::new();
    let mut short = Vec::new();
    for mark in DAY_MARKS {
        short.push(format!("{yy}年{m}月{d}{mark}"));
        short.push(format!("{yy:02}年{m:02}月{d:02}{mark}"));
        month_day.push(format!("{m}月{d}{mark}"));
        month_day.push(format!("{m:02}月{d:02}{mark}"));
    }
    let (cm, cd) = (cjk_number(m), cjk_number(d));
    let mut years: Vec<String> = ['〇', '零'].iter().map(|zero| y.to_string().chars().map(|c| cjk_digit(c, *zero)).collect()).collect();
    years.extend(roc.map(cjk_number));
    for cy in years {
        for mark in DAY_MARKS {
            v.push(format!("{cy}年{cm}月{cd}{mark}"));
        }
    }
    let fold = |f: String| super::evidence::fold(&f);
    v.into_iter()
        .map(|f| (fold(f), Find::Date))
        .chain(short.into_iter().map(|f| (fold(f), Find::ShortYear)))
        .chain(month_day.into_iter().map(|f| (fold(f), Find::MonthDay)))
        .collect()
}

/// Month names of the other languages a call is held in (the core nine's
/// and common destinations'), each also cut to 3 and 4 letters ("févr",
/// "Dez") and without its accents ("fevrier", "maerz").
const MONTH_NAMES: [[&str; 12]; 6] = [
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
    ["januar", "februar", "märz", "april", "mai", "juni", "juli", "august", "september", "oktober", "november", "dezember"],
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
    ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
];

/// The names of month `m` (1 to 12) in [MONTH_NAMES], each once.
fn month_names(m: u32) -> Vec<String> {
    let plain = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                'à' | 'â' | 'ä' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'î' | 'ï' => 'i',
                'ô' | 'ö' => 'o',
                'û' | 'ü' | 'ù' => 'u',
                'ç' => 'c',
                other => other,
            })
            .collect()
    };
    let mut out: Vec<String> = Vec::new();
    let Some(i) = (m as usize).checked_sub(1).filter(|i| *i < 12) else { return out };
    for lang in MONTH_NAMES {
        let full = lang[i];
        let cut = |n: usize| full.chars().take(n).collect::<String>();
        for name in [full.to_string(), cut(3), cut(4), plain(full), full.replace('ä', "ae")] {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// A digit as a CJK numeral, `zero` for 0.
fn cjk_digit(c: char, zero: char) -> char {
    match c.to_digit(10) {
        Some(0) => zero,
        Some(n) => ['一', '二', '三', '四', '五', '六', '七', '八', '九'][n as usize - 1],
        None => c,
    }
}

/// A number in CJK numerals: 五, 十二, 七十九; 100 and more digit by digit (一一五).
fn cjk_number(n: u32) -> String {
    let digit = |k: u32| cjk_digit(char::from_digit(k, 10).unwrap_or('0'), '〇');
    match n {
        0..=9 => digit(n).to_string(),
        10 => "十".into(),
        11..=19 => format!("十{}", digit(n - 10)),
        100.. => n.to_string().chars().map(|c| cjk_digit(c, '〇')).collect(),
        _ if n.is_multiple_of(10) => format!("{}十", digit(n / 10)),
        _ => format!("{}十{}", digit(n / 10), digit(n % 10)),
    }
}

/// `text` carries one of `private` ([Matchers::spans]).
fn carries_private(text: &str, private: &[Private]) -> bool {
    !private.is_empty() && !Matchers { private: private.to_vec(), keys: Vec::new() }.spans(text).is_empty()
}

/// What finds the owner's private values in other words, one way for every
/// text a model or a translation reads and for what a checklist keeps:
/// their folded forms, each found its way ([private_values], [Find]), and
/// the digits a number is found by in a run of digits ([digit_keys]).
#[derive(Debug, Default)]
struct Matchers {
    private: Vec<Private>,
    keys: Vec<String>,
}

impl Matchers {
    /// For the owner's values of `hidden`, every one of them private.
    fn of(hidden: &[ItemState]) -> Self {
        let mut m = Matchers { private: private_values(hidden), ..Matchers::default() };
        // The longest first: a whole date before the month and day in it.
        m.private.sort_by_key(|p| std::cmp::Reverse(p.folded.chars().count()));
        for item in hidden {
            let phone = item.id == "phone" || item.ty == ValueType::Phone;
            let Some(v) = &item.owner else { continue };
            for s in std::iter::once(v.text.as_str()).chain(norm_strings(&v.norm)) {
                for key in digit_keys(s, phone) {
                    if !m.keys.contains(&key) {
                        m.keys.push(key);
                    }
                }
            }
        }
        m
    }

    /// Where `text` says a private value: ranges of its characters, none
    /// across a line break. A value is found in any case, with spaces and
    /// signs between its letters and digits; a number also split across two
    /// or three lines.
    fn spans(&self, text: &str) -> Vec<(usize, usize)> {
        if self.private.is_empty() && self.keys.is_empty() {
            return Vec::new();
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = line_ranges(&chars);
        let mut found = Vec::new();
        for &(start, end) in &lines {
            self.line_spans(&chars, start, end, &mut found);
        }
        split_number_spans(&chars, &lines, &self.keys, &mut found);
        merge_spans(found)
    }

    fn line_spans(&self, chars: &[char], start: usize, end: usize, found: &mut Vec<(usize, usize)>) {
        // Each folded letter or digit and the character it came from.
        let mut folded: Vec<char> = Vec::new();
        let mut at: Vec<usize> = Vec::new();
        for (i, c) in chars.iter().enumerate().take(end).skip(start) {
            for f in super::evidence::fold(&c.to_string()).chars() {
                folded.push(f);
                at.push(i);
            }
        }
        let body = body_start(chars, start, end);
        let body_folded: String = folded.iter().skip(at.iter().take_while(|i| **i < body).count()).collect();
        for p in &self.private {
            if p.find == Find::Line {
                // All the line says, after a speaker's label.
                if body_folded == p.folded {
                    let from = (body..end).find(|i| !chars[*i].is_whitespace()).unwrap_or(body);
                    let to = (from..end).rev().find(|i| !chars[*i].is_whitespace()).map_or(from, |i| i + 1);
                    found.push((from, to));
                }
                continue;
            }
            let want: Vec<char> = p.folded.chars().collect();
            if want.is_empty() || want.len() > folded.len() {
                continue;
            }
            for k in 0..=folded.len() - want.len() {
                if folded[k..k + want.len()] != want[..] {
                    continue;
                }
                let (s, e) = (at[k], at[k + want.len() - 1] + 1);
                let (before, after) = (s.checked_sub(1).filter(|b| *b >= start).map(|b| chars[b]), (e < end).then(|| chars[e]));
                let (fb, fa) = (k.checked_sub(1).map(|i| folded[i]), folded.get(k + want.len()).copied());
                let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
                let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() && latin_word(c));
                let (first, last) = (want[0], want[want.len() - 1]);
                let found_here = match p.find {
                    Find::Anywhere | Find::Line => true,
                    Find::Word => !before.is_some_and(latin_word) && !after.is_some_and(latin_word),
                    Find::Date | Find::MonthDay | Find::ShortYear => {
                        let edges = !(first.is_ascii_digit() && digit(fb))
                            && !(last.is_ascii_digit() && digit(fa))
                            && !(first.is_alphabetic() && letter(before))
                            && !(last.is_alphabetic() && letter(after));
                        edges
                            && match p.find {
                                Find::MonthDay => !digit(fb) && !digit(fa) && fb != Some('年'),
                                Find::ShortYear => !digit(fb) && !fb.is_some_and(|c| ERA_ENDS.contains(c)),
                                _ => true,
                            }
                    }
                };
                if found_here {
                    found.push((s, e));
                }
            }
        }
        for (s, e, digits) in digit_runs(chars, start, end) {
            if self.keys.iter().any(|k| digits.contains(k.as_str())) {
                found.push((s, e));
            }
        }
    }
}

/// Where line `chars[start..end]` says its words: after a speaker's label.
fn body_start(chars: &[char], start: usize, end: usize) -> usize {
    let line: String = chars[start..end].iter().collect();
    start + split_speaker(&line).0.chars().count()
}

/// The owner's answer to a question on `item` as kept: their words, and in
/// `norm` the value in them that it is found by again ([Matchers]): a date
/// as `YYYY-MM-DD`, a phone number's digits, a document number; not the
/// whole sentence ("我的出生日期是1991年6月12日" is `1991-06-12`, "我的地址是
/// 台北市…" is the address after its lead-in, plan §14.0).
pub(super) fn owner_answer(item: &ItemState, text: &str) -> Val {
    let value = match item.ty {
        ValueType::Date => date_in(text),
        ValueType::Phone => phone_in(text),
        ValueType::Ref => code_in(text),
        ValueType::Address => address_in(text),
        _ if item.id == "address" => address_in(text),
        _ => None,
    };
    Val { text: text.to_string(), norm: Value::String(value.unwrap_or_else(|| text.to_string())) }
}

/// The address in an answer said as a sentence: what follows the words
/// that lead it in, in the core nine languages ("我的地址是", "請送到",
/// "住所は", "제 주소는", "my address is", "mi dirección es", "mon adresse
/// est", "meine Adresse ist", "meu endereço é"), without the polite end
/// ("です", "입니다") or the last stop. None when nothing leads it in, or
/// when less than four letters and digits are left.
fn address_in(text: &str) -> Option<String> {
    const LEADS: &[&str] = &[
        "我的地址是", "我的住址是", "我家地址是", "我家住址是", "地址是", "住址是", "地址在", "地址：", "地址:", "住址：", "住址:",
        "請送到", "请送到", "送到", "請寄到", "请寄到", "寄到", "我住在", "住在",
        "私の住所は", "住所は", "住所：", "住所:", "お届け先は", "届け先は",
        "제 주소는", "주소는", "주소:", "주소：",
        "my address is", "the address is", "address is", "address:", "i live at", "please deliver to", "deliver to", "send it to",
        "mi dirección es", "la dirección es", "dirección:", "vivo en",
        "mon adresse est", "l'adresse est", "adresse :", "adresse:", "j'habite au", "j'habite à",
        "meine adresse ist", "die adresse ist", "ich wohne in",
        "meu endereço é", "o endereço é", "endereço:", "moro na", "moro no", "moro em",
    ];
    const ENDS: &[&str] = &[
        "でございます", "です", "お願いします", "ありがとうございます", "입니다", "이에요", "예요", "감사합니다",
        "喔", "哦", "唷", "啦", "謝謝", "谢谢", "please", "thanks", "thank you", "gracias", "merci", "danke", "obrigado", "obrigada",
    ];
    let t = text.trim();
    // ASCII case only: the byte places stay those of `t`.
    let low = t.to_ascii_lowercase();
    let (at, lead) = LEADS.iter().filter_map(|l| low.find(l).map(|at| (at, l.len()))).min_by_key(|(at, len)| (*at, std::cmp::Reverse(*len)))?;
    let edge = |c: char| c.is_whitespace() || ":：,，、。.!！?？;；".contains(c);
    let mut body = t[at + lead..].trim_matches(edge);
    while let Some(rest) = ENDS.iter().find_map(|e| body.len().checked_sub(e.len()).filter(|n| body.is_char_boundary(*n) && body[*n..].eq_ignore_ascii_case(e)).map(|n| &body[..n])) {
        body = rest.trim_matches(edge);
    }
    (super::evidence::fold(body).chars().count() >= 4).then(|| body.to_string())
}

/// `text` with a year of an era written as the Gregorian year: of the
/// Republic of China ("民國78年" is "1989年") or of Japan ("平成元年" is
/// "1989年", 昭和, 令和), the CJK numerals before 年, 月, 日 or 號 as digits
/// ("一九八九年十一月二十三日" is "1989年11月23日").
fn gregorian_years(text: &str) -> String {
    const NUMERALS: &str = "〇零一二三四五六七八九十百";
    const MARKS: &str = "年月日號号";
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        while i < chars.len() && NUMERALS.contains(chars[i]) {
            i += 1;
        }
        if i > start {
            let run: String = chars[start..i].iter().collect();
            match cjk_value(&run).filter(|_| chars.get(i).is_some_and(|c| MARKS.contains(*c))) {
                Some(n) => out.push_str(&n.to_string()),
                None => out.push_str(&run),
            }
            continue;
        }
        if chars[i] == '元' && chars.get(i + 1) == Some(&'年') {
            out.push('1');
        } else {
            out.push(chars[i]);
        }
        i += 1;
    }
    const ERAS: [(&str, u32, u32); 5] = [("民國", 1911, 150), ("民国", 1911, 150), ("令和", 2018, 99), ("平成", 1988, 31), ("昭和", 1925, 64)];
    let chars: Vec<char> = out.chars().collect();
    let mut done = String::new();
    let mut i = 0;
    'scan: while i < chars.len() {
        for (era, base, last) in ERAS {
            let name: Vec<char> = era.chars().collect();
            if !chars[i..].starts_with(&name) {
                continue;
            }
            let mut j = i + name.len();
            while chars.get(j).is_some_and(|c| c.is_whitespace()) {
                j += 1;
            }
            let from = j;
            while chars.get(j).is_some_and(char::is_ascii_digit) && j - from < 3 {
                j += 1;
            }
            let n: Option<u32> = chars[from..j].iter().collect::<String>().parse().ok();
            if let Some(n) = n.filter(|n| (1..=last).contains(n)).filter(|_| chars.get(j) == Some(&'年')) {
                done.push_str(&(base + n).to_string());
                i = j;
                continue 'scan;
            }
        }
        done.push(chars[i]);
        i += 1;
    }
    done
}

/// A number in CJK numerals: digit by digit ("一九八九" is 1989), or with
/// tens and hundreds ("七十八" is 78, "十一" is 11). None for none.
fn cjk_value(run: &str) -> Option<u32> {
    let digit = |c: char| "〇一二三四五六七八九".chars().position(|d| d == c).map(|n| n as u32).or((c == '零').then_some(0));
    if !run.contains(['十', '百']) {
        return run.chars().try_fold(0u32, |v, c| Some(v.checked_mul(10)? + digit(c)?));
    }
    let (mut total, mut cur) = (0u32, None::<u32>);
    for c in run.chars() {
        match c {
            '十' => total += cur.take().unwrap_or(1) * 10,
            '百' => total += cur.take().unwrap_or(1) * 100,
            other => cur = Some(digit(other)?),
        }
    }
    Some(total + cur.unwrap_or(0))
}

/// A whole date in `text` (with its year, 1900 to 2100) as `YYYY-MM-DD`:
/// year, month, day in digits ("1991年6月12日", "1991/06/12"), or a month
/// named with the day beside the year ("June 12, 1991", "12 juin 1991"); a
/// year of an era or in CJK numerals as the Gregorian year ([gregorian_years]).
fn date_in(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let low = super::evidence::norm_text(&gregorian_years(text));
    let chars: Vec<char> = low.chars().collect();
    // Each number in order, with how many digits it has.
    let mut nums: Vec<(u32, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let mut v: u32 = 0;
        while i < chars.len() && chars[i].is_ascii_digit() {
            v = v.saturating_mul(10).saturating_add(chars[i].to_digit(10).unwrap_or(0));
            i += 1;
        }
        if i > start {
            nums.push((v, i - start));
        } else {
            i += 1;
        }
    }
    let named = (1..=12u32)
        .filter_map(|m| {
            let english = MONTHS[(m - 1) as usize];
            std::iter::once(english.to_string())
                .chain(std::iter::once(english[..3].to_string()))
                .chain(month_names(m))
                .filter(|w| w.chars().count() >= 3 && low.contains(w.as_str()))
                .map(|w| (w.chars().count(), m))
                .max()
        })
        .max()
        .map(|(_, m)| m);
    let day = |y: u32, m: u32, d: u32| chrono::NaiveDate::from_ymd_opt(y as i32, m, d).map(|_| format!("{y:04}-{m:02}-{d:02}"));
    for (k, &(y, n)) in nums.iter().enumerate() {
        if n != 4 || !(1900..=2100).contains(&y) {
            continue;
        }
        let found = match named {
            Some(m) => [k.checked_sub(1), Some(k + 1)].into_iter().flatten().filter_map(|j| nums.get(j)).filter(|(_, n)| *n <= 2).find_map(|&(d, _)| day(y, m, d)),
            None => match (nums.get(k + 1), nums.get(k + 2), k.checked_sub(2).map(|j| (nums[j].0, nums[j + 1].0))) {
                (Some(&(m, _)), Some(&(d, _)), _) if day(y, m, d).is_some() => day(y, m, d),
                // Day and month before the year: only when one of them cannot be a month.
                (_, _, Some((a, b))) if a > 12 => day(y, b, a),
                (_, _, Some((a, b))) if b > 12 => day(y, a, b),
                _ => None,
            },
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The digits of a phone number in `text` (seven to fifteen), a `+` before them kept.
fn phone_in(text: &str) -> Option<String> {
    let digits: String = text.chars().filter_map(mask_digit).filter_map(|d| char::from_digit(d, 10)).collect();
    if !(7..=15).contains(&digits.len()) {
        return None;
    }
    let plus = text.chars().take_while(|c| mask_digit(*c).is_none()).any(|c| c == '+' || c == '＋');
    Some(if plus { format!("+{digits}") } else { digits })
}

/// The longest run of Latin letters, digits and dashes in `text` that has a
/// digit and four letters and digits or more ("TEST-QX-719").
fn code_in(text: &str) -> Option<String> {
    // Full-width letters and digits as ASCII, the case kept.
    let norm: String = text.chars().map(|c| if ('\u{FF01}'..='\u{FF5E}').contains(&c) { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c }).collect();
    norm.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .map(|t| t.trim_matches('-'))
        .filter(|t| t.chars().any(|c| c.is_ascii_digit()) && t.chars().filter(char::is_ascii_alphanumeric).count() >= 4)
        .max_by_key(|t| t.len())
        .map(str::to_string)
}

/// A letter or digit of a script that puts spaces between words: a short
/// code is a word of its own ("A12" is not in "KA123").
fn latin_word(c: char) -> bool {
    c.is_alphanumeric() && (c as u32) < 0x2E80
}

/// The lines of `chars`: where each starts and ends, its break left out.
fn line_ranges(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in chars.iter().enumerate() {
        if *c == '\n' {
            out.push((start, i));
            start = i + 1;
        }
    }
    out.push((start, chars.len()));
    out
}

/// Overlapping or touching ranges as one, in order.
fn merge_spans(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    spans.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (s, e) in spans {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// `text` with each of `spans` (in order, apart) replaced by `with` of it.
fn replace_spans(text: &str, spans: &[(usize, usize)], mut with: impl FnMut((usize, usize)) -> String) -> String {
    if spans.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    for &(s, e) in spans {
        out.extend(&chars[i..s]);
        out.push_str(&with((s, e)));
        i = e;
    }
    out.extend(&chars[i..]);
    out
}

/// ASCII, full-width, Nd, and the CJK digits a number is said with (〇零一二三四五六七八九).
fn mask_digit(c: char) -> Option<u32> {
    match c {
        '〇' | '零' => Some(0),
        '一' => Some(1),
        '二' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        other => super::parse::digit(other).filter(|d| *d < 10),
    }
}

/// The digits a value is found by in a run of digits: all of them (four or
/// more); for a phone number also without its trunk 0 and, written with a
/// country code (`+`, `00`), without a code of one to three digits, so
/// "0900 123 987" and "+886 900 123 987" find each other (seven or more).
fn digit_keys(raw: &str, phone: bool) -> Vec<String> {
    // Full-width signs and digits as ASCII: "＋886" has its country code too.
    let raw = super::evidence::norm_text(raw);
    let digits: String = raw.chars().filter_map(mask_digit).filter_map(|d| char::from_digit(d, 10)).collect();
    if digits.len() < 4 {
        return Vec::new();
    }
    let mut out = vec![digits.clone()];
    if phone {
        let body = digits.strip_prefix("00").unwrap_or(&digits);
        let coded = raw.trim_start().starts_with('+') || digits.starts_with("00");
        let mut keys = vec![digits.trim_start_matches('0').to_string()];
        if coded {
            keys.extend((1..=3).filter_map(|cc| body.get(cc..)).map(|rest| rest.trim_start_matches('0').to_string()));
        }
        for k in keys {
            if k.len() >= 7 && !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// Spaces, dashes, dots, brackets, a plus, the Japanese の / ー and the CJK
/// enumeration comma a number is split with, whatever its digits are
/// written in ([mask_digit]: "0900、123" and "〇九〇〇、一二三" alike).
const JOINS: &[char] = &[
    ' ', '-', '.', '(', ')', '+', 'の', '\u{30FC}', '\u{3000}', '\u{3001}', '\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{FF0D}', '\u{FF0B}', '\u{FF08}', '\u{FF09}', '\u{FF0E}',
];

/// The runs of digits in `chars[start..end]` (spaces, dashes, dots, brackets
/// and a plus between them): where each starts and ends, and its digits.
fn digit_runs(chars: &[char], start: usize, end: usize) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if mask_digit(chars[i]).is_none() {
            i += 1;
            continue;
        }
        let (mut j, mut last, mut seen) = (i, i, String::new());
        while j < end && (mask_digit(chars[j]).is_some() || JOINS.contains(&chars[j])) {
            if let Some(d) = mask_digit(chars[j]) {
                seen.extend(char::from_digit(d, 10));
                last = j + 1;
            }
            j += 1;
        }
        out.push((i, last, seen));
        i = last;
    }
    out
}

/// A private number split across two or three lines (`lines` of `chars`),
/// said on as one number: the first line ends with digits, a line between
/// says only digits, the last begins with them ([number_end],
/// [number_start]). Their joined digits hold the whole value, and the digits
/// of that match on each line go to `found`. A time, a price and a door
/// number on lines of their own ("0900集合", "123元", "987號") are not one
/// number, nor is a 4-digit time alone.
fn split_number_spans(chars: &[char], lines: &[(usize, usize)], keys: &[String], found: &mut Vec<(usize, usize)>) {
    let keys: Vec<&str> = keys.iter().filter(|k| k.len() >= 4).map(String::as_str).collect();
    if keys.is_empty() || lines.len() < 2 {
        return;
    }
    let mut marked = vec![false; chars.len()];
    for width in 2..=3.min(lines.len()) {
        for first in 0..=lines.len() - width {
            let last = first + width - 1;
            let parts: Option<Vec<(usize, usize)>> = (first..=last)
                .map(|li| {
                    let (start, end) = lines[li];
                    match (li == first, li == last) {
                        (true, _) => number_end(chars, start, end),
                        (_, true) => number_start(chars, start, end),
                        _ => number_start(chars, start, end).filter(|run| number_end(chars, start, end) == Some(*run)),
                    }
                })
                .collect();
            let Some(parts) = parts else { continue };
            // Each digit of those runs: its line and its place.
            let mut digits: Vec<(usize, usize)> = Vec::new();
            let mut joined = String::new();
            for (li, &(s, e)) in parts.iter().enumerate() {
                for (ci, ch) in chars.iter().enumerate().take(e).skip(s) {
                    if let Some(d) = mask_digit(*ch) {
                        digits.push((li, ci));
                        joined.push(char::from_digit(d, 10).unwrap_or('0'));
                    }
                }
            }
            for key in &keys {
                let mut from = 0;
                while let Some(pos) = joined.get(from..).and_then(|j| j.find(key)) {
                    let begin = from + pos;
                    let hit = &digits[begin..begin + key.len()];
                    if hit.iter().any(|(li, _)| *li != hit[0].0) {
                        for (_, ci) in hit {
                            marked[*ci] = true;
                        }
                    }
                    from = begin + 1;
                }
            }
        }
    }
    // Each marked run, the signs between its digits too.
    let mut i = 0;
    while i < chars.len() {
        if !marked[i] {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < chars.len() && (marked[end] || (JOINS.contains(&chars[end]) && marked.get(end + 1).copied().unwrap_or(false))) {
            end += 1;
        }
        found.push((i, end));
        i = end;
    }
}

/// The run of digits line `chars[start..end]` ends with: nothing but signs
/// after it ("電話は0900", not "0900集合").
fn number_end(chars: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let (s, e, _) = digit_runs(chars, start, end).pop()?;
    chars[e..end].iter().all(|c| !c.is_alphanumeric()).then_some((s, e))
}

/// The run of digits line `chars[start..end]` begins with, after a
/// speaker's label: nothing but signs before it ("123-987です", not "總價123元").
fn number_start(chars: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let body = body_start(chars, start, end);
    let (s, e, _) = digit_runs(chars, body, end).into_iter().next()?;
    chars[body..s].iter().all(|c| !c.is_alphanumeric()).then_some((s, e))
}

fn split_speaker(line: &str) -> (&str, &str) {
    for sep in ["：", ": "] {
        if let Some(i) = line.find(sep) {
            let end = i + sep.len();
            if line[..end].chars().count() <= 16 {
                return (&line[..end], &line[end..]);
            }
        }
    }
    ("", line)
}

fn redact_value(value: &mut Val, private: &[Private]) {
    if carries_private(&value.text, private) {
        value.text.clear();
    }
    if norm_strings(&value.norm).any(|s| carries_private(s, private)) {
        value.norm = Value::Null;
    }
}

fn redact_note(note: &mut Note, private: &[Private], private_item: bool) {
    if private_item || [&note.value, &note.norm, &note.their_words].iter().any(|s| carries_private(s, private)) {
        note.value.clear();
        note.norm.clear();
        note.their_words.clear();
    }
}

fn scrub_items(items: &mut [ItemState], private: &[Private]) {
    for item in items {
        if carries_private(&item.quote, private) {
            item.quote.clear();
        }
        if let Some(value) = &mut item.theirs {
            redact_value(value, private);
        }
    }
}

// ---------------------------------------------------------------- names in the saved errand

fn role_str(r: Role) -> &'static str {
    match r {
        Role::Request => "request",
        Role::Give => "give",
        Role::Get => "get",
        Role::Decide => "decide",
    }
}

fn need_str(n: Need) -> &'static str {
    match n {
        Need::BeforeDial => "before_dial",
        Need::Required => "required",
        Need::IfAsked => "if_asked",
        Need::Optional => "optional",
    }
}

pub(super) fn type_str(t: ValueType) -> &'static str {
    match t {
        ValueType::Date => "date",
        ValueType::Time => "time",
        ValueType::Datetime => "datetime",
        ValueType::TimeRange => "time_range",
        ValueType::CheckinOut => "checkin_out",
        ValueType::Count => "count",
        ValueType::Party => "party",
        ValueType::Money => "money",
        ValueType::Phone => "phone",
        ValueType::Name => "name",
        ValueType::Text => "text",
        ValueType::Choice => "choice",
        ValueType::Bool => "bool",
        ValueType::Ref => "ref",
        ValueType::Address => "address",
        ValueType::Email => "email",
        ValueType::Place => "place",
    }
}

const TYPES: [ValueType; 17] = [
    ValueType::Date,
    ValueType::Time,
    ValueType::Datetime,
    ValueType::TimeRange,
    ValueType::CheckinOut,
    ValueType::Count,
    ValueType::Party,
    ValueType::Money,
    ValueType::Phone,
    ValueType::Name,
    ValueType::Text,
    ValueType::Choice,
    ValueType::Bool,
    ValueType::Ref,
    ValueType::Address,
    ValueType::Email,
    ValueType::Place,
];

mod role_name {
    use super::*;
    pub fn serialize<S: Serializer>(r: &Role, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(role_str(*r))
    }
    /// Unknown: `get`, a role the AI never says anything for.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Role, D::Error> {
        let s = String::deserialize(d)?;
        Ok([Role::Request, Role::Give, Role::Get, Role::Decide].into_iter().find(|r| role_str(*r) == s).unwrap_or(Role::Get))
    }
}

mod need_name {
    use super::*;
    pub fn serialize<S: Serializer>(n: &Need, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(need_str(*n))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Need, D::Error> {
        let s = String::deserialize(d)?;
        Ok([Need::BeforeDial, Need::Required, Need::IfAsked, Need::Optional].into_iter().find(|n| need_str(*n) == s).unwrap_or(Need::Optional))
    }
}

mod share_name {
    use super::*;
    pub fn serialize<S: Serializer>(v: &Share, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match v {
            Share::Normal => "normal",
            Share::EachTime => "each_time",
        })
    }
    /// Unknown: `each_time`, the one that is not said unless given this time.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Share, D::Error> {
        let s = String::deserialize(d)?;
        Ok(if s == "normal" { Share::Normal } else { Share::EachTime })
    }
}

mod type_name {
    use super::*;
    pub fn serialize<S: Serializer>(t: &ValueType, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(type_str(*t))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ValueType, D::Error> {
        let s = String::deserialize(d)?;
        Ok(TYPES.into_iter().find(|t| type_str(*t) == s).unwrap_or(ValueType::Text))
    }
}

mod opt_val {
    use super::*;

    #[derive(Serialize, Deserialize, Default)]
    #[serde(default)]
    struct Raw {
        text: String,
        norm: Value,
    }

    pub fn serialize<S: Serializer>(v: &Option<Val>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref().map(|v| Raw { text: v.text.clone(), norm: v.norm.clone() }).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Val>, D::Error> {
        Ok(Option::<Raw>::deserialize(d)?.map(|r| Val { text: r.text, norm: r.norm }))
    }
}

mod done_rule {
    use super::*;

    #[derive(Serialize, Deserialize, Default)]
    #[serde(default)]
    struct Raw {
        accept: Vec<Vec<String>>,
        heard: Vec<String>,
        or_heard: Vec<String>,
        calendar: bool,
    }

    pub fn serialize<S: Serializer>(d: &DoneRule, s: S) -> Result<S::Ok, S::Error> {
        Raw { accept: d.accept.clone(), heard: d.heard.clone(), or_heard: d.or_heard.clone(), calendar: d.calendar }.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DoneRule, D::Error> {
        let r = Raw::deserialize(d)?;
        Ok(DoneRule { accept: r.accept, heard: r.heard, or_heard: r.or_heard, calendar: r.calendar })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALL: [State; 9] =
        [State::Open, State::Given, State::Told, State::Asked, State::Decided, State::Heard, State::Confirmed, State::Declined, State::NotNeeded];

    fn book() -> Checklist {
        Checklist::from_spec(&super::super::spec(super::super::SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"))
    }

    fn val(text: &str, norm: Value) -> Val {
        Val { text: text.into(), norm }
    }

    #[test]
    fn checklist_state_transitions_follow_the_table() {
        use State::*;
        let allowed: &[(State, &[State])] = &[
            (Open, &[Given, Told, Asked, Decided, Heard, Confirmed, Declined, NotNeeded]),
            (Given, &[Told]),
            (Told, &[]),
            (Asked, &[Given, Decided]),
            (Decided, &[]),
            (Heard, &[Confirmed, Declined]),
            (Confirmed, &[Heard, Declined]),
            (Declined, &[Heard, Confirmed]),
            (NotNeeded, &[]),
        ];
        for (from, to) in allowed {
            for s in ALL {
                let want = s == *from || to.contains(&s);
                assert_eq!(from.may_become(s), want, "{} -> {}", from.name(), s.name());
            }
        }
    }

    #[test]
    fn checklist_state_go_never_confirms() {
        for from in ALL {
            let mut i = ItemState { id: "time".into(), role: Role::Request, state: from, ..ItemState::default() };
            assert!(!i.go(State::Confirmed), "{}", from.name());
            assert_eq!(i.state, from);
        }
        let mut i = ItemState { id: "accepted".into(), role: Role::Get, ..ItemState::default() };
        assert!(i.go(State::Heard));
        assert!(!i.go(State::Open));
        assert!(i.go(State::Declined));
        assert!(i.go(State::Heard));
        assert_eq!(i.state, State::Heard);
    }

    #[test]
    fn checklist_state_owner_values_set_given_and_decided() {
        let mut c = book();
        c.item_mut("name").unwrap().set_owner(val("Wang", json!({"text": "Wang"})), "answers");
        c.item_mut("waitlist").unwrap().set_owner(val("no", json!("no")), "answers");
        c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": null})), "task");
        assert_eq!(c.item("name").unwrap().state, State::Given);
        assert_eq!(c.item("waitlist").unwrap().state, State::Decided);
        assert_eq!(c.item("time").unwrap().state, State::Open);
        let name = c.item_mut("name").unwrap();
        assert!(name.go(State::Told));
        assert!(!name.go(State::Given));
        assert_eq!(c.commit_item(), Some("accepted"));
    }

    #[test]
    fn checklist_state_reset_keeps_the_owner_side() {
        let mut c = book();
        let name = c.item_mut("name").unwrap();
        name.set_owner(val("Wang", json!({"text": "Wang"})), "task");
        name.state = State::Heard;
        name.hear(val("Lee", Value::Null), "Lee", 3);
        name.reset_evidence();
        assert_eq!(name.state, State::Given);
        assert!(name.theirs.is_none() && name.quote.is_empty() && name.quote_seq == 0);
        let party = c.item_mut("party").unwrap();
        party.state = State::Declined;
        party.reset_evidence();
        assert_eq!(party.state, State::Open);
        let deposit = c.item_mut("deposit").unwrap();
        deposit.state = State::Asked;
        deposit.qid = "q1".into();
        deposit.reset_evidence();
        assert_eq!((deposit.state, deposit.qid.as_str()), (State::Asked, "q1"));
    }

    #[test]
    fn checklist_state_round_trips_and_reads_unknown_names_carefully() {
        let mut c = book();
        c.item_mut("time").unwrap().set_owner(val("明天 19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
        c.item_mut("accepted").unwrap().state = State::Heard;
        c.warn(AI_OUT_OF_RANGE, "time");
        c.warn(AI_OUT_OF_RANGE, "time");
        assert_eq!(c.warnings.len(), 1);
        let text = serde_json::to_string(&c).unwrap();
        let back: Checklist = serde_json::from_str(&text).unwrap();
        assert_eq!(back, c);
        let odd = json!({"items": [{"id": "x", "role": "boss", "need": "?", "share": "?", "ty": "?", "state": "very_confirmed"}]});
        let read: Checklist = serde_json::from_value(odd).unwrap();
        let x = &read.items[0];
        assert_eq!((x.role, x.need, x.share, x.ty, x.state), (Role::Get, Need::Optional, Share::EachTime, ValueType::Text, State::Open));
        assert_eq!(read.schema, SCHEMA);
        let empty: Checklist = serde_json::from_str("{}").unwrap();
        assert!(empty.items.is_empty() && empty.done.accept.is_empty());
    }

    #[test]
    fn checklist_state_notes_of_another_attempt_are_dropped() {
        let mut c = book();
        assert!(c.keep_note(Note { attempt: 1, item: "booking_ref".into(), event: "they_said".into(), ..Note::default() }));
        assert!(!c.keep_note(Note { attempt: 2, item: "booking_ref".into(), event: "they_said".into(), ..Note::default() }));
        assert_eq!(c.notes.len(), 1);
    }

    fn clinic() -> Checklist {
        Checklist::from_spec(&super::super::spec(super::super::SpecId { place: "clinic", action: "book" }).expect("clinic.book"))
    }

    /// The private values of a clinic booking given for this errand, and theirs heard back.
    fn clinic_with_private() -> Checklist {
        let mut c = clinic();
        c.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
        c.item_mut("birth_date").unwrap().set_owner(val("1990-01-02", json!("1990-01-02")), "answers");
        let id = c.item_mut("id_number").unwrap();
        id.hear(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "是 SYNTH-ID-9K2 對嗎", 4);
        id.range = Some(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")));
        c.item_mut("name").unwrap().set_owner(val("Wang", json!({"text": "Wang"})), "answers");
        c
    }

    #[test]
    fn checklist_state_past_keeps_no_private_value() {
        for redial in [true, false] {
            let mut c = clinic_with_private();
            if redial {
                c.begin_redial();
            } else {
                c.begin_retry();
            }
            let saved = serde_json::to_string(&c).unwrap();
            assert!(!saved.contains("SYNTH-ID-9K2"), "{saved}");
            assert!(!saved.contains("1990-01-02"), "{saved}");
            let past = &c.past[0];
            assert!(past.items.iter().any(|i| i.id == "name" && i.owner.is_some()), "a normal value stays in the past");
            let id = past.items.iter().find(|i| i.id == "id_number").unwrap();
            assert!(id.owner.is_none() && id.theirs.is_none() && id.range.is_none() && id.quote.is_empty());
        }
    }

    #[test]
    fn checklist_state_seal_clears_the_id_number_in_every_attempt() {
        let mut c = clinic_with_private();
        // A past attempt saved by an earlier build, with the value still in it.
        c.past.push(AttemptSummary { attempt: 0, items: clinic_with_private().items, ..AttemptSummary::default() });
        c.seal();
        let saved = serde_json::to_string(&c).unwrap();
        assert!(!saved.contains("SYNTH-ID-9K2"), "{saved}");
        assert!(c.item("id_number").unwrap().owner.is_none());
        assert!(c.past[0].items.iter().all(|i| !matches!(i.id.as_str(), "birth_date" | "id_number") || (i.owner.is_none() && i.theirs.is_none())));
    }

    /// plan §14.0 question 4: a birth date or an address is for this errand
    /// only, like a document number: an errand that is over keeps none of
    /// them, nor a report that names one. A normal value stays.
    #[test]
    fn checklist_outcome_seal_clears_birth_date_and_address_too() {
        let mut c = clinic_with_private();
        c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Address, ..ItemState::default() });
        c.item_mut("address").unwrap().set_owner(val("SYNTH-ADDR-9K2 Road 1", json!("SYNTH-ADDR-9K2 Road 1")), "answers");
        c.notes.push(Note { attempt: 1, item: "birth_date".into(), event: "i_gave".into(), value: "SYNTH".into(), ..Note::default() });
        let before = serde_json::to_string(&c).unwrap();
        assert!(before.contains("1990-01-02") && before.contains("SYNTH-ADDR-9K2"), "the control: {before}");
        c.seal();
        let saved = serde_json::to_string(&c).unwrap();
        for secret in ["SYNTH-ID-9K2", "1990-01-02", "SYNTH-ADDR-9K2"] {
            assert!(!saved.contains(secret), "{secret}: {saved}");
        }
        assert!(c.item("birth_date").unwrap().owner.is_none() && c.item("address").unwrap().owner.is_none());
        assert_eq!(c.item("name").unwrap().owner.as_ref().map(|v| v.text.as_str()), Some("Wang"));
    }

    /// What a model reads keeps none of the owner's address, birth date,
    /// document number or phone number, written as given, in another case,
    /// with dashes or spaces, or (a date) said another way.
    #[test]
    fn checklist_review_redacts_private_values_for_the_model() {
        let mut c = clinic_with_private();
        c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Address, ..ItemState::default() });
        c.item_mut("address").unwrap().set_owner(val("SYNTH-ADDR-9K2 Road 1", json!("SYNTH-ADDR-9K2 Road 1")), "answers");
        c.items.push(ItemState { id: "phone".into(), role: Role::Give, share: Share::Normal, ty: ValueType::Phone, ..ItemState::default() });
        c.item_mut("phone").unwrap().set_owner(val("0912-000-111", json!("0912000111")), "answers");
        let text = "AI: The number is 0912 000 111, id synth-id-9k2.\nOther side: Born May 2, 1990? No, 1990年1月2日 right\nAI: Address SYNTH-ADDR-9K2 Road 1\nOther side: OK, 7 pm for two is fine.";
        let out = c.redact_for_model(text);
        for secret in ["0912", "000 111", "SYNTH-ID-9K2", "synth-id-9k2", "1990年1月2日", "SYNTH-ADDR-9K2"] {
            assert!(!out.contains(secret), "{secret}: {out}");
        }
        // Only what says the value is masked: another date on that line stays.
        assert!(out.contains("Born May 2, 1990? No, "), "{out}");
        assert!(out.contains("OK, 7 pm for two is fine."), "{out}");
        assert!(out.contains("The number is"), "a line keeps what is not private: {out}");
        assert_eq!(out.lines().count(), 4);
    }

    /// #379 review P1-1: the owner's phone number written with its country
    /// code is found by the local one, and the other way round; another
    /// number (theirs) stays.
    #[test]
    fn checklist_review_redacts_a_phone_number_with_or_without_its_country_code() {
        for (given, said) in [
            ("0900-123-987", "AI: 電話是 +886 900 123 987。"),
            ("0900-123-987", "AI: phone 00886-900-123-987"),
            ("+886-900-123-987", "AI: 電話是 0900 123 987。"),
            ("+886 900123987", "AI: 電話是 0900-123-987"),
            ("+81 90-1234-5678", "AI: 090 1234 5678 です"),
        ] {
            let mut c = clinic_with_private();
            c.items.push(ItemState { id: "phone".into(), role: Role::Give, share: Share::Normal, ty: ValueType::Phone, ..ItemState::default() });
            c.item_mut("phone").unwrap().set_owner(val(given, json!(given)), "answers");
            let text = format!("{said}\nOther side: 我們的電話是 02 2345 6789，另一支 +886 900 555 111");
            let out = c.redact_for_model(&text);
            for secret in ["900 123 987", "900-123-987", "123 987", "123-987", "1234 5678", "1234-5678"] {
                assert!(!out.contains(secret), "{given} / {secret}: {out}");
            }
            assert!(out.contains("02 2345 6789") && out.contains("+886 900 555 111"), "their numbers stay: {out}");
        }
    }

    /// #379 second review (secondpass): the owner's phone number saved with
    /// a full-width plus is found by the local number and the other way
    /// round, full-width digits too; another number stays.
    #[test]
    fn checklist_outcome_rv2_full_width_plus_phone_is_redacted() {
        for (given, said) in [
            ("＋886 900 123 987", "AI: 電話是 0900 123 987。"),
            ("＋886 900 123 987", "AI: phone +886-900-123-987"),
            ("＋８８６９００１２３９８７", "AI: 電話 0900-123-987"),
            ("0900-123-987", "AI: 電話是 ＋886 900 123 987。"),
            ("0900-123-987", "AI: 電話是 ０９００ １２３ ９８７。"),
            ("＋81 90-1234-5678", "AI: 090 1234 5678 です"),
        ] {
            let mut c = clinic_with_private();
            c.items.push(ItemState { id: "phone".into(), role: Role::Give, share: Share::Normal, ty: ValueType::Phone, ..ItemState::default() });
            c.item_mut("phone").unwrap().set_owner(val(given, json!(given)), "answers");
            let text = format!("{said}\nOther side: 我們的電話是 02 2345 6789，另一支 ＋886 900 555 111");
            let out = c.redact_for_model(&text);
            for secret in ["900 123 987", "900-123-987", "123 987", "123-987", "１２３", "９８７", "1234 5678"] {
                assert!(!out.contains(secret), "{given} / {secret}: {out}");
            }
            assert!(out.contains("02 2345 6789") && out.contains("900 555 111"), "the control: their numbers stay: {out}");
        }
    }

    /// #379 second review (secondpass): a birth date said with its month
    /// named in the call's language (French, German, Spanish, Portuguese,
    /// Italian, Dutch), the day before or after it, is redacted; another
    /// date stays.
    #[test]
    fn checklist_outcome_rv2_birth_date_month_names_are_redacted() {
        for (given, said) in [
            ("1987-03-04", "Autre: Vous êtes né le 4 mars 1987 ?"),
            ("1987-03-04", "Autre: Né le 04 Mars 1987"),
            ("1987-03-04", "Andere: Geboren am 4. März 1987?"),
            ("1987-03-04", "Andere: geboren 4. Maerz 1987"),
            ("1987-03-04", "Otro: ¿Nació el 4 de marzo de 1987?"),
            ("1987-03-04", "Outro: Nasceu em 4 de março de 1987?"),
            ("1987-03-04", "Altro: nato il 4 marzo 1987"),
            ("1987-03-04", "Ander: geboren op 4 maart 1987"),
            ("1987-03-04", "Other: born March 4th, 1987"),
            ("1987-05-01", "Autre: le 1er mai 1987, c'est ça ?"),
            ("1987-05-01", "Otro: el 1 de mayo de 1987"),
            ("1987-12-24", "Autre: 24 déc. 1987"),
            ("1987-12-24", "Andere: 24. Dez. 1987"),
            ("1987-02-09", "Autre: 9 fevrier 1987"),
        ] {
            let mut c = clinic_with_private();
            c.item_mut("birth_date").unwrap().set_owner(val(given, json!(given)), "answers");
            let text = format!("{said}\nOther side: 5 mars 1987 est complet, OK pour 19h.");
            let out = c.redact_for_model(&text);
            let first = out.lines().next().unwrap_or_default();
            assert!(!first.contains(&given[..4]) && first.contains(super::super::outcome::MASK), "{given} / {said}: {out}");
            assert!(out.ends_with("5 mars 1987 est complet, OK pour 19h."), "the control: another date stays: {out}");
        }
    }

    /// #390 fourth review P1-2: the owner answers on the call in a sentence:
    /// an address after the words that lead it in, a birth date with the
    /// year of the Republic of China, of a Japanese era or in CJK numerals.
    /// The other side saying back only the address, or the date another way,
    /// is masked; another address and another date stay. On 685a2e2e the
    /// answer is kept as the whole sentence and every one is left as said.
    #[test]
    fn privtr4_p1_2_an_answer_said_as_a_sentence_is_masked_when_said_back() {
        let cases = [
            ("address", "我的地址是台北市測試區範例路99號", "對方：確認地址是台北市測試區範例路99號對嗎？", "範例路99號"),
            ("address", "請送到台中市範例區合成路7號3樓，謝謝", "對方：台中市範例區合成路7號3樓對嗎", "合成路7號"),
            ("address", "地址：新北市板橋區測試街5號喔", "對方：新北市板橋區測試街5號", "測試街5號"),
            ("address", "住所は東京都港区架空町1-2-3です", "相手：東京都港区架空町1-2-3でよろしいですか", "架空町1-2-3"),
            ("address", "제 주소는 서울시 가상구 테스트로 12입니다", "상대: 서울시 가상구 테스트로 12 맞으시죠?", "테스트로 12"),
            ("address", "My address is 99 Synth Road, Springfield.", "Other side: So 99 Synth Road, Springfield?", "Synth Road"),
            ("address", "Mi dirección es Calle Ficticia 12, Madrid", "Otro: ¿Calle Ficticia 12, Madrid?", "Ficticia 12"),
            ("address", "Mon adresse est 3 rue Imaginaire, Lyon", "Autre: 3 rue Imaginaire, Lyon ?", "rue Imaginaire"),
            ("address", "Meine Adresse ist Testweg 4, Berlin", "Andere: Testweg 4, Berlin?", "Testweg 4"),
            ("address", "Meu endereço é Rua Fictícia 8, Lisboa", "Outro: Rua Fictícia 8, Lisboa?", "Fictícia 8"),
            ("birth_date", "我是民國78年11月23日生的", "對方：確認生日是1989年11月23日對嗎？", "1989年11月23日"),
            ("birth_date", "我是民國78年11月23日生的", "對方：確認民國78年11月23日對嗎？", "78年11月23日"),
            ("birth_date", "民國七十八年十一月二十三日", "對方：民國78年11月23日對嗎", "78年11月23日"),
            ("birth_date", "一九八九年十一月二十三日", "對方：1989年11月23日對嗎", "1989年11月23日"),
            ("birth_date", "平成元年11月23日です", "相手：1989年11月23日ですね", "1989年11月23日"),
            ("birth_date", "平成元年11月23日です", "相手：平成元年11月23日ですね", "元年11月23日"),
            ("birth_date", "昭和62年3月4日生まれです", "相手：1987年3月4日でお間違いないですか", "1987年3月4日"),
            ("birth_date", "令和2年5月6日", "相手：2020年5月6日ですね", "2020年5月6日"),
        ];
        let mut leaked = Vec::new();
        for (id, answer, said, secret) in cases {
            let mut c = clinic();
            if c.item(id).is_none() {
                c.items.push(ItemState { id: id.into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Address, ..ItemState::default() });
            }
            let item = c.item(id).unwrap().clone();
            let v = owner_answer(&item, answer);
            c.item_mut(id).unwrap().set_owner(v, "ask_owner");
            let text = format!("{said}\nOther side: 另一個地址 高雄市測試區範例路1號、2001年2月3日 OK");
            let out = c.redact_for_model(&text);
            if out.contains(secret) || out.lines().next() == Some(said) {
                leaked.push(format!("{answer} => {}", out.lines().next().unwrap_or_default()));
            }
            assert!(out.ends_with("另一個地址 高雄市測試區範例路1號、2001年2月3日 OK"), "the control: {out}");
        }
        eprintln!("PRIVTR4 P1-2 leaked={leaked:?}");
        assert!(leaked.is_empty(), "{leaked:#?}");
    }

    /// #390 fourth review P2-2: a birth date's two-digit year ("7年3月4日"
    /// for 2007-03-04) is not found in a date of an era with that year
    /// ("令和7年3月4日" is 2025), nor after a digit; it is still found alone
    /// and the birth date's own era and ROC years are. On 685a2e2e the
    /// booking date of 令和 is masked.
    #[test]
    fn privtr4_p2_2_a_two_digit_year_is_not_an_eras_year() {
        let mut c = clinic();
        c.item_mut("birth_date").unwrap().set_owner(val("2007-03-04", json!("2007-03-04")), "answers");
        let stays = [
            "對方：預約令和7年3月4日晚上七點",
            "對方：民國7年3月4日的資料",
            "相手：平成7年3月4日のご予約",
            "相手：大正7年3月4日",
            "相手：明治07年03月04日",
            "對方：2027年3月4日可以",
        ];
        let masked = ["對方：您是7年3月4日生的嗎", "對方：07年03月04日對嗎", "相手：平成19年3月4日ですね", "對方：民國96年3月4日對嗎", "對方：2007年3月4日對嗎"];
        let mut wrong = Vec::new();
        for said in stays {
            let out = c.redact_for_model(said);
            if out != said {
                wrong.push(format!("over: {out}"));
            }
        }
        for said in masked {
            let out = c.redact_for_model(said);
            if !out.contains(super::super::outcome::MASK) {
                wrong.push(format!("left: {out}"));
            }
        }
        eprintln!("PRIVTR4 P2-2 wrong={wrong:?}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn checklist_state_new_attempt_drops_the_last_calls_warnings_and_questions() {
        for redial in [true, false] {
            let mut c = book();
            c.item_mut("name").unwrap().set_owner(val("Wang", json!({"text": "Wang"})), "answers");
            assert!(c.item_mut("name").unwrap().go(State::Told));
            let deposit = c.item_mut("deposit").unwrap();
            assert!(deposit.go(State::Asked));
            deposit.qid = "q7".into();
            deposit.unanswered = true;
            c.warn(AI_OUT_OF_RANGE, "time");
            c.blocked.push(Blocked { code: "blocked_card".into(), at: "2026-12-16T19:01:00+08:00".into() });
            c.set_call_at("2026-12-16T10:00:00+08:00");
            if redial {
                c.begin_redial();
            } else {
                c.begin_retry();
            }
            assert!(c.warnings.is_empty() && c.blocked.is_empty() && c.call_at.is_empty());
            let deposit = c.item("deposit").unwrap();
            assert_eq!((deposit.state, deposit.qid.as_str(), deposit.unanswered), (State::Open, "", false));
            assert_eq!(c.item("name").unwrap().state, State::Given, "the AI says the name again on the new call");
            let past = c.past.last().unwrap();
            assert_eq!(past.warnings.len(), 1);
            assert_eq!(past.blocked.len(), 1);
            assert_eq!(past.call_at, "2026-12-16T10:00:00+08:00");
            assert!(past.items.iter().any(|i| i.id == "deposit" && i.state == State::Asked && i.qid == "q7" && i.unanswered));
        }
    }

    #[test]
    fn checklist_state_notes_keep_no_private_words() {
        let mut c = book();
        c.items.push(ItemState { id: "birth_date".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Date, ..ItemState::default() });
        let id = Note { attempt: 1, item: "id_number".into(), event: "i_gave".into(), value: "Z000000001".into(), norm: "Z000000001".into(), their_words: "Z000000001".into() };
        let born = Note { attempt: 1, item: "birth_date".into(), event: "they_asked".into(), value: "1990-01-02".into(), their_words: "1990-01-02?".into(), ..Note::default() };
        let other = Note { attempt: 1, item: "booking_ref".into(), event: "they_said".into(), value: "XY77".into(), their_words: "XY77".into(), ..Note::default() };
        assert!(c.keep_note(id) && c.keep_note(born) && c.keep_note(other));
        let saved = serde_json::to_string(&c).unwrap();
        assert!(!saved.contains("Z000000001") && !saved.contains("1990-01-02"), "{saved}");
        assert!(saved.contains("XY77"));
        assert_eq!(c.notes[0].item, "id_number");
        assert!(c.private_item("id_number") && c.private_item("birth_date") && !c.private_item("booking_ref"));
    }

    fn with_phone(number: &str) -> Checklist {
        let mut c = clinic();
        c.items.push(ItemState { id: "phone".into(), role: Role::Give, share: Share::Normal, ty: ValueType::Phone, ..ItemState::default() });
        c.item_mut("phone").unwrap().set_owner(val(number, json!(number)), "answers");
        c
    }

    fn with_each_time(id: &str, text: &str) -> Checklist {
        let mut c = clinic();
        c.items.push(ItemState { id: id.into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Text, ..ItemState::default() });
        c.item_mut(id).unwrap().set_owner(val(text, json!(text)), "answers");
        c
    }

    /// #390 review: a number split with の or ー, or said in CJK digits, is masked.
    #[test]
    fn privtr2_checklist_redact_masks_japanese_joins_and_cjk_digits() {
        let c = with_phone("0900-123-987");
        for said in [
            "對方：電話は0900の123の987です",
            "對方：電話は0900ー123ー987です",
            "對方：電話は〇九〇〇一二三九八七です",
            "對方：電話號碼零九零零一二三九八七",
        ] {
            let out = c.redact_for_model(said);
            assert!(
                !out.contains("0900") && !out.contains("の123") && !out.contains("ー123") && !out.contains("〇九〇〇") && !out.contains("零九零零"),
                "LEAK | {said} -> {out}"
            );
            assert!(out.contains("•••"), "{said} -> {out}");
        }
    }

    /// #390 review: a two-digit year and the month-day of this birthday are masked.
    /// Another month-day is not.
    #[test]
    fn privtr2_checklist_redact_masks_short_year_and_this_birthdays_month_day() {
        let mut c = clinic();
        c.item_mut("birth_date").unwrap().set_owner(val("1987-03-04", json!("1987-03-04")), "answers");
        for said in ["對方：誕生日は87年3月4日", "對方：誕生日は3月4日ですね"] {
            let out = c.redact_for_model(said);
            assert!(!out.contains("87年3月4日") && !out.contains("3月4日"), "LEAK | {said} -> {out}");
        }
        let other = c.redact_for_model("對方：5月6日に来ます");
        assert!(other.contains("5月6日"), "a different date stays: {other}");
    }

    /// #390 review: a private number split across two lines is masked on each line.
    /// A 4-digit time that is not that number stays.
    #[test]
    fn privtr2_checklist_redact_masks_a_private_number_split_across_lines() {
        let phone = with_phone("0900-123-987");
        let split = phone.redact_for_model("對方：電話は0900\n對方：123-987です");
        assert!(!split.contains("0900") && !split.contains("123-987") && !split.contains("123"), "LEAK | {split}");
        assert_eq!(split.lines().count(), 2, "{split}");
        let lone = phone.redact_for_model("對方：0900に集合");
        assert!(lone.contains("0900"), "a 4-digit time stays: {lone}");

        let card = with_each_time("card", "4242-4242-4242-4242");
        let split = card.redact_for_model("對方：カード 4242 4242\n對方：4242 4242 です");
        assert!(!split.contains("4242"), "LEAK | {split}");

        let code = with_each_time("code", "839261");
        let split = code.redact_for_model("對方：コードは839\n對方：261です");
        assert!(!split.contains("839") && !split.contains("261"), "LEAK | {split}");
    }

    /// #390 third review P2-2: what is not the private value stays. A birth
    /// date and an appointment on that day in another year; a short code and
    /// a price of the same digits; a line with a short CJK value in it keeps
    /// its other words; a time, a price and a door number on three lines
    /// whose digits happen to make the phone number. Each control beside it
    /// is still masked. On 3a7b202b all four are masked whole.
    #[test]
    fn privtr3_p2_2_masking_keeps_what_is_not_the_private_value() {
        let mut born = clinic();
        born.item_mut("birth_date").unwrap().set_owner(val("1987-03-04", json!("1987-03-04")), "answers");
        let short = with_each_time("code", "123");
        let cjk = with_each_time("area", "北區");
        let phone = with_phone("0900-123-987");
        let mut changed = Vec::new();
        let cjk_line = cjk.redact_for_model("對方：北區分店明天休息");
        if cjk_line != "對方：•••分店明天休息" {
            changed.push(format!("only the value: {cjk_line:?}"));
        }
        let kept = [
            (&born, "對方：預約2027年3月4日晚上七時四人"),
            (&born, "Other: booked for March 4, 2027 at 7 pm"),
            (&short, "對方：總價123元，晚上七時送到"),
            (&phone, "對方：0900集合\n接聽：123元\n對方：987號"),
        ];
        for (c, line) in kept {
            let out = c.redact_for_model(line);
            if out != line {
                changed.push(format!("{line:?} -> {out:?}"));
            }
        }
        let masked = [
            (&born, "對方：生日1987年3月4日", "1987"),
            (&born, "對方：生日是3月4日嗎", "3月4日"),
            (&short, "對方：123", "123"),
            (&cjk, "對方：北區", "北區"),
            (&phone, "對方：電話は0900\n對方：123\n對方：987です", "123"),
        ];
        let mut left = Vec::new();
        for (c, line, secret) in masked {
            let out = c.redact_for_model(line);
            if out.contains(secret) {
                left.push(format!("{line:?} -> {out:?}"));
            }
        }
        eprintln!("PRIVTR3 P2-2 over-masked={changed:?} left={left:?}");
        assert!(changed.is_empty() && left.is_empty(), "over-masked={changed:?} left={left:?}");
    }

    /// #390 third review P2-3: a number said in CJK digits split with the
    /// enumeration comma is masked as the same number in Arabic digits is.
    /// On 3a7b202b the CJK ones stay.
    #[test]
    fn privtr3_p2_3_cjk_digits_split_with_a_comma_are_masked() {
        let phone = with_phone("0900-123-987");
        let code = with_each_time("code", "839261");
        let mut left = Vec::new();
        for (c, said) in [
            (&phone, "對方：電話は〇九〇〇、一二三、九八七ですね"),
            (&phone, "對方：電話是零九零零、一二三、九八七對嗎"),
            (&phone, "對方：電話是0900、123、987對嗎"),
            (&code, "對方：驗證碼八三九、二六一"),
        ] {
            let out = c.redact_for_model(said);
            if ["〇九〇〇", "零九零零", "一二三", "九八七", "0900", "八三九", "二六一"].iter().any(|s| out.contains(s)) || !out.contains("•••") {
                left.push(format!("{said:?} -> {out:?}"));
            }
        }
        eprintln!("PRIVTR3 P2-3 left={left:?}");
        assert!(left.is_empty(), "{left:?}");
    }

    /// #390 review: a value shorter than 4 significant characters is not a substring mask.
    #[test]
    fn privtr2_checklist_redact_does_not_substring_mask_a_short_value() {
        let mut c = with_each_time("code", "12");
        c.item_mut("birth_date").unwrap().set_owner(val("1987-03-04", json!("1987-03-04")), "answers");
        let line = "對方：12月12日の12時に4名で";
        let out = c.redact_for_model(line);
        assert_eq!(out, line, "short-code {out}");
        let exact = c.redact_for_model("對方：12");
        assert!(!exact.contains("12"), "an exact short value is still masked: {exact}");
        assert!(c.redact_for_model("對方：誕生日は1987-03-04").contains("•••"));
    }
}
