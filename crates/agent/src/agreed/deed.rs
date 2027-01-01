// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "I accept", 「同意」, 「承諾します」: the answer to an offer said with a verb. Asked "這次同意嗎？"
//! on a card, the owner typed 「同意」 and it was no answer. What the cards themselves say
//! ([`crate::errands::universal::card_deeds`]) is taken from them.

use super::*;

/// How it begins, folded, beside the words of the cards.
const ACCEPTS: &[&str] = &[
    "agree", "approv", "accept", "acept", "aprueb", "aprob", "aprov", "aceit", "accett", "approuv", "akzept", "genehmig", "akcept", "akkoord", "onayl", "kabul", "setuju", "terima", "принима", "приня", "одобря", "одобр", "соглас", "погодж", "приймаю", "приемам", "وافق", "اوافق", "نوافق", "موافق", "اقبل", "قبلت", "स्वीकार", "मंजूर",
];
const ACCEPTS_PHRASES: &[&str] = &["đồng ý", "chấp nhận", "angenommen", "zugestimmt", "nehme an", "nehm an", "stimme zu", "stimme dem zu"];
const ACCEPTS_GLUED: &[&str] = &["接受", "同意", "贊成", "批准", "核准", "答應", "允許", "承諾", "了承", "承認", "賛成", "受けます", "受ける", "동의", "승낙", "찬성", "승인", "수용", "ยอมรับ", "เห็นด้วย", "อนุมัติ", "รับข้อเสนอ"];
/// Nothing else is said.
const ACCEPTS_ALONE: &[&str] = &["可", "准", "成", "行", "好", "要", "收", "可行", "照辦", "OKです"];
const DECLINES: &[&str] = &["reject", "refus", "declin", "disagree", "disapprov", "rechaz", "rechac", "rifiut", "ablehn", "abgelehn", "recus", "odrzuc", "odmaw", "отказ", "отклон", "відмов", "reddet", "reddedi", "tolak", "menolak", "رفض", "ارفض", "अस्वीकार"];
const DECLINES_PHRASES: &[&str] = &["từ chối", "lehne ab", "lehn ab"];
const DECLINES_GLUED: &[&str] = &["拒絕", "不接受", "不同意", "不贊成", "不答應", "不批准", "回絕", "推掉", "断り", "断る", "断って", "お断り", "辞退", "거절", "거부", "사양", "ปฏิเสธ", "ไม่ตกลง", "ไม่ยอมรับ", "ไม่รับ", "ไม่เห็นด้วย"];

/// Who says it, before the verb.
const WHO: &[&str] = &["i", "we", "yo", "lo", "la", "le", "j", "je", "nous", "l", "ich", "wir", "eu", "nos", "io", "ik", "wij", "я", "мы", "ми", "انا", "toi", "minh", "saya", "aku", "have", "ai", "avons", "habe", "haben", "hereby", "gladly", "can", "will", "ll", "n", "don", "doesn", "won", "मैं", "मुझे"];
/// What is accepted, after it.
const WHAT: &[&str] = &[
    "offer", "offers", "price", "proposal", "time", "terms", "conditions", "deal", "their", "these", "those", "it", "him", "her", "them", "all", "no", "oferta", "precio", "propuesta", "condiciones", "offre", "prix", "proposition", "angebot", "preis", "vorschlag", "an", "ab", "zu", "dem", "ihr", "proposta", "preco", "condicoes",
    "العرض", "عليه", "السعر", "euros", "euro", "dollars", "dollar", "usd", "eur", "twd", "jpy", "krw", "gbp", "है", "करता", "करती", "हूँ", "हूं",
];
const WHAT_GLUED: &[&str] = &[
    "します", "しました", "いたします", "致します", "です", "する", "で", "お願いします", "お願い", "ください", "합니다", "합니다요", "했습니다", "해요", "해", "할게요", "할게", "할래요", "하겠습니다", "하죠", "함", "입니다", "이요", "요", "드립니다", "해주세요", "이번", "이", "제안", "가격", "네", "這個", "這次", "此", "提議", "提案", "價格", "價錢", "價", "方案", "條件", "他們", "對方",
    "他", "你", "您", "的", "時間", "安排", "謝謝", "元", "塊", "點", "份", "個", "盒", "ข้อเสนอ", "ราคา", "นี้", "คะ", "นะ", "เลย", "แล้ว", "ผม", "ฉัน", "我", "本人", "ok", "この", "その", "内容",
];
/// Right after it: not so.
const NOT_SO: &[&str] = &["不", "ません", "ない", "なかった", "안", "않", "못", "ไม่"];

