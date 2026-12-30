// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A reply that has begun wrongly is stopped and asked for again.
//!
//! The caller's words come in with the first audio of the reply to them: by
//! then the model has chosen its language, and the note on a change of language
//! ([`super::LangNoteState`]) reached it one reply late. Of 86 changes of
//! language on simulated calls the model had begun in the old one in about half.
//! So the turn that moves the call has the reply's first words read
//! ([`reply_in`]): in the old language, what is queued is not played, the rest is
//! dropped and the reply is asked for in the new one. The server ends a reply
//! within 20 ms of such a note and the next begins 0.4 s later (measured for
//! [`super::offer_hold`]); a reply already in the caller's language goes out as it
//! comes, with no wait.
//!
//! The same for a sales or scam caller who says goodbye before the AI has said
//! anything as the one who keeps them talking: the first line of that ("wait,
//! don't hang up") is replaced by a short goodbye. And for a phone number heard
//! or read out a digit or two off the one they call from ([`crate::said_number`]):
//! the reply is asked for with the right digits.
//!
//! Until the reply asked for begins, the call waits for it ([`ReplyRedo::awaited`]):
//! no new session (it would open with nothing asked of it, and the caller heard
//! "are you still there?" 15 s later), and the end of the stopped reply is no end
//! of a turn. With no sound of it after [`AGAIN_AFTER`] it is asked for once more.

use std::time::Duration;

use tokio::time::Instant;

use crate::lang_lock::Spoken;
use crate::locale::Lang;

/// Replies asked for again in another language, per call: a caller who mixes two
/// languages is not cut off at every turn.
const LANGUAGE_REDOS_MAX: u32 = 2;

/// Letters of the reply after which its language is let be.
const WATCH_LETTERS: usize = 60;

/// How long after a leaving caller's words the reply to them is waited for.
const REPLY_WAIT: Duration = Duration::from_millis(700);

/// A stopped reply goes on coming no longer than this.
const DROP_MAX: Duration = Duration::from_secs(1);

/// The end of a stopped reply (its `turnComplete` after `interrupted`) may
/// follow this much later.
const END_MAX: Duration = Duration::from_secs(3);

/// The reply asked for has not begun by then: it is asked for once more.
const AGAIN_AFTER: Duration = Duration::from_secs(2);

/// Less than this of a stopped reply heard: its words leave the record.
pub(super) const HARDLY_HEARD_MS: u64 = 500;

/// Why a reply is asked for again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Redo {
    /// It began in another language than the caller has just moved the call to.
    Language(Spoken),
    /// The caller is leaving and was never kept: a short goodbye.
    LetGo,
    /// The caller's number is to be read out right ([`ReplyRedo::fix`]).
    Number,
}

#[derive(Debug, Clone, Copy)]
enum Dropping {
    Coming(Instant),
    Ending(Instant),
}

#[derive(Debug, Default)]
pub(super) struct ReplyRedo {
    /// The call has just moved: from, to.
    watch: Option<(Spoken, Spoken)>,
    /// The caller is leaving since then: the next reply is not to hold them.
    leaving: Option<Instant>,
    due: Option<Redo>,
    dropping: Option<Dropping>,
    /// Asked for then, and not begun yet.
    told: Option<(Instant, Redo)>,
    /// It was asked for twice.
    again: bool,
    /// The note on the caller's number, until the reply it is for begins.
    fix: Option<String>,
    languages: u32,
}

impl ReplyRedo {
    /// The caller's turn moved the call; the reply to it has just begun.
    pub(super) fn moved(&mut self, from: Spoken, to: Spoken) {
        self.watch = (self.languages < LANGUAGE_REDOS_MAX).then_some((from, to));
    }

    /// The reply under way is over, or another begins: nothing is watched.
    pub(super) fn turn_over(&mut self) {
        self.watch = None;
    }

    /// A reply is under way, `said` so far: whether it is to be stopped.
    pub(super) fn reply_goes(&mut self, said: &str) {
        if self.leaving.take().is_some() {
            self.due = Some(Redo::LetGo);
            return;
        }
        let Some((from, to)) = self.watch else { return };
        match reply_in(said, from, to) {
            Some(false) => {
                self.watch = None;
                self.languages += 1;
                self.due = Some(Redo::Language(to));
            }
            Some(true) => self.watch = None,
            None => {
                if said.chars().filter(|c| c.is_alphabetic()).count() >= WATCH_LETTERS {
                    self.watch = None;
                }
            }
        }
    }

    /// Sound of a reply goes out: the one asked for has begun.
    pub(super) fn begun(&mut self) {
        if self.told.is_some() {
            self.forget_told();
        }
    }

