// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The language a call is held in. Bageo decides it, not the model: the model
//! keeps to it and is told when it changes ([crate::prompts::language_switch_note]).
//! A call has base languages: the one it opened in, the language of its prompt,
//! the main language of the SIM that took it, a local way of answering's, and
//! the languages people of the SIM's country or the number's country speak
//! ([CallLanguage::with_base]). The call moves between them on one clear turn of
//! the caller's ([crate::urgency::read_language]). The caller's first whole
//! sentence read clearly, when it is in a single other language, moves the
//! call there at once; a greeting, a few words or a line not read clearly
//! before it do not use that up. The model reads the same rule in the call's
//! prompt (`auto_language_note`) and answers that sentence in the caller's
//! language itself. Before it, the AI answering a few words of the caller's
//! in their language ("Is Alex there?") is not reminded back
//! ([CallLanguage::follows_caller]); a greeting or a word or two still is.
//! After that, any other language only when it is certain the caller speaks
//! it: two turns in a row of whole, clear sentences
//! in it, or a plain request ("Can you speak English?", 「可以講中文嗎」,
//! [asks_for_language]). One or two words (a "Sí", an "Oi", 「喂」), a greeting,
//! a few foreign words, a name, a line not read clearly, a turn in two languages
//! or the carrier's warning move nothing. A language Gemini Live does not
//! support (Taiwanese, Hakka) is not a language this reads, so it is not
//! switched to. With the setting `reply_in_caller_language` off a call keeps to
//! its base languages ([CallLanguage::following_others]).
//! Every mid-call instruction names the call's language
//! ([crate::prompts::call_language_note]), and when the AI's turn comes out in
//! another core language it is reminded, at most [DRIFT_NOTES_MAX] times a call,
//! unless it follows a whole clear sentence while the opening is still a guess.
//! If only the first caller turn confirmed the opening language, a reply in
//! the language of the next clear caller turn needs no drift reminder either.
//! The next caller turn still follows the usual rules for switching languages.
//! The caller's speech-to-text often comes in after the AI has begun its reply,
//! so a turn can hold the end of the last one: a turn in two scripts
//! (「もしもし、大和運輸です。」 then a Spanish misreading) is read part by part
//! ([script_parts]), and one turn never counts twice toward a switch.

use crate::locale::Lang;

pub(crate) mod local_words;

/// What a caller speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spoken {
    /// One of the languages with a setting.
    Lang(Lang),
    /// A language without a setting (Thai, Russian, Vietnamese…).
    Other,
}

/// Drift reminders per call.
pub const DRIFT_NOTES_MAX: u32 = 3;

/// Letters (Chinese, Japanese, Korean, other scripts) or Latin words a part of
/// a turn needs to be read on its own ([script_parts]).
const PART_MIN: usize = 4;

/// A turn of fewer words or letters than this is one or two stray words: it
/// moves no call's language ([CallLanguage::caller_turn]).
const SHORT_TURN_WORDS: usize = 3;

/// What a whole sentence holds at least, to count toward a language outside
/// the call's base: Latin words, Chinese, Japanese or Korean letters, letters of
/// another script ([whole_sentence]).
const SENTENCE_MIN_WORDS: usize = 4;
const SENTENCE_MIN_CJK: usize = 6;
const SENTENCE_MIN_OTHER: usize = 8;

/// Chinese characters a line without kana needs to count as Chinese on a
/// call held in Japanese: Japanese names and nouns are written in them alone
/// (「大和運輸の田中」 has a single kana).
const JA_CALL_HAN_MIN: usize = 8;

/// The AI's turn came out in another language than the call's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drift {
    pub ai: Lang,
    pub call: Lang,
    /// The AI's turns so far, this one included.
    pub turn: u32,
}

#[derive(Debug, Clone)]
pub struct CallLanguage {
    now: Spoken,
    /// The language of the call's prompt.
    prompt: Lang,
    /// Languages the call moves into on one clear turn (the opening's first).
    base: Vec<Spoken>,
    /// What people speak where the other side is ([Self::spoken_there]).
    there: Vec<Lang>,
    /// Languages outside the base may be taken up (setting `reply_in_caller_language`).
    follow_others: bool,
    /// The other language of the caller's last whole clear turn, waiting for a second one.
    pending: Option<Spoken>,
    /// The caller turn the pending language was heard in.
    pending_turn: u32,
    /// Caller turns so far.
    turns: u32,
    /// The language the caller asked for in their latest turn.
    asked: Option<Spoken>,
    /// The caller has spoken the call's language clearly, or chosen it (a
    /// request, a line that moved the call): it is no longer the opening's guess.
    settled: bool,
    /// The first caller turn was transcribed as a whole line in the opening's
    /// language. The next caller turn can excuse a matching reply once.
    opening_heard_at: Option<u32>,
    /// A caller turn was a whole sentence read clearly. Only the first such
    /// turn may move the call on one sentence outside the base.
    content_seen: bool,
    /// The caller's last turn came before [Self::content_seen] and moved
    /// nothing, but its words ("Is Alex there?") read as this language.
    unsure_first: Option<Spoken>,
    /// Every language a turn of the caller's was a whole clear sentence in, or asked for.
    heard: Vec<Spoken>,
    /// Chinese is held in this variant (the prompt's when it is Chinese).
    zh: Lang,
    ai_turns: u32,
    drift_notes: u32,
}

impl CallLanguage {
    /// `opening`: the language the call opens in; `prompt`: the language of the
    /// call's prompt (its Chinese variant is kept whatever script the
    /// speech-to-text writes). Both are base languages.
    pub fn new(opening: Lang, prompt: Lang) -> Self {
        let zh = if prompt.is_zh() {
            prompt
        } else if opening.is_zh() {
            opening
        } else {
            Lang::ZhTw
        };
        let opening = if opening.is_zh() { zh } else { opening };
        let mut c = Self {
            now: Spoken::Lang(opening),
            prompt,
            base: vec![Spoken::Lang(opening)],
            there: Vec::new(),
            follow_others: true,
            pending: None,
            pending_turn: 0,
            turns: 0,
            asked: None,
            settled: false,
            opening_heard_at: None,
            content_seen: false,
            unsure_first: None,
            heard: Vec::new(),
            zh,
            ai_turns: 0,
            drift_notes: 0,
        };
        c.prompt = c.same_variant(prompt);
        c.add_base(Spoken::Lang(c.prompt));
        c
    }

    /// More base languages: the SIM's main language, a local way of answering's.
    /// `other`: a language without a setting is one too (the call opened the
    /// way a country answers whose language has none: Thai, Italian…).
    pub fn with_base(mut self, langs: impl IntoIterator<Item = Lang>, other: bool) -> Self {
        for l in langs {
            let s = Spoken::Lang(self.same_variant(l));
            self.add_base(s);
        }
        if other {
            self.add_base(Spoken::Other);
        }
        self
    }

    /// What people speak where the other side is: words of theirs that no list
    /// has are read as one of these or as none, and the AI saying something in
    /// one of them is how people there talk, not a slip.
    pub fn spoken_there(mut self, langs: impl IntoIterator<Item = Lang>) -> Self {
        self.there = langs.into_iter().collect();
        self
    }

    pub(crate) fn is_spoken_there(&self, l: Lang) -> bool {
        self.there.iter().any(|t| *t == l || (t.is_zh() && l.is_zh()))
    }

    pub(crate) fn any_there(&self, is: impl Fn(Lang) -> bool) -> bool {
        self.there.iter().any(|l| is(*l))
    }

    /// `on` = false (setting `reply_in_caller_language` off): the call never
    /// leaves its base languages, whatever the caller speaks or asks for.
    pub fn following_others(mut self, on: bool) -> Self {
        self.follow_others = on;
        self
    }

    fn add_base(&mut self, s: Spoken) {
        if !self.base.contains(&s) {
            self.base.push(s);
        }
    }

    /// The call's language; None for a language without a setting.
    pub fn lang(&self) -> Option<Lang> {
        match self.now {
            Spoken::Lang(l) => Some(l),
            Spoken::Other => None,
        }
    }

    pub fn is_other(&self) -> bool {
        self.now == Spoken::Other
    }

    pub fn spoken(&self) -> Spoken {
        self.now
    }

    /// The base languages, the opening's first (for the logs).
    pub fn base(&self) -> &[Spoken] {
        &self.base
    }

    /// Languages outside the base may be taken up ([Self::following_others]).
    pub fn follows_others(&self) -> bool {
        self.follow_others
    }

    fn same_variant(&self, lang: Lang) -> Lang {
        if lang.is_zh() {
            self.zh
        } else {
            lang
        }
    }

    /// The call may be held in `s`.
    fn may_take(&self, s: Spoken) -> bool {
        self.follow_others || self.base.contains(&s)
    }

    /// A language the caller asked for, as the call holds it: one without a
    /// setting that does not reach the call stage is [Spoken::Other].
    fn requested(&self, l: Lang) -> Spoken {
        match l {
            Lang::Ext(_) if crate::locales_store::stage(l) < crate::locales_store::Stage::Call => Spoken::Other,
            _ => Spoken::Lang(self.same_variant(l)),
        }
    }

    /// What `said` is clearly in, if anything. Words in a language without a
    /// setting read as that language when the translations carry it to the
    /// call stage ([crate::urgency::read_other]); in a call held in such a
    /// language, words in the same script count as it (Arabic letters do not
    /// tell Arabic, Persian and Urdu apart) unless their own words tell another
    /// language ([crate::urgency::other_told_apart]: Italian to Indonesian,
    /// Ukrainian to Russian).
    ///
    /// A name and a hello tell no language, and words that may be of one of the
    /// place's own languages but are of none that is known (Zulu in South
    /// Africa) are not taken for the nearest one, nor for another language.
    fn clear(&self, said: &str) -> Option<Spoken> {
        self.read(said).filter(|s| *s == self.now || !local_words::names_only(said))
    }

    fn read(&self, said: &str) -> Option<Spoken> {
        if let Some(l) = self.roman_hindi(said) {
            return Some(Spoken::Lang(l));
        }
        if let Some(l) = self.other_letters(said).or_else(|| self.catalan(said)).or_else(|| self.devanagari(said)) {
            return Some(self.requested(l));
        }
        if crate::urgency::unlisted_language(said) {
            let local = self.local_words(said);
            if let Local::Is(l) = local {
                return Some(Spoken::Lang(l));
            }
            if let Some(r) = crate::urgency::read_other(said) {
                if let Spoken::Lang(Lang::Ext(now)) = self.now {
                    // Serbian in Latin letters shares its words and its ć with
                    // the word lists of its neighbours (a call in Belgrade
                    // turned Polish on 「Kako vam mogu pomoći」).
                    if now.script() == r.script || (now.code() == "sr" && r.script == bageo_packs::data::Script::Latin) {
                        return Some(crate::urgency::other_told_apart(said, now).map_or(self.now, Spoken::Lang));
                    }
                }
                let lang = r.lang.map(|l| Spoken::Lang(self.as_region_language(l)));
                if let Some(s) = lang.filter(|s| local != Local::Unsure || self.base.contains(s) || matches!(s, Spoken::Lang(l) if self.is_spoken_there(*l))) {
                    return Some(s);
                }
            } else if let Spoken::Lang(Lang::Ext(now)) = self.now {
                // Serbian is written in Latin letters as much as in its own.
                let script = ext_script_of(said);
                if script == Some(now.script()) || (now.code() == "sr" && script == Some(bageo_packs::data::Script::Latin)) {
                    return Some(self.now);
                }
            }
            if local == Local::Unsure {
                return None;
            }
            return if crate::urgency::read_other(said).is_none() { self.few_known_words(said) } else { Some(Spoken::Other) };
        }
        let r = crate::urgency::read_language(said).filter(|r| r.clear)?;
        if r.lang.is_zh() && self.now == Spoken::Lang(Lang::Ja) && han_letters(said) < JA_CALL_HAN_MIN {
            return None;
        }
        Some(Spoken::Lang(self.same_variant(r.lang)))
    }

    /// Words the lists cannot name, on a call to a country with a language of its
    /// own ([Self::base], [Self::spoken_there]): that one, not "another language" or the nearest one with
    /// a list. Malayalam and Kannada letters read as no language, Telugu written in
    /// Latin letters as none, and Afrikaans as Finnish by its doubled vowels.
    /// In Latin letters its own everyday words tell it ([local_words]).
    /// [Local::No] when the words tell another language, or the call is held in
    /// one of that script already.
    fn local_words(&self, said: &str) -> Local {
        use bageo_packs::data::Script;
        let Some((script, _)) = main_script(said) else { return Local::No };
        if matches!(self.now, Spoken::Lang(Lang::Ext(e)) if e.script() == script) {
            return Local::No;
        }
        let there = || self.there.iter().filter(|l| !self.base.contains(&Spoken::Lang(**l))).map(|l| Spoken::Lang(*l));
        let base = || self.base.iter().copied().chain(there()).filter_map(|s| match s {
            Spoken::Lang(Lang::Ext(e)) => Some(e),
            _ => None,
        });
        let own = if script == Script::Latin {
            let told = crate::urgency::latin_told(said);
            let plain = base().find(|e| e.script() == Script::Latin && !crate::urgency::has_latin_words(Lang::Ext(*e)));
            match (plain, told) {
                (Some(e), Some(l)) => Some(e).filter(|e| close_to(e.code(), l.code())),
                (None, Some(_)) => None,
                // Speech-to-text with an English hint writes Telugu or Kannada in
                // Latin letters too.
                (_, None) => {
                    let unlisted = || base().filter(|e| !crate::urgency::has_latin_words(Lang::Ext(*e)));
                    match local_words::best(unlisted().map(|e| e.code()), said) {
                        Some(code) => unlisted().find(|e| e.code() == code),
                        None if unlisted().next().is_some() => return Local::Unsure,
                        None => None,
                    }
                }
            }
        } else {
            let read = crate::urgency::read_other(said).and_then(|r| r.lang);
            base().find(|e| Some(Lang::Ext(*e)) == read).or_else(|| base().find(|e| e.script() == script))
        };
        own.map(Lang::Ext)
            .filter(|l| crate::locales_store::stage(*l) >= crate::locales_store::Stage::Call)
            .map_or(Local::No, Local::Is)
    }

    /// Latin words no list tells a language by. "Another language" only when they have next to
    /// none of the languages the call may be held in: "Finish the sentence. Thin or thick, cash
    /// or card?" was taken for one, and the AI told to leave English spoke Spanish. Well ahead of
    /// the others they are of that one; else they do not tell.
    fn few_known_words(&self, said: &str) -> Option<Spoken> {
        if !matches!(main_script(said), Some((bageo_packs::data::Script::Latin, _))) {
            return Some(Spoken::Other);
        }
        let mut held: Vec<Lang> = Vec::new();
        for s in std::iter::once(&self.now).chain(&self.base) {
            if let Spoken::Lang(l) = s {
                if l.is_core() && crate::urgency::is_latin_lang(*l) && !held.contains(l) {
                    held.push(*l);
                }
            }
        }
        let hits = |l: &Lang| crate::urgency::latin_words_of(said, *l);
        // A lone "i" or "de" is a word in many languages.
        let whole = |l: &Lang| said.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’')).any(|w| w.chars().count() > 2 && crate::urgency::latin_words_of(w, *l) > 0);
        if !held.iter().any(|l| hits(l) > 1 || whole(l)) {
            return Some(Spoken::Other);
        }
        let ahead = |l: &Lang| hits(l) > 0 && held.iter().all(|o| o == l || crate::urgency::latin_margin(said, *l, *o) >= 2);
        held.iter().find(|l| ahead(l)).map(|l| Spoken::Lang(*l))
    }

    /// Devanagari is what Hindi, Marathi and Nepali are written in, and what speech-to-text
    /// writes Punjabi and its neighbours in as well: read as Hindi by its letters, it took calls
    /// for a Marathi and a Punjabi owner there. Their own words tell; where those do not, it is
    /// the owner's language.
    fn devanagari(&self, said: &str) -> Option<Lang> {
        let (script, letters) = main_script(said)?;
        if script != bageo_packs::data::Script::Devanagari || letters < PART_MIN {
            return None;
        }
        let ext = |code: &str| crate::locale::Ext::from_code(code).map(Lang::Ext);
        let words: Vec<&str> = said.split(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || matches!(c, '।' | '…' | '’')).filter(|w| !w.is_empty()).collect();
        let hits = |code: &str| IN_DEVANAGARI.iter().find(|(c, _)| *c == code).map_or(0, |(_, list)| words.iter().filter(|w| list.contains(w)).count());
        let held = |l: Lang| self.now == Spoken::Lang(l) || self.base.contains(&Spoken::Lang(l)) || self.is_spoken_there(l);
        let hindi = hits("hi");
        let own = self.prompt;
        for l in ["mr", "ne"].into_iter().filter_map(ext).filter(|l| held(*l)) {
            let n = hits(l.code());
            if n > hindi && (n > 1 || l == own || self.now == Spoken::Lang(l)) {
                return Some(l);
            }
        }
        let hears_so = match own.code() {
            // One language to the ear.
            "ur" => true,
            "pa" | "gu" | "bn" | "or" | "sd" | "mr" | "ne" => hindi < 2 || hits(own.code()) >= hindi,
            _ => false,
        };
        if hears_so {
            return Some(own);
        }
        let now_other = matches!(self.now, Spoken::Lang(l) if matches!(l.code(), "mr" | "ne"));
        ext("hi").filter(|_| now_other && hindi >= 2)
    }

    /// The call is held in the owner's own language, one without a setting, and was spoken in it:
    /// one line in another such language may be speech-to-text's (Tamil came back in whole
    /// Sinhala sentences on a call to Sri Lanka). It takes two in a row, or to be asked for.
    fn leaves_own(&self, heard: Spoken) -> bool {
        self.settled && matches!(self.prompt, Lang::Ext(_)) && self.now == Spoken::Lang(self.prompt) && heard != self.now && matches!(heard, Spoken::Lang(Lang::Ext(_)))
    }

    /// A language `is` true of is one the caller may be speaking ([Self::may_be_theirs]).
    pub(crate) fn base_heard(&self, is: impl Fn(Lang) -> bool) -> bool {
        let last = [Some(self.now), self.asked, self.pending, self.unsure_first];
        last.into_iter().flatten().chain(self.heard.iter().copied()).any(|s| match s {
            Spoken::Lang(l) => is(l),
            Spoken::Other => true,
        })
    }

    /// The caller has spoken `s` on this call, asked for it, or may have.
    pub(crate) fn may_be_theirs(&self, s: Spoken) -> bool {
        self.now == s || self.heard.contains(&s) || self.asked == Some(s) || self.pending == Some(s) || self.unsure_first == Some(s)
    }

