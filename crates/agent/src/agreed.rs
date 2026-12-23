// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Whether a caller said yes to a time they were asked about. The model says so
//! too, and has taken a name or a mumble for a yes; both have to agree before
//! anything counts as settled. The words of every language are read together: a
//! yes that is in none of the lists costs one question more, never a booking.

use std::sync::LazyLock;

use chrono::NaiveDateTime;

use crate::urgency::{fold_compact, fold_spaced};

/// Yes, as words of their own. Bare sounds ("mm", 嗯) are none.
const YES: &[&str] = &[
    // en
    "yes", "yeah", "yep", "yup", "sure", "ok", "okay", "right", "correct", "perfect", "great", "fine", "good", "sounds good", "works", "absolutely",
    "definitely", "of course", "deal", "alright", "all right", "go ahead", "please do", "book it", "confirmed", "exactly", "excellent", "lovely",
    "brilliant", "wonderful", "cool", "see you then", "that's it", "that's the one",
    // es
    "vale", "claro", "perfecto", "de acuerdo", "está bien", "correcto", "me va bien", "me viene bien", "me sirve", "me parece bien", "exacto",
    "exactamente", "genial", "por supuesto", "listo", "adelante", "conforme", "estupendo", "dale", "así es", "eso es", "sí claro", "sí perfecto",
    "sí por favor", "sí gracias", "sí quiero", "sí señor", "sí señora", "sí ese", "sí está",
    // fr
    "oui", "ouais", "d'accord", "parfait", "ça marche", "ça me va", "ça me convient", "c'est bon", "très bien", "entendu", "exact", "exactement",
    "volontiers", "bien sûr", "impeccable", "nickel", "c'est ça", "c'est bien ça", "avec plaisir", "ça roule", "c'est noté", "tout à fait",
    // de
    "ja", "jawohl", "jep", "genau", "passt", "gerne", "gern", "gut", "in ordnung", "einverstanden", "perfekt", "richtig", "stimmt", "klar", "super", "prima",
    "abgemacht", "freilich",
    // pt
    "sim", "isso", "isso mesmo", "pode ser", "pode marcar", "perfeito", "certo", "combinado", "ótimo", "está bem", "tá bem", "tá bom", "beleza", "confirmo",
    "confirmado", "fechado", "com certeza", "exato", "de acordo", "tudo bem",
    // it, nl, sv, pl, cs, ru, uk, el, he
    "va bene", "perfetto", "esatto", "ottimo", "giusto", "certamente", "volentieri", "akkoord", "klopt", "goed", "graag", "tak", "dobrze", "pasuje", "zgoda",
    "jasne", "ano", "dobře", "да", "хорошо", "подходит", "ладно", "конечно", "верно", "правильно", "отлично", "договорились", "согласен", "согласна",
    "добре", "гаразд", "ναι", "εντάξει", "כן", "בסדר",
    // vi, id, ms, fil, tr, ar, hi
    "vâng", "được", "đồng ý", "đúng rồi", "đúng", "chốt", "nhất trí", "iya", "boleh", "baik", "setuju", "betul", "oke", "benar", "cocok", "sige", "opo", "evet",
    "tamam", "olur", "uygun", "doğru", "kesinlikle", "نعم", "ايوه", "أيوة", "تمام", "موافق", "حسنا", "أكيد", "صحيح", "ماشي", "طيب", "بالتأكيد", "हाँ", "हां", "जी",
    "ठीक", "सही", "बिल्कुल",
    // ko
    "네", "넵", "네네", "예", "응", "그래", "그래요", "오케이", "좋아", "좋아요", "좋습니다", "좋죠", "좋네요", "맞아", "맞아요", "맞습니다", "괜찮아", "괜찮아요", "괜찮습니다",
    "물론", "물론이죠", "당연하지", "돼요", "됩니다", "알겠습니다", "알겠어요", "그럼요", "그렇게 해", "그렇게 해요", "그렇게 해 주세요", "그렇게 해주세요",
];

/// Yes in scripts that put no space between words.
const YES_GLUED: &[&str] = &[
    "好", "對", "可以", "沒問題", "沒錯", "是的", "是啊", "是呀", "當然", "確定", "就這樣", "就這個", "就那個", "行啊", "行吧", "行呀", "行喔", "那就約", "那就訂", "就約", "就訂",
    "係呀", "係啊", "得呀", "得啊", "冇問題", "啱", "はい", "ええ", "うん", "お願いします", "お願いいたします", "それで", "了解", "承知", "かしこまり", "分かりました", "わかりました",
    "いいよ", "いいです", "いいね", "大丈夫", "オッケー", "オーケー", "そうです", "合ってます", "合っています", "もちろん", "ぜひ", "โอเค", "ตกลง", "ได้ครับ", "ได้ค่ะ", "ได้เลย", "ใช่",
    "ถูกต้อง",
];

