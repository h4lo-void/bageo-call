//! One call's decision record. Inputs are program events, never arguments a
//! model can use to declare its own permission, delivery or confirmation.
//! Nothing here is serialized or replayed into a later call.
use super::as_asked::{self, Heard};
use super::offer_reply;
use super::universal::{
    self, CommitState, LimitRule, Proposal, ProposalVerdict, UniversalBrief, VisitKind,
};
use crate::agreed::{agreed_alone, OfferReply};
use crate::locale::Lang;
use chrono::{DateTime, FixedOffset};
use uuid::Uuid;

pub(crate) const ENABLED: bool = false;

/// Issued by this call. Even a reconnect with the same attempt and quote
/// numbers cannot import another call's outstanding work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    call: Uuid,
    brief: u32,
    quote: u32,
}

/// Canonical values from the task / the other party's actual offer. None for
/// kind means a purchase, for which the total is required even before a quote.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Subject {
    pub kind: Option<VisitKind>,
    pub item: String,
    pub place: String,
    pub people: Option<u32>,
    pub cancel_target: Option<String>,
}

/// The program's resolution of the local date and time, anchored to *one*
/// audible callee turn in Heard.lines. Never fill this from the brief.
pub(crate) struct Slot {
    pub at: DateTime<FixedOffset>,
    pub zone: String,
    pub line: usize,
    pub alternatives: bool,
}

pub(crate) struct Offer {
    pub proposal: Proposal,
    pub subject: Subject,
    pub slot: Option<Slot>,
    pub needs_phone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Price,
    Time,
    Terms,
    Detail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Allow,
    Clarify,
    Ask(Field),
    Wait(Field),
    Refused,
    ExistingOnly,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Response {
    Waiting,
    Yes,
    No,
    Other,
    Expired,
}

struct Card {
    id: String,
    field: Field,
    text: String,
    response: Response,
}

/// Buttons refer exclusively to the field printed on the delivered card.
pub(crate) enum Answer<'a> {
    Accept,
    Decline,
    Words(&'a str, Lang),
    Expired,
}

struct Round {
    offer: Offer,
    required: Result<Vec<Field>, Decision>,
    cards: Vec<Card>,
    delivery: Delivery,
}

impl Round {
    fn response(&self, field: Field) -> Option<Response> {
        self.cards
            .iter()
            .rev()
            .find(|q| q.field == field)
            .map(|q| q.response)
    }

    fn permission(&self, now: DateTime<FixedOffset>) -> Decision {
        let fields = match &self.required {
            Ok(fields) => fields,
            Err(next) => return *next,
        };
        if self.offer.slot.as_ref().is_some_and(|s| s.at <= now) {
            return Decision::Clarify;
        }
        if fields
            .iter()
            .any(|&f| self.response(f) == Some(Response::No))
        {
            return Decision::Refused;
        }
        for &field in fields {
            match self.response(field) {
                Some(Response::Yes) => {}
                Some(Response::Waiting) => return Decision::Wait(field),
                Some(Response::Expired) => return Decision::Deny,
                _ => return Decision::Ask(field),
            }
        }
        Decision::Allow
    }
}

pub(crate) struct Gate {
    brief: UniversalBrief,
    original: Subject,
    attempt: u32,
    call: Uuid,
    before_offer: Vec<Card>,
    request: Option<u64>,
    rounds: Vec<Round>,
    ended: bool,
}

impl Gate {
    pub(crate) fn for_call(brief: UniversalBrief, original: Subject, attempt: u32) -> Option<Self> {
        ENABLED.then(|| Self::new(brief, original, attempt))
    }

    fn new(brief: UniversalBrief, original: Subject, attempt: u32) -> Self {
        Self {
            brief,
            original,
            attempt,
            call: Uuid::new_v4(),
            before_offer: Vec::new(),
            request: None,
            rounds: Vec::new(),
            ended: false,
        }
    }

    pub(crate) fn version(&self) -> Version {
        Version {
            call: self.call,
            brief: self.brief.revision,
            quote: self.brief.commit_guard.quote_revision,
        }
    }