    fn forget_told(&mut self) {
        (self.told, self.again, self.fix) = (None, false, None);
    }

    /// The reply under way has the caller's number wrong, or is about to: it is
    /// asked for with `note`. A change of language seen with it takes the note along.
    pub(super) fn number(&mut self, note: String) {
        self.due.get_or_insert(Redo::Number);
        self.fix = Some(note);
    }

    /// The note on the caller's number that goes with what is asked for.
    pub(super) fn fix(&self) -> Option<&str> {
        self.fix.as_deref()
    }

    /// A reply is to be asked for, or was and has not begun.
    pub(super) fn awaited(&self) -> bool {
        self.due.is_some() || self.told.is_some()
    }

    /// The caller is leaving and was never kept talking. Their words come in just
    /// before the reply's first audio: that reply is on its way and is the one to
    /// stop, or with none after [`REPLY_WAIT`] the goodbye is asked for as it is.
    pub(super) fn let_go(&mut self, at: Instant) {
        self.watch = None;
        self.leaving = Some(at);
    }

    /// The reply to be asked for now; `coming`: the wrong one is still being
    /// generated, and the rest of it is dropped; `quiet`: the caller is not talking.
    pub(super) fn take_due(&mut self, coming: bool, quiet: bool, at: Instant) -> Option<Redo> {
        if quiet && self.leaving.is_some_and(|t| at.duration_since(t) >= REPLY_WAIT) {
            self.leaving = None;
            self.due = Some(Redo::LetGo);
        }
        if !quiet {
            // They talk: the model answers that, and the number is looked at again then.
            self.begun();
            if self.due == Some(Redo::Number) {
                (self.due, self.fix) = (None, None);
            }
        }
        let due = match (self.due.take(), self.told) {
            (Some(due), _) => {
                self.again = false;
                due
            }
            (None, Some((since, redo))) if !self.again && at.duration_since(since) >= AGAIN_AFTER => {
                self.again = true;
                redo
            }
            (None, Some((since, _))) if self.again && at.duration_since(since) >= END_MAX => {
                self.forget_told();
                return None;
            }
            _ => return None,
        };
        self.dropping = coming.then_some(Dropping::Coming(at));
        self.told = Some((at, due));
        Some(due)
    }

    /// The reply asked for has not begun: the line is not closed on that quiet.
    pub(super) fn busy(&self, at: Instant) -> bool {
        self.leaving.is_some() || self.due.is_some() || self.told.is_some_and(|(t, _)| at.duration_since(t) < END_MAX)
    }

    /// The note could not be sent: the reply under way is heard after all.
    pub(super) fn not_told(&mut self) {
        self.dropping = None;
        self.forget_told();
    }

    /// A new connection: nothing of the old one is watched or dropped.
    pub(super) fn reconnected(&mut self) {
        *self = ReplyRedo { languages: self.languages, ..ReplyRedo::default() };
    }

    /// A message of the server's belongs to the stopped reply: true, it is not
    /// heard and not handled. The end of that reply is handled as any end.
    pub(super) fn drops(&mut self, speech: bool, generation_complete: bool, turn_complete: bool, interrupted: bool, at: Instant) -> bool {
        let (coming, since) = match self.dropping {
            Some(Dropping::Coming(since)) => (true, since),
            Some(Dropping::Ending(since)) => (false, since),
            None => return false,
        };
        if at.duration_since(since) >= if coming { DROP_MAX } else { END_MAX } {
            self.dropping = None;
            return false;
        }
        if turn_complete {
            self.dropping = None;
            return false;
        }
        if interrupted || generation_complete {
            self.dropping = Some(Dropping::Ending(at));
            return false;
        }
        if speech && !coming {
            // Speech after its end is the next reply.
            self.dropping = None;
            return false;
        }
        speech
    }
}

