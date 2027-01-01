// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A yes in the languages the rest of [`super`] does not read: there the AI's question
//! has a day and an hour it cannot tell, and the answer a word it does not know, so a
//! clear yes was asked for over and over.
//!
//! Asked only once the model says that they agreed. Four things have to come together:
//! the AI put just this day and hour to them as a question, in words or in digits; they
//! spoke right after it; nothing in what they said is a no, a doubt, another time or a
//! question before the yes; and there is a yes, or they say the time back. That last
//! one needs no word for yes at all: whatever language it is, they said what they were
//! asked. Words nobody listed settle nothing by themselves, so a name, thanks or a
//! mumble is asked about again. So is a yes with something unknown after it, also when
//! they say the time back: "yes, I will talk to my wife". Asked about the same time once
//! more, a yes at the beginning is enough, whatever else they go on to
//! ([`super::asked_before`]). To cancel or to move takes more than to set.

use unicode_normalization::UnicodeNormalization;

use super::shape::{Shape, To};
use super::*;

#[cfg(test)]
mod tests;
mod asides;
mod holds;
mod later;
mod opens;
mod words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It has a no in it and is a yes.
    Idiom,
    Yes,
    Ok,
    No,
    Unsure,
    /// They ask or talk to somebody first ([`holds`]).
    Hold,
    /// They have not decided yet ([`opens`]).
    Open,
    /// It will probably do: no yes, and it takes none back.
    Maybe,
    /// They have something to ask of us ([`opens`]).
    Wonders,
    /// Whose word it takes; each of them is [`Kind::Hold`] too.
    Boss,
    /// Thanks or a goodbye.
    Bye,
    /// A small request, or whom they bring; they will be there ([`asides`]).
    Small,
    Come,
    Cancel,
    Move,
    Ask,
    Light,
    /// Monday is 0.
    Day(u32),
    Num(u32),
    Half,
    Quarter,
    Odd,
    Clock,
    Am,
    Pm,
    At(u32, u32),
    Off,
    Moved,
}

/// One entry of [`words`].
#[derive(Debug)]
struct Entry {
    tokens: Vec<String>,
    /// As it is written, where its accent tells it from another word.
    exactly: Option<Vec<String>>,
    /// Anything may come before the first token, or after the last.
    open: (bool, bool),
    kind: Kind,
    /// It is not [`words::ENGLISH`].
    own: bool,
}

impl Entry {
    fn weight(&self) -> (usize, bool) {
        (self.tokens.iter().map(|t| t.chars().count()).sum(), self.open == (false, false))
    }

    /// It is what stands at the beginning of `said`, with `first` for its first word.
    fn is_at(&self, first: &str, said: &[Word]) -> bool {
        let n = self.tokens.len();
        if said.len() < n || self.exactly.as_ref().is_some_and(|list| list.iter().zip(said).any(|(e, w)| *e != w.raw)) {
            return false;
        }
        self.tokens.iter().enumerate().all(|(i, t)| {
            let word = if i == 0 { first } else { said[i].text.as_str() };
            match (i == 0 && self.open.0, i + 1 == n && self.open.1) {
                (false, false) => word == t,
                (true, false) => word.ends_with(t.as_str()),
                (false, true) => word.starts_with(t.as_str()),
                (true, true) => word.contains(t.as_str()),
            }
        })
    }
}

#[derive(Debug, Default)]
struct Tongue {
    code: &'static str,
    script: Script,
    /// By the first word; the ones it is only a part of.
    entries: std::collections::HashMap<String, Vec<Entry>>,
    stems: Vec<Entry>,
    done: Vec<Entry>,
    toward: u32,
    shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Script {
    #[default]
    Latin,
    Arabic,
    Hebrew,
    Cyrillic,
    Greek,
    Georgian,
    Armenian,
    Ethiopic,
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Odia,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Sinhala,
    Thai,
    Lao,
    Khmer,
    Burmese,
}

fn script_of(c: char) -> Option<Script> {
    Some(match c as u32 {
        0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F | 0x1E00..=0x1EFF => Script::Latin,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => Script::Greek,
        0x0400..=0x052F => Script::Cyrillic,
        0x0531..=0x058F => Script::Armenian,
        0x0590..=0x05FF => Script::Hebrew,
        0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Script::Arabic,
        0x0900..=0x097F => Script::Devanagari,
        0x0980..=0x09FF => Script::Bengali,
        0x0A00..=0x0A7F => Script::Gurmukhi,
        0x0A80..=0x0AFF => Script::Gujarati,
        0x0B00..=0x0B7F => Script::Odia,
        0x0B80..=0x0BFF => Script::Tamil,
        0x0C00..=0x0C7F => Script::Telugu,
        0x0C80..=0x0CFF => Script::Kannada,
        0x0D00..=0x0D7F => Script::Malayalam,
        0x0D80..=0x0DFF => Script::Sinhala,
        0x0E00..=0x0E7F => Script::Thai,
        0x0E80..=0x0EFF => Script::Lao,
        0x1000..=0x109F => Script::Burmese,
        0x10A0..=0x10FF | 0x1C90..=0x1CBF => Script::Georgian,
        0x1200..=0x139F => Script::Ethiopic,
        0x1780..=0x17FF => Script::Khmer,
        _ => return None,
    })
}

/// Written without spaces between the words.
fn is_unspaced(script: Script) -> bool {
    matches!(script, Script::Thai | Script::Lao | Script::Khmer | Script::Burmese)
}

/// A digit of any script.
fn digit(c: char) -> Option<char> {
    const ZEROS: [u32; 20] = [
        0x30, 0x0660, 0x06F0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x1040, 0x1090, 0x17E0, 0x1810, 0xFF10,
    ];
    let c = c as u32;
    ZEROS.iter().find(|z| (**z..**z + 10).contains(&c)).and_then(|z| char::from_digit(c - z, 10))
}

/// The letter `c`, lower case, without accents that people and speech-to-text leave out;
/// Vietnamese keeps them. Empty: it is no letter of its own.
fn fold(c: char, vietnamese: bool, out: &mut String) {
    for c in c.to_lowercase() {
        if vietnamese {
            out.push(c);
            continue;
        }
        let plain = match c {
            '\u{0300}'..='\u{036F}' | '\u{0591}'..='\u{05C7}' | '\u{064B}'..='\u{065F}' | '\u{0670}' | 'ء' => "",
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'č' | 'ċ' => "c",
            'đ' | 'ď' | 'ð' => "d",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ğ' | 'ģ' | 'ġ' => "g",
            'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
            'ķ' => "k",
            'ļ' | 'ł' | 'ĺ' | 'ľ' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
            'œ' => "oe",
            'ŕ' | 'ř' => "r",
            'ś' | 'ş' | 'š' | 'ș' => "s",
            'ß' => "ss",
            'ţ' | 'ť' | 'ț' => "t",
            'þ' => "th",
            'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'ά' => "α",
            'έ' => "ε",
            'ή' => "η",
            'ί' | 'ϊ' | 'ΐ' => "ι",
            'ό' => "ο",
            'ύ' | 'ϋ' | 'ΰ' => "υ",
            'ώ' => "ω",
            'ς' => "σ",
            'ё' => "е",
            'أ' | 'إ' | 'آ' | 'ٱ' => "ا",
            'ة' | 'ہ' | 'ھ' | 'ە' | 'ۀ' | 'ۂ' | 'ۃ' => "ه",
            'ى' | 'ی' | 'ے' | 'ې' | 'ۍ' | 'ئ' | 'ۓ' => "ي",
            'ؤ' => "و",
            'ک' | 'ڪ' => "ك",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(plain);
    }
}

/// A part of a word: letters, and the vowel signs and joiners written onto them.
fn in_word(c: char) -> bool {
    match c as u32 {
        0x0964 | 0x0965 | 0x0970 | 0x0DF4 | 0x0E2F | 0x0E46 | 0x0E5A | 0x0E5B | 0x0EC6 | 0x104A..=0x104F | 0x1361..=0x1368 | 0x17D4..=0x17DC => false,
        0x0300..=0x036F | 0x0591..=0x05C7 | 0x064B..=0x065F | 0x0670 | 0x0900..=0x109F | 0x1780..=0x17D3 => true,
        _ => c.is_alphanumeric(),
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    /// In lower case, and nothing else done to it.
    raw: String,
}

/// The words, numbers and times of day ("10:30") of `text`.
fn words_of(text: &str, vietnamese: bool) -> Vec<Word> {
    let chars: Vec<char> = text.nfc().map(|c| digit(c).unwrap_or(c)).collect();
    let mut out: Vec<Word> = Vec::new();
    let mut now = Word { text: String::new(), raw: String::new() };
    let number = |w: &Word| w.text.starts_with(|c: char| c.is_ascii_digit());
    fn flush(now: &mut Word, out: &mut Vec<Word>) {
        let word = std::mem::replace(now, Word { text: String::new(), raw: String::new() });
        out.extend((!word.text.is_empty()).then_some(word));
    }
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let is_digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
        if c.is_ascii_digit() {
            if !number(&now) {
                flush(&mut now, &mut out);
            }
            now.text.push(c);
            now.raw.push(c);
        } else if matches!(c, ':' | '：' | '.' | '٫') && number(&now) && !now.text.contains(':') && is_digit(i + 1) && is_digit(i + 2) && !is_digit(i + 3) {
            let minutes: u32 = [chars[i + 1], chars[i + 2]].iter().collect::<String>().parse().unwrap_or(99);
            // "31.12" is a date.
            let fits = now.text.parse::<u32>().is_ok_and(|h| h < 24) && minutes < 60 && (minutes.is_multiple_of(5) || c != '.');
            if fits {
                now.text.push_str(&format!(":{minutes:02}"));
                i += 2;
            }
            flush(&mut now, &mut out);
        } else if in_word(c) {
            if number(&now) {
                flush(&mut now, &mut out);
            }
            fold(c, vietnamese, &mut now.text);
            now.raw.extend(c.to_lowercase());
        } else if !joins(c, now.raw.chars().next_back()) {
            flush(&mut now, &mut out);
        }
        i += 1;
    }
    flush(&mut now, &mut out);
    out
}

/// It stands inside a word: a joiner, the Armenian marks over a vowel, the apostrophe of
/// «п'ять».
fn joins(c: char, before: Option<char>) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{0640}' | '\u{055A}'..='\u{055C}' | '\u{055E}' | '׳' | '״')
        || (matches!(c, '\'' | '’' | 'ʼ') && before.is_some_and(|b| !matches!(script_of(b), Some(Script::Latin) | None)))
}

static TONGUES: LazyLock<Vec<Tongue>> = LazyLock::new(|| words::TONGUES.iter().map(|(code, text)| Tongue::read(code, text)).collect());

/// One nobody has listed: digits, English weekdays, and what the AI itself had just said.
static ANY: LazyLock<Tongue> = LazyLock::new(|| {
    let mut t = Tongue::default();
    t.add_all(words::ENGLISH, false);
    t
});

impl Tongue {
    fn read(code: &'static str, text: &'static str) -> Self {
        let mut t = Tongue { code, ..Self::default() };
        let sample = text.lines().find_map(|l| l.strip_prefix("yes:")).unwrap_or_default();
        t.script = sample.chars().find_map(script_of).unwrap_or_default();
        t.add_all(text, true);
        t.add_all(holds::HOLDS.iter().find(|(c, _)| *c == code).map_or("", |(_, more)| more), true);
        t.add_all(opens::OPENS.iter().find(|(c, _)| *c == code).map_or("", |(_, more)| more), true);
        t.add_all(asides::ASIDES.iter().find(|(c, _)| *c == code).map_or("", |(_, more)| more), true);
        t.add_all(words::ENGLISH, false);
        t
    }