    fn live(&self, version: Version) -> bool {
        !self.ended && version == self.version()
    }

    pub(crate) fn end(&mut self) {
        self.ended = true;
    }

    fn cards(&self) -> &[Card] {
        self.rounds.last().map_or(&self.before_offer, |r| &r.cards)
    }

    pub(crate) fn offer(&self, version: Version) -> Option<&Offer> {
        self.live(version).then_some(&self.rounds.last()?.offer)
    }

    /// A full replacement, including when the new terms are incomplete.
    /// Only the program advances the quote. A stale tool result cannot do so.
    pub(super) fn observe(
        &mut self,
        base: Version,
        mut offer: Offer,
        heard: &Heard<'_>,
    ) -> Option<Version> {
        if !self.live(base) {
            return None;
        }
        let Some(quote) = base.quote.checked_add(1) else {
            self.end();
            return None;
        };
        let p = &mut offer.proposal;
        p.proposal_id = format!("{}-{quote}", self.attempt);
        p.brief_revision = base.brief;
        p.quote_revision = quote;
        // Keep any earlier commitment for reconciliation. Its approval is
        // never transferable, even if the original price comes back.
        self.brief.commit_guard.owner_approved = false;
        self.brief.record_proposal(p);
        let required = self.requirements(&offer, heard);
        let mut delivery = Delivery::default();
        if self.rounds.is_empty() && required.as_ref().is_ok_and(Vec::is_empty) {
            // They can settle an exact request on their first reply. Never
            // apply this evidence to a changed offer, even if later restored.
            delivery.request = self.request;
            delivery.last = self.request.unwrap_or_default();
        }
        self.rounds.push(Round {
            offer,
            required,
            cards: Vec::new(),
            delivery,
        });
        Some(self.version())
    }