    /// Hindi or Urdu written in Latin letters ([ROMAN_HINDI]), on a call that has
    /// one of them as a base language: speech-to-text with English hints writes
    /// them so, and the word lists read it as Finnish (a call in India was
    /// answered in Finnish).
    fn roman_hindi(&self, said: &str) -> Option<Lang> {
        let lang = ["hi", "ur"].into_iter().filter_map(crate::locale::Ext::from_code).map(Lang::Ext).find(|l| self.base.contains(&Spoken::Lang(*l)) || self.is_spoken_there(*l))?;
        let words = said.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).count();
        let hits = hindi_words(said);
        (hits >= 3 && hits * 4 >= words).then_some(lang)
    }

    /// Words of one language in the letters of another: speech-to-text with the
    /// hints of the call's country writes an English sentence in Bengali, Urdu or
    /// Hindi letters, a Tamil one in Sinhala letters and an Arabic one in Hebrew
    /// letters, and by its script it is the call's own language.
    fn other_letters(&self, said: &str) -> Option<Lang> {
        let ext = |code: &str| crate::locale::Ext::from_code(code).map(Lang::Ext);
        let said: String = said.chars().filter(|c| !matches!(c, '\u{200c}' | '\u{200d}')).collect();
        let words: Vec<&str> = said
            .split(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || matches!(c, '।' | '،' | '۔' | '؟' | '…'))
            .filter(|w| !w.is_empty())
            .collect();
        let hits = |list: &[&str]| words.iter().filter(|w| list.contains(w)).count();
        if self.base.contains(&Spoken::Lang(Lang::En)) {
            let english = hits(ENGLISH_IN_BENGALI).max(hits(ENGLISH_IN_URDU)).max(hits(ENGLISH_IN_HINDI));
            if english >= 3 && english * 5 >= words.len() {
                return Some(Lang::En);
            }
        }
        if hits(ARABIC_IN_HEBREW) >= 2 {
            return ext("ar");
        }
        // Vowel signs vary from one hearing to the next: the consonants alone.
        let bare: Vec<String> = words.iter().map(|w| w.chars().filter(|c| ('\u{0D85}'..='\u{0DC6}').contains(c)).collect()).collect();
        let tamil = bare.iter().filter(|w| TAMIL_IN_SINHALA.iter().any(|t| w.contains(t))).count();
        if tamil >= 2 {
            return ext("ta");
        }
        None
    }

    /// Catalan on a call in Spain: the word lists have none for it and read it as
    /// Spanish, whose small words it shares.
    fn catalan(&self, said: &str) -> Option<Lang> {
        if !self.base.contains(&Spoken::Lang(Lang::Es)) {
            return None;
        }
        let said = said.to_lowercase();
        let words: Vec<&str> = said.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
        let hits = words.iter().filter(|w| CATALAN.contains(w)).count();
        if hits >= 3 && hits * 5 >= words.len() {
            return crate::locale::Ext::from_code("ca").map(Lang::Ext);
        }
        None
    }

    /// The call's language is settled and this turn has words of it among those
    /// of another script ("Perfect يا بعد حيلي، goodbye."): people who mix two
    /// languages have not changed over, and the call does not go back and forth.
    fn mixes_own(&self, said: &str) -> bool {
        use bageo_packs::data::Script;
        let Some(now) = self.lang().filter(|_| self.settled) else { return false };
        let total = said.chars().filter(|c| c.is_alphabetic()).count();
        let latin = said.chars().filter(|c| c.is_alphabetic() && script_of_letter(*c) == Some(Script::Latin)).count();
        if now.is_core() && crate::urgency::is_latin_lang(now) {
            let bye = said.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| LATIN_GREETINGS.contains(&w) || w == "goodbye");
            return total - latin >= PART_MIN && (bye || crate::urgency::latin_words_of(said, now) >= 1);
        }
        let Lang::Ext(e) = now else { return false };
        let own = said.chars().filter(|c| c.is_alphabetic() && script_of_letter(*c) == Some(e.script())).count();
        e.script() != Script::Latin && total - own >= PART_MIN && own >= PART_MIN && own * 3 >= total
    }

    /// A language the reader named, as this call holds it. Malay and Indonesian
    /// share most words, and the reader has only an Indonesian list, so a Malay
    /// sentence comes back as Indonesian. A call whose base includes Malay and
    /// not Indonesian (a Malaysia number or SIM) holds that sentence in Malay.
    /// An Indonesia call keeps Indonesian.
    fn as_region_language(&self, heard: Lang) -> Lang {
        let (Some(ms), Some(id)) = (
            crate::locale::Ext::from_code("ms").map(Lang::Ext),
            crate::locale::Ext::from_code("id").map(Lang::Ext),
        ) else {
            return heard;
        };
        let malay_call = self.base.contains(&Spoken::Lang(ms)) && !self.base.contains(&Spoken::Lang(id));
        if heard == id && malay_call && crate::locales_store::stage(ms) >= crate::locales_store::Stage::Call {
            ms
        } else {
            heard
        }
    }

    /// A finished turn of the caller's. Returns the call's new language when it
    /// changed. A plain request for a language takes the call there at once; a
    /// turn in two scripts is read part by part, in order.
    ///
    /// The first turn that has content (a whole sentence read clearly, not a
    /// greeting or a few words) moves the call at once when it is in a single
    /// language, the call is still the opening's guess, and following others
    /// is on. Five things do not: a later turn (two in a row, as before);
    /// two languages in one turn ([script_parts]); a turn that is only the
    /// carrier's warning (never passed here: [crate::gemini_live] keeps those
    /// out); a greeting or a word or two; the setting `reply_in_caller_language`
    /// off. A language this cannot read (Taiwanese, Hakka) is not switched to.
    pub fn caller_turn(&mut self, said: &str) -> Option<Spoken> {
        self.turns += 1;
        self.unsure_first = None;
        let before = self.now;
        let asked = asks_for_language(said)
            .map(|l| self.requested(l))
            .filter(|s| self.may_take(*s) && !(*s != self.now && self.offered_beside_own(said)));
        self.asked = asked;
        if let Some(s) = asked.or_else(|| self.heard_caller(said)).filter(|s| !self.heard.contains(s)) {
            self.heard.push(s);
        }
        if let Some(asked) = asked {
            self.now = asked;
            self.pending = None;
            self.settled = true;
            return (self.now != before).then_some(self.now);
        }
        // One or two stray words (a "Sí", an "Oi", 「喂」) say nothing about the language.
        // They are not the first turn with content.
        if words_or_letters(said) < SHORT_TURN_WORDS && said.chars().filter(|c| c.is_alphabetic()).count() < PART_MIN {
            return None;
        }
        // Nor do hellos (「여보세요」, 「もしもし」, "Hola, buenas"), even read clearly;
        // one of another language than the pending one breaks the row. A hello is
        // not the first turn with content either.
        if greeting_only(said) {
            self.forget_pending_unless(said);
            return None;
        }
        if self.mixes_own(said) {
            self.pending = None;
            return None;
        }
        let opening_guess = !self.content_seen && !self.settled;
        // Whole clear sentences outside the base, in this turn: two different
        // languages in one turn are no evidence for either.
        let mut outside: Option<Spoken> = None;
        let mut mixed = false;
        let parts = script_parts(said);
        // Beside a whole sentence, a greeting or a word or two in another
        // script (「السلام عليكم」 before English) tells nothing.
        // Few words and few letters: Thai and the like write a sentence in one.
        let stray = |p: &str| {
            greeting_only(p)
                || (words_or_letters(p) < SHORT_TURN_WORDS
                    && p.chars().filter(|c| c.is_alphabetic()).count() < 2 * SENTENCE_MIN_OTHER)
        };
        let beside_sentence = parts.len() > 1 && parts.iter().any(|p| !stray(p) && whole_sentence(p));
        for part in parts {
            if beside_sentence && stray(part) {
                continue;
            }
            if let Some(heard) = self.caller_part(part) {
                match outside {
                    Some(o) if o != heard => mixed = true,
                    _ => outside = Some(heard),
                }
            }
        }
        // The opening is still a guess, this is the first turn with content, and
        // it is one whole clear sentence: the call moves now. A base language
        // already moved in [Self::caller_part]. Later turns keep the two-turn rule.
        let switch_now = opening_guess && !self.settled && !mixed && self.follow_others && whole_sentence(said);
        match outside {
            _ if mixed => self.pending = None,
            Some(heard) if self.pending == Some(heard) && self.pending_turn < self.turns => {
                self.now = heard;
                self.pending = None;
                self.settled = true;
            }
            Some(heard) if switch_now => {
                self.now = heard;
                self.pending = None;
                self.settled = true;
            }
            Some(heard) => {
                self.pending = Some(heard);
                self.pending_turn = self.turns;
            }
            None => {}
        }
        // Only a whole sentence read clearly is the first turn with content: a few
        // words or a line not read clearly before it leave the opening a guess.
        if whole_sentence(said) && (outside.is_some() || mixed || self.settled) {
            self.content_seen = true;
        } else if opening_guess && self.follow_others && !self.settled && self.now == before {
            self.unsure_first = self.unsure_line(said);
        }
        if opening_guess && self.follow_others && self.now == before && self.heard_caller(said) == Some(before) {
            self.opening_heard_at = Some(self.turns);
        }
        (self.now != before).then_some(self.now)
    }

    /// Wait for any late transcript before reading the caller's next turn.
    pub(crate) fn expects_opening_followup(&self) -> bool {
        self.opening_heard_at == Some(self.turns)
    }

    /// The first line may have been transcribed in the wrong language. On the
    /// next turn, matching whole sentences excuse this reply alone.
    pub(crate) fn reply_matches_opening_followup(&self, caller: &str, reply: &str) -> bool {
        let Some(opening_turn) = self.opening_heard_at else { return false };
        if self.turns != opening_turn + 1 || self.now != self.base[0] || self.asked.is_some() {
            return false;
        }
        // Two unidentified languages are not evidence that they are the same.
        match self.heard_caller(caller) {
            Some(heard @ Spoken::Lang(_)) if heard != self.now => self.heard_caller(reply) == Some(heard),
            _ => false,
        }
    }

    /// The language `said` is clearly in, when it is one whole sentence in a
    /// single language and not a greeting or a word or two. None when it does
    /// not tell. Does not move the call: answering and errands still follow
    /// [Self::caller_turn]. The same reading as that ([Self::clear]): a language
    /// this cannot read (Taiwanese, Hakka, Cantonese as its own language) is
    /// not one. A language the translations do not carry to the call stage is
    /// [Spoken::Other].
    pub fn heard_caller(&self, said: &str) -> Option<Spoken> {
        if words_or_letters(said) < SHORT_TURN_WORDS && said.chars().filter(|c| c.is_alphabetic()).count() < PART_MIN {
            return None;
        }
        if greeting_only(said) || !whole_sentence(said) {
            return None;
        }
        let mut heard = None;
        let mut mixed = false;
        for part in script_parts(said) {
            if let Some(h) = self.clear(part) {
                match heard {
                    Some(o) if o != h => mixed = true,
                    _ => heard = Some(h),
                }
            }
        }
        if mixed { None } else { heard }
    }

    /// One part of a caller turn. The call's language keeps it (and forgets a
    /// pending one); a base language takes the call at once; a whole clear
    /// sentence in another language is returned, to wait for a second turn.
    fn caller_part(&mut self, said: &str) -> Option<Spoken> {
        let Some(heard) = self.clear(said) else {
            self.forget_pending_unless(said);
            return None;
        };
        if heard == self.now {
            self.pending = None;
            self.settled = true;
            return None;
        }
        let of_base = self.base.contains(&heard);
        if of_base && !self.leaves_own(heard) {
            self.now = heard;
            self.pending = None;
            self.settled = true;
            return None;
        }
        ((self.follow_others || of_base) && whole_sentence(said)).then_some(heard)
    }

    /// `said` offers the call's own language or another one (a guide "speaking
    /// Russian or English?"): that asks the AI for no other language.
    fn offered_beside_own(&self, said: &str) -> bool {
        let Some(now) = self.lang() else { return false };
        let said = said.to_lowercase();
        ["или ", " or ", " oder ", " ou ", " o ", "還是", "还是"].iter().any(|w| said.contains(w))
            && LANGUAGE_NAMES.iter().any(|(code, names)| {
                Lang::parse_any(code) == Some(now) && names.iter().any(|n| said.contains(n))
            })
    }

    /// Words that count for no language but read as another one than the
    /// pending one: it is no longer in a row.
    fn forget_pending_unless(&mut self, said: &str) {
        if let Some(pending) = self.pending {
            if let Some(r) = crate::urgency::read_language(said) {
                if Spoken::Lang(self.same_variant(r.lang)) != pending {
                    self.pending = None;
                }
            }
        }
    }

    /// A finished turn of the AI's (its speech-to-text): the drift to remind it
    /// of, when its turn is clearly in another core language than the call's,
    /// and reminders are left. `can_tell`: a reminder can go now; otherwise
    /// nothing is counted.
    pub fn ai_turn(&mut self, said: &str, can_tell: bool) -> Option<Drift> {
        self.ai_turn_after(said, "", can_tell)
    }

    /// [Self::ai_turn] with `late`: the caller's words that came in after the
    /// AI began this turn (speech-to-text of the caller often lags behind the
    /// reply). Only a language the caller asked for, there or in their last
    /// turn, a base language they spoke clearly there, or one they spoke a
    /// whole clear sentence in before the call was settled ([Self::follows_caller])
    /// is no drift: a language the caller's words only seemed to be in is one.
    pub fn ai_turn_after(&mut self, said: &str, late: &str, can_tell: bool) -> Option<Drift> {
        self.note_ai_turn();
        if !can_tell {
            return None;
        }
        let drift = self.check_drift(said, late)?;
        self.record_drift_sent();
        Some(drift)
    }

    /// Advance the AI turn counter without checking drift (for deferred checks).
    pub(crate) fn note_ai_turn(&mut self) {
        self.ai_turns += 1;
    }

    /// Whether another drift reminder may still be sent on this call.
    pub(crate) fn can_send_drift(&self) -> bool {
        self.drift_notes < DRIFT_NOTES_MAX
    }

    /// Consume one drift reminder slot after the reminder actually went out.
    pub(crate) fn record_drift_sent(&mut self) {
        self.drift_notes = self.drift_notes.saturating_add(1);
    }

    /// Check whether `said` is a language drift against the call's current
    /// language without consuming a reminder slot.
    pub(crate) fn check_drift(&self, said: &str, late: &str) -> Option<Drift> {
        let call = self.lang()?;
        // One or two words: too short to be read as a language ([Self::clear] never
        // does), but the model can still follow a caller's stray "Sí" or "Oi" into
        // it. A greeting or "yes" of another core language than the call's is a drift.
        let short = words_or_letters(said) < SHORT_TURN_WORDS;
        let kept = self.kept_script(said, call);
        let ai = if short {
            // Words like "Ja" or "Hallo" belong to several languages (Dutch, Swedish,
            // Romanian…): on a call in one without a setting, a short word is no drift.
            if matches!(call, Lang::Ext(_)) {
                return None;
            }
            short_word_lang(said).filter(|l| !(l.is_zh() && call.is_zh()))?
        } else if let Some(kept) = kept {
            kept
        } else {
            match self.clear(said)? {
                Spoken::Lang(l) => l,
                Spoken::Other => return None,
            }
        };
        // Only a turn in a core language is a drift: another language read from
        // its letters may be the call's own told apart wrong. The prompt's or the
        // opening's language in a script of its own cannot be.
        if !ai.is_core() && ai != self.prompt && kept != Some(ai) {
            return None;
        }
        let ai_s = Spoken::Lang(ai);
        if ai == call || self.asked == Some(ai_s) || self.late_moves_to(late, ai_s) || self.follows_caller(late, ai_s) {
            return None;
        }
        // Close Latin languages share short words (a Spanish line can score a
        // point of Portuguese): a drift between them needs a clear margin.
        if !short
            && call.is_core()
            && crate::urgency::is_latin_lang(ai)
            && crate::urgency::is_latin_lang(call)
            && crate::urgency::latin_margin(said, ai, call) < 2
        {
            return None;
        }
        if !self.can_send_drift() {
            return None;
        }
        Some(Drift { ai, call, turn: self.ai_turns })
    }

    /// The prompt's language or the opening's, when it has no setting and `said` is a
    /// line in its script while the call is held in a language of another script
    /// (Sinhala on a call now in Tamil, Hebrew on one now in Arabic).
    fn kept_script(&self, said: &str, call: Lang) -> Option<Lang> {
        use bageo_packs::data::Script;
        let call_script = match call {
            Lang::Ext(e) => Some(e.script()),
            l if l.is_zh() || matches!(l, Lang::Ja | Lang::Ko) => None,
            _ => Some(Script::Latin),
        };
        let opening = match self.base[0] {
            Spoken::Lang(l) => Some(l),
            Spoken::Other => None,
        };
        let heard = ext_script_of(said)?;
        std::iter::once(self.prompt).chain(opening).find(|l| matches!(l, Lang::Ext(e) if call_script != Some(e.script()) && e.script() == heard))
    }

    /// The caller's late words (`late`) ask for `to`, or are a clear line in
    /// it that takes the call there at once (a base language): the move comes
    /// with their next turn.
    fn late_moves_to(&self, late: &str, to: Spoken) -> bool {
        if late.trim().is_empty() || !self.may_take(to) {
            return false;
        }
        if asks_for_language(late).map(|l| self.requested(l)) == Some(to) {
            return true;
        }
        self.base.contains(&to) && !self.leaves_own(to) && script_parts(late).into_iter().any(|p| self.clear(p) == Some(to))
    }

    /// The AI answers in `to`, the language of the caller's whole clear
    /// sentence that waits for a second one (in their last turn, or in their
    /// late words), or of the few words they said before their first whole one
    /// ([Self::unsure_line]), while the call is still in the opening's guess:
    /// the caller has not spoken its language yet. Once they have, one line of another
    /// language may be misheard, and the AI is told until a second one comes.
    fn follows_caller(&self, late: &str, to: Spoken) -> bool {
        if !self.follow_others || self.settled {
            return false;
        }
        self.pending == Some(to) || self.unsure_first == Some(to) || self.late_pending(late) == Some(to)
    }

    /// The language of a caller line that came before their first whole clear
    /// sentence and moved nothing ("Is Alex there?", 「田中さんは？」): one
    /// script, three words or letters at least besides greetings and "yes",
    /// none of it in the call's language.
    fn unsure_line(&self, said: &str) -> Option<Spoken> {
        if script_parts(said).len() != 1 || content_words(said) < SHORT_TURN_WORDS {
            return None;
        }
        let heard = Spoken::Lang(self.same_variant(crate::urgency::read_language(said)?.lang));
        (heard != self.now && self.may_take(heard)).then_some(heard)
    }

    /// The language the caller's late words would move the call to, or leave
    /// pending, read by [Self::caller_turn] itself on a copy of the call (the
    /// same rules: a first whole clear sentence, then two in a row, no hellos
    /// or stray words, one language only); none when they also speak the call's
    /// language there.
    fn late_pending(&self, late: &str) -> Option<Spoken> {
        if late.trim().is_empty() {
            return None;
        }
        let mut after = self.clone();
        let before = after.now;
        after.caller_turn(late);
        if after.now != before {
            return Some(after.now);
        }
        after.pending.filter(|_| !after.settled)
    }
}

/// What words the lists cannot name are ([CallLanguage::local_words]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Local {
    /// The language of the place.
    Is(Lang),
    /// One of the place's or none of them: not told.
    Unsure,
    No,
}

/// Words of `own`, a language with no word list, may read as `listed`.
pub(crate) fn close_to(own: &str, listed: &str) -> bool {
    matches!(
        (own, listed),
        ("af", "nl") | ("nb" | "no" | "nn", "da" | "sv") | ("is" | "fo", "da") | ("sk", "cs") | ("ms", "id") | ("gl", "it") | ("mo", "ro")
    )
}

/// Everyday words of Hindi and Urdu as they are written in Latin letters, none
/// of them an English word.
const ROMAN_HINDI: &[&str] = &[
    "hai", "hain", "hoon", "hun", "mein", "nahi", "nahin", "aap", "aapka", "aapke", "aapki", "aapko", "kya", "mujhe", "hum", "humein", "unhe", "raha",
    "rahi", "rahe", "ka", "ki", "ke", "ko", "kar", "karein", "karna", "karunga", "karungi", "toh", "bhi", "ji", "kab", "koi", "kuch", "lekin", "agar",
    "theek", "thik", "accha", "achha", "haan", "yahan", "wahan", "abhi", "baat", "bahut", "kripya", "kijiye", "kijiyega", "dijiye", "dijiyega",
    "namaste", "dhanyavaad", "shukriya", "wala", "tha", "thi", "sakte", "sakta", "sakti", "chahiye", "samajh", "jaldi",
    "ye", "yeh", "wo", "woh", "bas", "ab", "aur", "liye", "kiya", "batane", "batana", "bilkul", "yahi", "rakhta", "rakhti", "rakh", "kal", "subah", "baje",
    "bhoolna", "bhai", "gayi", "gaya", "lena", "apni", "apna", "badhiya",
];

/// How many of the words of `said` are Hindi or Urdu in Latin letters.
pub(crate) fn hindi_words(said: &str) -> usize {
    said.to_lowercase().split(|c: char| !c.is_alphabetic()).filter(|w| ROMAN_HINDI.contains(w)).count()
}

/// English words as Bengali letters write them; no borrowed ones (phone,
/// number, please), which Bengali speakers say too.
const ENGLISH_IN_BENGALI: &[&str] = &[
    "আই", "ইউ", "দ্য", "দ্যা", "দ্যাট", "দিস", "ইজ", "এম", "টু", "ফর", "অফ", "আস", "মি", "হিম", "ক্যান", "কুড", "উড", "উইল", "হ্যাভ", "নিড", "জাস্ট", "টেল", "গিভ",
    "গেট", "কাম", "কলিং", "হোয়াট", "টুডে", "টুমোরো", "রিয়েলি",
];

/// The same in Urdu letters, without the Urdu words spelled alike (دی، دس، آئی).
const ENGLISH_IN_URDU: &[&str] = &[
    "ٹو", "ہیز", "ہیو", "ود", "دیم", "ٹیل", "اسک", "آسک", "جسٹ", "اٹس", "اٹ", "دیٹ", "فار", "آف", "کین", "کڈ", "وڈ", "موو", "گاٹ", "ایٹ", "ونس", "مور", "ٹومارو", "کالنگ",
    "ہز",
];

/// The same in Hindi letters.
const ENGLISH_IN_HINDI: &[&str] = &["यू", "द", "इज़", "इज", "फॉर", "टू", "दैट", "दिस", "विल", "कैन", "कुड", "हैव", "जस्ट", "टेल", "नीड", "कॉलिंग", "टुमॉरो"];

/// Everyday words of Arabic as Hebrew letters write them, none of them said in
/// Hebrew (not אהלן, יעני, יאללה).
const ARABIC_IN_HEBREW: &[&str] = &["מרחבא", "מרחבה", "בדי", "אסאל", "איאם", "שכרן", "שוכרן", "כמאן", "לאזם", "מומכן", "ממכן", "הלא", "ענדי", "ענדכ", "יעטיכ"];

/// The consonants of everyday Tamil words (vanakkam, nandri, evvalavu, irukku,
/// onnu) as Sinhala letters write them.
const TAMIL_IN_SINHALA: &[&str] = &["වනකකම", "වණකකම", "නනර", "එවලව", "එවවලව", "ඉරකක", "ඔනඩ"];

/// Everyday words in Devanagari letters, each list without those the ones it is weighed
/// against share: Hindi without what Punjabi says too (है, मैं, नहीं, की), Marathi and Nepali
/// without Hindi's, Punjabi as speech-to-text writes it there.
const IN_DEVANAGARI: &[(&str, &[&str])] = &[
    ("hi", &["क्या", "हूँ", "हूं", "में", "और", "यह", "आप", "आपका", "आपकी", "आपके", "आपको", "हम", "हमारे", "हमारी", "मुझे", "रहा", "रही", "रहे", "चाहिए", "दीजिए", "कीजिए", "बताइए", "बोलिए", "कहिए", "करेंगे", "करूंगा", "सकते", "सकता", "सकती", "लिए", "कितने", "कब"]),
    ("mr", &["आहे", "आहेत", "आहात", "आणि", "मी", "तुम्ही", "तुम्हाला", "तुमचे", "तुमचं", "तुमचा", "काय", "कशी", "कसे", "कधी", "कधीपासून", "कोणता", "कोणती", "सांगा", "सांगू", "नाही", "नाहीये", "करू", "शकते", "शकतो", "शकाल", "हवा", "हवी", "हवे", "पाहिजे", "उद्या", "मधून", "बोलतोय", "मला", "आम्ही", "आमच्या", "त्यांचा", "त्यांची", "त्यांना", "त्यांचे", "साठी", "झाली", "झाला", "वेळ", "नाव", "अहो", "ऐका", "लवकर", "पटपट", "नाहीतर", "चा", "ची", "चे"]),
    ("ne", &["छ", "छन्", "छैन", "छु", "छौं", "हुन्छ", "हजुर", "तपाईं", "तपाईँ", "तपाईंको", "तपाईंलाई", "मलाई", "भन्नुहोस्", "गर्नुहोस्", "गर्न", "सक्छु", "चाहियो", "चाहिन्छ", "भोलि", "र", "मा", "होइन", "हाम्रो", "कति", "बजे"]),
    ("pa", &["दसो", "दस्सो", "तुसी", "तुसीं", "तुहाडा", "तुहाडी", "तुहाडे", "तुहानू", "नू", "नूं", "विच", "दा", "असी", "असीं", "हैगा", "हैगी", "साडे", "साडी", "किन्ने", "कित्थे", "चाहीदा", "चाहीदी", "होर", "कोलों", "कोल"]),
];

/// Everyday words of Catalan that Spanish does not have.
const CATALAN: &[&str] = &[
    "bona", "tarda", "amb", "és", "perquè", "però", "moltes", "gràcies", "mercès", "fins", "aviat", "molt", "bé", "doncs", "truco", "trucar", "trucava", "trucada",
    "truquen", "truquin", "vull", "voldria", "tinc", "aquest", "aquesta", "això", "nom", "senyor", "senyora", "carrer", "avui", "demà", "botiga", "només", "sóc",
    "què", "bon", "teu", "teva", "seva", "gos", "digues", "digui", "anys", "quants", "necessito", "també", "caldria", "podries", "adéu", "plau", "li", "per", "tenim", "puc", "ajudar", "quan",
];