/// Yes when it is all of a sentence.
const YES_ALONE: &[&str] = &["是", "行", "得", "係", "要", "sí", "sí sí", "ok", "콜", "ได้"];

/// What has a yes in it and is none: taken out first.
const NO_YES: &[&str] = &[
    "not sure", "make sure", "to be sure", "not right", "right now", "not good", "good morning", "good afternoon", "good evening", "good day", "good one", "great day", "great one", "great evening", "mach's gut", "not ok",
    "not okay", "not fine", "not correct", "not works", "never works", "yes but", "yeah but", "ok but", "okay but", "no está bien", "no me va bien",
    "no me viene bien", "no me sirve", "no es correcto", "sí pero", "pas d'accord", "pas parfait", "pas exact", "oui mais", "nicht gut", "nicht richtig",
    "nicht klar", "nicht in ordnung", "stimmt nicht", "passt nicht", "passt mir nicht", "passt das nicht", "ja aber", "não está bem", "não pode ser", "não certo",
    "sim mas", "não tudo bem", "non va bene", "не подходит", "не хорошо", "не верно", "không được", "được không", "chưa được", "không đúng", "đúng không", "tidak boleh",
    "tidak baik", "tidak cocok", "uygun değil", "olur mu", "uygun mu", "مش تمام", "ठीक नहीं", "सही नहीं", "안 좋아", "안 좋아요", "안 돼요", "안 됩니다",
];

const NO_YES_GLUED: &[&str] = &[
    "不好意思", "你好", "您好", "不好", "好嗎", "好不好", "好像", "好奇", "好久", "好多", "好幾", "最好", "比較好", "更好", "哪個好", "愛好", "不可以", "可不可以", "可以嗎", "不行", "不對",
    "對不起", "對不對", "對嗎", "對了", "對方", "對面", "對於", "沒問題嗎", "不確定", "不是的", "是不是", "唔啱", "唔得", "唔係", "いいえ", "ううん", "ええと", "ええっと", "よくない",
    "いいですか", "大丈夫ですか", "大丈夫じゃ", "大丈夫でしょうか", "そうですか", "そうですね", "よろしくお願い", "宜しくお願い", "お願いできますか", "それでは", "ไม่ได้", "ไม่ใช่", "ใช่ไหม", "ได้ไหม",
    "ไม่โอเค", "ไม่ตกลง", "ไม่ถูกต้อง",
];

/// They will see, or do not know yet: no yes, whatever else is in it.
const LATER: &[&str] = &[
    "not sure", "maybe", "let me check", "let me think", "think about it", "i don't know", "i'll see", "lo pienso", "pensarlo", "no lo sé", "no sé", "quizás", "quizá", "tal vez",
    "a lo mejor", "réfléchir", "pas sûr", "pas sûre", "peut-être", "je ne sais pas", "je sais pas", "vielleicht", "überlegen", "überlege", "nicht sicher",
    "weiß nicht", "vou pensar", "não sei", "talvez", "não tenho certeza", "forse", "non lo so", "может быть", "не знаю", "để xem", "chưa biết", "mungkin", "belki", "bilmiyorum",
    "ربما", "शायद", "글쎄요", "글쎄",
];

const LATER_GLUED: &[&str] = &[
    "再想", "再看看", "考慮", "不確定", "不一定", "不知道", "考え", "検討", "わからない", "分からない", "分かりません", "わかりません", "생각해볼", "생각해보", "모르겠", "확인해볼", "ขอคิดดู", "ไม่แน่ใจ",
    "ยังไม่รู้",
];

const NO: &[&str] = &[
    "no", "nope", "not", "doesn't work", "can't", "tampoco", "non", "pas", "nein", "nicht", "kein", "não", "нет", "không", "tidak", "hayır", "nie", "नहीं", "لا",
    "아니", "아니요", "아뇨", "안 돼", "안 돼요", "안 됩니다",
];

const NO_GLUED: &[&str] = &["不行", "不要", "不用", "不可以", "不對", "不方便", "沒辦法", "算了", "唔得", "唔啱", "いいえ", "だめ", "ダメ", "無理", "都合が悪", "안돼", "안됩", "ไม่ได้", "ไม่ใช่"];

/// Goodbyes of people who do not come to the end of a sentence with one: read in
/// the last words only, beside [`crate::gemini_live::caller_wraps_up`].
const PARTING: &[&str] = &[
    "bye", "goodbye", "see you", "talk soon", "talk later", "talk to you", "catch you", "have a great", "have a good", "have a nice", "take care", "adiós", "hasta luego",
    "hasta pronto", "hablamos", "chao", "cuídate", "nos vemos", "au revoir", "à bientôt", "à plus", "bonne journée", "bonne soirée", "tschüss", "tschau", "ciao",
    "auf wiederhören", "auf wiedersehen", "mach's gut", "bis dann", "bis bald", "schönen tag", "tchau", "até logo", "até mais", "até breve", "um abraço", "chào em", "chào anh", "chào chị",
    "chào cháu", "chào bác", "tạm biệt", "cúp máy", "끊을게", "끊을게요", "끊겠습니다", "들어가세요", "안녕히 계세요", "잘 있어", "잘 있어라", "수고하세요",
];

