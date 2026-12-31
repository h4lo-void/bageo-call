// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! One call's record of what the owner has said yes to, in the order things
//! happened on it. The voice floor ([`crate::gemini_live`]) reads it before a
//! reply of the AI's goes out, and whoever writes the result reads it after
//! the call. Every entry is the program's: what they were heard to say, what
//! an offer handed over was judged to be, what reached the owner and what
//! they answered. A model cannot write a yes into it.
//!
//! Nothing in it is a language's: an offer is told from the one before by
//! when it came, a question by the offer it shows.

/// Off: a call goes as it did before this was written.
pub(crate) const ENABLED: bool = false;

/// [ENABLED], or `BAGEO_ERRAND_VOICE_FLOOR=1` for a trial run. Read once.
pub(crate) fn on() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ENABLED || *ENV.get_or_init(|| std::env::var("BAGEO_ERRAND_VOICE_FLOOR").is_ok_and(|v| v == "1"))
}

static TAKEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The owner took the call on serial themselves: the AI has stopped, the line is still up.
pub(crate) fn took_over(serial: &str) {
    if on() {
        TAKEN.lock().unwrap_or_else(|p| p.into_inner()).push(serial.to_string());
    }
}

pub(crate) fn taken(serial: &str) -> bool {
    TAKEN.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|s| s == serial)
}

/// A new call begins on serial.
pub(crate) fn forget(serial: &str) {
    TAKEN.lock().unwrap_or_else(|p| p.into_inner()).retain(|s| s != serial);
}

/// Somebody named money, a deposit or a charge in `text` ([`super::as_asked::costs`]).
pub(crate) fn names_cost(text: &str) -> bool {
    super::as_asked::costs(text)
}

/// What the program made of an offer handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Just what the owner sent the call for.
    AsAsked,
    /// Within what the owner allowed beforehand.
    Allowed,
    /// The owner has to say yes to it.
    AskOwner,
    /// Not clear, not allowed, too long for a card, or of an older state.
    Unsettled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Yes,
    No,
    /// Words that are neither, or an answer about something else.
    Other,
    /// No answer came in time, or it could not be delivered.
    Expired,
}

/// What may go out to the other side now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Nothing of theirs waits for a yes: the AI speaks as it does.
    Free,
    /// The owner is being asked about it, and the question reached them.
    Asking,
    /// Something of theirs has no yes, and nobody is being asked.
    Open,
    /// The owner said no to it.
    Refused,
    /// The call is over or the owner took it: the AI says nothing more.
    Ended,
}

/// The owner's number on the other side's desk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phone {
    NotGiven,
    /// Cut off before all of it was out: said again, whole.
    Cut,
    /// All of it went out and they did not say it back: done, with a note.
    Given,
    Matched,
    /// They said back another number: put right once.
    Differs,
    /// Said again whole after that, and not said back since.
    Corrected,
    /// Another number again after it was put right: not done.
    Wrong,
}

impl Phone {
    /// The number counts as passed on. For whoever writes the result.
    #[allow(dead_code)]
    pub(crate) fn done(self) -> bool {
        matches!(self, Phone::Given | Phone::Matched | Phone::Corrected)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Words of theirs that may carry a price, a condition or another time.
    /// `numbers`: those nobody had said before; `money`: the amounts named as money,
    /// each with its readings; `more`: they add a charge to what was said; `asked`: read
    /// out of what the model asks the owner, not out of their words as they came.
    /// `soft`: no number and no word for money in them, only a word that may go with a
    /// charge, a condition or another time ("how will you pay?").
    Terms { turn: u64, numbers: Vec<i128>, money: Vec<Vec<i128>>, more: bool, asked: bool, soft: bool },
    Offer { turn: u64, id: String, numbers: Vec<i128>, verdict: Verdict },
    /// A question reached the owner; `offer`: the one its card shows.
    Asked { offer: Option<String> },
    /// `yes`: the amounts their words say yes to by name; `named`: every number in them.
    Answer { offer: Option<String>, reply: Reply, yes: Vec<i128>, named: Vec<i128> },
    /// The owner typed something on the call that is no answer to a card. `no`: a plain no.
    OwnerSaid { no: bool, yes: Vec<i128>, named: Vec<i128> },
    /// A reply of the AI's went out as it came.
    Flowed,
    /// A reply of the AI's went out while something waited for a yes: checked first.
    Said,
    /// A reply of the AI's was not heard by the other side.
    Kept,
    PhoneSaid { whole: bool },
    PhoneBack { same: bool },
    Reconnected,
    TakenOver,
    Ended,
}

#[derive(Default)]
pub(crate) struct Consent {
    events: Vec<Event>,
}

impl Consent {
    /// Everything in order, for whoever writes the result.
    #[allow(dead_code)]
    pub(crate) fn events(&self) -> &[Event] {
        &self.events
    }