/// `said` without the hellos and one-word answers of [LATIN_GREETINGS].
pub(crate) fn without_greetings(said: &str) -> String {
    said.split_whitespace()
        .filter(|w| !LATIN_GREETINGS.contains(&w.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase().as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Hellos and one-word answers, in Chinese, Japanese and Korean letters…
use crate::core_pack::words::lang_lock::CJK_GREETINGS;

/// Dominant script of `said` when over half its letters belong to one official
/// script, so an extended-language call without its own word-list scorer (such
/// as Hebrew, Greek, Georgian, Armenian, Lao, Burmese, Indic scripts, or plain
/// Latin in Norwegian / Swahili) holds its language instead of dropping to
/// [`Spoken::Other`] on the first full sentence.
fn ext_script_of(said: &str) -> Option<bageo_packs::data::Script> {
    use bageo_packs::data::Script;
    const SCRIPTS: [Script; 21] = [
        Script::Latin,
        Script::Greek,
        Script::Cyrillic,
        Script::Armenian,
        Script::Hebrew,
        Script::Arabic,
        Script::Devanagari,
        Script::Bengali,
        Script::Gurmukhi,
        Script::Gujarati,
        Script::Odia,
        Script::Tamil,
        Script::Telugu,
        Script::Kannada,
        Script::Malayalam,
        Script::Sinhala,
        Script::Thai,
        Script::Lao,
        Script::Myanmar,
        Script::Georgian,
        Script::Ethiopic,
    ];
    let mut counts = [0usize; 21];
    let mut total = 0usize;
    for c in said.chars().filter(|c| c.is_alphabetic()) {
        total += 1;
        let idx = match c as u32 {
            0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF => 0,
            0x0370..=0x03FF | 0x1F00..=0x1FFF => 1,
            0x0400..=0x052F => 2,
            0x0530..=0x058F => 3,
            0x0590..=0x05FF => 4,
            0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF => 5,
            0x0900..=0x097F => 6,
            0x0980..=0x09FF => 7,
            0x0A00..=0x0A7F => 8,
            0x0A80..=0x0AFF => 9,
            0x0B00..=0x0B7F => 10,
            0x0B80..=0x0BFF => 11,
            0x0C00..=0x0C7F => 12,
            0x0C80..=0x0CFF => 13,
            0x0D00..=0x0D7F => 14,
            0x0D80..=0x0DFF => 15,
            0x0E00..=0x0E7F => 16,
            0x0E80..=0x0EFF => 17,
            0x1000..=0x109F => 18,
            0x10A0..=0x10FF | 0x1C90..=0x1CBF | 0x2D00..=0x2D2F => 19,
            0x1200..=0x137F => 20,
            _ => continue,
        };
        counts[idx] += 1;
    }
    let (idx, best) = counts.iter().copied().enumerate().max_by_key(|&(_, n)| n)?;
    (total > 0 && best * 2 > total).then_some(SCRIPTS[idx])
}
/// The script of one letter, Chinese, Japanese and Korean included.
pub(crate) fn script_of_letter(c: char) -> Option<bageo_packs::data::Script> {
    use bageo_packs::data::Script;
    match c as u32 {
        0x3040..=0x30FF => Some(Script::Japanese),
        0x3400..=0x4DBF | 0x4E00..=0x9FFF => Some(Script::Han),
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => Some(Script::Hangul),
        _ => ext_script_of(c.encode_utf8(&mut [0; 4])),
    }
}

/// The script most letters of `said` are in, and how many are.
pub(crate) fn main_script(said: &str) -> Option<(bageo_packs::data::Script, usize)> {
    let mut counts: Vec<(bageo_packs::data::Script, usize)> = Vec::new();
    for s in said.chars().filter(|c| c.is_alphabetic()).filter_map(script_of_letter) {
        match counts.iter_mut().find(|(k, _)| *k == s) {
            Some((_, n)) => *n += 1,
            None => counts.push((s, 1)),
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n)
}
/// …and in Latin letters.
use crate::core_pack::words::lang_lock::LATIN_GREETINGS;

/// `said` holds hellos and one-word answers only ([CJK_GREETINGS],
/// [LATIN_GREETINGS]): 「여보세요」, 「もしもし」, "Hola, buenas", "Guten Tag".
fn greeting_only(said: &str) -> bool {
    let lower = said.to_lowercase();
    let mut rest = lower.clone();
    for g in *CJK_GREETINGS {
        rest = rest.replace(g, " ");
    }
    let words: Vec<&str> = rest
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    (rest != lower || !words.is_empty()) && words.iter().all(|w| LATIN_GREETINGS.contains(w))
}

/// A whole sentence, not a word or two: enough Latin words or letters.
fn whole_sentence(said: &str) -> bool {
    let (mut cjk, mut other) = (0, 0);
    for c in said.chars() {
        match script_of(c) {
            Some(Script::Cjk) => cjk += 1,
            Some(Script::Other) => other += 1,
            _ => {}
        }
    }
    latin_words(said) >= SENTENCE_MIN_WORDS || cjk >= SENTENCE_MIN_CJK || other >= SENTENCE_MIN_OTHER
}

/// Names of languages a caller may ask for, by language code: in English and
/// the language itself, in the core languages' words for it.
use crate::core_pack::words::lang_lock::LANGUAGE_NAMES;

/// Words that make a clause with a language's name in it a request: speak,
/// talk, please, switch, understand…, in the core languages and a few others.
use crate::core_pack::words::lang_lock::REQUEST_WORDS;

/// The word before a language's name that asks for it: "in English", "en
/// español", "auf Deutsch", "em português".
use crate::core_pack::words::lang_lock::REQUEST_BEFORE;

/// A "not" before a name in Latin or Cyrillic letters: that name is not asked
/// for ("I don't speak Chinese").
use crate::core_pack::words::lang_lock::NEGATION_WORDS;
/// "No" and "ne" also open a turn on their own ("No, can you speak English?"
/// with the comma lost): they only count this close to the verb or the name.
use crate::core_pack::words::lang_lock::NEGATION_NEAR_ONLY;
const NEGATION_NEAR_WORDS: usize = 2;
/// A "not" right before a name in Chinese letters (「我不會講英文」, 「我不要講英文」),
/// or asking how to say something (「怎麼用英文說」): that name is not asked for.
use crate::core_pack::words::lang_lock::NEGATION_BEFORE_NAME;
/// Chinese "A or not A" questions (「你能不能講英文」「你講不講英文」): a request, not a "not".
use crate::core_pack::words::lang_lock::A_NOT_A;
/// The same right after a name: Japanese and Korean put their "not" there
/// (「英語は話せません」, 「영어 못해요」, 「영어로 말하지 마세요」), and 「這個用英文怎麼說」.
use crate::core_pack::words::lang_lock::NEGATION_AFTER_NAME;
/// Japanese 「〜ませんか」 after a name asks politely (「英語で話せませんか」), with
/// one of these verbs of speaking or being able to.
use crate::core_pack::words::lang_lock::JA_POLITE_ASK;
use crate::core_pack::words::lang_lock::JA_ASK_VERBS;

/// Around a name in Chinese, Japanese, Korean or Thai letters, a request on
/// its own: right before it (「請用中文」「พูดภาษาไทย」), right after it
/// (「英語でお願い」「영어 할 줄 아세요」).
use crate::core_pack::words::lang_lock::STRONG_BEFORE;
use crate::core_pack::words::lang_lock::STRONG_AFTER;
/// The same, only with a request or a question in the clause (「你會講中文嗎」,
/// 「中文可以嗎」, 「영어로 말해 주세요」): 「他說英文名字叫 Tom」 asks nothing.
use crate::core_pack::words::lang_lock::WEAK_BEFORE;
use crate::core_pack::words::lang_lock::WEAK_AFTER;
use crate::core_pack::words::lang_lock::REQUEST_CUES;

/// The language a caller plainly asks the AI to speak ("Can you speak English?",
/// "English, please", 「可以講中文嗎」, 「英語でお願いします」, 「영어로 해 주세요」,
/// "¿Habla español?"); a name with a "not" of its own is not asked for ("I
/// don't speak Chinese" asks for nothing, "I don't speak Chinese can you speak
/// English" for English). The last such clause counts. A turn that
/// is only a language's name ("English?", 「中文。」) asks for it too.
pub fn asks_for_language(said: &str) -> Option<Lang> {
    let said = said.replace('’', "'").to_lowercase();
    let short_turn = words_or_letters(&said) <= 3;
    clauses(&said)
        .into_iter()
        .rev()
        .find_map(|c| clause_asks(c, short_turn))
        .and_then(Lang::parse_any)
}

/// `said` (lower case) cut after each mark that ends a clause; the mark stays.
fn clauses(said: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in said.char_indices() {
        if matches!(c, '.' | ',' | ';' | '!' | '?' | '。' | '，' | '；' | '！' | '？' | '、' | '¿' | '¡') {
            let end = i + c.len_utf8();
            out.push(&said[start..end]);
            start = end;
        }
    }
    out.push(&said[start..]);
    out.into_iter().filter(|c| c.chars().any(char::is_alphabetic)).collect()
}

/// Characters before and after a name in Chinese, Japanese, Korean or Thai
/// letters that a "not" of its own is looked for in (「我不會講中文」,
/// 「英語は話せません」), up to the name before or after it.
const NEGATION_BEFORE_CHARS: usize = 6;
const NEGATION_AFTER_CHARS: usize = 8;

/// Words of Latin or Cyrillic letters before a name that a "not" of its own is
/// looked for in: from this many before the verb that goes with it ("I don't
/// want to speak English"), else before the name.
const NEGATION_BEFORE_WORDS: usize = 4;

/// A language's name of Latin or Cyrillic words ("english", "tiếng việt",
/// "bahasa indonesia").
fn is_latin_name_text(name: &str) -> bool {
    name.chars().all(|c| (c.is_alphabetic() || c == ' ') && !is_cjk_or_thai(c))
}

/// A word that is a language's name in Latin or Cyrillic letters, or the last
/// word of one of several words ("indonesia" of "bahasa indonesia").
fn is_latin_name(w: &str) -> bool {
    LANGUAGE_NAMES.iter().any(|(_, names)| {
        names
            .iter()
            .any(|n| *n == w || (n.contains(' ') && is_latin_name_text(n) && n.rsplit(' ').next() == Some(w)))
    })
}

/// Chinese 「能不能」「講不講」… (an "A or not A" question) in `s` as 「？」, so
/// their 「不能」「不講」 count as no "not". One right after a 「不」 is a "not"
/// said twice (「不用不用講英文」) and stays.
fn mark_a_not_a(s: &str) -> String {
    A_NOT_A.iter().fold(s.to_string(), |s, q| {
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(i) = rest.find(q) {
            out.push_str(&rest[..i]);
            if out.ends_with('不') {
                out.push_str(q);
            } else {
                out.push('？');
            }
            rest = &rest[i + q.len()..];
        }
        out.push_str(rest);
        out
    })
}

/// A "not" in a question that asks rather than refuses, at `words[i]`: "Can't
/// you speak English?", "¿No habla inglés?", "Você não fala inglês?", "Vous ne
/// parlez pas français ?", "Können Sie nicht Deutsch sprechen?".
fn asking_not(words: &[&str], i: usize) -> bool {
    let next = |n: usize| words.get(i + n).copied().unwrap_or("");
    let prev = |n: usize| i.checked_sub(n).map_or("", |k| words[k]);
    match words[i] {
        "can't" | "cant" | "cannot" | "don't" | "dont" | "couldn't" | "wouldn't" | "won't" => {
            matches!(next(1), "you" | "u") && matches!(next(2), "speak" | "talk")
        }
        "no" => matches!(next(1), "habla" | "hablas" | "hablan" | "puede" | "puedes" | "pueden" | "sabe" | "sabes"),
        "não" | "nao" => matches!(next(1), "fala" | "falas" | "falam" | "pode" | "podes" | "sabe"),
        "ne" => matches!(prev(1), "vous" | "tu") && matches!(next(1), "parlez" | "parles"),
        "pas" => matches!(prev(1), "parlez" | "parles") && prev(2) == "ne" && matches!(prev(3), "vous" | "tu"),
        "nicht" => matches!(prev(1), "sie" | "du") && matches!(prev(2), "können" | "kannst" | "sprechen" | "sprichst"),
        _ => false,
    }
}

/// Words after a name that make the clause a request though it has no
/// question mark ("Can't you speak English please").
use crate::core_pack::words::lang_lock::ASK_AFTER_WORDS;

/// Where each language name in Chinese, Japanese, Korean or Thai letters
/// stands in `clause` (byte ranges).
fn cjk_name_spans(clause: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = LANGUAGE_NAMES
        .iter()
        .flat_map(|(_, names)| names.iter())
        .filter(|n| !is_latin_name_text(n))
        .flat_map(|n| clause.match_indices(*n).map(|(i, m)| (i, i + m.len())))
        .collect();
    spans.sort_unstable();
    spans
}

/// Words that may follow a language's name when it is what they ask to hear
/// ("English with me", "English if possible"). Anything else after a name that no
/// verb of speaking goes with is a thing it describes ("the Chinese teacher").
const AFTER_ASKED: &[&str] = &[
    "please", "with", "to", "for", "because", "instead", "so", "and", "or", "if", "now", "then", "but", "here", "is", "would", "can", "could", "will",
    "do", "me", "you", "i", "we", "thanks", "thank", "maybe", "por", "favor", "conmigo", "si", "y", "o", "pero", "puede", "s'il", "s", "avec", "si", "et",
    "speaker", "speakers", "speaking", "only", "from", "going", "kann", "spricht", "ou", "mais", "bitte", "mit", "und", "oder", "aber", "wenn", "reden", "comigo", "com", "se", "e", "ou", "mas", "per", "được", "không", "nhé", "ya", "saja",
];

/// "Class of Spanish, please": the thing before the name is what they want.
const OF_WORDS: &[&str] = &["of", "de", "del", "du", "di", "da", "do", "von"];

/// The name at `words[at]` (`len` words) only describes something: no verb of
/// speaking or "in" stands right before it, and a thing follows it, or it is what
/// something else is of.
fn latin_mention(words: &[&str], at: usize, len: usize) -> bool {
    let polite = |w: &str| ASK_AFTER_WORDS.contains(&w);
    let speaks = |w: &str| REQUEST_WORDS.contains(&w) && !polite(w);
    let before = at.checked_sub(1).map(|i| words[i]);
    let next = words.get(at + len).copied();
    if before.is_some_and(|w| speaks(w) || REQUEST_BEFORE.contains(&w)) || next.is_some_and(|w| REQUEST_WORDS.contains(&w) && !polite(w)) {
        return false;
    }
    match next {
        Some(w) if !AFTER_ASKED.contains(&w) => true,
        _ => before.is_some_and(|w| OF_WORDS.contains(&w)) && !words.iter().any(|w| speaks(w)),
    }
}

/// Right after a name in Chinese letters: what the name describes, or what is done in
/// that language that is no talk with the caller.
const CJK_THINGS: &[&str] = &[
    "的", "課", "课", "老師", "老师", "教師", "教师", "先生", "班", "版", "菜單", "菜单", "名字", "姓名", "導遊", "导游", "上課", "上课", "授課", "授课", "教學", "教学",
    "教", "寫", "写", "填", "考試", "考试", "メニュー", "の先生", "のメニュー", "の授業",
];
/// Put into that language, right before the name.
const CJK_INTO: &[&str] = &["翻成", "翻譯成", "翻译成", "翻到", "寫成", "写成"];
/// Somebody else who speaks it.
const CJK_OTHERS: &[&str] = &[
    "老師", "老师", "教練", "教练", "店員", "店员", "員工", "员工", "同事", "醫生", "医生", "他", "她", "他們", "她們", "他们", "她们", "孩子", "小孩", "女兒", "女儿", "兒子", "儿子",
];

/// The same for a name in Chinese, Japanese, Korean or Thai letters, by what is
/// around it.
fn cjk_mention(before: &str, after: &str) -> bool {
    let after = after.trim_start();
    // 「請講英文的人來接」, 「可以請他說英文嗎」: they ask for somebody who speaks it.
    let asked = before.replace("請問", "").replace("请问", "");
    let someone = ["的人", "的客服", "的同事"].iter().any(|w| after.starts_with(w));
    if asked.contains(['請', '请']) && (someone || !after.starts_with('的')) && !CJK_THINGS[1..].iter().any(|w| after.starts_with(w)) {
        return false;
    }
    if someone && ["找", "要", "可以"].iter().any(|w| asked.contains(w)) {
        return false;
    }
    if CJK_THINGS.iter().any(|w| after.starts_with(w)) || CJK_INTO.iter().any(|w| before.ends_with(w)) {
        return true;
    }
    // 「老師會說日文嗎」, 「老師跟我講英文嗎」.
    let mut who = before;
    for w in ["說", "说", "講", "讲", "用", "會", "会", "跟我", "和我", "都", "也"] {
        who = who.strip_suffix(w).unwrap_or(who);
    }
    if who.len() < before.len() && CJK_OTHERS.iter().any(|w| who.ends_with(w)) {
        return true;
    }
    // 「日本語で話している先生」, 「영어로 된 메뉴」.
    if ["で話している", "で話してる", "で話していた", "でしゃべっている"].iter().any(|w| after.starts_with(w)) {
        return true;
    }
    let made = after.strip_prefix("으로").or_else(|| after.strip_prefix('로')).map(str::trim_start);
    made.is_some_and(|rest| ["된", "되어", "쓴", "쓰인", "적힌", "만든", "설명된", "수업"].iter().any(|w| rest.starts_with(w)))
}

/// Plain requests in words the lists do not have, with nothing left after the name:
/// "Can you do English?", 「換英文」, 「講英文啦」, 「英語にしてください」.
fn asks_in_other_words(before: &str, after: &str, latin: Option<(&[&str], usize, usize)>) -> bool {
    if let Some((words, at, len)) = latin {
        let last = words[at + len..].iter().all(|w| ASK_AFTER_WORDS.contains(w) || *w == "instead");
        return last && at.checked_sub(1).is_some_and(|i| matches!(words[i], "do" | "prefer"));
    }
    let bare = |s: &str| s.chars().all(|c| !c.is_alphabetic() || "啦吧喔哦好了嗎吗".contains(c));
    let changed = ["換成", "换成", "換", "换"].iter().find_map(|w| before.strip_suffix(w));
    if changed.is_some_and(|rest| matches!(rest.trim(), "" | "請" | "请" | "可以" | "能不能")) && bare(after) {
        return true;
    }
    if matches!(before.trim(), "講" | "讲" | "說" | "说" | "用") && after.trim_start().starts_with(['啦', '吧']) && bare(after) {
        return true;
    }
    let after = after.trim_start();
    after.strip_prefix("で対応して").or_else(|| after.strip_prefix("にして")).is_some_and(|rest| ["くださ", "もらえ", "いただけ", "ほしい"].iter().any(|w| rest.starts_with(w)))
}

/// The language code a clause (lower case) asks for. A "not" counts for the
/// name it goes with only: in 「我不會講中文可以講英文嗎」 or "I don't speak
/// Chinese can you speak English", English is asked for.
fn clause_asks(clause: &str, short_turn: bool) -> Option<&'static str> {
    let words: Vec<&str> = clause
        .split(|c: char| !(c.is_alphabetic() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let question = clause.trim_end().ends_with(['?', '？']);
    let request_word = words.iter().any(|w| REQUEST_WORDS.contains(w));
    let cue = question || REQUEST_CUES.iter().any(|m| clause.contains(*m));
    let spans = cjk_name_spans(clause);
    for (code, names) in *LANGUAGE_NAMES {
        for &name in names.iter() {
            let asked = if is_latin_name_text(name) {
                // Words of Latin or Cyrillic letters ("english", "tiếng việt").
                let name_words: Vec<&str> = name.split_whitespace().collect();
                let Some(at) = words.windows(name_words.len()).position(|w| w == name_words.as_slice()) else { continue };
                let extra = name_words.len() - 1;
                // The "not" before this name: from a little before its verb, after
                // the name before it ("Ich spreche kein Englisch, können wir Deutsch…").
                let after_name = words[..at].iter().rposition(|w| is_latin_name(w)).map_or(0, |i| i + 1);
                let anchor = words[..at].iter().rposition(|w| REQUEST_WORDS.contains(w)).unwrap_or(at);
                let from = anchor.saturating_sub(NEGATION_BEFORE_WORDS).max(after_name);
                let near = anchor.saturating_sub(NEGATION_NEAR_WORDS);
                // "Can't you speak English?" asks: its "not" refuses nothing.
                let asking = question || words[at + name_words.len()..].iter().any(|w| ASK_AFTER_WORDS.contains(w));
                if words[from..at].iter().enumerate().any(|(i, w)| {
                    NEGATION_WORDS.contains(w)
                        && (from + i >= near || !NEGATION_NEAR_ONLY.contains(w))
                        && !(asking && asking_not(&words, from + i))
                }) {
                    continue;
                }
                let asks = request_word
                    || (at > 0 && REQUEST_BEFORE.contains(&words[at - 1]))
                    || (question && words.len() <= 3 + extra)
                    || (short_turn && words.len() <= 2 + extra);
                let len = name_words.len();
                (asks && !latin_mention(&words, at, len)) || asks_in_other_words("", "", Some((words.as_slice(), at, len)))
            } else {
                let Some(at) = clause.find(name) else { continue };
                let end = at + name.len();
                let before = clause[..at].trim_end();
                let after = &clause[end..];
                // The "not" around this name, up to the names next to it.
                let prev_end = spans.iter().filter(|s| s.1 <= at).map(|s| s.1).max().unwrap_or(0);
                let next_start = spans.iter().filter(|s| s.0 >= end).map(|s| s.0).min().unwrap_or(clause.len());
                // 「能不能」「會不會」「講不講」 ask; their 「不能」「不會」「不講」 are
                // no "not" (marked before the characters are counted).
                let marked_before = mark_a_not_a(&clause[prev_end..at]);
                let a_not_a = marked_before.contains('？');
                let near_before: String = {
                    let b: Vec<char> = marked_before.chars().collect();
                    b[b.len().saturating_sub(NEGATION_BEFORE_CHARS)..].iter().collect()
                };
                let mut near_after: String = clause[end..next_start].chars().take(NEGATION_AFTER_CHARS).collect();
                // 「〜ませんか」 asks politely; its 「ません」 is no "not".
                let polite = near_after.contains(*JA_POLITE_ASK);
                if polite {
                    near_after = near_after.replace(*JA_POLITE_ASK, "？");
                }
                let polite_ask = polite && JA_ASK_VERBS.iter().any(|v| near_after.contains(v));
                if NEGATION_BEFORE_NAME.iter().any(|m| near_before.contains(m))
                    || NEGATION_AFTER_NAME.iter().any(|m| near_after.contains(m))
                {
                    continue;
                }
                let cue = cue || a_not_a || polite;
                let asks = request_word
                    || polite_ask
                    || STRONG_BEFORE.iter().any(|m| before.ends_with(*m))
                    || STRONG_AFTER.iter().any(|m| after.starts_with(*m))
                    || (cue
                        && (WEAK_BEFORE.iter().any(|m| before.ends_with(*m))
                            || WEAK_AFTER.iter().any(|m| after.starts_with(*m))))
                    || (question && words_or_letters(clause) <= words_or_letters(name) + 2)
                    || (short_turn && clause.chars().filter(|c| c.is_alphabetic()).count() <= name.chars().count());
                (asks && !cjk_mention(before, after)) || asks_in_other_words(before, after, None)
            };
            if asked {
                return Some(code);
            }
        }
    }
    None
}

fn is_cjk_or_thai(c: char) -> bool {
    matches!(script_of(c), Some(Script::Cjk)) || ('\u{0E00}'..='\u{0E7F}').contains(&c)
}

/// One-word greetings and "yes" that only one core language uses ("Sí", "Oi",
/// "Ja", 「はい」, 「喂」).
use crate::core_pack::words::lang_lock::WORDS;

/// The core language of a one-word greeting or "yes" ("Sí", "Oi", "Ja", 「はい」,
/// 「喂」), when it is one only that language uses.
fn short_word_lang(said: &str) -> Option<Lang> {
    let w: String = said
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    WORDS.iter().find(|(_, ws)| ws.contains(&w.as_str())).map(|(l, _)| *l)
}

/// Chinese, Japanese and Korean letters in `said`.
fn cjk_letters(said: &str) -> usize {
    said.chars()
        .filter(|c| matches!(*c as u32, 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF))
        .count()
}

/// Words of Latin letters (or other alphabetic letters below U+2000) in `said`.
fn latin_words(said: &str) -> usize {
    said.split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty() && w.chars().all(|c| c == '\'' || (c.is_alphabetic() && (c as u32) < 0x2000)))
        .count()
}

/// Latin words plus Chinese, Japanese and Korean letters in `said`.
fn words_or_letters(said: &str) -> usize {
    cjk_letters(said) + latin_words(said)
}

/// [words_or_letters] besides hellos and one-word answers ([greeting_only]).
fn content_words(said: &str) -> usize {
    let mut rest = said.to_lowercase();
    for g in *CJK_GREETINGS {
        rest = rest.replace(g, " ");
    }
    let latin = rest
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty() && !LATIN_GREETINGS.contains(w) && latin_words(w) == 1)
        .count();
    cjk_letters(&rest) + latin
}

/// Chinese characters (Japanese kanji too) in said.
fn han_letters(said: &str) -> usize {
    said.chars().filter(|c| matches!(*c as u32, 0x4E00..=0x9FFF)).count()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    /// Chinese, Japanese and Korean letters.
    Cjk,
    Latin,
    /// Any other letters (Thai, Cyrillic, Arabic…).
    Other,
}

fn script_of(c: char) -> Option<Script> {
    match c as u32 {
        0x3040..=0x30FA | 0x30FC..=0x30FF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => {
            Some(Script::Cjk)
        }
        _ if c.is_ascii_alphabetic() => Some(Script::Latin),
        0xC0..=0x24F | 0x1E00..=0x1EFF if c != '\u{D7}' && c != '\u{F7}' => Some(Script::Latin),
        _ if c.is_alphabetic() => Some(Script::Other),
        _ => None,
    }
}

/// A caller turn cut where it goes over from one script to another: each cut
/// starts a run of [PART_MIN] letters (Latin: words) of a script other than
/// the part before it. Stray words of another script ("OK", 「LINE」, a name)
/// stay in the part around them, and a turn in one script is one part.
fn script_parts(said: &str) -> Vec<&str> {
    // Runs of one script: (script, where it starts, its letters or words).
    let mut runs: Vec<(Script, usize, usize)> = Vec::new();
    let mut in_word = false;
    for (i, c) in said.char_indices() {
        let Some(s) = script_of(c) else {
            in_word = false;
            continue;
        };
        let counts = s != Script::Latin || !in_word;
        in_word = s == Script::Latin;
        match runs.last_mut() {
            Some(r) if r.0 == s => r.2 += usize::from(counts),
            _ => runs.push((s, i, 1)),
        }
    }
    let mut cuts = vec![0];
    let mut last: Option<Script> = None;
    for &(s, start, _) in runs.iter().filter(|r| r.2 >= PART_MIN) {
        if last.is_some_and(|l| l != s) {
            cuts.push(start);
        }
        last = Some(s);
    }
    cuts.push(said.len());
    cuts.windows(2).map(|w| &said[w[0]..w[1]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    mod kept {
        use crate::locale::Lang;

        pub(super) const CJK_GREETINGS: &[&str] = &[
            "안녕하세요", "여보세요", "こんにちは", "こんばんは", "もしもし", "喂你好", "喂您好", "你好", "您好", "哈囉", "哈啰", "是的",
            "好的", "はい", "ええ", "うん", "喂", "嗨", "嗯", "對", "对", "네", "예", "응",
        ];
        pub(super) const LATIN_GREETINGS: &[&str] = &[
            "hello", "hi", "hey", "yes", "yeah", "yep", "ok", "okay", "hallo", "ja", "nein", "genau", "guten", "tag", "morgen",
            "abend", "hola", "sí", "si", "aló", "alo", "diga", "dígame", "digame", "bueno", "buenas", "oi", "olá", "ola", "alô",
            "sim", "oui", "allô", "allo", "salut", "bonjour", "bonsoir", "pronto", "ciao", "halo",
        ];
        pub(super) const LANGUAGE_NAMES: &[(&str, &[&str])] = &[
            (
                "en",
                &["english", "inglés", "ingles", "anglais", "englisch", "inglês", "inglese", "английски", "英文", "英語", "英语", "영어"],
            ),
            (
                "zh-TW",
                &[
                    "chinese", "mandarin", "chino", "chinois", "chinesisch", "chinês", "cinese", "китайски", "中文", "國語", "国语",
                    "普通話", "普通话", "華語", "华语", "中国語", "중국어",
                ],
            ),
            ("ja", &["japanese", "japonés", "japones", "japonais", "japanisch", "japonês", "giapponese", "японски", "日文", "日語", "日语", "日本語", "일본어"]),
            ("ko", &["korean", "coreano", "coréen", "koreanisch", "корейски", "韓文", "韩文", "韓語", "韩语", "韓国語", "한국어"]),
            (
                "es",
                &[
                    "spanish", "español", "espanol", "castellano", "espagnol", "spanisch", "espanhol", "spagnolo", "испански", "西班牙文",
                    "西班牙語", "西班牙语", "スペイン語", "스페인어",
                ],
            ),
            (
                "fr",
                &["french", "francés", "frances", "français", "francais", "französisch", "francês", "francese", "французски", "法文", "法語", "法语", "フランス語", "프랑스어"],
            ),
            ("de", &["german", "alemán", "aleman", "allemand", "deutsch", "alemão", "tedesco", "немецки", "德文", "德語", "德语", "ドイツ語", "독일어"]),
            (
                "pt",
                &["portuguese", "portugués", "portugues", "portugais", "portugiesisch", "português", "portoghese", "葡萄牙文", "葡萄牙語", "葡萄牙语", "ポルトガル語", "포르투갈어"],
            ),
            ("it", &["italian", "italiano", "italien", "italienisch", "義大利文", "意大利文", "意大利语", "イタリア語", "이탈리아어"]),
            ("th", &["thai", "tailandés", "thaï", "thailändisch", "ภาษาไทย", "泰文", "泰語", "泰语", "タイ語", "태국어"]),
            ("vi", &["vietnamese", "vietnamita", "vietnamien", "vietnamesisch", "tiếng việt", "越南文", "越南語", "越南语", "ベトナム語", "베트남어"]),
            ("ru", &["russian", "ruso", "russe", "russisch", "russo", "русски", "русский", "俄文", "俄語", "俄语", "ロシア語", "러시아어"]),
            ("id", &["indonesian", "indonesio", "indonésien", "indonesisch", "bahasa indonesia", "印尼文", "印尼語", "印尼语", "インドネシア語", "인도네시아어"]),
            ("ca", &["catalan", "català", "catala", "catalán", "katalanisch", "加泰文", "加泰隆尼亞文", "加泰罗尼亚文", "カタルーニャ語", "카탈루냐어"]),
            ("ar", &["arabic", "árabe", "arabe", "arabisch", "العربية", "عربي", "阿拉伯文", "阿拉伯語", "阿拉伯语", "アラビア語", "아랍어"]),
        ];
        pub(super) const REQUEST_WORDS: &[&str] = &[
            "speak", "speaks", "talk", "please", "switch", "understand", "habla", "hablar", "hable", "hablas", "hablamos", "hablo",
            "falo", "parlo",
            "favor", "entiende", "entiendes", "cambiar", "parle", "parler", "parlez", "parles", "parlons", "comprenez", "plaît",
            "plait", "sprechen", "sprichst", "spreche", "sprich", "bitte", "verstehen", "verstehst", "wechseln", "falar", "fala",
            "fale", "falas", "falamos", "entende", "mudar", "parla", "parlare", "parli", "говорите", "говорить", "говоришь",
            "nói", "bisa", "berbicara",
        ];
        pub(super) const REQUEST_BEFORE: &[&str] = &["in", "en", "auf", "em", "по"];
        pub(super) const NEGATION_WORDS: &[&str] = &[
            "not", "don't", "dont", "doesn't", "didn't", "can't", "cant", "cannot", "won't", "wouldn't", "shouldn't", "couldn't",
            "never", "stop", "no", "ne", "pas", "nicht", "kein", "keine", "não", "nao", "nunca", "не",
        ];
        pub(super) const NEGATION_NEAR_ONLY: &[&str] = &["no", "ne"];
        pub(super) const NEGATION_BEFORE_NAME: &[&str] = &[
            "不會", "不会", "不懂", "不能", "不行", "不要", "不想", "不講", "不讲", "不說", "不说", "不用", "不必", "不需要",
            "不太", "沒辦法", "没办法", "別", "别", "怎麼", "怎么",
        ];
        pub(super) const A_NOT_A: &[&str] = &[
            "能不能", "會不會", "会不会", "可不可以", "要不要", "行不行", "好不好", "可以不可以", "有沒有辦法", "有没有办法",
            "講不講", "讲不讲", "說不說", "说不说", "用不用",
        ];
        pub(super) const NEGATION_AFTER_NAME: &[&str] = &[
            "怎麼", "怎么", "什麼意思", "什么意思", "不太", "できない", "できません", "話せない", "話せません", "分からない",
            "わからない", "分かりません", "わかりません", "どう言", "못", "모르", "몰라", "안 돼", "안돼", "뭐라고", "말아", "마세",
            "마십", "말고",
        ];
        pub(super) const JA_POLITE_ASK: &str = "ませんか";
        pub(super) const JA_ASK_VERBS: &[&str] = &["話", "でき", "しゃべ"];
        pub(super) const STRONG_BEFORE: &[&str] = &["請用", "请用", "改用", "改講", "改讲", "改說", "改说", "請講", "请讲", "請說", "请说", "พูด"];
        pub(super) const STRONG_AFTER: &[&str] = &[
            "で話", "でお願い", "できます", "できる", "話せ", "でしゃべ", "할 줄", " 할 줄", "가능", " 가능", "ได้",
        ];
        pub(super) const WEAK_BEFORE: &[&str] = &["講", "讲", "說", "说", "會", "会", "用"];
        pub(super) const WEAK_AFTER: &[&str] = &[
            "로", "으로", "可以", "好嗎", "好吗", "嗎", "吗", "行嗎", "行吗", "でいい", "で大丈夫", "돼", " 돼", "되", " 되",
        ];
        pub(super) const REQUEST_CUES: &[&str] = &[
            "嗎", "吗", "可以", "能不能", "能否", "請", "请", "好不好", "拜託", "拜托", "吧", "か", "ください", "주세요", "주실",
            "줄래", "해줘", "해 줘", "할 수", "돼", "되나", "되세요", "ไหม", "หน่อย",
        ];
        pub(super) const ASK_AFTER_WORDS: &[&str] = &["please", "favor", "bitte", "plaît", "plait"];
        pub(super) const WORDS: &[(Lang, &[&str])] = &[
            (Lang::En, &["yes", "yeah", "yep", "hi", "hello", "hey"]),
            (Lang::Es, &["sí", "hola", "aló"]),
            (Lang::Pt, &["sim", "oi", "olá", "alô"]),
            (Lang::Fr, &["oui", "allô", "salut", "bonjour", "bonsoir"]),
            (Lang::De, &["ja", "hallo", "nein", "genau"]),
            (Lang::Ja, &["はい", "もしもし", "ええ", "うん"]),
            (Lang::Ko, &["네", "예", "여보세요", "응"]),
            (Lang::ZhTw, &["喂", "你好", "嗯", "是的", "對", "对", "好的"]),
        ];
    }

    fn same_strs(got: &[&str], old: &[&str]) {
        assert_eq!(got.len(), old.len());
        for (n, o) in got.iter().zip(old) {
            assert_eq!(n.as_bytes(), o.as_bytes());
        }
    }
    fn same_str(got: &str, old: &str) {
        assert_eq!(got.as_bytes(), old.as_bytes());
    }
    #[allow(clippy::type_complexity)]
    fn same_pairs(got: &[(&str, &[&str])], old: &[(&str, &[&str])]) {
        assert_eq!(got.len(), old.len());
        for ((gn, gv), (on, ov)) in got.iter().zip(old) {
            assert_eq!(gn.as_bytes(), on.as_bytes());
            same_strs(gv, ov);
        }
    }
    #[allow(clippy::type_complexity)]
    fn same_lang_words(got: &[(Lang, &[&str])], old: &[(Lang, &[&str])]) {
        assert_eq!(got.len(), old.len());
        for ((gl, gw), (ol, ow)) in got.iter().zip(old) {
            assert_eq!(gl, ol);
            same_strs(gw, ow);
        }
    }
    /// The pack reads the same bytes as the constants it replaced, kept here.
    #[test]
    fn the_pack_reads_the_old_word_lists() {
        same_strs(*CJK_GREETINGS, kept::CJK_GREETINGS);
        same_strs(*LATIN_GREETINGS, kept::LATIN_GREETINGS);
        same_pairs(*LANGUAGE_NAMES, kept::LANGUAGE_NAMES);
        same_strs(*REQUEST_WORDS, kept::REQUEST_WORDS);
        same_strs(*REQUEST_BEFORE, kept::REQUEST_BEFORE);
        same_strs(*NEGATION_WORDS, kept::NEGATION_WORDS);
        same_strs(*NEGATION_NEAR_ONLY, kept::NEGATION_NEAR_ONLY);
        same_strs(*NEGATION_BEFORE_NAME, kept::NEGATION_BEFORE_NAME);
        same_strs(*A_NOT_A, kept::A_NOT_A);
        same_strs(*NEGATION_AFTER_NAME, kept::NEGATION_AFTER_NAME);
        same_str(*JA_POLITE_ASK, kept::JA_POLITE_ASK);
        same_strs(*JA_ASK_VERBS, kept::JA_ASK_VERBS);
        same_strs(*STRONG_BEFORE, kept::STRONG_BEFORE);
        same_strs(*STRONG_AFTER, kept::STRONG_AFTER);
        same_strs(*WEAK_BEFORE, kept::WEAK_BEFORE);
        same_strs(*WEAK_AFTER, kept::WEAK_AFTER);
        same_strs(*REQUEST_CUES, kept::REQUEST_CUES);
        same_strs(*ASK_AFTER_WORDS, kept::ASK_AFTER_WORDS);
        same_lang_words(*WORDS, kept::WORDS);
        let bytes = std::fs::read(crate::core_pack::export::words_dir().join("lang_lock.json")).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "no byte-order mark");
        assert!(!bytes.contains(&b'\r'), "lf line ends");
        let file = String::from_utf8(bytes).unwrap();
        assert!(file.ends_with('\n'));
        let lists: std::collections::BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&file).unwrap();
        let mut expect = std::collections::BTreeMap::new();
        expect.insert("CJK_GREETINGS".to_string(), crate::core_pack::export::entry(&kept::CJK_GREETINGS));
        expect.insert("LATIN_GREETINGS".to_string(), crate::core_pack::export::entry(&kept::LATIN_GREETINGS));
        expect.insert("LANGUAGE_NAMES".to_string(), crate::core_pack::export::entry(&kept::LANGUAGE_NAMES));
        expect.insert("REQUEST_WORDS".to_string(), crate::core_pack::export::entry(&kept::REQUEST_WORDS));
        expect.insert("REQUEST_BEFORE".to_string(), crate::core_pack::export::entry(&kept::REQUEST_BEFORE));
        expect.insert("NEGATION_WORDS".to_string(), crate::core_pack::export::entry(&kept::NEGATION_WORDS));
        expect.insert("NEGATION_NEAR_ONLY".to_string(), crate::core_pack::export::entry(&kept::NEGATION_NEAR_ONLY));
        expect.insert("NEGATION_BEFORE_NAME".to_string(), crate::core_pack::export::entry(&kept::NEGATION_BEFORE_NAME));
        expect.insert("A_NOT_A".to_string(), crate::core_pack::export::entry(&kept::A_NOT_A));
        expect.insert("NEGATION_AFTER_NAME".to_string(), crate::core_pack::export::entry(&kept::NEGATION_AFTER_NAME));
        expect.insert("JA_POLITE_ASK".to_string(), crate::core_pack::export::entry(&kept::JA_POLITE_ASK));
        expect.insert("JA_ASK_VERBS".to_string(), crate::core_pack::export::entry(&kept::JA_ASK_VERBS));
        expect.insert("STRONG_BEFORE".to_string(), crate::core_pack::export::entry(&kept::STRONG_BEFORE));
        expect.insert("STRONG_AFTER".to_string(), crate::core_pack::export::entry(&kept::STRONG_AFTER));
        expect.insert("WEAK_BEFORE".to_string(), crate::core_pack::export::entry(&kept::WEAK_BEFORE));
        expect.insert("WEAK_AFTER".to_string(), crate::core_pack::export::entry(&kept::WEAK_AFTER));
        expect.insert("REQUEST_CUES".to_string(), crate::core_pack::export::entry(&kept::REQUEST_CUES));
        expect.insert("ASK_AFTER_WORDS".to_string(), crate::core_pack::export::entry(&kept::ASK_AFTER_WORDS));
        expect.insert("WORDS".to_string(), crate::core_pack::export::entry(&kept::WORDS));
        assert_eq!(lists.len(), expect.len());
        for (k, v) in &expect {
            assert_eq!(&lists[k], v, "{k}");
        }
        assert_eq!(crate::core_pack::export::render(&expect), file);
    }
    use crate::urgency::{caller_language, read_language};

    fn zh_call() -> CallLanguage {
        CallLanguage::new(Lang::ZhTw, Lang::ZhTw)
    }

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    #[test]
    fn a_greeting_in_another_script_does_not_hold_back_the_sentence_after_it() {
        let ar = ext("ar");
        let mut c = CallLanguage::new(ar, ar);
        assert_eq!(
            c.caller_turn("السلام عليكم. I'm calling about a trial lesson for my child."),
            Some(Spoken::Lang(Lang::En))
        );
        // Nor does one word of a base language take the call back.
        assert_eq!(c.caller_turn("مرحبًا my friend. We can definitely arrange that for you."), None);
        assert_eq!(c.lang(), Some(Lang::En));
    }

    #[test]
    fn the_prompts_language_in_its_own_script_is_drift_after_a_switch() {
        for (prompt, said, reply) in [
            (
                "si",
                "வணக்கம். நாங்க கூரியர் சர்வீஸ்ல இருந்து கூப்பிடுறது. ஒரு பார்சல் வந்திருக்கு.",
                "මම ඔබගේ විස්තරය අනිවාර්යයෙන්ම ලබා දෙනවා.",
            ),
            ("he", "معك محمود من شركة التوصيل. في شحنة باسمك بس العنوان مش واضح.", "הבנתי. אעביר לסם את ההודעה לגבי החבילה."),
        ] {
            let mut c = CallLanguage::new(ext(prompt), ext(prompt));
            assert!(c.caller_turn(said).is_some(), "{prompt}");
            let drift = c.ai_turn(reply, true).expect(prompt);
            assert_eq!(drift.ai, ext(prompt));
        }
        // A reply in the call's language is none.
        let mut c = CallLanguage::new(ext("he"), ext("he"));
        c.caller_turn("معك محمود من شركة التوصيل. في شحنة باسمك بس العنوان مش واضح.");
        assert_eq!(c.ai_turn("تمام، رح أوصل الرسالة لسام عن الشحنة.", true), None);
    }

    #[test]
    fn serbian_in_latin_letters_stays_serbian() {
        let mut c = CallLanguage::new(ext("sr"), ext("sr"));
        c.caller_turn("Dobar dan. Moguće je zakazati termin za četvrtak, ali to nam je poslednji radni dan u godini.");
        assert_eq!(c.lang(), Some(ext("sr")));
    }

    #[test]
    fn offering_two_languages_asks_for_neither() {
        let mut c = CallLanguage::new(ext("ru"), ext("ru"));
        assert_eq!(c.caller_turn("Уточните, пожалуйста, нужен ли вам гид, говорящий по-русски или по-английски?"), None);
        assert_eq!(c.lang(), Some(ext("ru")));
    }

    /// The first words of message-te-01, refund-ml-01, refund-kn-01, visit-af-02 and
    /// visit-ta-01, as speech-to-text wrote them, on calls that open in English
    /// (Sinhala in Sri Lanka): the language of the place at once, never "another
    /// language", Dutch or Finnish.
    #[test]
    fn local_words_the_lists_cannot_name_are_the_local_language() {
        crate::locales_store::testing::use_builtin();
        let ext = |c: &str| Lang::parse_any(c).unwrap();
        for (opening, base, said, want) in [
            ("en", vec!["te", "hi"], "Hello Anna, cheppu. Enduku phone chesavu? Asalu ee madhya marchipothunnanu. Em cheppali naku?", "te"),
            ("en", vec!["te", "hi"], "అరే, ఇంగ్లీష్ లో చెప్తున్నావేంటి? సరే కానీ, అమ్మకి మందులు ఏ టైమ్‌కి వేయాలి?", "te"),
            ("en", vec!["ml", "hi"], "ഹലോ, നമസ്കാരം. സാരിയിൽ എന്തെങ്കിലും പ്രശ്നം വന്നതിൽ ഞങ്ങൾക്ക് വിഷമമുണ്ട്.", "ml"),
            ("en", vec!["kn", "hi"], "ಹಲೋ, ಕೆಎಸ್ಆರ್‌ಟಿಸಿ ಇಂದ ಮಾತಾಡ್ತಾ ಇರೋದು. ಬೇಗ ಹೇಳಿ. ಏನಾಗಬೇಕು?", "kn"),
            ("en", vec!["af"], "Arsalon, goeiedag. Met wie praat ik vandaag?", "af"),
            ("en", vec!["af"], "Haarsalon, goeiedag! Met wie praat ek vandag?", "af"),
            ("si", vec!["ta"], "வணக்கம், டாக்டர் பத்மநாபன் பல் மருத்துவமனையில் இருந்து பேசுறேன்.", "ta"),
            ("en", vec!["fr"], "Allô! Gîte du passant, je vous écoute. Quelle belle journée pour penser à une petite escapade!", "fr"),
        ] {
            let mut c = CallLanguage::new(ext(opening), Lang::En).with_base(base.iter().map(|b| ext(b)), false);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(ext(want))), "{said}");
        }
        // Words of a language told for sure are still that one.
        let mut c = CallLanguage::new(Lang::En, Lang::En).with_base([ext("te")], false);
        assert_eq!(c.heard_caller("Buongiorno, sono Marco, vorrei parlare con il signor Rossi per la consegna di domani."), Some(Spoken::Lang(ext("it"))));
        assert_eq!(c.caller_turn("Yes, hello, this is the front desk, how can I help you today?"), None);
    }

    /// What people in places with several languages pick up with, on a call that
    /// opens in English (Chinese in Taiwan and Hong Kong), with the languages the
    /// place has: only words that tell one of them move the call.
    #[test]
    fn a_place_with_many_languages_is_followed_only_on_words_that_tell() {
        crate::locales_store::testing::use_builtin();
        let ext = |c: &str| Lang::parse_any(c).unwrap();
        for (sim, opening, said, want) in [
            // Zulu, Xhosa: no language the call can be held in.
            ("za", "en", "Sawubona, ngingakusiza ngani", None),
            ("za", "en", "Molo, ndingakunceda ngantoni namhlanje", None),
            ("za", "en", "Haarsalon Bella, waarmee kan ek u help vandag?", Some("af")),
            ("in", "en", "Sri Krishna Sweets Jayanagar Bangalore", None),
            ("in", "en", "Hello, Balaji Auto Works", None),
            ("in", "en", "Balaji Auto Works, naanu Ravi, nimage yenu beku heli", Some("kn")),
            ("ph", "en", "Aling Nena Carinderia Makati", None),
            ("ph", "en", "Magandang umaga po, ano po ang maitutulong namin sa inyo?", Some("fil")),
            ("sg", "en", "Din Tai Fung Paragon Orchard", None),
            ("sg", "en", "Klinik Rahman, boleh saya bantu encik?", Some("ms")),
            ("my", "en", "Restoran Nasi Kandar Pelita Ampang", None),
            ("my", "en", "Kedai gunting Ali, ya, boleh saya bantu, nak apa?", Some("ms")),
            ("ch", "de", "Coiffeur Müller Zürich Oerlikon", None),
            ("ch", "de", "Salon Müller bonjour, je vous écoute, que puis-je faire pour vous ?", Some("fr")),
            ("be", "en", "Brasserie Le Petit Zavel", None),
            ("be", "en", "Goedendag, kapsalon Anna, waarmee kan ik u van dienst zijn?", Some("nl")),
            ("ma", "fr", "Salam alikoum, salon Nour, labas", None),
            ("ma", "fr", "صالون نور، كيف يمكنني مساعدتك اليوم؟", Some("ar")),
            ("hk", "zh-TW", "Wing Wah Restaurant Mong Kok", None),
            ("hk", "zh-TW", "喂，你好，永華餐廳，請問幾多位呀？", None),
            ("tw", "zh-TW", "喂，你好，遮是阿英小吃店，請問欲訂啥物？", None),
            ("tw", "zh-TW", "Mister Donut Taipei Main Station", None),
        ] {
            let plan = crate::gemini_live::call_lang_plan("0123456789", Some(sim), ext(opening), "1", &Default::default());
            let mut c = CallLanguage::new(ext(opening), ext(opening)).with_base(plan.base_langs.iter().copied(), false).spoken_there(plan.there_langs.iter().copied());
            assert_eq!(c.caller_turn(said), want.map(|w| Spoken::Lang(ext(w))), "{sim}: {said}");
            if want.is_none() {
                assert_eq!(c.lang(), Some(ext(opening)), "{sim}: {said}");
            }
        }
    }

    /// The language after each line, on a call held as `opening` for an owner of `prompt`.
    fn held(opening: &str, prompt: &str, base: &[&str], lines: &[&str]) -> Vec<String> {
        crate::locales_store::testing::use_builtin();
        let l = |c: &str| Lang::parse_any(c).unwrap();
        let mut c = CallLanguage::new(l(opening), l(prompt)).with_base(base.iter().map(|b| l(b)), false).spoken_there(base.iter().map(|b| l(b)));
        lines
            .iter()
            .map(|said| {
                c.caller_turn(said);
                c.lang().map_or("other", |l| l.code()).to_string()
            })
            .collect()
    }

    /// delivery-en-01, hotel-fr-01 and visit-fr-01: plain lines of the call's own language that
    /// have few of its listed words are no other language.
    #[test]
    fn m2_a_line_with_few_known_words_is_no_other_language() {
        for (opening, base, said, want) in [
            ("en", vec!["es"], vec!["Tony's Pizza pick up or delivery? Make it quick, it's crazy in here.", "Hurry up, I got people waiting. Crust and payment, let's go.", "Finish the sentence. Thin or thick, cash or card?"], "en"),
            ("fr", vec!["en"], vec!["pas de problème, je reste en ligne. Prenez votre temps.", "Parfait, c'est noté pour Marie Dupont. Par contre, j'aurais besoin de savoir sur quelle race de chien. Juste pour mon information personnelle."], "fr"),
            ("en", vec!["es"], vec!["Finish the sentence. Thin or thick, cash or card?", "Finish the sentence. Thin or thick, cash or card?"], "en"),
            ("en", vec!["fr"], vec!["Bonjour, mairie de Saint-Martin, j'écoute."], "fr"),
        ] {
            assert_eq!(held(opening, opening, &base, &said).last().unwrap(), want, "{said:?}");
        }
        // Another language in earnest is followed.
        for (opening, said, want) in [
            ("en", "Buongiorno, sono Marco, vorrei parlare con il signor Rossi per la consegna di domani.", "it"),
            ("es", "Guten Tag, hier ist die Praxis Müller, was kann ich für Sie tun?", "de"),
            ("de", "Bom dia, aqui é da padaria, em que posso ajudar o senhor hoje?", "pt"),
            ("fr", "สวัสดีค่ะ ร้านอาหารบ้านสวน มีอะไรให้ช่วยคะ", "th"),
            ("ja", "Здравствуйте, это салон красоты, чем я могу вам помочь?", "ru"),
            ("en", "Labdien, frizētava klausās, kā es varu jums palīdzēt?", "other"),
        ] {
            assert_eq!(held(opening, opening, &[], &[said]), [want], "{said}");
        }
    }

    /// refund-pa-01, rush-mr-01 and visit-mr-01, as speech-to-text wrote them.
    #[test]
    fn m2_devanagari_is_read_by_its_words_and_for_the_owner() {
        let india = ["en", "hi", "mr", "pa", "ta"];
        for (opening, prompt, said, want) in [
            ("en", "pa", vec!["हेलो, बोलो की काम है? जल्दी दसो।", "पैसे वापस नहीं मिलने। गारंटी से ठीक हो जाएगा। कल पंखा और बिल ले आओ। बिल पर क्या नाम है?", "जल्दी करो, मेरे को टाइम नहीं है ज्यादा।", "चलो ठीक है। कल आ जियो। मैं पंखा ठीक कर दूंगा। गुड बाय।"], vec!["pa", "pa", "pa", "pa"]),
            ("en", "mr", vec!["नमस्कार बोलतोय. पटपट नाव, नंबर, कोणता दात कधीपासून दुखतोय, शुगर-बिगर आहे का ते सांगा."], vec!["mr"]),
            ("en", "mr", vec!["नमस्कार, आय क्लिनिक मधून बोलते. सांगा. मी तुम्हाला कशी मदत करू शकते?"], vec!["mr"]),
            // A Marathi shop for a Hindi owner, and a Hindi one.
            ("hi", "hi", vec!["नमस्कार, आय क्लिनिक मधून बोलते. सांगा. मी तुम्हाला कशी मदत करू शकते?"], vec!["mr"]),
            ("en", "hi", vec!["नमस्ते, बताइए मैं आपकी क्या मदद कर सकता हूँ?"], vec!["hi"]),
            // They speak Hindi in earnest: followed once a second line says so.
            ("mr", "mr", vec!["नमस्कार, मी क्लिनिक मधून बोलते.", "मुझे मराठी नहीं आती, आप क्या चाहते हैं?", "आपको कब आना है और आपका नाम क्या है?"], vec!["mr", "mr", "hi"]),
            ("pa", "pa", vec!["ਹੈਲੋ, ਬੋਲੋ ਕੀ ਕੰਮ ਆ? ਜਲਦੀ ਦੱਸੋ।", "मुझे पंजाबी नहीं आती, आप क्या चाहते हैं?", "आपको कब आना है और आपका नाम क्या है?"], vec!["pa", "pa", "hi"]),
        ] {
            assert_eq!(held(opening, prompt, &india, &said), want, "{said:?}");
        }
    }

    /// visit-ta-01: a Tamil shop, one line of which came back in Sinhala.
    #[test]
    fn m2_one_misheard_line_does_not_take_the_call_from_the_owners_language() {
        let ta = "வணக்கம். டாக்டர் பல் மருத்துவமனை. சொல்லுங்க. உங்களுக்கு என்ன உதவி வேணும்?";
        let si = "ස්තූතියි. දැන් මුරුගන් කුමාර්ට හෙට සවස 5ට අපොයින්ටමන්ට් එකක් දාන්න. ඩොක්ටර්ව බලන්න රුපියල් 2000ක් වෙයි.";
        let si_2 = "මට දෙමළ තේරෙන්නේ නැහැ, කරුණාකර සිංහලෙන් කියන්න පුළුවන්ද?";
        for opening in ["ta", "si"] {
            assert_eq!(held(opening, "ta", &["si", "ta"], &[ta, si, "நன்றி, மாலை அஞ்சு மணிக்கு முருகன் குமாருக்கு", si]), ["ta"; 4], "{opening}");
            assert_eq!(held(opening, "ta", &["si", "ta"], &[ta, si, si_2]), ["ta", "ta", "si"], "{opening}: they do speak it");
        }
        // Their first words are Sinhala: at once.
        assert_eq!(held("ta", "ta", &["si", "ta"], &[si]), ["si"]);
        // The AI slipping back into the language it opened in is told.
        let mut c = CallLanguage::new(ext("si"), Lang::En).with_base([ext("ta")], false);
        c.caller_turn(ta);
        assert_eq!(c.ai_turn("මෙම වේලාව සහ ගාස්තුව තහවුරු කිරීමට මම අසමි.", true).map(|d| d.ai), Some(ext("si")));
    }

    /// The other side does change its language: the languages with a setting on one clear line,
    /// close ones too, and Russian and Ukrainian.
    #[test]
    fn m2_a_real_change_of_language_is_followed() {
        let lines = [
            ("zh-TW", "您好，請問您明天要預約幾點的時間？"), ("en", "Hello, this is the front desk, what would you like to order today?"), ("ja", "お電話ありがとうございます。ご予約のお時間は何時がよろしいですか？"), ("ko", "안녕하세요, 내일 몇 시로 예약해 드릴까요?"),
            ("es", "Buenas tardes, dígame qué quiere pedir y a qué hora lo necesita."), ("fr", "Bonjour, dites-moi ce que vous voulez commander et pour quelle heure."), ("de", "Guten Tag, was möchten Sie bestellen und für wann ist das bitte?"), ("pt", "Boa tarde, o que o senhor quer pedir e para que horas você precisa?"),
        ];
        let mut wrong = Vec::new();
        for (from, first) in lines {
            for (to, said) in lines.iter().filter(|(to, _)| *to != from) {
                let got = held(from, from, &[to], &[first, said]);
                if got != [from, *to] {
                    wrong.push(format!("{from} -> {to}: {got:?}"));
                }
            }
        }
        let ru = "Здравствуйте, да, конечно, это можно, только сейчас уже нет времени.";
        let uk = "Добрий день, так, це добре, але сьогодні вже дуже пізно, вибачте.";
        for (from, to, lines) in [("ru", "uk", [ru, uk, uk]), ("uk", "ru", [uk, ru, ru])] {
            let got = held(from, from, &[to], &lines);
            if got.last().map(String::as_str) != Some(to) {
                wrong.push(format!("{from} -> {to}: {got:?}"));
            }
        }
        // Catalan is not Spanish, and Spanish is followed.
        let ca = "Clínica veterinaria de Girona, bon dia. Tinc l'onz a lliure. Digues, què li passa al teu gos?";
        for (from, said, want) in [("es", ca, "ca"), ("ca", ca, "ca"), ("ca", "Buenos días, dígame qué le pasa al perro y a qué hora quiere venir.", "es")] {
            let got = held(from, "ca", &["es"], &[said]);
            if got != [want] {
                wrong.push(format!("{from}: {said}: {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn hindi_in_latin_letters_is_not_finnish() {
        let mut c = CallLanguage::new(Lang::En, Lang::En).with_base([ext("hi")], false);
        c.caller_turn("Namaste ji. Main telecom department se baat kar raha hoon. Unse kahiye ki urgent baat karein.");
        assert_ne!(c.lang(), Some(ext("fi")));
    }

    #[test]
    fn stray_foreign_letters_and_words_leave_chinese() {
        // Two kana that speech-to-text wrote into Chinese.
        assert_eq!(caller_language("我是你樓下的鄰居の，那個包裹は放在管理室了"), Some(Lang::ZhTw));
        // Taiwan Mandarin with English words in it.
        assert_eq!(caller_language("好啦OK，那我等一下用LINE傳給你"), Some(Lang::ZhTw));
        assert_eq!(caller_language("這個案子你先hold住，OK嗎"), Some(Lang::ZhTw));
        // A foreign name written with 「・」.
        assert_eq!(caller_language("我是幫約翰・史密斯送貨的"), Some(Lang::ZhTw));
        let mut c = zh_call();
        assert_eq!(c.caller_turn("好啦OK，那我等一下用LINE傳給你"), None);
        assert_eq!(c.caller_turn("我是你樓下的鄰居の，那個包裹は放在管理室了"), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
    }

    #[test]
    fn whole_sentences_tell_their_language() {
        let r = read_language("すみません、宅配便です。今ご自宅にいらっしゃいますか？").unwrap();
        assert_eq!(r, crate::urgency::Reading { lang: Lang::Ja, clear: true });
        let r = read_language("여보세요, 택배 왔는데 집에 계세요?").unwrap();
        assert_eq!(r, crate::urgency::Reading { lang: Lang::Ko, clear: true });
        // An English caller with a Chinese name in it.
        let r = read_language("Hi, this is 王小明 calling about the package for your office").unwrap();
        assert_eq!(r, crate::urgency::Reading { lang: Lang::En, clear: true });
        assert_eq!(caller_language("Hi, this is 王小明 calling about the package"), Some(Lang::En));
        // Too little to tell.
        assert_eq!(read_language("OK"), None);
        assert!(!read_language("喂？").is_some_and(|r| r.clear));
        assert!(!read_language("Hello?").is_some_and(|r| r.clear));
    }

    #[test]
    fn a_language_outside_the_base_needs_two_clear_turns() {
        // Without translations: the other languages read as languages without a setting.
        crate::locales_store::testing::use_empty();
        // A hello is not content: the Chinese sentence after it is the first turn
        // with content, and it moves the call.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.caller_turn("喂？"), None);
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
        assert_eq!(c.caller_turn("那我就幫你放在一樓管理室，等一下記得去拿喔。"), None);
        // One English sentence: not yet.
        let mut c = zh_call();
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), None);
        assert_eq!(c.caller_turn("Can you hear me? Is this the right number?"), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        // Back to Chinese: the English one is forgotten.
        assert_eq!(c.caller_turn("好，那我放在管理室喔"), None);
        assert_eq!(c.caller_turn("Can you hear me? Is this the right number?"), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        // Two in a row: the call is in English now.
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
        assert_eq!(c.lang(), Some(Lang::En));
        // Simplified script on a Taiwan call is the same Chinese.
        let mut c = zh_call();
        assert_eq!(c.caller_turn("你好，我是快递，你的包裹放哪里？"), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        // A language without a setting: the first whole sentence moves the call.
        let mut c = zh_call();
        assert_eq!(c.caller_turn("สวัสดีครับ ผมเป็นคนส่งของ"), Some(Spoken::Other));
        assert!(c.is_other() && c.lang().is_none());
    }

    #[test]
    fn the_ai_drifting_alone_is_told_three_times_at_most() {
        let mut c = zh_call();
        c.caller_turn("你好，我是快遞，你的包裹要放哪裡？");
        assert_eq!(c.ai_turn("好，那你放管理室就好，謝謝。", true), None);
        // Japanese out of nowhere.
        let d = c.ai_turn("はい、分かりました。管理室に置いてください。", true).unwrap();
        assert_eq!((d.ai, d.call, d.turn), (Lang::Ja, Lang::ZhTw, 2));
        // English: the second one.
        let d = c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true).unwrap();
        assert_eq!((d.ai, d.call, d.turn), (Lang::En, Lang::ZhTw, 3));
        // Spanish: the third.
        let d = c.ai_turn("Hola, sí, puede dejar el paquete en la puerta, muchas gracias por todo.", true).unwrap();
        assert_eq!((d.ai, d.call, d.turn), (Lang::Es, Lang::ZhTw, 4));
        // No more after three.
        assert_eq!(c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true), None);
        // A few words in another language are no drift.
        let mut c = zh_call();
        c.caller_turn("你好，我是快遞，你的包裹要放哪裡？");
        assert_eq!(c.ai_turn("好啊OK，我等一下LINE你。", true), None);
        // Held (the caller is talking): not counted.
        assert_eq!(c.ai_turn("はい、分かりました。管理室に置いてください。", false), None);
        assert!(c.ai_turn("はい、分かりました。管理室に置いてください。", true).is_some());
    }

    #[test]
    fn the_ai_following_one_line_before_the_call_switched_is_told() {
        let mut c = zh_call();
        c.caller_turn("你好，我是快遞，你的包裹要放哪裡？");
        // The caller says one sentence in English; the AI answers in English: the
        // call is still in Chinese.
        assert_eq!(c.caller_turn("Can you hear me? Is this the right number?"), None);
        let d = c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true).unwrap();
        assert_eq!((d.ai, d.call), (Lang::En, Lang::ZhTw));
        // A second English turn: the call is in English, and English is no drift.
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
        assert_eq!(c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true), None);
        // Now Chinese from the AI is the drift.
        let d = c.ai_turn("好，謝謝你，那就麻煩你放管理室了。", true).unwrap();
        assert_eq!((d.ai, d.call), (Lang::ZhTw, Lang::En));
    }

    #[test]
    fn a_base_language_takes_the_call_on_one_clear_line() {
        // A number from the US on a Taiwan SIM: opens in English, Chinese is the owner's.
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
        // The AI still in English is told at once.
        let d = c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true).unwrap();
        assert_eq!((d.ai, d.call), (Lang::En, Lang::ZhTw));
        // A clear English line takes it back.
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
    }

    #[test]
    fn latin_words_of_a_language_without_a_word_list_lock_the_call_as_other() {
        for s in [
            "Jeg er på jobb nå og kommer hjem i kveld, det er ikke så langt.",
            "Habari za asubuhi, mimi niko nyumbani leo na nitakuja jioni.",
            "Aš esu namuose šiandien ir grįšiu vakare po darbo.",
        ] {
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(c.caller_turn(s), Some(Spoken::Other), "{s}");
            assert_eq!(c.ai_turn("Sure, just leave it with the front desk, thank you.", true), None, "{s}");
        }
        // Languages that now carry word lists (sv, fi, cs) lock to their exact language.
        crate::locales_store::testing::use_builtin();
        for (code, s) in [
            ("sv", "Hej, jag har ett paket till dig idag, är du hemma nu?"),
            ("fi", "Hei, olen kuriiri ja minulla on paketti sinulle tänään."),
            ("cs", "Dobrý den, jsem kurýr a mám pro vás dnes balíček."),
        ] {
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            let want = Lang::Ext(crate::locale::Ext::from_code(code).unwrap());
            assert_eq!(c.caller_turn(s), Some(Spoken::Lang(want)), "{code}: {s}");
        }
    }
}


#[cfg(test)]
mod close_latin_languages {
    use super::*;

    /// A bank in India was answered in Finnish: the caller's Hindi came in Latin
    /// letters. Hindi only where the call has it as a base language.
    #[test]
    fn hindi_in_latin_letters_is_hindi_on_a_call_from_india() {
        crate::locales_store::testing::use_builtin();
        let hi = Lang::Ext(crate::locale::Ext::from_code("hi").unwrap());
        let lines = [
            "Namaste ji. Main bank se baat kar raha hoon. Jinka card terminal aapke bakery mein laga hua hai. Asal mein wo machine ab badalni hai.",
            "Arre, theek hai ji. Lekin agar koi owner se baat ho paati toh behtar rehta. Kripya unhe kahiyega ki jaldi call back karein.",
            "Maaf kijiyega, mujhe aapki baat samajh nahi aayi.",
        ];
        for s in lines {
            let mut c = CallLanguage::new(Lang::En, Lang::En).with_base([hi], false);
            assert_eq!(c.caller_turn(s), Some(Spoken::Lang(hi)), "{s}");
            assert_eq!(c.caller_turn(lines[1]), None, "it stays: {s}");
            assert_eq!(c.caller_turn("Hello, could you tell me what time you close today?"), Some(Spoken::Lang(Lang::En)), "{s}");
        }
        let mut c = CallLanguage::new(Lang::En, Lang::En).with_base([hi], false);
        for s in ["Hello, is the card machine working at your shop today?", "I would like to know if Ko and Ji are in, thank you."] {
            assert_eq!(c.caller_turn(s), None, "{s}");
        }
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_ne!(c.caller_turn(lines[0]), Some(Spoken::Lang(hi)), "a call with no Hindi in it");
    }

    #[test]
    fn a_short_line_of_the_call_language_is_no_drift_but_a_clear_other_one_is() {
        let mut es = CallLanguage::new(Lang::Es, Lang::Es);
        assert_eq!(es.ai_turn("Sí, soy yo. Puedes dejarlo en la portería.", true), None);
        assert!(es.ai_turn("Olá, não estou em casa hoje, você pode deixar com o porteiro, tá bom?", true).is_some());
        let mut en = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(en.ai_turn("Sure, just leave it with the front desk, merci.", true), None);
        let mut de = CallLanguage::new(Lang::De, Lang::De);
        assert_eq!(de.ai_turn("Ja, das ist mein Paket, bitte beim Nachbarn abgeben.", true), None);
        let mut fr = CallLanguage::new(Lang::Fr, Lang::Fr);
        assert_eq!(fr.ai_turn("Oui, c'est moi, vous pouvez le laisser chez le gardien.", true), None);
    }

    #[test]
    fn first_caller_introduction_switches_after_a_greeting() {
        // A whole clear sentence is the first turn with content: it moves the call.
        for (said, to) in [
            ("Hola. Le habla el repartidor de XYZ.", Lang::Es),
            ("Hola. Le habla alguien de XYZ.", Lang::Es),
            ("Bonjour, ici la Poste, j'ai un colis pour monsieur.", Lang::Fr),
            ("Guten Tag, hier ist der Paketdienst.", Lang::De),
            ("もしもし、宅配便です。", Lang::Ja),
            ("여보세요, 택배입니다.", Lang::Ko),
            ("你好，我這邊是宅配。", Lang::ZhTw),
        ] {
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(to)), "{said}");
        }
        for said in ["Hola. Le habla alguien de XYZ.", "Hola. Le habla Ana de QRS.", "Hola, le habla Ana de QRS"] {
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw).with_base([Lang::En, Lang::Es], false);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(Lang::Es)), "{said}");
        }
    }

    #[test]
    fn a_few_stray_words_leave_the_opening_and_a_settled_call_alone() {
        // Too short to move anything.
        for said in ["Hello?", "Hello hello", "喂？", "Allô ?"] {
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
            assert_eq!(c.caller_turn(said), None, "{said}");
            assert_eq!(c.lang(), Some(Lang::ZhTw), "{said}");
        }
        // One clear line outside the base does not switch an established call by itself.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.caller_turn("Hi, I'm calling about the package for your office today."), None);
        assert_eq!(c.caller_turn("Hola. Le habla Ana."), None);
        assert_eq!(c.lang(), Some(Lang::En));
        // A line not quite clear does not move it into a base language either; a clear one does.
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw).with_base([Lang::Es], false);
        assert_eq!(c.caller_turn("Hola de QRS."), None);
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
    }

    #[test]
    fn the_ai_following_the_callers_unclear_words_is_told_but_not_a_late_request() {
        // Settled in English; the caller says a few unclear words in Spanish and
        // the AI answers in Spanish: a drift.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        c.caller_turn("Hi, I'm calling about the package for your office today.");
        c.caller_turn("Sí, sí, gracias.");
        assert!(c.ai_turn("Hola, sí, puede dejar el paquete en la puerta, muchas gracias por todo.", true).is_some());
        // The caller asked for French in words that came in late (after the AI began).
        let fr = "D'accord, je note, je lui transmets votre message, merci beaucoup.";
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        c.caller_turn("Hi, I'm calling about the package for your office today.");
        assert_eq!(c.ai_turn_after(fr, "Bonjour, je préfère parler français, s'il vous plaît.", true), None);
        // Without them, the same French turn is a drift from English…
        assert!(c.ai_turn(fr, true).is_some());
        // …and with late words that only sound French, too.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert!(c.ai_turn_after(fr, "Oui, oui, merci.", true).is_some());
    }

    #[test]
    fn multi_turn_unlisted_latin_locks_as_other_without_mislocking() {
        // Without translations: the other languages read as languages without a setting.
        crate::locales_store::testing::use_empty();
        let cases = [
            (
                "it",
                "Ciao, sono Marco, ho un pacco per lei da consegnare oggi.",
                "Grazie mille, però posso lasciarlo in portineria adesso?",
                "Prego, lasci pure il pacco però grazie mille per la consegna.",
            ),
            (
                "vi",
                "Xin chào, tôi là nhân viên giao hàng, anh có ở nhà không ạ?",
                "Cảm ơn anh nhiều nhé, tôi gửi bưu kiện ở quầy lễ tân ạ.",
                "Vâng cảm ơn anh, cứ để bưu kiện ở đây giúp tôi nhé.",
            ),
            (
                "id",
                "Halo, saya kurir paket, bapak atau ibu ada di rumah sekarang?",
                "Terima kasih, paketnya sudah saya titipkan kepada satpam ya.",
                "Baik terima kasih banyak, silakan titip paketnya di depan.",
            ),
            (
                "tr",
                "Merhaba efendim, kargonuz kapıda bekliyor, evde misiniz?",
                "Teşekkürler efendim, paketinizi kapıya bırakabilir miyim şimdi?",
                "Tamam teşekkür ederim, kapıya bırakabilirsiniz efendim.",
            ),
            (
                "pl",
                "Dzień dobry, dzwonię z firmy kurierskiej, mam paczkę dla pani.",
                "Dziękuję bardzo, czy można zostawić paczkę u sąsiada?",
                "Tak, dziękuję bardzo, proszę zostawić paczkę u ochrony.",
            ),
            (
                "nl",
                "Goedemorgen, ik bel voor een bezorging en heb een pakketje bij me.",
                "Dank u wel, zal ik het pakket bij de buren neerzetten?",
                "Ja bedankt, zet het pakketje maar bij de buren neer.",
            ),
        ];
        for (code, turn1, turn2, ai_reply) in cases {
            for default in [Lang::En, Lang::Es, Lang::Fr, Lang::Pt, Lang::ZhTw] {
                let mut call = CallLanguage::new(default, default);
                assert_eq!(call.caller_turn(turn1), Some(Spoken::Other), "{code} from {default:?} turn1");
                assert!(call.is_other(), "{code} from {default:?}: the first whole sentence");
                assert_eq!(call.caller_turn(turn1), None, "{code} from {default:?} turn2 stays");
                assert!(call.is_other(), "{code} from {default:?} should lock Other");
                assert_eq!(call.lang(), None, "{code} must not lock as setting lang");
                assert_eq!(call.caller_turn(turn2), None, "{code} from {default:?} turn3 should stay Other");
                assert!(call.is_other(), "{code} must remain Other after turn3");
                assert_eq!(call.ai_turn(ai_reply, true), None, "{code} AI reply must not trigger drift");
            }
        }
    }

    #[test]
    fn multi_turn_setting_latin_languages_lock_and_switch_after_two_turns() {
        let scripts = [
            (
                Lang::Es,
                "Hola, tengo un paquete para usted, ¿lo dejo en la portería?",
                "Sí, muchas gracias, ya se lo dejo con el portero ahora.",
                "Perfecto, muchas gracias, puede dejarlo con el portero.",
            ),
            (
                Lang::Fr,
                "Bonjour, je suis le livreur, vous êtes chez vous pour le colis ?",
                "Très bien, je vais laisser le colis chez votre gardien.",
                "D'accord, merci beaucoup, laissez le colis chez le gardien.",
            ),
            (
                Lang::De,
                "Guten Tag, ich habe ein Paket für Sie, sind Sie gerade zu Hause?",
                "Kein Problem, dann gebe ich das Paket beim Nachbarn ab.",
                "Vielen Dank, geben Sie das Paket bitte beim Nachbarn ab.",
            ),
            (
                Lang::Pt,
                "Olá, sou o entregador, você está em casa para receber o pacote?",
                "Tudo bem, vou deixar o pacote com o porteiro do prédio.",
                "Obrigado, pode deixar o pacote com o porteiro agora.",
            ),
            (
                Lang::En,
                "Hello, I have a delivery for you, are you at home right now?",
                "No worries, I will leave the package with your front desk.",
                "Thanks, please leave the package with the front desk.",
            ),
        ];
        for (lang, t1, t2, ai) in scripts {
            let start = if lang == Lang::En { Lang::Es } else { Lang::En };
            let mut call = CallLanguage::new(start, start);
            assert_eq!(call.caller_turn(t1), Some(Spoken::Lang(lang)), "{lang:?} turn1");
            assert_eq!(call.lang(), Some(lang));
            assert_eq!(call.caller_turn(t1), None, "{lang:?} turn2 stays");
            assert_eq!(call.caller_turn(t2), None, "{lang:?} turn3 steady");
            assert_eq!(call.ai_turn(ai, true), None, "{lang:?} matching AI reply should not drift");
            // Two turns in another setting Latin language (not the opening's) switch cleanly.
            let next = if lang == Lang::Es || lang == Lang::En { Lang::Pt } else { Lang::Es };
            let (_, nt1, nt2, _) = scripts.iter().find(|(l, _, _, _)| *l == next).unwrap();
            assert_eq!(call.caller_turn(nt1), None, "{lang:?} -> {next:?} needs 2nd turn confirmation");
            assert_eq!(call.lang(), Some(lang));
            assert_eq!(call.caller_turn(nt2), Some(Spoken::Lang(next)), "{lang:?} -> {next:?} switches on turn2");
            assert_eq!(call.lang(), Some(next));
        }
    }

    #[test]
    fn spoken_reports_variant_and_pending_survives_neutral_turn_only() {
        // Without translations: the other languages read as languages without a setting.
        crate::locales_store::testing::use_empty();
        let mut call = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(call.spoken(), Spoken::Lang(Lang::ZhTw));

        let mut other = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        other.caller_turn("สวัสดีครับ ผมเป็นคนส่งของครับ");
        other.caller_turn("สวัสดีครับ ผมเป็นคนส่งของครับ");
        assert!(other.is_other());
        assert_eq!(other.spoken(), Spoken::Other);

        // Settle call on the initial language before switching.
        assert_eq!(call.caller_turn("喂你好，請問包裹放哪裡？"), None);
        // First English turn sets pending.
        assert_eq!(call.caller_turn("Hello, I am calling about your parcel delivery"), None);
        // Short neutral acknowledgement does not wipe pending.
        assert_eq!(call.caller_turn("Okay"), None);
        // Second English turn still promotes the pending language switch.
        assert_eq!(call.caller_turn("Where should I leave the package?"), Some(Spoken::Lang(Lang::En)));

        // Different-language short turn between two Spanish turns clears pending.
        let mut call2 = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(call2.caller_turn("Hello, how are you doing today?"), None);
        assert_eq!(call2.caller_turn("Buenos días, llamo por su cita de mañana"), None);
        assert_eq!(call2.caller_turn("こんにちは"), None);
        assert_eq!(call2.caller_turn("Confirmamos el horario de mañana"), None);
        assert_eq!(call2.lang(), Some(Lang::En));
    }

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    const IT_SAID: &str = "Buongiorno, sono il corriere, ho un pacco per lei, posso lasciarlo in portineria?";
    const TH_SAID: &str = "สวัสดีค่ะ มีพัสดุมาส่งค่ะ อยู่บ้านไหมคะ";
    const AR_SAID: &str = "مرحبا، أنا من شركة التوصيل، عندي طرد لك اليوم";
    const FA_SAID: &str = "سلام، از شرکت پست تماس می‌گیرم، یک بسته برای شما دارم";

    #[test]
    fn translated_languages_are_told_by_their_words() {
        crate::locales_store::testing::use_table();
        for (said, code) in [(IT_SAID, "it"), (TH_SAID, "th"), (AR_SAID, "ar")] {
            assert_eq!(crate::urgency::read_other(said).and_then(|r| r.lang), Some(ext(code)), "{said}");
            // An English call: the first whole sentence moves it.
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(ext(code))), "{said}");
            assert_eq!(c.lang(), Some(ext(code)));
        }
        // Without the translations they are languages without a setting.
        crate::locales_store::testing::use_empty();
        for said in [IT_SAID, TH_SAID, AR_SAID] {
            assert_eq!(crate::urgency::read_other(said).and_then(|r| r.lang), None, "{said}");
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(c.caller_turn(said), Some(Spoken::Other), "{said}");
        }
    }

    #[test]
    fn a_call_in_a_translated_language_holds_and_changes_only_when_certain() {
        crate::locales_store::testing::use_table();
        // An Italian call: Italian keeps it; an "OK" changes nothing; asking for
        // English changes it at once.
        let mut c = CallLanguage::new(ext("it"), ext("it"));
        assert_eq!(c.caller_turn(IT_SAID), None);
        assert_eq!(c.caller_turn("OK"), None);
        assert_eq!(
            c.caller_turn("Sorry, I do not speak Italian, can we talk in English please?"),
            Some(Spoken::Lang(Lang::En))
        );
        // An Arabic call: Persian words share its letters and keep it.
        let mut c = CallLanguage::new(ext("ar"), ext("ar"));
        assert_eq!(c.caller_turn(AR_SAID), None);
        assert_eq!(c.caller_turn(FA_SAID), None);
        assert_eq!(c.lang(), Some(ext("ar")));
        // A Thai call: Thai holds; Japanese once does not change it.
        let mut c = CallLanguage::new(ext("th"), ext("th"));
        assert_eq!(c.caller_turn(TH_SAID), None);
        assert_eq!(c.caller_turn("すみません、宅配便です。今ご自宅にいらっしゃいますか？"), None);
        assert_eq!(c.caller_turn(TH_SAID), None);
        assert_eq!(c.lang(), Some(ext("th")));
    }

    /// A call in `from` that hears `turns` after its opening line `first`;
    /// returns what each turn changed and where the call ends up.
    fn run(from: &str, first: &str, turns: &[&str]) -> (Vec<Option<Spoken>>, Option<Lang>) {
        let mut c = CallLanguage::new(ext(from), ext(from));
        assert_eq!(c.caller_turn(first), None, "{first}");
        let changes = turns.iter().map(|t| c.caller_turn(t)).collect();
        (changes, c.lang())
    }

    #[test]
    fn a_translated_call_follows_another_language_of_its_script_told_by_its_words() {
        crate::locales_store::testing::use_builtin();
        let to = |code: &str| Some(Spoken::Lang(ext(code)));
        // Italian to Indonesian and to Vietnamese, Polish to Turkish (Latin
        // letters), Ukrainian to Russian and back (Cyrillic): two clear turns.
        for (from, first, turns, code) in [
            (
                "it",
                IT_SAID,
                [
                    "Maaf, saya tidak bisa datang hari ini, nanti saya telepon lagi ya.",
                    "Iya, paketnya titip di rumah tetangga saja, terima kasih.",
                ],
                "id",
            ),
            (
                "it",
                IT_SAID,
                ["Dạ, tôi không có ở nhà, anh gọi lại sau nhé.", "Vâng, anh cứ để hàng ở cửa giúp tôi, cảm ơn anh."],
                "vi",
            ),
            (
                "pl",
                "Dzień dobry, jestem kurierem, czy pani jest teraz w domu?",
                ["Merhaba, kargo için arıyorum, şimdi evde misiniz?", "Evet, tamam, teşekkür ederim, yarın tekrar ararım."],
                "tr",
            ),
            (
                "uk",
                "Добрий день, це кур'єр, ви сьогодні вдома?",
                ["Здравствуйте, это курьер, вы сейчас дома?", "Хорошо, тогда я оставлю посылку у соседей, если можно."],
                "ru",
            ),
            (
                "ru",
                "Здравствуйте, это курьер, вы сейчас дома?",
                ["Вибачте, я не розумію, можна українською, будь ласка?", "Добре, залиште посилку біля дверей, я її потім заберу."],
                "uk",
            ),
            (
                "ar",
                AR_SAID,
                [FA_SAID, FA_SAID],
                "fa",
            ),
            (
                "ar",
                AR_SAID,
                [
                    "السلام علیکم، میں کورئیر کمپنی سے بات کر رہا ہوں، آپ گھر پر ہیں؟",
                    "جی شکریہ، میں آپ کا پارسل آج گھر کے دروازے پر رکھ دیتا ہوں۔",
                ],
                "ur",
            ),
        ] {
            let (changes, lang) = run(from, first, &turns);
            assert_eq!(changes, vec![None, to(code)], "{from} -> {code}");
            assert_eq!(lang, Some(ext(code)), "{from} -> {code}");
        }
        // One such turn between turns of the call's language changes nothing.
        let (_, lang) = run("it", IT_SAID, &["Maaf, saya tidak bisa datang hari ini, nanti saya telepon lagi ya.", IT_SAID]);
        assert_eq!(lang, Some(ext("it")));
    }

    #[test]
    fn a_translated_call_holds_on_words_that_do_not_tell_another_language() {
        crate::locales_store::testing::use_builtin();
        for (from, first, turns) in [
            // One Persian turn then one Urdu turn (not two of the same language), or Pashto, keep an Arabic call.
            ("ar", AR_SAID, [FA_SAID, "السلام علیکم، میں کورئیر کمپنی سے بات کر رہا ہوں، آپ گھر پر ہیں؟"]),
            ("ar", AR_SAID, ["سلام، زه د پوست له شرکت څخه زنګ وهم، ستاسو لپاره بسته لرم", "سلام، زه د پوست له شرکت څخه زنګ وهم، ستاسو لپاره بسته لرم"]),
            // An English word, a name, a short reply in an Italian call.
            ("it", IT_SAID, ["Sì, perfetto, mi mandi tutto per email, grazie, okay?", "Pronto, sono Budi Santoso, il corriere, ho un pacco per lei."]),
            ("it", IT_SAID, ["Iya, terima kasih.", "Iya, terima kasih."]),
            ("it", IT_SAID, ["Sì, grazie.", "Va bene, a domani."]),
            // Belarusian and Bulgarian are not Russian in a Ukrainian call.
            ("uk", "Добрий день, це кур'єр, ви сьогодні вдома?", ["Добры дзень, я кур'ер, вы сёння дома?", "Здравейте, аз съм куриерът, вкъщи ли сте днес?"]),
            ("uk", "Добрий день, це кур'єр, ви сьогодні вдома?", ["Так, дякую.", "Добре, дякую, до побачення."]),
        ] {
            let (changes, lang) = run(from, first, &turns);
            assert_eq!(changes, vec![None, None], "{from}: {turns:?}");
            assert_eq!(lang, Some(ext(from)), "{from}: {turns:?}");
        }
    }

    #[test]
    fn the_ai_drifting_from_a_translated_language_into_a_core_one_is_told() {
        crate::locales_store::testing::use_table();
        let mut c = CallLanguage::new(ext("it"), ext("it"));
        c.caller_turn(IT_SAID);
        // Its own language, or another read from the letters: no drift.
        assert_eq!(c.ai_turn("Sì, va bene, lo lasci pure in portineria, grazie mille.", true), None);
        assert_eq!(c.ai_turn(TH_SAID, true), None);
        // Clearly English: a drift, named for the call's language.
        let d = c.ai_turn("Okay, you can leave the package at the front desk, thank you so much.", true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::En, ext("it")));
        let note = crate::prompts::language_drift_note(ext("it"), ext("it"), false, None);
        assert!(note.contains("Italian"), "{note}");
        let mut c = CallLanguage::new(ext("ar"), ext("ar"));
        c.caller_turn(AR_SAID);
        assert_eq!(c.ai_turn("حسنًا، اترك الطرد عند الباب، شكرًا لك.", true), None);
        assert!(c.ai_turn("Hola, sí, puede dejar el paquete en la puerta, muchas gracias por todo.", true).is_some());
    }
}

