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

use std::collections::HashSet;

/// Letters of a message heard twice: a shop's own greeting said again is shorter.
const REPLAY_LETTERS: usize = 60;
const REPLAY_LETTERS_DENSE: usize = 24;
/// Of a hundred groups of letters, those heard before: the same message (the
/// speech-to-text differs a little each time), and new words.
const REPLAY_ALIKE: usize = 85;
const KNOWN_ALIKE: usize = 60;
/// Letters that tell new words from the first piece of a message.
const NEW_LETTERS: usize = 6;
const KEPT: usize = 4_000;

/// Words this long after the last ones are not the same announcement going on.
pub(super) const GAP: std::time::Duration = std::time::Duration::from_secs(1);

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
}

impl Watch {
    /// Words of theirs; `tail`: they came in after the model had begun to
    /// answer them, with nobody talking since.
    pub(super) fn words(&mut self, said: &str, tail: bool) -> Heard {
        if tail && !self.last.is_empty() {
            self.last.push_str(said);
            self.before.push_str(said);
            if !self.on && menu(&self.last) {
                (self.on, self.menu) = (true, true);
                return Heard::Recording;
            }
            return Heard::Nothing;
        }
        self.now.push_str(said);
        if self.now_recording {
            return Heard::Nothing;
        }
        let keys = menu(&self.now);
        if keys || replay(&self.before, &self.now) || crate::stall_review::repeated_recording(&self.now) {
            self.now_recording = true;
            self.menu |= keys;
            let news = !self.on || self.maybe;
            (self.on, self.maybe, self.answered) = (true, false, false);
            return if news { Heard::Recording } else { Heard::Nothing };
        }
        if !self.on || !new_words(&self.before, &self.now) {
            return Heard::Nothing;
        }
        if self.menu && !press_words(&self.now).is_disjoint(&press_words(&self.before)) {
            // The next choice, after a pause.
            self.now_recording = true;
            return Heard::Nothing;
        }
        if !self.maybe {
            (self.maybe, self.answered) = (true, false);
            return Heard::MaybePerson;
        }
        if self.answered {
            (self.on, self.maybe) = (false, false);
            return Heard::Person;
        }
        Heard::Nothing
    }

    /// They were quiet for [`GAP`]: a menu may have put the call through meanwhile.
    pub(super) fn gap(&mut self) {
        if self.now_recording {
            self.model_turn();
        }
    }

    /// The model begins a turn, or ended one without a sound: their next words are new ones.
    pub(super) fn model_turn(&mut self) {
        if !self.now.trim().is_empty() {
            self.last = std::mem::take(&mut self.now);
            self.before.push(' ');
            self.before.push_str(&self.last);
            let over = self.before.chars().count().saturating_sub(KEPT);
            if over > 0 {
                self.before = self.before.chars().skip(over).collect();
            }
        }
        self.now_recording = false;
    }

    /// Sound of the model's turn: `heard` on the line, or kept off it.
    pub(super) fn model_audio(&mut self, heard: bool) {
        self.refused = !heard;
        self.answered |= heard && self.maybe;
    }

    pub(super) fn is_menu(&self) -> bool {
        self.menu
    }

    /// The reply under way is to a recording.
    pub(super) fn to_recording(&self) -> bool {
        self.on && !self.maybe && (self.now.trim().is_empty() || self.now_recording || alike(&self.before, &self.now) >= KNOWN_ALIKE)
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

fn menu(said: &str) -> bool {
    crate::stall_review::ivr_cue(said) || numbered_choices(said)
}

fn letters(said: &str) -> (usize, bool) {
    let (mut all, mut dense) = (0, 0);
    for c in said.chars().filter(|c| c.is_alphanumeric()) {
        all += 1;
        dense += usize::from(matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3040}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}'));
    }
    (all, dense * 2 >= all)
}

fn alike(before: &str, now: &str) -> usize {
    let known: HashSet<[char; 3]> = super::letter_groups(before).into_iter().map(|(g, _)| g).collect();
    let (k, all) = super::known_of(&super::letter_groups(now), &known);
    k * 100 / all.max(1)
}

fn replay(before: &str, now: &str) -> bool {
    let (n, dense) = letters(now);
    n >= if dense { REPLAY_LETTERS_DENSE } else { REPLAY_LETTERS } && alike(before, now) >= REPLAY_ALIKE
}

fn new_words(before: &str, now: &str) -> bool {
    letters(now).0 >= NEW_LETTERS && alike(before, now) < KNOWN_ALIKE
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

fn words_of(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\u{0900}'..='\u{0DFF}' | '\u{0300}'..='\u{036F}' | '\u{064B}'..='\u{0652}')))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The words beside a key: "wybierz" of "wybierz 3".
fn press_words(said: &str) -> HashSet<String> {
    let lower = said.to_lowercase().replace('\u{307}', "");
    let words = words_of(&lower);
    let key = |w: &str| (w.chars().count() == 1 && w.chars().all(char::is_numeric)) || KEYS.iter().any(|k| k.contains(&w));
    let mut out = HashSet::new();
    for (i, _) in words.iter().enumerate().filter(|(_, w)| key(w)) {
        for beside in [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| words.get(j)) {
            if beside.chars().count() >= 4 && !key(beside) {
                out.insert(beside.to_string());
            }
        }
    }
    out
}

/// A voice menu in a language [`crate::stall_review::ivr_cue`] has no words of:
/// part after part of the sentence ends on the same word and the next key, one,
/// two, three ("Awarie, wybierz 1. Faktury, wybierz 2. Licznik, wybierz 3."; the
/// word may come after the key). Hours, days and prices do not go so.
fn numbered_choices(said: &str) -> bool {
    let lower = said.to_lowercase().replace('\u{307}', "");
    let words = words_of(&lower);
    let beside = |i: usize, after: bool| if after { words.get(i + 1) } else { i.checked_sub(1).and_then(|j| words.get(j)) }.copied();
    KEYS.iter().any(|keys| {
        [false, true].into_iter().any(|after| {
            words.iter().enumerate().filter(|(_, w)| **w == keys[0]).any(|(first, _)| {
                let Some(press) = beside(first, after).filter(|w| w.chars().count() >= 3 && !w.chars().all(char::is_numeric)) else { return false };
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
}
