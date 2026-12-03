// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Pure-Rust Chinese script conversion backed by OpenCC (`ver.1.4.2`, Apache-2.0)
//! dictionaries embedded at compile time.
//!
//! - [`to_tw`]: Simplified → Traditional Chinese (Taiwan standard), OpenCC `s2tw` chain
//!   (`STPhrases` + `STCharacters` → `TWVariantsPhrases` + `TWVariants`).
//! - [`to_cn`]: Traditional (Taiwan) → Simplified Chinese, OpenCC `tw2s` chain
//!   (`TWVariantsRevPhrases` + reversed `TWVariants` → `TSPhrases` + `TSCharacters`)
//!   plus corner-quote normalisation (`「」` → `“”`, `『』` → `‘’`).

use std::collections::HashMap;
use std::sync::OnceLock;

use cretula::frozen::pack::ValueRef;

/// The table of the built-in data pack that holds the dictionary files, one
/// row per file named like it, field `body` the file's text
/// (`bageo_packs::vpk::OPENCC_TABLE`).
const OPENCC_TABLE: &str = "opencc";

/// The text of dictionary file `name` in the built-in pack.
fn dict(name: &str) -> &'static str {
    let key = format!("{OPENCC_TABLE}/{name}");
    match crate::core_pack::builtin().get(OPENCC_TABLE, name) {
        Ok(Some(row)) => match row.field("body") {
            Ok(Some(ValueRef::Str(s))) => s,
            _ => crate::core_pack::read::broken(&key, "no body text"),
        },
        Ok(None) => crate::core_pack::read::broken(&key, "not in the data pack"),
        Err(e) => crate::core_pack::read::broken(&key, &e.to_string()),
    }
}

/// Gives the script check of bageo-packs (rule R17) the same three files, so
/// the program holds them once. Safe to call again.
pub(crate) fn provide_to_packs() {
    bageo_packs::provide_opencc(dict("STCharacters.txt"), dict("TSCharacters.txt"), dict("TWVariants.txt"));
}

struct Stage {
    single: HashMap<char, String>,
    /// Multi-character keys indexed by their first two Unicode scalar values.
    /// Each bucket holds `(remaining_key_bytes, char_len_of_remaining, replacement)`,
    /// sorted by `char_len_of_remaining` descending for greedy longest-prefix match.
    phrases: HashMap<(char, char), Vec<(String, usize, String)>>,
}

impl Stage {
    fn from_pairs(entries: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut single: HashMap<char, String> = HashMap::new();
        let mut seen_phrases: HashMap<String, String> = HashMap::new();
        for (key, val) in entries {
            if key.is_empty() {
                continue;
            }
            let mut chars = key.chars();
            let Some(c0) = chars.next() else { continue };
            if chars.next().is_none() {
                single.entry(c0).or_insert(val);
            } else {
                seen_phrases.entry(key).or_insert(val);
            }
        }

        let mut phrases: HashMap<(char, char), Vec<(String, usize, String)>> = HashMap::new();
        for (key, val) in seen_phrases {
            let mut chars = key.chars();
            let c0 = chars.next().unwrap();
            let c1 = chars.next().unwrap();
            let rest: String = chars.collect();
            let rest_chars = rest.chars().count();
            phrases
                .entry((c0, c1))
                .or_default()
                .push((rest, rest_chars, val));
        }
        for bucket in phrases.values_mut() {
            bucket.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        Self { single, phrases }
    }

    fn apply(&self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        let mut out = String::with_capacity(text.len());
        let mut pos = 0;
        while pos < text.len() {
            let tail = &text[pos..];
            let mut chars = tail.chars();
            let c0 = chars.next().unwrap();
            let c0_len = c0.len_utf8();
            if let Some(c1) = chars.next() {
                if let Some(bucket) = self.phrases.get(&(c0, c1)) {
                    let after_pair = &tail[c0_len + c1.len_utf8()..];
                    if let Some((rest, _, val)) = bucket
                        .iter()
                        .find(|(rest, _, _)| after_pair.starts_with(rest.as_str()))
                    {
                        out.push_str(val);
                        pos += c0_len + c1.len_utf8() + rest.len();
                        continue;
                    }
                }
            }
            if let Some(val) = self.single.get(&c0) {
                out.push_str(val);
            } else {
                out.push(c0);
            }
            pos += c0_len;
        }
        out
    }
}

fn parse_dict(raw: &'static str) -> impl Iterator<Item = (String, String)> {
    raw.lines().filter_map(|line| {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (key, vals) = line.split_once('\t')?;
        let first = vals.split(' ').next()?;
        if key.is_empty() || first.is_empty() {
            return None;
        }
        Some((key.to_string(), first.to_string()))
    })
}

/// Reverses an OpenCC variant dictionary the same way OpenCC's `data/scripts/reverse.py`
/// does, respecting `# @reverse-prefer: <key> [preferred_value]` directives.
fn reverse_dict(raw: &'static str) -> Vec<(String, String)> {
    let mut prefer: HashMap<String, String> = HashMap::new();
    let mut rev: HashMap<String, Vec<String>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("# @reverse-prefer:") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if let (Some(&k), Some(&v)) = (fields.first(), fields.last()) {
                prefer.insert(k.to_string(), v.to_string());
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, vals)) = line.split_once('\t') else {
            continue;
        };
        for v in vals.split(' ').filter(|s| !s.is_empty()) {
            let entry = rev.entry(v.to_string()).or_insert_with(|| {
                order.push(v.to_string());
                Vec::new()
            });
            if !entry.iter().any(|x| x == key) {
                entry.push(key.to_string());
            }
        }
    }
    order
        .into_iter()
        .filter_map(|k| {
            let vals = rev.get(&k)?;
            let chosen = prefer
                .get(&k)
                .and_then(|p| vals.iter().find(|&x| x == p))
                .or_else(|| vals.first())?;
            Some((k, chosen.clone()))
        })
        .collect()
}

