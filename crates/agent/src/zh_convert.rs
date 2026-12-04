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

/// Forms Taiwan writes another way than the OpenCC `s2tw` tables leave them
/// (applied after `TWVariants`, which keeps its own entries): 賬 is Hong Kong's
/// and the old form, 帳 is Taiwan's (帳號, 帳單, 對帳, 結帳, 帳戶).
const TAIWAN_FORMS: &[(&str, &str)] = &[("賬", "帳")];

/// What the dictionary writes for a 台 of the source: Taiwan keeps 台 (台灣 台北 台中
/// 舞台 平台 後台 電視台 …), so a 臺 that comes from a 台 is written 台 again. What the
/// dictionary turns into another character stays (台風 → 颱風, 台燈 → 檯燈, 櫃台 →
/// 櫃檯), and a 臺 the source itself has is never touched (its key has no 台).
fn keep_tai(key: &str, val: String) -> String {
    if key.contains('台') && !key.contains('臺') {
        val.replace('臺', "台")
    } else {
        val
    }
}

/// Stand-in (a private-use character) for a 余 that is a family name and must stay 余;
/// a text that holds it already is converted without the stand-in.
const YU_MARK: char = '\u{e001}';

/// Titles (two characters and more) after a family name: 余先生, 余年先生, 余小姐 …
const YU_TITLES: &[&str] = &[
    "先生", "小姐", "女士", "老師", "老师", "醫生", "医生", "醫師", "医师", "經理", "经理", "太太", "阿姨", "教授", "律師", "律师", "主任",
    "同學", "同学", "大哥", "大姐", "大姊", "大叔", "夫人", "老闆", "老板", "師傅", "师傅", "局長", "局长", "部長", "部长", "校長", "校长",
    "院長", "院长", "組長", "组长", "課長", "课长", "科長", "科长", "媽媽", "妈妈", "奶奶", "爺爺", "爷爷",
];
/// One-character titles, only right after 余 (余總, 余董, 余伯).
const YU_TITLES_ONE: &[&str] = &["總", "总", "董", "伯", "叔"];
/// Places after 余家 that make it a family's: 余家大院.
const YU_HOMES: &[&str] = &["大院", "大宅", "祠堂", "老宅", "村", "庄", "莊"];
/// A character before 余 that makes it part of a word (多余 剩余 其余 业余 …), not a name.
const BEFORE_YU_WORD: &str = "多其剩残殘盈富课課节節结結业業有绰綽";

/// `text` with every 余 that is plainly a family name replaced by [YU_MARK], so the
/// dictionary leaves it alone ([restore_yu] puts 余 back). Every other 余 is the
/// dictionary's 餘 (余下 多余 不遗余力 余光 余晖 …). A family name is: 余 after 姓, 老 or
/// 小; 余 followed (at once, or after one or two name characters) by a title; 余家
/// followed by 大院 …; and any later place in the text of a name already found
/// (余年先生 … 余年). 余 without a title (余秀华) cannot be told from the word and is
/// converted: a known trade-off.
fn mark_family_yu(text: &str) -> Option<String> {
    if !text.contains('余') || text.contains(YU_MARK) {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let starts = |at: usize, w: &str| w.chars().enumerate().all(|(k, c)| chars.get(at + k) == Some(&c));
    let mut keep = vec![false; chars.len()];
    let mut names: Vec<String> = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        if c != '余' {
            continue;
        }
        let prev = i.checked_sub(1).map(|p| chars[p]);
        if prev.is_some_and(|p| BEFORE_YU_WORD.contains(p)) {
            continue;
        }
        if matches!(prev, Some('姓' | '老' | '小')) || YU_TITLES_ONE.iter().any(|t| starts(i + 1, t)) {
            keep[i] = true;
            continue;
        }
        if starts(i + 1, "家") && YU_HOMES.iter().any(|h| starts(i + 2, h)) {
            keep[i] = true;
            continue;
        }
        for given in 0..=2usize {
            if given > 0 && !chars[i + 1..(i + 1 + given).min(chars.len())].iter().all(|c| c.is_alphabetic()) {
                break;
            }
            if YU_TITLES.iter().any(|t| starts(i + 1 + given, t)) {
                keep[i] = true;
                if given > 0 {
                    names.push(chars[i..i + 1 + given].iter().collect());
                }
                break;
            }
        }
    }
    for name in &names {
        for (j, k) in keep.iter_mut().enumerate() {
            if starts(j, name) {
                *k = true;
            }
        }
    }
    Some(chars.iter().enumerate().map(|(i, &c)| if keep[i] { YU_MARK } else { c }).collect())
}

fn restore_yu(s: String) -> String {
    if s.contains(YU_MARK) {
        s.replace(YU_MARK, "余")
    } else {
        s
    }
}