/// A call the caller has spoken clearly is not carried off by one misheard line.
#[cfg(test)]
mod one_misheard_line {
    use super::*;
    use crate::urgency::read_language;

    fn clear_in(said: &str, lang: Lang) {
        let r = read_language(said).unwrap_or_else(|| panic!("nothing read: {said}"));
        assert!(r.clear && (r.lang == lang || (r.lang.is_zh() && lang.is_zh())), "{said}: {r:?}");
    }

    /// Two clear lines in each language.
    pub(super) const LINES: &[(Lang, &str, &str)] = &[
        (Lang::ZhTw, "你好，我是快遞，你的包裹要放哪裡？", "那我就幫你放在一樓管理室，等一下記得去拿喔。"),
        (
            Lang::Ja,
            "もしもし、大和運輸の田中です。お荷物のお届けに参りました。",
            "では、管理人室に預けておきますので、後で受け取ってください。",
        ),
        (Lang::Ko, "여보세요, 택배 왔는데 집에 계세요?", "네, 그럼 경비실에 맡겨 둘게요. 나중에 찾아가세요."),
        (
            Lang::Es,
            "Hola, buenas tardes, le llamo de la empresa de mensajería por un paquete para el señor.",
            "Si no está en casa, lo dejo en la portería y él lo recoge después.",
        ),
        (
            Lang::Fr,
            "Bonjour, je vous appelle pour le colis de monsieur, il est chez le gardien.",
            "Si vous n'êtes pas là, je le laisse chez le voisin et vous le récupérez ce soir.",
        ),
        (
            Lang::De,
            "Guten Tag, ich habe ein Paket für Sie, sind Sie heute zu Hause?",
            "Wenn Sie nicht da sind, gebe ich es beim Nachbarn ab und Sie holen es heute Abend.",
        ),
    ];

