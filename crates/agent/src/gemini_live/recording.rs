// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand's call that a recording answered: a voice menu, or a message that
//! plays over and over (closed, the mailbox is full).
//!
//! The AI's own voice used to count as "a person came on": it answered the menu
//! ("three", to "press 3"), and the result then said the key was pressed. Only
//! what the other side says tells. The same words again are the recording; new
//! words may be a person ("Hello, how can I help you?") or the recording's own
//! end ("You did not choose. Goodbye."), and are a person for certain once more
//! new words answer the AI. What the model says to a recording stays off the
//! line ([`Watch::to_recording`]), and a person who comes on is told it anew.
//!
//! People say a line again too, word for word, when the AI did not catch it. So
//! what plays again is only what they picked up with ([`Watch::first`]) or what a
//! recording has said already, never a question, and nothing at all once they
//! have answered the AI ([`Watch::person`]): from then on only a menu, or the
//! same words twice in one breath, is a recording. A person taken for one all
//! the same gets out by anything new, a "hello?" too, and the AI is let through
//! once after two replies nobody heard ([`Watch::knock`]).

use std::collections::HashSet;

/// Letters of a message heard twice: a shop's own greeting said again is shorter.
const REPLAY_LETTERS: usize = 60;
const REPLAY_LETTERS_DENSE: usize = 24;
/// Of a hundred groups of letters, those heard before: the same message (the
/// speech-to-text differs a little each time), and new words.
const REPLAY_ALIKE: usize = 85;
const KNOWN_ALIKE: usize = 60;
/// Of a hundred, those the AI has just said: they take up its words.
const ECHO_ALIKE: usize = 40;
/// Letters that tell new words from the first piece of a message.
const NEW_LETTERS: usize = 6;
const NEW_LETTERS_DENSE: usize = 4;
/// A turn of no more letters is an answer or a "hello?", no announcement.
const SHORT_LETTERS: usize = 10;
const SHORT_LETTERS_DENSE: usize = 5;
const KEPT: usize = 4_000;
/// Replies kept off the line in a row before one is let through.
const SILENT_REPLIES: u8 = 2;

/// Words this long after the last ones are not the same announcement going on.
pub(super) const GAP: std::time::Duration = std::time::Duration::from_secs(1);
/// A question this long after a voicemail greeting is no part of it.
pub(super) const PICKED_UP_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heard {
    /// Nothing changed.
    Nothing,
    /// A recording is on the line.
    Recording,
    /// New words after a recording: the AI may answer them.
    MaybePerson,
    /// They answered the AI: a person.
    Person,
}

#[derive(Debug, Default)]
pub(super) struct Watch {
    /// What they said before the model's last turn, and since.
    before: String,
    now: String,
    /// The words of before that end it: the late tail of them belongs there.
    last: String,
    /// What they picked up with, or what came on after a recording.
    first: String,
    /// What a recording has said.
    recorded: String,
    /// The AI's last words on the line; `ai_over`: they have spoken since.
    ai: String,
    ai_over: bool,
    /// The AI was heard since their last turn.
    ai_heard: bool,
    /// `now` came after the AI was heard; `last` did, and whether it took up the AI's words.
    after_ai: bool,
    last_after_ai: bool,
    last_echo: bool,
    /// `last` was new words while a recording was on, too few to tell by.
    last_new: bool,
    /// They have answered the AI: a person is on the line.
    person: bool,
    on: bool,
    /// It asks for keys, and does not only play again.
    menu: bool,
    /// `now` is the recording's.
    now_recording: bool,
    maybe: bool,
    /// The AI was heard after the new words.
    answered: bool,
    /// The model's last turn was kept off the line for the recording.
    refused: bool,
    /// Replies in a row kept off the line, the one under way counted already.
    silent: u8,
    counted: bool,
    knocked: bool,
    /// The reply let through is under way; it has been.
    passing: bool,
    passed: bool,
}

impl Watch {
    /// Words of theirs; `tail`: they came in after the model had begun to
    /// answer them, with nobody talking since.
    pub(super) fn words(&mut self, said: &str, tail: bool) -> Heard {
        if tail && !self.last.is_empty() {
            if self.first == self.last {
                self.first.push_str(said);
            }
            self.last.push_str(said);
            self.before.push_str(said);
            if !self.on && menu(&self.last) {
                (self.on, self.menu) = (true, true);
                self.recorded.push_str(&self.last);
                return Heard::Recording;
            }
            return Heard::Nothing;
        }
        if self.now.trim().is_empty() {
            self.settle_last();
            self.after_ai = std::mem::take(&mut self.ai_heard);
            self.ai_over = true;
        }
        self.now.push_str(said);
        if self.now_recording {
            return Heard::Nothing;
        }
        let keys = menu(&self.now);
        if keys || self.plays_again() || crate::stall_review::repeated_recording(&self.now) {
            self.now_recording = true;
            self.menu |= keys;
            let news = !self.on || self.maybe;
            (self.on, self.maybe, self.answered) = (true, false, false);
            return if news { Heard::Recording } else { Heard::Nothing };
        }
        if !self.on || !new_words(self.known(), &self.now) {
            return Heard::Nothing;
        }
        if self.menu && !press_words(&self.now).is_disjoint(&press_words(&self.before)) {
            // The next choice, after a pause.
            self.now_recording = true;
            let news = std::mem::take(&mut self.maybe);
            self.answered = false;
            return if news { Heard::Recording } else { Heard::Nothing };
        }
        if self.person || (self.maybe && self.answered) {
            (self.on, self.maybe, self.person) = (false, false, true);
            return Heard::Person;
        }
        if !self.maybe {
            (self.maybe, self.answered) = (true, false);
            self.first.clear();
            return Heard::MaybePerson;
        }
        Heard::Nothing
    }