/// Phrases OpenCC's `STPhrases` cuts wrongly out of text that is already
/// Traditional (or written the way both scripts do): the phrase is made for a
/// Simplified sentence, but its characters are all ordinary Traditional ones, so
/// a Traditional sentence holding the same characters was changed:
/// 說明了 → 說明瞭 (from 明了), 裡面包含 → 裡麵包含 (from 面包), 是不是只要 →
/// 是不是隻要 (from 是只). Each entry keeps the characters in front of (or
/// behind) the risky ones, so the longer match wins from the position where
/// the word begins, and a Simplified character next to it still converts
/// (`这个说明了` → `這個說明了`). `conv` is the one-character Simplified →
/// Traditional table. Returns `(key, value)` pairs for the first stage.
fn protected_phrases(conv: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    // A verb or noun that takes 明了 as "made clear": 說明了 表明了 證明了 …
    // (the adjective 明瞭, as in 簡單明瞭, keeps its own phrase).
    const BEFORE_MING_LE: &[&str] = &[
        "说", "說", "证", "證", "表", "声", "聲", "注", "标", "標", "阐", "闡", "查", "点", "點", "指", "挑", "讲", "講", "问", "問", "写",
        "寫", "言", "申", "弄", "搞", "看", "听", "聽", "想", "认", "認", "辨", "宣", "揭",
    ];
    // What may stand in front of 面 so that the 面 closes a noun (裡面 外面
    // 表面 方面 後面 畫面 …) and 包 starts the next word (包含 包括 包裝 包圍):
    // not 麵包 (bread).
    const BEFORE_MIAN_BAO: &[&str] = &[
        "里", "裡", "裏", "外", "上", "下", "前", "後", "后", "表", "正", "反", "方", "場", "场", "局", "層", "层", "平", "界", "地", "畫", "画",
        "頁", "页", "當", "当", "見", "见", "全", "片", "側", "侧", "字", "封", "背", "內", "内", "旁", "左", "右", "兩", "两", "整", "半",
    ];
    // 是只 / 有只 is 隻 (a measure word) only before a noun; before these it is
    // 只 (only): 是不是只要, 有只要, 是只能, 是只好 …
    const AFTER_SHI_ZHI: &[&str] = &[
        "要", "有", "能", "是", "好", "想", "會", "会", "需", "怕", "剩", "管", "因", "為", "为", "不", "得", "在", "用", "對", "对", "知",
        "見", "见", "可", "許", "许", "看", "聽", "听", "說", "说", "講", "讲", "能夠", "能够",
    ];
    let mut v: Vec<(String, String)> = Vec::new();
    // 了解 is Taiwan's everyday word as it stands (the dictionary's 瞭解 is for
    // writing that wants the old form).
    for (k, val) in [("了解", "了解"), ("了解到", "了解到"), ("不了解", "不了解"), ("据了解", "據了解")] {
        v.push((k.to_string(), val.to_string()));
    }
    for p in BEFORE_MING_LE {
        v.push((format!("{p}明了"), format!("{}明了", conv(p))));
    }
    for p in BEFORE_MIAN_BAO {
        v.push((format!("{p}面包"), format!("{}面包", conv(p))));
    }
    for p in ["是", "有"] {
        for s in AFTER_SHI_ZHI {
            v.push((format!("{p}只{s}"), format!("{p}只{}", conv(s))));
        }
    }
    v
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
        // The one-character table, for the values of the protected phrases below.
        let one: HashMap<char, String> = parse_dict(file("STCharacters.txt"))
            .filter_map(|(k, v)| {
                let mut c = k.chars();
                let first = c.next()?;
                c.next().is_none().then_some((first, v))
            })
            .collect();
        let conv = |s: &str| -> String { s.chars().map(|c| one.get(&c).cloned().unwrap_or_else(|| c.to_string())).collect() };
        // The protected phrases come first: a key given twice keeps its first value.
        let s2t_stage = Stage::from_pairs(
            protected_phrases(&conv)
                .into_iter()
                .chain(parse_dict(file("STPhrases.txt")).map(|(k, v)| {
                    let v = keep_tai(&k, v);
                    (k, v)
                }))
                .chain(parse_dict(file("STCharacters.txt")).map(|(k, v)| {
                    let v = keep_tai(&k, v);
                    (k, v)
                })),
        );
        let tw_stage = Stage::from_pairs(
            parse_dict(file("TWVariantsPhrases.txt"))
                .chain(parse_dict(file("TWVariants.txt")))
                .chain(TAIWAN_FORMS.iter().map(|(k, v)| (k.to_string(), v.to_string()))),
        );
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
        match mark_family_yu(text) {
            Some(marked) => restore_yu(self.tw_stage.apply(&self.s2t_stage.apply(&marked))),
            None => self.tw_stage.apply(&self.s2t_stage.apply(text)),
        }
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

    /// Sentences already in Traditional Chinese come out as they are (the call
    /// of 2026-12: 說明了 became 說明瞭, 裡面包含 became 裡麵包含, 是不是只要 became
    /// 是不是隻要).
    #[test]
    fn traditional_sentences_are_left_alone() {
        for s in [
            "我已經說明了原因",
            "老師說明了作業的做法",
            "他表明了立場，也證明了身分",
            "對方聲明了不會再打來",
            "我們查明了問題出在哪裡",
            "信上寫明了日期和金額",
            "裡面包含三個檔案",
            "外面包圍著一圈人",
            "表面包覆一層薄膜",
            "方面包括價格與時間",
            "後面包著一張紙",
            "畫面包含兩個人",
            "是不是只要按一下就好",
            "有只要三分鐘的方法嗎",
            "是只有他知道這件事",
            "我想確認是不是只能這樣",
            "他是只想問一下價錢",
            "你是不是只會說好",
            "請問這樣是只看日期嗎",
            "不是只要一個人去就行",
        ] {
            assert_eq!(to_tw(s), s, "{s}");
        }
    }

    /// The same words in a sentence that also holds Simplified characters still
    /// come out right.
    #[test]
    fn mixed_script_sentences_still_convert() {
        for (input, want) in [
            ("这个说明了原因，裡面包含三個檔案", "這個說明了原因，裡面包含三個檔案"),
            ("里面包含说明了的内容", "裡面包含說明了的內容"),
            ("外面包围着很多人", "外面包圍著很多人"),
            ("是不是只要点一下就可以", "是不是只要點一下就可以"),
            ("他说明了，裡面包含账單", "他說明了，裡面包含帳單"),
            ("有只要两分钟的办法", "有只要兩分鐘的辦法"),
            ("你是不是只能这样", "你是不是只能這樣"),
            ("我证明了这件事", "我證明了這件事"),
        ] {
            assert_eq!(to_tw(input), want, "{input}");
        }
    }

    /// What the protection must not take away: a Simplified sentence with the
    /// same words as a noun or an adjective converts as before.
    #[test]
    fn simplified_phrases_keep_their_conversion() {
        for (input, want) in [
            ("简单明了", "簡單明瞭"),
            ("我买了面包", "我買了麵包"),
            ("早餐吃面包和牛奶", "早餐吃麵包和牛奶"),
            ("他有只猫", "他有隻貓"),
            ("那是只狗", "那是隻狗"),
            ("一目了然", "一目瞭然"),
            ("要联系", "要聯繫"),
            ("里面着重说明为什么", "裡面著重說明為什麼"),
            ("回复消息", "回覆消息"),
        ] {
            assert_eq!(to_tw(input), want, "{input}");
        }
    }

    /// 賬 is Hong Kong's form, 帳 Taiwan's.
    #[test]
    fn taiwan_forms_are_used() {
        for (input, want) in [
            ("賬號", "帳號"),
            ("賬戶", "帳戶"),
            ("账户", "帳戶"),
            ("这笔账", "這筆帳"),
            ("对账单请看账户", "對帳單請看帳戶"),
            ("結賬", "結帳"),
            ("挂账", "掛帳"),
            ("帳單", "帳單"),
            ("請核對賬目與帳面", "請核對帳目與帳面"),
        ] {
            assert_eq!(to_tw(input), want, "{input}");
        }
    }

    /// Taiwan's everyday forms: 台 in place names and words (not 臺), 了解 as it
    /// is, 余 as a family name; the Simplified spelling of the same words reads the
    /// same way, other 台 / 余 words convert as before.
    #[test]
    fn taiwan_everyday_words_keep_their_form() {
        for s in [
            "我是台灣人，住在台北",
            "他在台中工作，週末回台南",
            "台東的風景很美",
            "台積電的股價今天上漲",
            "請用台幣付款",
            "他說台語說得很好",
            "台鐵晚了十分鐘",
            "台大的同學也有來",
            "我了解你的意思",
            "我不了解狀況",
            "據了解會延後",
            "我想了解一下價錢",
            "姓余的先生打來問帳單",
            "余先生說他下週會再聯絡",
            "余小姐已經確認了",
        ] {
            assert_eq!(to_tw(s), s, "{s}");
        }
        for (input, want) in [
            ("台湾人住在台北", "台灣人住在台北"),
            ("台湾", "台灣"),
            ("台积电的股价", "台積電的股價"),
            ("请用台币付款", "請用台幣付款"),
            ("我不了解这个情况", "我不了解這個情況"),
            ("据了解会延后", "據了解會延後"),
            ("余先生说他姓余", "余先生說他姓余"),
            ("余下的钱", "餘下的錢"),
            ("多余的话", "多餘的話"),
            ("台风来了", "颱風來了"),
            ("阳台上晒衣服", "陽台上曬衣服"),
            ("台阶太高", "台階太高"),
            ("台词要背熟", "台詞要背熟"),
            ("月台上等车", "月台上等車"),
            ("一目了然", "一目瞭然"),
        ] {
            assert_eq!(to_tw(input), want, "{input}");
        }
    }

    /// 臺 the text already has stays; a 台 of the source is written 台 (the dictionary's
    /// 臺), except where it turns it into 颱 or 檯; 余 is the dictionary's 餘 apart from a
    /// family name (姓余, 余先生).
    #[test]
    fn the_source_spelling_decides_taiwan_and_yu() {
        for s in [
            "國立臺灣大學",
            "臺灣銀行今天公告",
            "臺北市政府發言人",
            "我在臺灣生活了十年",
            "臺中市和臺南市",
            "舞臺上的人",
            "台灣大學的學生",
            "台北市政府在台北",
        ] {
            assert_eq!(to_tw(s), s, "{s}");
        }
        for (input, want) in [
            ("台湾大学的学生", "台灣大學的學生"),
            ("台北市长在台北开会", "台北市長在台北開會"),
            ("中华台北队", "中華台北隊"),
            ("在台湾工作", "在台灣工作"),
            ("余先生", "余先生"),
            ("姓余的人", "姓余的人"),
            // family names: 余 after 姓 / 老 / 小, before a title, 余家 + a place, the same name again
            ("余年先生已经到了", "余年先生已經到了"),
            ("余人先生说话", "余人先生說話"),
            ("余家大院很大", "余家大院很大"),
            ("余小明先生说余小明很忙", "余小明先生說余小明很忙"),
            ("老余来了", "老余來了"),
            ("小余在这里", "小余在這裡"),
            ("余总开会了", "余總開會了"),
            // every other 余 is the dictionary's 餘
            ("不遗余力", "不遺餘力"),
            ("余光看到他", "餘光看到他"),
            ("余晖映在水面", "餘暉映在水面"),
            ("余烬未熄", "餘燼未熄"),
            ("余音不绝", "餘音不絕"),
            ("余悸犹存", "餘悸猶存"),
            ("余党已被抓", "餘黨已被抓"),
            ("余毒未清", "餘毒未清"),
            ("余韵悠长", "餘韻悠長"),
            // known trade-off: a name with no title (余秀华) cannot be told from the word
            ("余秀华的诗", "餘秀華的詩"),
            ("台独分子", "台獨分子"),
            ("台企在大陆", "台企在大陸"),
            ("不遗余力", "不遺餘力"),
            ("余下", "餘下"),
            ("多余", "多餘"),
            ("剩余", "剩餘"),
            ("其余的人", "其餘的人"),
            ("业余爱好", "業餘愛好"),
            ("余额不足", "餘額不足"),
            ("除法的余数", "除法的餘數"),
            ("残余物", "殘餘物"),
            ("盈余很多", "盈餘很多"),
            ("课余时间", "課餘時間"),
            ("三十余人", "三十餘人"),
            ("舞台上的人", "舞台上的人"),
            ("平台和后台", "平台和後台"),
            ("电视台新闻", "電視台新聞"),
            ("台风来了", "颱風來了"),
            ("阳台上晒衣服", "陽台上曬衣服"),
            ("台阶太高", "台階太高"),
            ("台词要背熟", "台詞要背熟"),
            ("月台上等车", "月台上等車"),
            ("台灯亮了", "檯燈亮了"),
            ("柜台在那里", "櫃檯在那裡"),
        ] {
            assert_eq!(to_tw(input), want, "{input}");
        }
    }

    /// Japanese kanji, kana and other scripts next to Chinese stay as they are.
    #[test]
    fn japanese_kanji_and_other_scripts_stay() {
        for s in [
            "東京駅で図書館 ABC 12345",
            "ビットのテスト ABC",
            "Hello 裡面包含 world 是不是只要",
            "한국어 學校 說明了 입니다",
            "Привет 說明了 здравствуйте",
        ] {
            assert_eq!(to_tw(s), s, "{s}");
        }
    }

    #[test]
    fn to_simplified_is_unchanged_for_the_same_words() {
        assert_eq!(to_cn("裡面包含三個檔案"), "里面包含三个档案");
        assert_eq!(to_cn("是不是只要按一下"), "是不是只要按一下");
        assert_eq!(to_cn("帳戶與帳單"), "帐户与帐单");
    }
}
