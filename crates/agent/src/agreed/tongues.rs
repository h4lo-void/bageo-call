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
//! mumble is asked about again. To cancel or to move takes more than to set.

use unicode_normalization::UnicodeNormalization;

use super::*;

#[cfg(test)]
mod tests;
mod words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It has a no in it and is a yes.
    Idiom,
    Yes,
    Ok,
    No,
    Unsure,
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
            let of_time = |k: Kind| !matches!(k, Kind::No | Kind::Yes | Kind::Unsure | Kind::Ask);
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
        let mut out = Vec::new();
        let mut i = 0;
        while i < said.len() {
            let text = said[i].text.clone();
            if let Some((found, n)) = self.at_start(&said[i..]) {
                let text = said[i..i + n].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                out.push(Tok { text, own: found.iter().any(|e| e.own), kinds: found.iter().map(|e| e.kind).collect(), number: None });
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
        split_sentences(text)
            .into_iter()
            .filter_map(|(text, marked)| {
                let clauses: Vec<Vec<Tok>> = text.split(CLAUSE_ENDS).map(|c| self.tag(c)).filter(|c| !c.is_empty()).collect();
                let all: Vec<&Tok> = clauses.iter().flatten().collect();
                let particle = all.iter().rev().take(2).chain(all.first()).any(|t| t.is(Kind::Ask) && !t.is(Kind::Light));
                (!all.is_empty()).then(|| Said { asks: marked || particle, clauses })
            })
            .collect()
    }

    fn says_done(&self, text: &str, what: Kind) -> bool {
        split_sentences(text).into_iter().filter(|(_, asks)| !asks).any(|(s, _)| {
            let said = words_of(s, self.vietnamese());
            let toks = self.tag(s);
            // "It is not cancelled yet."
            if toks.iter().any(|t| t.is(Kind::No)) {
                return false;
            }
            let glued: String = said.iter().map(|w| w.text.as_str()).collect();
            self.done.iter().filter(|e| e.kind == what).any(|e| if self.unspaced() { glued.contains(&e.tokens[0]) } else { (0..said.len()).any(|i| e.is_at(&said[i].text, &said[i..])) })
        })
    }
}

const CLAUSE_ENDS: [char; 19] = [',', '،', '、', '，', '፣', '፤', '၊', '՝', '—', '–', '(', ')', '"', '«', '»', '“', '”', '؛', '|'];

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
        self.is(Kind::Light) && !self.is(Kind::Yes) && !self.is(Kind::Ok)
    }
}

