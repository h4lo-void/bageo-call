//! The caller's speech-to-text sometimes hands back the AI's last line word for
//! word when the caller was hard to hear (it copies the context). That is not
//! something the caller said: the record, the summary, the history sent to the
//! model and the stall engine's "the caller said it again" all leave it out.

use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use unicode_segmentation::UnicodeSegmentation;

/// The fewest graphemes (after [`fold`]) a caller's text must have to count as a
/// copy. Short lines ("OK", "好的好的", "対対", "sí, sí") can honestly be the same
/// as the AI's last one; a whole line of 8 or more graphemes — a Chinese or Thai
/// clause, a few Latin words — that matches the AI's, mark for mark, is not a
/// coincidence. Counted in graphemes so Thai, Devanagari and Arabic marks and
/// emoji sequences do not count twice.
pub(crate) const MIN_GRAPHEMES: usize = 8;

/// Whether `caller` is the AI's line `ai` again: equal once spaces, punctuation
/// and symbols are gone and case and full-width forms are folded, and long
/// enough ([`MIN_GRAPHEMES`]). Only the whole line counts: a caller who repeats
/// part of it (a number, a time) is not a copy.
pub(crate) fn is_echo_of(caller: &str, ai: &str) -> bool {
    let c = fold(caller);
    c.graphemes(true).count() >= MIN_GRAPHEMES && c == fold(ai)
}

/// Notes in the log that a copy was left out (its length only, never its words),
/// once for each different copy in a row: the dialogue is built again every turn.
pub(crate) fn note_left_out(caller: &str) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let folded = fold(caller);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    folded.hash(&mut h);
    let key = h.finish() | 1;
    if LAST.swap(key, Ordering::Relaxed) != key {
        tracing::info!(
            "STT copy of the AI's last line left out of the dialogue caller_len={} graphemes={}",
            caller.trim().chars().count(),
            folded.graphemes(true).count()
        );
    }
}

/// `s` without spaces, punctuation and symbols, lower case, full-width Latin
/// as ASCII. Letters, digits and the combining marks that belong to them stay.
pub(crate) fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| !c.is_whitespace() && !is_mark_or_symbol(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Punctuation, symbols, emoji and invisible format characters, by the blocks
/// they sit in (the standard library has no general-category lookup).
fn is_mark_or_symbol(c: char) -> bool {
    match c {
        '\u{0000}'..='\u{002F}' | '\u{003A}'..='\u{0040}' | '\u{005B}'..='\u{0060}' | '\u{007B}'..='\u{00BF}' => {
            !matches!(c, '\u{00AA}' | '\u{00B5}' | '\u{00BA}')
        }
        '\u{00D7}' | '\u{00F7}' => true,
        // Greek question mark and ano teleia, Armenian marks, Hebrew marks.
        '\u{037E}' | '\u{0387}' | '\u{055A}'..='\u{055F}' | '\u{0589}' | '\u{058A}' => true,
        '\u{05BE}' | '\u{05C0}' | '\u{05C3}' | '\u{05C6}' | '\u{05F3}' | '\u{05F4}' => true,
        // Arabic comma, semicolon, question mark, percent signs, full stop; bidi mark.
        '\u{060C}' | '\u{060D}' | '\u{061B}' | '\u{061C}' | '\u{061E}' | '\u{061F}' | '\u{066A}'..='\u{066D}' | '\u{06D4}' => true,
        // Devanagari danda and abbreviation sign, Thai paiyannoi / fongman / angkhankhu / khomut.
        '\u{0964}' | '\u{0965}' | '\u{0970}' | '\u{0E2F}' | '\u{0E4F}' | '\u{0E5A}' | '\u{0E5B}' => true,
        // Myanmar and Khmer punctuation.
        '\u{104A}'..='\u{104F}' | '\u{17D4}'..='\u{17DA}' => true,
        // General punctuation (includes zero-width and bidi controls), currency, arrows,
        // math, boxes, dingbats, supplemental punctuation.
        '\u{2000}'..='\u{206F}' | '\u{20A0}'..='\u{20CF}' | '\u{2190}'..='\u{2BFF}' | '\u{2E00}'..='\u{2E7F}' => true,
        // CJK symbols and punctuation (not the iteration marks 々 〆 〇), small and CJK compatibility forms.
        '\u{3000}'..='\u{303F}' => !matches!(c, '\u{3005}' | '\u{3006}' | '\u{3007}'),
        '\u{30FB}' | '\u{FE10}'..='\u{FE1F}' | '\u{FE30}'..='\u{FE6F}' | '\u{FEFF}' => true,
        // Half-width and full-width signs left after the ASCII fold.
        '\u{FF5F}'..='\u{FF65}' | '\u{FFE0}'..='\u{FFEE}' => true,
        // Variation selectors, emoji and pictographs.
        '\u{FE00}'..='\u{FE0F}' | '\u{1F000}'..='\u{1FAFF}' | '\u{E0020}'..='\u{E007F}' => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_spaces_punctuation_and_case_in_every_script() {
        assert_eq!(fold("Hello,  World!"), "helloworld");
        assert_eq!(fold("ＨＥＬＬＯ，ｗｏｒｌｄ！"), "helloworld");
        assert_eq!(fold("你好，請問「哪位」？"), "你好請問哪位");
        assert_eq!(fold("مرحباً، كيف حالك؟"), "مرحباًكيفحالك");
        assert_eq!(fold("สวัสดีครับ ๆ ๚"), "สวัสดีครับๆ");
        assert_eq!(fold("नमस्ते। आप कैसे हैं?"), "नमस्तेआपकैसेहैं");
        assert_eq!(fold("¿Qué tal? ¡Bien! 😀"), "quétalbien");
        assert_eq!(fold("Привет, как дела?"), "приветкакдела");
    }

    #[test]
    fn a_whole_long_line_is_a_copy_and_a_short_or_partial_one_is_not() {
        let ai = "Thanks for calling, I can take a message for you.";
        assert!(is_echo_of("Thanks for calling I can take a message for you", ai));
        assert!(!is_echo_of("take a message for you", ai));
        assert!(!is_echo_of("OK, OK", "OK, OK"));
        assert!(!is_echo_of("", ""));
        assert_eq!(MIN_GRAPHEMES, 8);
        assert!(is_echo_of("abc def gh", "ABC, DEF, GH!"));
        assert!(!is_echo_of("abc def g", "abc def g, hi"));
    }
}