struct Tables {
    s2t_stage: Stage,
    tw_stage: Stage,
    tw_rev_stage: Stage,
    t2s_stage: Stage,
}

impl Tables {
    /// The four stages from the dictionary files, each read by `file(name)`.
    fn from_files(file: impl Fn(&str) -> &'static str) -> Self {
        let s2t_stage = Stage::from_pairs(parse_dict(file("STPhrases.txt")).chain(parse_dict(file("STCharacters.txt"))));
        let tw_stage = Stage::from_pairs(parse_dict(file("TWVariantsPhrases.txt")).chain(parse_dict(file("TWVariants.txt"))));
        let tw_rev_stage = Stage::from_pairs(parse_dict(file("TWVariantsRevPhrases.txt")).chain(reverse_dict(file("TWVariants.txt"))));
        let t2s_stage = Stage::from_pairs(parse_dict(file("TSPhrases.txt")).chain(parse_dict(file("TSCharacters.txt"))));

        Tables {
            s2t_stage,
            tw_stage,
            tw_rev_stage,
            t2s_stage,
        }
    }

    fn to_tw(&self, text: &str) -> String {
        self.tw_stage.apply(&self.s2t_stage.apply(text))
    }

    fn to_cn(&self, text: &str) -> String {
        self.t2s_stage
            .apply(&self.tw_rev_stage.apply(text))
            .chars()
            .map(|c| match c {
                '「' => '“',
                '」' => '”',
                '『' => '‘',
                '』' => '’',
                other => other,
            })
            .collect()
    }
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables::from_files(dict))
}

/// Simplified → Traditional Chinese (Taiwan standard character forms).
pub fn to_tw(text: &str) -> String {
    if text.is_empty() || !has_cjk(text) {
        return text.to_string();
    }
    tables().to_tw(text)
}

/// Traditional Chinese (Taiwan) → Simplified Chinese.
pub fn to_cn(text: &str) -> String {
    if text.is_empty() || (!has_cjk(text) && !has_corner_quotes(text)) {
        return text.to_string();
    }
    tables().to_cn(text)
}