const PARTING_GLUED: &[&str] = &[
    "再見", "再會", "拜拜", "掰掰", "拜啦", "掰啦", "先掛", "先這樣", "就這樣啦", "到時候見", "失礼いたします", "失礼します", "じゃあね", "じゃあまた", "またね", "さようなら", "ではまた",
    "ขอบคุณครับสวัสดี", "ลาก่อน", "แค่นี้นะ",
];

struct Lists {
    words: Vec<String>,
    glued: Vec<String>,
}

impl Lists {
    fn of(words: &[&str], glued: &[&str]) -> Self {
        Self { words: words.iter().map(|w| fold_spaced(w)).collect(), glued: glued.iter().map(|w| fold_compact(w)).collect() }
    }

    fn is_in(&self, s: &Sentence) -> bool {
        self.words.iter().any(|w| s.spaced.contains(w.as_str())) || self.glued.iter().any(|w| s.compact.contains(w.as_str()))
    }
}

static YES_LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(YES, YES_GLUED));
static NO_YES_LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(NO_YES, NO_YES_GLUED));
static LATER_LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(LATER, LATER_GLUED));
static NO_LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(NO, NO_GLUED));
static PARTING_LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(PARTING, PARTING_GLUED));

struct Sentence {
    text: String,
    spaced: String,
    compact: String,
    asks: bool,
}

/// The sentences of `text`; a comma ends none, except that what stands before
/// it is read on its own too ([`YES_ALONE`]).
fn sentences(text: &str) -> Vec<Sentence> {
    text.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';'])
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .map(|s| Sentence {
            text: s.to_string(),
            spaced: fold_spaced(s),
            compact: fold_compact(s),
            asks: s.trim_end().ends_with(['?', '？', '؟']) || s.trim_end_matches(|c: char| !c.is_alphanumeric()).ends_with(['嗎', '吗', '呢']),
        })
        .collect()
}

fn says_yes(s: &Sentence) -> bool {
    let alone = |part: &str| YES_ALONE.iter().any(|w| fold_compact(w) == fold_compact(part));
    if s.text.split([',', '，', '、', ' ']).next().is_some_and(alone) || alone(&s.text) {
        return true;
    }
    let mut left = Sentence { text: String::new(), spaced: s.spaced.clone(), compact: s.compact.clone(), asks: false };
    for w in &NO_YES_LISTS.words {
        left.spaced = left.spaced.replace(w.as_str(), " ");
    }
    for w in &NO_YES_LISTS.glued {
        left.compact = left.compact.replace(w.as_str(), " ");
    }
    YES_LISTS.is_in(&left)
}

/// The caller agreed to `at`. `turns`: what they said since they were asked
/// about it, the first first; the latest turn that says anything decides.
/// `others`: the other times they were told of. `only`: this is the one they
/// were asked about last, so a bare yes is about it; else they have to name it.
pub fn agrees(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], only: bool) -> bool {
    for turn in turns.iter().rev() {
        let said = sentences(turn);
        if said.iter().any(|s| LATER_LISTS.is_in(s)) {
            return false;
        }
        let told = || said.iter().filter(|s| !s.asks);
        if told().any(|s| crate::booking::speaks_of(&s.text, at, others) && (says_yes(s) || !NO_LISTS.is_in(s))) {
            return true;
        }
        if told().any(says_yes) {
            let another = others.iter().any(|o| {
                let rest: Vec<NaiveDateTime> = others.iter().copied().filter(|t| t != o).chain([at]).collect();
                told().any(|s| crate::booking::speaks_of(&s.text, *o, &rest))
            });
            return only && !another;
        }
        if said.iter().any(|s| NO_LISTS.is_in(s)) {
            return false;
        }
    }
    false
}