    fn requirements(&self, offer: &Offer, heard: &Heard<'_>) -> Result<Vec<Field>, Decision> {
        let b = &self.brief;
        let p = &offer.proposal;
        let subject = &offer.subject;
        if b.only_asks || b.commit_guard.do_not_call_again {
            return Err(Decision::Deny);
        }
        // Use the strict check before evaluate_proposal's fallback that
        // allows an incomplete offer to be shown to the owner.
        let total = match universal::check_offer(b, p) {
            ProposalVerdict::QueryExistingOnly => return Err(Decision::ExistingOnly),
            ProposalVerdict::Allow { total_minor } => total_minor,
            ProposalVerdict::AskOwner(ask) => ask.total_minor,
            ProposalVerdict::ClarifyWithCallee(_) => return Err(Decision::Clarify),
            _ => return Err(Decision::Deny),
        };
        if total != p.total_minor
            || p.action.trim().is_empty()
            || subject.item.trim().is_empty()
            || subject.people == Some(0)
            || p.quantity == Some(0)
            || (self.original.people.is_some() && subject.people.is_none())
            || (!self.original.place.is_empty() && subject.place.trim().is_empty())
            || (matches!(subject.kind, Some(VisitKind::Cancel | VisitKind::Move))
                && subject
                    .cancel_target
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty()))
        {
            return Err(Decision::Clarify);
        }
        let Some((_, last)) = heard.lines.iter().rev().find(|(theirs, _)| *theirs) else {
            return Err(Decision::Clarify);
        };
        let charged = p.total_minor.is_some() || p.unit_minor.is_some();
        let expects_price = subject.kind.is_none()
            || self.original.kind.is_none()
            || universal::price_unknown(b)
            || heard
                .lines
                .iter()
                .any(|(theirs, s)| *theirs && as_asked::costs(s))
            || [&p.action, &p.conditions, &p.notes]
                .iter()
                .any(|s| as_asked::costs(s));
        if last.trim().is_empty() || ((charged || expects_price) && p.total_minor.is_none()) {
            return Err(Decision::Clarify);
        }
        // A prior free-form owner reply cannot make this time as asked.
        let original = Heard {
            place: heard.place,
            lines: heard.lines,
            lang: heard.lang,
            said: &[],
            answered: &[],
        };
        let mut fields = Vec::new();
        if charged {
            if p.currency
                .as_deref()
                .and_then(universal::iso_currency)
                .is_none()
            {
                return Err(Decision::Clarify);
            }
            fields.push(Field::Price);
        }
        if let Some(slot) = &offer.slot {
            let at = slot.at.naive_local();
            let Some(&(true, line)) = heard.lines.get(slot.line) else {
                return Err(Decision::Clarify);
            };
            if !heard.place.sure
                || heard.place.now.is_none_or(|now| at <= now)
                || p.at() != Some(at)
                || slot.zone.trim().is_empty()
                || super::zone_offset(&slot.zone, "", "", slot.at.timestamp())
                    != Some(*slot.at.offset())
                || !heard.place.days_named(line).contains(&at.date())
                || !crate::booking::names_time(line, at)
            {
                return Err(Decision::Clarify);
            }
            let other_zone = b.limits.iter().any(|l| {
                matches!(&l.kind, LimitRule::Time { tz, .. } if !tz.is_empty() && tz != &slot.zone)
            });
            if slot.alternatives
                || other_zone
                || crate::booking::names_beyond(line, &[at])
                || !b
                    .visit
                    .as_ref()
                    .is_some_and(|v| as_asked::time_fits(b, v, &original, at))
            {
                fields.push(Field::Time);
            }
        } else if !p.time_local.is_empty()
            || matches!(subject.kind, Some(VisitKind::Book | VisitKind::Move))
        {
            return Err(Decision::Clarify);
        }
        let unchanged =
            subject == &self.original && subject.kind == b.visit.as_ref().map(|v| v.kind);
        // Turning down a proposed move doesn't rescind the original request
        // to cancel. Exclude only those specific refusals from the fit check.
        let mut cancel;
        let fit_brief = if unchanged
            && subject.kind == Some(VisitKind::Cancel)
            && !b.commit_guard.refused.is_empty()
        {
            cancel = b.clone();
            cancel.commit_guard.refused.retain(|id| {
                !self.rounds.iter().any(|r| {
                    r.offer.subject.kind == Some(VisitKind::Move)
                        && r.cards.iter().any(|q| q.id == *id)
                })
            });
            &cancel
        } else {
            b
        };
        if fields.is_empty() && unchanged && as_asked::offer_fits(fit_brief, p, &original) {
            return Ok(fields);
        }
        let new_quantity = p.quantity.is_some_and(|n| {
            !b.limits
                .iter()
                .any(|l| matches!(&l.kind, LimitRule::Quantity { exact: Some(q), .. } if *q == n))
        });
        if fields.is_empty()
            || !unchanged
            || new_quantity
            || !p.conditions.trim().is_empty()
            || !p.just_as_asked
        {
            fields.push(Field::Terms);
        }
        Ok(fields)
    }

    /// Only call after successful delivery, with a single field per question.
    /// Keep question IDs unique across all revisions, including expired cards.
    pub(crate) fn sent(
        &mut self,
        version: Version,
        id: &str,
        field: Field,
        text: &str,
        now: DateTime<FixedOffset>,
    ) -> bool {
        if !self.live(version)
            || id.trim().is_empty()
            || text.trim().is_empty()
            || self.before_offer.iter().any(|q| q.id == id)
            || self
                .rounds
                .iter()
                .any(|r| r.cards.iter().any(|q| q.id == id))
        {
            return false;
        }
        if field == Field::Detail {
            if self
                .cards()
                .iter()
                .any(|q| q.field == field && q.response == Response::Waiting)
            {
                return false;
            }
        } else if !self.rounds.last().is_some_and(|r| {
            r.permission(now) == Decision::Ask(field) && r.offer.shown(field, text)
        }) {
            return false;
        }
        let cards = self
            .rounds
            .last_mut()
            .map_or(&mut self.before_offer, |r| &mut r.cards);
        cards.push(Card {
            id: id.into(),
            field,
            text: text.into(),
            response: Response::Waiting,
        });
        true
    }