    fn vietnamese(&self) -> bool {
        self.code == "vi"
    }

    /// It is not [`ANY`].
    fn listed(&self) -> bool {
        !self.code.is_empty()
    }

    /// The lists of [`super`] have more of it than a word for yes.
    fn is_read_by_core(&self) -> bool {
        matches!(self.code, "ar" | "vi" | "id" | "th")
    }

    /// "Da" is "to" there as well.
    fn has_da(&self) -> bool {
        matches!(self.code, "bg" | "mk" | "sr" | "hr" | "sl")
    }

    fn unspaced(&self) -> bool {
        is_unspaced(self.script)
    }

    fn add_all(&mut self, text: &'static str, own: bool) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (key, list) = line.split_once(": ").unwrap_or_else(|| panic!("{}: {line}", self.code));
            let mut each = |kind: Kind, list: &str| {
                for word in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    self.add(word, kind, own);
                }
            };
            match key {
                "days" => list.split('|').zip(0..).for_each(|(l, n)| each(Kind::Day(n), l)),
                "nums" => list.split('|').zip(1..).for_each(|(l, n)| each(Kind::Num(n), l)),
                "half" => each(Kind::Half, list),
                "quarter" => each(Kind::Quarter, list),
                "odd" => each(Kind::Odd, list),
                "clock" => each(Kind::Clock, list),
                "am" => each(Kind::Am, list),
                "pm" => each(Kind::Pm, list),
                "yes" => each(Kind::Yes, list),
                "ok" => each(Kind::Ok, list),
                "no" => each(Kind::No, list),
                "unsure" => each(Kind::Unsure, list),
                "hold" => each(Kind::Hold, list),
                "open" => each(Kind::Open, list),
                "maybe" => each(Kind::Maybe, list),
                "wonders" => {
                    each(Kind::Light, list);
                    each(Kind::Wonders, list);
                }
                "boss" => {
                    each(Kind::Hold, list);
                    each(Kind::Boss, list);
                }
                "bye" => each(Kind::Bye, list),
                "small" => each(Kind::Small, list),
                "come" => each(Kind::Come, list),
                "cancel" => each(Kind::Cancel, list),
                "move" => each(Kind::Move, list),
                "ask" => each(Kind::Ask, list),
                "light" => each(Kind::Light, list),
                "idiom" => each(Kind::Idiom, list),
                "off" => each(Kind::Off, list),
                "moved" => each(Kind::Moved, list),
                "fixed" => {
                    for entry in list.split(',') {
                        let time = entry.trim().split_once('=').and_then(|(w, t)| t.split_once(':').map(|(h, m)| (w, h.parse(), m.parse())));
                        let Some((word, Ok(h), Ok(m))) = time else { panic!("{}: {entry}", self.code) };
                        self.add(word, Kind::At(h, m), own);
                    }
                }
                "toward" => self.toward = list.trim().parse().unwrap_or_default(),
                "shift" => self.shift = true,
                _ => panic!("{}: {key}", self.code),
            }
        }
    }

    fn add(&mut self, word: &str, kind: Kind, own: bool) {
        let (exactly, word) = word.strip_prefix('=').map_or((false, word), |w| (true, w));
        let open = (word.starts_with('*'), word.ends_with('*'));
        let list = words_of(word.trim_matches('*'), self.vietnamese());
        if list.is_empty() {
            return;
        }
        let raw = exactly.then(|| list.iter().map(|w| w.raw.clone()).collect());
        let mut tokens: Vec<String> = list.into_iter().map(|w| w.text).collect();
        if self.unspaced() {
            tokens = vec![tokens.concat()];
        }
        // What is said in a language of its own means that, whatever it is in English.
        if !own && self.entries.get(&tokens[0]).is_some_and(|l| l.iter().any(|e| e.own && e.tokens == tokens)) {
            return;
        }
        let entry = Entry { exactly: raw, open, kind, own, tokens };
        if matches!(kind, Kind::Off | Kind::Moved) {
            self.done.push(entry);
        } else if open.0 || (open.1 && entry.tokens.len() == 1) {
            self.stems.push(entry);
        } else {
            self.entries.entry(entry.tokens[0].clone()).or_default().push(entry);
        }
    }

    /// `word`, and without what is written onto its beginning: «الخميس», «בחמש».
    fn bare<'a>(&self, word: &'a str) -> Vec<&'a str> {
        let prefixes: &[&str] = match self.script {
            Script::Arabic if self.code == "ar" => &["وال", "بال", "لل", "ال", "و", "ب", "ل", "ف"],
            Script::Hebrew => &["וב", "וה", "וש", "של", "ה", "ב", "ל", "ו", "ש", "מ", "כ"],
            _ => &[],
        };
        prefixes.iter().filter_map(|p| word.strip_prefix(p)).filter(|rest| rest.chars().count() > 1).collect()
    }

    /// The entries that stand at the beginning of `said`: the longest, and how many words
    /// they take.
    fn at_start(&self, said: &[Word]) -> Option<(Vec<&Entry>, usize)> {
        let find = |first: &str| -> Vec<&Entry> {
            let list = self.entries.get(first).into_iter().flatten().chain(&self.stems).filter(|e| e.is_at(first, said));
            let mut best: Vec<&Entry> = Vec::new();
            for e in list {
                match best.first().map(|b| e.weight().cmp(&b.weight())) {
                    None | Some(std::cmp::Ordering::Greater) => best = vec![e],
                    Some(std::cmp::Ordering::Equal) => best.push(e),
                    Some(std::cmp::Ordering::Less) => {}
                }
            }
            best
        };
        let first = said.first()?.text.as_str();
        let mut found = find(first);
        if found.is_empty() {
            let of_time = |k: Kind| !matches!(k, Kind::No | Kind::Yes | Kind::Unsure | Kind::Hold | Kind::Boss | Kind::Open | Kind::Maybe | Kind::Ask);
            found = self.bare(first).into_iter().map(|rest| find(rest).into_iter().filter(|e| of_time(e.kind)).collect::<Vec<_>>()).find(|l| !l.is_empty()).unwrap_or_default();
        }
        let n = found.first()?.tokens.len();
        Some((found, n))
    }

    fn tag(&self, clause: &str) -> Vec<Tok> {
        let mut said = words_of(clause, self.vietnamese());
        if self.unspaced() {
            said = self.cut(&said);
        }
        let mut out: Vec<Tok> = Vec::new();
        let mut i = 0;
        while i < said.len() {
            let text = said[i].text.clone();
            if let Some((mut found, n)) = self.at_start(&said[i..]) {
                // «Искам да питам», I want to ask: a yes only where an answer begins.
                if self.has_da() && matches!(text.as_str(), "да" | "da") && n == 1 && !out.is_empty() {
                    found.retain(|e| e.kind != Kind::Yes);
                }
                let text = said[i..i + n].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                // Nepali says "do" with it at the end; its "not" is part of the verb.
                let please = self.code == "ne" && text == "न" && i + 1 == said.len() && i > 0;
                let kinds = if found.is_empty() || please { vec![Kind::Light] } else { found.iter().map(|e| e.kind).collect() };
                out.push(Tok { text, own: found.is_empty() || found.iter().any(|e| e.own), kinds, number: None });
                i += n;
                continue;
            }
            let clock = text.split_once(':').and_then(|(h, m)| Some(Kind::At(h.parse().ok()?, m.parse().ok()?)));
            out.push(Tok { number: text.parse().ok(), kinds: clock.into_iter().collect(), own: false, text });
            i += 1;
        }
        out
    }

    /// The words of a script that has no spaces between them: the longest known one at each
    /// place, and what is left between those.
    fn cut(&self, said: &[Word]) -> Vec<Word> {
        let word = |text: &str| Word { text: text.to_string(), raw: text.to_string() };
        let mut out: Vec<Word> = Vec::new();
        let mut all = String::new();
        let split = |all: &mut String, out: &mut Vec<Word>| {
            let (mut rest, mut unknown) = (all.as_str(), String::new());
            while let Some(c) = rest.chars().next() {
                let known = self.longest(rest);
                if known == 0 {
                    unknown.push(c);
                    rest = &rest[c.len_utf8()..];
                    continue;
                }
                out.extend((!unknown.is_empty()).then(|| word(&std::mem::take(&mut unknown))));
                out.push(word(&rest[..known]));
                rest = &rest[known..];
            }
            out.extend((!unknown.is_empty()).then(|| word(&unknown)));
            all.clear();
        };
        for w in said {
            let own = w.text.chars().next().and_then(script_of) == Some(self.script);
            if own {
                all.push_str(&w.text);
            } else {
                split(&mut all, &mut out);
                out.push(w.clone());
            }
        }
        split(&mut all, &mut out);
        out
    }

    /// How many bytes of `text` the longest known word at its beginning takes.
    fn longest(&self, text: &str) -> usize {
        static LONGEST: usize = 40;
        let ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).take(LONGEST).collect();
        ends.into_iter().rev().find(|end| self.entries.contains_key(&text[..*end])).unwrap_or(0)
    }

    fn sentences(&self, text: &str) -> Vec<Said> {
        // Thai has no full stop: the polite word at the end of a sentence is one.
        let ended = (self.script == Script::Thai).then(|| ["ครับ", "ค่ะ", "คะ"].iter().fold(text.to_string(), |text, w| text.replace(&format!("{w} "), &format!("{w}. "))));
        split_sentences(ended.as_deref().unwrap_or(text))
            .into_iter()
            .filter_map(|(text, marked)| {
                let clauses: Vec<Vec<Tok>> = text.split(CLAUSE_ENDS).map(|c| self.tag(c)).filter(|c| !c.is_empty()).collect();
                let all: Vec<&Tok> = clauses.iter().flatten().collect();
                let particle = all.iter().rev().take(if self.unspaced() { 4 } else { 2 }).chain(all.first()).any(|t| t.is(Kind::Ask) && !t.is(Kind::Light));
                (!all.is_empty()).then(|| Said { asks: marked || particle, marked, clauses })
            })
            .collect()
    }

    fn says_done(&self, text: &str, what: Kind) -> bool {
        split_sentences(text).into_iter().filter(|(_, asks)| !asks).any(|(s, _)| {
            let said = words_of(s, self.vietnamese());
            let toks = self.tag(s);
            // "It is not cancelled yet." In Greek the "not" stands before the verb: what comes
            // after it is of something else ("so that nothing binds you").
            let before = |t: &&Tok| self.script != Script::Greek || !toks.iter().take_while(|o| !std::ptr::eq(*o, *t)).any(|o| self.done.iter().any(|e| e.kind == what && e.tokens.contains(&o.text)));
            if toks.iter().filter(before).any(|t| t.is(Kind::No)) {
                return false;
            }
            let glued: String = said.iter().map(|w| w.text.as_str()).collect();
            self.done.iter().filter(|e| e.kind == what).any(|e| if self.unspaced() { glued.contains(&e.tokens[0]) } else { (0..said.len()).any(|i| e.is_at(&said[i].text, &said[i..])) })
        })
    }
}