    /// Their last turn is over: one that answers the AI is a person's.
    fn settle_last(&mut self) {
        self.person |= std::mem::take(&mut self.last_after_ai) && !self.on && (self.last_echo || short(&self.last) || asks(&self.last));
    }

    /// What they picked up with, or what a recording has said, from the start.
    fn plays_again(&self) -> bool {
        let (n, dense) = letters(&self.now);
        !self.person
            && n >= if dense { REPLAY_LETTERS_DENSE } else { REPLAY_LETTERS }
            && !asks(&self.now)
            && alike(&self.before, &self.now) >= REPLAY_ALIKE
            && [&self.first, &self.recorded]
                .iter()
                .any(|s| alike(s, &self.now) >= REPLAY_ALIKE || (letters(s).0 >= NEW_LETTERS && alike(&self.now, s) >= REPLAY_ALIKE))
    }

    /// What new words are told from: a person's own words are no recording's.
    fn known(&self) -> &str {
        if self.person { &self.recorded } else { &self.before }
    }

    /// They were quiet for [`GAP`]: a menu may have put the call through meanwhile.
    pub(super) fn gap(&mut self) {
        if self.now_recording {
            self.their_turn_over();
        }
    }

    /// The model begins a turn, or ended one without a sound: their next words are new ones.
    pub(super) fn model_turn(&mut self) {
        self.their_turn_over();
        self.counted = false;
        if std::mem::take(&mut self.passing) {
            (self.passed, self.silent) = (true, 0);
        }
    }

    fn their_turn_over(&mut self) {
        if !self.now.trim().is_empty() {
            self.last = std::mem::take(&mut self.now);
            self.last_after_ai = std::mem::take(&mut self.after_ai) && !self.now_recording;
            self.last_echo = letters(&self.last).0 >= NEW_LETTERS && alike(&self.ai, &self.last) >= ECHO_ALIKE;
            self.last_new = self.on && !self.maybe && !self.now_recording && alike(self.known(), &self.last) < KNOWN_ALIKE;
            if self.first.is_empty() {
                self.first = self.last.clone();
            }
            keep(&mut self.before, &self.last);
            if self.now_recording {
                keep(&mut self.recorded, &self.last);
            }
        }
        self.now_recording = false;
    }

    /// Words of the AI's that are heard on the line.
    pub(super) fn ai_said(&mut self, said: &str) {
        if std::mem::take(&mut self.ai_over) {
            self.ai.clear();
        }
        self.ai.push_str(said);
    }

    /// Sound of the model's turn: `heard` on the line, or kept off it. True: it
    /// answers a word or two of someone who came on after a recording.
    pub(super) fn model_audio(&mut self, heard: bool) -> bool {
        self.refused = !heard;
        self.ai_heard |= heard;
        self.answered |= heard && self.maybe;
        if !self.on || self.maybe {
            return false;
        }
        if !heard {
            self.silent = self.silent.saturating_add(u8::from(!std::mem::replace(&mut self.counted, true)));
        } else if self.let_through() {
            self.passing = true;
        } else if std::mem::take(&mut self.last_new) {
            (self.maybe, self.answered) = (true, true);
            self.first.clear();
            return true;
        }
        false
    }

    /// Two replies in a row were kept off the line: the next one is not.
    fn let_through(&self) -> bool {
        self.silent >= SILENT_REPLIES && !self.passed
    }

    /// The model is to be told that nobody has heard it, and speaks: someone may
    /// be there who says the same words again. Once.
    pub(super) fn knock(&mut self) -> bool {
        let due = self.on && !self.maybe && self.let_through() && !self.passing && !self.knocked;
        self.knocked |= due;
        due
    }

    pub(super) fn is_menu(&self) -> bool {
        self.menu
    }

    /// They have answered the AI on this call.
    pub(super) fn person_spoke(&self) -> bool {
        self.person
    }

    /// The reply under way is to a recording.
    pub(super) fn to_recording(&self) -> bool {
        self.on
            && !self.maybe
            && !self.let_through()
            && (self.now.trim().is_empty() || self.now_recording || alike(self.known(), &self.now) >= KNOWN_ALIKE)
    }