    /// Real call: a US SIM opened in English, the caller spoke Japanese, and
    /// one of their Japanese lines was written down as Spanish.
    #[test]
    fn a_spanish_misreading_in_a_japanese_call_does_not_move_it() {
        let (_, ja1, ja2) = LINES[1];
        let (_, es1, _) = LINES[3];
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
        assert_eq!(c.caller_turn(ja1), Some(Spoken::Lang(Lang::Ja)));
        assert_eq!(c.caller_turn(ja2), None);
        let misread = "¿Cómo es lo de ustedes? ¿Qué es lo que va a hacer?";
        assert_eq!(c.caller_turn(misread), None);
        assert_eq!(c.lang(), Some(Lang::Ja));
        // The AI answering in Spanish is told to keep to Japanese.
        let d = c.ai_turn(es1, true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::Es, Lang::Ja));
        // Back in Japanese: the Spanish line is forgotten, one more changes nothing.
        assert_eq!(c.caller_turn(ja2), None);
        assert_eq!(c.caller_turn(misread), None);
        assert_eq!(c.lang(), Some(Lang::Ja));
    }

    /// Their words came in only after the AI began to answer, so they are read
    /// with the next turn: two languages in one turn are no evidence for either.
    #[test]
    fn the_late_end_of_the_last_turn_is_read_apart_from_this_one() {
        let (_, ja1, ja2) = LINES[1];
        let (_, es1, es2) = LINES[3];
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
        assert_eq!(c.caller_turn(""), None);
        assert_eq!(c.caller_turn(&format!("{ja1}{es1}")), None);
        // Spanish once more is only the first in a row.
        assert_eq!(c.caller_turn(es1), None);
        assert_eq!(c.caller_turn(es2), Some(Spoken::Lang(Lang::Es)));
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
        assert_eq!(c.caller_turn("もしもし、大和運輸の田中です。¿Cómo es lo de ustedes? ¿Qué es lo que va a hacer?"), None);
        c.caller_turn(ja1);
        c.caller_turn(ja2);
        assert_eq!(c.lang(), Some(Lang::Ja));
        // One script, stray words of another in it: one part.
        assert_eq!(script_parts("好啦OK，那我等一下用LINE傳給你").len(), 1);
        assert_eq!(script_parts("Hi, this is 王小明 calling about the package for your office").len(), 1);
        assert_eq!(script_parts("").len(), 1);
        assert_eq!(script_parts(&format!("{ja1}{es1}")).len(), 2);
    }

    #[test]
    fn the_first_clear_line_moves_the_opening_only_into_a_base_language() {
        for &(lang, said, two) in LINES {
            let opening = if lang == Lang::En { Lang::Es } else { Lang::En };
            let mut c = CallLanguage::new(opening, opening).with_base([lang], false);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(lang)), "{said}");
            // Outside the base, the first turn with content moves it too.
            let mut c = CallLanguage::new(opening, opening);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(lang)), "{said}");
            assert_eq!(c.caller_turn(two), None, "{two}");
        }
    }

    #[test]
    fn a_settled_call_moves_only_on_two_clear_lines_in_a_row() {
        for (i, &(from, first, _)) in LINES.iter().enumerate() {
            let (to, one, two) = LINES[(i + 1) % LINES.len()];
            clear_in(one, to);
            clear_in(two, to);
            let mut c = CallLanguage::new(from, from);
            assert_eq!(c.caller_turn(first), None, "{first}");
            assert_eq!(c.caller_turn(one), None, "{from:?}: {one}");
            assert_eq!(c.lang(), Some(from), "{one}");
            assert_eq!(c.caller_turn(two), Some(Spoken::Lang(to)), "{from:?}: {two}");
            // Back to the language it opened in, a base language: one clear line.
            let (_, back, _) = LINES[i];
            assert_eq!(c.caller_turn(back), Some(Spoken::Lang(from)), "{to:?}: {back}");
        }
    }

    #[test]
    fn kanji_alone_on_a_japanese_call_is_no_chinese() {
        let mut c = CallLanguage::new(Lang::Ja, Lang::Ja);
        c.caller_turn("もしもし、宅配便です。");
        for said in ["大和運輸田中", "管理人室", "大和運輸の田中"] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.lang(), Some(Lang::Ja));
        // Whole Chinese sentences still count: two move the call.
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), None);
        assert_eq!(c.caller_turn("那我就幫你放在一樓管理室，等一下記得去拿喔。"), Some(Spoken::Lang(Lang::ZhTw)));
    }

    const SHORT_WORDS: &[&str] = &["Sí.", "Oi.", "Hi.", "Ja.", "Да.", "はい。", "네.", "喂", "Oui.", "Sim"];

    #[test]
    fn one_or_two_stray_words_do_not_change_the_language_of_the_call() {
        for opening in [Lang::En, Lang::ZhTw, Lang::Ja, Lang::De, Lang::Fr] {
            let mut c = CallLanguage::new(opening, Lang::ZhTw);
            for said in SHORT_WORDS {
                assert_eq!(c.caller_turn(said), None, "{opening:?}: {said}");
                assert_eq!(c.lang(), Some(c.same_variant(opening)), "{opening:?}: {said}");
            }
        }
        // Also after the call has settled.
        let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
        c.caller_turn("Hello, I am calling from the courier about a package for your office");
        for said in SHORT_WORDS {
            assert_eq!(c.caller_turn(said), None, "{said}");
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.lang(), Some(Lang::En));
    }

    #[test]
    fn whole_sentences_in_another_language_move_the_call_on_the_second() {
        let lines = [
            ("Buenos días, le llamo de la empresa de mensajería por un paquete que tengo para usted", Lang::Es),
            ("Bonjour, je vous appelle de la société de livraison à propos d'un colis pour vous", Lang::Fr),
            ("すみません、宅配便です。今ご自宅にいらっしゃいますか？", Lang::Ja),
            ("여보세요, 택배 왔는데 집에 계세요?", Lang::Ko),
        ];
        for (said, to) in lines {
            let mut c = CallLanguage::new(Lang::En, Lang::ZhTw);
            c.caller_turn("Sí.");
            // A stray word is not content: the sentence after it is the first turn with content.
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(to)), "{said}");
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
    }

    #[test]
    fn the_ai_following_a_stray_word_into_another_language_is_told() {
        for (said, ai) in [("Sí.", Lang::Es), ("Oi.", Lang::Pt), ("Ja.", Lang::De), ("Oui.", Lang::Fr), ("はい。", Lang::Ja), ("네.", Lang::Ko)] {
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(c.caller_turn(said), None);
            let d = c.ai_turn(said, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((d.ai, d.call), (ai, Lang::En), "{said}");
        }
        // The call's own greeting or "yes" is no drift.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.ai_turn("Hi.", true), None);
        assert_eq!(c.ai_turn("Yes.", true), None);
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(c.ai_turn("喂？", true), None);
        let mut c = CallLanguage::new(Lang::Pt, Lang::Pt);
        assert_eq!(c.ai_turn("Oi.", true), None);
        // Not while it cannot be told.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.ai_turn("Sí.", false), None);
    }

    #[test]
    fn a_short_word_on_a_call_in_a_language_without_a_setting_is_no_drift() {
        for code in ["nl", "sv", "ro"] {
            for said in ["Ja.", "Hallo.", "Salut."] {
                let mut c = CallLanguage::new(Lang::Ext(crate::locale::Ext::from_code(code).unwrap()), Lang::En);
                assert_eq!(c.ai_turn(said, true), None, "{code}: {said}");
            }
        }
    }
}