/// The first words `said` of a reply are in `to` (true) or still in `from`
/// (false), the languages the call has just moved between; None: they do not
/// tell yet. Two languages of one script are told apart by their common words;
/// greetings tell nothing ("Bonjour. Wir haben…").
pub(super) fn reply_in(said: &str, from: Spoken, to: Spoken) -> Option<bool> {
    use bageo_packs::data::Script;
    let (Spoken::Lang(from), Spoken::Lang(to)) = (from, to) else { return None };
    let (heard, letters) = crate::lang_lock::main_script(said)?;
    let (from_scripts, to_scripts) = (scripts(from), scripts(to));
    let latin_hindi = heard == Script::Latin && matches!(to.code(), "hi" | "ur");
    if latin_hindi {
        // Speech-to-text writes the AI's Hindi in Latin letters too.
        if crate::lang_lock::hindi_words(said) >= 1 && crate::urgency::word_lean(said, from, to).unwrap_or(0) <= 1 {
            return None;
        }
        return (crate::urgency::word_lean(said, from, to).unwrap_or(0) >= 1).then_some(false);
    }
    match (from_scripts.contains(&heard), to_scripts.contains(&heard)) {
        (_, false) if letters >= 3 => Some(false),
        (false, true) if letters >= 3 => Some(true),
        (true, true) if heard == Script::Latin => {
            let words = crate::lang_lock::without_greetings(said);
            let count = words.split_whitespace().count();
            let lean = crate::urgency::word_lean(&words, to, from)?;
            match lean {
                n if n < 0 => Some(false),
                n if n > 0 && count >= 3 => Some(true),
                _ => None,
            }
        }
        (true, true) => {
            // Russian and Ukrainian, Arabic, Persian and Urdu: by letters and
            // words only one of them has.
            let told = |now: Lang, l: Lang| matches!(now, Lang::Ext(e) if crate::urgency::other_told_apart(said, e) == Some(l));
            if told(from, to) {
                Some(true)
            } else if told(to, from) {
                Some(false)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The scripts `lang` is written in, as speech-to-text writes it.
fn scripts(lang: Lang) -> Vec<bageo_packs::data::Script> {
    use bageo_packs::data::Script;
    match lang {
        Lang::ZhTw | Lang::ZhCn => vec![Script::Han],
        Lang::Ja => vec![Script::Japanese, Script::Han],
        Lang::Ko => vec![Script::Hangul],
        Lang::Ext(e) if e.code() == "sr" => vec![e.script(), Script::Latin],
        Lang::Ext(e) => vec![e.script()],
        _ => vec![Script::Latin],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(code: &str) -> Spoken {
        Spoken::Lang(Lang::parse_any(code).unwrap_or_else(|| panic!("{code}")))
    }

    /// First words of replies on simulated calls, as they came in.
    #[test]
    fn the_first_words_of_a_reply_tell_its_language() {
        crate::locales_store::testing::use_builtin();
        for (said, from, to, want) in [
            // Another script tells at once.
            ("I understand this", "en", "zh-TW", Some(false)),
            ("我明白了，我會把", "en", "zh-TW", Some(true)),
            ("يا هلا.", "ar", "en", Some(false)),
            ("אני מבינה שיש", "he", "ar", Some(false)),
            ("I have noted down", "en", "hi", Some(false)),
            ("ठीक है जी", "en", "hi", Some(true)),
            ("मैं समझ गया", "hi", "en", Some(false)),
            // Latin letters on both sides: by words.
            ("Saya faham.", "ms", "en", Some(false)),
            ("Je comprends. Je", "fr", "en", Some(false)),
            ("Verstanden. Ich", "de", "fr", Some(false)),
            ("Entendo perfeitamente a situação. Vou deixar o recado", "pt", "en", Some(false)),
            ("Je comprends tout à", "de", "fr", Some(true)),
            ("Hola. Le pasaré su invitación para que", "en", "es", Some(true)),
            // A greeting in the new language and then the old one.
            ("Bonjour.", "de", "fr", None),
            ("Bonjour. Wir haben täglich", "de", "fr", Some(false)),
            ("Bilkul, kal subah", "en", "hi", None),
            // Nothing said yet.
            ("", "en", "fr", None),
            ("…", "en", "fr", None),
        ] {
            assert_eq!(reply_in(said, lang(from), lang(to)), want, "{said} {from}->{to}");
        }
        assert_eq!(reply_in("Entesos, li diré", lang("es"), Spoken::Other), None);
    }

    #[test]
    fn a_reply_is_stopped_twice_a_call_at_most() {
        crate::locales_store::testing::use_builtin();
        let mut r = ReplyRedo::default();
        let now = Instant::now();
        for n in 0..3 {
            r.moved(lang("ar"), lang("en"));
            r.reply_goes("يا هلا.");
            assert_eq!(r.take_due(true, true, now), (n < 2).then_some(Redo::Language(lang("en"))), "{n}");
        }
    }

    #[test]
    fn a_reply_in_the_new_language_or_with_no_move_is_never_stopped() {
        crate::locales_store::testing::use_builtin();
        let mut r = ReplyRedo::default();
        let now = Instant::now();
        r.reply_goes("يا هلا.");
        assert_eq!(r.take_due(true, true, now), None, "the call did not move");
        r.moved(lang("ar"), lang("en"));
        r.reply_goes("Sure, I will tell him.");
        r.reply_goes("يا هلا.");
        assert_eq!(r.take_due(true, true, now), None, "the watch is over");
    }

    #[test]
    fn a_leaving_callers_reply_is_stopped_as_it_begins_or_asked_for() {
        let mut r = ReplyRedo::default();
        let t0 = Instant::now();
        r.let_go(t0);
        assert_eq!(r.take_due(false, true, t0), None, "the reply is on its way");
        r.reply_goes("Wait, hold on,");
        assert_eq!(r.take_due(true, true, t0), Some(Redo::LetGo));
        // None comes: asked for, but never while they talk.
        r.let_go(t0);
        assert_eq!(r.take_due(false, false, t0 + REPLY_WAIT), None);
        assert_eq!(r.take_due(false, true, t0 + REPLY_WAIT), Some(Redo::LetGo));
        assert_eq!(r.take_due(false, true, t0 + REPLY_WAIT), None, "once");
    }

    /// The reply asked for is waited for, asked for once more after two seconds
    /// without a sound, and let be after that or once they talk.
    #[test]
    fn a_reply_that_does_not_come_is_asked_for_once_more() {
        crate::locales_store::testing::use_builtin();
        let t0 = Instant::now();
        let en = lang("en");
        let asked = || {
            let mut r = ReplyRedo::default();
            r.moved(lang("ar"), en);
            r.reply_goes("يا هلا.");
            assert!(r.awaited());
            assert_eq!(r.take_due(true, true, t0), Some(Redo::Language(en)));
            r
        };
        let mut r = asked();
        assert_eq!(r.take_due(false, true, t0 + AGAIN_AFTER / 2), None);
        assert!(r.awaited());
        let t1 = t0 + AGAIN_AFTER;
        assert_eq!(r.take_due(false, true, t1), Some(Redo::Language(en)));
        assert_eq!(r.take_due(false, true, t1 + AGAIN_AFTER), None, "twice at most");
        assert!(r.awaited());
        assert_eq!(r.take_due(false, true, t1 + END_MAX), None);
        assert!(!r.awaited());
        for they_talk in [false, true] {
            let mut r = asked();
            if they_talk {
                assert_eq!(r.take_due(false, false, t0), None);
            } else {
                r.begun();
            }
            assert!(!r.awaited());
            assert_eq!(r.take_due(false, true, t1), None);
        }
    }

    #[test]
    fn a_wrong_number_is_asked_for_with_its_note() {
        crate::locales_store::testing::use_builtin();
        let t0 = Instant::now();
        let mut r = ReplyRedo::default();
        r.number("note".into());
        assert_eq!(r.take_due(true, true, t0), Some(Redo::Number));
        assert_eq!(r.fix(), Some("note"));
        r.begun();
        assert_eq!(r.fix(), None);
        // With a change of language: one stop, both told.
        r.moved(lang("ar"), lang("en"));
        r.number("note".into());
        r.reply_goes("يا هلا.");
        assert_eq!(r.take_due(true, true, t0), Some(Redo::Language(lang("en"))));
        assert_eq!(r.fix(), Some("note"));
        // Never over the caller.
        let mut r = ReplyRedo::default();
        r.number("note".into());
        assert_eq!(r.take_due(true, false, t0), None);
        assert_eq!((r.take_due(false, true, t0), r.fix()), (None, None));
    }

    #[test]
    fn the_rest_of_a_stopped_reply_is_dropped_and_the_next_is_heard() {
        let mut r = ReplyRedo::default();
        let t0 = Instant::now();
        let stop = |r: &mut ReplyRedo, coming: bool| {
            r.let_go(t0);
            r.reply_goes("Wait");
            r.take_due(coming, true, t0)
        };
        assert_eq!(stop(&mut r, true), Some(Redo::LetGo));
        assert!(r.drops(true, false, false, false, t0));
        assert!(!r.drops(false, false, false, true, t0), "its end is handled");
        assert!(!r.drops(false, false, true, false, t0));
        assert!(!r.drops(true, false, false, false, t0), "the next reply");
        // With no turnComplete after `interrupted`, speech is the next reply.
        stop(&mut r, true);
        assert!(!r.drops(false, false, false, true, t0));
        assert!(!r.drops(true, false, false, false, t0));
        // Never longer than a second.
        stop(&mut r, true);
        assert!(!r.drops(true, false, false, false, t0 + DROP_MAX));
        // Nothing under way: nothing is dropped.
        stop(&mut r, false);
        assert!(!r.drops(true, false, false, false, t0));
    }
}