pub(super) const CLAUSE_ENDS: [char; 19] = [',', '،', '、', '，', '፣', '፤', '၊', '՝', '—', '–', '(', ')', '"', '«', '»', '“', '”', '؛', '|'];

/// The sentences of `text`, each with whether a question mark says that it asks.
fn split_sentences(text: &str) -> Vec<(&str, bool)> {
    const SHORT: &[&str] = &["am", "pm", "a", "p", "m", "kl", "klo", "val", "dr", "mr", "st", "ч", "น"];
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let (mut out, mut from) = (Vec::new(), 0);
    let mut push = |s: &str, from: usize, to: usize| {
        let s: &str = &s[from..to];
        let greek = s.chars().rev().find(|c| c.is_alphabetic()).and_then(script_of) == Some(Script::Greek);
        let end = s.trim_end().chars().next_back();
        let asks = end.is_some_and(|c| matches!(c, '?' | '؟' | '？' | '፧') || (greek && matches!(c, ';' | '\u{037E}'))) || s.contains('՞');
        if s.chars().any(char::is_alphanumeric) {
            out.push((from, to, asks));
        }
    };
    for (n, (i, c)) in chars.iter().enumerate() {
        let ends = match c {
            '!' | '?' | '؟' | '？' | '！' | '。' | '।' | '॥' | '۔' | '…' | '\n' | ';' | '；' | '\u{037E}' | '။' | '។' | '៕' | '።' | '፧' | '։' => true,
            '.' => {
                let word = text[from..*i].split_whitespace().next_back().unwrap_or_default().to_lowercase();
                let next = chars[n + 1..].iter().map(|(_, c)| *c).find(|c| !c.is_whitespace());
                let after_number = word.ends_with(|c: char| digit(c).is_some());
                let goes_on = next.is_some_and(|c| c.is_lowercase() || digit(c).is_some() || matches!(c, '.' | ','));
                !SHORT.contains(&word.as_str()) && !(after_number && goes_on)
            }
            _ => false,
        };
        if ends {
            push(text, from, i + c.len_utf8());
            from = i + c.len_utf8();
        }
    }
    push(text, from, text.len());
    out.into_iter().map(|(from, to, asks)| (&text[from..to], asks)).collect()
}

#[derive(Debug, Clone)]
struct Tok {
    text: String,
    /// None: a word nobody listed, or a number.
    kinds: Vec<Kind>,
    /// One of them is of the language itself.
    own: bool,
    number: Option<u32>,
}

impl Tok {
    fn is(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }

    fn known(&self) -> bool {
        !self.kinds.is_empty() || self.number.is_some()
    }

    /// A number in digits or in words.
    fn value(&self) -> Option<u32> {
        self.number.or_else(|| self.kinds.iter().find_map(|k| if let Kind::Num(n) = k { Some(*n) } else { None }))
    }

    /// Beside a number: that is an hour.
    fn of_clock(&self) -> bool {
        self.kinds.iter().any(|k| matches!(k, Kind::Clock | Kind::Am | Kind::Pm | Kind::Half | Kind::Quarter))
    }

    /// It names a day or a time by itself.
    fn of_time(&self) -> bool {
        self.kinds.iter().any(|k| matches!(k, Kind::Day(_) | Kind::At(..))) || self.of_clock()
    }

    /// Nothing but politeness.
    fn is_light(&self) -> bool {
        (self.is(Kind::Light) || self.is(Kind::Bye) || self.is(Kind::Small)) && !self.is(Kind::Yes) && !self.is(Kind::Ok)
    }
}

/// What stands in an answer ([`Tongue::reads`]).
#[derive(Debug, Default)]
struct Answer {
    /// A yes whatever follows; with nothing unknown in its clause.
    strong: bool,
    clean: bool,
    weak: bool,
    /// They say the hour back.
    echo: bool,
    /// They say that they come.
    comes: bool,
    /// They said yes and asked something in the same breath.
    then_asks: bool,
    /// They ask for it to be cancelled or moved, in a clause with nothing else in it.
    commands: bool,
    asks_off: bool,
    /// Something unknown came first.
    stray: bool,
    /// Something nobody listed in the sentence of the yes; as much as a word of it.
    with_it: bool,
    a_word: bool,
    /// A question before any answer.
    asks_first: bool,
    /// Something else is on at a time they name.
    busy: bool,
    own: bool,
}

impl Answer {
    fn begun(&self) -> bool {
        self.strong || self.weak || self.echo || self.comes || self.asks_off
    }
}

#[derive(Debug)]
struct Said {
    asks: bool,
    /// By a question mark.
    marked: bool,
    clauses: Vec<Vec<Tok>>,
}

impl Said {
    fn has(&self, kind: Kind) -> bool {
        self.clauses.iter().flatten().any(|t| t.is(kind))
    }
}

/// A number, and what stands beside it.
#[derive(Debug)]
struct Num {
    n: u32,
    digits: bool,
    clock: bool,
    /// It is a common word as well ("do", two and "give").
    common: bool,
    half: (bool, bool),
    quarter: bool,
    odd: bool,
    minutes: Option<u32>,
}

/// The days and hours of some words.
#[derive(Debug, Default)]
struct Times {
    days: Vec<u32>,
    at: Vec<(u32, u32)>,
    nums: Vec<Num>,
    am: bool,
    pm: bool,
    toward: u32,
    shift: bool,
}

fn h12(at: NaiveDateTime) -> u32 {
    if at.hour().is_multiple_of(12) { 12 } else { at.hour() % 12 }
}

impl Times {
    fn of(t: &Tongue, toks: &[&Tok]) -> Self {
        let mut out = Times { toward: t.toward, shift: t.shift, ..Self::default() };
        let is = |i: Option<usize>, kind: Kind| i.and_then(|i| toks.get(i)).is_some_and(|t| t.is(kind));
        let mut quarters = 0..0;
        for (i, tok) in toks.iter().enumerate() {
            let (before, after) = (i.checked_sub(1), Some(i + 1));
            // Catalan counts them towards the next hour: "dos quarts d'onze", half past ten.
            if let (Some(n @ 1..=3), true) = (tok.value(), is(after, Kind::Quarter)) {
                let of = toks.get(i + 2).is_some_and(|t| matches!(t.text.as_str(), "d" | "de"));
                if let Some(h) = toks.get(i + 3).filter(|_| of).and_then(|t| t.value()).filter(|h| (1..=12).contains(h)) {
                    out.at.push((if h == 1 { 12 } else { h - 1 }, n * 15));
                    quarters = i..i + 4;
                }
            }
            if quarters.contains(&i) {
                continue;
            }
            out.am |= tok.is(Kind::Am);
            out.pm |= tok.is(Kind::Pm);
            for k in &tok.kinds {
                match k {
                    Kind::Day(d) => out.days.push(*d),
                    Kind::At(h, 0) if is(after, Kind::Half) => out.at.push((*h, 30)),
                    Kind::At(h, m) => out.at.push((*h, *m)),
                    _ => {}
                }
            }
            let Some(n) = tok.value() else { continue };
            // "Ten o'clock thirty", "ora dy e gjysmë".
            let between = is(after, Kind::Clock) || is(after, Kind::Light) || is(after, Kind::Odd);
            let further = |kind: Kind| is(after, kind) || (between && is(Some(i + 2), kind));
            // "Ten and thirty", "at three o'clock and thirty minutes".
            const AND: &[&str] = &["i", "и", "і", "si", "e", "et", "ja", "es", "ir", "un", "og", "och", "and", "en", "dhe", "ve", "და", "և", "και"];
            let and = |i: usize| usize::from(toks.get(i).is_some_and(|t| AND.contains(&t.text.as_str())));
            let clock_after = usize::from(is(after, Kind::Clock));
            let minutes = (i + 1..=i + 1 + clock_after + and(i + 1 + clock_after)).find_map(|i| toks.get(i).and_then(|t| t.value())).filter(|m| *m < 60 && m.is_multiple_of(5) && *m > 0);
            let clock = |i: Option<usize>| i.and_then(|i| toks.get(i)).is_some_and(|t| t.of_clock());
            out.nums.push(Num {
                n,
                digits: tok.number.is_some(),
                clock: clock(before) || clock(after),
                common: tok.is(Kind::Light),
                half: (is(before, Kind::Half), further(Kind::Half)),
                quarter: is(before, Kind::Quarter) || (is(before, Kind::Odd) && is(i.checked_sub(2), Kind::Quarter)) || further(Kind::Quarter),
                odd: is(before, Kind::Odd) || is(after, Kind::Odd),
                minutes: minutes.filter(|m| matches!(m, 15 | 30 | 45) || clock(before) || clock(after)),
            });
        }
        out
    }

    /// `n` is said for the hour of `at`.
    fn is_hour(&self, num: &Num, at: NaiveDateTime) -> bool {
        // "Saa nane", eight, is two in the afternoon; "saa 14" is not turned round.
        if self.shift && num.n <= 12 {
            return (num.n + 6) % 12 == at.hour() % 12;
        }
        num.n == at.hour() || num.n == h12(at)
    }

    fn is_time(&self, num: &Num, at: NaiveDateTime) -> bool {
        let (full, next) = (self.is_hour(num, at), self.is_hour(num, at + chrono::Duration::hours(1)));
        let half = num.half.0 || num.half.1;
        let minutes = |m: u32| num.minutes == Some(m) && full && !num.odd;
        match at.minute() {
            0 => full && !half && !num.quarter && !num.odd && num.minutes.is_none_or(|m| m == at.day()),
            30 => (num.half.1 && full && !num.odd) || (num.half.0 && if self.toward > 0 { next } else { full }) || minutes(30),
            15 => (num.quarter && if self.toward == 2 { next } else { full && !num.odd }) || minutes(15),
            45 => (num.quarter && num.odd && next && self.toward != 2) || minutes(45),
            m => minutes(m),
        }
    }

