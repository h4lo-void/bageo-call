// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the other side really heard of the AI. Its voice is sometimes stopped
//! mid-reply: the caller talks over it, the call ends while it speaks, or our
//! own farewell is dropped while a sales call is kept talking. The model's
//! speech-to-text of its own voice comes in ahead of the audio, so the whole
//! reply is already written down by then; the record keeps only what played.
//!
//! Where the words are cut is worked out by time: the share of the reply's
//! audio that reached the phone is the share of its words kept, each letter as
//! written (a grapheme cluster: a letter with its vowel signs, tone marks and
//! the like) counted by how long it takes to say, in beats of about a syllable
//! (see [`beats`]), with a pause at a comma or a full stop. It is an estimate:
//! a stretch said faster or slower than the rest moves the cut by a word or
//! two, and words the speech-to-text never sent for the dropped audio make it
//! fall a little early.
//!
//! The cut never falls inside a letter as written, so neither part starts with
//! a lone mark. Where words have spaces it falls between whole words; Chinese,
//! Japanese, Thai, Lao, Khmer and Burmese, written without them, are cut
//! between letters, never after one that goes with the next (a Thai vowel
//! written before its consonant, a sign that stacks the next consonant under
//! it).
//!
//! The words that did not play are kept apart from the transcript, so nothing
//! that reads it (the summary, the sales check, notifications) takes them as
//! said; only the console shows them, greyed, after the words heard.

use unicode_segmentation::UnicodeSegmentation;

/// Ends the AI's words where its voice was cut off: "…" for every reader, and
/// an invisible word joiner that marks the line the words not heard go with
/// ([`unheard_for`]).
pub const CUT_MARK: &str = "…\u{2060}";

/// Less unheard audio than this: the reply counts as heard.
const MIN_UNHEARD_MS: u64 = 300;

/// The AI's label in the transcript the session writes.
const AI_LABEL: &str = "接聽：";

/// One reply of the AI's, from its first audio to the next reply's.
#[derive(Debug, Default)]
pub struct TurnHeard {
    /// The player's running count of audio handed to it when this reply began.
    sent_from: u64,
    /// This reply's audio as the model made it (bytes at 24 kHz), played or not.
    made_24k: u64,
    /// Where this reply's words start in the transcript.
    mark: Option<usize>,
    /// How much of it played before it was cut (ms); None: not cut.
    heard_ms: Option<u64>,
}

impl TurnHeard {
    /// A new reply starts; `sent_total` is the player's running count.
    pub fn begin(&mut self, sent_total: u64) {
        *self = Self { sent_from: sent_total, ..Self::default() };
    }

    /// Model audio of this reply came (`bytes` at 24 kHz), played or not.
    pub fn model_audio(&mut self, bytes: u64) {
        self.made_24k = self.made_24k.saturating_add(bytes);
    }

    /// This reply's first words were written at `at` in the transcript.
    pub fn words_at(&mut self, at: usize) {
        if self.mark.is_none() {
            self.mark = Some(at);
        }
    }

    /// Its voice stops here: `sent_total` is the player's running count, and
    /// `unplayed` how much of what was handed over will not play (bytes at
    /// `phone_sr`). The first cut of a reply counts. False: nothing to cut.
    pub fn cut(&mut self, sent_total: u64, unplayed: u64, phone_sr: u32) -> bool {
        if self.heard_ms.is_some() || self.made_24k == 0 {
            return false;
        }
        let sent = sent_total.saturating_sub(self.sent_from);
        let heard = sent.saturating_sub(unplayed.min(sent));
        self.heard_ms = Some(heard.saturating_mul(1000) / (u64::from(phone_sr.max(8_000)) * 2));
        true
    }

    /// Where this reply's words start in the transcript.
    pub fn mark(&self) -> Option<usize> {
        self.mark
    }

    /// The reply was cut with less than `ms` of it heard: true, and it is
    /// forgotten (its words are to be taken out whole).
    pub fn hardly_heard(&mut self, ms: u64) -> bool {
        let hardly = self.heard_ms.is_some_and(|heard| heard < ms);
        if hardly {
            *self = Self::default();
        }
        hardly
    }

    /// The share of this reply heard, when it was cut with more than a moment of it left.
    pub fn share(&self) -> Option<f64> {
        let (heard, made) = (self.heard_ms?, self.made_24k / 48);
        (made > heard.saturating_add(MIN_UNHEARD_MS)).then(|| heard as f64 / made as f64)
    }

    /// The reply was cut: where its words start and the share of them heard,
    /// once (None: not cut, no words, or only a moment of it unheard).
    pub fn take(&mut self) -> Option<(usize, f64)> {
        let heard = self.heard_ms.take()?;
        let made = self.made_24k / 48;
        let mark = self.mark?;
        if made <= heard.saturating_add(MIN_UNHEARD_MS) {
            return None;
        }
        Some((mark, heard as f64 / made as f64))
    }
}