    /// Changes whenever they say something new or an offer is handed over:
    /// what was made ready for the state before is not played after it.
    pub(crate) fn version(&self) -> usize {
        self.events.iter().filter(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. } | Event::Answer { .. } | Event::OwnerSaid { .. } | Event::TakenOver | Event::Ended)).count()
    }

    pub(crate) fn terms(&mut self, turn: u64, numbers: Vec<i128>, money: Vec<Vec<i128>>, more: bool, asked: bool) {
        self.events.push(Event::Terms { turn, numbers, money, more, asked, soft: false });
    }

    /// Words of theirs with no number and no money in them that may still go with a
    /// charge, a condition or another time.
    pub(crate) fn soft_terms(&mut self, turn: u64) {
        self.events.push(Event::Terms { turn, numbers: Vec::new(), money: Vec::new(), more: false, asked: false, soft: true });
    }

    pub(crate) fn offer(&mut self, turn: u64, id: &str, numbers: Vec<i128>, verdict: Verdict) {
        self.events.push(Event::Offer { turn, id: id.to_string(), numbers, verdict });
    }

    /// Only once the question has reached the owner.
    #[cfg(test)]
    pub(crate) fn asked(&mut self, offer: Option<&str>) {
        self.events.push(Event::Asked { offer: offer.map(str::to_string) });
    }

    /// A later answer to the same offer replaces the one before: a yes taken
    /// back is no yes.
    pub(crate) fn answer(&mut self, offer: Option<&str>, reply: Reply) {
        if !self.over() {
            self.events.push(Event::Answer { offer: offer.map(str::to_string), reply, yes: Vec::new(), named: Vec::new() });
        }
    }

    /// The owner answered in their own `words`: to the card of `offer` as `reply` reads
    /// them, or to a question about something else (None: a plain no in them is a no).
    pub(crate) fn owner_answered(&mut self, offer: Option<&str>, reply: Option<Reply>, words: &str) {
        if self.over() {
            return;
        }
        let plain = || match crate::agreed::reply_to_offer(words, None, Some(crate::locale::notify_lang())) {
            _ if crate::agreed::says_no_outright(words) => Reply::No,
            crate::agreed::OfferReply::Yes => Reply::Yes,
            _ => Reply::Other,
        };
        let reply = reply.unwrap_or_else(plain);
        self.events.push(Event::Answer { offer: offer.map(str::to_string), reply, yes: super::unagreed::prices_agreed(words), named: super::universal::numbers_in(words) });
    }

    /// The owner typed `words` on the call. A plain no takes back a yes given before;
    /// an amount they say yes to by name, or a number of theirs they name, is theirs.
    pub(crate) fn owner_said(&mut self, words: &str) {
        if !self.over() {
            self.events.push(Event::OwnerSaid { no: crate::agreed::says_no_outright(words), yes: super::unagreed::prices_agreed(words), named: super::universal::numbers_in(words) });
        }
    }

    /// Every number the owner has said on this call: theirs to pass on.
    pub(crate) fn owner_numbers(&self) -> Vec<i128> {
        self.events.iter().flat_map(|e| match e {
            Event::Answer { named, .. } | Event::OwnerSaid { named, .. } => named.clone(),
            _ => Vec::new(),
        }).collect()
    }

    /// The owner has said something since they last named or offered anything.
    pub(crate) fn owner_has_answered(&self) -> bool {
        let from = self.events.iter().rposition(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. })).map_or(0, |i| i + 1);
        self.events[from..].iter().any(|e| matches!(e, Event::Answer { reply: Reply::Yes | Reply::No | Reply::Other, .. } | Event::OwnerSaid { .. }))
    }

    /// A question has reached the owner: the card of the last offer when that one
    /// waits for them and has no answer, else a question about something else.
    pub(crate) fn delivered(&mut self) {
        let offer = self.last_offer().filter(|(at, _, id, _, verdict)| {
            *verdict == Verdict::AskOwner && !self.events[*at..].iter().any(|e| matches!(e, Event::Answer { offer, reply: Reply::Yes | Reply::No, .. } if offer.as_deref() == Some(*id)))
        });
        let offer = offer.map(|(_, _, id, _, _)| id.to_string());
        self.events.push(Event::Asked { offer });
    }

    /// The owner took the call themselves: what is agreed from here on is theirs,
    /// and the AI says nothing more.
    pub(crate) fn taken_over(&mut self) {
        if !self.over() {
            self.events.push(Event::TakenOver);
        }
    }

    pub(crate) fn note(&mut self, event: Event) {
        self.events.push(event);
    }

    fn over(&self) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Ended | Event::TakenOver))
    }

    /// The last offer handed over, and where.
    fn last_offer(&self) -> Option<(usize, u64, &str, &[i128], Verdict)> {
        self.events.iter().enumerate().rev().find_map(|(i, e)| match e {
            Event::Offer { turn, id, numbers, verdict } => Some((i, *turn, id.as_str(), numbers.as_slice(), *verdict)),
            _ => None,
        })
    }

    /// Words of theirs no offer handed over accounts for: the last of them.
    fn open_terms(&self) -> Option<usize> {
        let last = self.last_offer().map(|(at, _, _, handed, _)| (at, handed));
        self.events.iter().enumerate().rev().find_map(|(i, e)| {
            let Event::Terms { numbers, money, more, asked: own, soft, .. } = e else { return None };
            // An offer handed over after them accounts for them, unless they named money
            // and none of it is in the offer: "18" of theirs is not in an offer of 15.
            let handed_later = self.events[i..].iter().any(|o| matches!(o, Event::Offer { numbers: handed, .. } if money.is_empty() || money.iter().any(|m| m.iter().any(|n| handed.contains(n)))));
            // After the last offer: its own amounts said again, or their late end in
            // the captions, and no charge on top. Anything else is new.
            let said_again = last.is_some_and(|(at, handed)| i > at && !more && !numbers.is_empty() && numbers.iter().all(|n| handed.contains(n)));
            // The owner's own words after them: a number of theirs named and no plain no
            // (money: below). With no number in them at all:
            // an answer to a question put to the owner after them, when they named no
            // money in words either (one about the colour is no answer to a price said
            // in words; "card" is one to "how will you pay?").
            let asked = |upto: usize| self.events[i..upto].iter().any(|a| matches!(a, Event::Asked { offer: None })) && (*own || *soft || self.events[i..upto].iter().any(|a| matches!(a, Event::Terms { asked: true, .. })));
            let by_owner = self.events.iter().enumerate().skip(i + 1).any(|(j, a)| {
                let (general, no, plain_yes, named) = match a {
                    Event::Answer { offer, reply, named, .. } => (offer.is_none(), matches!(reply, Reply::No | Reply::Expired), *reply == Reply::Yes, named),
                    Event::OwnerSaid { no, named, .. } => (false, *no, false, named),
                    _ => return false,
                };
                if no || !money.is_empty() {
                    false
                } else if !numbers.is_empty() {
                    // A number the model's own question showed them: a plain yes to that
                    // question will do as well.
                    numbers.iter().any(|n| named.contains(n)) || (*own && general && plain_yes && asked(j))
                } else {
                    general && asked(j)
                }
            });
            // Money: the owner's yes to that amount by name, whenever they gave it.
            let agreed = !money.is_empty()
                && money.iter().all(|m| {
                    self.events.iter().any(|a| match a {
                        Event::Answer { reply, yes, .. } => !matches!(reply, Reply::No | Reply::Expired) && m.iter().any(|n| yes.contains(n)),
                        Event::OwnerSaid { no, yes, .. } => !no && m.iter().any(|n| yes.contains(n)),
                        _ => false,
                    })
                });
            (!(handed_later || said_again || by_owner || agreed)).then_some(i)
        })
    }

    pub(crate) fn standing(&self) -> Standing {
        if self.over() {
            return Standing::Ended;
        }
        let asked_after = |at: usize, of: Option<&str>| {
            let mut waiting = false;
            for e in &self.events[at..] {
                match e {
                    Event::Asked { offer } if of.is_none() || offer.as_deref() == of => waiting = true,
                    Event::Answer { offer, .. } if of.is_none() || offer.as_deref() == of => waiting = false,
                    Event::OwnerSaid { .. } if of.is_none() => waiting = false,
                    _ => {}
                }
            }
            waiting
        };
        if let Some(at) = self.open_terms() {
            return if asked_after(at, None) { Standing::Asking } else { Standing::Open };
        }
        let Some((at, _, id, _, verdict)) = self.last_offer() else { return Standing::Free };
        if matches!(verdict, Verdict::AsAsked | Verdict::Allowed) {
            return Standing::Free;
        }
        let last = self.events[at..].iter().enumerate().rev().find_map(|(i, e)| match e {
            Event::Answer { offer, reply, .. } if offer.as_deref() == Some(id) => Some((at + i, *reply)),
            _ => None,
        });
        match last {
            Some((_, Reply::No)) => Standing::Refused,
            Some((i, Reply::Yes)) if !self.events[i..].iter().any(|e| matches!(e, Event::OwnerSaid { no: true, .. })) => Standing::Free,
            _ if asked_after(at, Some(id)) => Standing::Asking,
            _ => Standing::Open,
        }
    }

    /// Replies of the AI's, heard or not, since anybody was last asked or answered: what
    /// they named in between changes nothing about nobody having been asked.
    pub(crate) fn unasked_replies(&self) -> usize {
        let from = self.events.iter().rposition(|e| matches!(e, Event::Offer { .. } | Event::Answer { .. } | Event::Asked { .. } | Event::OwnerSaid { .. })).map_or(0, |i| i + 1);
        self.events[from..].iter().filter(|e| matches!(e, Event::Kept | Event::Said)).count()
    }

    /// Replies kept back since the state last changed.
    pub(crate) fn kept_since_change(&self) -> usize {
        let from = self.events.iter().rposition(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. } | Event::Answer { .. } | Event::Asked { .. } | Event::OwnerSaid { .. })).map_or(0, |i| i + 1);
        self.events[from..].iter().filter(|e| matches!(e, Event::Kept)).count()
    }

    pub(crate) fn phone(&self) -> Phone {
        let mut state = Phone::NotGiven;
        for e in &self.events {
            state = match (e, state) {
                (Event::PhoneSaid { .. }, Phone::Wrong) => Phone::Wrong,
                (Event::PhoneSaid { whole: true }, Phone::Differs | Phone::Corrected) => Phone::Corrected,
                (Event::PhoneSaid { whole: true }, _) => Phone::Given,
                (Event::PhoneSaid { whole: false }, Phone::NotGiven | Phone::Cut) => Phone::Cut,
                (Event::PhoneBack { same: true }, _) => Phone::Matched,
                (Event::PhoneBack { same: false }, Phone::Corrected | Phone::Wrong) => Phone::Wrong,
                (Event::PhoneBack { same: false }, _) => Phone::Differs,
                (_, s) => s,
            };
        }
        state
    }
}

#[cfg(test)]
mod tests;