    fn hour(&self, at: NaiveDateTime) -> bool {
        if self.at.iter().any(|t| is_clock(*t, at)) {
            return true;
        }
        self.nums.iter().any(|num| {
            // "Monday the 4th" is no four o'clock.
            let date = num.n == at.day() || num.n == at.month();
            let sure = num.clock || !(num.common || num.n == 1 || (date && self.nums.iter().filter(|o| o.n == num.n).count() < 2));
            sure && self.is_time(num, at)
        })
    }

    fn day(&self, at: NaiveDateTime) -> bool {
        let same = self.nums.iter().filter(|n| n.n == at.day() && !n.common).count();
        let hour = self.nums.iter().any(|n| n.n == at.day() && self.is_time(n, at)) && !self.at.iter().any(|t| is_clock(*t, at));
        self.days.contains(&at.weekday().num_days_from_monday()) || same > usize::from(hour)
    }

    /// A day or an hour in it is that of none of `known`.
    fn beyond(&self, known: &[NaiveDateTime]) -> bool {
        if self.days.iter().any(|d| !known.iter().any(|k| k.weekday().num_days_from_monday() == *d)) || self.at.iter().any(|t| !known.iter().any(|k| is_clock(*t, *k))) {
            return true;
        }
        if let [k] = known {
            if (self.am && !self.pm && k.hour() > 12) || (self.pm && !self.am && k.hour() < 11) {
                return true;
            }
        }
        self.nums.iter().any(|num| {
            // "Five minutes early" is no hour either.
            if !num.clock && (num.odd || !num.digits || !(2..=31).contains(&num.n)) {
                return false;
            }
            let (half, quarter) = (num.half.0 || num.half.1, num.quarter);
            let of_date = |k: &NaiveDateTime| [k.day(), k.month(), k.minute(), k.year() as u32, k.year() as u32 % 100].contains(&num.n) && num.n > 0;
            let fits = |k: &NaiveDateTime| {
                let minutes = (!half || k.minute() == 30) && (!quarter || k.minute() % 30 == 15);
                minutes && (self.is_hour(num, *k) || ((half || quarter) && self.is_time(num, *k)))
            };
            !known.iter().any(|k| fits(k) || (!half && !quarter && of_date(k)))
        })
    }

    /// No weekday and no number that may be a date.
    fn no_day(&self, at: NaiveDateTime) -> bool {
        self.days.is_empty() && self.nums.iter().all(|n| n.clock || n.common || !n.digits || self.is_hour(n, at))
    }

    fn names(&self, at: NaiveDateTime, known: &[NaiveDateTime]) -> bool {
        self.day(at) && self.hour(at) && !self.beyond(known)
    }

    fn any_hour(&self) -> bool {
        !self.at.is_empty() || self.nums.iter().any(|n| n.clock)
    }
}

fn is_clock((h, m): (u32, u32), at: NaiveDateTime) -> bool {
    m == at.minute() && (h == at.hour() || (h <= 12 && h % 12 == at.hour() % 12))
}

fn all(list: &[Said]) -> Vec<&Tok> {
    list.iter().flat_map(|s| s.clauses.iter().flatten()).collect()
}

/// The same without what they go on to ask: a "not" in that is no no ("I need not pay now,
/// do I?").
fn firm(list: &[Said]) -> Vec<&Tok> {
    list.iter().enumerate().filter(|(i, s)| *i == 0 || !s.marked).flat_map(|(_, s)| s.clauses.iter().flatten()).collect()
}

/// Everyday English that is a word in one of the others as well: "ten" is "this" in
/// Polish, "come" "how" in Italian, "hi" "only" in Hindi. And the Spanish days and hours
/// that Filipino has.
const ENGLISH_TOO: &str = "past half about also am an any are as ask away back bad be been before best bit but bye call calls came can care come comes day days did die done down even ever fine for from get give go goes going gone got had has have he hello her here hi high him his hope hour hours how if \
    in into is it its job just kind know last late left let like line little long look looks lot made main make man many may me men mind more most much must name near need never next no none not now of off old on once one only open or other our out over own part pay per place plan ran rest \
    round run said sale same sat saw say see seen she shop side sit so some son soon spa start stay still stop such sun sure take tell ten than that the their them then there they thing think this time times to today told too top two under until up upon us use used very via visit wait want war was \
    way we week well went were west what when where which who why will wish with word work would yet you your hair cut haircut pass message phone moment person problem super yes yeah okay ok perfect great thank thanks sir madam mister mr mrs ms dr sam alex message text sms send reminder remind address note whatsapp early minute minutes email \
    lunes martes miercoles jueves viernes sabado domingo enero para una uno dos tres cuatro cinco seis siete ocho nueve diez once doce media cuarto menos hora";

/// Words of the core languages, which say nothing of which of the others it is.
static KNOWN: LazyLock<std::collections::HashSet<String>> = LazyLock::new(|| {
    let mut known = CANCEL_WORDS.known.clone();
    known.extend(words(&[YES, NO, LATER, WAIT, BUT, CANCEL, SETS, RIGHT]));
    known.extend(ENGLISH_TOO.split_whitespace().map(str::to_string));
    // Filipino and Hindi have "confirm" and "January" too.
    known.extend(words::ENGLISH.split(|c: char| !c.is_ascii_alphabetic()).map(str::to_string));
    known
});

/// The language or languages `text` fits best; none: one the rest of [`super`] reads.
/// `lang` is only what the call is held in as far as that is known.
fn tongues_of(text: &str, lang: Option<Lang>) -> Vec<&'static Tongue> {
    let mut scripts: std::collections::HashMap<Script, usize> = std::collections::HashMap::new();
    for s in text.chars().filter_map(script_of) {
        *scripts.entry(s).or_default() += 1;
    }
    let at = NaiveDateTime::default();
    let score = |t: &Tongue| -> usize {
        let said: Vec<Said> = t.sentences(text);
        let mut own: Vec<&str> = all(&said).into_iter().filter(|k| k.own).map(|k| k.text.as_str()).collect();
        if t.script == Script::Latin {
            // "Is", "me" and "no" are in any of them.
            own.retain(|w| w.chars().count() > 1 && !fold_spaced(w).split_whitespace().all(|w| KNOWN.contains(w) || is_time_word(w, at)));
        }
        own.sort_unstable();
        own.dedup();
        // Serbian and Bosnian in Latin letters are read as Croatian.
        own.len() * 2 + usize::from(lang.is_some_and(|l| l.code() == t.code || (t.code == "hr" && matches!(l.code(), "sr" | "bs"))))
    };
    // An English word or two is in every script; the one most of it is in counts.
    let main = |t: &Tongue| scripts.get(&t.script).is_some_and(|n| *n > 3);
    let found: Vec<(usize, &Tongue)> = TONGUES.iter().filter(|t| main(t)).map(|t| (score(t), t)).collect();
    let enough = |t: &Tongue| match (t.script, lang) {
        (Script::Latin, Some(l)) if l.is_core() && l != Lang::En => 8,
        (Script::Latin, _) => 4,
        _ => 2,
    };
    let other = found.iter().filter(|(n, t)| t.script != Script::Latin && *n >= 2).map(|(n, _)| *n).max();
    let best = other.or_else(|| found.iter().filter(|(n, t)| t.script == Script::Latin && *n >= enough(t)).map(|(n, _)| *n).max());
    let Some(best) = best else { return Vec::new() };
    found.into_iter().filter(|(n, t)| *n == best && (other.is_none() || t.script != Script::Latin)).map(|(_, t)| t).collect()
}