/// Audio of `b64` (standard base64) in bytes, without decoding it.
pub fn b64_len(b64: &str) -> u64 {
    let s = b64.trim_end();
    let pad = s.bytes().rev().take_while(|&b| b == b'=').count() as u64;
    (s.len() as u64 / 4 * 3).saturating_sub(pad)
}

/// Written without spaces between words: cut between any two letters.
fn joined_script(c: char) -> bool {
    matches!(c,
        '\u{0e00}'..='\u{0eff}' // Thai, Lao
        | '\u{1000}'..='\u{109f}' // Myanmar
        | '\u{1780}'..='\u{17ff}' // Khmer
        | '\u{19e0}'..='\u{19ff}'
        | '\u{3040}'..='\u{30ff}' // kana
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{a9e0}'..='\u{a9ff}' // Myanmar extended
        | '\u{aa60}'..='\u{aa7f}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff66}'..='\u{ff9f}') // half-width katakana
}

/// The letter a grapheme cluster is written on (its first character).
fn base(g: &str) -> char {
    g.chars().next().unwrap_or(' ')
}

/// About how long `g`, a letter as written, takes to say, in beats of about a
/// syllable: a Han or kana character, or a Hangul or Ethiopic syllable, one;
/// a digit, or a letter of an Indic script, Sinhala, Tibetan, Burmese or Khmer
/// (a consonant with its vowel sign, or a stack of them), most of one; one of
/// Thai or Lao (a vowel written before its consonant, or a final consonant, is
/// a letter of its own) or of Arabic or Hebrew (short vowels mostly not
/// written) half of one; other letters (Latin, Cyrillic, Greek, Armenian,
/// Georgian) about a third, as a syllable takes about three of them.
fn beats(g: &str) -> f64 {
    let c = base(g);
    if c.is_alphanumeric() {
        match c {
            '\u{1100}'..='\u{11ff}'
            | '\u{1200}'..='\u{139f}'
            | '\u{2d80}'..='\u{2ddf}'
            | '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7af}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff66}'..='\u{ff9f}' => 1.0,
            _ if c.is_numeric() => 0.8,
            '\u{0900}'..='\u{0dff}' | '\u{0f00}'..='\u{0fff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{a9e0}'..='\u{a9ff}' | '\u{aa60}'..='\u{aa7f}' => 0.8,
            '\u{0590}'..='\u{08ff}' | '\u{0e00}'..='\u{0eff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' => 0.5,
            _ => 0.35,
        }
    } else if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '…' | '⋯' | '।' | '॥' | '؟' | '۔' | '։' | '။' | '។' | '።' | '།') {
        1.0
    } else if matches!(c, ',' | ';' | ':' | '，' | '、' | '；' | '：' | '،' | '؛' | '၊' | '፣') {
        0.5
    } else {
        0.0
    }
}

fn say_time(s: &str) -> f64 {
    s.graphemes(true).map(beats).sum()
}

/// Part of a word written with spaces around it ("I'm" and "ד״ר" are one word).
fn in_word(g: &str) -> bool {
    let c = base(g);
    (c.is_alphanumeric() && !joined_script(c)) || matches!(c, '\'' | '\u{2019}' | '\u{05f3}' | '\u{05f4}')
}

/// The words may be cut between the letters `before` and `after`: not inside
/// a word written with spaces, not after a letter that goes with the next (a
/// Thai or Lao vowel written before its consonant; a Khmer coeng or Burmese
/// virama, which stacks the next consonant under it; a joiner), and not before
/// one that goes with the last (a Burmese consonant with asat, which ends the
/// syllable before it; a sign that says the word before again).
fn may_cut(before: &str, after: &str) -> bool {
    if in_word(before) && in_word(after) {
        return false;
    }
    if !base(after).is_alphanumeric() {
        return true;
    }
    let goes_on = matches!(base(before), '\u{0e40}'..='\u{0e44}' | '\u{0ec0}'..='\u{0ec4}')
        || before.ends_with(['\u{1039}', '\u{17d2}', '\u{200d}']);
    let goes_back = after.contains('\u{103a}') || matches!(base(after), '\u{0e46}' | '\u{0ec6}' | '\u{17d7}');
    !goes_on && !goes_back
}

/// The first `budget` beats of `s`, ending where [`may_cut`] allows.
fn said_part(s: &str, budget: f64) -> &str {
    let letters: Vec<(usize, &str)> = s.grapheme_indices(true).collect();
    let mut used = 0.0;
    for (k, &(_, g)) in letters.iter().enumerate() {
        let b = beats(g);
        if b > 0.0 && used + b > budget + 1e-9 {
            let k = (1..=k).rev().find(|&j| may_cut(letters[j - 1].1, letters[j].1)).unwrap_or(0);
            return &s[..letters[k].0];
        }
        used += b;
    }
    s
}

/// `s` up to the end of its last letter or digit, the marks on it included.
fn words_len(s: &str) -> usize {
    s.grapheme_indices(true)
        .rev()
        .find(|&(_, g)| base(g).is_alphanumeric())
        .map_or(0, |(i, g)| i + g.len())
}