    pub(crate) fn answer(
        &mut self,
        version: Version,
        id: &str,
        answer: Answer<'_>,
        now: DateTime<FixedOffset>,
    ) -> bool {
        if !self.live(version) {
            return false;
        }
        let offered_time = self.rounds.last().and_then(|r| r.offer.proposal.at());
        let cards = self
            .rounds
            .last_mut()
            .map_or(&mut self.before_offer, |r| &mut r.cards);
        let Some(q) = cards
            .iter_mut()
            .find(|q| q.id == id && q.response == Response::Waiting)
        else {
            return false;
        };
        if q.field == Field::Detail {
            q.response = if matches!(answer, Answer::Expired) {
                Response::Expired
            } else {
                Response::Other
            };
            return true;
        }
        q.response = match answer {
            Answer::Expired => Response::Expired,
            Answer::Accept => Response::Yes,
            Answer::Decline => Response::No,
            Answer::Words(words, lang) => {
                let at = if q.field == Field::Time {
                    offered_time
                } else {
                    None
                };
                match offer_reply::reply(words, &q.text, at) {
                    OfferReply::No => Response::No,
                    OfferReply::Yes if agreed_alone(words, at, Some(lang)) => Response::Yes,
                    _ => Response::Other,
                }
            }
        };
        let response = q.response;
        let Some(r) = self.rounds.last() else {
            return false;
        };
        let p = &r.offer.proposal;
        let guard = &mut self.brief.commit_guard;
        if response == Response::No {
            guard.say_no(p, vec![id.to_owned()]);
        } else if response == Response::Yes
            && r.delivery.registered.is_none()
            && !r.delivery.withdrawn
            && r.permission(now) == Decision::Allow
        {
            let ids = r
                .cards
                .iter()
                .filter(|q| q.response == Response::Yes)
                .map(|q| q.id.clone())
                .collect();
            // Permission is not delivery. Mark PossibleCommit only at playout.
            guard.say_yes(p, ids, false, self.attempt);
        }
        true
    }
}