    /// The model's last words were kept off the line: whoever comes on has not heard them. Once.
    pub(super) fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    /// It is a queue or voicemail, looked after elsewhere.
    pub(super) fn not_a_menu(&mut self) {
        (self.on, self.maybe, self.now_recording) = (false, false, false);
    }
}

fn keep(all: &mut String, said: &str) {
    all.push(' ');
    all.push_str(said);
    let over = all.chars().count().saturating_sub(KEPT);
    if over > 0 {
        *all = all.chars().skip(over).collect();
    }
}

fn menu(said: &str) -> bool {
    crate::stall_review::ivr_cue(said) || numbered_choices(said)
}

fn letters(said: &str) -> (usize, bool) {
    let (mut all, mut dense) = (0, 0);
    for c in said.chars().filter(|c| c.is_alphanumeric()) {
        all += 1;
        dense += usize::from(dense_letter(c));
    }
    (all, dense * 2 >= all)
}

fn dense_letter(c: char) -> bool {
    matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3040}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}')
}

fn alike(before: &str, now: &str) -> usize {
    let known: HashSet<[char; 3]> = super::letter_groups(before).into_iter().map(|(g, _)| g).collect();
    let (k, all) = super::known_of(&super::letter_groups(now), &known);
    k * 100 / all.max(1)
}

/// A question, by its mark: a recording asks nobody. Greek writes it `;`.
pub(super) fn asks(said: &str) -> bool {
    said.contains(['?', '？', '؟', '՞', '፧', '\u{37E}']) || (said.contains(';') && said.chars().any(|c| ('\u{0370}'..='\u{03FF}').contains(&c)))
}

/// An answer or a "hello?" and no more.
fn short(said: &str) -> bool {
    let (n, dense) = letters(said);
    (1..=if dense { SHORT_LETTERS_DENSE } else { SHORT_LETTERS }).contains(&n)
}

fn new_words(before: &str, now: &str) -> bool {
    let (n, dense) = letters(now);
    if n > 0 && asks(now) && !asks(before) && (short(now) || alike(before, now) < REPLAY_ALIKE) {
        return true;
    }
    if n >= if dense { NEW_LETTERS_DENSE } else { NEW_LETTERS } {
        return alike(before, now) < KNOWN_ALIKE;
    }
    // A word or two, once it is whole: the first piece of the message is none.
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    n > 0 && now.trim_end().ends_with(['.', '!', '。', '！', '।', '۔', '…', '~', '～']) && !bare(before).contains(&bare(now))
}

/// One, two and three as voice menus say them, by language: speech-to-text
/// writes the keys out as often as in figures.
const KEYS: &[[&str; 3]] = &[
    ["1", "2", "3"],
    ["one", "two", "three"],
    ["uno", "dos", "tres"],
    ["un", "deux", "trois"],
    ["eins", "zwei", "drei"],
    ["um", "dois", "três"],
    ["uno", "due", "tre"],
    ["jeden", "dwa", "trzy"],
    ["jedna", "dvě", "tři"],
    ["jedničku", "dvojku", "trojku"],
    ["jeden", "dva", "tri"],
    ["jednotku", "dvojku", "trojku"],
    ["jedan", "dva", "tri"],
    ["ena", "dve", "tri"],
    ["ena", "dva", "tri"],
    ["unu", "doi", "trei"],
    ["egy", "kettő", "három"],
    ["egyes", "kettes", "hármas"],
    ["yksi", "kaksi", "kolme"],
    ["üks", "kaks", "kolm"],
    ["viens", "divi", "trīs"],
    ["vienas", "du", "trys"],
    ["vieną", "du", "tris"],
    ["en", "to", "tre"],
    ["ett", "två", "tre"],
    ["einn", "tveir", "þrír"],
    ["een", "twee", "drie"],
    ["satu", "dua", "tiga"],
    ["isa", "dalawa", "tatlo"],
    ["một", "hai", "ba"],
    ["moja", "mbili", "tatu"],
    ["bir", "iki", "üç"],
    ["biri", "ikiyi", "üçü"],
    ["një", "dy", "tre"],
    ["bat", "bi", "hiru"],
    ["один", "два", "три"],
    ["один", "два", "три"],
    ["едно", "две", "три"],
    ["един", "два", "три"],
    ["један", "два", "три"],
    ["нэг", "хоёр", "гурав"],
    ["ένα", "δύο", "τρία"],
    ["ერთი", "ორი", "სამი"],
    ["մեկ", "երկու", "երեք"],
    ["אחת", "שתיים", "שלוש"],
    ["واحد", "اثنين", "ثلاثة"],
    ["یک", "دو", "سه"],
    ["ایک", "دو", "تین"],
    ["एक", "दो", "तीन"],
    ["एक", "दोन", "तीन"],
    ["एक", "दुई", "तीन"],
    ["এক", "দুই", "তিন"],
    ["એક", "બે", "ત્રણ"],
    ["ਇੱਕ", "ਦੋ", "ਤਿੰਨ"],
    ["ஒன்று", "இரண்டு", "மூன்று"],
    ["ఒకటి", "రెండు", "మూడు"],
    ["ಒಂದು", "ಎರಡು", "ಮೂರು"],
    ["ഒന്ന്", "രണ്ട്", "മൂന്ന്"],
    ["එක", "දෙක", "තුන"],
];