/// The part of `text`, a reply's words, that `share` of its sound says.
pub fn heard_part(text: &str, share: f64) -> &str {
    said_part(text, say_time(text) * share.clamp(0.0, 1.0))
}

/// What [`cut_ai_words`] took out of the transcript.
#[derive(Debug, PartialEq)]
pub struct Cut {
    /// The AI's words that did not play, from where the ones heard stop (the
    /// spaces and marks between the two kept, the end trimmed).
    pub unheard: String,
    /// A line now ends in [`CUT_MARK`]; false: nothing of the reply was heard
    /// and its lines went.
    pub marked: bool,
}

/// Cut the AI's words written after `mark` in `text` (one `接聽：` line per
/// fragment) to the `share` of them heard, ending them with [`CUT_MARK`]. The
/// caller's lines stay where they are; AI lines after the cut go. Nothing
/// heard: its lines go. Returns what was taken out, None when nothing was cut
/// (all of it heard, no words, or `mark` not at a line's end). The cut is found
/// in the fragments' words read on from one to the next, so a word or a letter
/// split between two fragments is kept or left out whole.
pub fn cut_ai_words(text: &mut String, mark: usize, share: f64) -> Option<Cut> {
    if mark >= text.len() || !text.is_char_boundary(mark) || (mark > 0 && !text[mark..].starts_with('\n')) {
        return None;
    }
    let tail = text[mark..].to_string();
    let lines: Vec<&str> = tail.split('\n').collect();
    let all: String = lines.iter().filter_map(|l| l.strip_prefix(AI_LABEL)).collect();
    let total = say_time(&all);
    if total <= 0.0 {
        return None;
    }
    let said = said_part(&all, total * share.clamp(0.0, 1.0)).len();
    // Only a closing mark left unsaid: all of it was heard.
    if !all[said..].chars().any(char::is_alphanumeric) {
        return None;
    }
    // Spaces and marks after the last word go: nothing of them is said.
    let heard = words_len(&all[..said]);
    let mut out = String::with_capacity(tail.len());
    // Where the next AI line's words start in `all`.
    let mut at = 0;
    for (i, line) in lines.iter().enumerate() {
        let new = match line.strip_prefix(AI_LABEL) {
            Some(body) => {
                let start = at;
                at += body.len();
                if start >= heard {
                    continue;
                }
                if at < heard {
                    line.to_string()
                } else {
                    format!("{AI_LABEL}{}{CUT_MARK}", &body[..heard - start])
                }
            }
            None => line.to_string(),
        };
        if i > 0 && !(out.is_empty() && mark == 0) {
            out.push('\n');
        }
        out.push_str(&new);
    }
    text.truncate(mark);
    text.push_str(&out);
    let unheard = all[heard..].trim_end().to_string();
    Some(Cut { unheard, marked: heard > 0 })
}

/// The AI's words ended with [`CUT_MARK`]: a following AI fragment starts a
/// new line.
pub fn ends_cut(s: &str) -> bool {
    s.trim_end_matches(|c: char| c.is_whitespace()).ends_with(CUT_MARK)
}