impl Offer {
    /// Check that an approval cannot be attached to a card about something
    /// else. Card builders insert these canonical values before delivery.
    fn shown(&self, field: Field, text: &str) -> bool {
        let p = &self.proposal;
        match field {
            Field::Price => p
                .total_minor
                .zip(p.currency.as_deref())
                .is_some_and(|(n, code)| {
                    let amount = universal::format_money(n, &code.to_ascii_uppercase());
                    text.match_indices(&amount).any(|(i, _)| {
                        // Some cards put a full stop immediately after the
                        // amount. Only a separator followed by a digit extends it.
                        let tail = &text[i + amount.len()..];
                        !text[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
                            && !tail.starts_with(char::is_numeric)
                            && !tail
                                .strip_prefix(['.', ',', '٫', '٬'])
                                .is_some_and(|s| s.starts_with(char::is_numeric))
                    })
                }),
            Field::Time => self
                .slot
                .as_ref()
                .is_some_and(|s| text.contains(&p.time_local) && text.contains(&s.zone)),
            Field::Terms => {
                let s = &self.subject;
                [&p.action, &p.conditions, &s.item, &s.place]
                    .iter()
                    .all(|v| text.contains(v.as_str()))
                    && s.cancel_target.as_ref().is_none_or(|v| text.contains(v))
                    && [s.people, p.quantity].into_iter().flatten().all(|n| {
                        text.split(|c: char| !c.is_ascii_digit())
                            .any(|v| v.parse() == Ok(n))
                    })
            }
            Field::Detail => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Registration<'a> {
    Name(&'a str),
    Phone(&'a str),
    Extra(&'a str, &'a str),
}

/// No arbitrary text slot on a non-committing action. The renderer has to
/// take values from the same version that authorized its action.
#[derive(Clone, Copy)]
pub(crate) enum Action<'a> {
    Ask,
    Clarify,
    RequestVisit,
    RelayItem(&'a str),
    Register(Registration<'a>),
    Accept,
    Refuse,
    Asking(&'a str),
    NotSettled,
    Close,
}

#[derive(Default)]
struct Delivery {
    last: u64,
    request: Option<u64>,
    playing: Option<u64>,
    accepted: Option<u64>,
    phone_started: bool,
    phone_sent: Option<u64>,
    matched: Option<u64>,
    registered: Option<u64>,
    confirmed: Option<u64>,
    withdrawn: bool,
}

/// A single-use receipt minted *before* sending any samples. An owner reply
/// after an unauthorized utterance cannot turn it into authorized delivery.
pub(crate) struct Playback {
    version: Version,
    start: u64,
    phone: bool,
    accepts: bool,
}

/// Only audible, final evidence concerning this exact proposal. Use a new
/// observation for a change, even when they also say it is already booked.
pub(crate) enum Callee<'a> {
    Readback(&'a str),
    Confirmed,
    Withdrawn,
}

fn digits(value: &str) -> Option<String> {
    let mut out = String::new();
    for c in value.trim().chars() {
        if let Some(d) = crate::extract::typed_digit(c) {
            out.push(d);
        } else if !(c.is_whitespace()
            || matches!(c, '-' | '－' | '(' | ')')
            || (c == '+' && out.is_empty()))
        {
            return None;
        }
    }
    (7..=15).contains(&out.len()).then_some(out)
}

fn same_phone(owner: &str, given: &str) -> bool {
    // Require all digits in the chosen representation. In particular never
    // treat a missing leading digit as an optional trunk or country code.
    digits(owner).is_some_and(|n| digits(given).as_ref() == Some(&n))
}

impl Gate {
    fn known(&self, data: Registration<'_>) -> bool {
        let facts = &self.brief.public_facts;
        match data {
            Registration::Name(name) => !name.trim().is_empty() && facts.booking_name == name,
            Registration::Phone(n) => same_phone(&facts.callback_number, n),
            Registration::Extra(key, value) => {
                !key.trim().is_empty()
                    && !value.trim().is_empty()
                    && facts.extra.iter().any(|(k, v)| k == key && v == value)
            }
        }
    }

    pub(crate) fn decide(
        &self,
        version: Version,
        action: Action<'_>,
        now: DateTime<FixedOffset>,
    ) -> Decision {
        if !self.live(version) {
            return Decision::Deny;
        }
        let allow = |ok| if ok { Decision::Allow } else { Decision::Deny };
        match action {
            Action::Ask | Action::Clarify | Action::Close => return Decision::Allow,
            Action::RequestVisit => {
                return allow(
                    self.rounds.is_empty()
                        && self.request.is_none()
                        && !self.brief.only_asks
                        && !self.brief.commit_guard.do_not_call_again
                        && self.brief.commit_guard.state == CommitState::None
                        && !self.brief.public_task.trim().is_empty()
                        && self
                            .brief
                            .visit
                            .as_ref()
                            .is_some_and(|v| Some(v.kind) == self.original.kind),
                )
            }
            Action::RelayItem(item) => {
                return allow(!item.trim().is_empty() && self.original.item == item)
            }
            Action::Asking(id) => {
                return allow(
                    self.cards()
                        .iter()
                        .any(|q| q.id == id && q.response == Response::Waiting),
                )
            }
            _ => {}
        }
        let Some(r) = self.rounds.last() else {
            return Decision::Clarify;
        };
        let d = &r.delivery;
        let permission = r.permission(now);
        match action {
            Action::NotSettled => allow(permission != Decision::Allow && d.registered.is_none()),
            Action::Refuse => allow(permission == Decision::Refused && d.registered.is_none()),
            Action::Accept | Action::Register(_) => {
                if d.withdrawn || d.registered.is_some() {
                    return Decision::ExistingOnly;
                }
                if permission != Decision::Allow {
                    return permission;
                }
                match action {
                    Action::Register(data) if !self.known(data) => Decision::Ask(Field::Detail),
                    Action::Accept if d.accepted.is_some() => Decision::ExistingOnly,
                    _ => Decision::Allow,
                }
            }
            _ => unreachable!(),
        }
    }

    /// The renderer sent the complete original visit request, before any
    /// offer. Asking about availability alone never produces this receipt.
    pub(crate) fn requested(
        &mut self,
        version: Version,
        seq: u64,
        now: DateTime<FixedOffset>,
    ) -> bool {
        if seq == 0 || self.decide(version, Action::RequestVisit, now) != Decision::Allow {
            return false;
        }
        self.request = Some(seq);
        true
    }

    /// Sequence numbers are assigned by the call at the audio boundary, in
    /// the same order for both speakers. Only commitment-bearing actions need
    /// a receipt. An interruption cancels the previous unfinished one.
    pub(crate) fn begin(
        &mut self,
        version: Version,
        action: Action<'_>,
        seq: u64,
        now: DateTime<FixedOffset>,
    ) -> Option<Playback> {
        if !matches!(action, Action::Register(_) | Action::Accept)
            || self.decide(version, action, now) != Decision::Allow
        {
            return None;
        }
        let d = &mut self.rounds.last_mut()?.delivery;
        if seq <= d.last {
            return None;
        }
        d.last = seq;
        d.playing = Some(seq);
        let phone = matches!(action, Action::Register(Registration::Phone(_)));
        if phone {
            d.phone_started = true;
            d.phone_sent = None;
            d.matched = None;
        }
        Some(Playback {
            version,
            start: seq,
            phone,
            accepts: matches!(action, Action::Accept),
        })
    }

    pub(crate) fn finish(
        &mut self,
        play: Playback,
        seq: u64,
        complete: bool,
        now: DateTime<FixedOffset>,
    ) -> bool {
        if !self.live(play.version) {
            return false;
        }
        let Some(r) = self.rounds.last_mut() else {
            return false;
        };
        if r.delivery.playing != Some(play.start) {
            return false;
        }
        r.delivery.playing = None;
        if !complete || seq <= r.delivery.last || r.permission(now) != Decision::Allow {
            return false;
        }
        let d = &mut r.delivery;
        d.last = seq;
        if play.phone {
            d.phone_sent = Some(seq);
        }
        if play.accepts {
            d.accepted = Some(seq);
        }
        let g = &mut self.brief.commit_guard;
        g.state = CommitState::PossibleCommit;
        g.proposal_id = r.offer.proposal.proposal_id.clone();
        g.revision = play.version.brief;
        g.attempt = self.attempt;
        true
    }

    pub(crate) fn heard(
        &mut self,
        version: Version,
        seq: u64,
        event: Callee<'_>,
        now: DateTime<FixedOffset>,
    ) -> bool {
        if !self.live(version) {
            return false;
        }
        let Some(r) = self.rounds.last_mut() else {
            return false;
        };
        let allowed = r.permission(now) == Decision::Allow;
        let d = &mut r.delivery;
        if seq <= d.last {
            return false;
        }
        d.last = seq;
        d.playing = None;
        match event {
            Callee::Readback(number) => {
                d.phone_started = true;
                d.matched = (d.phone_sent.is_some()
                    && same_phone(&self.brief.public_facts.callback_number, number))
                .then_some(seq);
                if d.matched.is_none() {
                    d.confirmed = None;
                }
            }
            Callee::Confirmed => {
                d.registered = Some(seq);
                let phone_ok = (!r.offer.needs_phone && !d.phone_started) || d.matched.is_some();
                let conveyed = d.accepted.is_some() || d.request.is_some();
                d.confirmed = (allowed && !d.withdrawn && conveyed && phone_ok).then_some(seq);
            }
            Callee::Withdrawn => {
                d.withdrawn = true;
                d.confirmed = None;
            }
        }
        if d.registered.is_some() {
            self.brief.commit_guard.state = if d.confirmed.is_some() {
                CommitState::ConfirmedCommit
            } else {
                CommitState::PossibleCommit
            };
        }
        true
    }

    /// A later offer or correction supersedes the earlier proof. The old
    /// record stays available for reporting what the other side already did.
    pub(crate) fn confirmed(&self) -> Option<(&Offer, u64)> {
        let r = self.rounds.last()?;
        Some((&r.offer, r.delivery.confirmed?))
    }
}

#[cfg(test)]
mod tests;