#[derive(Debug)]
struct Said {
    asks: bool,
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
        for (i, tok) in toks.iter().enumerate() {
            let (before, after) = (i.checked_sub(1), Some(i + 1));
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
            let minutes = [i + 1, i + 2].into_iter().take(if is(after, Kind::Clock) { 2 } else { 1 }).find_map(|i| toks.get(i).and_then(|t| t.value())).filter(|m| *m < 60 && m.is_multiple_of(5) && *m > 0);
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
            if !num.clock && (!num.digits || !(2..=31).contains(&num.n)) {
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

/// What a yes is to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum To {
    Set,
    Move,
    Cancel,
}

/// Everyday English that is a word in one of the others as well: "ten" is "this" in
/// Polish, "come" "how" in Italian, "hi" "only" in Hindi. And the Spanish days and hours
/// that Filipino has.
const ENGLISH_TOO: &str = "about also am an any are as ask away back bad be been before best bit but bye call calls came can care come comes day days did die done down even ever fine for from get give go goes going gone got had has have he hello her here hi high him his hope hour hours how if \
    in into is it its job just kind know last late left let like line little long look looks lot made main make man many may me men mind more most much must name near need never next no none not now of off old on once one only open or other our out over own part pay per place plan ran rest \
    round run said sale same sat saw say see seen she shop side sit so some son soon spa start stay still stop such sun sure take tell ten than that the their them then there they thing think this time times to today told too top two under until up upon us use used very via visit wait want war was \
    way we week well went were west what when where which who why will wish with word work would yet you your hair cut haircut pass message phone moment person problem super yes yeah okay ok perfect great thank thanks sir madam mister mr mrs ms dr sam alex \
    lunes martes miercoles jueves viernes sabado domingo enero para una uno dos tres cuatro cinco seis siete ocho nueve diez once doce media cuarto menos hora";

/// The language or languages `text` fits best; none: one the rest of [`super`] reads.
/// `lang` is only what the call is held in as far as that is known.
fn tongues_of(text: &str, lang: Option<Lang>) -> Vec<&'static Tongue> {
    static KNOWN: LazyLock<std::collections::HashSet<String>> = LazyLock::new(|| {
        let mut known = CANCEL_WORDS.known.clone();
        known.extend(words(&[YES, NO, LATER, WAIT, BUT, CANCEL, SETS, RIGHT]));
        known.extend(ENGLISH_TOO.split_whitespace().map(str::to_string));
        // Filipino and Hindi have "confirm" and "January" too.
        known.extend(words::ENGLISH.split(|c: char| !c.is_ascii_alphabetic()).map(str::to_string));
        known
    });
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
        own.len() * 2 + usize::from(lang.is_some_and(|l| l.code() == t.code))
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
fn text_of(talk: &[Line]) -> String {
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
    list.iter().any(|t| t.set_agreed(talk, at, from, &known, theirs, lang))
}

/// [`super::cancel_agreed`] in other languages.
pub(super) fn cancel_agreed(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let list = tongues_of(&text_of(talk), lang);
    list.iter().any(|t| t.off_agreed(talk, at, lang))
}

/// See [`super::objects_elsewhere`].
pub(super) fn objects(talk: &[Line], at: NaiveDateTime, known: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let known: Vec<NaiveDateTime> = std::iter::once(at).chain(known.iter().copied()).collect();
    tongues_of(&text_of(talk), lang).iter().filter(|t| !t.is_read_by_core()).any(|t| {
        let asked = talk.iter().rposition(|l| !l.caller && t.asks(&l.text) && t.times(&t.sentences(&l.text)).hour(at));
        asked.and_then(|i| talk.get(i + 1)).is_some_and(|l| {
            let said = t.sentences(&l.text);
            all(&said).iter().any(|t| t.own && (t.is(Kind::No) || t.is(Kind::Unsure))) || t.times(&said).beyond(&known)
        })
    })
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

/// The hour of `at` is in `text`.
pub(super) fn names_hour(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    tongues_of(text, lang).iter().any(|t| t.times(&t.sentences(text)).hour(at))
}

impl Tongue {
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

    fn set_agreed(&self, talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, known: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
        // The last question with an hour in it is the one that counts.
        let Some((i, question)) = talk.iter().enumerate().rev().filter(|(_, l)| !l.caller && self.asks(&l.text)).map(|(i, l)| (i, self.sentences(&l.text))).find(|(_, said)| self.times(said).any_hour() || known.iter().any(|k| self.times(said).hour(*k))) else {
            return false;
        };
        let Some((first, later)) = replies(talk, i) else {
            return false;
        };
        let times = self.times(&question);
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
        if !several && !times.day(at) {
            return false;
        }
        // Which of theirs is to move has to be in the question.
        if from.is_some_and(|from| theirs.iter().any(|t| *t != from) && !times.names(from, known)) {
            return false;
        }
        let to = if from.is_some() { To::Move } else { To::Set };
        self.answers(&talk[i].text, first, at, known, to, several, lang) && self.stands(&later, at, known, to)
    }

    fn off_agreed(&self, talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
        let cancels = |s: &Said, text: &str| s.has(Kind::Cancel) || wants_cancel(text);
        let Some((i, question)) = talk.iter().enumerate().rev().filter(|(_, l)| !l.caller).map(|(i, l)| (i, self.sentences(&l.text))).find(|(i, said)| said.iter().any(|s| s.asks && cancels(s, &talk[*i].text))) else {
            return false;
        };
        let Some((first, later)) = replies(talk, i) else {
            return false;
        };
        let last = question.last().is_some_and(|s| cancels(s, &talk[i].text) && !s.has(Kind::No) && !s.has(Kind::Move));
        let raised = talk[..=i + 1].iter().any(|l| l.caller && (wants_cancel(&l.text) || self.sentences(&l.text).iter().any(|s| s.has(Kind::Cancel) && !s.has(Kind::No))));
        last && raised && !self.of_another_matter(&talk[i].text) && self.asks(&talk[i].text) && self.times(&question).names(at, &[at]) && self.answers(&talk[i].text, first, at, &[at], To::Cancel, false, lang) && self.stands(&later, at, &[at], To::Cancel)
    }

    /// `said`, right after `ai` had asked about `at`, is a yes to that. `several`: other
    /// times were in the question, so they have to say which.
    #[allow(clippy::too_many_arguments)]
    fn answers(&self, ai: &str, said: &str, at: NaiveDateTime, known: &[NaiveDateTime], to: To, several: bool, lang: Option<Lang>) -> bool {
        let list = self.sentences(said);
        let toks = all(&list);
        let has = |kind: Kind| toks.iter().any(|t| t.is(kind));
        let wrong = match to {
            To::Set => has(Kind::Cancel) || has(Kind::Move),
            To::Move => false,
            To::Cancel => has(Kind::Move),
        };
        let times = Times::of(self, &toks);
        let keeps = to == To::Cancel && CANCEL_WORDS.not_off.is_in(&fold_spaced(said), &fold_compact(said));
        if has(Kind::No) || has(Kind::Unsure) || wrong || keeps || times.beyond(known) || puts_off(said) || about::still_to_see(said) || leaves_open(&self.beside(said)) {
            return false;
        }
        let unknown = toks.iter().filter(|t| !t.known()).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
        if WORDS.no.is_in(&fold_spaced(&unknown), &fold_compact(&unknown)) {
            return false;
        }
        let asked: Vec<String> = all(&self.sentences(ai)).iter().map(|t| t.text.clone()).collect();
        // The same word, whatever its ending.
        let echoes = |t: &Tok| {
            let long = |w: &str| w.chars().count() > 4;
            asked.iter().any(|a| *a == t.text || (long(a) && long(&t.text) && a.chars().zip(t.text.chars()).take_while(|(a, b)| a == b).count() * 4 >= a.chars().count().max(t.text.chars().count()) * 3))
        };
        let known_word = |t: &Tok| t.known() || echoes(t);
        let own = toks.iter().any(|t| t.own);
        let says_time = if several { times.names(at, known) || (times.days.is_empty() && times.hour(at) && known.iter().all(|k| *k == at || !times.hour(*k))) } else { times.hour(at) };
        let (mut strong, mut clean, mut weak, mut echo, mut asks_off, mut stray) = (false, false, false, false, false, false);
        for s in &list {
            if s.asks {
                if !(strong || weak || echo || asks_off) || (to == To::Cancel && s.has(Kind::Cancel) && !asks_off) {
                    return false;
                }
                continue;
            }
            for c in &s.clauses {
                let unknown = c.iter().filter(|t| !known_word(t)).count();
                // "Thursday at two I have…": something else is on then.
                if unknown > 1 && c.iter().any(|t| t.of_time()) {
                    return false;
                }
                let first = c.iter().find(|t| !t.is_light());
                let here = Times::of(self, &c.iter().collect::<Vec<_>>());
                if first.is_some_and(|t| t.is(Kind::Yes)) && !stray {
                    (strong, clean) = (true, clean || unknown == 0);
                } else if unknown == 0 && c.iter().any(|t| t.is(Kind::Ok) || t.is(Kind::Yes) || t.is(Kind::Idiom)) && !stray {
                    weak = true;
                } else if unknown == 0 && here.hour(at) && !stray {
                    echo = true;
                } else if unknown > 0 && !(strong || weak || echo) {
                    stray = true;
                }
                asks_off |= c.iter().any(|t| t.is(Kind::Cancel)) && (unknown == 0 || strong);
            }
        }
        match to {
            _ if several && !says_time => false,
            To::Set => (own && (strong || weak)) || echo || (self.listed() && !stray && agrees(&[said], at, &[], true, lang)),
            // "And cancel the old one": with the new time said again that is what is meant.
            To::Move if has(Kind::Cancel) && !says_time => false,
            To::Move => {
                let restated = says_time || has(Kind::Move);
                (strong && (clean || restated)) || (weak && restated) || (echo && has(Kind::Move)) || (self.listed() && agrees(&[said], at, &[], true, lang))
            }
            To::Cancel => (strong && (clean || asks_off)) || (asks_off && !stray) || agrees_off(said, at, lang) == Some(true),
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
            !(undone || has(Kind::Unsure) || (has(Kind::No) && !of_else) || self.times(&said).beyond(known) || puts_off(turn))
        })
    }
}