/// The words of the talk, for [`tongues_of`].
pub(super) fn text_of(talk: &[Line]) -> String {
    talk.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// [`super::time_agreed`] in other languages. `from`, `others` and `theirs` as there.
pub(super) fn time_agreed(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, others: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let mut list = tongues_of(&text_of(talk), lang);
    // The other core languages are read in full elsewhere.
    if list.is_empty() && lang.is_none_or(|l| !l.is_core() || l == Lang::En) {
        list.push(&ANY);
    }
    let mut known: Vec<NaiveDateTime> = std::iter::once(at).chain(from).chain(others.iter().copied()).collect();
    known.dedup();
    // Two of them may fit as well, and only one of the two know the doubt in it.
    list.iter().any(|t| t.set_agreed(talk, at, from, &known, theirs, lang) || (from.is_none() && t.restated(talk, at, &known, lang))) && (list.len() < 2 || !objects(talk, at, &known, lang))
}

/// [`super::cancel_agreed`] in other languages.
pub(super) fn cancel_agreed(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let list = tongues_of(&text_of(talk), lang);
    list.iter().any(|t| t.off_agreed(talk, at, lang))
}

/// How the answer `first` to `talk[i]` is made up, when it has a word of one of these
/// languages in it that fits the call.
pub(super) fn shape(talk: &[Line], i: usize, first: &str, at: NaiveDateTime, lang: Option<Lang>) -> Option<Shape> {
    let of = |t: &Tongue| {
        let a = t.reads(&talk[i].text, first, at);
        a.own.then(|| Shape { yes: a.strong || a.weak, comes: a.comes, then_asks: a.then_asks, timed: a.echo, clean: !(a.with_it || a.asks_first || a.busy), commands: a.commands })
    };
    let list: Vec<Shape> = tongues_of(&text_of(talk), lang).into_iter().filter_map(of).collect();
    list.iter().find(|s| s.clean).or(list.first()).copied()
}

/// See [`super::objects_elsewhere`].
pub(super) fn objects(talk: &[Line], at: NaiveDateTime, known: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let known: Vec<NaiveDateTime> = std::iter::once(at).chain(known.iter().copied()).collect();
    tongues_of(&text_of(talk), lang).iter().any(|t| {
        let Some(i) = talk.iter().rposition(|l| !l.caller && t.asks(&l.text) && t.times(&t.sentences(&l.text)).hour(at)) else {
            return false;
        };
        let Some((first, later)) = replies(talk, i) else {
            return false;
        };
        if later.iter().any(|(ai, turn)| t.holds(ai, turn, at)) {
            return true;
        }
        let said = t.sentences(&first);
        let toks = all(&said);
        if toks.iter().any(|k| k.is(Kind::Hold) || k.is(Kind::Open) || k.is(Kind::Maybe)) {
            return true;
        }
        if t.is_read_by_core() {
            return false;
        }
        let times = t.times(&said);
        // To move or to cancel is more than a word, and read in full there ([`Tongue::answers`]).
        let change = wants_cancel(&talk[i].text) || t.sentences(&talk[i].text).iter().any(|s| s.has(Kind::Cancel) || s.has(Kind::Move));
        let against = |k: &&Tok| k.own && (k.is(Kind::No) || k.is(Kind::Unsure));
        (if change { said.first().is_some_and(|s| s.clauses.iter().flatten().any(|k| against(&k))) } else { firm(&said).iter().any(against) }) || times.beyond(&known)
    })
}

/// `talk[i]`, said once `at` was set, puts it in doubt: they ask somebody first, or speak of
/// cancelling.
pub(super) fn unsettles(talk: &[Line], i: usize, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let (ai, turn) = (ai_before(talk, i), talk[i].text.as_str());
    tongues_of(&text_of(talk), lang).iter().any(|t| t.unsettles(ai, turn, at))
}

/// `turn` says that they have not decided, and nothing more in that breath: "I am not sure
/// where that is" is about something else.
/// `call`: all that was said on it.
pub(super) fn undecided(call: &str, turn: &str, lang: Option<Lang>) -> bool {
    tongues_of(call, lang).into_iter().chain(TONGUES.iter().filter(|t| lang.is_some_and(|l| l.code() == t.code))).any(|t| t.sentences(turn).iter().filter(|s| !s.marked).flat_map(|s| &s.clauses).any(|c| c.iter().any(|k| k.is(Kind::Open)) && t.unknown_in(&[], c) <= 2))
}

/// They will ring, tell or decide later whether it is to be, or it is not decided, says
/// `turn`, in any language ([`later`]).
pub(super) fn settles_later(turn: &str) -> bool {
    later::puts_off(turn)
}

/// The call is in one of these languages.
pub(super) fn is_heard_on(call: &str, lang: Option<Lang>) -> bool {
    !tongues_of(call, lang).is_empty()
}

/// What the caller said in `since`, the end of `call`, after the one at `at` was set and
/// against it ([`unsettles`]). None: nothing, or they said yes to it again after that.
pub(super) fn doubted(call: &str, since: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> Option<String> {
    let list = tongues_of(call, lang);
    since.iter().enumerate().rev().filter(|(_, l)| l.caller).find_map(|(i, l)| {
        let ai = ai_before(since, i);
        let against = list.iter().any(|t| t.unsettles(ai, &l.text, at));
        let again = || list.iter().any(|t| t.asks(ai) && t.times(&t.sentences(ai)).hour(at) && t.answers(ai, &l.text, at, &[at], To::Set, false, true, lang));
        (against || again()).then(|| against.then(|| l.text.trim().to_string()))
    })?
}

/// `text` is in one of these languages.
pub(super) fn is_in_one(text: &str) -> bool {
    !tongues_of(text, None).is_empty()
}

/// It is to be cancelled, or to be at another time, says `text`.
pub(super) fn speaks_of_change(text: &str) -> bool {
    tongues_of(text, None).iter().any(|t| t.sentences(text).iter().any(|s| s.has(Kind::Cancel) || s.has(Kind::Move)))
}

/// The last the caller said of it is that it is to be cancelled, and nothing else with it.
pub(super) fn asks_off(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().filter(|t| !t.is_read_by_core()).any(|t| {
        let Some(l) = talk.iter().rev().find(|l| l.caller && t.sentences(&l.text).iter().any(|s| s.has(Kind::Cancel))) else {
            return false;
        };
        let said = t.sentences(&l.text);
        let against = [Kind::No, Kind::Unsure, Kind::Hold, Kind::Move, Kind::Ask];
        !said.iter().any(|s| s.asks || against.iter().any(|k| s.has(*k))) && !t.times(&said).beyond(&[at]) && said.iter().flat_map(|s| &s.clauses).any(|c| c.iter().any(|k| k.is(Kind::Cancel)) && t.unknown_in(&[], c) == 0)
    })
}

/// `text`, all they say, is a word for yes in the language of the call, or in one or more
/// of the others and in none a no, a "what?" or thanks: Polish "tak" is a Malay "not", and
/// Danish for thank you.
pub(super) fn is_yes(text: &str, lang: Option<Lang>) -> bool {
    says_yes(text, lang, false)
}

/// [`is_yes`], or a word for "fine" there ("może być"): an answer to an offer, not to a time.
pub(super) fn is_fine(text: &str, lang: Option<Lang>) -> bool {
    says_yes(text, lang, true)
}

fn says_yes(text: &str, lang: Option<Lang>, fine: bool) -> bool {
    if took_leave(text) || text.split_whitespace().count() > 3 {
        return false;
    }
    let script = text.chars().find_map(script_of);
    let of_a_yes = |k: &&Tok| k.own && k.kinds.iter().any(|k| matches!(k, Kind::Yes | Kind::Ok | Kind::Light | Kind::Idiom | Kind::Bye | Kind::No | Kind::Ask | Kind::Hold));
    let read = |t: &&Tongue| -> Option<bool> {
        let said = t.sentences(text);
        let toks = all(&said);
        let own = !toks.is_empty() && toks.iter().all(|k| of_a_yes(k)) && !said.iter().any(|s| s.asks);
        let has = |kind: Kind| toks.iter().any(|k| k.is(kind));
        let against = has(Kind::No) || has(Kind::Ask) || has(Kind::Hold) || (has(Kind::Bye) && !has(Kind::Yes));
        let yes = has(Kind::Yes) || (fine && has(Kind::Ok));
        (own && (against || yes)).then_some(!against)
    };
    let list = || TONGUES.iter().filter(|t| Some(t.script) == script);
    if let Some(t) = lang.and_then(|l| list().find(|t| t.code == l.code())) {
        return read(&t) == Some(true);
    }
    let found: Vec<bool> = list().filter_map(|t| read(&t)).collect();
    !found.is_empty() && found.iter().all(|yes| *yes)
}

/// `text`, all they say, is a word for no in the language given, or in one of the others and
/// in none a yes.
pub(super) fn is_no(text: &str, lang: Option<Lang>) -> bool {
    if text.split_whitespace().count() > 3 {
        return false;
    }
    let script = text.chars().find_map(script_of);
    let read = |t: &Tongue| -> Option<bool> {
        let said = t.sentences(text);
        let toks = all(&said);
        let own = !toks.is_empty() && toks.iter().all(|k| k.own) && !said.iter().any(|s| s.asks);
        let has = |kind: Kind| toks.iter().any(|k| k.is(kind));
        (own && (has(Kind::No) || has(Kind::Yes))).then(|| has(Kind::No))
    };
    let list = || TONGUES.iter().filter(|t| Some(t.script) == script);
    if let Some(t) = lang.and_then(|l| list().find(|t| t.code == l.code())) {
        return read(t) == Some(true);
    }
    let found: Vec<bool> = list().filter_map(read).collect();
    !found.is_empty() && found.iter().all(|no| *no)
}

/// The AI said last that it is cancelled, or (`moved`) at its new time.
pub(super) fn told_done(talk: &[Line], moved: bool, lang: Option<Lang>) -> bool {
    let list = tongues_of(&text_of(talk), lang);
    let what = if moved { Kind::Moved } else { Kind::Off };
    list.iter().any(|t| {
        for l in talk.iter().rev().filter(|l| !l.caller) {
            if t.says_done(&l.text, what) {
                return true;
            }
            // Asked about again, or not yet: that is what they heard last.
            let said = t.sentences(&l.text);
            if said.iter().any(|s| (s.asks || s.has(Kind::No)) && (s.has(Kind::Cancel) || s.has(Kind::Move))) {
                return false;
            }
        }
        false
    })
}

/// A day is named in `text` and nothing in it is an hour, in words the languages here have;
/// None: it is in none of them.
pub(super) fn day_without_hour(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> Option<bool> {
    let list = tongues_of(text, lang);
    (!list.is_empty()).then(|| {
        list.iter().all(|t| {
            let said = t.sentences(text);
            let toks = all(&said);
            let times = Times::of(t, &toks);
            let date = |n: u32| [at.day(), at.month(), at.year() as u32, 1].contains(&n);
            // "The first", "one", "give": a number that may be an hour is taken for one.
            let hour = times.any_hour() || times.am || times.pm || times.nums.iter().any(|n| !date(n.n) && !n.common) || toks.iter().any(|t| t.is(Kind::Half) || t.is(Kind::Clock));
            times.day(at) && !hour
        })
    })
}

/// What the owner names in an answer that begins with a yes.
#[derive(Debug, Default)]
pub(super) struct Named {
    pub(super) moves: bool,
    /// Monday is 0.
    pub(super) days: Vec<u32>,
    /// In words, from two on.
    pub(super) nums: Vec<u32>,
}

/// What `text` names in each of the languages of its letters: those it is a yes in, else all
/// of them. In Latin letters only Vietnamese and `lang`: a short word there is another one in
/// the next language.
pub(super) fn named(text: &str, lang: Option<Lang>) -> Vec<Named> {
    let script = text.chars().find_map(script_of);
    let vietnamese = text.to_lowercase().chars().any(|c| matches!(c, 'đ' | 'ơ' | 'ư' | '\u{1EA0}'..='\u{1EF9}'));
    let of_it = |t: &&Tongue| Some(t.script) == script && (t.script != Script::Latin || (t.vietnamese() && vietnamese) || lang.is_some_and(|l| l.code() == t.code));
    let list: Vec<(bool, Named)> = TONGUES
        .iter()
        .filter(of_it)
        .map(|t| {
            let said = t.sentences(text);
            let toks = all(&said);
            let answers = |k: &Tok| k.is(Kind::Yes) || k.is(Kind::Ok) || k.is(Kind::Idiom);
            let plain = |k: &&&Tok| !answers(k) && !k.is(Kind::Light) && !k.is(Kind::No);
            let named = Named {
                moves: !said.iter().any(|s| s.has(Kind::No)) && toks.iter().filter(plain).any(|k| k.is(Kind::Move)),
                days: toks.iter().flat_map(|k| &k.kinds).filter_map(|k| if let Kind::Day(d) = k { Some(*d) } else { None }).collect(),
                nums: toks.iter().filter(plain).filter(|k| k.number.is_none()).filter_map(|k| k.value()).filter(|n| *n > 1).collect(),
            };
            (toks.first().is_some_and(|k| answers(k)), named)
        })
        .collect();
    let yes = list.iter().any(|(yes, _)| *yes);
    list.into_iter().filter(|(own, _)| *own || !yes).map(|(_, named)| named).collect()
}

/// `text` asks, in one of these languages.
pub(super) fn asks(text: &str) -> bool {
    tongues_of(text, None).iter().any(|t| t.asks(text))
}

/// A day or an hour in `text` is not that of `at`.
pub(super) fn names_beyond(text: &str, at: NaiveDateTime) -> bool {
    tongues_of(text, None).iter().any(|t| t.times(&t.sentences(text)).beyond(&[at]))
}

/// The hour of `at` is in `text`.
pub(super) fn names_hour(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    tongues_of(text, lang).iter().any(|t| t.times(&t.sentences(text)).hour(at))
}

/// `text` is the hour of `at` and nothing against it, in one of them: each of its words is known there.
pub(super) fn takes_hour(text: &str, at: NaiveDateTime) -> bool {
    let script = text.chars().find_map(script_of);
    let against = |k: &&Tok| k.kinds.iter().any(|k| matches!(k, Kind::No | Kind::Unsure | Kind::Hold | Kind::Open | Kind::Maybe | Kind::Wonders | Kind::Cancel | Kind::Move | Kind::Ask | Kind::Off | Kind::Moved));
    TONGUES.iter().filter(|t| Some(t.script) == script).any(|t| {
        let said = t.sentences(text);
        let (toks, times) = (all(&said), t.times(&said));
        !said.iter().any(|s| s.asks) && toks.iter().all(|k| k.known()) && toks.iter().any(|k| k.own) && !toks.iter().any(against) && times.hour(at) && !times.beyond(&[at])
    })
}

/// See [`super::hour_on_call`].
pub(super) fn hour_on_call(talk: &str, lines: &[&str], at: NaiveDateTime) -> Option<bool> {
    let list = tongues_of(talk, None);
    let read_out = |k: &Tok| k.value().is_some_and(|n| n < 10);
    let is_hour = |n: u32| n == at.hour() || n == h12(at);
    if list.is_empty() {
        // Too few of its words to tell which language it is: "saat yeddidə" is an hour all the same.
        let script = talk.chars().find_map(script_of);
        let beside = |t: &Tongue, line: &str| {
            let said = t.sentences(line);
            let toks = all(&said);
            toks.windows(2).any(|w| (w[0].is(Kind::Clock) && w[1].value().is_some_and(is_hour)) || (w[1].is(Kind::Clock) && w[0].value().is_some_and(is_hour)))
        };
        let named = TONGUES.iter().filter(|t| Some(t.script) == script && !t.shift).any(|t| lines.iter().any(|l| beside(t, l)));
        return named.then_some(true);
    }
    // An ending is written onto the hour in these: "दहाची" is ten's.
    let joined = |t: &Tongue| matches!(t.script, Script::Devanagari | Script::Bengali | Script::Gurmukhi | Script::Gujarati | Script::Odia | Script::Tamil | Script::Telugu | Script::Kannada | Script::Malayalam | Script::Sinhala | Script::Georgian) || matches!(t.code, "az" | "tr" | "hu" | "fi" | "et" | "kk" | "ky" | "mn");
    let with_ending = |t: &Tongue, k: &Tok| {
        let of_hour = |e: &Entry| matches!(e.kind, Kind::Num(n) if is_hour(n)) && e.tokens.len() == 1 && e.tokens[0].chars().count() > 1 && k.text.starts_with(e.tokens[0].as_str());
        joined(t) && k.value().is_none() && t.entries.values().flatten().any(of_hour)
    };
    Some({
        list.iter().any(|t| {
            lines.iter().any(|line| {
                let said = t.sentences(line);
                let toks = all(&said);
                let mut kept: Vec<&Tok> = Vec::new();
                let mut i = 0;
                while i < toks.len() {
                    let run = toks[i..].iter().take_while(|k| read_out(k)).count();
                    if run < 5 {
                        kept.extend(&toks[i..i + run.max(1)]);
                    }
                    i += run.max(1);
                }
                kept.iter().any(|k| with_ending(t, k)) || Times::of(t, &kept).hour(at)
            })
        })
    })
}

/// What they said to a question, for [`super::at_once`].
pub(super) struct Heard {
    pub(super) yes: bool,
    /// They say the hour, and mean it.
    pub(super) hour: bool,
    /// What is known against it.
    pub(super) against: Option<&'static str>,
    /// The rest of [`super`] reads the language as well.
    pub(super) core: bool,
}

/// The languages of the talk, and the one of `said` when it is written in other letters.
fn of_both(talk: &[Line], said: &str, lang: Option<Lang>) -> Vec<&'static Tongue> {
    let mut list = tongues_of(&text_of(talk), lang);
    for t in tongues_of(said, lang).into_iter().filter(|t| t.script != Script::Latin) {
        if !list.iter().any(|l| l.code == t.code) {
            list.push(t);
        }
    }
    list
}

/// `said`, right after `talk[i]`, which asked about `at`. None: in none of these languages.
pub(super) fn heard(talk: &[Line], i: usize, said: &str, at: NaiveDateTime, known: &[NaiveDateTime], to: To, lang: Option<Lang>) -> Option<Heard> {
    let list = of_both(talk, said, lang);
    let any = |f: &dyn Fn(&Tongue) -> bool| list.iter().any(|t| f(t));
    (!list.is_empty()).then(|| Heard {
        yes: any(&|t| t.begins(&t.sentences(said), to)),
        hour: any(&|t| t.says_hour(&t.sentences(said), at)),
        against: list.iter().find_map(|t| t.against(&talk[i].text, said, at, known, to)),
        core: list.iter().all(|t| t.is_read_by_core()),
    })
}

pub(super) fn still_stands(talk: &[Line], later: &[(&str, &str)], at: NaiveDateTime, known: &[NaiveDateTime], to: To, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().all(|t| t.stands(later, at, known, to))
}

/// The hour of `at` is in `text`, a part of `talk`.
pub(super) fn hour_in(talk: &[Line], text: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.times(&t.sentences(text)).hour(at))
}

/// `text`, which the AI says in `talk`, for the lists of [`super`]: without the words of a
/// language that those do not know.
pub(super) fn for_core(talk: &[Line], text: &str, lang: Option<Lang>) -> String {
    tongues_of(&text_of(talk), lang).first().map_or_else(|| text.to_string(), |t| t.beside(text))
}

pub(super) fn beyond_in(talk: &[Line], text: &str, known: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.times(&t.sentences(text)).beyond(known))
}

