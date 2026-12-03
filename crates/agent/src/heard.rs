// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the other side really heard of the AI. Its voice is sometimes stopped
//! mid-reply: the caller talks over it, the call ends while it speaks, or our
//! own farewell is dropped while a sales call is kept talking. The model's
//! speech-to-text of its own voice comes in ahead of the audio, so the whole
//! reply is already written down by then; the record keeps only what played.
//!
//! Where the words are cut is worked out by time: the share of the reply's
//! audio that reached the phone is the share of its words kept, each word
//! counted by how long it takes to say (a Han or kana character, or a Hangul
//! syllable, as one beat; other letters at about a third of one; a pause at a
//! comma or a full stop). It is an estimate: a stretch said faster or slower
//! than the rest moves the cut by a word or two, and words the speech-to-text
//! never sent for the dropped audio make it fall a little early.
//!
//! The words that did not play are kept apart from the transcript, so nothing
//! that reads it (the summary, the sales check, notifications) takes them as
//! said; only the console shows them, greyed, after the words heard.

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

/// Written without spaces between words: cut anywhere.
fn joined_script(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}' // kana
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff66}'..='\u{ff9f}') // half-width katakana
}

/// A beat said for its own: a Han or kana character, a Hangul syllable.
fn one_beat(c: char) -> bool {
    joined_script(c) || ('\u{ac00}'..='\u{d7af}').contains(&c)
}

/// About how long `c` takes to say, in beats.
fn beats(c: char) -> f64 {
    if one_beat(c) {
        1.0
    } else if c.is_numeric() {
        0.8
    } else if c.is_alphanumeric() {
        0.35
    } else if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '…' | '⋯') {
        1.0
    } else if matches!(c, ',' | ';' | ':' | '，' | '、' | '；' | '：') {
        0.5
    } else {
        0.0
    }
}

fn say_time(s: &str) -> f64 {
    s.chars().map(beats).sum()
}

/// Part of a word written with spaces around it ("I'm" is one word).
fn in_word(c: char) -> bool {
    (c.is_alphanumeric() && !joined_script(c)) || matches!(c, '\'' | '\u{2019}')
}

/// Byte `pos` of `s` moved back to the start of the word it falls in (a script
/// written without spaces is cut where it is).
fn word_start(s: &str, pos: usize) -> usize {
    match (s[..pos].chars().next_back(), s[pos..].chars().next()) {
        (Some(b), Some(c)) if in_word(b) && in_word(c) => s[..pos]
            .char_indices()
            .rev()
            .find(|&(_, b)| !in_word(b))
            .map_or(0, |(i, b)| i + b.len_utf8()),
        _ => pos,
    }
}

/// The first `budget` beats of `s` (whole words, where words have spaces).
fn said_part(s: &str, budget: f64) -> &str {
    let mut used = 0.0;
    for (i, c) in s.char_indices() {
        let b = beats(c);
        if b > 0.0 && used + b > budget + 1e-9 {
            return &s[..word_start(s, i)];
        }
        used += b;
    }
    s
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
/// (all of it heard, no words, or `mark` not at a line's end).
pub fn cut_ai_words(text: &mut String, mark: usize, share: f64) -> Option<Cut> {
    if mark >= text.len() || !text.is_char_boundary(mark) || (mark > 0 && !text[mark..].starts_with('\n')) {
        return None;
    }
    let tail = text[mark..].to_string();
    let lines: Vec<&str> = tail.split('\n').collect();
    let all: String = lines.iter().filter_map(|l| l.strip_prefix(AI_LABEL)).collect();
    let total: f64 = lines.iter().filter_map(|l| l.strip_prefix(AI_LABEL)).map(say_time).sum();
    if total <= 0.0 {
        return None;
    }
    let mut budget = total * share.clamp(0.0, 1.0);
    // New text of each AI line (None: taken out), and what is taken out.
    let mut kept: Vec<Option<String>> = vec![None; lines.len()];
    let mut dropped = String::new();
    let mut cut = false;
    for (i, line) in lines.iter().enumerate() {
        let Some(body) = line.strip_prefix(AI_LABEL) else {
            continue;
        };
        if cut {
            dropped.push_str(body);
            continue;
        }
        let t = say_time(body);
        if t <= budget + 1e-9 {
            budget -= t;
            kept[i] = Some(body.to_string());
            continue;
        }
        cut = true;
        let part = said_part(body, budget);
        dropped.push_str(&body[part.len()..]);
        kept[i] = Some(part.to_string());
    }
    // Only a closing mark left unsaid: all of it was heard.
    if !cut || !dropped.chars().any(char::is_alphanumeric) {
        return None;
    }
    // The mark goes on the last AI words kept, after their own last mark.
    let mut marked = false;
    for slot in kept.iter_mut().rev() {
        let Some(body) = slot.as_mut() else {
            continue;
        };
        // Spaces and marks after the last word go: nothing of them is said.
        let words = body.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
        if words == 0 {
            *slot = None;
            continue;
        }
        body.truncate(words);
        body.push_str(CUT_MARK);
        marked = true;
        break;
    }
    let mut out = String::with_capacity(tail.len());
    for (i, line) in lines.iter().enumerate() {
        let new = if line.starts_with(AI_LABEL) {
            match &kept[i] {
                Some(body) if marked => format!("{AI_LABEL}{body}"),
                _ => continue,
            }
        } else {
            line.to_string()
        };
        if i > 0 && !(out.is_empty() && mark == 0) {
            out.push('\n');
        }
        out.push_str(&new);
    }
    text.truncate(mark);
    text.push_str(&out);
    // The words kept are the start of all the reply's words; the rest was not heard.
    let heard_len = kept.iter().flatten().map(String::len).sum::<usize>() - if marked { CUT_MARK.len() } else { 0 };
    let unheard = all.get(heard_len..).unwrap_or_default().trim_end().to_string();
    Some(Cut { unheard, marked })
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
}
