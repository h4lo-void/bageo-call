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
    /// It is in a language nobody speaks on this call ([`strays`]).
    Stray,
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
    /// The next reply was asked for because of its language: it is heard as it comes.
    let_be: bool,
}

impl ReplyRedo {
    /// The caller's turn moved the call; the reply to it has just begun.
    pub(super) fn moved(&mut self, from: Spoken, to: Spoken) {
        self.watch = (self.languages < LANGUAGE_REDOS_MAX).then_some((from, to));
    }

    /// The reply under way is over, or another begins: nothing is watched.
    pub(super) fn turn_over(&mut self) {
        self.watch = None;
        // Not the end of the stopped one: the one asked for has begun.
        self.let_be &= self.told.is_some();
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

    /// The reply so far is in a language nobody speaks on this call: stopped,
    /// but never twice in a row (they would hear nothing at all).
    pub(super) fn strayed(&mut self) -> bool {
        let room = self.due.is_none() && !self.let_be && self.languages < LANGUAGE_REDOS_MAX;
        if room {
            self.languages += 1;
            self.due = Some(Redo::Stray);
        }
        room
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
        self.let_be = matches!(due, Redo::Language(_) | Redo::Stray);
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
    if heard == Script::Latin && matches!(to, Lang::Ext(e) if e.script() != Script::Latin) && !matches!(to.code(), "hi" | "ur") && from_scripts.contains(&heard) {
        // Telugu or Malayalam may come back in Latin letters: only words of the old language tell.
        if mixes(said, from, to) {
            return None;
        }
        return (crate::urgency::word_lean(said, from, to).unwrap_or(0) >= 1).then_some(false);
    }
    let latin_hindi = heard == Script::Latin && matches!(to.code(), "hi" | "ur");
    if latin_hindi {
        // Speech-to-text writes the AI's Hindi in Latin letters too.
        let hindi = crate::lang_lock::hindi_words(said);
        if hindi >= 2 || (hindi == 1 && crate::urgency::word_lean(said, from, to).unwrap_or(0) <= 1) {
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
                n if n < 0 => (!mixes(&words, from, to)).then_some(false),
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

/// `said` has a word of `to` in it beside English: people in Manila, Kuala
/// Lumpur, Johannesburg and Hyderabad talk so, and it is `to` they speak.
fn mixes(said: &str, from: Lang, to: Lang) -> bool {
    from == Lang::En
        && (crate::lang_lock::local_words::told(to.code(), said) >= 1
            || (matches!(to.code(), "fil" | "ms" | "id")
                && said.split(|c: char| !c.is_alphabetic()).any(|w| w.len() >= 2 && crate::urgency::word_lean(w, to, from).is_some_and(|n| n > 0))))
}

/// Letters and words of a reply that make a sentence of it, not a name, a shop
/// or an address said on the way.
const STRAY_LETTERS: usize = 24;
const STRAY_WORDS: usize = 5;
/// The same in a script no word of the call's language is written in.
const STRAY_LETTERS_OTHER_SCRIPT: usize = 10;

/// `said`, the reply so far, is a whole sentence in a language the call is not
/// held in and the caller has neither spoken nor asked for: the model spoke
/// Hungarian on a call in Slovenia, and English of baguettes to a florist in
/// Taiwan. Never on a word of the call's own language in it (names, shops and
/// borrowed words stand among those), nor where the words do not tell for sure,
/// nor in a language people speak there (English in Manila, Mumbai or Hong Kong).
pub(super) fn strays(said: &str, call: &crate::lang_lock::CallLanguage) -> bool {
    use bageo_packs::data::Script;
    let Spoken::Lang(now) = call.spoken() else { return false };
    let Some((heard, letters)) = crate::lang_lock::main_script(said) else { return false };
    let all = said.chars().filter(|c| c.is_alphabetic()).count();
    let own = scripts(now);
    if heard != Script::Latin {
        if own.contains(&heard) || letters < STRAY_LETTERS_OTHER_SCRIPT || letters < all || heard_alike(now, heard) {
            return false;
        }
        // Taiwanese comes back from speech-to-text in kana or Thai letters.
        let taiwanese = now.is_zh() && matches!(heard, Script::Japanese | Script::Thai);
        return !taiwanese && !call.base_heard(|l| scripts(l).contains(&heard)) && !call.any_there(|l| scripts(l).contains(&heard));
    }
    // An address or a name is spelled out in any language.
    let one_letter = |w: &&str| w.chars().count() == 1 && w.chars().all(char::is_uppercase) && *w != "I";
    if said.contains('@') || said.split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '’'))).filter(one_letter).count() >= 3 {
        return false;
    }
    let words = said.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    if letters < STRAY_LETTERS || words < STRAY_WORDS || letters < all {
        return false;
    }
    let told = crate::urgency::read_language(said).filter(|r| r.clear).map(|r| r.lang).or_else(|| crate::urgency::latin_told(said));
    let Some(told) = told.filter(|l| *l != now && !call.may_be_theirs(Spoken::Lang(*l)) && !call.is_spoken_there(*l)) else { return false };
    if now.is_zh() && told.code() == "vi" {
        // Taiwanese again, in the letters nearest to it.
        return false;
    }
    if !own.contains(&Script::Latin) {
        return true;
    }
    // Both in Latin letters: well ahead of the call's own words.
    crate::urgency::word_lean(said, told, now).is_some_and(|n| n >= 3)
        && !crate::lang_lock::close_to(now.code(), told.code())
        && crate::urgency::word_lean(said, now, told).is_none_or(|n| n <= -3)
}

/// `said` is words of the call's language, as far as they tell.
pub(super) fn in_call_language(said: &str, call: &crate::lang_lock::CallLanguage) -> bool {
    use bageo_packs::data::Script;
    let Spoken::Lang(now) = call.spoken() else { return false };
    let Some((heard, letters)) = crate::lang_lock::main_script(said) else { return false };
    let enough = if matches!(heard, Script::Han | Script::Japanese | Script::Hangul) { 4 } else { 12 };
    letters >= enough
        && scripts(now).contains(&heard)
        && (heard != Script::Latin || {
            let clear = crate::urgency::read_language(said).filter(|r| r.clear).map(|r| r.lang).or_else(|| crate::urgency::latin_told(said));
            clear.is_none_or(|l| l == now || crate::lang_lock::close_to(now.code(), l.code()))
        })
}

/// Speech-to-text writes the one language in the other's letters: Hindi and
/// Urdu are one to the ear, and it mixes up neighbours in India.
fn heard_alike(now: Lang, heard: bageo_packs::data::Script) -> bool {
    use bageo_packs::data::Script;
    let Lang::Ext(e) = now else { return false };
    let north = [Script::Devanagari, Script::Gurmukhi, Script::Gujarati, Script::Bengali, Script::Odia, Script::Arabic];
    let south = [Script::Tamil, Script::Telugu, Script::Kannada, Script::Malayalam];
    [&north[..], &south[..]].iter().any(|g| g.contains(&e.script()) && g.contains(&heard))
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

    /// delivery-zh-TW-05, visit-sl-01 and visit-ta-01: whole sentences in a language
    /// nobody speaks on the call.
    #[test]
    fn a_reply_in_a_language_nobody_speaks_is_told_and_names_are_not() {
        use crate::lang_lock::CallLanguage;
        crate::locales_store::testing::use_builtin();
        let l = |c: &str| Lang::parse_any(c).unwrap();
        let call = |held: &str| CallLanguage::new(l(held), Lang::En);
        for (held, said) in [
            ("zh-TW", "Unfortunately, the baguettes and ciabatta are currently out of stock. However, I can confirm"),
            ("sl", "Elnézést, de ezen a számon csak szlovénul tudok beszélni. Az AI asszisztensemmel Janez Novak nevében telefonálok, és szeretnék időpontot kérni"),
            ("ta", "හොඳයි, තොරතුරු ලැබුණු පසු මම ඔබට දැනුම් දෙන්නම්."),
            ("ja", "Thank you for calling, we will have your order ready by tomorrow morning"),
            ("th", "Vielen Dank für Ihren Anruf, wir haben leider keinen Tisch mehr frei"),
            ("ar", "Lo siento, pero no tenemos mesas para mañana por la noche"),
            ("ml", "I will pass this information to Anil Nair to decide whether to exchange the saree"),
        ] {
            assert!(strays(said, &call(held)), "{held}: {said}");
        }
        for (held, said) in [
            // Names, shops, addresses, borrowed words, and too little to tell.
            ("zh-TW", "我想訂 Grand Hyatt Taipei Executive Lounge 的位子"),
            ("zh-TW", "Grand Hyatt Taipei Executive Lounge Breakfast"),
            ("ja", "Renault Clio の点検です"),
            ("ko", "OK, thank you"),
            ("th", "WhatsApp"),
            ("sl", "Dogovoriti bi želel servis za avtomobil Renault Clio jutri ob osmih zjutraj."),
            ("af", "Goeiedag, ek bel namens Annelie Nel oor haar haarafspraak môre om drie uur."),
            ("sk", "Dobrý deň, volám v mene pána Nováka ohľadom zajtrajšieho termínu."),
            ("nb", "Hei, jeg ringer på vegne av Kari om timen i morgen klokka tre."),
            ("ms", "Selamat pagi, saya menelefon bagi pihak Encik Ahmad tentang tempahan esok."),
            ("hi", "Namaste, main Rahul Sharma ki taraf se bol raha hoon, kal ke liye"),
            ("ur", "नमस्ते, मैं राहुल की तरफ़ से बोल रहा हूँ"),
        ] {
            assert!(!strays(said, &call(held)), "{held}: {said}");
        }
        // They asked for it, or have spoken it: theirs.
        let mut asked = call("zh-TW");
        asked.caller_turn("可以講英文嗎？");
        assert!(!strays("Of course, I am calling about the flowers for tomorrow", &asked));
        let mut mixed = call("zh-TW");
        mixed.caller_turn("您好，這裡是幸福花店，請問需要什麼服務？");
        mixed.caller_turn("Sorry, my Chinese is not good, what do you want to order?");
        assert!(!strays("I would like to know whether you can deliver the flowers", &mixed));
    }

    /// Two languages in one breath, and the everyday second language of a place.
    #[test]
    fn the_way_people_mix_languages_is_no_slip() {
        use crate::lang_lock::CallLanguage;
        crate::locales_store::testing::use_builtin();
        let l = |c: &str| Lang::parse_any(c).unwrap();
        let there = |sim: &str| crate::gemini_live::call_lang_plan("0123456789", Some(sim), Lang::En, "1", &Default::default()).there_langs;
        for (held, sim, said) in [
            ("zh-TW", "tw", "歹勢，我欲訂位，明仔載暗時六點，兩个人，麻煩你。"),
            ("zh-TW", "tw", "リーホー、グアシーティエンウェー"),
            ("zh-TW", "tw", "Lí hó, tôi muốn, dạ, anh ơi, cảm ơn nhé, được không ạ"),
            ("zh-TW", "hk", "唔該想 book 張枱 for two people，tomorrow evening 七點 okay 嗎？"),
            ("zh-TW", "hk", "Sure, I would like to book a table for two people tomorrow evening"),
            ("fil", "ph", "Good morning po, I would like to book a table for two bukas ng gabi, pwede po ba?"),
            ("fil", "ph", "Okay, thank you so much, I will tell him that the table is ready tomorrow"),
            ("hi", "in", "Sure sir, I will tell him that the delivery is tomorrow morning"),
            ("ta", "in", "Okay, I will tell her that the appointment is at five in the evening"),
            ("ms", "my", "Okay boss, I will check with him about the booking for tomorrow"),
            ("ja", "jp", "お名前は John Smith、メールは john.smith at gmail dot com です。"),
            ("ja", "jp", "It is john, J for Japan, O for Osaka, H for Hotel, N for Nagoya"),
            ("ko", "kr", "Renault Clio 엔진 오일 교환 부탁드립니다."),
        ] {
            let call = CallLanguage::new(l(held), Lang::En).spoken_there(there(sim));
            assert!(!strays(said, &call), "{held} {sim}: {said}");
        }
        // Still a slip: nobody speaks it there.
        for (held, sim, said) in [
            ("zh-TW", "tw", "Unfortunately, the baguettes and ciabatta are currently out of stock. However, I can confirm"),
            ("fil", "ph", "Lo siento, pero no tenemos mesas para mañana por la noche"),
            ("ja", "jp", "Thank you for calling, we will have your order ready by tomorrow morning"),
        ] {
            assert!(strays(said, &CallLanguage::new(l(held), Lang::En).spoken_there(there(sim))), "{held} {sim}: {said}");
        }
        // The call has moved to theirs, and the reply is in it, with English words.
        for (to, said) in [
            ("fil", "Good morning po, I am calling about the booking"),
            ("hi", "Hello ji, main AI assistant hoon, calling about the booking for tomorrow"),
            ("te", "Hello andi, nenu AI assistant, I am calling about the booking"),
            ("ms", "Hello, saya AI assistant, I am calling about the booking"),
            ("af", "Hello, ek is an AI assistant and I am calling about the booking"),
        ] {
            assert_ne!(reply_in(said, lang("en"), lang(to)), Some(false), "{to}: {said}");
            assert_eq!(reply_in("Hello, this is an AI assistant and I am calling about the booking", lang("en"), lang(to)), Some(false), "{to}");
        }
    }

    /// The reply asked for is heard whatever it is in.
    #[test]
    fn the_reply_after_a_stopped_one_is_never_stopped() {
        crate::locales_store::testing::use_builtin();
        let now = Instant::now();
        for by_language in [false, true] {
            let mut r = ReplyRedo::default();
            if by_language {
                r.moved(lang("ar"), lang("en"));
                r.reply_goes("يا هلا.");
            } else {
                assert!(r.strayed());
            }
            assert!(r.take_due(true, true, now).is_some());
            r.turn_over();
            assert!(!r.strayed(), "the stopped one's end changes nothing");
            r.begun();
            assert!(!r.strayed() && r.take_due(true, true, now).is_none(), "it goes out");
            r.turn_over();
            assert!(r.strayed(), "a later one is looked at again");
        }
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
