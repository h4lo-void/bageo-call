// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which script a Chinese text is written in, and which words only Cantonese
//! or Min / Hakka speakers say. The same OpenCC character tables the agent
//! converts with (`crates/agent/data/opencc`) decide it: a character is
//! simplified-only when STCharacters changes it and it is nobody's traditional
//! form; traditional-only when TSCharacters changes it. Characters that are
//! ordinary in both scripts (后 干 里 台 只 云 系 征 范 谷 周 松 采 著 於) never count.

use std::collections::HashSet;
use std::sync::OnceLock;

const ST_CHARACTERS: &str = include_str!("../../agent/data/opencc/STCharacters.txt");
const TS_CHARACTERS: &str = include_str!("../../agent/data/opencc/TSCharacters.txt");

/// Characters both scripts use as they are.
const SHARED: &str = "后干里台只云系征范谷周松采著於面";

/// Cantonese-only (and Hakka / Min) written words. 係 is checked apart.
const DIALECT_CHARS: &str = "唔冇佢嘅咗哋啲嚟喺嘢睇咁嗰噉嗮伓𠊎";

struct Sets {
    simplified: HashSet<char>,
    traditional: HashSet<char>,
}

fn pairs(raw: &'static str) -> impl Iterator<Item = (char, Vec<char>)> {
    raw.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let (k, v) = l.split_once('\t')?;
        let mut kc = k.chars();
        let key = kc.next()?;
        if kc.next().is_some() {
            return None;
        }
        Some((key, v.split_whitespace().filter_map(|w| w.chars().next().filter(|_| w.chars().count() == 1)).collect()))
    })
}

fn sets() -> &'static Sets {
    static SETS: OnceLock<Sets> = OnceLock::new();
    SETS.get_or_init(|| {
        let shared: HashSet<char> = SHARED.chars().collect();
        let mut simplified: HashSet<char> =
            pairs(ST_CHARACTERS).filter(|(k, v)| !v.contains(k) && !v.is_empty()).map(|(k, _)| k).collect();
        let mut traditional: HashSet<char> =
            pairs(TS_CHARACTERS).filter(|(k, v)| !v.contains(k) && !v.is_empty()).map(|(k, _)| k).collect();
        // Something that is both (a traditional form of one character, simplified form of another) proves nothing.
        let both: Vec<char> = simplified.intersection(&traditional).copied().collect();
        for c in both.iter().chain(shared.iter()) {
            simplified.remove(c);
            traditional.remove(c);
        }
        Sets { simplified, traditional }
    })
}

/// The first character only simplified Chinese uses.
pub fn simplified_char(s: &str) -> Option<char> {
    let set = &sets().simplified;
    s.chars().find(|c| set.contains(c))
}

/// The first character only traditional Chinese uses.
pub fn traditional_char(s: &str) -> Option<char> {
    let set = &sets().traditional;
    s.chars().find(|c| set.contains(c))
}

/// A word only Cantonese, Min or Hakka speakers write (a Mandarin text has none).
pub fn dialect_word(s: &str) -> Option<String> {
    if let Some(c) = s.chars().find(|c| DIALECT_CHARS.contains(*c)) {
        return Some(c.to_string());
    }
    // 係 is Mandarin inside 關係 / 干係; alone it is Cantonese "is".
    let rest = s.replace("關係", "").replace("干係", "");
    rest.contains('係').then(|| "係".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_told_apart() {
        assert_eq!(simplified_char("组屋 巴刹 没问题啦"), Some('组'));
        assert_eq!(simplified_char("組屋 巴剎 沒問題啦"), None);
        assert_eq!(traditional_char("組屋 巴剎"), Some('組'));
        assert_eq!(traditional_char("组屋 巴刹 没问题啦"), None);
        // Common to both scripts: no verdict.
        assert_eq!(simplified_char("皇后 干 里"), None);
        assert_eq!(traditional_char("皇后 干 里"), None);
    }

    #[test]
    fn cantonese_words_are_found_but_guanxi_is_not() {
        assert!(dialect_word("唔該").is_some());
        assert!(dialect_word("好冇").is_some());
        assert!(dialect_word("係咁").is_some());
        assert!(dialect_word("沒關係啦").is_none());
        assert!(dialect_word("哎呀 真的假的 啦 咯").is_none());
    }
}