/// Only a certain change moves the call (2026-11-27): a Taiwan SIM set to
/// Traditional Chinese took calls from a US number whose 「喂」 the
/// speech-to-text wrote as 「Sí.」, 「Oi.」, 「Hallo」 or 「das Frühstück」, and the
/// AI answered in Spanish, Portuguese or German.
#[cfg(test)]
mod certain_switch {
    use super::one_misheard_line::LINES;
    use super::*;

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    /// A number from the US on a Taiwan SIM (its main language Traditional
    /// Chinese): opens in English, Chinese is the owner's.
    fn tw_sim_us_number() -> CallLanguage {
        CallLanguage::new(Lang::En, Lang::ZhTw).with_base([Lang::ZhTw], false)
    }

    const ZH_LINE: &str = "你好，我是快遞，你的包裹要放哪裡？";
    const EN_LINE: &str = "I need to know if you are at home right now.";
    const TH_SAID: &str = "สวัสดีค่ะ มีพัสดุมาส่งค่ะ อยู่บ้านไหมคะ";
    const IT_SAID: &str = "Buongiorno, sono il corriere, ho un pacco per lei, posso lasciarlo in portineria?";

    /// Hellos and short words that speech-to-text may write in any language.
    const MISHEARD: &[&str] = &[
        "Oi.", "Sí.", "Hallo", "das Frühstück", "Ja.", "Hallo?", "Oi, oi.", "喂？", "はい。", "네.", "Oui.", "Да.",
        "Pronto?", "Alô?", "Allô ?", "Ciao.", "Привет.", "สวัสดี", "Xin chào", "Halo.", "Hello?", "もしもし", "여보세요",
        "你好你好", "Guten Tag", "Hola, buenas.", "Hello hello",
    ];

    #[test]
    fn a_hello_misheard_as_another_language_moves_nothing() {
        let mut c = tw_sim_us_number();
        for said in MISHEARD {
            assert_eq!(c.caller_turn(said), None, "{said}");
            assert_eq!(c.lang(), Some(Lang::En), "{said}");
        }
        // A clear Chinese line: Chinese; a clear English one: English again.
        assert_eq!(c.caller_turn(ZH_LINE), Some(Spoken::Lang(Lang::ZhTw)));
        for said in MISHEARD {
            assert_eq!(c.caller_turn(said), None, "{said}");
            assert_eq!(c.lang(), Some(Lang::ZhTw), "{said}");
        }
        assert_eq!(c.caller_turn(EN_LINE), Some(Spoken::Lang(Lang::En)));
    }

    #[test]
    fn two_whole_clear_sentences_outside_the_base_move_the_call_and_one_does_not() {
        crate::locales_store::testing::use_table();
        let (_, es1, es2) = LINES[3];
        let (_, ja1, ja2) = LINES[1];
        let (_, ko1, ko2) = LINES[2];
        for (one, two, to) in [
            (es1, es2, Spoken::Lang(Lang::Es)),
            (ja1, ja2, Spoken::Lang(Lang::Ja)),
            (ko1, ko2, Spoken::Lang(Lang::Ko)),
            (TH_SAID, TH_SAID, Spoken::Lang(ext("th"))),
            (IT_SAID, IT_SAID, Spoken::Lang(ext("it"))),
        ] {
            let mut c = tw_sim_us_number();
            assert_eq!(c.caller_turn(one), Some(to), "{one}");
            assert_eq!(c.caller_turn(two), None, "{two}");
            // The first line moved it; English, a base language, takes it back, and
            // one more line of the other language does not.
            let mut c = tw_sim_us_number();
            assert_eq!(c.caller_turn(one), Some(to), "{one}");
            assert_eq!(c.caller_turn(EN_LINE), Some(Spoken::Lang(Lang::En)), "{one}");
            assert_eq!(c.caller_turn(two), None, "{two}");
            assert_eq!(c.lang(), Some(Lang::En), "{two}");
        }
        // A clear line too short to be a whole sentence (「はい、はい。」) counts for nothing.
        let mut c = tw_sim_us_number();
        for _ in 0..3 {
            assert_eq!(c.caller_turn("はい、はい。"), None);
        }
        assert_eq!(c.lang(), Some(Lang::En));
    }

    #[test]
    fn a_plain_request_for_a_language_moves_the_call_at_once() {
        crate::locales_store::testing::use_table();
        let core: &[(Lang, Lang, &str, Lang)] = &[
            (Lang::ZhTw, Lang::ZhTw, "Sorry, I don't speak Chinese, can you speak English?", Lang::En),
            (Lang::Ja, Lang::Ja, "すみません、可以講中文嗎？", Lang::ZhTw),
            (Lang::Ko, Lang::ZhCn, "你好，可以说中文吗？", Lang::ZhCn),
            (Lang::ZhTw, Lang::ZhTw, "日本語で話してもらえますか？", Lang::Ja),
            (Lang::ZhTw, Lang::ZhTw, "영어로 말해 주세요.", Lang::En),
            (Lang::En, Lang::En, "여보세요? 한국어 할 줄 아세요?", Lang::Ko),
            (Lang::En, Lang::En, "¿Puede hablar español, por favor?", Lang::Es),
            (Lang::En, Lang::En, "Vous parlez français ?", Lang::Fr),
            (Lang::En, Lang::En, "Können wir bitte Deutsch sprechen?", Lang::De),
            (Lang::En, Lang::En, "Você fala português?", Lang::Pt),
            (Lang::Es, Lang::Es, "English, please.", Lang::En),
            (Lang::En, Lang::En, "中文。", Lang::ZhTw),
        ];
        for &(opening, prompt, said, to) in core {
            assert!(asks_for_language(said).is_some_and(|l| l == to || (l.is_zh() && to.is_zh())), "{said}");
            let mut c = CallLanguage::new(opening, prompt);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(to)), "{said}");
        }
        // Answering a request at once is no drift, even when the request came in late.
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        c.caller_turn("Sorry, I don't speak Chinese, can you speak English?");
        assert_eq!(c.ai_turn("Okay, just leave it at the front desk, thank you so much.", true), None);
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        let (_, ja1, _) = LINES[1];
        assert_eq!(c.ai_turn_after(ja1, "日本語で話してもらえますか？", true), None);
        for (said, code) in [
            ("Parla italiano?", "it"),
            ("Говорите по-русски?", "ru"),
            ("พูดภาษาไทยได้ไหมครับ", "th"),
            ("Anh nói tiếng Việt được không?", "vi"),
            ("Bisa bahasa Indonesia?", "id"),
        ] {
            assert_eq!(asks_for_language(said), Some(ext(code)), "{said}");
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert!(c.caller_turn(said).is_some(), "{said}");
            assert_ne!(c.lang(), Some(Lang::En), "{said}");
        }
        // A "not" counts for its own language only, with no mark between the two halves.
        for (said, to) in [
            ("我不會講中文可以講英文嗎", Lang::En),
            ("我不会讲中文可以讲英文吗", Lang::En),
            ("I don't speak Chinese can you speak English", Lang::En),
            ("No hablo inglés puede hablar español", Lang::Es),
            ("Je ne parle pas anglais vous parlez français", Lang::Fr),
            ("Ich spreche kein Englisch können wir Deutsch sprechen", Lang::De),
            ("Não falo inglês você fala português", Lang::Pt),
            ("英語は話せません日本語でお願いします", Lang::Ja),
            ("영어 못해요 한국어로 말해 주세요", Lang::Ko),
            // A "no" that opens the turn, its comma lost, is no "not" of the name.
            ("no can you speak English", Lang::En),
            ("No sorry can you speak English", Lang::En),
            ("No ¿puede hablar español?", Lang::Es),
            // 「能不能」「會不會」 ask.
            ("你能不能講英文？", Lang::En),
            ("你会不会说日文？", Lang::Ja),
            ("可不可以用英文？", Lang::En),
            ("要不要改講英文？", Lang::En),
        ] {
            assert!(asks_for_language(said).is_some_and(|l| l == to || (l.is_zh() && to.is_zh())), "{said}: {:?}", asks_for_language(said));
        }
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(c.caller_turn("我不會講中文可以講英文嗎"), Some(Spoken::Lang(Lang::En)));
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.caller_turn("No hablo inglés puede hablar español"), Some(Spoken::Lang(Lang::Es)));
        // A "not", a statement or a question about a word asks for nothing.
        for said in [
            "我不要講英文",
            "我不要讲英文",
            "我不會講英文也不會講日文",
            "I don't want to speak English",
            "No quiero hablar inglés",
            "I don't speak Chinese.",
            "我不會講英文",
            "Je ne parle pas anglais.",
            "Ich spreche kein Spanisch.",
            "Não falo inglês.",
            "No hablo francés.",
            "英語は話せません。",
            "영어 못해요.",
            "I'm calling from the English school about your son's class.",
            "這份文件是英文的",
            "這個字用英文怎麼說？",
            "他說英文名字叫 Tom",
            // Asking not to speak a language, politely or as a question.
            "可以不講英文嗎？",
            "可以不讲英文吗？",
            "我不想講英文可以嗎？",
            "不用講英文了嗎？",
            "能不能不說日文？",
            "I wouldn't speak English",
            "Don't ask me to speak English",
            "Please stop speaking English",
            "I didn't speak English",
            "Je ne veux pas parler anglais",
        ] {
            assert_eq!(asks_for_language(said), None, "{said}");
        }
    }

    /// Names of two words, "not"s that ask, and "not"s said after the name, in
    /// each language they come up in.
    #[test]
    fn requests_and_refusals_in_more_shapes_are_told_apart() {
        crate::locales_store::testing::use_table();
        for (said, to) in [
            // Names of two words, asked for.
            ("Bisa bahasa Indonesia?", ext("id")),
            ("Can you speak bahasa Indonesia?", ext("id")),
            ("Anh nói tiếng Việt được không?", ext("vi")),
            ("Tiếng Việt?", ext("vi")),
            // Chinese "A or not A", also further from the name.
            ("能不能麻煩你講英文？", Lang::En),
            ("你講不講英文？", Lang::En),
            ("你讲不讲英文？", Lang::En),
            ("你說不說中文？", Lang::ZhTw),
            ("你说不说日文", Lang::Ja),
            ("你用不用英文？", Lang::En),
            // Japanese 「〜ませんか」 asks politely.
            ("英語で話せませんか？", Lang::En),
            ("中国語はできませんか", Lang::ZhTw),
            ("韓国語は話せませんか？", Lang::Ko),
            // A "not" in a question that asks.
            ("Can't you speak English?", Lang::En),
            ("Why don't you speak English?", Lang::En),
            ("Couldn't you speak Spanish please", Lang::Es),
            ("¿No habla inglés?", Lang::En),
            ("¿No hablas español?", Lang::Es),
            ("¿No puedes hablar inglés?", Lang::En),
            ("Você não fala inglês?", Lang::En),
            ("Vous ne parlez pas anglais ?", Lang::En),
            ("Können Sie nicht Englisch sprechen?", Lang::En),
        ] {
            assert!(
                asks_for_language(said).is_some_and(|l| l == to || (l.is_zh() && to.is_zh())),
                "{said}: {:?}",
                asks_for_language(said)
            );
        }
        for said in [
            // Names of two words, refused.
            "I don't speak bahasa Indonesia",
            "Sorry, I can't speak tiếng Việt",
            "I can't speak tiếng Việt.",
            // Korean "don't speak it".
            "영어로 하지 말아 주세요",
            "중국어로 말하지 마세요",
            "영어로 말하지 말아 줄래요?",
            "일본어로 말하지 마십시오.",
            // Chinese: a "not" stays a "not".
            "能不能不說日文？",
            "可以不講英文嗎？",
            "不用不用講英文",
            // Japanese: a statement.
            "英語は話せません。",
            "中国語はできません。",
            // A "not" that is no question, or not about the one asked.
            "I wouldn't speak English",
            "I don't speak English?",
            "No hablo inglés?",
            "Je ne parle pas anglais ?",
            "Ich spreche kein Englisch?",
            "Não falo inglês?",
        ] {
            assert_eq!(asks_for_language(said), None, "{said}");
        }
        // Korean: 「말고」 refuses the name before it only.
        assert_eq!(asks_for_language("영어 말고 한국어로 해 주세요"), Some(Lang::Ko));
    }

    #[test]
    fn other_sims_and_numbers_keep_their_language_on_short_words() {
        let (_, ja1, _) = LINES[1];
        let (_, de1, _) = LINES[5];
        // A Japanese SIM taking a Korean number: opens in Korean, Japanese is the SIM's.
        let jp_kr = || CallLanguage::new(Lang::Ko, Lang::Ja);
        // A German owner taking a French number.
        let de_fr = || CallLanguage::new(Lang::Fr, Lang::De);
        // An English owner, and a Simplified Chinese one, taking a local number.
        let en = || CallLanguage::new(Lang::En, Lang::En);
        let cn = || CallLanguage::new(Lang::ZhCn, Lang::ZhCn);
        for (name, mut c, lang) in [
            ("jp sim, kr number", jp_kr(), Lang::Ko),
            ("de owner, fr number", de_fr(), Lang::Fr),
            ("en owner, local", en(), Lang::En),
            ("zh-CN owner, local", cn(), Lang::ZhCn),
        ] {
            for said in MISHEARD {
                assert_eq!(c.caller_turn(said), None, "{name}: {said}");
                assert_eq!(c.lang(), Some(lang), "{name}: {said}");
            }
        }
        // Their base languages still move on one clear line.
        let mut c = jp_kr();
        assert_eq!(c.caller_turn(ja1), Some(Spoken::Lang(Lang::Ja)));
        let mut c = de_fr();
        assert_eq!(c.caller_turn(de1), Some(Spoken::Lang(Lang::De)));
    }

    #[test]
    fn the_ai_moving_to_a_third_language_is_told_even_after_a_misread_word() {
        let (_, es1, _) = LINES[3];
        let (_, ja1, _) = LINES[1];
        for (caller, ai, lang) in [
            ("Sí.", "Sí.", Lang::Es),
            ("Oi.", "Oi.", Lang::Pt),
            ("Hallo", "Hallo?", Lang::De),
            ("das Frühstück", "Hallo?", Lang::De),
            ("Sí, sí, gracias.", es1, Lang::Es),
            ("はい、はい。", ja1, Lang::Ja),
        ] {
            let mut c = tw_sim_us_number();
            c.caller_turn(caller);
            let d = c.ai_turn(ai, true).unwrap_or_else(|| panic!("{caller} -> {ai}"));
            assert_eq!((d.ai, d.call), (lang, Lang::En), "{caller} -> {ai}");
        }
        // After the call moved to Chinese, Spanish from the AI is a drift too.
        let mut c = tw_sim_us_number();
        c.caller_turn(ZH_LINE);
        c.caller_turn("Sí.");
        let d = c.ai_turn("Sí.", true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::Es, Lang::ZhTw));
    }

    #[test]
    fn with_reply_in_callers_language_off_the_call_keeps_to_its_base() {
        let (_, es1, es2) = LINES[3];
        let mut c = tw_sim_us_number().following_others(false);
        assert_eq!(c.caller_turn(es1), None);
        assert_eq!(c.caller_turn(es2), None);
        assert_eq!(c.caller_turn("¿Puede hablar español, por favor?"), None);
        assert_eq!(c.lang(), Some(Lang::En));
        assert!(c.ai_turn_after(es1, "¿Puede hablar español, por favor?", true).is_some());
        // Its base languages still.
        assert_eq!(c.caller_turn(ZH_LINE), Some(Spoken::Lang(Lang::ZhTw)));
        assert_eq!(c.caller_turn("Can you speak English, please?"), Some(Spoken::Lang(Lang::En)));
    }

    #[test]
    fn a_call_opened_the_local_way_takes_that_language_on_one_line() {
        // Italian without a setting here: an Italian SIM opened the Italian way.
        crate::locales_store::testing::use_empty();
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw).with_base(std::iter::empty(), true);
        assert_eq!(c.caller_turn(IT_SAID), Some(Spoken::Other));
        // Without it as a base language, the first whole sentence still moves the call.
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(c.caller_turn(IT_SAID), Some(Spoken::Other));
    }
}

/// The AI following the caller's first whole sentence (2026-12-05): a Taiwan
/// SIM (base Traditional Chinese and English) took a call in Japanese; the AI
/// answered the first line in Japanese, was told to keep to Chinese, and said
/// one line in Chinese before the second Japanese line moved the call.
#[cfg(test)]
mod follow_first_sentence {
    use super::one_misheard_line::LINES;
    use super::*;

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    fn tw_sim(follow: bool) -> CallLanguage {
        CallLanguage::new(Lang::ZhTw, Lang::ZhTw).with_base([Lang::En], false).following_others(follow)
    }

    const ZH_LINE: &str = "你好，我是快遞，你的包裹要放哪裡？";
    const JA_REPLY: &str = "はい、どちら様でしょうか。お荷物の件ですか？";
    const KO_REPLY: &str = "네, 지금 집에 없어서요. 경비실에 맡겨 주세요.";
    const ES_REPLY: &str = "Sí, claro, puede dejar el paquete en la portería, muchas gracias.";
    const PT_REPLY: &str = "Olá, não estou em casa hoje, você pode deixar com o porteiro, tá bom?";

    /// The caller's first whole line, the AI's answer in its language, and
    /// that language when it is a core one (only those are ever a drift).
    fn cases() -> Vec<(&'static str, &'static str, Option<Lang>)> {
        vec![
            (LINES[1].1, JA_REPLY, Some(Lang::Ja)),
            (LINES[2].1, KO_REPLY, Some(Lang::Ko)),
            (LINES[3].1, ES_REPLY, Some(Lang::Es)),
            ("مرحبا، أنا من شركة التوصيل، عندي طرد لك اليوم", "حسنًا، اترك الطرد عند الباب، شكرًا لك.", None),
            ("สวัสดีค่ะ มีพัสดุมาส่งค่ะ อยู่บ้านไหมคะ", "ได้ค่ะ ฝากไว้ที่นิติบุคคลได้เลยค่ะ ขอบคุณค่ะ", None),
            (
                "Добрый день, я курьер, у меня для вас посылка, вы сегодня дома?",
                "Да, конечно, оставьте посылку у консьержа, спасибо большое.",
                None,
            ),
        ]
    }

    #[test]
    fn the_ai_answering_the_callers_first_whole_line_in_its_language_is_not_told() {
        crate::locales_store::testing::use_table();
        for (said, reply, _) in cases() {
            // Their first whole sentence moves the call, so the AI answering in it is not told.
            let mut c = tw_sim(true);
            assert!(c.caller_turn(said).is_some(), "{said}");
            assert_ne!(c.spoken(), Spoken::Lang(Lang::ZhTw), "{said}");
            assert_eq!(c.ai_turn(reply, true), None, "{said} -> {reply}");
            // Their line came in only after the AI began: the same, the copy already moved.
            let mut c = tw_sim(true);
            assert_eq!(c.ai_turn_after(reply, said, true), None, "late {said} -> {reply}");
        }
        // No reminder was spent: three are still left for a real drift.
        let mut c = tw_sim(true);
        c.caller_turn(LINES[1].1);
        assert_eq!(c.ai_turn(JA_REPLY, true), None);
        for _ in 0..DRIFT_NOTES_MAX {
            assert!(c.ai_turn(KO_REPLY, true).is_some());
        }
        assert_eq!(c.ai_turn(KO_REPLY, true), None);
    }