/// How the words for pressing a key begin, by language ("press", "dial", and
/// "choose" where menus say that). A number with any other word beside it is a
/// room, a price or a choice a person reads out.
const PRESS: &[&str] = &[
    "press", "dial", "push", "marque", "presion", "puls", "oprim", "digit", "tecle", "tapez", "appuy", "composez", "pressez", "drück", "wähl",
    "aperte", "prema", "premere", "premeu", "carregue", "druk", "toets", "kies", "tryck", "tryk", "tast", "paina", "näppäil", "valits", "ýttu", "vajuta", "nospied", "spied",
    "spausk", "paspausk", "wybierz", "naciśnij", "wciśnij", "stiskn", "zmáčkn", "zvol", "volte", "stlač", "pritisn", "izberi", "odaberi", "izaberi",
    "apăsa", "apasa", "nyomj", "nyomd", "shtyp", "basın", "tuşla", "basin", "tekan", "pencet", "pindutin", "bấm", "nhấn", "phím", "bonyeza", "cindezel",
    "sakatu", "pwys", "bosing", "sıx", "pislik",
    "нажми", "натисн", "націсн", "наберите", "притисн", "изберет", "басыңыз", "дарна",
    "πατήσ", "πιέσ", "επιλέξ", "დააჭირ", "სեղմ", "սեղմ", "הקש", "הקיש", "לחצ", "לחץ",
    "اضغط", "إضغط", "فشار", "بزنید", "دبائ", "دبای", "کېکاږ", "ይጫኑ",
    "दबा", "दाब", "थिच", "চাপ", "টিপ", "প্রেস", "ਦਬਾ", "દબાવ", "ଦବା", "அழுத்த", "నొక్క", "ಒತ್ತ", "അമർത്ത", "ඔබන",
    "กด", "ກົດ", "ចុច", "နှိပ်", "押", "プッシュ", "누르", "눌러", "按", "撳",
];

fn is_press(word: &str) -> bool {
    word == "premi" || PRESS.iter().any(|p| if word.chars().any(dense_letter) { word.contains(p) } else { word.starts_with(p) })
}