/// `said`, all of the caller's words, ends with a goodbye: they were done, not
/// cut off.
pub fn took_leave(said: &str) -> bool {
    let last: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    last.last().is_some_and(|line| crate::gemini_live::caller_wraps_up(line) || PARTING_LISTS.is_in(&Sentence { text: String::new(), spaced: fold_spaced(line), compact: fold_compact(line), asks: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// January 2030; the 7th is a Monday.
    fn at(day: u32, hour: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2030, 1, day).unwrap().and_hms_opt(hour, 0, 0).unwrap()
    }

    fn yes(text: &str) -> bool {
        agrees(&[text], at(7, 10), &[], true)
    }

    #[test]
    fn a_yes_is_one_in_every_language() {
        for text in [
            "好啊，那就這樣。", "對對對，就這個時間。", "可以，沒問題", "是的。", "行", "嗯，好", "好的，谢谢", "係呀，冇問題", "はい、それでお願いします。", "うん、大丈夫", "承知いたしました。", "네, 맞아요.",
            "응 좋아", "네, 그렇게 해 주세요", "Yes, that's right.", "Yeah, works for me", "Sounds good, thanks.", "OK!", "Sí, perfecto.", "Sí.", "Vale, me va bien", "Bueno, está bien", "Oui, c'est bien ça.",
            "D'accord, parfait", "Ça marche", "Ja, genau.", "Passt, danke", "Alles klar", "Sim, pode marcar.", "Isso mesmo", "Combinado, obrigado", "Va bene, perfetto", "Да, хорошо", "Dạ được ạ. Thế thì chốt cho em nhé.",
            "ครับ ตกลง", "ได้ค่ะ", "Iya, boleh", "نعم، تمام", "हाँ, ठीक है", "Evet, uygun", "Tak, dobrze",
        ] {
            assert!(yes(text), "{text}");
        }
    }

    #[test]
    fn a_name_a_number_a_mumble_or_a_doubt_is_none() {
        for text in [
            "陳小美。", "您已經", "嗯", "我是陳小美", "0900 000 123", "你好", "不好意思，請再說一次", "可以嗎？", "好嗎", "不行欸", "我再想想好了", "不確定耶", "對不起我沒聽清楚", "김민수요.", "글쎄요", "잘 모르겠어요",
            "010 0000 0000", "田中と申します。よろしくお願いします。", "ええと", "いいえ", "ちょっと考えます", "It's Alex Lee.", "Mm-hmm", "Good morning", "I'm not sure", "Is that ok?", "Yes, but could it be later",
            "Let me check, okay", "Soy Juan Pérez.", "No sé si puedo", "No me viene bien", "Lo pienso", "C'est Claire Martin.", "Je ne sais pas", "Pas d'accord", "Hier ist Max Mustermann.", "Guten Tag", "Passt nicht",
            "Weiß nicht", "Aqui é a Ana Souza.", "Não sei", "Talvez", "Không được", "Được không?", "Belki", "Lan ạ", "", "...",
        ] {
            assert!(!yes(text), "{text}");
        }
    }

    /// With several times told, a bare yes is about none of them; the one they
    /// name is meant.
    #[test]
    fn of_several_times_the_one_they_name_is_meant() {
        let (ten, two) = (at(7, 10), at(8, 14));
        for text in ["好，那就星期二", "週二下午兩點好了", "火曜でお願いします", "화요일 오후 두 시요", "Tuesday at two, please", "El martes, por favor", "Plutôt mardi", "Dann Dienstag um 14 Uhr", "Terça às duas"] {
            assert!(agrees(&[text], two, &[ten], false), "{text}");
            assert!(!agrees(&[text], ten, &[two], true), "{text}");
        }
        for text in ["還是請他再跟我確認，看選哪一個時段比較好", "好，那就麻煩你了", "はい、よろしくお願いいたします。", "Yes, let him pick", "Sí, que elija él"] {
            assert!(!agrees(&[text], two, &[ten], false) && !agrees(&[text], ten, &[two], false), "{text}");
        }
        assert!(!agrees(&["星期二不行"], two, &[ten], true) && !agrees(&["星期二可以嗎？"], two, &[ten], false));
    }

    #[test]
    fn the_last_word_on_it_counts() {
        assert!(agrees(&["不行", "啊，可以，好"], at(7, 10), &[], true));
        assert!(!agrees(&["好", "不行，那天沒辦法"], at(7, 10), &[], true));
        assert!(agrees(&["對", "陳小美"], at(7, 10), &[], true), "a name after it takes nothing back");
        assert!(!agrees(&[], at(7, 10), &[], true));
    }

    #[test]
    fn a_goodbye_ends_the_talk_in_every_language() {
        for text in [
            "好喔，到時候見啦。拜拜。", "再請他跟我聯絡。再會。", "じゃあまた連絡するよ。じゃあね。", "はい、失礼いたします。", "그럼 끊을게요.", "Have a great day.", "Catch you later.", "Muchas gracias. Hablamos luego.", "Bonne journée !",
            "Mach's gut.", "Um abraço, tchau", "Bác chào cháu.",
        ] {
            assert!(took_leave(text), "{text}");
        }
        for text in ["好，那我", "월요일은", "And then we could", "Pero es que", "Je voulais dire que", "Und dann noch", "E também", ""] {
            assert!(!took_leave(text), "{text}");
        }
        assert!(!took_leave("bye\n欸等一下，那個時間"), "only the last words");
    }
}