pub(super) fn asks_in(talk: &[Line], text: &str, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.sentences(text).iter().any(|s| s.asks))
}

/// `text` has a word for cancelling in it, whatever else.
pub(super) fn speaks_of_cancelling(talk: &[Line], text: &str, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.sentences(text).iter().any(|s| s.has(Kind::Cancel)))
}

pub(super) fn cancels_in(talk: &[Line], text: &str, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.sentences(text).iter().any(|s| s.has(Kind::Cancel) && !s.has(Kind::No)))
}

/// It takes somebody else's word, says the AI in `text`.
pub(super) fn takes_a_word(talk: &[Line], text: &str, lang: Option<Lang>) -> bool {
    tongues_of(&text_of(talk), lang).iter().any(|t| t.sentences(text).iter().any(|s| s.has(Kind::Boss)))
}

/// The AI goes on from `lines[0]`, which has the time, to say that somebody else has to
/// agree, and does not end on a question.
pub(super) fn left_to_others(talk: &[Line], lines: &[&str], lang: Option<Lang>) -> bool {
    let list = tongues_of(&text_of(talk), lang);
    list.iter().any(|t| !lines.last().is_some_and(|l| t.asks(l)) && lines.iter().skip(1).any(|l| t.sentences(l).iter().any(|s| s.has(Kind::Hold) || s.has(Kind::Open))))
}

/// "Minutes" in the languages of [`words`], as far as they do not begin alike.
const MINUTES: &[&str] = &[
    "minut", "minit", "menit", "mínút", "minuut", "мину", "мінут", "хвилин", "хвілін", "минут", "λεπτ", "perc", "dakika", "dəqiqə", "phút", "دقیق", "دقائق", "دقايق", "دقيق", "منٹ", "منټ", "منٽ", "דקות", "मिनट", "मिनिट", "मिनेट", "মিনিট", "ਮਿੰਟ", "મિનિટ", "ମିନିଟ", "நிமிட", "நிமிஷ", "నిమిష", "ನಿಮಿಷ", "മിനിറ്റ", "විනාඩි",
    "წუთ", "րոպե", "ደቂቃ", "นาที", "ນາທີ", "នាទី", "မိနစ်", "минӯт", "daqiqa",
];

/// `toks` without the numbers that count minutes: "five to ten minutes early".
fn but_minutes<'a>(t: &Tongue, toks: &[&'a Tok]) -> Vec<&'a Tok> {
    static FOLDED: LazyLock<Vec<String>> = LazyLock::new(|| MINUTES.iter().flat_map(|w| words_of(w, false)).map(|w| w.text).collect());
    let of_minutes: Vec<usize> = toks.iter().enumerate().filter(|(_, k)| FOLDED.iter().any(|m| k.text.split(' ').any(|w| w.starts_with(m.as_str())) || (t.unspaced() && k.text.contains(m.as_str())))).map(|(i, _)| i).collect();
    let counts = |i: usize| of_minutes.iter().any(|m| (i <= *m && m - i <= 4) || (i > *m && i - m <= 1));
    toks.iter().enumerate().filter(|(i, k)| !(counts(*i) && (k.value().is_some() || of_minutes.contains(i)) && !k.kinds.iter().any(|k| matches!(k, Kind::At(..))))).map(|(_, k)| *k).collect()
}

impl Tongue {
    /// The answer begins with a yes, once "oh", "well" and thanks are gone; to cancel there is
    /// nothing else in its clause, or they ask for it.
    fn begins(&self, list: &[Said], to: To) -> bool {
        let yes = |t: &Tok| [Kind::Yes, Kind::Ok, Kind::Idiom].iter().any(|k| t.is(*k));
        if to == To::Cancel && list.iter().any(|s| s.clauses.iter().any(|c| c.iter().any(|t| t.is(Kind::Cancel)) && self.unknown_in(&[], c) == 0)) {
            return true;
        }
        for s in list {
            for (n, c) in s.clauses.iter().enumerate() {
                match c.iter().find(|t| !t.is_light()) {
                    Some(t) if yes(t) || (to == To::Set && t.is(Kind::Come)) => {
                        let goes_on = s.clauses[n + 1..].iter().any(|c| self.unknown_in(&[], c) > 0);
                        return (!s.asks || goes_on) && (to != To::Cancel || self.unknown_in(&[], c) == 0);
                    }
                    None => {}
                    // One sound nobody listed: "aha, ja".
                    Some(t) if c.len() == 1 && !t.known() && !s.asks && s.clauses.len() > 1 => {}
                    Some(_) => return false,
                }
            }
        }
        false
    }

    /// They say the hour of `at` with little else in that breath, or there is a yes too.
    fn says_hour(&self, list: &[Said], at: NaiveDateTime) -> bool {
        let yes = || list.iter().filter(|s| !s.asks).any(|s| s.has(Kind::Yes) || s.has(Kind::Ok));
        list.iter().filter(|s| !s.asks).flat_map(|s| &s.clauses).any(|c| {
            let toks: Vec<&Tok> = c.iter().collect();
            Times::of(self, &but_minutes(self, &toks)).hour(at) && (self.unknown_in(&[], c) < 2 || yes())
        })
    }