    #[test]
    fn with_reply_in_callers_language_off_following_the_caller_is_still_told() {
        crate::locales_store::testing::use_table();
        for (said, reply, core) in cases() {
            let mut c = tw_sim(false);
            assert_eq!(c.caller_turn(said), None, "{said}");
            // Only a core language is a drift; Arabic, Thai, Russian replies never are.
            let d = c.ai_turn(reply, true).map(|d| (d.ai, d.call));
            assert_eq!(d, core.map(|l| (l, Lang::ZhTw)), "{said} -> {reply}");
            let mut c = tw_sim(false);
            let d = c.ai_turn_after(reply, said, true).map(|d| (d.ai, d.call));
            assert_eq!(d, core.map(|l| (l, Lang::ZhTw)), "late {said} -> {reply}");
        }
    }

    #[test]
    fn calls_held_in_arabic_thai_or_russian_let_the_ai_follow_a_first_core_line() {
        crate::locales_store::testing::use_table();
        for code in ["ar", "th", "ru"] {
            for (said, reply, lang) in
                [(LINES[1].1, JA_REPLY, Lang::Ja), (LINES[2].1, KO_REPLY, Lang::Ko), (LINES[3].1, ES_REPLY, Lang::Es)]
            {
                let mut c = CallLanguage::new(ext(code), ext(code));
                assert_eq!(c.caller_turn(said), Some(Spoken::Lang(lang)), "{code}: {said}");
                assert_eq!(c.ai_turn(reply, true), None, "{code}: {said} -> {reply}");
                let mut c = CallLanguage::new(ext(code), ext(code)).following_others(false);
                assert_eq!(c.caller_turn(said), None, "{code}: {said}");
                let d = c.ai_turn(reply, true).map(|d| (d.ai, d.call));
                assert_eq!(d, Some((lang, ext(code))), "{code} off: {said} -> {reply}");
            }
        }
    }

    #[test]
    fn a_language_the_caller_did_not_speak_is_still_told() {
        // An English call; the caller's first line is Spanish, the AI answers in Portuguese.
        let (_, es1, _) = LINES[3];
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(c.caller_turn(es1), Some(Spoken::Lang(Lang::Es)));
        let d = c.ai_turn(PT_REPLY, true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::Pt, Lang::Es));
        // Spanish, theirs, is no drift.
        assert_eq!(c.ai_turn(ES_REPLY, true), None);
        // The same with their line late.
        let mut c = CallLanguage::new(Lang::En, Lang::En);
        assert!(c.ai_turn_after(PT_REPLY, es1, true).is_some());
        // Japanese on a Taiwan SIM's call where the caller spoke Korean.
        let mut c = tw_sim(true);
        c.caller_turn(LINES[2].1);
        let d = c.ai_turn(JA_REPLY, true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::Ja, Lang::Ko));
        // Two languages in one late turn tell neither.
        let mut c = tw_sim(true);
        let late = format!("{}{}", LINES[1].1, LINES[3].1);
        assert!(c.ai_turn_after(JA_REPLY, &late, true).is_some());
    }

    #[test]
    fn a_hello_alone_sets_nothing_to_follow() {
        // 「もしもし」, 「여보세요」, "Hola, buenas": no whole sentence, so the AI
        // answering in that language is told, as before.
        for (hello, reply, lang) in
            [("もしもし", JA_REPLY, Lang::Ja), ("여보세요", KO_REPLY, Lang::Ko), ("Hola, buenas.", ES_REPLY, Lang::Es)]
        {
            let mut c = tw_sim(true);
            assert_eq!(c.caller_turn(hello), None, "{hello}");
            let d = c.ai_turn(reply, true).unwrap_or_else(|| panic!("{hello} -> {reply}"));
            assert_eq!((d.ai, d.call), (lang, Lang::ZhTw), "{hello}");
            let mut c = tw_sim(true);
            assert!(c.ai_turn_after(reply, hello, true).is_some(), "late {hello}");
        }
    }

    #[test]
    fn matching_opening_reply_leaves_the_switch_to_the_next_caller_turn() {
        crate::locales_store::testing::use_builtin();
        let cases = [
            ("お荷物をお届けに来たのですが、明日の午前中はご在宅ですか？", JA_REPLY, Lang::Ja),
            ("택배 기사입니다. 집에 계시면 문 앞에 놓아 드릴까요?", KO_REPLY, Lang::Ko),
            ("Bonjour, je vous appelle pour un colis.", "Oui, vous pouvez laisser le colis chez le gardien.", Lang::Fr),
            ("Hallo, hier ist der Paketdienst. Sind Sie zu Hause?", "Ja, ich bin zu Hause, danke für den Anruf.", Lang::De),
            ("Olá, tenho uma encomenda para você. Está em casa?", PT_REPLY, Lang::Pt),
            ("สวัสดีครับผมเป็นคนส่งของมีพัสดุมาส่งอยู่หน้าบ้านครับ", "ได้ค่ะ ฝากไว้ที่นิติบุคคลได้เลยค่ะ ขอบคุณค่ะ", ext("th")),
            ("مرحبا، أنا مندوب 📦 التوصيل، هل أنت في البيت الآن؟", "حسنًا، اترك الطرد عند الباب، شكرًا لك.", ext("ar")),
            (
                "Добрый день, я курьер, у меня для вас посылка, вы сегодня дома?",
                "Да, конечно, оставьте посылку у консьержа, спасибо большое.",
                ext("ru"),
            ),
        ];
        for (said, reply, lang) in cases {
            for first in ["莫西莫西。這裡是快遞公司。", "莫西莫西。这里是快递公司。"] {
                let mut c = tw_sim(true);
                assert_eq!(c.caller_turn(first), None);
                assert!(c.expects_opening_followup(), "{first}");
                assert_eq!(c.caller_turn(said), None);
                let matches = c.reply_matches_opening_followup(said, reply);
                assert!(matches, "{said} / {reply}");
                assert_eq!(c.ai_turn(reply, !matches), None, "{said}");
                assert_eq!(c.lang(), Some(Lang::ZhTw), "{said}");
                assert_eq!(c.caller_turn(said), Some(Spoken::Lang(lang)), "{said}");
            }
        }
    }

    #[test]
    fn opening_drift_exception_requires_a_whole_matching_reply_and_one_opening_line() {
        let (_, ja, _) = LINES[1];
        for (said, reply) in [
            ("hi 你好", JA_REPLY),
            ("Hola 你好", ES_REPLY),
            (ja, "はい。"),
            (ja, KO_REPLY),
            (ja, ZH_LINE),
        ] {
            let mut c = tw_sim(true);
            c.caller_turn(ZH_LINE);
            c.caller_turn(said);
            assert!(!c.reply_matches_opening_followup(said, reply), "{said} / {reply}");
            assert_eq!(c.lang(), Some(Lang::ZhTw), "{said} / {reply}");
        }
        let mut c = tw_sim(true);
        c.caller_turn(ZH_LINE);
        c.caller_turn(ZH_LINE);
        c.caller_turn(ja);
        assert!(!c.reply_matches_opening_followup(ja, JA_REPLY));
        assert!(c.ai_turn(JA_REPLY, true).is_some());
        assert_eq!(c.lang(), Some(Lang::ZhTw));

        let mut c = tw_sim(false);
        c.caller_turn(ZH_LINE);
        c.caller_turn(ja);
        assert!(!c.reply_matches_opening_followup(ja, JA_REPLY));
        assert!(c.ai_turn(JA_REPLY, true).is_some());
        assert_eq!(c.lang(), Some(Lang::ZhTw));
    }

    /// Hellos, a word or two, and short lines in two languages: nothing is
    /// left pending, so the AI answering in another language is told as before.
    #[test]
    fn hellos_and_short_mixed_lines_leave_nothing_pending() {
        crate::locales_store::testing::use_table();
        const EN_REPLY: &str = "Okay, just leave it at the front desk, thank you so much.";
        let hellos = [
            "hi 你好", "Hello 你好", "Hi, こんにちは", "Hola", "Hola, buenas.", "もしもし", "여보세요", "Hello?", "喂？", "Привет.",
            "สวัสดี", "مرحبا", "OK 好", "はい、はい。", "Sí, sí, gracias.",
        ];
        let replies = [(JA_REPLY, Lang::Ja), (KO_REPLY, Lang::Ko), (ES_REPLY, Lang::Es), (EN_REPLY, Lang::En)];
        for hello in hellos {
            let mut c = tw_sim(true);
            assert_eq!(c.caller_turn(hello), None, "{hello}");
            assert_eq!(c.pending, None, "{hello}");
            assert_eq!(c.late_pending(hello), None, "late {hello}");
            for (reply, lang) in replies {
                let mut c = tw_sim(true);
                c.caller_turn(hello);
                let d = c.ai_turn(reply, true).map(|d| (d.ai, d.call));
                assert_eq!(d, Some((lang, Lang::ZhTw)), "{hello} -> {reply}");
                let mut c = tw_sim(true);
                let d = c.ai_turn_after(reply, hello, true).map(|d| (d.ai, d.call));
                assert_eq!(d, Some((lang, Lang::ZhTw)), "late {hello} -> {reply}");
            }
        }
        // Two whole sentences in two languages in one turn tell neither.
        let mixed = format!("{}{}", LINES[1].1, LINES[3].1);
        let mut c = tw_sim(true);
        assert_eq!(c.caller_turn(&mixed), None);
        assert_eq!(c.pending, None);
        assert!(c.ai_turn(JA_REPLY, true).is_some());
        assert!(c.ai_turn(ES_REPLY, true).is_some());
        // A whole line in the call's language next to one in another script in
        // the same turn: the call's language was spoken, so the AI is told.
        let zh_es = format!("{ZH_LINE}{}", LINES[3].1);
        let mut c = tw_sim(true);
        assert!(c.ai_turn_after(ES_REPLY, &zh_es, true).is_some());
        let mut c = tw_sim(true);
        c.caller_turn(&zh_es);
        assert_eq!(c.pending, Some(Spoken::Lang(Lang::Es)));
        assert!(c.ai_turn(ES_REPLY, true).is_some());
    }

    #[test]
    fn once_the_caller_spoke_the_calls_language_one_other_line_does_not_carry_the_ai() {
        // They spoke Chinese first: one Japanese line may be misheard, so the AI
        // following it is told; the second moves the call and it is not.
        let (_, ja1, ja2) = LINES[1];
        let mut c = tw_sim(true);
        assert_eq!(c.caller_turn(ZH_LINE), None);
        assert_eq!(c.caller_turn(ja1), None);
        assert!(c.ai_turn(JA_REPLY, true).is_some());
        assert_eq!(c.caller_turn(ja2), Some(Spoken::Lang(Lang::Ja)));
        assert_eq!(c.ai_turn(JA_REPLY, true), None);
        // The call settled in Japanese on its own: a Spanish line then is followed only after a second.
        let (_, es1, es2) = LINES[3];
        let mut c = tw_sim(true);
        assert_eq!(c.caller_turn(ja1), Some(Spoken::Lang(Lang::Ja)));
        assert_eq!(c.ai_turn(JA_REPLY, true), None);
        assert_eq!(c.caller_turn(ja2), None);
        assert_eq!(c.caller_turn(es1), None);
        let d = c.ai_turn(ES_REPLY, true).expect("drift");
        assert_eq!((d.ai, d.call), (Lang::Es, Lang::Ja));
        assert_eq!(c.caller_turn(es2), Some(Spoken::Lang(Lang::Es)));
        assert_eq!(c.ai_turn(ES_REPLY, true), None);
    }
}

/// Everyday phone lines in each writing system. The first whole clear line
/// outside the call's base languages moves the call; a line of the call's own
/// language does not. Expected values lock what main reads now.
#[cfg(test)]
mod script_matrix {
    use super::{CallLanguage, Spoken};
    use crate::locale::Lang;

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    fn twice(opening: Lang, said: &str) -> (Option<Spoken>, Option<Spoken>, Option<Lang>) {
        let mut c = CallLanguage::new(opening, opening);
        let first = c.caller_turn(said);
        let second = c.caller_turn(said);
        (first, second, c.lang())
    }

    #[test]
    fn each_scripts_line_locks_the_language_main_reads() {
        let zh = "你好，我是快遞，你的包裹要放在哪裡？";
        let zh_emoji = "你好，包裹📦要放在一樓管理室，等一下來拿。";
        let cn = "你好，我是快递，你的包裹要放在哪里？";
        let ja = "すみません、宅配便です。今ご自宅にいらっしゃいますか？";
        let ko = "택배 기사입니다. 집에 계시면 문 앞에 놓아 드릴까요？";
        let en = "I have a package for your office, are you at home right now?";
        let en_emoji = "I have a package 📦 for your office, are you at home right now?";
        let es = "Buenos días, le llamo de la empresa de mensajería por un paquete que tengo para usted";
        let fr = "Bonjour, je vous appelle de la société de livraison à propos d'un colis pour vous";
        let de = "Guten Tag, ich habe ein Paket für Sie, sind Sie gerade zu Hause?";
        let pt = "Olá, não estou em casa, pode deixar a encomenda com o porteiro, obrigado";
        let it = "Ciao, sono il corriere, ho un pacco per lei, è in casa adesso?";
        let id = "Halo, saya kurir paket, apakah anda ada di rumah sekarang?";
        let vi = "Xin chào, tôi là nhân viên giao hàng, anh có ở nhà không ạ?";
        // Decomposed tones (combining marks), not precomposed letters.
        let vi_marks = "Xin chao\u{0300}, toi giup anh giao hang\u{0323} cho nguoi\u{031B}, co\u{0309} o nha khong a\u{0323}?";
        let ru = "Алло, это курьер, вы сейчас дома? У меня посылка для вас.";
        let el = "Γεια σας, είμαι ο διανομέας και έχω ένα δέμα, είστε στο σπίτι τώρα;";
        let ar = "مرحبا، أنا مندوب التوصيل، هل أنت في البيت الآن؟";
        let ar_emoji = "مرحبا، أنا مندوب 📦 التوصيل، هل أنت في البيت الآن؟";
        let he = "שלום, אני השליח, האם אתה בבית עכשיו?";
        let hi = "नमस्ते, मैं डिलीवरी वाला हूँ, क्या कोई घर पर है?";
        let th = "สวัสดีครับผมเป็นคนส่งของมีพัสดุมาส่งอยู่หน้าบ้านครับ";
        let th_emoji = "สวัสดีครับ📦ผมเป็นคนส่งของมีพัสดุมาส่งอยู่หน้าบ้านครับ";

        // (opening, line, language after two turns; None = a language without a setting)
        let outside: &[(&str, Lang, &str, Option<Lang>)] = &[
            ("han-trad", Lang::En, zh, Some(Lang::ZhTw)),
            ("han-trad-emoji", Lang::En, zh_emoji, Some(Lang::ZhTw)),
            // Simplified on a non-Chinese call is held as the call's Chinese variant, Traditional.
            ("han-simp", Lang::En, cn, Some(Lang::ZhTw)),
            ("kana", Lang::En, ja, Some(Lang::Ja)),
            ("hangul", Lang::En, ko, Some(Lang::Ko)),
            ("latin-en", Lang::ZhTw, en, Some(Lang::En)),
            ("latin-en-emoji", Lang::ZhTw, en_emoji, Some(Lang::En)),
            ("latin-es", Lang::En, es, Some(Lang::Es)),
            ("latin-fr", Lang::En, fr, Some(Lang::Fr)),
            ("latin-de", Lang::En, de, Some(Lang::De)),
            ("latin-pt", Lang::En, pt, Some(Lang::Pt)),
            ("latin-it", Lang::En, it, Some(ext("it"))),
            ("latin-id", Lang::En, id, Some(ext("id"))),
            ("latin-vi", Lang::En, vi, Some(ext("vi"))),
            ("latin-vi-marks", Lang::En, vi_marks, Some(ext("vi"))),
            ("cyrillic-ru", Lang::En, ru, Some(ext("ru"))),
            // Greek and Hebrew letters are not told apart: a language without a setting.
            ("greek", Lang::En, el, None),
            ("arabic", Lang::En, ar, Some(ext("ar"))),
            ("arabic-emoji", Lang::En, ar_emoji, Some(ext("ar"))),
            ("hebrew", Lang::En, he, None),
            ("devanagari-hi", Lang::En, hi, Some(ext("hi"))),
            ("thai", Lang::En, th, Some(ext("th"))),
            ("thai-emoji", Lang::En, th_emoji, Some(ext("th"))),
        ];
        for (name, opening, said, want) in outside {
            let (first, second, lang) = twice(*opening, said);
            let want_spoken = match want {
                Some(l) => Some(Spoken::Lang(*l)),
                None => Some(Spoken::Other),
            };
            assert_eq!(first, want_spoken, "{name} did not move on the first line: {said}");
            assert_eq!(second, None, "{name}: {said}");
            assert_eq!(lang, *want, "{name}");
            assert!(!said.chars().any(|c| c.is_ascii_digit()), "{name}");
        }

        // A line of the call's own language, including simplified on a Traditional call, moves nothing.
        for (name, opening, said) in [("han-trad-home", Lang::ZhTw, zh), ("han-simp-on-trad", Lang::ZhTw, cn), ("latin-en-home", Lang::En, en)] {
            let (first, second, lang) = twice(opening, said);
            assert_eq!((first, second, lang), (None, None, Some(opening)), "{name}");
        }
        // Emoji in the middle does not change the reading of the line without it.
        let (a1, a2, al) = twice(Lang::En, zh);
        let (b1, b2, bl) = twice(Lang::En, zh_emoji);
        assert_eq!((a1, a2, al), (b1, b2, bl));
        let (a1, a2, al) = twice(Lang::ZhTw, en);
        let (b1, b2, bl) = twice(Lang::ZhTw, en_emoji);
        assert_eq!((a1, a2, al), (b1, b2, bl));
    }
}

/// The caller's first turn with content, when it is one whole clear sentence,
/// moves the call. A hello, a word or two, or two languages in one turn do not,
/// and after that turn the two-turn rule is unchanged.
#[cfg(test)]
mod first_content_turn {
    use super::one_misheard_line::LINES;
    use super::*;

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    /// A Taiwan call (Traditional Chinese). Short words and hellos are not content.
    fn zh() -> CallLanguage {
        CallLanguage::new(Lang::ZhTw, Lang::ZhTw)
    }

    #[test]
    fn first_clear_turn_switches() {
        crate::locales_store::testing::use_builtin();
        // Latin, CJK, Devanagari, Thai, Arabic, Cyrillic, Greek, Hebrew.
        let cases: &[(&str, Spoken)] = &[
            ("Hi, this is Mike from FedEx, I have a package for you.", Spoken::Lang(Lang::En)),
            ("すみません、宅配便です。今ご自宅にいらっしゃいますか？", Spoken::Lang(Lang::Ja)),
            ("여보세요, 택배 왔는데 집에 계세요?", Spoken::Lang(Lang::Ko)),
            (
                "Buenos días, le llamo de la empresa de mensajería por un paquete que tengo para usted",
                Spoken::Lang(Lang::Es),
            ),
            ("Buongiorno, sono il corriere, ho un pacco per lei.", Spoken::Lang(ext("it"))),
            ("สวัสดีค่ะ มีพัสดุมาส่งค่ะ อยู่บ้านไหมคะ", Spoken::Lang(ext("th"))),
            ("مرحبا، أنا من شركة التوصيل، عندي طرد لك اليوم", Spoken::Lang(ext("ar"))),
            ("Привет, это курьер, у меня посылка для вас.", Spoken::Lang(ext("ru"))),
            ("नमस्ते, मैं कूरियर से बोल रहा हूँ, आपका पार्सल आया है।", Spoken::Lang(ext("hi"))),
            ("Γεια σας, είμαι ο κούριερ, έχω ένα δέμα.", Spoken::Other),
            ("שלום, אני השליח, יש לי חבילה בשבילך.", Spoken::Other),
        ];
        for (said, to) in cases {
            let mut c = zh();
            assert_eq!(c.caller_turn(said), Some(*to), "{said}");
            assert_eq!(c.spoken(), *to, "{said}");
        }
        // A hello or a word or two is not that turn: the sentence after it still switches.
        let mut c = zh();
        assert_eq!(c.caller_turn("Hi."), None);
        assert_eq!(c.caller_turn("喂？"), None);
        assert_eq!(
            c.caller_turn("Hi, this is Mike from FedEx, I have a package for you."),
            Some(Spoken::Lang(Lang::En))
        );
        // Malay and Indonesian share most words; the reader has only an Indonesian
        // list. A Malaysia call (Malay is a base language, Indonesian is not) holds
        // the sentence in Malay. An Indonesia call may hold the same sentence in Indonesian.
        let ms_said = "Selamat pagi, saya dari kurier, ada bungkusan untuk encik.";
        let ms = ext("ms");
        let id = ext("id");
        let none = std::collections::BTreeMap::new();
        let my = crate::gemini_live::call_lang_plan("0123456789", Some("my"), Lang::ZhTw, "60", &none);
        assert!(my.base_langs.contains(&ms), "Malaysia base: {:?}", my.base_langs);
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw).with_base(my.base_langs.iter().copied(), false);
        assert_eq!(c.caller_turn(ms_said), Some(Spoken::Lang(ms)), "{ms_said}");
        assert_eq!(c.spoken(), Spoken::Lang(ms), "{ms_said}");
        let ind = crate::gemini_live::call_lang_plan("0812345678", Some("id"), Lang::ZhTw, "62", &none);
        assert!(ind.base_langs.contains(&id), "Indonesia base: {:?}", ind.base_langs);
        let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw).with_base(ind.base_langs.iter().copied(), false);
        let got = c.caller_turn(ms_said);
        assert_eq!(c.spoken(), Spoken::Lang(id), "{ms_said} got={got:?}");
        assert!(got.is_none() || got == Some(Spoken::Lang(id)), "{ms_said} {got:?}");
        // The setting off: the first whole sentence does not leave the base.
        let mut c = zh().following_others(false);
        assert_eq!(c.caller_turn("Hi, this is Mike from FedEx, I have a package for you."), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
    }

    #[test]
    fn first_turn_mixed_does_not() {
        crate::locales_store::testing::use_builtin();
        // Hellos and a word or two: nothing moves, and they are not the first turn with content.
        for said in ["Hi.", "Hola, buenas", "喂？", "Sí.", "Oui."] {
            let mut c = zh();
            assert_eq!(c.caller_turn(said), None, "{said}");
            assert_eq!(c.lang(), Some(Lang::ZhTw), "{said}");
            assert_eq!(
                c.caller_turn("Hi, this is Mike from FedEx, I have a package for you."),
                Some(Spoken::Lang(Lang::En)),
                "{said}"
            );
        }
        // A Chinese sentence with one English noun stays Chinese.
        let mut c = zh();
        assert_eq!(c.caller_turn("好啦OK，那我等一下用LINE傳給你"), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        // Half and half: two languages in one turn move nothing, and that turn was content,
        // so one later sentence is not enough.
        let (_, ja1, _) = LINES[1];
        let (_, es1, es2) = LINES[3];
        let mixed = format!("{ja1}{es1}");
        let mut c = zh();
        assert_eq!(c.caller_turn(&mixed), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        assert_eq!(c.caller_turn(es1), None);
        assert_eq!(c.caller_turn(es2), Some(Spoken::Lang(Lang::Es)));
        // Chinese and English, each a whole sentence, in one turn.
        let half = format!("你好，我是快遞，你的包裹要放哪裡？{}", "I have a package for your office, are you at home right now?");
        let mut c = CallLanguage::new(Lang::En, Lang::Ja);
        assert_eq!(c.caller_turn(&half), None);
        assert_eq!(c.lang(), Some(Lang::En));
    }

    #[test]
    fn second_turn_rule_unchanged() {
        crate::locales_store::testing::use_builtin();
        // They spoke the call's language first: one later sentence does not move it, two do.
        let mut c = zh();
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), None);
        let en = "I need to know if you are at home right now.";
        assert_eq!(c.caller_turn(en), None);
        assert_eq!(c.lang(), Some(Lang::ZhTw));
        assert_eq!(c.caller_turn(en), Some(Spoken::Lang(Lang::En)));
        // The first turn already moved the call: a later language still needs two.
        let mut c = zh();
        assert_eq!(
            c.caller_turn("Hi, this is Mike from FedEx, I have a package for you."),
            Some(Spoken::Lang(Lang::En))
        );
        let ja = "では、管理人室に預けておきますので、後で受け取ってください。";
        assert_eq!(c.caller_turn(ja), None);
        assert_eq!(c.lang(), Some(Lang::En));
        assert_eq!(c.caller_turn(ja), Some(Spoken::Lang(Lang::Ja)));
        // Back to a base language: one clear line, as before.
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
    }

    #[test]
    fn extended_script_calls_hold_their_language_across_full_sentences() {
        crate::locales_store::testing::use_builtin();
        let ext = |code: &str| Lang::Ext(crate::locale::Ext::from_code(code).unwrap());
        for (code, said) in [
            ("he", "שלום, כן, יש לנו שולחן פנוי בשעה שבע בערב."),
            ("el", "Καλησπέρα σας, ναι, έχουμε ελεύθερο τραπέζι στις επτά."),
            ("ka", "გამარჯობა, დიახ, შვიდ საათზე თავისუფალი მაგიდა გვაქვს."),
            ("hy", "Բարև ձեզ, այո, ժամը յոթին ազատ սեղան ունենք։"),
            ("am", "ሰላም፣ አዎ በሰባት ሰዓት ክፍት ጠረጴዛ አለን።"),
            ("my", "မင်္ဂလာပါ ညခုနစ်နာရီအတွက် စားပွဲအလွတ်ရှိပါတယ်။"),
            ("lo", "ສະບາຍດີ ຕອນເຈັດໂມງແລງພວກເຮົາມີໂຕະວ່າງຢູ່."),
            ("gu", "નમસ્તે, હા સાંજે સાત વાગ્યે બે લોકો માટે ટેબલ ખાલી છે."),
            ("pa", "ਸਤ ਸ੍ਰੀ ਅਕਾਲ, ਹਾਂ ਸ਼ਾਮ ਸੱਤ ਵਜੇ ਮੇਜ਼ ਖਾਲੀ ਹੈ।"),
            ("kn", "ನಮಸ್ಕಾರ, ಹೌದು ಸಂಜೆ ಏಳು ಗಂಟೆಗೆ ಟೇಬಲ್ ಖಾಲಿ ಇದೆ."),
            ("ml", "നമസ്കാരം, വൈകുന്നേരം ഏഴ് മണിക്ക് ടേബിൾ ഒഴിവുണ്ട്."),
            ("or", "ନମସ୍କାର, ହଁ ସନ୍ଧ୍ୟା ସାତଟାରେ ଟେବୁଲ୍ ଖାଲି ଅଛି।"),
            ("si", "ආයුබෝවන්, ඔව් සවස හතට මේසයක් වෙන් කළ හැකියි."),
            ("nb", "Hei, ja vi har et ledig bord klokken sju i kveld."),
            ("sw", "Habari za jioni, ndiyo tuna meza wazi saa moja usiku."),
        ] {
            let lang = ext(code);
            let mut c = CallLanguage::new(lang, Lang::ZhTw);
            assert_eq!(c.caller_turn(said), None, "{code}: {said}");
            assert_eq!(c.lang(), Some(lang), "{code}");
        }
        // Another script or a clear English turn still moves the call.
        let mut he = CallLanguage::new(ext("he"), Lang::ZhTw);
        assert_eq!(
            he.caller_turn("Καλησπέρα σας, ναι, έχουμε ελεύθερο τραπέζι στις επτά."),
            Some(Spoken::Other)
        );
        let mut el = CallLanguage::new(ext("el"), Lang::ZhTw);
        assert_eq!(
            el.caller_turn("Sorry, we speak English here, how many guests are coming?"),
            Some(Spoken::Lang(Lang::En))
        );
    }
}

