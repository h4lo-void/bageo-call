// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which script a Chinese text is written in, and which words only Cantonese
//! or Min / Hakka speakers say. The same OpenCC character tables the agent
//! converts with (`crates/agent/data/opencc`) decide it: a character is
//! simplified-only when STCharacters changes it and it is nobody's traditional
//! form; traditional-only when TSCharacters changes it. Characters that are
//! ordinary in both scripts (后 干 里 台 只 云 系 征 范 谷 周 松 采 著 於 刹) never count.

use std::collections::HashSet;
use std::sync::OnceLock;

/// The three OpenCC files this module reads: STCharacters, TSCharacters, TWVariants.
type Dicts = [&'static str; 3];

/// The files compiled in, for the tool (feature `builtin-opencc`, on by
/// default). The agent leaves it off and hands over the copy of its data pack
/// ([provide_opencc]), so the program holds the dictionaries once.
#[cfg(feature = "builtin-opencc")]
const BUILTIN: Dicts = [
    include_str!("../../agent/data/opencc/STCharacters.txt"),
    include_str!("../../agent/data/opencc/TSCharacters.txt"),
    include_str!("../../agent/data/opencc/TWVariants.txt"),
];

static PROVIDED: OnceLock<Dicts> = OnceLock::new();

/// Hands over the text of `STCharacters.txt`, `TSCharacters.txt` and
/// `TWVariants.txt`, to be read instead of any compiled-in copy. The first
/// call counts; later calls change nothing.
pub fn provide_opencc(st_characters: &'static str, ts_characters: &'static str, tw_variants: &'static str) {
    let _ = PROVIDED.set([st_characters, ts_characters, tw_variants]);
}

fn dicts() -> Dicts {
    if let Some(d) = PROVIDED.get() {
        return *d;
    }
    #[cfg(feature = "builtin-opencc")]
    {
        BUILTIN
    }
    #[cfg(not(feature = "builtin-opencc"))]
    panic!("bageo-packs was built without `builtin-opencc`: the program must call provide_opencc before it checks Chinese text")
}

/// Characters both scripts use as they are.
const SHARED: &str = "后干里台只云系征范谷周松采著於面刹";

/// Characters only Cantonese, Hakka or Min speakers write (唔該, 冇問題, 佢哋, 嘅, 咗...).
/// 係 is not here: it is Mandarin inside 關係 (see [MANDARIN_XI]).
const DIALECT_CHARS: &str = "唔冇佢嘅咗哋啲嚟喺嘢睇咁嗰噉嗮伓𠊎㗎啱搵揾乜嘥冚攞喎啫噃嚿";

/// Mandarin words that hold 係; a 係 left after they are taken out is Cantonese (係呀, 係咪).
const MANDARIN_XI: [&str; 4] = ["關係", "聯係", "係數", "干係"];

/// Romanised Min / Cantonese words (whole words, any case; a space between words stands for any gap).
const DIALECT_WORDS: [&str; 5] = ["boh", "m goi", "m sai", "mou man tai", "mou wen tai"];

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
        let [st_characters, ts_characters, tw_variants] = dicts();
        let shared: HashSet<char> = SHARED.chars().collect();
        let mut simplified: HashSet<char> =
            pairs(st_characters).filter(|(k, v)| !v.contains(k) && !v.is_empty()).map(|(k, _)| k).collect();
        let mut traditional: HashSet<char> =
            pairs(ts_characters).filter(|(k, v)| !v.contains(k) && !v.is_empty()).map(|(k, _)| k).collect();
        // Something that is both (a traditional form of one character, simplified form of another) proves nothing.
        let both: Vec<char> = simplified.intersection(&traditional).copied().collect();
        for c in both.iter().chain(shared.iter()) {
            simplified.remove(c);
            traditional.remove(c);
        }
        // Taiwan's standard forms (峰 群 床 秘 痴 灶 粽...) are written the same in simplified; STCharacters still maps them to an older form.
        // They only stop counting as simplified; 么 stays simplified (traditional writes 麼).
        for c in pairs(tw_variants).flat_map(|(_, v)| v).filter(|c| *c != '么') {
            simplified.remove(&c);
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
    let s = &crate::util::fold(s);
    if let Some(c) = s.chars().find(|c| DIALECT_CHARS.contains(*c)) {
        return Some(c.to_string());
    }
    let mut rest = s.to_string();
    for w in MANDARIN_XI {
        rest = rest.replace(w, "");
    }
    if rest.contains('係') {
        return Some("係".to_string());
    }
    let lower = s.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).collect();
    let spaced = format!(" {} ", words.join(" "));
    DIALECT_WORDS.iter().find(|w| spaced.contains(&format!(" {w} "))).map(|w| w.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_told_apart() {
        assert_eq!(simplified_char("组屋"), Some('组'));
        assert_eq!(simplified_char("巴刹"), None, "刹 is the simplified 巴刹");
        assert_eq!(traditional_char("巴剎"), Some('剎'));
        assert_eq!(simplified_char("組屋 巴剎 沒問題啦 德士 打包 固本 關係"), None);
        assert_eq!(traditional_char("组屋 巴刹 没问题啦 德士 打包 固本 关系"), None);
        // Taiwan standard forms that simplified writes the same way.
        assert_eq!(simplified_char("LINE群組 尖峰時段 起床 秘書 粽子 痴 灶"), None);
        assert_eq!(simplified_char("群"), None);
        // Common to both scripts: no verdict.
        assert_eq!(simplified_char("皇后 干 里"), None);
        assert_eq!(traditional_char("皇后 干 里"), None);
        // 么 is still simplified, and the traditional-only forms still count.
        assert_eq!(simplified_char("怎么了"), Some('么'));
        assert_eq!(traditional_char("為什麼"), Some('為'));
        assert_eq!(traditional_char("參加"), Some('參'));
    }

    #[test]
    fn cantonese_words_are_found_but_guanxi_is_not() {
        assert!(dialect_word("唔該").is_some());
        assert!(dialect_word("好冇").is_some());
        assert!(dialect_word("沒關係啦").is_none());
        for w in ["關係", "沒關係啦", "聯係", "係數"] {
            assert!(dialect_word(w).is_none(), "{w}");
        }
        for w in ["係", "係呀", "係咪", "係囉", "係啦", "得㗎", "啱啱好", "搵人", "乜事", "M goi", "mou man tai"] {
            assert!(dialect_word(w).is_some(), "{w}");
        }
        assert!(dialect_word("M1 好用").is_none(), "a brand is not Cantonese");
        assert!(dialect_word("I'm sure").is_none());
        assert!(dialect_word("冇問題").is_some());
        assert!(dialect_word("Boh 啦").is_some());
        assert!(dialect_word("bohemian").is_none());
        assert!(dialect_word("ｂｏｈ 啦").is_some(), "full-width letters are folded first");
        assert!(dialect_word("哎呀 真的假的 啦 咯").is_none());
    }
}