fn words_of(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{0DFF}' | '\u{0300}'..='\u{036F}' | '\u{064B}'..='\u{0652}')))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The words for pressing beside a key: "wybierz" of "wybierz 3".
fn press_words(said: &str) -> HashSet<String> {
    let lower = said.to_lowercase().replace('\u{307}', "");
    let words = words_of(&lower);
    let key = |w: &str| (w.chars().count() == 1 && w.chars().all(char::is_numeric)) || KEYS.iter().any(|k| k.contains(&w));
    let mut out = HashSet::new();
    for (i, _) in words.iter().enumerate().filter(|(_, w)| key(w)) {
        for beside in [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| words.get(j)) {
            if is_press(beside) && !key(beside) {
                out.insert(beside.to_string());
            }
        }
    }
    out
}

/// A voice menu in a language [`crate::stall_review::ivr_cue`] has no words of:
/// part after part of the sentence ends on the same word and the next key, one,
/// two, three ("Awarie, wybierz 1. Faktury, wybierz 2. Licznik, wybierz 3."; the
/// word may come after the key). That word is one for pressing ([`PRESS`]): rooms,
/// portions and prices are counted out the same way.
fn numbered_choices(said: &str) -> bool {
    let lower = said.to_lowercase().replace('\u{307}', "");
    let words = words_of(&lower);
    let beside = |i: usize, after: bool| if after { words.get(i + 1) } else { i.checked_sub(1).and_then(|j| words.get(j)) }.copied();
    KEYS.iter().any(|keys| {
        [false, true].into_iter().any(|after| {
            words.iter().enumerate().filter(|(_, w)| **w == keys[0]).any(|(first, _)| {
                let Some(press) = beside(first, after).filter(|w| is_press(w)) else { return false };
                let mut at = first;
                keys[1..].iter().all(|key| {
                    // What the choice is for stands between two keys.
                    let next = (at + 3..words.len()).find(|&i| words[i] == *key && beside(i, after) == Some(press));
                    let near = next.is_some_and(|i| i - at <= 14);
                    at = next.unwrap_or(at);
                    near
                })
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Menus of real simulated calls, as speech-to-text wrote them, and others the same way.
    const MENUS: &[(&str, &str)] = &[
        ("pl", "Dzień dobry. Awarię wybierz jeden. Faktury wybierz dwa. Odczyt licznika wybierz trzy. Aby wysłuchać ponownie wybierz zero."),
        ("pl", "Dzień dobry. Awarie, wybierz 1. Faktury, wybierz 2. Odczyt licznika, wybierz 3."),
        ("hi", "नमस्कार, बिल के लिए एक दबाएं, शिकायत के लिए दो दबाएं, नए कनेक्शन के लिए तीन दबाएं।"),
        ("cs", "Pro objednávky stiskněte 1, pro reklamace stiskněte 2, pro ostatní dotazy stiskněte 3."),
        ("sl", "Za naročila pritisnite ena, za račune pritisnite dva, za ostalo pritisnite tri."),
        ("el", "Για λογαριασμούς πατήστε ένα, για βλάβες πατήστε δύο, για άλλα θέματα πατήστε τρία."),
        ("ru", "По вопросам оплаты нажмите 1, по ремонту нажмите 2, для связи с оператором нажмите 3."),
        ("fr", "Bonjour, pour suivre un remboursement, tapez 1. Pour une carte, tapez 2. Pour toute autre demande, tapez 3."),
        ("ja", "お電話ありがとうございます。再配達は1を、集荷は2を、お荷物のお問い合わせは3を押してください。音声での受付はしておりません。"),
    ];

    #[test]
    fn menus_are_heard_in_many_languages_and_people_are_not() {
        for (lang, said) in MENUS {
            assert!(menu(said), "{lang}: {said}");
        }
        for said in [
            "Mamy wolne o 1, o 2 i o 3.",
            "Pokój jeden jest wolny, a dwa i trzy są zajęte.",
            "On Monday we have three, on Tuesday we have two, on Wednesday we have one.",
            "Au premier étage, chambre 12. Il y a deux lits et trois places.",
            "Máme volno v 9, v 10 a v 11 hodin.",
            "ठीक है, एक आदमी के लिए दो बजे और तीन बजे जगह है।",
            "Une personne, deux personnes ou trois personnes ?",
        ] {
            assert!(!menu(said), "{said}");
        }
    }

    /// The order of menu-pl-01, menu-ja-01, menu-fr-01…: the menu, the AI talks to
    /// it, the menu again, the AI again, the recording's own goodbye.
    #[test]
    fn a_menu_the_ai_talks_to_stays_a_recording() {
        for (lang, said) in MENUS {
            let mut w = Watch::default();
            assert_eq!(w.words(said, false), Heard::Recording, "{lang}");
            assert!(w.to_recording(), "{lang}");
            w.model_turn();
            w.model_audio(false);
            assert_eq!(w.words(said, false), Heard::Nothing, "{lang}");
            assert!(w.to_recording(), "{lang}: again");
            w.model_turn();
            w.model_audio(false);
            for end in ["Nie dokonano wyboru. Do widzenia.", "入力が確認できませんでした。お電話ありがとうございました。"] {
                let mut w2 = Watch { before: w.before.clone(), on: true, ..Default::default() };
                assert_eq!(w2.words(end, false), Heard::MaybePerson, "{lang}");
                assert!(!w2.to_recording(), "{lang}: it may be a person");
                assert!(w2.on, "{lang}: nobody has answered the AI");
            }
        }
    }

    /// Closed, or a full mailbox: the same words again, with no menu in them.
    #[test]
    fn a_message_that_plays_again_is_a_recording() {
        for said in [
            "Du har ringet til cykelbutikken. Vi har lukket. Vi åbner igen i morgen klokken 10.",
            "Ο τηλεφωνητής είναι γεμάτος. Παρακαλώ καλέστε αργότερα. Ευχαριστούμε για την κλήση σας.",
            "Birani korisnik trenutno nije dostupan. Molimo nazovite kasnije. Hvala na pozivu.",
            "本日の営業は終了いたしました。明日は午前十時から営業いたします。",
            "Bugün kapalıyız. Çalışma saatlerimiz sabah dokuzdan akşam altıya kadardır.",
        ] {
            let mut w = Watch::default();
            assert_eq!(w.words(said, false), Heard::Nothing, "{said}");
            w.model_turn();
            w.model_audio(true);
            assert_eq!(w.words(said, false), Heard::Recording, "{said}");
            assert!(w.to_recording());
        }
        // A short greeting said twice is a person who heard nothing.
        let mut w = Watch::default();
        for _ in 0..2 {
            assert_eq!(w.words("Dzień dobry, salon Anna, słucham?", false), Heard::Nothing);
            w.model_turn();
        }
    }

    /// menu-th-01: a person takes the call after the menu.
    #[test]
    fn a_person_after_a_menu_is_told_by_their_words() {
        for (menu, hello, more) in [
            ("สำหรับติดต่อเพื่อนัดหมายกรุณากด 1 ฟังผลตรวจกด 2 หรือติดต่อเจ้าหน้าที่กรุณากด 0 ค่ะ", "สวัสดีค่ะ เจ้าหน้าที่รับสายค่ะ มีอะไรให้ช่วยเหลือดีคะ", "พรุ่งนี้คลินิกกระดูกเปิดตั้งแต่เก้าโมงถึงเที่ยงค่ะ"),
            (MENUS[0].1, "Halo, tu gazownia, w czym mogę pomóc?", "Licznik spiszemy w piątek rano."),
            (MENUS[7].1, "Oui bonjour, Julie à l'appareil, je vous écoute.", "D'accord, votre dossier est en cours."),
            (MENUS[2].1, "हैलो, मैं रीना बोल रही हूँ, बताइए।", "आपका कनेक्शन कल चालू हो जाएगा।"),
            (MENUS[8].1, "はい、担当の佐藤です。ご用件をどうぞ。", "明日の午後に変更いたしました。"),
        ] {
            let mut w = Watch::default();
            assert_eq!(w.words(menu, false), Heard::Recording, "{menu}");
            w.model_turn();
            w.model_audio(false);
            assert_eq!(w.words(hello, false), Heard::MaybePerson, "{hello}");
            assert!(!w.to_recording() && w.take_refused() && !w.take_refused(), "{hello}");
            w.model_turn();
            w.model_audio(true);
            assert_eq!(w.words(more, false), Heard::Person, "{more}");
            assert!(!w.on);
        }
    }

    /// The menu puts them through before the model has said anything.
    #[test]
    fn a_person_a_moment_after_the_menu_is_heard() {
        for (menu, hello) in [("For English, press 1. For Spanish, press 2.", "Hello, how may I help you?"), (MENUS[0].1, "Halo, w czym mogę pomóc?"), (MENUS[8].1, "はい、担当の佐藤です。")] {
            let mut w = Watch::default();
            assert_eq!(w.words(menu, false), Heard::Recording);
            w.gap();
            assert_eq!(w.words(hello, false), Heard::MaybePerson, "{hello}");
            assert!(!w.to_recording() && !w.take_refused());
        }
    }

    #[test]
    fn a_menu_that_pauses_between_its_choices_goes_on() {
        for (first, next) in [
            ("Awarie, wybierz 1. Faktury, wybierz 2. Odczyt licznika, wybierz 3.", "Rozmowa z konsultantem, wybierz 4."),
            ("Pro objednávky stiskněte 1, pro reklamace stiskněte 2, pro faktury stiskněte 3.", "Pro spojení s operátorem stiskněte 0."),
            ("Για λογαριασμούς πατήστε ένα, για βλάβες πατήστε δύο, για άλλα θέματα πατήστε τρία.", "Για εκπρόσωπο πατήστε 0."),
            ("बिल के लिए एक दबाएं, शिकायत के लिए दो दबाएं, नए कनेक्शन के लिए तीन दबाएं।", "अधिकारी से बात करने के लिए 9 दबाएं।"),
            ("По вопросам оплаты нажмите 1, по ремонту нажмите 2, по договорам нажмите 3.", "Для связи с оператором нажмите 0."),
        ] {
            let mut w = Watch::default();
            assert_eq!(w.words(first, false), Heard::Recording, "{first}");
            w.gap();
            assert_eq!(w.words(next, false), Heard::Nothing, "{next}");
            assert!(w.to_recording(), "{next}");
        }
    }

    /// The end of the menu comes in after the model has begun to answer it.
    #[test]
    fn the_late_tail_of_a_menu_is_no_person() {
        let mut w = Watch::default();
        assert_eq!(w.words("Awarie, wybierz 1. Faktury, wybierz 2. Odczyt, wybierz 3.", false), Heard::Recording);
        w.model_turn();
        assert_eq!(w.words(" Aby wysłuchać ponownie, naciśnij gwiazdkę.", true), Heard::Nothing);
        assert!(w.to_recording());
    }

    /// The pickup, the AI's opening, what they answer (too long to be a hello, and
    /// no question) and the AI's "sorry?"; they say it again word for word.
    const SAID_AGAIN: &[(&str, &str, &str, &str)] = &[
        ("喂，安娜美髮。", "您好，我想預約明天下午三點剪頭髮。", "明天下午三點已經滿了，四點半和五點都還有位子，是美玲老師幫您剪。", "不好意思，請您再說一次。"),
        ("Anna's Salon.", "Hello, I would like a haircut tomorrow at three.", "We are fully booked at three tomorrow, but half past four and five are both still free with Julia.", "Sorry, could you say that again?"),
        ("はい、アンナ美容室です。", "明日の三時に予約をお願いします。", "三時はあいにく埋まっておりまして、四時半か五時でしたら佐藤がご案内できます。", "もう一度お願いします。"),
        ("네, 안나 미용실입니다.", "내일 세 시에 예약하고 싶습니다.", "내일 세 시는 이미 예약이 꽉 찼고요 네 시 반하고 다섯 시에는 자리가 있습니다.", "다시 한번 말씀해 주세요."),
        ("Salon Anna, bonjour.", "Je voudrais un rendez-vous demain.", "Nous sommes complets à quinze heures, mais il reste seize heures trente et dix-sept heures avec Julie.", "Pardon, pouvez-vous répéter ?"),
        ("Salon Anna, guten Tag.", "Ich hätte gern morgen um drei einen Termin.", "Um fünfzehn Uhr sind wir leider ausgebucht, aber um halb fünf und um fünf ist bei Julia noch etwas frei.", "Wie bitte?"),
        ("Peluquería Ana.", "Quería una cita para mañana a las tres.", "A las tres lo tenemos todo completo, pero a las cuatro y media y a las cinco queda sitio con Julia.", "Perdone, ¿puede repetir?"),
        ("ร้านแอนนาค่ะ", "ขอจองตัดผมพรุ่งนี้บ่ายสามโมงค่ะ", "บ่ายสามโมงเต็มแล้วค่ะ เหลือสี่โมงครึ่งกับห้าโมงเย็นค่ะ", "ขอโทษค่ะ พูดอีกครั้งได้ไหมคะ"),
        ("صالون آنا.", "أريد موعدًا غدًا في الثالثة.", "الساعة الثالثة محجوزة بالكامل غدًا ولكن عندنا مكان في الرابعة والنصف وفي الخامسة مع الأستاذة جوليا.", "عفوًا، هل يمكنك الإعادة؟"),
        ("Tiệm tóc Anna nghe.", "Tôi muốn đặt lịch ba giờ chiều mai.", "Ba giờ chiều mai bên em kín lịch rồi ạ, còn bốn giờ rưỡi với năm giờ thì vẫn còn chỗ của chị Lan.", "Xin lỗi, chị nói lại giúp ạ."),
        ("Салон «Анна».", "Хочу записаться завтра на три.", "На три часа завтра всё занято, но на половину пятого и на пять часов ещё есть места у Юлии.", "Простите, повторите, пожалуйста."),
    ];

    fn ai(w: &mut Watch, said: &str) {
        w.model_turn();
        assert!(!w.to_recording(), "heard: {said}");
        w.ai_said(said);
        w.model_audio(true);
    }

    #[test]
    fn a_person_who_says_it_again_word_for_word_is_no_recording() {
        for (hello, opening, said, sorry) in SAID_AGAIN {
            let mut w = Watch::default();
            assert_eq!(w.words(hello, false), Heard::Nothing, "{hello}");
            ai(&mut w, opening);
            for _ in 0..3 {
                assert_eq!(w.words(said, false), Heard::Nothing, "{said}");
                ai(&mut w, sorry);
            }
        }
    }

    /// They have answered the AI: a long greeting said again as they come back is theirs.
    #[test]
    fn once_they_have_answered_nothing_they_say_again_is_a_recording() {
        for (hello, answer) in [
            ("Thank you for calling Anna's hair and beauty salon on Main Street, this is Kate speaking.", "Yes."),
            ("感謝您的來電，這裡是安娜美髮沙龍中山北路門市，敝姓林，很高興為您服務。", "在。"),
            ("お電話ありがとうございます、アンナ美容室表参道店の佐藤でございます。", "はい、何名様ですか？"),
            ("Bienvenue au salon de coiffure Anna, rue de la République, Julie à votre service.", "Oui, allô ?"),
            ("Willkommen beim Friseursalon Anna in der Hauptstraße, Sie sprechen mit Julia Becker.", "Ja, bitte?"),
            ("Cảm ơn quý khách đã gọi đến tiệm tóc Anna đường Lê Lợi, em là Lan xin nghe máy.", "Dạ."),
            ("Здравствуйте, вы позвонили в салон красоты «Анна» на Невском, меня зовут Юлия.", "Да?"),
        ] {
            let mut w = Watch::default();
            assert_eq!(w.words(hello, false), Heard::Nothing);
            ai(&mut w, "…");
            assert_eq!(w.words(answer, false), Heard::Nothing, "{answer}");
            ai(&mut w, "…");
            assert_eq!(w.words(hello, false), Heard::Nothing, "{hello}");
            assert!(w.person_spoke() && !w.to_recording(), "{hello}");
        }
        // Said twice in one breath it still is one, and so is a menu they are put through to.
        let mut w = Watch { person: true, ..Default::default() };
        assert_eq!(w.words(&format!("{} {}", MENUS[7].1, MENUS[7].1), false), Heard::Recording);
        assert!(w.to_recording());
    }

    /// Taken for a recording all the same: a word is enough to be talked to again.
    #[test]
    fn a_word_from_them_gets_the_ai_heard_again() {
        for (greeting, word) in [
            ("Du har ringet til cykelbutikken. Vi har lukket. Vi åbner igen i morgen klokken 10.", "Hallo?"),
            ("本日の営業は終了いたしました。明日は午前十時から営業いたします。", "もしもし"),
            ("感謝您的來電，這裡是安娜美髮沙龍中山北路門市，敝姓林，很高興為您服務。", "喂？"),
            ("感謝您的來電，這裡是安娜美髮沙龍中山北路門市，敝姓林，很高興為您服務。", "在嗎"),
            ("Thank you for calling Anna's hair and beauty salon on Main Street, this is Kate speaking.", "Yes?"),
            ("Bienvenue au salon de coiffure Anna, rue de la République, Julie à votre service.", "Allô ?"),
            ("ขอบคุณที่โทรมา ร้านแอนนาบิวตี้ สาขาสยามสแควร์ยินดีให้บริการค่ะ", "ฮัลโหล"),
            ("Здравствуйте, вы позвонили в салон красоты «Анна» на Невском, меня зовут Юлия.", "Алло?"),
        ] {
            let mut w = Watch::default();
            w.words(greeting, false);
            ai(&mut w, "…");
            assert_eq!(w.words(greeting, false), Heard::Recording, "{greeting}");
            w.model_turn();
            w.model_audio(false);
            let heard = w.words(word, false);
            assert!(!w.to_recording(), "{word}");
            w.model_turn();
            assert!(w.model_audio(true) || heard == Heard::MaybePerson, "{word}: the wait for a person is over");
            assert_eq!(w.words("Kate 3 4 5, wer da, 您哪位啊, кто это", false), Heard::Person, "{word}");
        }
    }

    /// Two replies nobody heard: the model is told, and the next one goes out. Once.
    #[test]
    fn after_two_silent_replies_one_is_let_through() {
        let said = "Thank you for calling Anna's hair and beauty salon on Main Street, this is Kate speaking.";
        let mut w = Watch::default();
        w.words(said, false);
        ai(&mut w, "…");
        for n in 0..2 {
            assert_eq!(w.words(said, false), if n == 0 { Heard::Recording } else { Heard::Nothing });
            assert!(w.to_recording(), "{n}");
            w.model_turn();
            for _ in 0..5 {
                assert!(!w.model_audio(false));
            }
            assert_eq!(w.knock(), n == 1, "{n}");
        }
        assert!(!w.knock(), "told once");
        assert!(!w.to_recording());
        w.model_turn();
        assert!(!w.model_audio(true) && !w.to_recording(), "to the end of it");
        w.model_turn();
        assert_eq!(w.words(said, false), Heard::Nothing);
        assert!(w.to_recording(), "only the one");
        for _ in 0..3 {
            w.model_turn();
            w.model_audio(false);
            assert!(!w.knock() && w.to_recording());
        }
    }

    /// Rooms, portions and prices counted out are no menu: that takes a word for pressing.
    #[test]
    fn what_is_counted_out_with_no_key_to_press_is_no_menu() {
        for said in [
            "1 號房 靠海，2 號房 靠山，3 號房 在一樓。",
            "一份 80，兩份 150，三份 200。",
            "Room 1 is by the sea, room 2 is by the garden, room 3 is on the ground floor.",
            "Option one is eighty dollars, option two is a hundred, option three is two hundred.",
            "Zimmer 1 ist zum Garten, Zimmer 2 ist zur Straße, Zimmer 3 ist im Erdgeschoss.",
            "La chambre 1 donne sur la mer, la chambre 2 sur le jardin, la chambre 3 sur la rue.",
            "La habitación 1 tiene balcón, la habitación 2 tiene terraza, la habitación 3 es interior.",
            "O quarto 1 tem varanda, o quarto 2 tem vista, o quarto 3 fica no térreo.",
            "Phòng 1 nhìn ra biển, phòng 2 nhìn ra vườn, phòng 3 ở tầng trệt.",
            "Номер 1 с видом на море, номер 2 с видом на сад, номер 3 на первом этаже.",
            "الغرفة 1 تطل على البحر، الغرفة 2 تطل على الحديقة، الغرفة 3 في الطابق الأرضي.",
        ] {
            assert!(!menu(said), "{said}");
            let mut w = Watch::default();
            assert_eq!(w.words(said, false), Heard::Nothing, "{said}");
        }
        for said in ["Room 101, press 1. Room 102, press 2.", "Kamer reserveren, toets 1. Restaurant, toets 2. Overige vragen, toets 3.", "Tempahan bilik, tekan 1. Restoran, tekan 2. Lain-lain, tekan 3."] {
            assert!(menu(said), "{said}");
        }
    }

    /// It comes in piece by piece, as speech-to-text sends it.
    #[test]
    fn a_message_in_pieces_is_told_and_its_first_word_is_nobody() {
        let said = "Du har ringet til cykelbutikken. Vi har lukket. Vi åbner igen i morgen klokken 10.";
        let mut w = Watch::default();
        for round in 0..3 {
            let mut heard = Vec::new();
            for piece in said.split_inclusive(' ') {
                heard.push(w.words(piece, false));
            }
            assert_eq!(heard.contains(&Heard::Recording), round == 1, "{round}: {heard:?}");
            assert!(!heard.contains(&Heard::MaybePerson) && !heard.contains(&Heard::Person), "{round}");
            w.model_turn();
            w.model_audio(round == 0);
        }
    }
}