/// Most calls are local: the caller speaks the owner's language, with a hello
/// of any kind, "OK", a word or two or a foreign word in a sentence. None of it
/// moves the call or lets the AI leave its language; only a whole sentence
/// read clearly, the same one the prompt tells the model to follow, decides.
/// Lines of simulated calls (2026-12-30) as speech-to-text wrote them.
#[cfg(test)]
mod as_written_on_calls {
    use super::*;

    fn lang(code: &str) -> Lang {
        Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
    }

    fn call(opening: &str, base: &[&str]) -> CallLanguage {
        crate::locales_store::testing::use_builtin();
        CallLanguage::new(lang(opening), lang(opening)).with_base(base.iter().map(|c| lang(c)), false)
    }

    #[test]
    fn english_in_the_calls_own_letters_is_english() {
        for (opening, said) in [
            ("bn", "আসসালামু আলাইকুম ভাই। আই নিড টু কাম বাই দা শপ টুডে টু গেট আ ফোন চেকড। কুড ইউ প্লিজ টেল মি দা এক্সাক্ট অ্যাড্রেস?"),
            ("bn", "আসসালামু আলাইকুম ভাই। আই এম কলিং ফর রবিন ট্যাসেল। ইজ দ্য লিকিং ট্যাপ ফিক্সড ইয়েট?"),
            ("ur", "السلام علیکم، لوک دی پروجیکٹ میٹنگ ہیز بین موو ٹو ٹومارو ایٹ 10:30 بجے صبح۔ ٹیل سیم ٹو برنگ دی پرنٹڈ پلانز ود دیم، اوکے؟"),
            ("ur", "السلام علیکم، آئی ایم کالنگ آن بیہاف آف سیم۔ پلیز ٹیل ہم ٹو کال می بیک ریگارڈنگ اے فٹنگ فار ہز الٹر ٹراؤزرز۔"),
            ("hi", "हैलो, कैन यू टेल सैम दैट द मीटिंग इज़ टुमॉरो?"),
        ] {
            let mut c = call(opening, &["en"]);
            assert_eq!(c.caller_turn(said), Some(Spoken::Lang(Lang::En)), "{said}");
        }
        for (opening, said) in [
            ("bn", "ওহ হ্যালো। আমি স্যামের সাথে যোগাযোগ করার চেষ্টা করছিলাম। আমি কুরিয়ার সার্ভিস থেকে একটি পার্সেল সম্পর্কে কল করছি।"),
            ("ur", "باجی مسئلہ یہ ہے کہ ان کی جو 20 ہزار کی قسط انی ہے وہ رک جائے گی۔ اپ بس وہ کوڈ بتا دیں ورنہ نقصان ہو جائے گا ان کا۔"),
            ("hi", "नमस्ते, मैं बैंक से बात कर रहा हूँ, आपका फोन नंबर बताइए प्लीज।"),
        ] {
            let mut c = call(opening, &["en"]);
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
    }

    #[test]
    fn tamil_in_sinhala_letters_and_arabic_in_hebrew_ones_move_the_call_on_the_first_line() {
        let mut c = call("si", &[]);
        assert_eq!(c.caller_turn("වනක්කම්. වෙල්මිරa බේකരിയා? ඉරු බර්ත්ඩੇ කේක් ඔන්ඩුවඩ වෙලෙ එවලවුනු තෙරිංජුකලම?"), Some(Spoken::Lang(lang("ta"))));
        let mut c = call("he", &[]);
        assert_eq!(c.caller_turn("הלו, מרחבא. בדי אסאל אי שעות בתכוניו מפתחין ואי איאם?"), Some(Spoken::Lang(lang("ar"))));
        let mut c = call("si", &[]);
        assert_eq!(c.caller_turn("ආයුබෝවන්, මට අද කේක් එකක් ගන්න පුළුවන්ද? මිල කීයද කියලා කියන්න."), None);
        let mut c = call("he", &[]);
        assert_eq!(c.caller_turn("שלום, אני רוצה לשאול באיזה שעות אתם פתוחים מחר בבוקר"), None);
    }

    #[test]
    fn a_persian_speaker_on_a_pashto_call_is_followed() {
        for said in [
            "سلام علیکم. صبح بخیر. بخیر زحمتت میدم. جناب رابن تسل هستند؟ سر مسئله شیر آب خراب تماس گرفته بودم.",
            "سلام علیکم، وقت بخیر و رستوران ما خوش آمدید. چطور می‌توانم به شما کمک کنم؟",
        ] {
            assert_eq!(call("ps", &[]).caller_turn(said), Some(Spoken::Lang(lang("fa"))), "{said}");
        }
        for said in [
            "سلام علیکم. وخت په خیر. غوښتل مې پوښتنه وکړم چې د ساعت کاري تاسو څنګه ده؟",
            "سلام علیکم ورور. مهرباني وکړئ دا پیغام ریکارډول بند کړئ. کار مې ورسره دی. زر تر زره کارت نمبر راولېږئ.",
        ] {
            assert_eq!(call("ps", &[]).caller_turn(said), None, "{said}");
        }
    }

    #[test]
    fn serbian_in_latin_letters_is_never_polish() {
        let mut c = call("sr", &[]);
        for said in [
            "Dobar dan, izvolite. Kako vam mogu pomoći danas?",
            "Dobar dan. Proveriću odmah da li imamo slobodan termin za taj četvrtak.",
            "Dogovoreno. Preneću mu sve detalje i šta je sve potrebno da pripremi. Hvala na pozivu. Prijatno.",
        ] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.lang(), Some(lang("sr")));
    }

    #[test]
    fn catalan_on_a_spanish_call_is_catalan() {
        let ca = lang("ca");
        let mut c = call("es", &[]);
        let to = c.caller_turn("Bona tarda. Mira, és que trucava perquè tinc aquí un paquet per al senyor Sam. Però l'adreça no està completa. Necessitaria confirmar el carrer i el número, si pot ser.");
        assert_eq!(to, Some(c.requested(ca)));
        assert_eq!(c.caller_turn("Ah, molt bé, perfecte. Només necessito confirmar el carrer i el número. Moltes gràcies. Fins aviat."), None);
        let mut c = call("es", &[]);
        assert_eq!(c.caller_turn("Hola, buenas tardes, le llamo por un paquete para el señor Sam, ¿me puede confirmar la dirección?"), None);
    }

    #[test]
    fn hindi_in_latin_letters_stays_hindi_to_the_end_of_the_call() {
        let mut c = call("en", &["hi"]);
        let hi = Spoken::Lang(lang("hi"));
        assert_eq!(c.caller_turn("Hello, Sam. Are main bas ye batane ke liye call kiya tha ki wo jo apni project meeting thi na wo ab kal subah 10:30 baje shift ho gayi hai. Please wo printed plan sath mein rakh lena, bhoolna mat."), Some(hi));
        assert_eq!(c.caller_turn("Badhiya. Bas yahi sunna tha. Thank you so much. Ab main phone rakhta hoon. Bye."), None, "still Hindi");
    }

    #[test]
    fn a_settled_call_does_not_go_back_and_forth_on_mixed_lines() {
        let mut c = call("ar", &[]);
        assert_eq!(c.caller_turn("أستاذ سام، just calling from the office to let you know the project meeting got moved to tomorrow at 10:30 in the morning. صباحاً."), Some(Spoken::Lang(Lang::En)));
        for said in ["Exactly يا أخي. Just make sure he doesn't forget the printed plans, okay? شكراً.", "Perfect يا بعد حيلي. يعطيك العافية، goodbye."] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        // A whole turn in the other language still moves it.
        assert_eq!(c.caller_turn("طيب تمام، خليه يرجع لي بأقرب وقت، يعطيك العافية."), Some(Spoken::Lang(lang("ar"))));
    }
}

#[cfg(test)]
mod local_calls {
    use super::*;

    const EN_REPLY: &str = "Okay, just leave it at the front desk, thank you so much.";

    /// A Taiwan owner (Traditional Chinese), a Japan owner and a Mexico owner
    /// (Spanish): what local callers say first or in passing, and the AI's
    /// reply in the call's language.
    fn local() -> [(Lang, &'static [&'static str], &'static str); 3] {
        [
            (
                Lang::ZhTw,
                &["Hello?", "Hello 你好", "OK", "喂？hello", "我要訂 table", "那個 order 好了沒", "好", "對對", "OK，thank you", "Hi，請問是 Alex 嗎？"],
                "好啊，你說，我在聽。",
            ),
            (
                Lang::Ja,
                &["もしもし", "もしもし、Hello?", "OK", "はい", "このorder、まだですか？", "予約のcancelをお願いしたいんですが"],
                "はい、分かりました。どういったご用件でしょうか。",
            ),
            (
                Lang::Es,
                &["¿Bueno?", "OK", "Bueno, sí", "Hola, ¿qué tal?", "Ok, gracias", "Sí, OK, quiero hacer una reserva para el sábado."],
                "Claro, dígame, ¿para cuántas personas sería la reserva?",
            ),
        ]
    }

    #[test]
    fn local_callers_keep_the_call_and_the_ai_in_its_language() {
        crate::locales_store::testing::use_builtin();
        for (lang, lines, reply) in local() {
            // Each line as the caller's first, and all of them in one call.
            for said in lines {
                let mut c = CallLanguage::new(lang, lang);
                assert_eq!(c.caller_turn(said), None, "{lang:?}: {said}");
                assert_eq!(c.lang(), Some(lang), "{lang:?}: {said}");
                assert_eq!(c.ai_turn(reply, true), None, "{lang:?}: {said} -> {reply}");
                // The AI leaving for English on them is still told, back to the call's language.
                let mut c = CallLanguage::new(lang, lang);
                c.caller_turn(said);
                let d = c.ai_turn(EN_REPLY, true).map(|d| (d.ai, d.call));
                assert_eq!(d, Some((Lang::En, lang)), "{lang:?}: {said} -> English");
                let mut c = CallLanguage::new(lang, lang);
                let d = c.ai_turn_after(EN_REPLY, said, true).map(|d| (d.ai, d.call));
                assert_eq!(d, Some((Lang::En, lang)), "{lang:?}: late {said} -> English");
            }
            let mut c = CallLanguage::new(lang, lang);
            for said in lines {
                assert_eq!(c.caller_turn(said), None, "{lang:?}: {said}");
                assert_eq!(c.ai_turn(reply, true), None, "{lang:?}: {said} -> {reply}");
            }
            assert_eq!(c.lang(), Some(lang), "{lang:?}");
        }
    }

    /// A few words of another language before the caller's first whole
    /// sentence ("Is Alex there?"): the call stays a guess. The AI answering
    /// them in their language is not told back; the whole sentence after them
    /// still moves the call at once. English, Spanish, Japanese, Korean.
    #[test]
    fn a_few_words_in_another_language_first_bring_no_reminder_back() {
        crate::locales_store::testing::use_builtin();
        let cases = [
            ("Is Alex there?", EN_REPLY, "I'm calling about the package for your office today.", Lang::En),
            (
                "¿Está Alex ahí?",
                "Sí, claro, puede dejar el paquete en la portería, muchas gracias.",
                "Le llamo de la empresa de mensajería por un paquete para el señor.",
                Lang::Es,
            ),
            (
                "田中さんは？",
                "はい、どちら様でしょうか。お荷物の件ですか？",
                "すみません、宅配便です。今ご自宅にいらっしゃいますか？",
                Lang::Ja,
            ),
            (
                "사장님요?",
                "네, 지금 집에 없어서요. 경비실에 맡겨 주세요.",
                "택배 기사입니다. 집에 계시면 문 앞에 놓아 드릴까요?",
                Lang::Ko,
            ),
        ];
        for (short, reply, whole, lang) in cases {
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
            assert_eq!(c.caller_turn(short), None, "{short}");
            assert_eq!(c.lang(), Some(Lang::ZhTw), "{short}");
            assert_eq!(c.ai_turn(reply, true), None, "{short} -> {reply}");
            assert_eq!(c.caller_turn(whole), Some(Spoken::Lang(lang)), "{short} then {whole}");
            assert_eq!(c.ai_turn(reply, true), None, "{whole} -> {reply}");
            // A third language is still a drift.
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
            c.caller_turn(short);
            let other = if lang == Lang::En { "Sí, claro, puede dejar el paquete en la portería, muchas gracias." } else { EN_REPLY };
            assert!(c.ai_turn(other, true).is_some(), "{short} -> {other}");
            // Once the caller spoke the call's language, the same words carry nothing.
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
            c.caller_turn("你好，我是快遞，你的包裹要放哪裡？");
            c.caller_turn(short);
            assert!(c.ai_turn(reply, true).is_some(), "settled: {short} -> {reply}");
            // With `reply_in_caller_language` off, nothing is followed.
            let mut c = CallLanguage::new(Lang::ZhTw, Lang::ZhTw).following_others(false);
            c.caller_turn(short);
            assert!(c.ai_turn(reply, true).is_some(), "off: {short} -> {reply}");
        }
    }
}

/// A language's name that only describes something else is not a request to
/// switch. A plain request still switches at once. A sentence that does not
/// say which does not switch: speaking that language still does.
#[cfg(test)]
mod mention_is_not_a_request {
    use super::*;

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
    }

    fn wants(got: Option<Lang>, want: Lang) -> bool {
        got.is_some_and(|l| l == want || (l.is_zh() && want.is_zh()))
    }

    /// Two mentions and two real requests for each core language, then Catalan,
    /// Vietnamese and Arabic. A mention must ask for nothing; a request must
    /// ask for that language.
    #[test]
    fn each_language_mention_is_not_a_request_and_a_real_request_still_is() {
        let mentions: &[&str] = &[
            // English.
            "你們的課是用英文上課嗎？",
            "Do you understand the English invoice I sent?",
            // Traditional Chinese, and Simplified Chinese (the same names).
            "Can I speak to the Chinese teacher please?",
            "I want to speak to the Chinese teacher",
            "你們老師會說中文嗎？",
            "你们老师会说中文吗？",
            // Japanese.
            "I'd like to talk to someone about the Japanese lesson",
            "日本語で話している先生はいますか",
            // Korean.
            "Please tell Alex the Korean supplier called",
            "한국어로 된 메뉴 주세요",
            // Spanish.
            "Do you understand the Spanish invoice I sent",
            "¿Tienen clase de español por favor?",
            // French.
            "Could I get the French toast please?",
            "Can I speak to the French teacher please?",
            // German.
            "Can I speak to the German department",
            "Please send the German invoice today",
            // Portuguese.
            "Can I speak to the Portuguese teacher please?",
            "Do you understand the Portuguese invoice I sent?",
            // Vietnamese, Catalan, Arabic.
            "Can I speak to the Vietnamese teacher please?",
            "I'd like to talk about the Vietnamese lesson please",
            "Can I speak to the Catalan teacher please?",
            "Can you check the Catalan class please?",
            "Could I get the Arabic coffee please?",
            "Can I speak to the Arabic teacher please?",
            // The other probes: a name next to a different verb or noun.
            "請問履歷要用英文寫嗎？",
            "這個表格要用英文填還是中文填？",
            "可以幫我翻成英文嗎？",
            "你們有會講韓文的導遊嗎？",
            "Can I order the Thai green curry please",
            "我女兒想學日文，請問有開課嗎？",
            "請問你們的菜單有英文的嗎？",
            "我要報名英文課",
            "他只會講英文，我幫他翻譯",
            "我的英文名字是 Kevin",
            "Is this the Japanese restaurant?",
            "Do you teach Spanish?",
        ];
        for said in mentions {
            assert_eq!(asks_for_language(said), None, "{said}");
        }

        let requests: &[(&str, Lang)] = &[
            ("可以說英文嗎", Lang::En),
            ("Can you speak English?", Lang::En),
            ("English please", Lang::En),
            ("請用中文", Lang::ZhTw),
            ("可以講中文嗎？", Lang::ZhTw),
            ("请说中文", Lang::ZhCn),
            ("可以说中文吗？", Lang::ZhCn),
            ("日本語でお願いします", Lang::Ja),
            ("Can you speak Japanese?", Lang::Ja),
            ("한국어로 해 주세요", Lang::Ko),
            ("Can you speak Korean?", Lang::Ko),
            ("¿Puede hablar español?", Lang::Es),
            ("Can you speak Spanish?", Lang::Es),
            ("Vous parlez français ?", Lang::Fr),
            ("French, please", Lang::Fr),
            ("Können wir bitte Deutsch sprechen?", Lang::De),
            ("Can you speak German?", Lang::De),
            ("Você fala português?", Lang::Pt),
            ("Portuguese, please", Lang::Pt),
            ("Can you speak Vietnamese?", ext("vi")),
            ("Anh nói tiếng Việt được không?", ext("vi")),
            ("Can you speak Catalan?", ext("ca")),
            ("Catalan, please", ext("ca")),
            ("請用加泰文", ext("ca")),
            ("Can you speak Arabic?", ext("ar")),
            ("Arabic, please", ext("ar")),
            ("請用阿拉伯文", ext("ar")),
        ];
        for &(said, want) in requests {
            assert!(wants(asks_for_language(said), want), "{said}: {:?}", asks_for_language(said));
        }
    }

    /// Mentioning a language does not move the call. Asking for one does, at
    /// once. Speaking that language still moves it when the request was not clear.
    #[test]
    fn a_mention_does_not_move_the_call_and_speaking_it_still_does() {
        crate::locales_store::testing::use_table();
        let mut zh = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(zh.caller_turn("你好，我想請問一下你們的課程。"), None);
        assert_eq!(zh.caller_turn("你們的課是用英文上課嗎？"), None);
        assert_eq!(zh.lang(), Some(Lang::ZhTw));
        assert_eq!(zh.caller_turn("I need to know if you are at home right now."), None);
        assert_eq!(zh.caller_turn("I will come by the office this afternoon."), Some(Spoken::Lang(Lang::En)));

        let mut en = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(en.caller_turn("Hi, could I get the French toast please?"), None);
        assert_eq!(en.lang(), Some(Lang::En));
        assert_eq!(en.caller_turn("Can you speak French?"), Some(Spoken::Lang(Lang::Fr)));

        // A Chinese phone, the caller in English: naming the Chinese teacher
        // must not stick the call in Chinese.
        let mut tw = CallLanguage::new(Lang::En, Lang::ZhTw).with_base([Lang::ZhTw], false);
        assert_eq!(tw.caller_turn("I would like to ask about the class schedule."), None);
        assert_eq!(tw.caller_turn("Can I speak to the Chinese teacher please?"), None);
        assert_eq!(tw.lang(), Some(Lang::En));
        assert_eq!(tw.caller_turn("I said I would like to leave a message for her."), None);
        assert_eq!(tw.lang(), Some(Lang::En));

        // Already Chinese: a mention stays, and asking for Chinese is not a change.
        let mut held = CallLanguage::new(Lang::ZhCn, Lang::ZhCn);
        assert_eq!(held.caller_turn("你们老师会说中文吗？"), None);
        assert_eq!(held.lang(), Some(Lang::ZhCn));
        // From another language, naming Chinese in English does not switch.
        // Asking does, into the prompt's Chinese variant.
        let mut cn = CallLanguage::new(Lang::En, Lang::ZhCn);
        assert_eq!(cn.caller_turn("Can I speak to the Chinese teacher please?"), None);
        assert_eq!(cn.lang(), Some(Lang::En));
        assert_eq!(cn.caller_turn("请说中文"), Some(Spoken::Lang(Lang::ZhCn)));
        let mut tw_ask = CallLanguage::new(Lang::Ja, Lang::ZhTw);
        assert_eq!(tw_ask.caller_turn("すみません、授業について伺いたいのですが。"), None);
        assert_eq!(tw_ask.caller_turn("I want to speak to the Chinese teacher"), None);
        assert_eq!(tw_ask.lang(), Some(Lang::Ja));
        assert_eq!(tw_ask.caller_turn("請用中文"), Some(Spoken::Lang(Lang::ZhTw)));

        let mut ja = CallLanguage::new(Lang::En, Lang::En);
        assert_eq!(ja.caller_turn("I'd like to talk to someone about the Japanese lesson"), None);
        assert_eq!(ja.lang(), Some(Lang::En));
        assert_eq!(ja.caller_turn("日本語でお願いします"), Some(Spoken::Lang(Lang::Ja)));

        for (said, code) in [("Can you speak Catalan?", "ca"), ("Can you speak Arabic?", "ar"), ("Can you speak Vietnamese?", "vi")] {
            let mut c = CallLanguage::new(Lang::En, Lang::En);
            assert_eq!(asks_for_language(said), Some(ext(code)), "{said}");
            assert!(c.caller_turn(said).is_some(), "{said}");
            assert_ne!(c.lang(), Some(Lang::En), "{said}");
        }
    }

    /// Asking to be spoken to in a language, in the language they are already
    /// using, still switches. They will not then speak the language themselves.
    #[test]
    fn a_request_to_be_spoken_to_still_switches() {
        let requests: &[(&str, Lang)] = &[
            // Asked in Chinese. The old code switched; a mention must not.
            ("可以跟我講英文嗎", Lang::En),
            ("可以用英文溝通嗎", Lang::En),
            ("可以用英文交談嗎", Lang::En),
            ("可以用英文回答我嗎", Lang::En),
            ("能用英语交流吗", Lang::En),
            ("我们可以用英文对话吗", Lang::En),
            ("講英文好不好", Lang::En),
            // Same ask, other wording, so it is the shape and not the sentence.
            ("可以跟我說日文嗎", Lang::Ja),
            ("能不能和我講法文", Lang::Fr),
            ("請和我用英文", Lang::En),
            ("可以用日文溝通嗎", Lang::Ja),
            ("能用中文交流嗎", Lang::ZhTw),
            ("我們可以用法文對話嗎", Lang::Fr),
            // Asked in Korean.
            ("영어로 통화할 수 있을까요?", Lang::En),
            ("영어로 설명해 주세요", Lang::En),
            ("일본어로 통화해 주세요", Lang::Ja),
            ("중국어로 설명해 주세요", Lang::ZhTw),
            ("영어로 대화할 수 있나요", Lang::En),
            // The old code missed these. A plain ask, not a mention.
            ("英語で対応してもらえますか", Lang::En),
            ("英語にしてください", Lang::En),
            ("日本語で対応してください", Lang::Ja),
            ("中国語にしてください", Lang::ZhTw),
            ("フランス語で対応してもらえますか", Lang::Fr),
            ("換英文", Lang::En),
            ("换成日文", Lang::Ja),
            ("請換成法文", Lang::Fr),
            ("講英文啦", Lang::En),
            ("說日文啦", Lang::Ja),
            ("用法文啦", Lang::Fr),
            ("Can you do English?", Lang::En),
            ("Can you do Spanish?", Lang::Es),
            ("I'd prefer English", Lang::En),
            ("I'd prefer French", Lang::Fr),
            ("Could you do German please", Lang::De),
        ];
        for &(said, want) in requests {
            assert!(wants(asks_for_language(said), want), "{said}: {:?}", asks_for_language(said));
        }
        // A third party, a class, or a thing written in that language is still not a request.
        for said in [
            "老師跟我講英文嗎",
            "用英文上課好不好",
            "用英文教學可以嗎",
            "請問履歷要用英文寫嗎",
            "영어로 설명된 메뉴 주세요",
            "영어로 된 메뉴 주세요",
            "英語で対応している先生はいますか",
            "我要換英文課",
            "I'd prefer the English teacher",
            "Can you do the English test?",
        ] {
            assert_eq!(asks_for_language(said), None, "{said}");
        }
        // They asked in Chinese and will not go on in English: the call moves now.
        let mut zh = CallLanguage::new(Lang::ZhTw, Lang::ZhTw);
        assert_eq!(zh.caller_turn("可以用英文溝通嗎"), Some(Spoken::Lang(Lang::En)));
        let mut ko = CallLanguage::new(Lang::Ko, Lang::Ko);
        assert_eq!(ko.caller_turn("영어로 통화할 수 있을까요?"), Some(Spoken::Lang(Lang::En)));
    }

    /// What a second reader tried on the way here: asked for before this was narrowed,
    /// and still asked for; and things that only have the name in them.
    #[test]
    fn nothing_that_asked_before_stops_asking() {
        for (said, want) in [
            ("拜託講英文", Lang::En),
            ("可以英文嗎", Lang::En),
            ("用英文跟我說好嗎", Lang::En),
            ("你們會說英文嗎", Lang::En),
            ("有人會說英文嗎", Lang::En),
            ("Could we switch over to English?", Lang::En),
            ("Can you speak English slowly please?", Lang::En),
            ("영어로 바꿔 주세요", Lang::En),
            ("영어로 안내해 주세요", Lang::En),
            ("영어로 대답해 주세요", Lang::En),
            ("¿Podemos hablar en inglés?", Lang::En),
            ("可以找會講英文的人嗎", Lang::En),
            ("請講英文的人來接", Lang::En),
            ("可以請他說英文嗎", Lang::En),
            ("請醫生說英文可以嗎", Lang::En),
            ("可以说英文的客服吗", Lang::En),
            ("Haben Sie jemanden, der Englisch kann?", Lang::En),
            ("Can I get an English speaker please?", Lang::En),
            ("English only please", Lang::En),
        ] {
            assert!(wants(asks_for_language(said), want), "{said}: {:?}", asks_for_language(said));
        }
        for said in [
            "請問你們老師會說日文嗎",
            "請問他的英文老師在嗎",
            "請問英文課可以改時間嗎",
            "Do you do English breakfast?",
            "I prefer English tea",
            "Do the kids prefer English or math?",
            "先生は英語で対応してくれました",
            "英語にしてくれた書類を送ります",
            "你們有會講英文的老師嗎",
            "영어로 수업하나요?",
            "Quisiera una clase de inglés, por favor",
        ] {
            assert_eq!(asks_for_language(said), None, "{said}");
        }
    }
}