/// As it is: no change. The longer ones first.
const NO_CHANGE: &[&str] = &[
    "不用改", "不必改", "不要改", "不需要改", "別改", "别改", "不改", "不用換", "不用换", "不換", "不换", "不用更改", "不用調整", "変更なし", "変更は不要", "変更しない", "変えなくて", "변경 없이", "변경 없", "바꾸지", "안 바꿔", "no changes", "no change", "without changes", "without any change", "don't change", "do not change",
    "sin cambios", "sin cambiar", "no cambies", "no cambie", "sans changement", "ne change rien", "ne changez rien", "keine änderungen", "keine änderung", "nichts ändern", "nicht ändern", "ohne änderung", "sem mudanças", "sem mudança", "não muda", "não mude", "ไม่ต้องเปลี่ยน", "ไม่เปลี่ยน", "بدون تغيير", "لا تغير", "không đổi", "không cần đổi", "không thay đổi", "без изменений", "не меняй", "ничего не меняй",
    "sooner rather than later", "rather good", "see you later", "talk later", "tot later",
];
/// `text` in small letters without "no changes" and the like.
pub(super) fn but_no_change(text: &str) -> String {
    NO_CHANGE.iter().fold(text.to_lowercase(), |t, w| t.replace(w, " "))
}

struct Deeds {
    stems: Vec<String>,
    phrases: Vec<String>,
    glued: Vec<String>,
}

impl Deeds {
    fn of(card: Vec<&str>, stems: &[&str], phrases: &[&str], more: &[&str]) -> Self {
        let has_spaces = |w: &str| !w.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3));
        let (words, joined): (Vec<&str>, Vec<&str>) = card.into_iter().partition(|w| has_spaces(w));
        Self {
            stems: words.into_iter().map(stem).chain(stems.iter().map(|w| fold_compact(w))).collect(),
            phrases: phrases.iter().map(|w| fold_spaced(w)).collect(),
            glued: glued(&[more, &joined[..]].concat()),
        }
    }
}

struct All {
    yes: Deeds,
    no: Deeds,
    alone: Vec<String>,
    who: std::collections::HashSet<String>,
    what: std::collections::HashSet<String>,
    what_glued: Vec<String>,
    not_so: Vec<String>,
}

static DEEDS: LazyLock<All> = LazyLock::new(|| {
    let card = crate::errands::universal::card_deeds();
    All {
        yes: Deeds::of(card.iter().map(|(yes, _)| *yes).collect(), ACCEPTS, ACCEPTS_PHRASES, ACCEPTS_GLUED),
        no: Deeds::of(card.iter().map(|(_, no)| *no).collect(), DECLINES, DECLINES_PHRASES, DECLINES_GLUED),
        alone: ACCEPTS_ALONE.iter().map(|w| fold_compact(w)).collect(),
        who: words(&[WHO, LEAD]),
        what: words(&[WHAT]),
        what_glued: glued(WHAT_GLUED),
        not_so: NOT_SO.iter().map(|w| fold_compact(w)).collect(),
    }
});

/// The word on a card without the ending it bends at: "Aceptar" is "acepto" too.
fn stem(word: &str) -> String {
    let w = fold_compact(word);
    let cut = ["ar", "er", "ir", "en", "ه"].iter().find_map(|end| w.strip_suffix(end)).filter(|s| s.chars().count() >= 4);
    cut.map_or(w.clone(), str::to_string)
}

