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
    #[cfg(test)]
    {
        if ON_HERE.with(|on| on.get()) {
            return true;
        }
    }
    // The simple errand has it on: what nobody can say yes to does not go out.
    ENABLED || super::simple::on() || *ENV.get_or_init(|| std::env::var("BAGEO_ERRAND_VOICE_FLOOR").is_ok_and(|v| v == "1"))
}

#[cfg(test)]
thread_local! {
    /// On for the test on this thread.
    pub(crate) static ON_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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

/// The numbers in the owner's own `words` to an offer's card leave nothing of it open:
/// every one of them is on the `card` or in what they asked for from the start (`task`;
/// empty when the offer is for another time than that), every one of the card's `prices`
/// is named, and so is a price or one of the `hours` it is for. Whether the words are a
/// yes at all is the caller's to tell. `no`: they begin as a no ("No. Tomorrow at three,
/// 600 at most" to a card of 600 for that hour): then price and hour both have to be in
/// them, and the time must be the one asked for. "600 is too much" names no hour and
/// stays a no.
pub(crate) fn within(words: &str, card: &[i128], task: &[i128], prices: &[Vec<i128>], hours: &[i128], no: bool) -> bool {
    // A bare one is a word as often as a number ("one moment").
    let named: Vec<i128> = super::universal::numbers_in(words).into_iter().filter(|n| *n != super::universal::MILLI).collect();
    let hour = named.iter().any(|n| hours.contains(n));
    !named.is_empty()
        && !words.contains(['?', '？', '؟'])
        && named.iter().all(|n| card.contains(n) || task.contains(n))
        && prices.iter().all(|p| p.iter().any(|n| named.contains(n)))
        && if no { hour && !prices.is_empty() && !task.is_empty() } else { hour || !prices.is_empty() }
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
    /// A question reached the owner; `offer`: the one its card shows. `shows`: the numbers
    /// in it; `theirs`: it is the other side's own words as the program heard them, with a
    /// yes and a no to press.
    Asked { offer: Option<String>, shows: Vec<i128>, theirs: bool },
    /// `yes`: the amounts their words say yes to by name; `named`: every number in them;
    /// `kept`: those of them their words leave standing ([`super::offer_reply::numbers_kept`]:
    /// "520 is too much" names 520 and keeps nothing).
    Answer { offer: Option<String>, reply: Reply, yes: Vec<i128>, named: Vec<i128>, kept: Vec<i128> },
    /// The owner typed something on the call that is no answer to a card. `no`: a plain no.
    OwnerSaid { no: bool, yes: Vec<i128>, named: Vec<i128>, kept: Vec<i128> },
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
    /// The cards with the other side's own words, by the question each went out as, and how
    /// much was on record when it did: what they have named or offered since is not on it.
    cards: Vec<(String, usize)>,
}

/// What the model is told when the owner pressed the yes, or the no, of a card that showed
/// them the other side's own words.
pub(crate) const THEIRS_YES: &str = "The person you call for was shown what the other side said, in their own words, and said yes to it: you may accept just that now, once, and tell them so; nobody is being asked any more. Nothing else is agreed: when they add to it or change it, hand that to check_proposal before you answer it.";
pub(crate) const THEIRS_NO: &str = "The person you call for was shown what the other side said, in their own words, and said no to it: decline it politely and accept nothing in its place.";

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

    /// Only once the question has reached the owner: one that shows what they named.
    #[cfg(test)]
    pub(crate) fn asked(&mut self, offer: Option<&str>) {
        self.events.push(Event::Asked { offer: offer.map(str::to_string), shows: Vec::new(), theirs: true });
    }

    /// A later answer to the same offer replaces the one before: a yes taken
    /// back is no yes.
    pub(crate) fn answer(&mut self, offer: Option<&str>, reply: Reply) {
        if !self.over() {
            self.events.push(Event::Answer { offer: offer.map(str::to_string), reply, yes: Vec::new(), named: Vec::new(), kept: Vec::new() });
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
        self.events.push(Event::Answer { offer: offer.map(str::to_string), reply, yes: super::unagreed::prices_agreed(words), named: super::universal::numbers_in(words), kept: super::offer_reply::numbers_kept(words) });
    }

    /// The owner typed `words` on the call. A plain no takes back a yes given before;
    /// an amount they say yes to by name, or a number of theirs they name, is theirs.
    pub(crate) fn owner_said(&mut self, words: &str) {
        // The simple errand: what they type on the call is a yes to nothing.
        if !self.over() && !super::simple::on() {
            self.events.push(Event::OwnerSaid { no: crate::agreed::says_no_outright(words), yes: super::unagreed::prices_agreed(words), named: super::universal::numbers_in(words), kept: super::offer_reply::numbers_kept(words) });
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

    /// The owner's last words left numbers of theirs with no yes, and were no no: those
    /// numbers, and whether the words name none of them ("fish instead is fine" to a
    /// question that showed the swap and the price).
    pub(crate) fn left_open(&self) -> Option<(Vec<i128>, bool)> {
        let at = self.open_terms()?;
        let Event::Terms { numbers, money, .. } = &self.events[at] else { return None };
        let theirs: Vec<i128> = numbers.iter().chain(money.iter().flatten()).copied().collect();
        let (no, named) = self.events[at..].iter().rev().find_map(|e| match e {
            Event::Answer { reply, named, .. } => Some((matches!(reply, Reply::No | Reply::Expired), named)),
            Event::OwnerSaid { no, named, .. } => Some((*no, named)),
            _ => None,
        })?;
        (!no && !theirs.is_empty()).then(|| (theirs.clone(), !theirs.iter().any(|n| named.contains(n))))
    }

    /// A question has reached the owner: the card of the last offer when that one
    /// waits for them and has no answer, else a question about something else. `shows`:
    /// the numbers in it; `theirs`: the program put the other side's own words to them.
    pub(crate) fn delivered(&mut self, shows: Vec<i128>, theirs: bool) {
        let offer = self.last_offer().filter(|(at, _, id, _, verdict)| {
            !theirs && *verdict == Verdict::AskOwner && !self.events[*at..].iter().any(|e| matches!(e, Event::Answer { offer, reply: Reply::Yes | Reply::No, .. } if offer.as_deref() == Some(*id)))
        });
        let offer = offer.map(|(_, _, id, _, _)| id.to_string());
        self.events.push(Event::Asked { offer, shows, theirs });
    }

    /// The owner answered the card that showed them the other side's own words. `pressed`:
    /// the yes or the no of it; else their own `words`, where a plain yes is one to all it
    /// showed and anything else counts as words to any question do.
    pub(crate) fn theirs_answered(&mut self, pressed: Option<bool>, words: &str) {
        if self.over() {
            return;
        }
        let shown = self.events.iter().rev().find_map(|e| match e {
            Event::Asked { shows, theirs: true, .. } => Some(shows.clone()),
            _ => None,
        });
        // A number of the card said back with anything but a yes to it ("fine, but 600 is too
        // much") is no yes to what it showed: their words count as words to any question do.
        let stands = || shown.as_ref().is_none_or(|s| super::offer_reply::price_stands(words, &s.iter().map(|n| vec![*n]).collect::<Vec<_>>(), None, false));
        let yes = pressed.or_else(|| match crate::agreed::reply_to_offer(words, None, Some(crate::locale::notify_lang())) {
            _ if crate::agreed::says_no_outright(words) => Some(false),
            crate::agreed::OfferReply::Yes if !stands() => None,
            crate::agreed::OfferReply::Yes => Some(true),
            crate::agreed::OfferReply::No => Some(false),
            _ => None,
        });
        match (yes, shown) {
            (Some(true), Some(shown)) => self.events.push(Event::Answer { offer: None, reply: Reply::Yes, yes: shown.clone(), named: shown.clone(), kept: shown }),
            (Some(false), _) => self.events.push(Event::Answer { offer: None, reply: Reply::No, yes: Vec::new(), named: Vec::new(), kept: Vec::new() }),
            _ => {
                self.owner_answered(None, None, words);
                // The yes of the card pressed, and nothing on record of the card having reached
                // them (a chat took it at once): it did. The numbers its choice names are kept
                // as they are named.
                if let (Some(true), Some(Event::Answer { named, kept, .. })) = (pressed, self.events.last_mut()) {
                    kept.clone_from(named);
                }
            }
        }
    }

    /// The program's card with the other side's own words goes out as the question `qid`:
    /// what is on record from here on came after it.
    pub(crate) fn card_sent(&mut self, qid: &str) {
        self.cards.push((qid.to_string(), self.events.len()));
    }

    /// They have named and offered nothing since the card that went out as `qid` did.
    pub(crate) fn nothing_since(&self, qid: &str) -> bool {
        let sent = self.cards.iter().rfind(|(id, _)| id == qid).map(|(_, at)| (*at).min(self.events.len()));
        sent.is_some_and(|at| !self.events[at..].iter().any(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. })))
    }

    /// The owner answered the question `qid`, which another one had taken the place of on
    /// the call before they did. `theirs`: it was the other side's own words, put to them by
    /// the program, with a yes (`pressed`) and a no. Where they have named or offered nothing
    /// since that card went out, what it showed is what is still open, and the yes or the no
    /// pressed on it is one to it ([`Self::theirs_answered`]), whatever the owner has answered
    /// to other questions in between (cross-en-02: the model's own question took the card's
    /// place a second later, the owner pressed the card's yes and answered the question, and
    /// the yes was on record as words that agree to nothing: the AI was kept back to the
    /// end). Their own words to it count so only where they have said nothing else since.
    /// Else the owner has spoken, and it is a yes to nothing: the question that took its
    /// place has its own answer to come. Some: the yes (true) or the no that counts.
    pub(crate) fn replaced_answered(&mut self, qid: &str, theirs: bool, pressed: Option<bool>, words: &str) -> Option<bool> {
        if self.over() {
            return None;
        }
        let sent = self.cards.iter().rfind(|(id, _)| id == qid).map(|(_, at)| (*at).min(self.events.len()));
        let from = sent.or_else(|| self.events.iter().rposition(|e| matches!(e, Event::Asked { theirs: true, .. })));
        let since = from.map(|i| &self.events[i..]);
        let news = since.is_some_and(|s| s.iter().any(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. })));
        let spoken = since.is_some_and(|s| s.iter().any(|e| matches!(e, Event::Answer { .. } | Event::OwnerSaid { .. })));
        if theirs && since.is_some() && !news && (pressed.is_some() || !spoken) {
            self.theirs_answered(pressed, words);
            pressed
        } else {
            self.events.push(Event::OwnerSaid { no: false, yes: Vec::new(), named: Vec::new(), kept: Vec::new() });
            None
        }
    }

    /// The owner said in their own `words` what they want of the offer `id`, and nothing in
    /// them is other than what its card and the errand say ([`within`]): a yes on just
    /// those conditions.
    pub(crate) fn agreed_within(&mut self, id: &str, words: &str) {
        if !self.over() {
            let named = super::universal::numbers_in(words);
            self.events.push(Event::Answer { offer: Some(id.to_string()), reply: Reply::Yes, yes: named.clone(), named: named.clone(), kept: named });
        }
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
            let asked = |upto: usize| self.events[i..upto].iter().any(|a| matches!(a, Event::Asked { offer: None, .. })) && (*own || *soft || self.events[i..upto].iter().any(|a| matches!(a, Event::Terms { asked: true, .. })));
            // Their own words were put to the owner after them, with a yes to press.
            let shown = |upto: usize| self.events[i..upto].iter().any(|a| matches!(a, Event::Asked { theirs: true, .. }));
            // A number of theirs counts as named by the owner only where their words leave it
            // standing ("520 is too much" does not), and one that may be money with no word
            // saying so ("five boxes, 520") has to be among those, whichever of their answers
            // keeps it: a yes to the hour is none to the price said beside it.
            let keeps = |n: &i128| {
                self.events.iter().skip(i + 1).any(|a| match a {
                    Event::Answer { reply, kept, .. } => !matches!(reply, Reply::No | Reply::Expired) && kept.contains(n),
                    Event::OwnerSaid { no, kept, .. } => !no && kept.contains(n),
                    _ => false,
                })
            };
            let priced_kept = numbers.iter().all(|n| !super::offer_reply::may_be_money(*n) || keeps(n));
            let by_owner = self.events.iter().enumerate().skip(i + 1).any(|(j, a)| {
                let (general, no, plain_yes, named) = match a {
                    Event::Answer { offer, reply, kept, .. } => (offer.is_none(), matches!(reply, Reply::No | Reply::Expired), *reply == Reply::Yes, kept),
                    Event::OwnerSaid { no, kept, .. } => (false, *no, false, kept),
                    _ => return false,
                };
                if no || !money.is_empty() {
                    false
                } else if !numbers.is_empty() {
                    // A number the model's own question showed them: a plain yes to that
                    // question will do as well.
                    (priced_kept && numbers.iter().any(|n| named.contains(n))) || (*own && general && plain_yes && asked(j))
                } else {
                    general && (asked(j) || (plain_yes && shown(j)))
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
        // What they named with a number is with the owner only when the question shows one
        // of those numbers, or is their own words put to them: one about the dog's breed
        // asks nobody about the price.
        let asked_after = |at: usize, of: Option<&str>| {
            let named: &[i128] = match &self.events[at] {
                Event::Terms { numbers, .. } if of.is_none() => numbers,
                _ => &[],
            };
            let mut waiting = false;
            for e in &self.events[at..] {
                match e {
                    Event::Asked { offer, shows, theirs } if of.is_none() || offer.as_deref() == of => waiting |= *theirs || named.is_empty() || named.iter().any(|n| shows.contains(n)),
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

    /// A question with the numbers `shows` in it puts what they named last, and nobody has
    /// said yes to, before the owner: it has one of its numbers, or they named none.
    pub(crate) fn shows_open(&self, shows: &[i128]) -> bool {
        match self.open_terms().map(|at| &self.events[at]) {
            Some(Event::Terms { numbers, .. }) => numbers.is_empty() || numbers.iter().any(|n| shows.contains(n)),
            _ => false,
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

    /// Replies that went out, checked, since the state last changed: a question reaching
    /// the owner is no change to what the other side has been told.
    pub(crate) fn said_since_change(&self) -> usize {
        let from = self.events.iter().rposition(|e| matches!(e, Event::Terms { .. } | Event::Offer { .. } | Event::Answer { .. } | Event::OwnerSaid { .. })).map_or(0, |i| i + 1);
        self.events[from..].iter().filter(|e| matches!(e, Event::Said)).count()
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

/// What the record comes to once the call is over, for whoever writes the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Nothing of theirs ever needed the owner's yes.
    Free,
    /// All that needed it has it, and none of it was taken back.
    Yes,
    /// The owner said no to what they named or offered last.
    No,
    /// Something of theirs has no yes.
    Open,
    /// The owner answered a card in words that are neither a yes nor a no, and no yes has
    /// come since: asked, and not agreed.
    Unsettled,
}

/// Only reads, for whoever writes the result: nothing here changes the record.
impl Consent {
    /// [`Leave`], as [`Self::standing`] reads the record, whoever ended the call.
    pub(crate) fn leave(&self) -> Leave {
        if let Some(at) = self.open_terms() {
            let last = self.events[at..].iter().rev().find_map(|e| match e {
                Event::Answer { reply, .. } => Some(*reply == Reply::No),
                Event::OwnerSaid { no, .. } => Some(*no),
                _ => None,
            });
            return match last {
                Some(true) => Leave::No,
                _ if self.last_to_a_card().1 => Leave::Unsettled,
                _ => Leave::Open,
            };
        }
        let needed = self.events.iter().any(|e| matches!(e, Event::Terms { .. } | Event::Offer { verdict: Verdict::AskOwner | Verdict::Unsettled, .. }));
        // A yes given "whenever" closes what they named; for the result a no after it takes it
        // back, and words to a card that are neither a yes nor a no leave it open.
        let (no, unsettled) = self.last_to_a_card();
        let free = if no {
            Leave::No
        } else if unsettled {
            Leave::Unsettled
        } else if needed {
            Leave::Yes
        } else {
            Leave::Free
        };
        let Some((at, _, id, _, verdict)) = self.last_offer() else { return free };
        if matches!(verdict, Verdict::AsAsked | Verdict::Allowed) {
            return free;
        }
        let last = self.events[at..].iter().enumerate().rev().find_map(|(i, e)| match e {
            Event::Answer { offer, reply, .. } if offer.as_deref() == Some(id) => Some((at + i, *reply)),
            _ => None,
        });
        match last {
            Some((_, Reply::No)) => Leave::No,
            Some((i, Reply::Yes)) if !unsettled && !self.events[i..].iter().any(|e| matches!(e, Event::OwnerSaid { no: true, .. })) => Leave::Yes,
            _ if unsettled => Leave::Unsettled,
            _ => Leave::Open,
        }
    }

    /// The owner's last word to a card, or typed on the call, is a no; and (second) their
    /// last word to a card was neither a yes nor a no ("three is fine, but 600 is too much",
    /// "no. I want the day after tomorrow at four"): no yes and no refusal, until a yes
    /// comes after it. Their no to a question that is no card ("is anybody allergic?") is
    /// none to what was offered; and words of theirs after a no that say yes to an amount,
    /// or name a number of the card they had said no to, are no plain no any more ("no.
    /// Fish instead, 520 at most").
    fn last_to_a_card(&self) -> (bool, bool) {
        let (mut card, mut no, mut unsettled) = (false, false, false);
        let mut on_card: &[i128] = &[];
        for e in &self.events {
            match e {
                Event::Asked { offer, shows, theirs } => {
                    card = *theirs || offer.is_some();
                    if card {
                        on_card = shows;
                    }
                }
                Event::Answer { offer, reply, .. } if card || offer.is_some() => {
                    no = *reply == Reply::No;
                    unsettled = *reply == Reply::Other;
                }
                Event::OwnerSaid { no: true, .. } => no = true,
                Event::Answer { yes, named, .. } | Event::OwnerSaid { yes, named, .. } if !yes.is_empty() || named.iter().any(|n| on_card.contains(n)) => no = false,
                _ => {}
            }
        }
        (no, unsettled)
    }

    /// The amounts the owner said yes to by name and has not taken back: a no to the same
    /// offer, or a plain no typed after them, takes them back. Words to a card that are
    /// neither a yes nor a no say yes to none of its amounts.
    pub(crate) fn yes_amounts(&self) -> Vec<i128> {
        let mut said: Vec<(&Option<String>, &Vec<i128>)> = Vec::new();
        let mut card = false;
        for e in &self.events {
            match e {
                Event::Asked { offer, theirs, .. } => card = *theirs || offer.is_some(),
                Event::Answer { offer, reply: Reply::No | Reply::Expired, .. } => said.retain(|(of, _)| *of != offer),
                // To a card only a yes is one: words that are neither say yes to nothing on it.
                Event::Answer { offer, reply: Reply::Other, .. } if card || offer.is_some() => {}
                Event::Answer { offer, yes, .. } => said.push((offer, yes)),
                Event::OwnerSaid { no: true, .. } => said.clear(),
                Event::OwnerSaid { yes, .. } => said.push((&None, yes)),
                _ => {}
            }
        }
        said.into_iter().flat_map(|(_, yes)| yes.iter().copied()).collect()
    }

    /// For the card that puts the other side's own words to the owner: the amounts of
    /// theirs named as money that have no yes (each with its readings), their other numbers
    /// that have none, and the numbers the owner has said yes to.
    pub(crate) fn for_card(&self) -> (Vec<Vec<i128>>, Vec<i128>, Vec<i128>) {
        let (money, numbers) = match self.open_terms().map(|at| &self.events[at]) {
            Some(Event::Terms { numbers, money, .. }) => (money.clone(), numbers.clone()),
            _ => (Vec::new(), Vec::new()),
        };
        let agreed = self.events.iter().flat_map(|e| match e {
            Event::Answer { reply: Reply::Yes, yes, kept, .. } => yes.iter().chain(kept).copied().collect(),
            _ => Vec::new(),
        });
        (money, numbers, agreed.collect())
    }

    /// Every number a question that reached the owner showed them.
    pub(crate) fn shown(&self) -> Vec<i128> {
        self.events.iter().flat_map(|e| match e {
            Event::Asked { shows, .. } => shows.clone(),
            _ => Vec::new(),
        }).collect()
    }

    /// The same record, for whoever reads it after the call's own is gone.
    pub(crate) fn copy(&self) -> Consent {
        Consent { events: self.events.clone(), cards: self.cards.clone() }
    }
}

#[cfg(test)]
mod tests;