/// The words the AI did not get to say, one for each line of `dialogue` that
/// ends in [`CUT_MARK`], in order: `unheard` as noted during the call when
/// there is one for each such line, else none (a line went since).
pub fn unheard_for(dialogue: &str, unheard: Vec<String>) -> Vec<String> {
    if dialogue.lines().filter(|l| ends_cut(l)).count() == unheard.len() {
        unheard
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_segmentation::UnicodeSegmentation;

    /// `接聽：` lines from fragments, after some earlier text.
    fn transcript(before: &str, lines: &[&str]) -> (String, usize) {
        let mut t = before.to_string();
        let mark = t.len();
        for l in lines {
            if !t.is_empty() {
                t.push('\n');
            }
            t.push_str(l);
        }
        (t, mark)
    }

    fn ai_words(t: &str, mark: usize) -> String {
        t[mark..].lines().filter_map(|l| l.strip_prefix(AI_LABEL)).collect()
    }

    /// Half of a reply heard keeps about the first half of its words, in every
    /// language, whole words where words have spaces, and the cut is marked.
    #[test]
    fn half_heard_keeps_about_the_first_half_in_any_language() {
        let cases: [(&str, &[&str], &str, &str); 9] = [
            ("en", &["接聽：I'm calling about ", "接聽：your parcel, it will be delivered tomorrow ", "接聽：between nine and twelve."], "I'm calling about your parcel, it", "between"),
            ("es", &["接聽：Le llamo por su paquete, ", "接聽：llegará mañana entre las nueve y las doce."], "Le llamo por su paquete, llegará", "doce"),
            ("fr", &["接聽：Bonjour, je vous appelle ", "接聽：au sujet de votre colis qui arrive demain matin."], "Bonjour, je vous appelle au", "demain"),
            ("de", &["接聽：Guten Tag, ich rufe wegen ", "接聽：Ihres Pakets an, es kommt morgen Vormittag."], "Guten Tag, ich rufe wegen", "Vormittag"),
            ("pt", &["接聽：Olá, estou ligando sobre ", "接聽：a sua encomenda que chega amanhã de manhã."], "Olá, estou ligando sobre", "manhã de manhã"),
            ("ja", &["接聽：お電話ありがとうございます。", "接聽：明日の午前中にお届けします。"], "お電話ありがとうございます", "午前中"),
            ("ko", &["接聽：안녕하세요, 택배 관련해서 ", "接聽：전화드렸습니다. 내일 오전에 도착합니다."], "안녕하세요, 택배 관련해서", "도착합니다"),
            ("zh-TW", &["接聽：好的，我會轉告王先生，", "接聽：請問您方便留個電話嗎？"], "好的，我會轉告王先生", "電話"),
            ("zh-CN", &["接聽：好的，我会转告王先生，", "接聽：请问您方便留个电话吗？"], "好的，我会转告王先生", "电话"),
        ];
        for (lang, lines, starts, gone) in cases {
            let (mut t, mark) = transcript("對方：Hello?", lines);
            let all = ai_words(&t, mark);
            let cut = cut_ai_words(&mut t, mark, 0.5).unwrap_or_else(|| panic!("{lang}: nothing cut"));
            let kept = ai_words(&t, mark);
            assert!(kept.starts_with(starts), "{lang}: {kept:?}");
            assert!(kept.ends_with(CUT_MARK), "{lang}: {kept:?}");
            assert!(!kept.contains(gone), "{lang}: {kept:?}");
            // What was not heard is the rest of the reply, word for word.
            assert!(cut.marked, "{lang}");
            assert!(cut.unheard.contains(gone), "{lang}: {:?}", cut.unheard);
            assert_eq!(format!("{}{}", kept.trim_end_matches(CUT_MARK), cut.unheard), all.trim_end(), "{lang}");
            assert!(t.starts_with("對方：Hello?\n接聽："), "{lang}: {t:?}");
            // About half, by the time it takes to say.
            let share = say_time(kept.trim_end_matches(CUT_MARK)) / say_time(&all);
            assert!((0.3..=0.6).contains(&share), "{lang}: share {share:.2} {kept:?}");
            // Where words have spaces, none is cut in two.
            let last = kept.trim_end_matches(CUT_MARK).split_whitespace().last().unwrap().trim_end_matches(|c: char| !c.is_alphanumeric());
            if !lang.starts_with("zh") && lang != "ja" {
                assert!(all.split_whitespace().any(|w| w.trim_end_matches(|c: char| !c.is_alphanumeric()) == last), "{lang}: {last:?} is not a whole word");
            }
        }
    }

    /// The caller's words that came in over the AI stay, in their place.
    #[test]
    fn the_callers_words_over_the_reply_stay() {
        let (mut t, mark) = transcript(
            "對方：¿Hola?",
            &["接聽：Buenas tardes, le llamo de la clínica ", "對方：Perdón, ¿quién?", "接聽：para confirmar su cita del martes."],
        );
        let cut = cut_ai_words(&mut t, mark, 0.4).unwrap();
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "對方：¿Hola?");
        assert!(lines[1].starts_with("接聽：Buenas tardes") && lines[1].ends_with(CUT_MARK), "{t:?}");
        assert_eq!(lines[2], "對方：Perdón, ¿quién?");
        assert_eq!(lines.len(), 3, "{t:?}");
        // The AI's line after the caller's was not heard either.
        let heard = lines[1].strip_prefix(AI_LABEL).unwrap().trim_end_matches(CUT_MARK);
        assert!(cut.unheard.ends_with("para confirmar su cita del martes."), "{:?}", cut.unheard);
        assert_eq!(format!("{heard}{}", cut.unheard), "Buenas tardes, le llamo de la clínica para confirmar su cita del martes.");
    }

    /// The cut at a fragment's end marks that fragment; one at a word's start
    /// leaves the word out.
    #[test]
    fn the_mark_goes_on_the_last_words_heard() {
        let (mut t, mark) = transcript("", &["接聽：Hallo, ", "接聽：hier ist die Praxis Weber."]);
        let first = say_time("Hallo, ");
        let total = first + say_time("hier ist die Praxis Weber.");
        let cut = cut_ai_words(&mut t, mark, first / total).unwrap();
        assert_eq!(t, format!("接聽：Hallo{CUT_MARK}"));
        assert_eq!(cut.unheard, ", hier ist die Praxis Weber.");
        // A transcript that starts with the reply.
        let (mut t, mark) = transcript("", &["接聽：Merci beaucoup, au revoir."]);
        let cut = cut_ai_words(&mut t, mark, 0.3).unwrap();
        assert_eq!(t, format!("接聽：Merci{CUT_MARK}"));
        assert_eq!(cut.unheard, " beaucoup, au revoir.");
    }

    /// Nothing of it heard: its words go; all of it heard: nothing changes.
    #[test]
    fn nothing_heard_or_all_heard() {
        let (mut t, mark) = transcript("對方：Oi?", &["接聽：Bom dia, aqui é da farmácia."]);
        assert_eq!(
            cut_ai_words(&mut t, mark, 0.0),
            Some(Cut { unheard: "Bom dia, aqui é da farmácia.".into(), marked: false })
        );
        assert_eq!(t, "對方：Oi?");
        let (mut t, mark) = transcript("對方：もしもし", &["接聽：はい、山田です。"]);
        let before = t.clone();
        assert_eq!(cut_ai_words(&mut t, mark, 1.0), None);
        assert_eq!(t, before);
    }

    /// A mark that is not where a line ends (the transcript changed under it)
    /// cuts nothing.
    #[test]
    fn a_stale_mark_cuts_nothing() {
        let mut t = "對方：Hello\n接聽：Hi there, how can I help?".to_string();
        let before = t.clone();
        assert_eq!(cut_ai_words(&mut t, 3, 0.5), None);
        assert_eq!(cut_ai_words(&mut t, 999, 0.5), None);
        let end = t.len();
        assert_eq!(cut_ai_words(&mut t, end, 0.5), None);
        assert_eq!(t, before);
    }

    /// The share comes from the audio: what the player was handed for this reply
    /// less what it dropped, over all the model made for it (also what was not
    /// played after the cut).
    #[test]
    fn the_share_heard_comes_from_the_audio() {
        let mut turn = TurnHeard::default();
        turn.begin(10_000);
        // 4 s made at 24 kHz, 3 s of it handed to a 16 kHz player, 1 s dropped.
        turn.model_audio(4 * 48_000);
        turn.words_at(42);
        assert!(turn.cut(10_000 + 3 * 32_000, 32_000, 16_000));
        assert!(!turn.cut(10_000 + 3 * 32_000, 0, 16_000), "the first cut counts");
        let (mark, share) = turn.take().unwrap();
        assert_eq!(mark, 42);
        assert!((share - 0.5).abs() < 0.01, "{share}");
        assert!(turn.take().is_none(), "once");
        // Only a moment unheard: heard.
        turn.begin(0);
        turn.model_audio(2 * 48_000);
        turn.words_at(0);
        turn.cut(2 * 32_000, 3_200, 16_000);
        assert!(turn.take().is_none());
        // No audio of a reply yet: nothing to cut.
        turn.begin(0);
        assert!(!turn.cut(0, 0, 16_000));
    }

    /// A reply stopped as it began is short too, so it would count as heard.
    #[test]
    fn a_reply_stopped_as_it_began_is_taken_out_whole() {
        let mut turn = TurnHeard::default();
        turn.begin(0);
        turn.model_audio(220 * 48);
        turn.words_at(7);
        assert!(!turn.hardly_heard(500), "not cut");
        turn.cut(220 * 32, 200 * 32, 16_000);
        assert!(turn.hardly_heard(500));
        assert_eq!(turn.mark(), None);
        assert!(turn.take().is_none());
        // Most of a second heard: its words stay, cut to those.
        turn.begin(0);
        turn.model_audio(4_000 * 48);
        turn.words_at(7);
        turn.cut(4_000 * 32, 3_000 * 32, 16_000);
        assert!(!turn.hardly_heard(500));
        assert!(turn.take().is_some());
    }

    #[test]
    fn base64_length_without_decoding() {
        assert_eq!(b64_len("AAAA"), 3);
        assert_eq!(b64_len("AAA="), 2);
        assert_eq!(b64_len("AA=="), 1);
        assert_eq!(b64_len(""), 0);
    }

    /// The words not heard go with the cut lines one for one; when the count is
    /// off (a line went since), none is shown. Older records have neither.
    #[test]
    fn the_words_not_heard_go_with_the_cut_lines() {
        let dialogue = format!(
            "AI: Hi, this is the assistant{CUT_MARK}\nCaller: Sorry, who?\nAI: Le llamo de{CUT_MARK}\nCaller: ¿Qué?\nAI: 안녕하세요{CUT_MARK}"
        );
        let unheard = vec![", he is not available.".to_string(), " la clínica.".to_string(), ", 택배 관련해서".to_string()];
        assert_eq!(unheard_for(&dialogue, unheard.clone()), unheard);
        assert!(unheard_for(&dialogue, unheard[..2].to_vec()).is_empty());
        assert!(unheard_for("AI: Bonjour…\nCaller: Allô ?", vec!["x".into()]).is_empty());
        assert!(unheard_for("接聽：Guten Tag.\n對方：Hallo?", Vec::new()).is_empty());
    }

    #[test]
    fn a_cut_mark_is_seen() {
        assert!(ends_cut(&format!("Hello{CUT_MARK}")));
        assert!(ends_cut(&format!("你好{CUT_MARK} ")));
        assert!(!ends_cut("Hello…"));
        assert!(!ends_cut("Hello"));
    }

    /// A reply in each script of the languages Gemini Live speaks (and Khmer
    /// and Tibetan), as the fragments the speech-to-text sends: (language,
    /// fragments, words written with spaces between them).
    const SCRIPTS: &[(&str, &[&str], bool)] = &[
        ("zh-TW", &["您好，這裡是王醫師診所，", "想跟您確認明天下午三點的預約。"], false),
        ("zh-CN", &["您好，这里是王医生诊所，", "想跟您确认明天下午三点的预约。"], false),
        ("ja", &["お電話ありがとうございます。", "明日の午前中にお届けします。"], false),
        ("ko", &["안녕하세요, 병원에서 ", "내일 오후 예약을 확인하려고 전화드렸습니다."], true),
        ("en", &["Hello, this is the clinic calling ", "to confirm your appointment tomorrow afternoon."], true),
        ("es", &["Buenas tardes, le llamo de la clínica ", "para confirmar su cita de mañana por la tarde."], true),
        ("fr", &["Bonjour, je vous appelle du cabinet ", "pour confirmer votre rendez-vous de demain."], true),
        ("de", &["Guten Tag, hier ist die Praxis, ", "ich rufe wegen Ihres Termins morgen Nachmittag an."], true),
        ("pt", &["Olá, estou ligando da clínica ", "para confirmar a sua consulta de amanhã à tarde."], true),
        ("it", &["Buongiorno, la chiamo dalla farmacia ", "per confermare l'ordine di domani mattina."], true),
        ("nl", &["Goedemiddag, u spreekt met de praktijk, ", "ik bel om uw afspraak van morgen te bevestigen."], true),
        ("pl", &["Dzień dobry, dzwonię z przychodni ", "w sprawie jutrzejszej wizyty u lekarza."], true),
        ("ro", &["Bună ziua, vă sunăm de la clinică ", "pentru a confirma programarea de mâine."], true),
        ("tr", &["Merhaba, klinikten arıyoruz, ", "yarınki randevunuzu onaylamak istiyoruz."], true),
        ("id", &["Selamat siang, saya menelepon dari klinik ", "untuk mengonfirmasi janji Anda besok sore."], true),
        ("sw", &["Habari, nakupigia kutoka kliniki ", "kuthibitisha miadi yako ya kesho."], true),
        ("vi", &["Xin chào, tôi gọi từ phòng khám ", "để xác nhận lịch hẹn của bạn vào chiều mai."], true),
        // The same written with its marks apart from their letters (NFD).
        ("vi NFD", &["Xin cha\u{300}o, to\u{302}i go\u{323}i tu\u{31b}\u{300} pho\u{300}ng kha\u{301}m ", "đe\u{302}\u{309} xa\u{301}c nha\u{323}\u{302}n li\u{323}ch he\u{323}n cu\u{309}a ba\u{323}n."], true),
        ("ru", &["Здравствуйте, это звонят из клиники, ", "чтобы подтвердить вашу запись на завтра."], true),
        ("uk", &["Добрий день, телефонуємо з аптеки, ", "щоб підтвердити ваше замовлення на завтра."], true),
        ("mn", &["Сайн байна уу, эмнэлгээс залгаж байна, ", "маргаашийн цагаа баталгаажуулах гэсэн юм."], true),
        ("el", &["Καλησπέρα, σας καλούμε από το ιατρείο ", "για να επιβεβαιώσουμε το ραντεβού σας αύριο."], true),
        ("hy", &["Բարև ձեզ, զանգում ենք կլինիկայից, ", "որպեսզի հաստատենք ձեր վաղվա այցը։"], true),
        ("ka", &["გამარჯობა, კლინიკიდან გირეკავთ, ", "ხვალინდელი ვიზიტის დასადასტურებლად."], true),
        ("am", &["ሰላም፣ ከክሊኒኩ ነው የምደውለው ", "የነገውን ቀጠሮዎን ለማረጋገጥ።"], true),
        ("ar", &["مرحباً، أتصل بك من العيادة ", "لتأكيد موعدك غداً بعد الظهر."], true),
        // With its short vowels written (harakat).
        ("ar harakat", &["مَرْحَبًا، أَتَّصِلُ بِكَ مِنَ الْعِيَادَةِ ", "لِتَأْكِيدِ مَوْعِدِكَ غَدًا."], true),
        // A zero-width non-joiner inside a word.
        ("fa", &["سلام، از مطب دکتر تماس می\u{200c}گیرم ", "تا وقت فردای شما را تأیید کنم."], true),
        ("ur", &["السلام علیکم، میں کلینک سے بات کر رہا ہوں ", "تاکہ کل کی ملاقات کی تصدیق کر سکوں۔"], true),
        ("ps", &["سلام، زه له کلینیک څخه زنګ وهم ", "چې ستاسو د سبا ملاقات تایید کړم."], true),
        ("he", &["שלום, אני מתקשר מהמרפאה של ד\u{5f4}ר כהן ", "כדי לאשר את התור שלך מחר."], true),
        // With its vowel points (niqqud).
        ("he niqqud", &["שָׁלוֹם, אֲנִי מִתְקַשֵּׁר מֵהַמִּרְפָּאָה ", "כְּדֵי לְאַשֵּׁר אֶת הַתּוֹר שֶׁלְּךָ מָחָר."], true),
        // Viramas joining consonants, a nukta, a chandrabindu.
        ("hi", &["नमस्ते, मैं क्लिनिक से बात कर रहा हूँ, ", "आपकी कल की अपॉइंटमेंट ज\u{93c}रूर पक्की करने के लिए।"], true),
        ("mr", &["नमस्कार, मी दवाखान्यातून बोलत आहे, ", "उद्याची तुमची भेट निश्चित करण्यासाठी."], true),
        ("ne", &["नमस्ते, म क्लिनिकबाट फोन गर्दैछु, ", "भोलिको भेटघाट पक्का गर्नका लागि।"], true),
        ("bn", &["নমস্কার, আমি ক্লিনিক থেকে বলছি, ", "আপনার আগামীকালের অ্যাপয়েন্টমেন্ট নিশ্চিত করতে।"], true),
        ("pa", &["ਸਤ ਸ੍ਰੀ ਅਕਾਲ, ਮੈਂ ਕਲੀਨਿਕ ਤੋਂ ਬੋਲ ਰਿਹਾ ਹਾਂ, ", "ਕੱਲ੍ਹ ਦੀ ਮੁਲਾਕਾਤ ਪੱਕੀ ਕਰਨ ਲਈ।"], true),
        ("gu", &["નમસ્તે, હું ક્લિનિકમાંથી બોલું છું, ", "આવતીકાલની મુલાકાત નક્કી કરવા માટે."], true),
        ("or", &["ନମସ୍କାର, ମୁଁ କ୍ଲିନିକରୁ କହୁଛି, ", "କାଲିର ସାକ୍ଷାତ ନିଶ୍ଚିତ କରିବା ପାଇଁ।"], true),
        ("ta", &["வணக்கம், நான் மருத்துவமனையிலிருந்து பேசுகிறேன், ", "நாளைய சந்திப்பை உறுதிப்படுத்த அழைக்கிறேன்."], true),
        ("te", &["నమస్కారం, నేను క్లినిక్ నుండి మాట్లాడుతున్నాను, ", "రేపటి అపాయింట్\u{200c}మెంట్ నిర్ధారించడానికి."], true),
        ("kn", &["ನಮಸ್ಕಾರ, ನಾನು ಕ್ಲಿನಿಕ್\u{200c}ನಿಂದ ಮಾತನಾಡುತ್ತಿದ್ದೇನೆ, ", "ನಾಳೆಯ ಭೇಟಿಯನ್ನು ಖಚಿತಪಡಿಸಲು."], true),
        ("ml", &["നമസ്കാരം, ഞാൻ ക്ലിനിക്കിൽ നിന്നാണ് വിളിക്കുന്നത്, ", "നാളത്തെ അപ്പോയിന്റ്മെന്റ് ഉറപ്പാക്കാൻ."], true),
        ("si", &["ආයුබෝවන්, මම සායනයෙන් කතා කරන්නේ, ", "හෙට හමුවීම තහවුරු කරන්න."], true),
        // Syllables apart with a tsheg.
        ("bo", &["བཀྲ་ཤིས་བདེ་ལེགས། ང་སྨན་ཁང་ནས་", "སང་ཉིན་གྱི་དུས་ཚོད་གཏན་འཁེལ་བྱེད་པར་ཁ་པར་གཏོང་གི་ཡོད།"], true),
        // No spaces between words; the first stretch has no tone mark.
        ("th", &["ทางคลินิกโทรมาเพื่อยืนยันนัดหมาย", "ของคุณพรุ่งนี้ตอนบ่ายสามโมงค่ะ ขอบคุณค่ะ"], false),
        ("lo", &["ສະບາຍດີ ທາງຄລີນິກໂທມາ", "ເພື່ອຢືນຢັນນັດໝາຍຂອງທ່ານມື້ອື່ນ"], false),
        ("my", &["မင်္ဂလာပါ ဆေးခန်းကနေ ", "မနက်ဖြန် ချိန်းဆိုမှုကို အတည်ပြုဖို့ ဖုန်းဆက်တာပါ။"], false),
        ("km", &["សួស្តី ខ្ញុំទូរស័ព្ទមកពីគ្លីនិក ", "ដើម្បីបញ្ជាក់ការណាត់ជួបរបស់អ្នកនៅថ្ងៃស្អែក។"], false),
        // Emoji with a skin tone, and a family joined by zero-width joiners.
        ("emoji", &["Sure 👍🏽 I'll tell her, ", "see you tomorrow 👨\u{200d}👩\u{200d}👧 bye."], true),
    ];

    /// Cut the reply `fragments` to the `share` of it heard: how much was heard
    /// (bytes), or what is wrong with the cut.
    fn cut_check(fragments: &[&str], spaced: bool, share: f64) -> Result<usize, String> {
        let lines: Vec<String> = fragments.iter().map(|f| format!("{AI_LABEL}{f}")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (mut t, mark) = transcript("對方：Hello?", &lines);
        let all = ai_words(&t, mark);
        let all = all.trim_end();
        let cut = cut_ai_words(&mut t, mark, share).ok_or("nothing cut")?;
        let kept = ai_words(&t, mark);
        let heard = kept.strip_suffix(CUT_MARK).ok_or_else(|| format!("nothing heard, all of it greyed: {:?}", cut.unheard))?;
        let at = heard.len();
        if format!("{heard}{}", cut.unheard) != all {
            return Err(format!("heard + not heard is not the reply: {heard:?} | {:?}", cut.unheard));
        }
        if !all.grapheme_indices(true).any(|(i, _)| i == at) {
            return Err(format!("cut inside a letter: {heard:?} | {:?}", cut.unheard));
        }
        if heard.ends_with(|c| matches!(c, '\u{0e40}'..='\u{0e44}' | '\u{0ec0}'..='\u{0ec4}' | '\u{1039}' | '\u{17d2}' | '\u{200d}')) {
            return Err(format!("a letter apart from the one it goes with: {heard:?} | {:?}", cut.unheard));
        }
        if spaced && cut.unheard.starts_with(char::is_alphanumeric) {
            return Err(format!("a word cut in two: {heard:?} | {:?}", cut.unheard));
        }
        // About the share: never more, and less by at most a word (where words
        // have spaces) or a few letters, and a pause.
        let short = say_time(all) * share - say_time(heard);
        let room = if spaced { all.split_whitespace().map(say_time).fold(0.0, f64::max) + 1.0 } else { 4.0 };
        if !(-1e-9..=room).contains(&short) {
            return Err(format!("{short:.1} beats short of the share: {heard:?}"));
        }
        Ok(at)
    }

    /// In every script, the words heard and the ones not heard make the reply,
    /// the cut never falls inside a letter as written nor between a letter and
    /// the one it goes with, never inside a word where words have spaces, and
    /// keeps about the share heard; something is heard even of a script with
    /// no spaces, and more when more was heard.
    #[test]
    fn every_script_gemini_speaks_is_cut_between_whole_letters_and_words() {
        let mut bad = Vec::new();
        for &(lang, fragments, spaced) in SCRIPTS {
            let mut last = 0;
            for share in [0.2, 0.35, 0.5, 0.65, 0.8] {
                match cut_check(fragments, spaced, share) {
                    Ok(at) if at < last => bad.push(format!("{lang} at {share}: less heard than at a smaller share")),
                    Ok(at) => last = at,
                    Err(e) => bad.push(format!("{lang} at {share}: {e}")),
                }
            }
        }
        assert!(bad.is_empty(), "{} cut(s) wrong:\n{}", bad.len(), bad.join("\n"));
    }

    /// The speech-to-text can split a word, or a letter from its marks, between
    /// two fragments: the cut still keeps it or leaves it out whole.
    #[test]
    fn a_word_split_between_fragments_is_cut_whole() {
        let cases: &[(&str, &[&str], bool)] = &[
            ("en", &["Hello, this is the cli", "nic calling to con", "firm your appoint", "ment for tomorrow."], true),
            ("hi", &["नमस", "्ते, मैं क्लि", "निक से बात कर र", "हा हूँ, कल मिलते हैं।"], true),
            ("ar", &["مرحباً، أتصل ب", "ك من العيا", "دة لتأكيد موعدك."], true),
            ("th", &["ทางคลินิกโทรมาเพื่อยืนยันนัดหมายของคุณพรุ", "่งนี้ตอนบ่ายสามโมงค่ะ"], false),
            ("my", &["မင်", "္ဂလာပါ ဆေးခန်းကနေ ဖုန်းဆက်တာပါ။"], false),
        ];
        let mut bad = Vec::new();
        for &(lang, fragments, spaced) in cases {
            // From 15% (the first word heard) to 90% (more than the closing mark not).
            for k in 3..=18 {
                let share = f64::from(k) / 20.0;
                if let Err(e) = cut_check(fragments, spaced, share) {
                    bad.push(format!("{lang} at {share}: {e}"));
                }
            }
        }
        assert!(bad.is_empty(), "{} cut(s) wrong:\n{}", bad.len(), bad.join("\n"));
    }

    /// The marks on the last letter heard stay on it: a Thai tone mark, a
    /// Vietnamese dot below written apart, a Hindi nukta.
    #[test]
    fn the_marks_on_the_last_letter_heard_stay_on_it() {
        for (first, rest) in [("ได้ ", "ผมจะบอกให้นะครับ"), ("Da\u{323} ", "vâng, tôi sẽ nhắn lại."), ("आवाज\u{93c} ", "ठीक से नहीं आ रही है।")] {
            let (mut t, mark) = transcript("", &[format!("{AI_LABEL}{first}").as_str(), format!("{AI_LABEL}{rest}").as_str()]);
            let share = say_time(first) / (say_time(first) + say_time(rest));
            let cut = cut_ai_words(&mut t, mark, share).unwrap_or_else(|| panic!("{first:?}: nothing cut"));
            assert_eq!(t, format!("{AI_LABEL}{}{CUT_MARK}", first.trim_end()));
            assert_eq!(cut.unheard, format!(" {rest}"));
        }
    }
}