/// A thumb up or down, a tick or a cross, and no word.
pub(super) fn sign(text: &str) -> Option<bool> {
    if text.chars().any(char::is_alphanumeric) {
        return None;
    }
    let has = |list: &[char]| text.chars().any(|c| list.contains(&c));
    match (has(&['👍', '👌', '✅', '✔', '☑', '🙆', '⭕', '🆗']), has(&['👎', '❌', '✖', '🙅', '🚫', '✗'])) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// `clause` accepts or declines in so many words, and has nothing unknown in it.
pub(super) fn done(clause: &str) -> Option<bool> {
    // "Accept: two boxes": the button typed out.
    let clause = clause.split_once([':', '：']).filter(|(head, _)| !head.chars().any(char::is_numeric)).map_or(clause, |(head, _)| head);
    let joined = clause.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3));
    if joined { done_glued(clause) } else { done_spaced(clause) }
}

fn done_glued(clause: &str) -> Option<bool> {
    let (d, w) = (&*DEEDS, &*WORDS);
    let number = |c: char| c.is_numeric() || "零一二兩三四五六七八九十百千萬两万億亿".contains(c);
    let all = fold_compact(clause);
    if d.alone.contains(&all) {
        return Some(true);
    }
    let mut text = all.as_str();
    loop {
        for (deeds, yes) in [(&d.no, false), (&d.yes, true)] {
            let Some(rest) = begins(text, &deeds.glued) else { continue };
            if rest.chars().count() <= 6 && d.not_so.iter().any(|n| rest.contains(n.as_str())) {
                return yes.then_some(false);
            }
            let rest: String = rest.chars().filter(|c| !number(*c)).collect();
            return all_of(&rest, &[&d.what_glued, &w.fillers, &w.goes_on, &deeds.glued]).then_some(yes);
        }
        match begins(text, &w.fillers).or_else(|| begins(text, &d.what_glued)) {
            Some(next) => text = next,
            None => return None,
        }
    }
}

fn done_spaced(clause: &str) -> Option<bool> {
    let (d, w) = (&*DEEDS, &*WORDS);
    let spaced = fold_spaced(clause);
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let bends = |t: &str, stem: &String| t.strip_prefix(stem.as_str()).is_some_and(|end| end.chars().count() <= 8);
    let plain = |t: &&str| d.who.contains(*t) || d.what.contains(*t) || w.light.contains(*t) || w.yes_light.contains(*t) || t.chars().all(char::is_numeric);
    // "Nehme ich an", "stimme dem zu": the end of the verb comes last.
    let apart = |verb: &str, end: &str| list.iter().any(|t| *t == verb) && list.last() == Some(&end);
    let found = |deeds: &Deeds, apart: bool| {
        apart || deeds.phrases.iter().any(|p| spaced.contains(p.as_str())) || list.iter().any(|t| deeds.stems.iter().any(|s| bends(t, s)))
    };
    let no = found(&d.no, apart("lehne", "ab"));
    let yes = !no && found(&d.yes, apart("nehme", "an") || apart("stimme", "zu"));
    if !(no || yes) {
        return None;
    }
    let deeds = if no { &d.no } else { &d.yes };
    let of_it = |t: &&str| {
        ["nehme", "nehm", "stimme", "lehne", "lehn"].contains(t) || deeds.stems.iter().any(|s| bends(t, s)) || deeds.phrases.iter().any(|p| p.split_whitespace().any(|w| w == *t))
    };
    let denied = w.no.is_in(&spaced, "");
    let rest = list.iter().filter(|t| !of_it(t)).filter(|t| !(denied && w.no.words.iter().any(|n| n.trim() == **t))).all(|t| plain(t));
    match (rest, denied) {
        (false, _) => None,
        // "I do not refuse" says nothing yet.
        (true, true) => yes.then_some(false),
        (true, false) => Some(yes),
    }
}