fn has_corner_quotes(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '「' | '」' | '『' | '』'))
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        ('\u{3400}'..='\u{9fff}').contains(&c)
            || ('\u{f900}'..='\u{faff}').contains(&c)
            || ('\u{20000}'..='\u{2ebef}').contains(&c)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_simplified_to_taiwan_traditional() {
        assert_eq!(to_tw("要联系"), "要聯繫");
        assert_eq!(to_tw("对方表示没有事情要转达"), "對方表示沒有事情要轉達");
        assert_eq!(
            to_tw("我这边是管理室，你有一个包裹"),
            "我這邊是管理室，你有一個包裹"
        );
        assert_eq!(to_tw("听录音"), "聽錄音");
        assert_eq!(to_tw("里面着重说明为什么"), "裡面著重說明為什麼");
        assert_eq!(to_tw("喂，你好，回复消息"), "喂，你好，回覆消息");
        assert_eq!(to_tw("Caller: 0900"), "Caller: 0900");
        assert_eq!(to_tw("已是繁體"), "已是繁體");
    }

    #[test]
    fn converts_taiwan_traditional_to_simplified() {
        assert_eq!(to_cn("對方：沒說是誰"), "对方：没说是谁");
        assert_eq!(to_cn("一句話簡體中文摘要"), "一句话简体中文摘要");
        assert_eq!(
            to_cn("這裡的例句只是抓語氣和感覺"),
            "这里的例句只是抓语气和感觉"
        );
        assert_eq!(to_cn("裡面著重說明為什麼"), "里面着重说明为什么");
        assert_eq!(to_cn("也不要說「沒印象」"), "也不要说“没印象”");
    }

    /// The dictionary files as the program held them before they moved into
    /// the data pack (the files the pack is built from).
    fn old_file(name: &str) -> &'static str {
        match name {
            "STCharacters.txt" => include_str!("../data/opencc/STCharacters.txt"),
            "STPhrases.txt" => include_str!("../data/opencc/STPhrases.txt"),
            "TWVariants.txt" => include_str!("../data/opencc/TWVariants.txt"),
            "TWVariantsPhrases.txt" => include_str!("../data/opencc/TWVariantsPhrases.txt"),
            "TWVariantsRevPhrases.txt" => include_str!("../data/opencc/TWVariantsRevPhrases.txt"),
            "TSCharacters.txt" => include_str!("../data/opencc/TSCharacters.txt"),
            "TSPhrases.txt" => include_str!("../data/opencc/TSPhrases.txt"),
            other => panic!("no such file {other}"),
        }
    }

    #[test]
    fn the_pack_holds_every_dictionary_file_unchanged() {
        let table = crate::core_pack::builtin().table(OPENCC_TABLE).expect("the built-in pack has the opencc table");
        assert_eq!(table.len(), 7);
        for name in [
            "STCharacters.txt",
            "STPhrases.txt",
            "TSCharacters.txt",
            "TSPhrases.txt",
            "TWVariants.txt",
            "TWVariantsPhrases.txt",
            "TWVariantsRevPhrases.txt",
        ] {
            assert_eq!(dict(name).as_bytes(), old_file(name).as_bytes(), "{name}");
        }
        assert!(dict("TWVariants.txt").contains("# @reverse-prefer:"));
        let (old_lines, new_lines): (Vec<_>, Vec<_>) = (old_file("STPhrases.txt").lines().collect(), dict("STPhrases.txt").lines().collect());
        assert_eq!(old_lines, new_lines);
    }

    #[test]
    fn the_pack_converts_like_the_old_files() {
        let old = Tables::from_files(old_file);
        let corpus = [
            "对方表示没有事情要转达，请回复消息",
            "我这边是管理室，你有一个包裹，里面着重说明为什么",
            "對方：沒說是誰，裡面著重說明為什麼，也不要說「沒印象」",
            "軟體、網路、記憶體、印表機、滑鼠、資料庫；软件、网络、内存、打印机、鼠标、数据库",
            "張棟樑 张栋梁 什麼 什么 幺 么 峰 群 床 秘 痴 灶 粽",
            "日本語の漢字：検索、図書館、国際、経済、駅、辺、桜、竜、麺 and 繁體字體 混じり",
            "Hello 你好 こんにちは 안녕하세요 привет שלום مرحبا สวัสดี ជំរាបសួរ 0900-000-000",
            "ID: 台灣 台湾 臺灣 裏面 里面 後來 后来 乾淨 干净 發財 发财",
            "『引用』と「かぎ括弧」，“quotes”",
            "検索結果：図書館の経済学、国際会議に参加しました。繁體 简体",
            "한국어 문장 안의 漢字 學校 学校 と 電話 电话 입니다",
            "Please call 联系人 张先生 back, 對方說「沒印象」 thanks",
            "Xin chào, số điện thoại 电话 是 0900 的 軟體 软件, cảm ơn",
            "สวัสดีครับ ติดต่อ 联系 對方 沒有 转达 ขอบคุณ",
            "مرحبا 你好 联系人 對方 沒說 谢谢 شكرا",
            "שלום 对方 沒有 事情 转达 תודה",
            "Привет 里面 裡面 著重 着重 здравствуйте 什麼 什么",
            "👨‍👩‍👧 家人 联系 😀 對方 沒說 🙏 谢谢 e\u{301}",
            "ＡＢＣ　全角 ６７８ 台灣 台湾 ｶﾀｶﾅ 軟體 \u{200f}עברית 网络",
            "",
        ];
        for s in corpus {
            assert_eq!(to_tw(s), old.to_tw(s), "to_tw {s:?}");
            assert_eq!(to_cn(s), old.to_cn(s), "to_cn {s:?}");
        }
        assert_eq!(to_tw("要联系"), "要聯繫");
    }

    #[test]
    fn the_packs_script_check_reads_the_same_files() {
        provide_to_packs();
        provide_to_packs();
        assert!(dict("STCharacters.txt").len() > 30_000);
    }

    #[test]
    fn respects_taiwan_variant_phrase_exceptions() {
        // TWVariantsPhrases keeps 張棟樑 intact instead of mapping 樑 → 梁.
        assert_eq!(to_tw("张栋梁"), "張棟樑");
        // Reverse preference keeps 么 → 幺 for single character while phrases map 什麼 → 什么.
        assert_eq!(to_cn("什麼"), "什么");
    }
}