    /// Something known in `said`, the answer to `ai`, is against `at`.
    fn against(&self, ai: &str, said: &str, at: NaiveDateTime, known: &[NaiveDateTime], to: To) -> Option<&'static str> {
        let list = self.sentences(said);
        let has = |kind: Kind| list.iter().any(|s| s.has(kind));
        let wrong = match to {
            To::Set => has(Kind::Cancel) || has(Kind::Move),
            To::Move => false,
            To::Cancel => has(Kind::Move),
        };
        // "I would like to ask something. Are you a real person?" is asked of us.
        let asks_us = |i: usize| list[i].has(Kind::Wonders) && !list[i].has(Kind::Boss) || i > 0 && !list[i].has(Kind::Boss) && !list[i].has(Kind::Small) && list[i].clauses.iter().flatten().filter(|t| t.is(Kind::Hold)).count() == 1 && (list[i].marked || list.get(i + 1).is_some_and(|s| s.marked));
        // "I'll wait for you to confirm it" leaves a cancellation as it is.
        let waits = |t: &&Tok| to == To::Cancel && t.text.contains("подт");
        // "And make sure that the old one is cancelled": of a move only the new time is asked.
        let of_old = |i: usize| to == To::Move && i > 0 && list[i].has(Kind::Cancel) && !self.times(std::slice::from_ref(&list[i])).hour(at);
        let held = (0..list.len()).any(|i| list[i].clauses.iter().flatten().filter(|t| t.is(Kind::Hold)).any(|t| !waits(&t)) && !asks_us(i) && !of_old(i));
        // "Thanks for now."
        let maybe = list.iter().enumerate().filter(|(i, _)| !of_old(*i)).flat_map(|(_, s)| &s.clauses).any(|c| c.iter().any(|t| t.is(Kind::Maybe)) && !c.iter().any(|t| t.is(Kind::Bye)));
        let first_of = |list: &[(bool, &'static str)]| list.iter().find(|(is, _)| *is).map(|(_, why)| *why);
        let found = first_of(&[(wrong, "another change"), (held, "somebody first"), (has(Kind::Open), "undecided"), (maybe, "maybe")]);
        if found.is_some() {
            return found;
        }
        // "I cannot make it" goes with cancelling, and "the old one is off then" with a move.
        let first = |s: &Said, kind: Kind| s.clauses.iter().flatten().next().is_some_and(|t| t.is(kind));
        let reason = |s: &Said| (to != To::Set || s.has(Kind::Small)) && !(to == To::Cancel && s.has(Kind::Cancel)) && !first(s, Kind::No) && s.clauses.iter().flatten().count() > 3;
        // "I cannot come. Please cancel it."
        let then_cancels = |i: usize| to == To::Cancel && !first(&list[i], Kind::No) && list[i].clauses.iter().flatten().count() > 2 && list[i + 1..].iter().any(|s| s.has(Kind::Cancel) && !s.has(Kind::No) && !s.asks);
        let no = list.iter().enumerate().any(|(i, s)| s.has(Kind::No) && (i == 0 || (!s.marked && !reason(s) && !then_cancels(i))));
        // "Or" leaves nothing open where they go on. "But something came up" says why it is to be
        // cancelled.
        const OR: &[&str] = &["of", "vagy", "oppure", "atau", "eller", "или", "або", "lub", "albo", "nebo", "alebo", "ose", "arba", "vai", "veya", "ή", "ან", "կամ", "או", "หรือ", "ຫຼືວ່າ"];
        let doubt = |s: &Said| s.clauses.iter().flatten().any(|t| t.is(Kind::Unsure) && !OR.contains(&t.text.as_str()));
        let unsure = list.iter().enumerate().any(|(i, s)| match (i, to) {
            _ if s.has(Kind::Wonders) => false,
            (0, _) => s.has(Kind::Unsure),
            (_, To::Set) => !s.marked && doubt(s) && !self.is_read_by_core(),
            _ => !s.marked && first(s, Kind::Unsure) && (to != To::Cancel || s.has(Kind::Cancel) || s.has(Kind::No)),
        });
        let firm = firm(&list);
        let numbers: Vec<u32> = all(&self.sentences(ai)).iter().filter_map(|t| t.number).collect();
        // "So Thursday at half past ten, yes?"
        let asks_other = list.iter().filter(|s| s.marked).any(|s| {
            let times = self.times(std::slice::from_ref(s));
            !times.days.is_empty() && times.any_hour() && times.beyond(known)
        });
        let mut times = Times::of(self, &but_minutes(self, &firm));
        // "Four loaves", as the AI had said itself.
        times.nums.retain(|n| n.clock || !numbers.contains(&n.n));
        let counted = list.iter().enumerate().filter(|(i, s)| *i == 0 || !(s.marked || reason(s))).flat_map(|(_, s)| s.clauses.iter().flatten());
        let unknown = counted.filter(|t| !t.known()).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
        let keeps = to == To::Cancel && {
            let (spaced, compact) = WORDS.no_wait.cut(&fold_spaced(&self.beside(said)), &fold_compact(&self.beside(said)));
            CANCEL_WORDS.not_off.is_in(&spaced, &compact)
        };
        if self.is_read_by_core() {
            return first_of(&[(unsure, "unsure"), (asks_other || times.beyond(known), "another time")]);
        }
        let own = self.beside(said);
        first_of(&[
            (no || WORDS.no.is_in(&fold_spaced(&unknown), &fold_compact(&unknown)), "no"),
            (unsure, "unsure"),
            (keeps, "keeps it"),
            (asks_other || times.beyond(known), "another time"),
            (puts_off(&stated(&own)) || about::still_to_see(&own) || about::needs_the_owner(&own), "later"),
        ])
    }

    /// `text` without what is of the language itself, for the lists of [`super`]: "ob" is
    /// "at" in Slovenian and "whether" in German. Whole where those know the language.
    fn beside(&self, text: &str) -> String {
        if !self.listed() || self.is_read_by_core() {
            return text.to_string();
        }
        all(&self.sentences(text)).iter().filter(|t| !t.own).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// The last question of `ai` is whether to look something up or pass it on, or what it
    /// costs.
    fn of_another_matter(&self, ai: &str) -> bool {
        split_sentences(ai).last().is_some_and(|(q, _)| {
            let own = self.beside(q);
            (has(&ASKED.aside, &own) || looks_up(&own)) && !looks_and_asks(q)
        })
    }

    fn times(&self, said: &[Said]) -> Times {
        Times::of(self, &all(said))
    }

    /// `ai` ends on a question.
    fn asks(&self, ai: &str) -> bool {
        self.sentences(ai).last().is_some_and(|s| s.asks) || lines_of(ai).last().is_some_and(|s| invites(s))
    }

    /// The same, or it asks about `at` and goes on to something that leaves nothing open.
    fn puts(&self, ai: &str, at: NaiveDateTime) -> bool {
        let said = self.sentences(ai);
        let asked = said.iter().rposition(|s| s.asks && self.times(std::slice::from_ref(s)).hour(at));
        self.asks(ai) || asked.is_some_and(|n| !said[n + 1..].iter().any(|s| s.has(Kind::Hold) || s.has(Kind::Open)))
    }

    /// Asked about `at` before, or offered it just now, they say the day and the hour of it
    /// themselves, and nothing against it.
    fn restated(&self, talk: &[Line], at: NaiveDateTime, known: &[NaiveDateTime], lang: Option<Lang>) -> bool {
        let Some(i) = talk.iter().rposition(|l| l.caller && self.times(&self.sentences(&l.text)).names(at, known)) else {
            return false;
        };
        let (ai, turn) = (ai_before(talk, i), talk[i].text.as_str());
        let offered = || self.times(&self.sentences(ai)).hour(at);
        let said = self.sentences(turn);
        let has = |kind: Kind| said.iter().any(|s| s.has(kind));
        // Asked back, or put off when they were asked before.
        let asks = said.iter().any(|s| s.asks && self.times(std::slice::from_ref(s)).hour(at));
        let put_off = || talk[..i].iter().enumerate().any(|(n, l)| l.caller && names_the_hour(ai_before(talk, n), at, lang) && (self.holds("", &l.text, at) || leaves_open(&self.beside(&l.text))));
        let against = asks || put_off() || [Kind::Hold, Kind::Open, Kind::Cancel, Kind::Move].into_iter().any(has) || firm(&said).iter().any(|k| k.is(Kind::No) || k.is(Kind::Unsure));
        let a = self.reads(ai, turn, at);
        (asked_before(talk, i, at, false, lang) || offered()) && !against && !a.stray && !a.with_it && !a.busy && !a.asks_first && !puts_off(turn) && !about::still_to_see(turn) && !leaves_open(&self.beside(turn)) && self.stands(&after(talk, i), at, known, To::Set)
    }

    fn set_agreed(&self, talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, known: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
        // The last question with an hour in it is the one that counts.
        let Some((i, question)) = talk.iter().enumerate().rev().filter(|(_, l)| !l.caller && self.puts(&l.text, at)).map(|(i, l)| (i, self.sentences(&l.text))).find(|(_, said)| self.times(said).any_hour() || known.iter().any(|k| self.times(said).hour(*k))) else {
            return false;
        };
        let Some((first, later)) = replies(talk, i) else {
            return false;
        };
        // The question itself, where it has the hour: "eleven does not work, would twelve do?"
        let times = question.iter().rfind(|s| s.asks && self.times(std::slice::from_ref(s)).hour(at)).map_or_else(|| self.times(&question), |s| self.times(std::slice::from_ref(s)));
        let whole = self.times(&question);
        if times.beyond(known) || !times.hour(at) || self.of_another_matter(&talk[i].text) {
            return false;
        }
        // It is to be cancelled, or it was: no question about setting one. An old one is
        // cancelled with a move.
        if from.is_none() && question.iter().any(|s| s.has(Kind::Cancel)) {
            return false;
        }
        let other = |k: &NaiveDateTime| *k != at && Some(*k) != from && times.hour(*k) && (times.day(*k) || !times.day(at)) && (k.time() != at.time() || times.day(*k));
        let several = known.iter().any(other);
        // Of several the caller may give the day that the question leaves to them.
        // "Tomorrow at half past ten?" names no day by its name or date.
        if !several && !whole.day(at) && !whole.no_day(at) {
            return false;
        }
        // Which of theirs is to move has to be in the question.
        if from.is_some_and(|from| theirs.iter().any(|t| *t != from) && !times.names(from, known)) {
            return false;
        }
        let to = if from.is_some() { To::Move } else { To::Set };
        let again = asked_before(talk, i, at, false, lang);
        self.answers(&talk[i].text, &first, at, known, to, several, again, lang) && self.stands(&later, at, known, to)
    }

    /// `turn`, said after `ai`: they ask or look at something first. Not when it answers
    /// a question about something else.
    fn holds(&self, ai: &str, turn: &str, at: NaiveDateTime) -> bool {
        let of_else = self.asks(ai) && !self.times(&self.sentences(ai)).hour(at);
        let said = self.sentences(turn);
        said.iter().any(|s| s.has(Kind::Open)) || (!of_else && (about::still_to_see(turn) || said.iter().any(|s| s.has(Kind::Hold))))
    }

    fn unsettles(&self, ai: &str, turn: &str, at: NaiveDateTime) -> bool {
        let of_else = self.asks(ai) && !self.times(&self.sentences(ai)).hour(at);
        let said = self.sentences(turn);
        said.iter().any(|s| s.has(Kind::Open)) || !of_else && said.iter().any(|s| s.has(Kind::Hold) || (!self.is_read_by_core() && s.has(Kind::Cancel) && !s.has(Kind::No)))
    }

    /// Which words of `said`, the answer to `ai`, nobody listed. A long one of the question
    /// is known whatever its ending, and so is everyday English in a language it is mixed
    /// into.
    fn unknown_in(&self, asked: &[String], clause: &[Tok]) -> usize {
        let echoes = |t: &Tok| {
            let long = |w: &str| w.chars().count() > 4;
            asked.iter().any(|a| *a == t.text || (long(a) && long(&t.text) && a.chars().zip(t.text.chars()).take_while(|(a, b)| a == b).count() * 4 >= a.chars().count().max(t.text.chars().count()) * 3))
        };
        let mixes = self.listed() && (self.script != Script::Latin || matches!(self.code, "hi-latn" | "fil" | "ceb" | "ms"));
        let english = |t: &Tok| mixes && t.text.is_ascii() && KNOWN.contains(&t.text);
        // Without spaces what nobody listed is in one piece.
        let words = |t: &Tok| if self.unspaced() { t.text.chars().count().div_ceil(8) } else { 1 };
        clause.iter().filter(|t| !(t.known() || echoes(t) || english(t))).map(words).sum()
    }

    /// How the answer `said` to `ai`, which asked about `at`, is made up.
    fn reads(&self, ai: &str, said: &str, at: NaiveDateTime) -> Answer {
        let asked: Vec<String> = all(&self.sentences(ai)).iter().map(|t| t.text.clone()).collect();
        let mut out = Answer::default();
        for s in &self.sentences(said) {
            let before = out.begun();
            if s.asks {
                if before {
                    // «ใช่ค่ะ ตกลง?»: Thai has no comma, that asks back.
                    out.asks_first |= self.script == Script::Thai && all(std::slice::from_ref(s)).iter().all(|t| t.is(Kind::Yes) || t.is(Kind::Ok));
                    continue;
                }
                // "Yes, could you send me the address?": a yes, and something to go with it.
                let unknown = |c: &Vec<Tok>| self.unknown_in(&asked, c);
                let yes = |c: &Vec<Tok>| c.iter().find(|t| !t.is_light()).is_some_and(|t| t.is(Kind::Yes) || t.is(Kind::Ok)) && unknown(c) == 0;
                let [first, more @ ..] = &s.clauses[..] else { continue };
                let small = more.iter().any(|c| c.iter().any(|t| t.is(Kind::Small)));
                let left: usize = more.iter().map(unknown).sum();
                if !out.stray && yes(first) && (small || left > 0) {
                    (out.strong, out.clean, out.then_asks) = (true, true, true);
                    out.own |= first.iter().any(|t| t.own);
                    continue;
                }
                // "Thursday at half past eleven? That will do": the time, no question of theirs.
                out.asks_first |= left + unknown(first) > 0 || !self.times(std::slice::from_ref(s)).hour(at);
                continue;
            }
            let (mut answers, mut odd) = (false, false);
            for c in &s.clauses {
                let unknown = self.unknown_in(&asked, c);
                // One word nobody listed says little: "ten is grand". In a language nobody
                // listed it may be the "not".
                let heavy = unknown > usize::from(self.listed());
                out.a_word |= !before && unknown > 0;
                // "Thank you for your help."
                let has = |kind: Kind| c.iter().any(|t| t.is(kind));
                let polite = (unknown <= 2 && has(Kind::Bye)) || (unknown <= 1 && has(Kind::Small));
                // "Yes, cancel it then", and a word or two nobody listed.
                let takes_off = !heavy && has(Kind::Cancel);
                // "Thursday at two I have…": something else is on then.
                out.busy |= !before && heavy && !polite && c.iter().any(|t| t.of_time());
                let first = c.iter().find(|t| !t.is_light());
                let here = Times::of(self, &c.iter().collect::<Vec<_>>());
                let own = c.iter().any(|t| t.own);
                if first.is_some_and(|t| t.is(Kind::Yes)) && !out.stray {
                    (out.strong, out.clean, answers) = (true, out.clean || !heavy, true);
                    odd |= heavy && !polite && !takes_off;
                } else if !heavy && c.iter().any(|t| t.is(Kind::Ok) || t.is(Kind::Yes) || t.is(Kind::Idiom)) && !out.stray {
                    (out.weak, answers) = (true, true);
                } else if !heavy && here.hour(at) && !out.stray {
                    (out.echo, answers) = (true, true);
                } else if !heavy && has(Kind::Come) && !out.stray {
                    (out.comes, answers) = (true, true);
                } else if heavy && !polite {
                    odd |= !(takes_off && out.begun());
                    out.stray |= !out.begun();
                }
                out.comes |= !heavy && has(Kind::Come) && !out.stray;
                out.commands |= unknown == 0 && (has(Kind::Cancel) || has(Kind::Move));
                out.own |= own;
                out.asks_off |= c.iter().any(|t| t.is(Kind::Cancel)) && (unknown == 0 || out.strong);
            }
            // What they go on to in another sentence is another matter: the model has to
            // have heard that they agreed.
            out.with_it |= answers && odd && !before;
        }
        out
    }

    fn off_agreed(&self, talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
        let cancels = |s: &Said, text: &str| s.has(Kind::Cancel) || wants_cancel(text);
        let Some((i, question)) = talk.iter().enumerate().rev().filter(|(_, l)| !l.caller).map(|(i, l)| (i, self.sentences(&l.text))).find(|(i, said)| said.iter().any(|s| s.asks && cancels(s, &talk[*i].text))) else {
            return false;
        };
        let Some((first, later)) = replies(talk, i) else {
            return false;
        };
        // The question itself; what comes after it leaves nothing open.
        let n = question.iter().rposition(|s| s.asks && cancels(s, &talk[i].text)).unwrap_or_default();
        let last = !question[n].has(Kind::No) && !question[n].has(Kind::Move) && !question[n + 1..].iter().any(|s| s.has(Kind::Hold) || s.has(Kind::Move));
        let raised = talk[..=i + 1].iter().any(|l| l.caller && (wants_cancel(&l.text) || self.sentences(&l.text).iter().any(|s| s.has(Kind::Cancel) && !s.has(Kind::No))));
        last && raised && !self.of_another_matter(&talk[i].text) && self.times(&question).names(at, &[at]) && self.answers(&talk[i].text, &first, at, &[at], To::Cancel, false, asked_before(talk, i, at, true, lang), lang) && self.stands(&later, at, &[at], To::Cancel)
    }

    /// `said`, right after `ai` had asked about `at`, is a yes to that. `several`: other
    /// times were in the question, so they have to say which. `again`: they were asked about
    /// it before.
    #[allow(clippy::too_many_arguments)]
    fn answers(&self, ai: &str, said: &str, at: NaiveDateTime, known: &[NaiveDateTime], to: To, several: bool, again: bool, lang: Option<Lang>) -> bool {
        let list = self.sentences(said);
        let toks = all(&list);
        let has = |kind: Kind| toks.iter().any(|t| t.is(kind));
        let wrong = match to {
            To::Set => has(Kind::Cancel) || has(Kind::Move),
            To::Move => false,
            To::Cancel => has(Kind::Move),
        };
        let times = Times::of(self, &toks);
        // "Yes. I cannot make it" goes with cancelling, and "send me a message so that I do not
        // forget" with anything.
        let reason = |s: &Said| (to == To::Cancel || s.has(Kind::Small)) && !s.has(Kind::Cancel) && s.clauses.iter().flatten().next().is_some_and(|t| !t.is(Kind::No)) && s.clauses.iter().flatten().count() > 3;
        let no = list.iter().enumerate().any(|(i, s)| s.has(Kind::No) && !(i > 0 && reason(s))) && firm(&list).iter().any(|t| t.is(Kind::No));
        let keeps = to == To::Cancel && CANCEL_WORDS.not_off.is_in(&fold_spaced(said), &fold_compact(said));
        let firm = firm(&list);
        let against = |kind: Kind| firm.iter().any(|t| t.is(kind));
        // "Yes. I would be grateful if you could confirm that it is cancelled."
        let unsure = if to == To::Set { against(Kind::Unsure) } else { list.iter().enumerate().any(|(i, s)| if i == 0 { s.has(Kind::Unsure) } else { !s.marked && s.clauses.iter().flatten().next().is_some_and(|t| t.is(Kind::Unsure)) }) };
        if no || unsure || has(Kind::Hold) || has(Kind::Open) || has(Kind::Maybe) || wrong || keeps || times.beyond(known) || puts_off(&stated(said)) || about::still_to_see(said) || leaves_open(&self.beside(said)) {
            return false;
        }
        let unknown = firm.iter().filter(|t| !t.known()).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
        if WORDS.no.is_in(&fold_spaced(&unknown), &fold_compact(&unknown)) {
            return false;
        }
        let says_time = if several { times.names(at, known) || (times.days.is_empty() && times.hour(at) && known.iter().all(|k| *k == at || !times.hour(*k))) } else { times.hour(at) };
        let a = self.reads(ai, said, at);
        if a.asks_first || a.busy || (several && !says_time) {
            return false;
        }
        let restated = says_time || has(Kind::Move);
        // With something nobody listed in one breath with it a yes is none yet: "yes, I will
        // talk to my wife". The second time it is, for a new time; to move or to cancel they have to
        // ask for just that.
        let enough = match to {
            To::Set => a.strong || a.weak,
            To::Move | To::Cancel => a.commands,
        };
        if a.with_it && !(again && enough) {
            return false;
        }
        match to {
            To::Set => (a.own && (a.strong || a.weak || a.comes)) || a.echo || (self.listed() && !a.stray && !a.a_word && agrees(&[said], at, &[], true, lang)),
            // "And cancel the old one": with the new time said again that is what is meant.
            To::Move if has(Kind::Cancel) && !says_time && !(a.strong && a.clean) => false,
            To::Move => (a.strong && (a.clean || restated)) || a.weak || (a.echo && has(Kind::Move)) || (self.listed() && agrees(&[said], at, &[], true, lang)),
            To::Cancel => (a.strong && (a.clean || a.asks_off)) || a.weak || (a.asks_off && !a.stray) || agrees_off(said, at, lang) == Some(true),
        }
    }
    /// Nothing they said after that takes it back.
    fn stands(&self, later: &[(&str, &str)], at: NaiveDateTime, known: &[NaiveDateTime], to: To) -> bool {
        later.iter().all(|(ai, turn)| {
            let said = self.sentences(turn);
            let has = |kind: Kind| said.iter().any(|s| s.has(kind));
            let of_else = to == To::Set && self.asks(ai) && !self.times(&self.sentences(ai)).hour(at);
            let undone = match to {
                To::Set => has(Kind::Cancel) || has(Kind::Move),
                To::Move => has(Kind::Cancel) && !self.times(&said).hour(at),
                To::Cancel => has(Kind::Move),
            };
            !(undone || self.holds(ai, turn, at) || has(Kind::Unsure) || (has(Kind::No) && !of_else) || self.times(&said).beyond(known) || puts_off(turn))
        })
    }
}
