// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Whether a caller said yes to a time they were asked about. The model says so
//! too, and has taken a name or a mumble for a yes; both have to agree before
//! anything counts as settled. A yes that is not recognized costs one question
//! more, never a booking.
//!
//! A word like 好, 對 or "good" sits in all sorts of sentences (好朋友, 對方, "my
//! good friend"). A list of such words to leave out never ends, so it is the
//! other way round: a clause is taken apart, and it is a yes only when the word
//! stands where an answer stands and nothing unknown goes with it. The time
//! itself, fillers and thanks are known; anything else is asked about again. The same
//! goes for what stands beside that clause ([`shape`]).

use std::sync::LazyLock;

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::booking::{cut_time, is_time_word, names_beyond, names_day_and_hour, names_exactly, same_hour, speaks_of, speaks_of_another, speaks_of_moving, wants_cancel, wants_move};
use self::shape::{Shape, To};
use crate::locale::Lang;
use crate::urgency::{fold_compact, fold_spaced};

mod about;
pub mod at_once;
mod deed;
mod shape;
mod tongues;

/// Yes when a clause begins with it, whatever follows.
const YES_FIRST: &[&str] = &[
    "yes", "yeah", "yep", "yup", "ok", "okay", "sure", "all right", "alright", "absolutely", "definitely", "certainly", "exactly", "oui", "ouais", "jawohl", "jep", "genau",
    "haan ji", "haan haan", "theek hai", "thik hai", "órale", "네", "넵", "네네", "예", "예예", "응", "응응", "그래", "그래요", "오케이",
];

/// The same, but in one language only: elsewhere it is a card in a phone or
/// somebody's name. On a call held in another language, or one that is not known,
/// nothing unknown may follow.
const YES_FIRST_IN: &[(&str, Lang)] = &[("ja", Lang::De), ("sim", Lang::Pt)];
/// After one of these it is no yes in any language: "Ja speaking", "SIM card".
const NAMED: &[&str] = &["said", "says", "told", "asked", "here", "speaking", "calling", "called", "from", "san", "wants", "card", "kart", "karte", "kaart", "karta", "kort"];

/// Somebody else's words: "Ja said ten is fine", "my wife says sounds good".
const REPORTS: &[&str] = &["said", "says", "told", "thinks", "sagt", "sagte", "gesagt", "meint", "meinte", "dice", "dijo", "dicen", "dit", "disse", "diz", "falou", "zei", "zegt", "detto"];
const REPORTS_WITH: &[&str] = &["has", "had", "have", "hat", "ha", "a", "just", "already", "heeft"];
const SELF: &[&str] = &["i", "we", "ich", "wir", "je", "j", "nous", "on", "yo", "eu", "ai", "as", "wie", "habe", "hab", "ho", "ik"];

/// 네 that is "your".
const YOUR: &[&str] = &["네 친구", "네 이름", "네 전화", "네 번호"];

/// Said before the answer itself.
const LEAD: &[&str] = &[
    "oh", "ah", "um", "uh", "er", "eh", "hm", "hmm", "mm", "jo", "joa", "well", "so", "and", "then", "bueno", "pues", "ay", "ben", "bah", "euh", "alors", "et", "ach", "also", "na", "ahm", "und", "dann", "bom", "entao", "e",
    "아", "어", "음", "그럼", "그러면", "저", "저기", "저는", "그",
];

/// Yes wherever it is in a clause that does not say no.
const YES: &[&str] = &[
    // en
    "perfect", "sounds good", "sounds great", "sounds fine", "of course", "go ahead", "please do", "book it", "book that", "book me in", "see you then", "that's it", "that's the one", "works for me",
    "works for us", "works for him", "works for her", "good for me", "fine by me", "fine with me", "ok with me", "i can make it", "i can do that", "i'll be there", "i'll take it", "i'll take that", "let's do it",
    "let's do that", "let's go with that", "that'll work", "that will work", "that works", "count me in", "can lah", "spot on", "bang on", "that's the one", "that is the one", "you got it", "you've got it", "exactly right", "go for it",
    // es
    "perfecto", "de acuerdo", "está bien", "me va bien", "me viene bien", "me sirve", "me queda bien", "me parece bien", "me parece perfecto", "por supuesto", "así es", "eso es", "claro que sí", "ahí estaré", "allí estaré", "eso mismo", "tal cual", "me queda súper", "me queda perfecto", "me viene bárbaro", "me viene genial",
    // fr
    "d'accord", "parfait", "ça marche", "ça me va", "ça me convient", "c'est bon", "bien sûr", "c'est ça", "c'est bien ça", "avec plaisir", "ça roule", "c'est noté", "tout à fait", "je confirme", "volontiers", "je serai là", "ça m'ira", "ça m'irait", "ça nous va",
    // de
    "in ordnung", "einverstanden", "passt mir", "das passt", "passt gut", "alles klar", "geht klar", "klingt gut", "hört sich gut an", "so machen wir", "machen wir so", "perfekt", "abgemacht", "auf jeden fall", "sehr gerne",
    "das stimmt", "ich bestätige", "natürlich", "selbstverständlich", "bin dabei", "das geht", "passt genau", "passt perfekt", "passt super", "passt wunderbar", "passt mir wunderbar", "passt prima", "genau so", "ganz genau", "ganz richtig", "stimmt genau", "stimmt so",
    // pt
    "isso mesmo", "pode sim", "tudo bem", "muito bem", "pode marcar", "pode agendar", "pode confirmar", "perfeito", "combinado", "está bem", "tá bem", "tá bom", "está bom", "está ótimo", "com certeza", "de acordo", "tudo certo", "fica bom", "fica ótimo",
    "claro que sim", "serve para mim", "para mim serve", "confirmo", "estarei lá", "serve perfeitamente", "confirma sim",
];

/// Yes by itself, and with the time as much a question.
const YES_WITHOUT_TIME: &[&str] = &["pode ser"];

/// Yes when nothing unknown goes with it: "ماشي" is "going" as well, "जी" comes
/// after a name.
const YES_ALONE: &[&str] = &["ماشي", "जी"];

/// Yes with a "no" in it; taken out before a no is looked for.
const YES_WITH_NO: &[&str] = &[
    "no problem", "no problem at all", "not a problem", "not a problem at all", "why not", "no doubt", "sin problema", "ningún problema", "no hay problema", "no hay ningún problema", "por qué no", "pas de problème", "aucun problème", "sans problème",
    "pas de souci", "pourquoi pas", "kein problem", "gar kein problem", "warum nicht", "sem problema", "não tem problema", "nenhum problema", "por que não", "non c'è problema", "nessun problema", "нет проблем", "без проблем", "không vấn đề gì", "không sao",
    "gak masalah", "nggak masalah", "tak masalah", "tak ada masalah", "ما في مشكلة", "ما فيه مشكلة", "कोई बात नहीं", "कोई दिक्कत नहीं", "कोई समस्या नहीं", "sorun değil", "sorun yok", "problem yok", "немає проблем", "без проблем",
    "tidak masalah", "tidak apa-apa", "لا مشكلة", "문제 없어요", "문제없어요", "문제 없습니다", "문제없습니다", "geen probleem", "nie ma problemu",
];
const YES_WITH_NO_GLUED: &[&str] = &["沒問題", "沒有問題", "沒有什麼問題", "沒啥問題", "沒錯", "冇問題", "問題ない", "問題ありません", "問題ございません", "間違いない", "間違いありません", "ไม่มีปัญหา"];

/// Yes when all else in the clause is the time or in [`LIGHT`].
const YES_LIGHT: &[&str] = &[
    "right", "correct", "great", "fine", "good", "works", "work", "excellent", "lovely", "brilliant", "wonderful", "cool", "confirmed", "confirm", "free", "available", "convenient", "deal", "super", "sure", "ok", "okay",
    "vale", "claro", "correcto", "exacto", "exactamente", "genial", "listo", "adelante", "conforme", "estupendo", "dale", "confirmado", "bien", "disponible", "libre", "sirve", "queda", "va",
    "exact", "exactement", "impeccable", "nickel", "entendu", "dispo", "convient", "marche", "ok", "gern", "gerne", "gut", "passt", "basst", "richtig", "stimmt", "klar", "prima", "freilich", "bestätigt", "frei", "toll", "geht", "geit",
    "isso", "certo", "ótimo", "beleza", "fechado", "exato", "livre", "disponível", "posso",
];

/// Yes in other languages and Korean: only in a clause of a few words, there is
/// no telling what else a longer one says. A word that says no in another language
/// is not here: Polish "tak" is a Malay "not", Czech "ano" a Filipino "what?".
const YES_SHORT: &[&str] = &[
    // ko
    "좋아", "좋아요", "좋습니다", "좋죠", "좋네요", "맞아", "맞아요", "맞습니다", "괜찮아", "괜찮아요", "괜찮네", "괜찮네요", "괜찮습니다", "괜찮을 것 같아요", "물론", "물론이죠", "당연하지", "당연하죠", "돼요", "됩니다", "알겠습니다", "알겠어요", "그럼요", "그렇게 해",
    "그렇게 해요", "그렇게 해 주세요", "그렇게 해주세요", "그렇게 할게요", "가능해요", "가능합니다", "그걸로 해 주세요", "그걸로 해주세요", "부탁드려요", "부탁드립니다",
    // it, nl, sv, pl, cs, ru, uk, el, he
    "va bene", "perfetto", "esatto", "ottimo", "giusto", "certo", "certamente", "volentieri", "akkoord", "klopt", "goed", "graag", "dobrze", "pasuje", "zgoda", "jasne", "dobře", "да", "хорошо", "подходит", "ладно",
    "конечно", "верно", "правильно", "отлично", "договорились", "согласен", "согласна", "добре", "гаразд", "ναι", "εντάξει", "כן", "בסדר",
    // vi, id, ms, fil, tr, ar, hi
    "vâng", "được", "đồng ý", "đúng rồi", "đúng", "chốt", "nhất trí", "iya", "boleh", "baik", "setuju", "betul", "oke", "benar", "cocok", "sige", "opo", "evet", "tamam", "olur", "uygun", "doğru", "kesinlikle", "نعم", "ايوه",
    "أيوة", "تمام", "موافق", "حسنا", "أكيد", "صحيح", "طيب", "بالتأكيد", "हाँ", "हां", "ठीक", "सही", "बिल्कुल",
];
const SHORT_WORDS: usize = 4;

const YES_THAI: &[&str] = &["โอเค", "ตกลง", "ได้ครับ", "ได้ค่ะ", "ได้เลย", "ใช่", "ถูกต้อง", "สะดวก"];
const NO_YES_THAI: &[&str] = &["ใช่ไหม", "ได้ไหม", "สะดวกไหม"];
/// In a clause with "is called" or "shop" it is a name.
const NAMES_THAI: &[&str] = &["ชื่อ", "ร้าน", "บริษัท"];
/// After one of these it is what somebody else says, or is asked; "thank you" has
/// one in it.
const TITLES_THAI: &[&str] = &["คุณ", "นาย", "นางสาว"];
const THANKS_THAI: &[&str] = &["ขอบคุณ", "ขอบพระคุณ"];

/// What has a yes in it and is none: taken out first.
const NO_YES: &[&str] = &[
    "right now", "right away", "make sure", "good morning", "good afternoon", "good evening", "good day", "good night", "good one", "great day", "great one", "great evening", "i'm good", "we're good", "i'm fine", "i'm great", "bien merci",
    "vale la pena", "eh bien", "ou bien", "si bien", "buenos días", "buenas tardes", "buenas noches", "estoy bien", "mach's gut", "guten tag", "mir geht es gut", "mir geht's gut", "würde gern", "würde gerne", "hätte gern", "hätte gerne",
    "möchte gern", "möchte gerne", "pode ser que", "bom dia", "boa tarde", "boa noite", "olur mu", "uygun mu",
];

/// Words that add nothing to an answer.
const LIGHT: &[&str] = &[
    // en
    "lah", "ji", "a", "the", "it", "it's", "that", "that's", "this", "is", "was", "be", "will", "would", "would be", "could", "can", "do", "does", "i", "i'm", "i'll", "me", "us", "you", "him", "her", "we", "we're", "for", "to", "with", "by", "at", "in", "on", "of", "and",
    "so", "then", "just", "all", "very", "really", "pretty", "quite", "thanks", "thank", "please", "oh", "ah", "um", "uh", "hmm", "well", "yes", "yeah", "looks", "looking", "sounds", "seems", "time", "day", "one", "next", "actually", "much",
    // es
    "el", "la", "los", "las", "lo", "un", "una", "al", "de", "del", "en", "por", "para", "mí", "mi", "me", "nos", "es", "está", "sería", "muy", "todo", "eso", "ese", "esa", "este", "y", "sí", "pues", "bueno", "gracias", "muchas", "favor", "señor",
    "señora", "que", "entonces", "próximo", "día", "viene", "hora", "horas", "perfectamente",
    // fr
    "le", "les", "l", "une", "à", "au", "du", "d", "moi", "nous", "vous", "c", "ce", "cela", "ça", "est", "serait", "sera", "te", "t", "s", "il", "plaît", "merci", "beaucoup", "très", "tout", "et", "alors", "donc", "oui", "heure", "jour", "je", "j", "suis", "prochain", "stp",
    // de
    "jo", "des", "der", "die", "das", "den", "dem", "ein", "eine", "ist", "wäre", "wird", "mir", "mich", "uns", "für", "bei", "mit", "um", "am", "im", "an", "und", "dann", "doch", "auch", "mal", "also", "sehr", "ganz", "alles", "danke", "bitte", "vielen", "dank", "schon",
    "ja", "ich", "bin", "wir", "uhrzeit", "zeit", "termin", "tag", "nächsten", "kommenden", "wurde",
    // pt
    "o", "os", "as", "um", "uma", "do", "da", "em", "no", "na", "mim", "nós", "e", "esta", "seria", "fica", "muito", "tudo", "isso", "esse", "essa", "então", "sim", "obrigado", "obrigada", "senhor", "senhora", "feira", "aqui",
    // ko
    "에", "로", "으로", "요", "이요", "에요", "예요", "이에요", "은", "는", "이", "가", "도", "만", "입니다", "그때", "그날", "그", "시간", "시간은", "시간에", "저", "저는", "저도", "제가", "그럼", "그러면", "네", "예", "다음", "주", "이번", "다음주", "이번주", "감사합니다", "고맙습니다",
    "부탁해요", "봬요", "뵐게요", "보자", "봐요", "봐", "할게요", "해", "해요", "주세요", "해주세요", "하겠습니다", "갈게요", "아", "어", "음",
];

/// With several times to choose from, also: they take the one they name.
const TAKES: &[&str] = &[
    "prefer", "prefers", "i'd", "rather", "better", "let's", "say", "take", "go", "prefiero", "mejor", "prefiere", "plutôt", "préfère", "mieux", "lieber", "besser", "nehme", "nehmen", "prefiro", "melhor", "fico", "게", "좋을", "것", "같아요",
];
const TAKES_GLUED: &[&str] = &["選", "挑", "比較好", "比較方便", "好了", "にします", "にして", "のほう", "の方", "希望"];

/// What goes with an answer in Chinese and Japanese and adds nothing to it.
const FILLERS: &[&str] = &[
    "嗯", "恩", "呃", "喔", "哦", "噢", "啊", "阿", "欸", "唉", "哎", "咁", "非常", "剛好", "那麼", "那", "就", "也", "都", "還", "應該", "我覺得", "我想", "這樣子", "這樣", "這個時間", "那個時間", "這時間", "那時間", "這個時段", "那個時段", "這個", "那個", "時間上", "時間", "時段",
    "那天", "當天", "其實", "隨便", "很", "太", "蠻", "滿", "我這邊", "我這裡", "我們", "我會在", "我會到", "我在", "我到", "我", "再", "是", "下個", "這", "下", "本", "的", "月",
    "あの", "あー", "まあ", "じゃあ", "じゃ", "その時間", "この時間", "その日", "それなら", "それ", "その", "これ", "私", "僕", "俺", "こちら", "予約", "時間", "全然", "なら", "から", "は", "が", "に", "も", "と", "の", "で", "を",
];
const PARTICLES: &[&str] = &[
    "啊", "呀", "喔", "哦", "噢", "唷", "喲", "哇", "啦", "了", "吧", "嘛", "的", "耶", "欸", "誒", "嘞", "勒", "滴", "囉", "咯", "嘍", "喇", "嘅", "嗯", "です", "ます", "ました", "いたしました", "いたします", "いたし", "しました", "します", "ございます",
    "だ", "よ", "ね", "ー", "ので", "わ", "ครับ", "ค่ะ",
];

/// An answer in Chinese or Japanese, and what may come after it in one breath.
#[derive(Clone, Copy, PartialEq)]
enum After {
    /// Anything: はい is nothing but an answer.
    All,
    /// Another answer, or what [`GOES_ON`] has.
    Reply,
    /// The same without a request (可以請他…, 方便的話…).
    Able,
}

const ANSWERS: &[(After, &[&str])] = &[
    (After::All, &["はい", "うん", "ええ"]),
    (
        After::Reply,
        &[
            "好", "對", "是", "係", "啱", "ok", "okay", "無問題", "沒問題", "沒有問題", "沒錯", "冇問題", "當然", "確定", "確認", "就這樣", "就這個", "就那個", "就約", "就訂", "就定", "就好", "麻煩你", "麻煩您", "麻煩你們", "麻煩了", "拜託你", "拜託您", "拜託了", "了解", "承知",
            "かしこまり", "分かりました", "わかりました", "分かった", "わかった", "お願いします", "お願いいたします", "お願い致します", "お願いね", "お願い", "頼む", "頼みます", "いい", "いいよ", "大丈夫", "オッケー", "オーケー", "そう", "そうそう", "合ってます", "合っています",
            "合ってる", "もちろん", "ぜひ", "問題ない", "問題ありません", "間違いない", "間違いありません", "その通り", "で結構", "構いません", "かまいません", "都合いい", "都合がいい", "行けます", "いけます", "伺います", "それでよろしく", "空いてます", "空いています",
        ],
    ),
    (After::Able, &["可以", "行", "得", "要", "方便", "有空", "得閒"]),
];

const GOES_ON: &[&str] = &[
    "謝謝", "感謝", "謝啦", "多謝", "唔該", "麻煩", "拜託", "沒問題", "沒錯", "我知道", "我會", "我要", "我叫", "我是", "我姓", "了解", "收到", "知道了", "再見", "拜拜", "掰掰", "到時候見", "到時見", "先這樣", "辛苦", "決定", "說定", "定了",
    "お願い", "よろしく", "ありがとう", "失礼", "また", "では", "それでは", "こちら",
];
/// Beside those, for the ones that are no "can": 好，請他…
const GOES_ON_ASKING: &[&str] = &["請", "幫我", "安排", "登記", "預約", "你幫", "您幫"];

/// Begins like an answer and is none.
const NO_ANSWER: &[&str] = &["對了", "我很好", "我好", "そうですね", "そうですか", "そうか", "そうなんです", "いいえ", "いいですか", "大丈夫ですか", "大丈夫じゃ", "大丈夫でしょうか", "ええと", "ええっと", "うんと", "うーん", "はいり", "はいる", "はいっ", "はいさん", "それでは", "それでも"];

/// They will see, or do not know yet: no yes, whatever else is in it.
const LATER: &[&str] = &[
    "not sure", "we'll see", "we will see", "maybe", "perhaps", "might", "probably", "let me check", "let me see", "let me think", "think about it", "have to check", "need to check", "i don't know", "i'll see", "it depends", "call you back", "call back later", "get back to you",
    "lo pienso", "pensarlo", "no lo sé", "no sé", "quizás", "quizá", "tal vez", "a lo mejor", "depende", "déjame ver", "tengo que mirar", "tengo que consultar", "réfléchir", "je réfléchis", "j'y réfléchis", "je réfléchirai", "j'y réfléchirai", "pas sûr", "pas sûre", "peut-être", "je ne sais pas", "je sais pas", "je vais voir",
    "je verrai", "ça dépend", "je dois vérifier", "je vérifie", "vielleicht", "überlegen", "überlege", "nicht sicher", "weiß nicht", "mal sehen", "mal schauen", "kommt drauf an", "kommt darauf an", "hängt davon ab", "noch nicht sagen", "dipende", "zależy", "záleží", "зависит", "залежить", "riippuu", "depinde", "beror på", "afhænger", "εξαρτάται", "eventuell", "muss erst", "vou pensar", "vou ver", "não sei", "talvez",
    "não tenho certeza", "deixa eu ver", "tenho que ver", "preciso ver", "forse", "non lo so", "может быть", "не знаю", "để xem", "chưa biết", "mungkin", "belki", "bilmiyorum", "ربما", "शायद", "글쎄요", "글쎄", "아마", "나중에",
    "suy nghĩ", "nghĩ lại", "nghĩ đã", "xem lại", "kiểm tra lại", "pikir", "pikir-pikir", "pikir dulu", "nanti dulu", "cek dulu", "fikir", "fikir dulu", "semak balik", "أفكر", "سأفكر", "هفكر", "بفكر", "أشوف", "nadenken", "nadenk",
];
const LATER_GLUED: &[&str] = &[
    "再想", "想一下", "想想", "再看看", "我看看", "看一下", "考慮", "不確定", "不一定", "不知道", "可能", "也許", "或許", "我問一下", "我再問", "問看看", "問問看", "商量", "討論", "再說", "考え", "検討", "わからない", "分からない", "分かりません", "わかりません", "確認して",
    "確認しま", "相談", "多分", "たぶん", "かも", "後ほど", "折り返し", "생각해볼", "생각해보", "모르겠", "확인해", "상의", "ขอคิดดู", "ไม่แน่ใจ", "ยังไม่รู้",
];

/// Wait: no yes to anything yet, and none said before it stands.
const WAIT: &[&str] = &[
    "wait", "hold on", "hang on", "hold off", "one moment", "one second", "one sec", "just a moment", "just a minute", "just a second", "just a sec", "give me a", "espera", "espere", "espérate", "un momento", "un segundo", "un minuto", "un instante",
    "attendez", "attends", "un instant", "un moment", "une seconde", "une minute", "warte", "warten", "moment", "augenblick", "sekunde", "um momento", "um minuto", "um segundo", "um instante", "peraí", "calma", "aspetta", "aspetti", "un attimo", "wacht",
    "poczekaj", "chwila", "chwileczkę", "подожди", "подождите", "погоди", "погодите", "минуту", "минутку", "секунду", "khoan", "tunggu", "sebentar", "sekejap", "bekle", "bekleyin", "bir dakika", "انتظر", "انتظري", "لحظة", "دقيقة", "ثانية", "استنى", "रुको", "रुकिए",
];
const WAIT_GLUED: &[&str] = &[
    "等一下", "等等", "等下", "稍等", "先等", "慢著", "且慢", "等我", "一會", "待って", "待った", "お待ち", "少々", "잠깐", "잠시", "기다려", "เดี๋ยว", "รอก่อน", "รอสักครู่",
];
/// The Vietnamese "wait", which folds to "change" and "give".
const WAIT_VI: &[&str] = &["đợi chút", "đợi tí", "đợi đã", "đợi một", "đợi em", "đợi anh", "chờ chút", "chờ tí", "chờ đã", "chờ một"];
/// They will wait to hear, or see you later: nothing is held up.
const NO_WAIT: &[&str] = &[
    "cùng xem lại", "en ce moment", "no se me olvide", "no se me vaya a olvidar", "буду ждать", "буду чекати", "буду чакаць", "can't wait", "cannot wait", "i'll see you", "i will see you", "we'll see you", "i'll wait", "i will wait", "we'll wait", "wait for", "wait to hear", "a la espera", "en espera", "à l'attente", "j'attends", "j'attendrai", "ich warte", "warte auf", "noch warten", "rückmeldung warten", "im moment", "à ce moment", "ce moment là", "saya tunggu", "ditunggu", "at the moment", "por el momento", "pour le moment", "no momento",
];
const NO_WAIT_GLUED: &[&str] = &["เดี๋ยววัน", "나중에확인문자", "나중에문자", "확인해주셔서", "확인해주세요", "확인해주시", "확인해줘", "확인해주십", "等一下見", "等下見", "一會見", "待會見", "等我可以", "等我對返", "お待ちしており", "お待ちしてい", "待っています", "待ってます", "待ってるね", "เดี๋ยวเจอ"];

/// No, or not then: they are busy, away, have something else on. It outweighs a
/// yes before it, and a yes after it has to name the time.
const NO: &[&str] = &[
    // en
    "no", "nope", "not", "never", "can't", "cannot", "won't", "don't", "doesn't", "isn't", "wouldn't", "couldn't", "unable", "busy", "unavailable", "impossible", "occupied", "tied up", "conflict", "have a meeting", "have meetings", "got a meeting",
    "in a meeting", "have to work", "got to work", "gotta work", "at work", "i work", "i'm working", "have class", "have classes", "have school", "have plans", "got plans", "other plans", "have something", "got something", "something on", "something else",
    "something came up", "another appointment", "have an appointment", "out of town", "on vacation", "on holiday", "i'm away", "be away", "too early", "too late", "too soon", "another time", "another day", "different time", "different day", "some other time",
    "some other day", "cancel", "forget it", "fully booked", "booked up", "already booked", "already have",
    // es
    "nunca", "tampoco", "ocupado", "ocupada", "ocupados", "imposible", "tengo reunión", "tengo una reunión", "tengo junta", "tengo una junta", "en reunión", "tengo trabajo", "tengo que trabajar", "trabajo", "tengo clase", "tengo clases", "tengo cita",
    "tengo una cita", "tengo otro", "tengo otra", "compromiso", "tengo planes", "tengo algo", "tengo cosas", "otra hora", "otro día", "otro momento", "otro horario", "cancelar", "cancela", "demasiado", "muy temprano", "muy tarde", "de viaje",
    "de vacaciones",
    // fr
    "non", "pas", "jamais", "ne", "n'est", "n'ai", "n'aime", "occupé", "occupée", "impossible", "indisponible", "empêché", "empêchée", "en réunion", "j'ai une réunion", "j'ai réunion", "je travaille", "j'ai cours", "j'ai un rendez-vous", "j'ai rendez-vous",
    "j'ai autre chose", "j'ai quelque chose", "autre jour", "autre heure", "autre moment", "trop tôt", "trop tard", "annuler", "en vacances", "en déplacement",
    // de
    "nein", "nicht", "nie", "kein", "keine", "keinen", "beschäftigt", "unmöglich", "verhindert", "leider", "arbeiten", "arbeite", "besprechung", "habe ein meeting", "habe einen termin", "ich habe da", "habe unterricht", "was vor", "anderer tag",
    "anderen tag", "andere zeit", "ein andermal", "zu früh", "zu spät", "absagen", "unterwegs", "im urlaub", "verreist",
    // pt
    "não", "nem", "ocupado", "ocupada", "impossível", "indisponível", "tenho reunião", "tenho uma reunião", "em reunião", "tenho que trabalhar", "trabalho", "tenho aula", "tenho consulta", "tenho uma consulta", "tenho compromisso", "tenho outro",
    "tenho outra", "tenho algo", "compromisso", "outro dia", "outro horário", "outra hora", "muito cedo", "muito tarde", "cancelar", "viajando", "de férias", "vou estar fora",
    // ko
    "아니", "아니요", "아뇨", "안", "못", "싫어", "싫어요",
    // others
    "niet", "geen", "bezet", "zajęty", "zajęta", "ne", "нет", "не", "занят", "занята", "ні", "зайнятий", "зайнята", "occupato", "occupata", "impegnato", "impegnata", "όχι", "δεν", "לא", "không", "chưa", "đang bận", "bị bận", "bận rồi", "bận việc",
    "có việc", "tidak", "nggak", "bukan", "belum", "sibuk", "ada acara", "ada rapat", "hindi", "hayır", "değil", "meşgul", "olmaz", "yok", "toplantım", "لا", "مش", "ليس", "مشغول", "مشغولة", "नहीं", "नही", "व्यस्त",
];
const NO_GLUED: &[&str] = &[
    "沒空", "沒有空", "沒時間", "沒有時間", "沒辦法", "沒法", "不行", "不要", "不用", "不了", "不可以", "不能", "不方便", "不太方便", "不對", "不是", "不去", "不考慮", "不在", "不好", "不太好", "來不及", "趕不", "走不開", "抽不出", "有事", "有別的事", "忙", "要開會",
    "得開會", "在開會", "有會議", "有個會", "上班", "上課", "加班", "值班", "有班", "排班", "有課", "有約", "已經有", "出差", "出國", "請假", "算了", "取消", "改天", "太早", "太晚", "別的時間", "別天", "撞期", "衝突", "唔得", "唔啱", "唔好", "唔使", "唔方便", "唔得閒",
    "冇空", "冇時間", "返工", "いいえ", "ううん", "だめ", "ダメ", "無理", "都合が悪", "都合悪", "都合がつか", "都合が合わ", "忙し", "会議が", "会議で", "会議なん", "打ち合わせが", "予定が入", "予定があ", "用事", "仕事が", "仕事な", "仕事で", "空いてな", "空いてませ", "空いていな", "空いていませ",
    "行けな", "行けませ", "行かな", "できな", "できませ", "難し", "厳し", "もう結構", "もういい", "キャンセル", "別の日", "別の時間", "違います", "違う", "ちがいます", "ちがう", "출근", "근무", "출장", "회의가", "회의있", "회의해", "바빠", "바쁘", "바쁜", "바쁠", "안돼", "안됩", "안될", "약속이있", "약속있",
    "일이있", "일정이있", "시간이없", "시간없", "수업", "불가능", "어려울", "어려워", "어렵", "힘들", "곤란", "취소", "다른시간", "다른날", "못가", "못해", "ไม่", "ติดธุระ", "ติดประชุม", "ติดงาน", "ยุ่ง",
];
/// "No" and "not" beyond [`NO`], where a clause with one never says yes. Malay
/// "tak" is a no only before what is not so: by itself it may be a Polish yes.
const NOT: &[&str] = &[
    "nid", "nöd", "ned", "net", "nüt", "nee", "niets", "nessuno", "niente", "nic", "tak boleh", "tak bisa", "tak nak", "tak mau", "tak mahu", "tak dapat", "tak jadi", "tak usah", "tak perlu", "tak payah", "tak sempat", "tak setuju", "tak sesuai", "tak ada",
    "tak ok", "tak pasti", "tak tahu", "tak free", "tak kan", "tak akan", "tak batal", "kagak", "enggak", "gak", "jangan", "huwag", "wag", "ayaw", "di pwede", "di ako", "di ko", "ما", "مو", "مب", "ماني", "لم", "لن", "بدون", "नहीं", "मत", "ना", "न",
    "değilim", "değiliz", "gelemem", "gelemiyorum", "yapamam", "istemem", "istemiyorum", "uymaz", "khỏi", "نه", "نخیر", "نیست", "نمی",
];
const NOT_GLUED: &[&str] = &["唔", "冇", "อย่า", "ห้าม"];
/// "In the", in Portuguese, before a place: no "no".
const NO_PLACE: &[&str] = &[
    "correio", "banco", "centro", "escritório", "hotel", "restaurante", "hospital", "shopping", "salão", "café", "bar", "parque", "local", "lugar", "prédio", "trabalho", "consultório", "endereço", "clube", "mercado", "aeroporto", "metrô", "metro", "carro",
    "telefone", "estúdio", "ateliê", "térreo", "andar",
];

/// A clause that begins with it says no.
const NO_FIRST_GLUED: &[&str] = &["いや", "いえ", "不", "唔"];

/// What has a no in it and is none: taken out first.
const NO_NO: &[&str] = &["no sábado", "no domingo", "no dia", "no horário", "no mesmo", "no próximo", "no fim", "no nosso", "no meu", "no período", "no início", "no se me olvide", "no me olvide", "no olvidarme", "no olvidarlo", "don't forget", "not forget", "won't forget", "ne pas oublier", "n'oublie pas", "n'oubliez pas", "nicht vergesse", "nicht vergessen", "não me esqueça", "não me esquecer", "não esquecer", "não se esqueça", "não esqueça", "잊지 않게", "잊지 않도록", "잊지 말고", "잊지 마세요", "안 바빠요", "안 바빠"];
const NO_NO_GLUED: &[&str] = &[
    "不好意思", "不客氣", "不用客氣", "不用謝", "不要忘記", "不會忘記", "不要忘了", "才不會忘", "以免忘記", "زي ما", "زى ما", "مثل ما", "متل ما", "كيف ما", "趕時間", "시간없으니까빨리", "시간이없으니까빨리", "시간이없어서빨리", "바쁘니까빨리", "別忘了", "別忘記", "忘れないで", "忘れないように", "不錯", "不見不散", "いえいえ", "不過", "不然", "幫忙", "不忙", "有沒有空", "有沒有時間", "沒有事", "有事再", "有事我再", "有事情再", "有事情我再", "有事打", "如果有事", "有事要聯絡", "有事情要聯絡", "有事聯絡", "沒有約", "有約好", "不會", "不要緊", "不介意", "不用擔心", "唔該", "唔緊要", "唔好意思", "唔使客氣", "お忙し", "忙しくな", "予定が空い", "ご無理",
];

/// "Yes, but …": what comes after it is a condition.
const BUT: &[&str] = &["but", "although", "except", "however", "pero", "aunque", "mais", "sauf", "aber", "allerdings", "nur", "mas", "porém", "근데", "그런데", "하지만", "но", "ma", "nhưng", "tapi", "tetapi", "ama", "maar", "ale", "però", "لكن", "بس", "लेकिन"];
const BUT_GLUED: &[&str] = &["但是", "但", "可是", "不過", "只是", "還是", "不然", "でも", "ただ", "けど"];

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

/// A sentence that asks: its end, and "or not" anywhere.
const ASKS_END: &[&str] = &["嗎", "呢", "ですか", "ますか", "でしょうか", "ませんか", "까", "까요", "나요", "ไหม", "ไหมคะ", "ไหมครับ", "มั้ย", "มั้ยคะ", "มั้ยครับ", "หรือเปล่า", "รึเปล่า"];
/// The same without a question mark, which speech-to-text leaves out: how a clause
/// ends…
const ASKS_LAST: &[&str] = &[
    "o que", "o no", "ou pas", "ou quoi", "ou non", "ou não", "oder", "oder was", "oder nicht", "or not", "or what", "mı", "olur mu", "uygun mu", "doğru mu", "oldu mu", "müsait mi", "tamam mi", "क्या",
];
/// …and what is said of the other one: "¿te vale?", where it would be "me vale".
const ASKS_YOU: &[&str] = &[
    "te vale", "le vale", "les vale", "os vale", "te va", "le va", "les va", "os va", "te viene", "le viene", "les viene", "os viene", "te sirve", "le sirve", "te queda", "le queda", "te parece", "le parece", "os parece", "te conviene", "le conviene",
    "vous va", "vous irait", "t'irait", "vous convient", "te convient", "vous arrange", "t'arrange", "vous dit", "te dit", "passt dir", "passt ihnen", "passt euch", "geht dir", "kannst du", "können sie", "para você", "pra você", "para vocês", "pra vocês",
    "te serve", "lhe serve", "lhe convém", "você pode", "vocês podem", "ti va", "vi va", "work for you", "works for you", "good for you", "fine for you", "ok for you", "okay for you", "ok with you", "okay with you", "fine with you", "good with you",
    "suit you", "suits you", "are you", "you free", "you available", "you ok", "you okay", "you good",
    "okay ba", "ok ba", "free ba", "available ba",
];
/// Filipino "ba" asks wherever it is in a clause; by itself it is a Vietnamese
/// three, so one of these has to be there too.
const FILIPINO: &[&str] = &["na", "sa", "ng", "ang", "po", "lang", "ka", "mo", "kayo", "kay", "siya", "sige", "pwede", "puwede", "ayos", "tama", "oo", "opo", "yun", "iyon", "ito", "kaya"];
/// A verb before what it is about, at the end or the beginning of a clause, asks:
/// "passt das" beside "das passt". Not after "so" or with "mir".
const ASKS_TURNED: &[&str] = &["passt das", "passt es", "passt des", "geht das", "geht es", "geht des", "ginge das", "ginge es", "klappt das", "klappt es", "past dat", "kan dat", "lukt dat", "gaat dat"];
const TURNED_BY: &[&str] = &["so", "dann", "da", "jetzt", "ja", "doch"];
const OF_ME: &[&str] = &["mir", "mich", "uns", "mij"];
/// "Is Monday…", "can you…", "ist das…". Folded.
const ASKS_FIRST: &[&str] = &["is", "are", "does", "did", "can", "could", "would", "will", "shall", "should", "was", "ist", "sind", "ware", "kann", "konnen", "darf", "est", "kan", "mag"];
const ASKS_SECOND: &[&str] = &["it", "that", "this", "we", "you", "i", "he", "she", "they", "there", "the", "my", "das", "es", "des", "ich", "wir", "sie", "du", "ce", "dat", "het", "ik"];
const ASKS_GLUED: &[&str] = &["好不好", "可不可以", "行不行", "對不對", "是不是", "能不能", "要不要", "方不方便", "會不會", "有沒有"];

/// A question whether what they have just agreed to is done: it takes nothing back.
const IF_DONE: &[&str] = &[
    "all set", "is it settled", "it settled then", "is it done", "is that done", "really done", "is it booked", "locked in", "is it confirmed", "is it cancelled", "is it canceled", "really cancelled", "really canceled",
    "está hecho", "queda hecho", "queda confirmada", "queda cancelada", "está cancelada", "está confirmada", "c'est fait", "c'est confirmé", "c'est annulé", "bien annulé", "ist das erledigt", "ist er abgesagt", "ist das fest", "está feito", "está confirmado",
    "está cancelado", "está cancelada", "está marcado", "sudah enggak ada", "sudah nggak ada", "sudah tidak ada", "sudah dipindah", "sudah diganti", "sudah dibatalkan", "sudah fix", "it's cancelled", "it's canceled", "it is cancelled", "it is canceled", "has been cancelled", "has been canceled", "was cancelled", "quedó cancelada", "quedó cancelado", "queda cancelado", "está cancelado", "está anulada", "quedó anulada", "est annulé", "est annulée", "est bien annulé", "est bien annulée", "ist abgesagt", "abgesagt ist", "ist storniert", "storniert ist", "foi cancelado", "foi cancelada", "ficou cancelado", "ficou cancelada",
];
const IF_DONE_GLUED: &[&str] = &[
    "已經取消", "真的取消了", "取消了嗎", "取消好了嗎", "辦好", "約好了嗎", "訂好了嗎", "改好了嗎", "確定是", "確定改", "確定了嗎", "完成了嗎", "算是敲定", "キャンセルした", "キャンセルされ", "キャンセルでき", "取り消された", "確定ということ", "確定ですか", "完了し", "変更されて", "취소된", "취소됐",
    "확정된", "확정됐", "완료된", "완료됐", "변경된", "변경됐",
];
/// In such a question: the time they had before.
const EARLIER: &[&str] = &["old", "original", "previous", "antigua", "antiguo", "anterior", "ancien", "ancienne", "alte", "alten", "alter", "antigo", "antic", "lịch cũ", "yang lama", "القديم", "القديمة"];
const EARLIER_GLUED: &[&str] = &["原本", "原來", "本來", "舊的", "前の", "元の", "원래", "기존"];

/// They say of themselves that they had it wrong: that is no "you have the wrong one".
const MY_MISTAKE: &[&str] = &["my mistake", "my bad", "i got it wrong", "i had it wrong", "me equivoqué", "je me suis trompé", "je me suis trompée", "ich habe mich geirrt", "eu me enganei", "me enganei"];
const MY_MISTAKE_GLUED: &[&str] = &["我記錯了", "我記錯", "我搞錯了", "我弄錯了", "我講錯了", "我說錯了", "我看錯了", "間違えました", "勘違いしてました", "勘違いしていました", "제가 착각했", "제가 잘못 알"];

/// Said of a time they name themselves: it suits them, no need to ask.
const SUITS: &[&str] = &[
    "that time is fine", "that time works", "that time is good", "that time is ok", "that time is okay", "that works", "works for me", "fine for me", "good for me", "suits me", "that's fine", "that is fine", "just book it", "go ahead and book",
    "me viene bien", "me viene perfecto", "me va bien", "me va perfecto", "me queda bien", "me va très bien", "me va parfaitement", "me convient", "passt mir", "passt gut", "das passt", "para mim está bom", "serve para mim", "esse horário está bom",
    "그 시간 괜찮아요", "그 시간 괜찮습니다", "그 시간이 괜찮아요", "그 시간 좋아요", "مناسب", "chốt luôn",
];
const SUITS_GLUED: &[&str] = &[
    "時間可以", "時段可以", "時間沒問題", "時段沒問題", "時間方便", "時間ok", "時間剛好", "那天可以", "我可以", "我有空", "我方便", "直接幫我訂", "直接幫我約", "直接訂", "直接約", "それで大丈夫", "その時間で大丈夫", "それでお願い", "その時間でお願い", "それで予約", "그시간괜찮", "그시간좋",
];
/// Beside one of those it is only a condition, or a hope.
const SUITS_IF: &[&str] = &["if", "whether", "hope", "hopefully", "when", "what", "si", "ojalá", "quand", "ob", "wenn", "falls", "wann", "se", "quando", "tomara", "لو", "إذا", "nếu"];
const SUITS_IF_GLUED: &[&str] = &["如果", "要是", "的話", "看看", "什麼時間", "哪個時間", "哪些時間", "什麼時候", "かどうか", "たら"];

struct Lists {
    words: Vec<String>,
    glued: Vec<String>,
}

impl Lists {
    fn of(words: &[&str], glued: &[&str]) -> Self {
        Self { words: words.iter().map(|w| fold_spaced(w)).collect(), glued: glued.iter().map(|w| fold_compact(w)).collect() }
    }

    fn is_in(&self, spaced: &str, compact: &str) -> bool {
        self.words.iter().any(|w| spaced.contains(w.as_str())) || self.glued.iter().any(|w| compact.contains(w.as_str()))
    }

    /// `spaced` and `compact` without these.
    fn cut(&self, spaced: &str, compact: &str) -> (String, String) {
        (
            self.words.iter().fold(spaced.to_string(), |s, w| s.replace(w.as_str(), " ")),
            self.glued.iter().fold(compact.to_string(), |s, w| s.replace(w.as_str(), " ")),
        )
    }
}

/// Folded, the longest first: one that begins with another is found first.
fn glued(words: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = words.iter().map(|w| fold_compact(w)).collect();
    v.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    v
}

/// The single words of a list, folded ("it's" is two).
fn words(lists: &[&[&str]]) -> std::collections::HashSet<String> {
    lists.iter().flat_map(|l| l.iter()).flat_map(|w| fold_spaced(w).split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect()
}

struct Words {
    yes: Lists,
    first: Lists,
    with_no: Lists,
    short: Lists,
    thai: Lists,
    no_thai: Lists,
    no_yes: Lists,
    later: Lists,
    no_wait: Lists,
    no: Lists,
    no_no: Lists,
    no_first: Vec<String>,
    but: Lists,
    lead: std::collections::HashSet<String>,
    yes_light: std::collections::HashSet<String>,
    light: std::collections::HashSet<String>,
    takes: std::collections::HashSet<String>,
    takes_glued: Vec<String>,
    fillers: Vec<String>,
    particles: Vec<String>,
    answers: Vec<(String, After)>,
    goes_on: Vec<String>,
    goes_on_asking: Vec<String>,
    no_answer: Vec<String>,
    asks_end: Vec<String>,
    asks: Vec<String>,
    asks_last: Lists,
    asks_you: Lists,
    asks_turned: Lists,
    without_time: Lists,
    alone: std::collections::HashSet<String>,
    names_thai: Vec<String>,
    titles_thai: Vec<String>,
    thanks_thai: Vec<String>,
    parting: Lists,
    if_done: Lists,
    earlier: Lists,
    my_mistake: Lists,
    suits: Lists,
    suits_if: Lists,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| Words {
    yes: Lists::of(YES, &[]),
    first: Lists::of(YES_FIRST, &[]),
    with_no: Lists::of(YES_WITH_NO, YES_WITH_NO_GLUED),
    short: Lists::of(YES_SHORT, &[]),
    thai: Lists::of(&[], YES_THAI),
    no_thai: Lists::of(&[], NO_YES_THAI),
    no_yes: Lists::of(NO_YES, &[]),
    later: Lists::of(&[LATER, WAIT].concat(), &[LATER_GLUED, WAIT_GLUED].concat()),
    no_wait: Lists::of(NO_WAIT, NO_WAIT_GLUED),
    no: Lists::of(&[NO, NOT].concat(), &[NO_GLUED, NOT_GLUED].concat()),
    no_no: no_no(NO_NO_GLUED),
    no_first: glued(NO_FIRST_GLUED),
    but: Lists::of(BUT, BUT_GLUED),
    lead: words(&[LEAD]),
    yes_light: words(&[YES_LIGHT]),
    light: words(&[LIGHT]),
    takes: words(&[TAKES]),
    takes_glued: glued(TAKES_GLUED),
    fillers: glued(&[FILLERS, PARTICLES].concat()),
    particles: glued(PARTICLES),
    answers: ANSWERS.iter().flat_map(|(after, list)| list.iter().map(|w| (fold_compact(w), *after))).collect(),
    goes_on: glued(GOES_ON),
    goes_on_asking: glued(GOES_ON_ASKING),
    no_answer: glued(NO_ANSWER),
    asks_end: glued(ASKS_END),
    asks: glued(ASKS_GLUED),
    asks_last: Lists::of(ASKS_LAST, &[]),
    asks_you: Lists::of(ASKS_YOU, &[]),
    asks_turned: Lists::of(ASKS_TURNED, &[]),
    without_time: Lists::of(YES_WITHOUT_TIME, &[]),
    alone: words(&[YES_ALONE]),
    names_thai: glued(NAMES_THAI),
    titles_thai: glued(TITLES_THAI),
    thanks_thai: glued(THANKS_THAI),
    parting: Lists::of(PARTING, PARTING_GLUED),
    if_done: Lists::of(IF_DONE, IF_DONE_GLUED),
    earlier: Lists::of(EARLIER, EARLIER_GLUED),
    my_mistake: Lists::of(MY_MISTAKE, MY_MISTAKE_GLUED),
    suits: Lists::of(SUITS, SUITS_GLUED),
    suits_if: Lists::of(SUITS_IF, SUITS_IF_GLUED),
});

/// [`NO_NO`], "no" before a [`NO_PLACE`], and `glued`.
fn no_no(glued: &[&str]) -> Lists {
    let places: Vec<String> = NO_PLACE.iter().map(|w| format!("no {w}")).collect();
    let words: Vec<&str> = NO_NO.iter().copied().chain(places.iter().map(String::as_str)).collect();
    Lists::of(&words, glued)
}

/// "Wait", "I'll think about it", "I have to check": whatever else is in the turn it
/// settles nothing, and takes back what was settled before.
fn puts_off(turn: &str) -> bool {
    let (spaced, compact) = WORDS.no_wait.cut(&fold_spaced(turn), &fold_compact(turn));
    let (spaced, compact) = about::without_requests(&spaced, &compact);
    let lower = turn.to_lowercase();
    WORDS.later.is_in(&spaced, &compact) || WAIT_VI.iter().any(|w| lower.contains(w))
}

/// What they say in `turn`, without what they go on to ask after its first sentence: "can I pay
/// by card, or maybe in cash?" puts nothing off.
fn stated(turn: &str) -> String {
    turn.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', '։', '።', '။', '۔']).enumerate().filter(|(i, s)| *i == 0 || !is_question(s)).map(|(_, s)| s).collect()
}

fn begins<'a>(text: &'a str, list: &[String]) -> Option<&'a str> {
    list.iter().find_map(|w| text.strip_prefix(w.as_str()))
}

/// `text` is nothing but words of `lists`.
fn all_of(mut text: &str, lists: &[&[String]]) -> bool {
    while !text.is_empty() {
        let Some(rest) = lists.iter().find_map(|l| begins(text, l)) else {
            return false;
        };
        text = rest;
    }
    true
}

/// `text`, a piece of Chinese or Japanese without the time, begins with an
/// answer, once the fillers before it are gone.
fn answers(text: &str) -> bool {
    let w = &*WORDS;
    let mut rest = text;
    loop {
        if rest.is_empty() || begins(rest, &w.no_answer).is_some() {
            return false;
        }
        if w.answers.iter().any(|(head, after)| rest.strip_prefix(head.as_str()).is_some_and(|tail| may_follow(tail, head, *after))) {
            return true;
        }
        match begins(rest, &w.fillers) {
            Some(next) => rest = next,
            None => return false,
        }
    }
}

/// `tail` may come after the answer `head` in one breath.
fn may_follow(tail: &str, head: &str, after: After) -> bool {
    let w = &*WORDS;
    if after == After::All || all_of(tail, &[&w.fillers]) {
        return true;
    }
    let mut tail = tail;
    while let Some(rest) = tail.strip_prefix(head).or_else(|| begins(tail, &w.particles)) {
        tail = rest;
    }
    tail.is_empty() || begins(tail, &w.goes_on).is_some() || (after == After::Reply && begins(tail, &w.goes_on_asking).is_some()) || answers(tail)
}

/// The clause tells what somebody else said, and no yes of the caller's stands
/// before that ("yes, she said Monday is fine").
fn reported(list: &[&str]) -> bool {
    let Some(at) = list.iter().position(|t| REPORTS.contains(t)) else {
        return false;
    };
    let mut who = &list[..at];
    while who.len() > 1 && REPORTS_WITH.contains(&who[who.len() - 1]) {
        who = &who[..who.len() - 1];
    }
    let yes = |t: &&str| *t != "a" && (YES_FIRST.contains(t) || YES_FIRST_IN.iter().any(|(y, _)| y == t));
    !who.iter().any(|t| SELF.contains(t)) && !who.split_last().is_some_and(|(_, before)| before.iter().any(yes))
}

/// What stands between two commas.
struct Clause {
    text: String,
    spaced: String,
    compact: String,
    /// Of Chinese and Japanese, which have no spaces between words: the parts
    /// between the spaces there are, without the time. None: another script.
    pieces: Option<Vec<String>>,
    /// The words without the time, in the others.
    tokens: Vec<String>,
    lang: Option<Lang>,
}

impl Clause {
    fn new(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> Self {
        let (spaced, compact) = (fold_spaced(text), fold_compact(text));
        let hangul = compact.chars().any(|c| matches!(c as u32, 0x1100..=0x11FF | 0xAC00..=0xD7A3));
        let cjk = !hangul && compact.chars().any(|c| matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF));
        let pieces = cjk.then(|| {
            // Speech-to-text now and then puts a space after every character, or
            // around digits.
            let list: Vec<&str> = spaced.split_whitespace().collect();
            let apart = list.iter().any(|w| w.chars().count() > 1);
            let ascii = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            let mut joined = String::new();
            for w in list {
                let (before, after) = (ascii(joined.chars().next_back()), ascii(w.chars().next()));
                if (before && after) || (apart && !before && !after) {
                    joined.push(' ');
                }
                joined.push_str(w);
            }
            cut_time(&joined, at).split_whitespace().map(str::to_string).collect()
        });
        let rest = if hangul { cut_time(&spaced, at) } else { spaced.clone() };
        let tokens = rest.split_whitespace().filter(|w| hangul || !is_time_word(w, at)).map(str::to_string).collect();
        Self { text: text.to_string(), spaced, compact, pieces, tokens, lang }
    }

    fn says_no(&self) -> bool {
        let w = &*WORDS;
        let (spaced, compact) = w.with_no.cut(&self.spaced, &self.compact);
        let (spaced, compact) = w.no_no.cut(&spaced, &compact);
        let first = self.pieces.is_some() && compact.split(' ').next().is_some_and(|c| begins(c, &w.no_first).is_some());
        // "Đừng" (don't) folds to the same as "đúng" (right).
        first || self.text.to_lowercase().contains("đừng") || w.no.is_in(&spaced, &compact)
    }

    /// It begins with "but".
    fn is_but(&self) -> bool {
        let w = &*WORDS;
        w.but.words.iter().any(|b| self.spaced.starts_with(b.as_str())) || w.but.glued.iter().any(|b| self.compact.starts_with(b.as_str()))
    }

    fn says_yes(&self) -> bool {
        let w = &*WORDS;
        if w.with_no.is_in(&self.spaced, "") {
            return true;
        }
        if let Some(pieces) = &self.pieces {
            return pieces.iter().any(|p| answers(p)) && !w.but.glued.iter().any(|b| self.compact.find(b.as_str()).is_some_and(|i| i > 0));
        }
        let (spaced, _) = w.no_yes.cut(&self.spaced, "");
        // "Yes but": no yes yet.
        if w.but.words.iter().any(|b| spaced.find(b.as_str()).is_some_and(|i| i > 0)) {
            return false;
        }
        let mut list: Vec<&str> = spaced.split_whitespace().collect();
        while list.len() > 1 && w.lead.contains(list[0]) {
            list.remove(0);
        }
        if reported(&list) {
            return false;
        }
        let from = format!(" {} ", list.join(" "));
        let first = w.first.words.iter().any(|y| from.starts_with(y.as_str())) && !YOUR.iter().any(|y| from.trim_start().starts_with(y));
        let untimed = w.without_time.is_in(&spaced, "") && self.tokens.len() == self.spaced.split_whitespace().count();
        if first || untimed || w.yes.is_in(&spaced, "") || self.says_si() {
            return true;
        }
        let of_the_time = |t: &&str| self.tokens.iter().all(|k| k != t);
        let light = |t: &str| w.light.contains(t) || of_the_time(&t);
        let nothing_else = |list: &[&str]| list.iter().all(|t| light(t) || w.yes_light.contains(*t) || w.alone.contains(*t));
        let own = list.first().and_then(|t| YES_FIRST_IN.iter().find(|(yes, _)| yes == t));
        if own.is_some_and(|(_, lang)| !list.get(1).is_some_and(|t| NAMED.contains(t)) && (self.lang == Some(*lang) || nothing_else(&list[1..]))) {
            return true;
        }
        if list.iter().any(|t| w.alone.contains(*t)) && nothing_else(&list) {
            return true;
        }
        let rest: Vec<&str> = list.iter().copied().filter(|t| !light(t) || w.yes_light.contains(*t)).collect();
        if !rest.is_empty() && rest.iter().all(|t| w.yes_light.contains(*t)) && rest.iter().any(|t| !w.light.contains(*t)) {
            return true;
        }
        let words = self.tokens.iter().filter(|t| !w.light.contains(*t)).count();
        let (_, thai) = w.no_thai.cut("", &self.compact);
        let thai = w.thanks_thai.iter().fold(thai, |said, thanks| said.replace(thanks.as_str(), " "));
        let name = w.names_thai.iter().any(|n| thai.contains(n.as_str()));
        let own = &thai[..w.titles_thai.iter().filter_map(|t| thai.find(t.as_str())).min().unwrap_or(thai.len())];
        (words <= SHORT_WORDS && w.short.is_in(&spaced, "")) || (!name && w.thai.is_in("", own))
    }

    /// It asks, whether or not there is a question mark: speech-to-text often
    /// leaves that out.
    fn asks_back(&self, at: NaiveDateTime) -> bool {
        let w = &*WORDS;
        let spaced = self.spaced.as_str();
        if w.asks_last.words.iter().any(|p| spaced.ends_with(p.as_str())) || w.asks_you.is_in(spaced, "") {
            return true;
        }
        let mut list: Vec<&str> = spaced.split_whitespace().collect();
        let turned = w.asks_turned.words.iter().any(|p| {
            let before = spaced.strip_suffix(p.as_str()).map(|b| b.split_whitespace().next_back().unwrap_or_default());
            before.is_some_and(|b| !TURNED_BY.contains(&b)) || spaced.starts_with(p.as_str())
        });
        if turned && !list.iter().any(|t| OF_ME.contains(t)) {
            return true;
        }
        if list.contains(&"ba") && list.iter().any(|t| FILIPINO.contains(t)) {
            return true;
        }
        while list.len() > 1 && w.lead.contains(list[0]) {
            list.remove(0);
        }
        self.pieces.is_none() && list.len() > 1 && ASKS_FIRST.contains(&list[0]) && (ASKS_SECOND.contains(&list[1]) || is_time_word(list[1], at))
    }

    /// "Sí" and "si" ("if") fold to the same.
    fn says_si(&self) -> bool {
        let first = self.text.split_whitespace().next().unwrap_or_default();
        let all = self.spaced.split_whitespace().all(|w| w == "si");
        fold_compact(first) == "si" && (all || first.chars().any(|c| c.is_alphabetic() && !c.is_ascii()))
    }

    /// "Two is fine": one and two are too common for [`speaks_of`]. Here they
    /// begin an answer that has nothing else in it.
    fn begins_with_hour(&self, at: NaiveDateTime) -> bool {
        let w = &*WORDS;
        let mut list = self.spaced.split_whitespace().skip_while(|t| w.lead.contains(*t)).peekable();
        self.pieces.is_none()
            && list.next().is_some_and(|t| t == crate::booking::hour_word(at))
            && list.peek().is_none_or(|t| *t != "of")
            && list.all(|t| w.light.contains(t) || w.yes_light.contains(t) || is_time_word(t, at))
    }

    /// It has the time in it and no more. `several`: the caller was to choose.
    fn is_only_time(&self, several: bool) -> bool {
        let w = &*WORDS;
        let none = Vec::new();
        let takes = if several { &w.takes_glued } else { &none };
        match &self.pieces {
            Some(pieces) => pieces.iter().all(|p| all_of(p, &[takes, &w.fillers])),
            None => self.tokens.iter().all(|t| w.light.contains(t) || (several && w.takes.contains(t))),
        }
    }
}

struct Sentence<'a> {
    text: &'a str,
    asks: bool,
    clauses: Vec<Clause>,
}

fn sentences(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> Vec<Sentence<'_>> {
    text.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；'])
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .map(|s| {
            let compact = fold_compact(s);
            let asks = s.trim_end().ends_with(['?', '？', '؟']) || WORDS.asks_end.iter().any(|w| compact.ends_with(w.as_str())) || WORDS.asks.iter().any(|w| compact.contains(w.as_str()));
            let clauses = s.split([',', '，', '、', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).map(|c| Clause::new(c, at, lang)).collect::<Vec<_>>();
            // "Yes, can you put me down": what was said before that stands.
            let favor = |c: &Clause| ["can you", "could you", "would you", "will you"].iter().any(|w| c.spaced.contains(&format!(" {w} ")));
            let settles = |c: &Clause| c.says_yes() || (c.tokens.len() < c.spaced.split_whitespace().count() && c.is_only_time(false));
            let asks = asks || clauses.iter().enumerate().any(|(i, c)| c.asks_back(at) && !(favor(c) && clauses[..i].iter().any(settles)));
            Sentence { text: s, asks, clauses }
        })
        .collect()
}

impl Sentence<'_> {
    /// It asks whether what they agreed to is done.
    fn checks_up(&self) -> bool {
        self.asks && WORDS.if_done.is_in(&fold_spaced(self.text), &fold_compact(self.text))
    }

    fn of_earlier(&self) -> bool {
        WORDS.earlier.is_in(&fold_spaced(self.text), &fold_compact(self.text))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stand {
    Open,
    No,
    /// `named`: they said which time.
    Yes { named: bool },
}

/// Where the caller stands on `at` after one turn; true: they spoke of another
/// time in it as well.
fn stand(said: &[Sentence], at: NaiveDateTime, others: &[NaiveDateTime]) -> (Stand, bool) {
    let twin = others.iter().any(|o| o.weekday() == at.weekday() && same_hour(o.time(), at.time()));
    let names = |text: &str| (speaks_of(text, at, others) || (!twin && names_day_and_hour(text, at))) && !speaks_of_another(text, at);
    let names_other = |text: &str| {
        !speaks_of(text, at, others)
            && (speaks_of_another(text, at)
                || others.iter().any(|o| {
                    let rest: Vec<NaiveDateTime> = others.iter().copied().filter(|t| t != o).chain([at]).collect();
                    speaks_of(text, *o, &rest)
                }))
    };
    let shared = others.iter().any(|o| same_hour(o.time(), at.time()));
    let (mut now, mut another) = (Stand::Open, false);
    for s in said {
        if s.asks {
            // "The old one is cancelled, then?"
            if now != Stand::Open && s.checks_up() && (s.of_earlier() || !names_other(s.text)) {
                continue;
            }
            // Asking for another time takes a yes back; "I need not pay now, do I?" does not.
            if wants_move(s.text) || names_other(s.text) || (now == Stand::Open && s.clauses.iter().any(Clause::says_no)) {
                now = Stand::No;
            }
            continue;
        }
        let named = names(s.text) || (!shared && s.clauses.iter().any(|c| c.begins_with_hour(at)));
        let mut refused = false;
        for c in &s.clauses {
            let hour = [1, 2].iter().filter_map(|h| at.with_hour(*h)).any(|t| !same_hour(t.time(), at.time()) && c.begins_with_hour(t));
            let other = hour || names_other(&c.text) || (speaks_of_another(&c.text, at) && !names(&c.text));
            if c.is_but() && now != Stand::Open {
                now = Stand::No;
            }
            if c.says_no() {
                if !other {
                    (now, refused) = (Stand::No, true);
                }
            } else if other {
                another = true;
            } else if c.says_yes() && (now != Stand::No || names(&c.text)) {
                now = Stand::Yes { named: named || now == Stand::Yes { named: true } };
            }
        }
        if named && !refused && s.clauses.iter().all(|c| c.is_only_time(!others.is_empty())) {
            now = Stand::Yes { named: true };
        }
    }
    (now, another)
}

/// The caller agreed to `at`. `turns`: what they said since they were asked
/// about it, the first first; the latest turn that says anything decides.
/// `others`: the other times they were told of. `only`: this is the one they
/// were asked about last, so a bare yes is about it; else they have to name it.
/// The time without a yes is one only when there are several to choose from, or
/// when it is all they say.
pub fn agrees(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], only: bool, lang: Option<Lang>) -> bool {
    for turn in turns.iter().rev() {
        if puts_off(&stated(turn)) || about::undecided(turn, at, lang) {
            return false;
        }
        match stand(&sentences(turn, at, lang), at, others) {
            (Stand::Yes { named }, another) => return named || (only && !another),
            (Stand::No, _) => return false,
            // Another time, and nothing on this one.
            (Stand::Open, true) => return false,
            (Stand::Open, false) => {}
        }
    }
    false
}

/// What the owner typed to one offer put to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferReply {
    Yes,
    No,
    /// Neither: a detail, something to ask or to try, a doubt.
    Neither,
}

/// Whether `text` says yes or no to an offer. Only what begins with a yes is one, for
/// "two days, he is 32" is an answer to something else; "yes, but" and "yes?" are none. A
/// no has to be all they say first: "no onions, please" turns no order down.
/// `at`: the time of the offer, when it has one.
pub fn reply_to_offer(text: &str, at: Option<NaiveDateTime>, lang: Option<Lang>) -> OfferReply {
    reply_in_parts(text, at, lang).0
}

/// The answer `text` to an offer begins with no yes and no no, asks nothing, refuses nothing
/// and puts nothing off: its parts, for a yes that comes after a detail.
pub fn undecided_parts(text: &str, at: Option<NaiveDateTime>, lang: Option<Lang>) -> Vec<&str> {
    let (reply, parts) = reply_in_parts(text, at, lang);
    let on_condition = |p: &&str| SUITS_IF.iter().any(|w| fold_spaced(p).contains(&fold_spaced(w))) || SUITS_IF_GLUED.iter().any(|w| fold_compact(p).contains(&fold_compact(w)));
    if reply == OfferReply::Neither && !parts.iter().any(|p| on_condition(p) && !agreed_alone(p, at, lang)) { parts } else { Vec::new() }
}

/// `part` of an answer is a yes and nothing that is not known goes with it.
pub fn agreed_alone(part: &str, at: Option<NaiveDateTime>, lang: Option<Lang>) -> bool {
    static KNOWN: LazyLock<std::collections::HashSet<String>> = LazyLock::new(|| words(&[YES, YES_FIRST, YES_SHORT, YES_WITH_NO, YES_WITHOUT_TIME, YES_LIGHT, LIGHT, LEAD, &["pour", "with", "over", "para", "com", "con", "für", "avec", "per"]]));
    if tongues::is_fine(part, lang) || (lang.is_none() && tongues::is_fine(part, None)) || deed::done(part) == Some(true) {
        return true;
    }
    let clauses: Vec<Clause> = sentences(part, at.unwrap_or_default(), lang).into_iter().flat_map(|s| s.clauses).collect();
    let known = |c: &Clause| c.pieces.is_some() || c.spaced.split_whitespace().all(|w| KNOWN.contains(w));
    !clauses.is_empty() && clauses.iter().all(|c| c.says_yes() && !c.says_no() && known(c))
}

fn reply_in_parts(text: &str, at: Option<NaiveDateTime>, lang: Option<Lang>) -> (OfferReply, Vec<&str>) {
    let at = at.unwrap_or_default();
    let text = text.trim();
    if let Some(yes) = deed::sign(text) {
        return (if yes { OfferReply::Yes } else { OfferReply::No }, Vec::new());
    }
    let said = sentences(text, at, lang);
    if !said.iter().any(|s| s.asks) && deed::done(text) == Some(false) {
        return (OfferReply::No, Vec::new());
    }
    if said.iter().any(|s| s.asks) || puts_off(&stated(text)) || about::undecided(text, at, lang) || tongues::asks(text) {
        return (OfferReply::Neither, Vec::new());
    }
    let ends = |c: char| tongues::CLAUSE_ENDS.contains(&c) || matches!(c, '.' | '!' | '。' | '！' | '।' | '۔' | '…' | '\n' | ';' | '；' | '/' | '+');
    let parts: Vec<&str> = text.split(ends).map(str::trim).filter(|p| p.chars().any(char::is_alphanumeric)).collect();
    let Some(first) = parts.first() else { return (OfferReply::Neither, Vec::new()) };
    let known = |read: fn(&str, Option<Lang>) -> bool, p: &str| read(p, lang) || (lang.is_some() && read(p, None));
    let short = |p: &str| {
        let letters = p.chars().filter(|c| c.is_alphabetic()).count();
        let spaced = p.split_whitespace().count();
        spaced <= 2 && (letters <= 3 || !p.chars().any(|c| matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x9FFF)))
    };
    let no = |p: &str| known(tongues::is_no, p) || (short(p) && refuses(&[p], at, &[], lang));
    let deed = deed::done(first);
    if no(first) || deed == Some(false) {
        return (OfferReply::No, Vec::new());
    }
    let but = &WORDS.but;
    let turned = said.iter().flat_map(|s| &s.clauses).any(|c| c.is_but() || but.is_in(&c.spaced, "") || (c.pieces.is_some() && but.glued.iter().any(|b| c.compact.contains(b.as_str()))));
    let yes = deed == Some(true) || known(tongues::is_yes, first) || tongues::is_fine(first, lang) || agrees(&[*first], at, &[], true, lang);
    let as_it_is = |p: &str| !but_no_change(p).chars().any(char::is_alphanumeric);
    let last_no = parts[1..].iter().rposition(|p| no(p) && !as_it_is(p)).map(|i| i + 1);
    match (yes, last_no) {
        _ if turned => (OfferReply::Neither, Vec::new()),
        (true, None) => (OfferReply::Yes, parts),
        (true, Some(_)) => (OfferReply::Neither, Vec::new()),
        // "No allergies, no high chair, and the deposit is fine": what comes after the last no.
        (false, last_no) => (OfferReply::Neither, parts[last_no.map_or(0, |i| i + 1)..].to_vec()),
    }
}

/// `text` in small letters without the words that want nothing changed ("no changes",
/// 「不用改」): they take no yes back.
pub fn but_no_change(text: &str) -> String {
    deed::but_no_change(text)
}

/// What `text`, the owner's answer to an offer, names in the languages [`tongues`] has: that
/// it is to be moved, the weekdays (Monday is 0), and the numbers in words. One for each
/// language it may be in.
pub fn named_beside_a_yes(text: &str, lang: Option<Lang>) -> Vec<(bool, Vec<u32>, Vec<u32>)> {
    tongues::named(text, lang).into_iter().map(|n| (n.moves, n.days, n.nums)).collect()
}

/// `text` names the hour of `at`, in one of the languages [`tongues`] has.
pub fn names_hour_there(text: &str, at: NaiveDateTime) -> bool {
    tongues::names_hour(text, at, None)
}

/// `part` of an answer says the hour of `at` back, alone or with a yes.
pub fn takes_hour(part: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    (crate::booking::names_time(part, at) && agrees(&[part], at, &[], true, lang)) || tongues::takes_hour(part, at)
}

/// One of `lines` names the hour of `at`, in the language of the whole `talk`; a telephone
/// number read out names none. None: it is in none of the languages [`tongues`] has.
pub fn hour_on_call(talk: &str, lines: &[&str], at: NaiveDateTime) -> Option<bool> {
    tongues::hour_on_call(talk, lines, at)
}

/// `text` names a day or an hour that is not that of `at`, in one of those.
pub fn names_beyond_there(text: &str, at: NaiveDateTime) -> bool {
    tongues::names_beyond(text, at)
}

/// The last they said of `at` in `turns` is that they do not want it.
pub fn refuses(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let last = turns.iter().rev().map(|turn| stand(&sentences(turn, at, lang), at, others).0).find(|now| *now != Stand::Open);
    last == Some(Stand::No)
}

/// They have taken back a yes to `at` in `turns`, put it off, or gone on to
/// another time.
pub fn takes_back(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    turns.iter().any(|turn| {
        let (now, another) = stand(&sentences(turn, at, lang), at, others);
        puts_off(turn) || about::unsettles(turn, at, lang) || now == Stand::No || (another && now != Stand::Yes { named: true })
    })
}

// ----- a yes to cancelling

/// Words that ask for a cancellation, in scripts with spaces. Forms that tell of
/// one ("cancelled", "cancellation") are not among them.
const CANCEL: &[&str] = &[
    "cancel", "canceling", "cancelling", "cancelar", "cancelarla", "cancelarlo", "cancela", "cancele", "cancelen", "cancelo", "cancelamos", "cancelemos", "cancélala", "cancélalo", "cancélela", "cancélelo", "anular", "anularla", "anularlo",
    "anula", "anule", "anúlala", "anúlalo", "anúlela", "anúlelo", "annuler", "annulez", "annule", "annulons", "absagen", "abzusagen", "absage", "stornieren", "storniere", "storno", "canceln", "desmarcar", "desmarca", "desmarque", "desmarco",
    // it, nl, pl, ru, uk
    "annullare", "annulla", "annulli", "annullala", "annullalo", "disdire", "disdici", "disdica", "cancellare", "cancella", "cancelli", "annuleren", "annuleer", "odwołać", "odwołaj", "odwołuję", "anulować", "anuluj",
    "отменить", "отмените", "отмени", "отменяйте", "отменяй", "отменяем", "отменяю", "отменим", "отмена", "отмену", "скасувати", "скасуйте",
    // vi (see `CANCEL_VI`), id, tr, ar beside `booking::arabic_cancel`, hi
    "hủy", "batalkan", "batal", "dibatalkan", "membatalkan", "iptal", "تلغي", "تلغيه", "تلغيها", "تلغوا", "نلغي", "نلغيه", "نلغيها", "रद्द",
];
const CANCEL_GLUED: &[&str] = &["取消", "キャンセル", "取り消し", "取り消す", "取り消して", "取消し", "取りやめ", "取り止め", "ยกเลิก", "cancel"];

/// What the Korean 취소 ends in when it asks for one.
const CANCEL_KO: &[&str] = &[
    "", "요", "해", "해요", "해줘", "해줘요", "해주세요", "해주십시오", "해주실래요", "해주시겠어요", "할게", "할게요", "할께요", "할래", "할래요", "하겠습니다", "합니다", "하고", "하고싶어요", "하고싶습니다", "하려고", "하려고요", "하려고합니다",
    "해야", "해야해요", "해야돼요", "해야겠어요", "하죠", "하자", "로", "를", "는", "부탁드려요", "부탁드립니다", "부탁해요", "시켜", "시켜줘", "시켜주세요", "맞아요", "예요", "이에요", "입니다",
];

/// Vietnamese words that lose their meaning with their accents: as they fold, and
/// the only spelling that is not a no, a "wait" or somebody's name. "Đừng"
/// (don't) folds to the same as "đúng" (right), "hủy" (cancel) to the name Huy.
const VI_FOLDS: &[(&str, &[&str])] = &[("dung", &["đúng"]), ("cho", &["cho"]), ("doi", &["đổi", "đôi", "đời"])];
const CANCEL_VI: &[&str] = &["hủy", "huỷ"];

/// What goes with it and adds nothing, beside [`LIGHT`] and the words for yes.
const CANCEL_LIGHT: &[&str] = &[
    "my", "our", "want", "need", "like", "have", "must", "let", "let's", "i'd", "you'll", "i've", "we'd", "we'll", "go", "ahead", "appointment", "booking", "reservation", "visit", "slot", "now", "again", "sorry", "afraid", "off", "kindly", "mind",
    "altogether", "completely", "entirely", "actually", "but", "both", "three", "tres", "trois", "drei", "them", "appointments", "bookings", "ambas", "ambos", "citas", "deux", "beide", "beiden", "termine", "duas", "dois", "둘", "다", "모두",
    "quiero", "quisiera", "querría", "necesito", "tengo", "deseo", "cita", "reserva", "turno", "ahora", "mismo", "puede", "puedes", "podría", "podrías", "les", "perdón", "disculpe", "disculpa", "siento", "lamento", "mejor", "así",
    "veux", "voudrais", "voudrait", "souhaite", "souhaiterais", "aimerais", "dois", "faut", "rendez-vous", "rdv", "réservation", "pouvez", "pourriez", "peux", "svp", "désolé", "désolée", "bien", "sûr", "ma", "mon", "notre",
    "möchte", "will", "wollen", "wollte", "würde", "muss", "müssen", "mein", "meinen", "meine", "reservierung", "buchung", "sie", "ihn", "es", "können", "könnten", "kannst", "könntest", "du", "entschuldigung", "leider", "tut", "leid", "lieber",
    "quero", "queria", "gostaria", "preciso", "tenho", "desejo", "consulta", "agendamento", "marcação", "horário", "pode", "poderia", "podia", "você", "meu", "minha", "nosso", "nossa", "desculpe", "desculpa", "vou", "vamos", "eu", "lá",
    // ko
    "예약", "예약을", "예약은", "예약도", "그거", "그것", "그걸", "그냥", "꼭", "제", "내", "싶어요", "싶습니다", "싶은데요", "싶은데", "줘", "줘요", "주십시오", "주시겠어요", "주실래요", "주실", "수", "있나요", "있을까요", "해주시겠어요", "부탁", "부탁드려요",
    "부탁드립니다", "죄송합니다", "죄송해요", "죄송하지만", "죄송한데", "미안해요", "하고", "해야", "돼요", "합니다", "할래요", "그렇게", "지금", "전부", "바로", "맞아요", "좋아요",
    // it, nl, pl, ru, uk
    "vorrei", "voglio", "devo", "appuntamento", "prenotazione", "favore", "può", "potrebbe", "wil", "ik", "mijn", "de", "het", "afspraak", "alstublieft", "alsjeblieft", "kunt", "u", "proszę", "chcę", "wizytę", "wizyta", "to",
    "пожалуйста", "запись", "записи", "встречу", "бронь", "прием", "хочу", "хотел", "хотела", "хотели", "бы", "нужно", "надо", "давайте", "давай", "можно", "можете", "могли", "вы", "мне", "мою", "эту", "это", "ее", "его", "я", "прошу", "просто",
    "все", "спасибо", "извините", "простите", "тогда", "лучше", "ну", "точно", "будь", "ласка", "запис", "так",
    // vi, id, tr
    "dạ", "ạ", "ừ", "lịch", "hẹn", "cuộc", "buổi", "giúp", "giùm", "dùm", "hộ", "cho", "em", "anh", "chị", "cô", "chú", "bác", "con", "cháu", "nhé", "nha", "đi", "luôn", "rồi", "đó", "này", "muốn", "cần", "xin", "làm", "ơn", "cảm", "nhờ",
    "bạn", "tôi", "mình", "với", "ơi", "đặt", "chỗ", "phải", "là", "thì", "saja", "aja", "tolong", "janji", "janjinya", "ya", "mau", "ingin", "mohon", "itu", "edin", "et", "edelim", "ediyorum", "etmek", "istiyorum", "lütfen", "olsun",
    "randevu", "randevumu", "randevuyu",
    // ar, hi
    "من", "فضلك", "لو", "سمحت", "سمحتي", "رجاء", "أرجوك", "الموعد", "موعدي", "موعد", "الحجز", "حجزي", "أريد", "أبغى", "ابي", "بدي", "عايز", "عايزة", "عاوز", "أيوه", "شكرا", "هذا", "ذلك", "هو", "خلاص", "يا", "أن", "ممكن", "يمكنك", "كر", "कर",
    "दीजिए", "दो", "दें", "करें", "करना", "है", "चाहता", "चाहती", "हूँ", "हूं", "मैं", "कृपया", "अपॉइंटमेंट", "बुकिंग",
];
const CANCEL_LIGHT_GLUED: &[&str] = &[
    "想要", "想", "要", "幫我", "幫忙", "幫", "給我", "請你", "請您", "請", "麻煩你", "麻煩您", "麻煩", "你們", "你", "您", "直接", "先", "全部", "兩個", "兩筆", "三個", "三筆", "両方", "都", "完全", "預約", "這筆", "那筆", "這一筆", "那一筆", "這一個", "那一個", "這場", "那場", "這一場", "那一場", "這次", "那次", "訂位",
    "約", "掉", "一下", "把", "它", "將", "確認", "行", "必須", "需要", "決定", "還是", "原本", "原來", "剛剛", "剛才", "剛", "說", "謝謝", "感謝", "多謝", "辛苦了", "再見", "拜拜", "掰掰", "不好意思", "對不起", "抱歉", "能否", "能", "嗎", "呢", "啦",
    "してください", "して下さい", "してほしい", "して欲しい", "しておいて", "しといて", "してもらえ", "していただけ", "して頂け", "もらえ", "いただけ", "頂け", "くれ", "ますか", "ませんか", "ないでしょうか", "ますでしょうか", "ください", "下さい", "して", "したい", "する",
    "させていただきます", "させていただき", "させて", "いただきます", "いただき", "お願いできますか", "んですけど", "んですが", "のですが", "んです", "すみません", "すいません", "申し訳ありません", "申し訳ございません", "ありがとう", "一旦", "とりあえず", "やっぱり", "やはり",
    "今回", "もう", "けど",
    "ได้", "เลย", "ครับ", "ค่ะ", "คะ", "นะ", "นัด", "ช่วย", "ให้", "หน่อย", "ขอ", "ด้วย", "ต้องการ", "อยาก", "การจอง", "จอง", "ใช่", "ตกลง", "โอเค", "ผม", "ฉัน", "ดิฉัน",
];

/// Asked as a question, still the wish: "could you cancel it?" "Does that cost
/// anything?" is not.
const REQUESTS: &[&str] = &[
    "can you", "could you", "would you", "will you", "please", "puede", "puedes", "podría", "podrías", "por favor", "pouvez-vous", "pourriez-vous", "vous pouvez", "vous pourriez", "tu peux", "s'il vous plaît", "können sie", "könnten sie", "kannst du",
    "könntest du", "bitte", "pode", "poderia", "podia", "можете", "могли бы", "пожалуйста", "ممكن", "يمكنك", "من فضلك",
];
const REQUESTS_GLUED: &[&str] = &["幫我", "幫忙", "麻煩", "請你", "請您", "もらえ", "いただけ", "頂け", "くれ", "ください", "下さい", "お願いでき", "주시겠", "주실래", "주실수", "줄래"];

/// What has a no in it and is none, beside [`YES_WITH_NO`].
const CANCEL_NO_NO: &[&str] = &["no worries", "no rush", "no hurry", "no hassle", "if you could", "if you can", "if possible", "si puede", "si es posible", "si vous pouvez", "si possible", "wenn sie könnten", "wenn du könntest", "wenn möglich", "se puder", "se possível"];
const CANCEL_NO_NO_GLUED: &[&str] = &[
    "不好意思", "對不起", "對不住", "不客氣", "不用客氣", "不用謝", "不要緊", "不錯", "沒關係", "沒什麼問題", "沒啥問題", "無問題", "唔好意思", "唔該", "唔緊要", "すみません", "すいません", "申し訳ありません", "申し訳ございません", "申し訳ない", "構いません", "かまいません", "間違いございません",
    "ごめんなさい", "もらえませんか", "もらえないでしょうか", "いただけませんか", "いただけないでしょうか", "頂けませんか", "頂けないでしょうか", "くれませんか", "문제없",
];

/// Any no. One of these beside a word for cancelling is never a yes: taken for one,
/// "don't cancel it" costs an appointment.
const CANCEL_NO: &[&str] = &[
    "no", "nope", "nah", "not", "never", "cannot", "can't", "won't", "don't", "dont", "didn't", "doesn't", "isn't", "wouldn't", "shouldn't", "couldn't", "haven't", "nothing", "none", "neither", "without", "stop", "avoid", "rather than", "instead of", "if", "unless",
    "nunca", "jamás", "tampoco", "nada", "ninguna", "ninguno", "nenhum", "nenhuma", "rien", "aucun", "aucune", "sin", "en vez", "en lugar", "non", "pas", "jamais", "ne", "n", "sans", "au lieu", "nein", "nee", "nö", "nicht", "nichts", "nie", "niemals", "kein", "keine", "keinen", "keinesfalls", "ohne", "statt", "wenn", "falls",
    "não", "nem", "sem", "em vez", "안", "못", "아뇨", "아냐", "niet", "geen", "nechci", "нет", "не", "ни", "нельзя", "никогда", "ні", "όχι", "δεν", "μην", "μη", "לא", "אל", "בלי", "không", "chưa", "chẳng", "chả", "khỏi", "tidak", "nggak",
    "enggak", "gak", "tak usah", "tak perlu", "tak jadi", "bukan", "belum", "jangan", "hindi", "huwag", "wag", "hayır", "değil", "etme", "etmeyin", "etmeyelim", "istemiyorum", "yok", "olmaz", "لا", "ولا", "مش", "موش", "مو", "ليس", "ما", "لم", "لن", "بدون", "بلا", "بلاش", "كلا",
    "नहीं", "नही", "मत", "ना", "न",
];
const CANCEL_NO_GLUED: &[&str] = &[
    "不", "沒", "別", "勿", "甭", "冇", "唔", "未", "毋", "莫", "無", "免", "算了", "いや", "いえ", "ううん", "ない", "ません", "なく", "せず", "さず", "ずに", "だめ", "ダメ", "なし", "キャンセルをやめ", "キャンセルはやめ", "キャンセルやめ", "はいいです", "はいいよ", "はいいや", "はいいわ",
    "は大丈夫", "は結構", "やっぱりいい", "もういい", "違", "ちがい", "ちがう", "아니", "하지마", "하지말", "지마", "지말", "지않", "말고", "말아", "안해", "안할", "안합", "안하", "취소안", "취소못", "필요없", "싫", "ไม่", "อย่า", "تلغيش", "تلغوش", "لاتلغ", "ماتلغ",
];

/// They want to have it after all, mean another one, or are not done yet.
const NOT_OFF: &[&str] = &[
    // They keep it. Some of it is a yes to a time.
    "keep", "leave it", "leave that", "leave as", "as it is", "as planned", "stay", "stays", "stand", "stands", "still on", "still want", "still coming", "i'll be there", "be there", "i'll come", "we'll come", "i will come", "i'm coming", "we're coming",
    "i can make it", "see you then", "see you there", "i'll take it", "i'll take that", "book it", "book that", "book me in", "count me in", "free", "available",
    "déjala", "déjalo", "déjela", "déjelo", "dejarla", "dejarlo", "dejar", "mantener", "mantenerla", "mantenga", "mantén", "mantenla", "conservar", "se queda", "quede", "voy a ir", "iré", "asistiré", "ahí estaré", "allí estaré", "libre", "disponible",
    "laissez", "laisse", "laisser", "gardez", "garde", "garder", "maintenir", "maintenez", "conserver", "je viens", "je viendrai", "je serai là", "dispo",
    "stehen", "lassen", "lass", "behalten", "behalte", "bleibt", "bleiben", "ich komme", "wir kommen", "bin dabei", "frei", "deixa", "deixe", "deixar", "manter", "mantém", "mantenha", "conservar", "vou sim", "vou comparecer", "vou aparecer", "estarei", "livre",
    "disponível", "pode marcar", "pode agendar", "posso", "lascia", "lasciala", "tenere", "mantenere", "vengo", "оставьте", "оставь", "оставим", "оставить", "сохраните", "приду", "придем", "приедем", "буду", "giữ", "để nguyên", "vẫn đến", "vẫn đi",
    "sẽ đến", "tetap", "biarkan", "kalsın", "geleceğim", "اتركه", "اتركها", "خليه", "خليها", "أبق", "أبقي", "أبقه", "احتفظ", "سأحضر", "سآتي", "không sao", "tidak apa-apa",
    // Another one.
    "wrong", "mistake", "the other", "other one", "another one", "different one", "other appointment", "other booking", "second one", "la otra", "el otro", "otra cita", "otra reserva", "equivocado", "equivocada", "l'autre", "un autre", "autre rendez-vous", "erreur",
    "andere", "anderen", "anderer", "anderes", "falsch", "falsche", "falschen", "a outra", "o outro", "outra consulta", "outra reserva", "errado", "errada", "другой", "другую", "другое", "другая", "ошиблись", "khác", "nhầm", "الآخر", "الثاني", "غلط",
];
const NOT_OFF_GLUED: &[&str] = &[
    "留著", "留住", "保留", "維持", "照舊", "照常", "照原", "照約", "放著", "會去", "會到", "會過去", "去得了", "能去", "要去", "有空", "得閒", "就約", "就訂", "就定", "到時見", "到時候見", "そのまま", "残し", "維持", "キープ", "伺い", "伺う", "行きます", "行く", "行けます", "いけます",
    "参ります", "予定通り", "予定どおり", "空いて", "都合いい", "都合がいい", "그대로", "유지", "놔두", "놔둬", "두세요", "둘게", "남겨", "갈게", "갈수", "가겠", "갑니다", "เก็บไว้", "เหมือนเดิม", "จะไป",
    "另一", "另外一", "另外那", "另外的", "其他", "其它", "第二", "第三", "換一", "搞錯", "弄錯", "講錯", "錯了", "別の", "他の", "ほかの", "もう一つ", "もう一件", "다른", "틀렸", "틀려", "잘못",
];

/// By itself it may as well mean "no thanks".
const EITHER_WAY_GLUED: &[&str] = &["大丈夫", "いい", "結構", "괜찮"];

struct CancelWords {
    said: std::collections::HashSet<String>,
    said_glued: Vec<String>,
    known: std::collections::HashSet<String>,
    known_glued: Vec<String>,
    requests: Lists,
    no_no: Lists,
    no: Lists,
    not_off: Lists,
    either_way: Vec<String>,
}

static CANCEL_WORDS: LazyLock<CancelWords> = LazyLock::new(|| {
    let answers: Vec<&str> = ANSWERS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    CancelWords {
        said: words(&[CANCEL]),
        said_glued: glued(CANCEL_GLUED),
        known: words(&[CANCEL_LIGHT, LIGHT, LEAD, YES_LIGHT, YES_FIRST, YES_SHORT, YES_ALONE]),
        known_glued: glued(&[CANCEL_GLUED, CANCEL_LIGHT_GLUED, FILLERS, PARTICLES, &answers].concat()),
        requests: Lists::of(REQUESTS, REQUESTS_GLUED),
        no_no: { let mut l = no_no(CANCEL_NO_NO_GLUED); l.words.extend(CANCEL_NO_NO.iter().map(|w| fold_spaced(w))); l },
        no: Lists::of(&[CANCEL_NO, NOT].concat(), &[CANCEL_NO_GLUED, NOT_GLUED].concat()),
        not_off: Lists::of(NOT_OFF, NOT_OFF_GLUED),
        either_way: glued(EITHER_WAY_GLUED),
    }
});

impl Clause {
    /// It asks to cancel, and there is nothing in it that is not known: "cancel
    /// my appointment, please", not "the cancellation fee".
    fn cancels(&self) -> bool {
        let w = &*CANCEL_WORDS;
        let thai = self.compact.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F)).then(|| [self.compact.clone()]);
        if let Some(pieces) = self.pieces.as_deref().or(thai.as_ref().map(|t| &t[..])) {
            return pieces.iter().all(|p| all_of(p, &[&w.known_glued])) && w.said_glued.iter().any(|c| pieces.iter().any(|p| p.contains(c.as_str())));
        }
        let list: Vec<&str> = self.spaced.split_whitespace().collect();
        // "Si cancelo", not "sí, cancelo".
        if list.len() > 1 && list[0] == "si" && !self.says_si() {
            return false;
        }
        let vi = || self.text.to_lowercase().split_whitespace().any(|t| CANCEL_VI.iter().any(|c| t.trim_matches(|c: char| !c.is_alphanumeric()) == *c));
        // "Sagen Sie ihn ab".
        let apart = |t: &str| t == "ab" && list.iter().any(|v| matches!(*v, "sag" | "sage" | "sagen"));
        let said = |t: &str| {
            (w.said.contains(t) && (t != "huy" || vi())) || crate::booking::arabic_cancel(t) || t.strip_prefix("취소").is_some_and(|end| CANCEL_KO.contains(&end)) || apart(t)
        };
        let known = |t: &str| w.known.contains(t) || (matches!(t, "sag" | "sage" | "sagen") && list.contains(&"ab"));
        self.tokens.iter().any(|t| said(t)) && self.tokens.iter().all(|t| said(t) || known(t))
    }
}

/// Whether one turn of the caller's agrees to cancel the appointment at `at`;
/// None: it says nothing on it. Unlike a time, which may be refused and agreed to
/// in one breath, a single no, "wait" or word of another one is enough against it.
fn agrees_off(turn: &str, at: NaiveDateTime, lang: Option<Lang>) -> Option<bool> {
    let w = &*CANCEL_WORDS;
    // Sentence by sentence: 「…ください。やっぱり…」 has no いや in it.
    let compact = turn.split(['.', '!', '?', '。', '！', '？', '؟', '।', '\n']).map(fold_compact).collect::<Vec<_>>().join(" ");
    let spaced = fold_spaced(turn);
    let mistaken = WORDS.my_mistake.is_in(&spaced, &compact);
    let (spaced, compact) = WORDS.my_mistake.cut(&spaced, &compact);
    if puts_off(&stated(turn)) || about::still_to_see(turn) || w.not_off.is_in(&spaced, &compact) {
        return Some(false);
    }
    let lower = turn.to_lowercase();
    let misread = |t: &str| {
        let folded = fold_compact(t);
        VI_FOLDS.iter().any(|(fold, spelled)| folded == *fold && !t.is_ascii() && !spelled.contains(&t))
    };
    if lower.split(|c: char| c.is_whitespace() || c.is_ascii_punctuation()).any(misread) {
        return Some(false);
    }
    let (spaced, compact) = WORDS.with_no.cut(&spaced, &compact);
    let (spaced, compact) = w.no_no.cut(&spaced, &compact);
    if w.no.is_in(&spaced, &compact) || crate::booking::speaks_of_moving(turn) || speaks_of_another(turn, at) {
        return Some(false);
    }
    // "Sorry, my mistake, the one on the 29th": that is the one they were asked about.
    let mut yes = mistaken && speaks_of(turn, at, &[]);
    for s in sentences(turn, at, lang) {
        let cancels = s.clauses.iter().any(Clause::cancels);
        if s.asks {
            if yes && s.checks_up() {
                continue;
            }
            if cancels && w.requests.is_in(&fold_spaced(s.text), &fold_compact(s.text)) {
                yes = true;
            } else if crate::booking::wants_cancel(s.text) {
                return Some(false);
            }
            continue;
        }
        for c in &s.clauses {
            if c.cancels() {
                yes = true;
            } else if c.is_but() {
                return Some(false);
            } else if begins(&c.compact, &w.either_way).is_none() {
                yes |= c.says_yes();
            }
        }
    }
    yes.then_some(true)
}

/// The caller agreed to cancel the appointment at `at` that they have. `turns`:
/// what they said since they were asked, the first first; the latest turn that
/// says anything on it decides. To ask for it again ("cancel it, please") is a yes.
pub fn agrees_to_cancel(turns: &[&str], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    turns.iter().rev().find_map(|turn| agrees_off(turn, at, lang)).unwrap_or(false)
}

// ----- question and answer, as the call was written down

/// One side's words up to the other's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub caller: bool,
    pub text: String,
}

/// Before a full stop that ends no sentence: "10 a.m.", "Mr. Wang".
const SHORT_FORMS: &[&str] = &["am", "a.m", "pm", "p.m", "mr", "mrs", "ms", "dr", "sr", "sra", "m", "st", "no", "a", "p"];
/// A question by itself after the time was said: "…, December 29th. Is that right?"
const RIGHT: &[&str] = &["right", "correct", "ok", "okay", "works", "work", "good", "fine", "bien", "correcto", "convient", "correct", "parfait", "richtig", "passt", "recht", "certo", "bom", "맞나요", "맞으세요", "맞으신가요", "맞을까요", "괜찮으세요", "괜찮으신가요", "괜찮으실까요", "betul", "benar", "đúng"];
const RIGHT_GLUED: &[&str] = &["對嗎", "對吧", "可以嗎", "好嗎", "行嗎", "沒錯吧", "方便嗎", "よろしい", "いいですか", "大丈夫ですか", "間違いない", "お間違い"];

/// The sentences of what the AI said. Its dates and hours have full stops in them.
fn lines_of(text: &str) -> Vec<&str> {
    let (mut out, mut from) = (Vec::new(), 0);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (n, (i, c)) in chars.iter().enumerate() {
        let end = i + c.len_utf8();
        let ends = match c {
            '!' | '?' | '。' | '！' | '？' | '؟' | '।' | '\n' => true,
            '.' => {
                let word = text[from..*i].split_whitespace().next_back().unwrap_or_default().to_lowercase();
                let next = chars[n + 1..].iter().map(|(_, c)| *c).find(|c| !c.is_whitespace());
                !word.ends_with(|c: char| c.is_ascii_digit()) && !SHORT_FORMS.contains(&word.as_str()) && next.is_none_or(|c| !c.is_lowercase() && !matches!(c, ',' | '.'))
            }
            _ => false,
        };
        if ends {
            out.push(&text[from..end]);
            from = end;
        }
    }
    out.push(&text[from..]);
    out.retain(|s| s.chars().any(char::is_alphanumeric));
    out
}

fn is_question(sentence: &str) -> bool {
    let compact = fold_compact(sentence);
    sentence.trim_end().ends_with(['?', '？', '؟']) || WORDS.asks_end.iter().any(|w| compact.ends_with(w.as_str())) || WORDS.asks.iter().any(|w| compact.contains(w.as_str()))
}

/// It wants an answer: a question, or 「…ですね」, which speech-to-text and people
/// leave at that.
fn invites(sentence: &str) -> bool {
    // Indonesian "…, ya." and Vietnamese "nhé" ask as well.
    let end = sentence.trim_end().trim_end_matches('.').to_lowercase();
    is_question(sentence) || end.ends_with(", ya") || end.ends_with(" nhé") || ["ね", "よね", "吧"].iter().any(|w| fold_compact(sentence).ends_with(&fold_compact(w)))
}

/// The words have the day and the hour of `at` in them. In a language whose days
/// and hours are not known the numbers do, when nothing in it is another time.
pub fn names_in_full(text: &str, at: NaiveDateTime) -> bool {
    if names_day_and_hour(text, at) {
        return true;
    }
    let numbers: Vec<u32> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let count = |n: u32| numbers.iter().filter(|x| **x == n).count();
    let (day, hour, h12) = (at.day(), at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 });
    let hours = count(hour) + if h12 == hour { 0 } else { count(h12) };
    let both = if day == hour || day == h12 { hours > 1 } else { count(day) > 0 && hours > 0 };
    both && !speaks_of_another(text, at)
}

/// Asked in the same breath, but not the thing itself: to pass something on, how it
/// goes, what it costs, a name, a number.
const ASIDE: &[&str] = &[
    "pass on", "pass that", "pass it", "pass this", "pass along", "pass your", "let him know", "let her know", "let them know", "tell him", "tell her", "tell mr", "tell ms", "tell them", "message", "how to", "how do", "how does", "how it works", "know how",
    "find out", "know about", "know more", "asking about", "ask about", "wondering", "fee", "fees", "cost", "costs", "charge", "price", "name", "phone number", "number", "reach you", "call you back", "contact", "policy",
    "decirle", "avisar", "avise", "avisarle", "transmitir", "transmita", "transmitirle", "comunicar", "comunicarle", "recado", "mensaje", "cómo cancelar", "cómo se", "cómo hacer", "cómo funciona", "cuánto", "cuesta", "precio", "tarifa", "costo", "coste", "nombre", "teléfono", "número", "saber",
    "transmettre", "transmette", "transmets", "prévenir", "préviens", "message", "comment", "combien", "coûte", "prix", "tarif", "frais", "nom", "numéro", "téléphone", "savoir",
    "ausrichten", "ausrichte", "weitergeben", "weitergebe", "weiterleiten", "weiterleite", "mitteilen", "bescheid", "nachricht", "wie man", "wie das", "wie es geht", "wie funktioniert", "wie geht", "wieviel", "wie viel", "kosten", "kostet", "preis", "gebühr", "gebühren", "name", "namen", "nummer", "telefonnummer", "wissen",
    "transmitir", "avisar", "mensagem", "dizer a", "como faz", "como fazer", "como funciona", "como cancelar", "como posso", "quanto", "custa", "preço", "taxa", "nome", "número", "telefone",
    "nhắn lại", "chuyển lời", "nói lại", "báo lại", "làm sao", "thế nào", "bao nhiêu", "chi phí", "phí hủy", "tên gì", "tên của", "quý danh", "số điện thoại", "cách hủy", "cách đổi",
    "sampaikan", "disampaikan", "menyampaikan", "beritahu", "titip pesan", "ada pesan", "bagaimana", "cara", "berapa", "biaya", "harga", "nama", "nomor", "telepon",
    "أبلغ", "أبلغه", "أبلغها", "أقوله", "أوصل", "رسالة", "كيف", "ازاي", "إزاي", "طريقة", "كام", "بكم", "رسوم", "تكلفة", "سعر", "اسم", "اسمك", "رقم", "تعرف", "تستفسر",
];
const ASIDE_GLUED: &[&str] = &[
    "轉達", "轉告", "轉述", "傳話", "留言", "跟他說", "跟她說", "和他說", "告訴他", "告訴她", "讓他知道", "通知他", "同佢講", "話佢知", "怎麼", "怎樣", "點樣", "如何", "流程", "手續", "步驟", "方法", "規定", "想了解", "要了解", "是了解", "了解一下", "想知道", "想問", "費用", "要錢", "多少錢", "幾多錢", "收費", "價錢", "價格",
    "姓名", "名字", "貴姓", "大名", "怎麼稱呼", "電話", "號碼", "聯絡", "伝え", "転送", "伝言", "方法", "やり方", "手順", "仕方", "どうやって", "どのように", "どうすれば", "料金", "費用", "いくら", "手数料", "名前", "番号", "連絡先", "お知りに", "ご存じ", "전달", "전해", "메모", "방법", "어떻게", "절차", "비용", "요금", "얼마", "수수료", "성함",
    "이름", "연락처", "번호", "궁금", "알고싶", "ฝากบอก", "แจ้งให้", "บอกคุณ", "บอกเขา", "ฝากข้อความ", "ยังไง", "อย่างไร", "วิธี", "ขั้นตอน", "เท่าไหร่", "ค่าใช้จ่าย", "ค่าธรรมเนียม", "ชื่อ", "เบอร์",
];
/// Said after the question: the owner decides, or gets back to them. A yes is to that.
const WITH_OWNER: &[&str] = &[
    "pass", "let him know", "let her know", "check with", "confirm with", "get back to you", "let you know", "transmitiré", "avisaré", "comunicaré", "diré", "transmets", "transmettrai", "préviendrai", "ausrichten", "ausrichte", "weitergeben", "weiterleiten", "melden", "avisarei", "transmitirei", "retorno",
    "chuyển lời", "báo lại", "nhắn lại", "sampaikan", "disampaikan", "kabari", "أبلغه", "هبلغه", "سأبلغه",
];
const WITH_OWNER_GLUED: &[&str] = &["轉達", "轉告", "再跟您", "再跟你", "再回覆", "再通知", "先生確認", "小姐確認", "跟他確認", "王生確認", "話你知", "伝え", "確認のうえ", "確認の上", "折り返し", "전달", "다시연락", "연락드리", "แจ้งให้", "ติดต่อกลับ"];

/// To look something up first: a yes to that is one to looking, and what is found then
/// is asked about anew.
const LOOKS: &[&str] = &[
    "look up", "look it up", "look that up", "check if", "check whether", "check that", "check it", "check first", "check availability", "check the calendar", "check the schedule", "me to check", "me check", "i check", "see if", "see whether", "whether",
    "compruebe", "comprobar", "consultar", "consulte", "consulto", "que revise", "que verifique", "que mire", "mirar si", "miro si", "que busque", "vérifie", "vérifier si", "vérifier d'abord", "que je regarde", "je regarde", "regarder si", "consulter", "que je cherche",
    "nachsehen", "nachschauen", "nachsehe", "nachschaue", "prüfen", "prüfe", "überprüfen", "überprüfe", "ob", "que eu verifique", "verificar se", "que eu veja", "ver se", "checar se", "que eu cheque", "que eu confira", "que eu olhe",
    "em kiểm tra", "tôi kiểm tra", "kiểm tra giúp", "kiểm tra trước", "kiểm tra lại", "kiểm tra xem", "xem giúp", "xem thử", "tra giúp", "saya cek", "cek dulu", "cekkan", "saya periksa", "periksa dulu", "lihat dulu", "أشوف", "أشوفلك", "نشوف", "أتحقق", "أتأكد إذا", "أراجع", "أبحث",
];
const LOOKS_GLUED: &[&str] = &[
    "幫您查", "幫你查", "幫忙查", "查一下", "查查", "查詢", "查看", "先查", "我查", "幫您看", "幫你看", "我看一下", "先看一下", "先看看", "確認一下有沒有", "調べ", "確認してみ", "確認しましょうか", "確認いたしましょうか", "確認しておき", "空きを確認", "空き状況", "알아볼", "알아봐", "조회", "찾아볼", "찾아봐", "확인해볼", "확인해드릴", "확인해봐",
    // Thai has no marks between sentences: only where it is offered.
    "ให้เช็ก", "ให้เช็ค", "ให้ตรวจสอบ", "ให้ดิฉันเช็ก", "ให้ดิฉันเช็ค", "ให้ดิฉันตรวจสอบ", "เช็กก่อน", "เช็คก่อน", "ตรวจสอบก่อน", "ดูให้ก่อน",
];
/// That was done before, or is the owner's to do: what is asked with it is another matter.
const LOOKED: &[&str] = &["check with", "ai vérifié", "avons vérifié", "ai regardé", "đã kiểm tra", "kiểm tra thấy", "kiểm tra thì", "kiểm tra rồi", "sudah saya cek", "sudah cek", "sudah dicek", "saya cek tadi"];
const LOOKED_GLUED: &[&str] = &[
    "檢查", "有幫您查詢", "有幫你查詢", "有幫您查", "有幫你查", "查到", "查了一下", "查了", "查過", "查好", "查詢了", "查詢到", "查詢過", "查詢結果", "查看了", "看了一下", "看了", "看到", "調べました", "調べたところ", "調べしたところ", "調べしました", "調べいたしました", "조회한", "조회했", "조회결과", "조회해보니", "알아보니",
];

/// Whether they need anything else, in the AI's words: a no is to that.
const ELSE: &[&str] = &[
    "anything else", "something else", "anything more", "what else", "any other", "algo más", "alguna otra", "algún otro", "otra cosa", "autre chose", "d'autres", "d'autre", "sonst noch", "noch etwas", "noch was", "etwas anderes", "weitere", "mais alguma", "algo mais", "mais algum", "outra coisa",
    "gì nữa", "gì khác", "thêm gì", "ada lagi", "ada yang lain", "hal lain", "lainnya", "حاجة تانية", "شيء آخر", "شي تاني", "أي خدمة تانية",
];
const ELSE_GLUED: &[&str] = &["其他", "其它", "別的", "還有什麼", "還有事", "還需要什麼", "還需要幫", "還需要協助", "還需要我", "仲有咩", "仲有冇", "他に", "ほかに", "その他", "다른", "더필요", "더도와", "또필요", "อะไรอีก", "อย่างอื่น", "เรื่องอื่น", "เพิ่มเติม"];

/// Of making or changing an appointment: in the AI's question, or what the caller
/// rang for. "Tuesday at ten, right?" by itself may be about anything.
const SETS: &[&str] = &[
    "book", "booked", "booking", "schedule", "scheduled", "scheduling", "set up", "set that up", "appointment", "meeting", "meet", "reserve", "reservation", "table", "confirm", "lock", "put you down", "move", "moved", "change", "changed", "reschedule", "switch", "arrange", "visit", "bring my car", "get together",
    "cita", "citas", "reserva", "reservar", "agendar", "confirmar", "confirmo", "concertar", "coordinar", "visita", "reunión", "quedar", "quedamos", "dejamos", "cambiar", "cambiarla", "mover", "moverla", "pasarla", "programar", "reprogramarla",
    "rendez", "réserver", "réservation", "confirme", "confirmer", "fixer", "déplacer", "décaler", "visite", "réunion", "termin", "buchen", "reservieren", "vereinbaren", "festhalten", "eintragen", "verschieben", "verlegen", "besuch", "treffen", "zusammensetzen", "ausmachen",
    "marcar", "consulta", "horário", "encontrar", "passar", "mudar", "fica", "lịch", "hẹn", "đặt", "đổi", "chốt", "janji", "jadwal", "jadwalnya", "dijadwalkan", "reservasi", "pertemuan", "temu", "bertemu", "ketemu", "catat", "digeser", "rancang", "jadual", "afspraak", "reserveren", "boeken",
    "ميعاد", "الميعاد", "موعد", "الموعد", "حجز", "الحجز", "أحجز", "احجز", "تحجز", "أأكد", "أأكده", "اجتماع", "أغيره", "تغيير",
];
const SETS_GLUED: &[&str] = &[
    "約", "訂", "安排", "敲定", "定下", "保留", "記下", "記錄", "登記", "改到", "改成", "改為", "改去", "更改", "改期", "改時間", "見面", "拜訪", "面試", "看房", "開會", "剪頭髮", "book", "予約", "面会", "打ち合わせ", "ミーティング", "お取り", "登録", "手配", "変更", "確定", "内見", "예약", "약속", "일정", "변경", "확정", "미팅", "만나", "방문", "นัด", "จอง", "เลื่อน", "ประชุม",
];

/// "That time": the one that was just named.
const THAT_TIME: &[&str] = &["that time", "that day", "that one", "esa hora", "ese día", "ese horario", "cet horaire", "cette heure", "die zeit", "der termin", "esse horário", "그때", "그 시간", "giờ đó", "jam itu", "الميعاد ده"];
const THAT_TIME_GLUED: &[&str] = &["那個時間", "這個時間", "那時間", "那個時候", "那天", "その時間", "その日時", "그시간", "เวลานั้น"];

/// "Nothing else, thanks" to whether there is anything else.
const NO_MORE: &[&str] = &[
    "no that's all", "no that's it", "no that's everything", "that's all", "that's it", "that's everything", "nothing else", "nothing more", "no thanks", "no thank you", "no i'm good", "no eso es todo", "nada más", "no gracias", "non c'est tout", "c'est tout", "rien d'autre", "non merci", "nein das war's", "das war's", "das ist alles",
    "nichts mehr", "nein danke", "não é só isso", "é só isso", "só isso", "mais nada", "não obrigado", "não obrigada", "아니요 없어요", "없어요", "없습니다", "아니요 괜찮아요", "괜찮아요", "không có gì", "không cần", "không còn gì", "tidak ada", "tidak terima kasih", "itu saja", "itu aja", "sudah cukup", "لا شكرا", "لا خلاص", "لا بس كده",
];
const NO_MORE_GLUED: &[&str] = &["沒有了", "沒有其他", "沒有別的", "沒別的", "沒了", "不用了", "沒事了", "冇喇", "冇啦", "特にありません", "特にない", "ありません", "大丈夫です", "ไม่มีแล้ว", "ไม่มีครับ", "ไม่มีค่ะ"];
/// The "no" itself, before what else they say.
const NO_WORD: &[&str] = &["no", "nope", "non", "nein", "não", "아니", "아니요", "아뇨", "không", "tidak", "nggak", "enggak", "gak", "لا", "nee"];
const NO_WORD_GLUED: &[&str] = &["不用了", "不用", "不要了", "不要", "不必", "不了", "不", "算了", "唔使", "唔好", "いいえ", "いえ", "いや", "ไม่"];

/// They ask about other appointments of theirs, or anything else: that says nothing of
/// the one just spoken of.
const OF_OTHERS: &[&str] = &[
    "any other", "anything else", "something else", "still booked", "anything still", "otra cita", "otras citas", "autre rendez-vous", "autres rendez-vous", "andere termine", "outra consulta", "outras consultas", "lịch khác", "lịch nào khác", "janji lain", "مواعيد تانية", "مواعيد أخرى",
];
const OF_OTHERS_GLUED: &[&str] = &["他に", "ほかに", "他の日", "他の予約", "其他預約", "其他的預約", "別的預約", "還有別的", "還有其他", "다른예약", "นัดอื่น"];

/// One just set is not to be after all, in so many words.
const UNSET: &[&str] = &[
    "don't book", "do not book", "don't bother booking", "scrap that", "scratch that", "don't want it after all", "no la reserve", "no lo reserve", "no reserve", "no me apunte", "ne réservez pas", "ne réserve pas", "pas la peine de réserver", "doch nicht buchen", "nicht buchen", "nicht eintragen", "doch keinen termin",
    "não marca", "não marque", "não precisa marcar", "no need to book", "no hace falta reservar",
    "no ho reservi", "no ho reservis", "no reservi", "no reservis", "no la reservi", "no la reservis", "no m'apunti", "no cal reservar", "không đặt nữa", "khỏi đặt", "đừng đặt", "thôi không đặt", "nggak jadi", "enggak jadi", "tidak jadi", "gak jadi", "jangan dipesan", "jangan dibooking", "لا تحجز", "ما تحجزش", "متحجزش", "مش عايز الحجز",
];
const UNSET_GLUED: &[&str] = &[
    "先不要訂", "先不要約", "先不要預約", "先不訂", "先不約", "先不預約", "不要訂了", "不要約了", "不要預約了", "不用訂了", "不用約了", "不用預約了", "不訂了", "不約了", "別訂了", "別約了", "唔好訂", "唔訂", "やっぱなし", "やっぱりなし", "なしでお願い", "なしにして", "なかったことに", "予約しないで", "入れないで", "予約はやめ",
    "예약하지마", "예약안할", "예약은안", "없던걸로", "없었던걸로", "ไม่จองแล้ว", "ไม่ต้องจอง", "ไม่นัดแล้ว",
];
/// They give something up, or want to think: whether it still stands has to be asked.
const RETHINK: &[&str] = &[
    "m'ho penso", "m'ho pensaré", "m'ho repenso", "m'ho he de pensar", "deixi-ho estar", "deixa-ho estar", "millor no", "he canviat d'opinió",
    "forget it", "never mind", "nevermind", "think about it", "think it over", "changed my mind", "on second thought", "not anymore", "olvídelo", "olvídalo", "déjelo", "mejor no", "lo pienso", "pensarlo", "laissez tomber", "oubliez", "finalement non", "réfléchir", "je réfléchis", "j'y réfléchis", "je réfléchirai", "j'y réfléchirai", "vergessen sie", "doch nicht", "lieber nicht", "überlegen", "überlege",
    "esquece", "deixa pra lá", "melhor não", "pensar melhor", "vou pensar", "thôi khỏi", "thôi bỏ", "suy nghĩ", "nghĩ lại", "lupakan", "pikir", "pikir-pikir", "pikir dulu", "fikir", "انسى", "خلاص مش", "أفكر", "هفكر", "بفكر",
];
const RETHINK_GLUED: &[&str] = &["算了", "再想", "再考慮", "考慮一下", "想一下", "想想", "再看看", "再說", "再决定", "還是不要", "やめておき", "やめとき", "やめます", "考えます", "考えてみ", "考え直", "考えさせ", "また考え", "생각해볼", "생각해보", "다시생각", "됐어요", "그만둘", "ช่างมัน", "ไม่เอาแล้ว", "ขอคิดดู", "คิดดูก่อน"];

/// Said by the AI: it is cancelled, it is at its new time, it is set.
const DONE_OFF: &[&str] = &[
    "is cancelled", "is canceled", "been cancelled", "been canceled", "i've cancelled", "i've canceled", "is off now", "queda cancelada", "está cancelada", "he cancelado", "ha sido cancelada", "est annulé", "ai annulé", "ist abgesagt", "ist storniert", "habe den termin abgesagt", "está cancelado", "foi cancelada", "foi cancelado", "cancelei",
    "đã hủy", "đã được hủy", "sudah dibatalkan", "sudah saya batalkan", "telah dibatalkan", "تم إلغاء", "تم الإلغاء", "اتلغى", "لغيت",
];
const DONE_OFF_GLUED: &[&str] = &["已經取消", "已經幫您取消", "已經幫你取消", "已幫您取消", "已幫你取消", "已為您取消", "幫您取消好", "幫你取消好", "取消好了", "取消完成", "キャンセルいたしました", "キャンセルしました", "キャンセルさせていただきます", "キャンセルさせていただきました", "キャンセルが完了", "取り消しました", "취소되었", "취소됐", "취소했", "취소해드렸", "취소완료", "ยกเลิกให้แล้ว", "ยกเลิกแล้ว", "ยกเลิกเรียบร้อย"];
const DONE_MOVED: &[&str] = &[
    "is moved", "been moved", "i've moved", "been changed", "is changed", "i've changed", "been rescheduled", "is rescheduled", "queda cambiada", "he cambiado", "ha sido cambiada", "he movido", "est déplacé", "ai déplacé", "est décalé", "ist verschoben", "habe den termin verschoben", "ist verlegt", "foi alterada", "foi remarcada", "remarquei", "mudei",
    "đã đổi", "đã dời", "đã chuyển", "sudah dialihkan", "sudah dipindah", "sudah dipindahkan", "sudah diubah", "sudah diganti", "sudah saya pindahkan", "telah dipindahkan", "تم تغيير", "تم نقل", "غيرت",
];
const DONE_MOVED_GLUED: &[&str] = &["已經改", "已經幫您改", "已經幫你改", "已幫您改", "已幫你改", "已為您改", "幫您改好", "幫你改好", "改好了", "更改完成", "変更いたしました", "変更しました", "変更が完了", "変更させていただきました", "변경되었", "변경됐", "변경했", "변경해드렸", "옮겨드렸", "바꿔드렸", "เลื่อนให้แล้ว", "เลื่อนแล้ว", "เปลี่ยนให้แล้ว", "เปลี่ยนเรียบร้อย"];
const DONE_SET: &[&str] = &[
    "is booked", "been booked", "i've booked", "you're booked", "is confirmed", "now confirmed", "confirmed for", "you're all set", "all set for", "is set for", "is scheduled for", "queda reservada", "queda confirmada", "está reservada", "está confirmada", "he reservado", "est réservé", "est confirmé", "ai réservé", "ist gebucht", "ist bestätigt", "habe sie eingetragen", "ist eingetragen",
    "está reservado", "está confirmado", "está marcado", "está marcada", "marquei", "đã đặt", "đã xác nhận", "đã chốt", "sudah dipesan", "sudah dijadwalkan", "sudah dikonfirmasi", "sudah saya jadwalkan", "تم الحجز", "تم حجز", "تم تأكيد", "حجزت",
];
const DONE_SET_GLUED: &[&str] = &[
    "預約好了", "預約完成", "已經預約", "已經幫您預約", "已經幫你預約", "已幫您預約", "已幫你預約", "已經訂好", "訂好了", "約好了", "已經安排", "安排好了", "登記好了", "敲定了", "ご予約を承りました", "予約を承りました", "ご予約を確定", "予約が確定", "お取りしました", "お取りいたしました", "予約いたしました", "予約しました", "예약되었", "예약됐", "예약했", "예약해드렸", "확정되었", "확정됐", "จองให้แล้ว", "จองแล้ว", "จองเรียบร้อย", "นัดให้แล้ว",
];
/// Said with it: it is not so yet.
const NOT_YET: &[&str] = &[
    "not yet", "not booked", "not moved", "not changed", "not cancelled", "not canceled", "not confirmed", "isn't", "hasn't", "once", "until", "will be", "to be confirmed", "todavía", "aún", "pendiente", "cuando", "pas encore", "dès que", "noch nicht", "sobald", "ainda não", "assim que", "chưa", "belum", "setelah", "لسه", "ليس بعد", "لم يتم", "بعد ما",
];
const NOT_YET_GLUED: &[&str] = &["還沒", "還未", "尚未", "還不", "等他", "等王", "確認後", "確認之後", "まだ", "確認が取れ", "確認でき次第", "次第", "아직", "확인되면", "확인되는대로", "ยังไม่", "รอยืนยัน"];

/// Said by the AI: we will be there for them. It says a time is set when the same
/// sentence names that time.
const AWAITS: &[&str] = &[
    "we'll be waiting", "we will be waiting", "waiting for you", "we'll expect you", "we will expect you", "expecting you", "look forward to seeing you", "we'll see you", "see you at", "see you on",
    "le esperamos", "la esperamos", "te esperamos", "los esperamos", "les esperamos", "le espero", "la espero", "te espero", "nos vemos", "on vous attend", "nous vous attendons", "je vous attends", "on t'attend", "on se voit",
    "wir erwarten sie", "ich erwarte sie", "wir sehen uns", "wir freuen uns auf sie", "esperamos por você", "esperamos você", "esperamos o senhor", "esperamos a senhora", "aguardamos você", "aguardamos o senhor", "aguardamos a senhora", "te esperamos",
    "chờ anh", "chờ chị", "chờ quý khách", "đợi anh", "đợi chị", "hẹn gặp", "kami tunggu", "saya tunggu", "ditunggu", "sampai jumpa", "ننتظرك", "ننتظركم", "في انتظارك", "نراك",
];
const AWAITS_GLUED: &[&str] = &[
    "恭候", "等您", "等你", "期待您的光臨", "期待您的光临", "期待與您見面", "期待与您见面", "お待ちしております", "お待ちしています", "お待ちしてます", "お待ち申し上げ", "待っております", "待っています", "待ってます",
    "お越しをお待ち", "기다리겠습니다", "기다리고있겠", "기다릴게요", "뵙겠습니다", "รอต้อนรับ", "แล้วพบกัน", "เจอกัน",
];
/// "Then": it is the time spoken of last that they will be there.
const THEN: &[&str] = &[
    "see you then", "see you there", "see you that day", "nos vemos entonces", "nos vemos ese día", "à ce moment-là", "on vous attend ce jour-là", "bis dahin", "dann sehen wir uns", "wir sehen uns dann",
    "até lá", "nos vemos lá", "hẹn gặp lại lúc đó", "نراك حينها", "أراك وقتها",
];
const THEN_GLUED: &[&str] = &[
    "到時見", "到时见", "到時候見", "到时候见", "屆時見", "届时见", "到時恭候", "到时恭候", "那天見", "那天见", "その時にお会い", "その時間にお待ち", "その日にお待ち", "当日お待ち", "当日をお待ち", "그때뵙", "그때봐요", "그날뵙",
    "그시간에뵙", "그때기다리", "แล้วเจอกันวันนั้น",
];
/// What is waited for is word from them, not them.
const WAITS_FOR_WORD: &[&str] = &[
    "call", "reply", "answer", "hear from", "to hear", "confirmation", "respuesta", "llamada", "confirmación", "réponse", "appel", "nouvelles", "antwort", "anruf", "rückmeldung", "resposta", "retorno", "ligação", "confirmação", "phản hồi", "kabar", "konfirmasi", "تأكيد", "ردك", "اتصالك",
];
const WAITS_FOR_WORD_GLUED: &[&str] = &["消息", "回覆", "回复", "回電", "回电", "電話", "电话", "通知", "聯絡", "联系", "確認", "确认", "返事", "連絡", "回答", "연락", "답변", "답장", "전화", "확인"];
/// Only if something comes to pass, or not at all.
const PERHAPS: &[&str] = &["if", "hope", "hopefully", "si", "wenn", "falls", "caso", "nếu", "jika", "kalau", "إذا", "لو"];
const PERHAPS_GLUED: &[&str] = &["如果", "若", "希望", "もし", "만약", "ถ้า"];
const NOT_THERE: &[&str] = &["not", "can't", "cannot", "won't", "pas", "nicht", "não", "không", "tidak", "لا"];
const NOT_THERE_GLUED: &[&str] = &["不能", "不會", "不会", "沒辦法", "没办法", "안 ", "ไม่"];

struct Asked {
    awaits: Lists,
    then: Lists,
    waits_for_word: Lists,
    perhaps: Lists,
    not_there: Lists,
    aside: Lists,
    of_others: Lists,
    unset: Lists,
    rethink: Lists,
    done: [Lists; 3],
    not_yet: Lists,
    looks: Lists,
    looked: Lists,
    other: Lists,
    with_owner: Lists,
    sets: Lists,
    that_time: Lists,
    no_more: Lists,
}

static ASKED: LazyLock<Asked> = LazyLock::new(|| Asked {
    awaits: Lists::of(AWAITS, AWAITS_GLUED),
    then: Lists::of(THEN, THEN_GLUED),
    waits_for_word: Lists::of(WAITS_FOR_WORD, WAITS_FOR_WORD_GLUED),
    perhaps: Lists::of(PERHAPS, PERHAPS_GLUED),
    not_there: Lists::of(NOT_THERE, NOT_THERE_GLUED),
    aside: Lists::of(ASIDE, ASIDE_GLUED),
    of_others: Lists::of(OF_OTHERS, OF_OTHERS_GLUED),
    unset: Lists::of(UNSET, UNSET_GLUED),
    rethink: Lists::of(RETHINK, RETHINK_GLUED),
    done: [Lists::of(DONE_OFF, DONE_OFF_GLUED), Lists::of(DONE_MOVED, DONE_MOVED_GLUED), Lists::of(DONE_SET, DONE_SET_GLUED)],
    not_yet: Lists::of(NOT_YET, NOT_YET_GLUED),
    looks: Lists::of(LOOKS, LOOKS_GLUED),
    looked: Lists::of(LOOKED, LOOKED_GLUED),
    other: Lists::of(ELSE, ELSE_GLUED),
    with_owner: Lists::of(WITH_OWNER, WITH_OWNER_GLUED),
    sets: Lists::of(SETS, SETS_GLUED),
    that_time: Lists::of(THAT_TIME, THAT_TIME_GLUED),
    no_more: Lists::of(NO_MORE, NO_MORE_GLUED),
});

fn has(list: &Lists, text: &str) -> bool {
    list.is_in(&fold_spaced(text), &fold_compact(text))
}

/// Something is to be looked up first.
fn looks_up(text: &str) -> bool {
    let (spaced, compact) = ASKED.looked.cut(&fold_spaced(text), &fold_compact(text));
    ASKED.looks.is_in(&spaced, &compact)
}

/// 「我幫你查查看，後天下午兩點，對嗎？」: looked up, and the time read back after that.
fn looks_and_asks(q: &str) -> bool {
    let list: Vec<&str> = q.split([',', '，', '、', '،']).collect();
    let Some(i) = list.iter().rposition(|c| looks_up(c)) else {
        return false;
    };
    let rest = list[i + 1..].join(", ");
    names_beyond(&rest, &[]) && WORDS_RIGHT.is_in(&fold_spaced(&rest), &fold_compact(&rest))
}

/// Their question on something else is passed on: that says nothing of the time.
fn passes_a_question(text: &str) -> bool {
    static QUESTION: LazyLock<Lists> = LazyLock::new(|| {
        Lists::of(
            &["your question", "your questions", "su pregunta", "tu pregunta", "sus preguntas", "votre question", "vos questions", "ta question", "ihre frage", "ihre fragen", "deine frage", "sua pergunta", "sua dúvida", "suas perguntas"],
            &["您的問題", "你的問題", "您的疑問", "你的疑問", "ご質問", "질문"],
        )
    });
    has(&QUESTION, text) && !has(&ASKED.sets, text) && !names_beyond(text, &[])
}

/// It is not settled with this: the owner is to decide, or it is to be looked up.
fn leaves_open(text: &str) -> bool {
    // "Have a look for me, then": that is for the AI to do.
    let text = &["幫我看一下時間", "幫我看一下", "帮我看一下时间", "帮我看一下"].iter().fold(text.to_string(), |text, w| text.replace(w, ""));
    has(&ASKED.with_owner, text) || about::needs_the_owner(text) || (looks_up(text) && !has(&WORDS.if_done, text))
}

/// What the AI can put to a caller for their yes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deal {
    /// To cancel the appointment at this time.
    Cancel(NaiveDateTime),
    /// To set one at `at`, or to move the one at `from` there.
    Time { at: NaiveDateTime, from: Option<NaiveDateTime> },
}

impl Deal {
    fn at(self) -> NaiveDateTime {
        match self {
            Self::Cancel(at) | Self::Time { at, .. } => at,
        }
    }

    fn from(self) -> Option<NaiveDateTime> {
        match self {
            Self::Cancel(_) => None,
            Self::Time { from, .. } => from,
        }
    }
}

/// How the AI put a [`Deal`] in one turn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Question {
    /// It says of itself that an appointment is made or changed.
    plain: bool,
    /// Something else was asked after it: a bare yes may be to that.
    more: bool,
    /// Another time was offered with it: they have to say which.
    several: bool,
}

/// The AI asks the caller in `ai` for just this: the question is about the thing
/// itself, with the time in it or right before it, in full and to the minute, and no
/// other time but `offered`. Not whether to look it up or pass it on, how it goes or
/// what it costs; and not when it says after it that it is still to be looked up, or
/// the owner to decide.
fn asks_for(ai: &str, deal: Deal, offered: &[NaiveDateTime]) -> Option<Question> {
    let lines = lines_of(ai);
    let at = deal.at();
    let known: Vec<NaiveDateTime> = deal.from().into_iter().chain(offered.iter().copied().filter(|o| *o != at)).collect();
    let all: Vec<NaiveDateTime> = std::iter::once(at).chain(known.iter().copied()).collect();
    let timed = |i: usize| {
        if names_exactly(lines[i], at, &known) {
            return Some(i);
        }
        let last = lines[..i].iter().rposition(|s| names_beyond(s, &[]))?;
        (!names_beyond(lines[i], &all) && names_exactly(lines[last], at, &known)).then_some(last)
    };
    let is = |i: usize| -> Option<(bool, usize)> {
        let q = lines[i];
        if !invites(q) || has(&ASKED.aside, q) || (looks_up(q) && !looks_and_asks(q)) {
            return None;
        }
        let named = timed(i)?;
        let plain = has(&ASKED.sets, q);
        let off = wants_cancel(q) && !speaks_of_moving(q);
        let fits = match deal {
            Deal::Cancel(_) => off,
            Deal::Time { .. } => !off && (named == i || plain || (is_question(q) && WORDS_RIGHT.is_in(&fold_spaced(q), &fold_compact(q)))),
        };
        fits.then_some((plain, named))
    };
    let (i, (plain, named)) = (0..lines.len()).rev().find_map(|i| is(i).map(|found| (i, found)))?;
    let after = &lines[i + 1..];
    if after.iter().any(|s| leaves_open(s) && !passes_a_question(s)) {
        return None;
    }
    let several = offered.iter().any(|o| *o != at && Some(*o) != deal.from() && names_in_full(lines[named], *o));
    Some(Question { plain, more: after.iter().any(|s| is_question(s)), several })
}

/// The AI asks here whether to cancel the appointment at `at`, and says when it is.
pub fn asks_to_cancel(ai: &str, at: NaiveDateTime) -> bool {
    asks_for(ai, Deal::Cancel(at), &[]).is_some()
}

static WORDS_RIGHT: LazyLock<Lists> = LazyLock::new(|| Lists::of(RIGHT, RIGHT_GLUED));

/// What stands between two marks of any kind.
fn clauses_of(turn: &str) -> impl DoubleEndedIterator<Item = &str> {
    let marks = ['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；', ',', '，', '、', '،'];
    turn.split(marks).filter(|c| c.chars().any(char::is_alphanumeric)).collect::<Vec<_>>().into_iter()
}

/// "No", "不用了", "No, thanks", and nothing else.
fn bare_no(clause: &str) -> bool {
    static NO: LazyLock<(Vec<String>, std::collections::HashSet<String>)> = LazyLock::new(|| (glued(NO_WORD_GLUED), words(&[NO_WORD])));
    let (spaced, compact) = (fold_spaced(clause), fold_compact(clause));
    let mut list = spaced.split_whitespace();
    // "啊，算了啦".
    let mut compact = compact.as_str();
    while let Some(rest) = begins(compact, &WORDS.fillers).filter(|rest| !rest.is_empty() && begins(compact, &NO.0).is_none()) {
        compact = rest;
    }
    begins(compact, &NO.0).is_some_and(|rest| all_of(rest, &[&WORDS.particles])) || (list.next().is_some_and(|w| NO.1.contains(w)) && list.all(|w| WORDS.light.contains(w)))
}

/// A part of `turn` is a no and nothing else.
pub(crate) fn says_no_outright(turn: &str) -> bool {
    clauses_of(turn).any(bare_no)
}

/// A no, and with it at most thanks and a goodbye: "No, it is another day" is more.
fn refuses_plainly(turn: &str) -> bool {
    let polite = |c: &str| took_leave(c) || has(&ASKED.no_more, c) || fold_spaced(c).split_whitespace().all(|w| WORDS.light.contains(w)) || all_of(&fold_compact(c), &[&WORDS.goes_on, &WORDS.fillers]);
    clauses_of(turn).any(bare_no) && clauses_of(turn).all(|c| bare_no(c) || polite(c))
}

/// `turn` answers "anything else?", a goodbye or a question about something of its own (a
/// reminder, their name), and not what they agreed to before. A no to whether they are
/// sure, or one that is no answer to what was asked ("No, I can't make it"), is one to
/// what they agreed to.
fn of_something_else(ai: &str, turn: &str, at: NaiveDateTime) -> bool {
    let questions: Vec<&str> = lines_of(ai).into_iter().filter(|q| is_question(q)).collect();
    let parts = || !wants_cancel(ai) && !speaks_of_moving(ai) && !names_in_full(ai, at) && took_leave(ai);
    let of_its_own = matches!(about::before(ai, at).put, about::Put::Thing | about::Put::Extra);
    let asked = of_its_own || if questions.is_empty() { parts() } else { questions.iter().all(|q| has(&ASKED.other, q)) };
    let turn = &on_it(turn);
    let said_no = clauses_of(turn).any(bare_no);
    let rest = clauses_of(turn).filter(|c| !bare_no(c)).collect::<Vec<_>>().join(" ");
    let (spaced, compact) = ASKED.no_more.cut(&fold_spaced(&rest), &fold_compact(&rest));
    let spaced = NO_WORD.iter().filter(|_| !said_no).map(|w| fold_spaced(w)).find_map(|w| spaced.strip_prefix(w.as_str()).map(|rest| format!(" {rest}"))).unwrap_or(spaced);
    let compact = if spaced.trim().is_empty() { String::new() } else { compact };
    let no = if of_its_own {
        about::doubts(ai, turn, at) == Some(true)
    } else {
        let (spaced, compact) = WORDS.with_no.cut(&spaced, &compact);
        let (spaced, compact) = WORDS.no_no.cut(&spaced, &compact);
        WORDS.no.is_in(&spaced, &compact)
    };
    asked && !no && !puts_off(turn) && !about::still_to_see(turn) && !CANCEL_WORDS.not_off.is_in(&spaced, &compact) && !wants_move(turn) && !speaks_of(turn, at, &[])
}

/// `turn` without what it asks about other appointments ([`OF_OTHERS`]).
fn on_it(turn: &str) -> String {
    let of_others = |s: &&str| is_question(s) && has(&ASKED.of_others, s) && !wants_cancel(s) && !keeps_it(s);
    turn.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；']).filter(|s| !of_others(s)).collect()
}

/// They have taken a yes to cancelling the one at `at` back in `turn`, said after `ai`.
fn wants_it_after_all(ai: &str, turn: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    agrees_off(&on_it(turn), at, lang) == Some(false) && !of_something_else(ai, turn, at)
}

/// The AI's words before `talk[i]`.
fn ai_before(talk: &[Line], i: usize) -> &str {
    talk[..i].iter().rev().find(|l| !l.caller).map_or("", |l| l.text.as_str())
}

/// The caller's turns after `talk[i]`, each with the AI's words before it.
fn after(talk: &[Line], i: usize) -> Vec<(&str, &str)> {
    talk.iter().enumerate().skip(i + 1).filter(|(_, l)| l.caller).map(|(n, l)| (ai_before(talk, n), l.text.as_str())).collect()
}

/// What the caller said right after `talk[i]`, and [`after`] that. None: nothing. They go
/// on when the AI only made a sound in between: "yes" … "mm" … "I must ask my wife first"
/// is one answer.
fn replies(talk: &[Line], i: usize) -> Option<(String, Vec<(&str, &str)>)> {
    let mut last = i + 1;
    let mut first = talk.get(last).filter(|l| l.caller)?.text.clone();
    while let [ai, more, ..] = &talk[last + 1..] {
        if ai.caller || !more.caller || !is_a_sound(&ai.text) {
            break;
        }
        first = format!("{first} {}", more.text);
        last += 2;
    }
    Some((first, after(talk, last)))
}

/// Before `talk[i]` the AI had asked about `at` too (`off`: whether to cancel it), and they
/// said something to that.
fn asked_before(talk: &[Line], i: usize, at: NaiveDateTime, off: bool, lang: Option<Lang>) -> bool {
    let asks = |l: &Line| !l.caller && names_the_hour(&l.text, at, lang) && asks_something(&l.text) && (wants_cancel(&l.text) || tongues::speaks_of_change(&l.text)) >= off;
    talk[..i].iter().zip(&talk[1..]).any(|(l, next)| next.caller && asks(l))
}

fn names_the_hour(text: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    names_in_full(text, at) || crate::booking::names_time(text, at) || tongues::names_hour(text, at, lang)
}

/// How the answer `first` to the question `talk[i]` is made up.
fn shape_of(talk: &[Line], i: usize, first: &str, at: NaiveDateTime, to: To, several: bool, lang: Option<Lang>) -> Shape {
    let asked = talk.iter().position(|l| !l.caller && names_the_hour(&l.text, at, lang)).unwrap_or(i).min(i);
    let before: Vec<&str> = talk[..=i].iter().enumerate().filter(|(n, l)| !l.caller || *n < asked).map(|(_, l)| l.text.as_str()).collect();
    let here = shape::read(&before.join("\n"), first, at, to, several, lang);
    // Read in full here it is in no other language, whatever words that shares with it.
    if here.clean && (here.yes || here.comes || here.timed) {
        return here;
    }
    tongues::shape(talk, i, first, at, lang).unwrap_or(here)
}

/// 「提早五分鐘」 without the 五分鐘: that is no five o'clock.
fn without_minutes(text: &str) -> String {
    let mut out = text.to_string();
    for unit in ["分鐘", "分钟"] {
        while let Some(i) = out.find(unit) {
            let from = out[..i].trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || "零一二兩两三四五六七八九十幾几".contains(c)).len();
            out.replace_range(from..i + unit.len(), "");
        }
    }
    out
}

/// "Mm", "uh-huh", 「嗯」: nothing the caller would answer, nor that takes them at their word
/// like 「好的」.
fn is_a_sound(ai: &str) -> bool {
    const HUMS: &[&str] = &["嗯", "嗯嗯", "喔", "哦", "欸", "うん", "うんうん", "ええ", "はい", "はいはい", "네", "네네", "음", "아", "uhhuh", "mmhmm", "mhm"];
    // Two characters of Chinese may well ask: 「貴姓」.
    let short = || ai.chars().filter(|c| c.is_alphanumeric()).count() <= 3 && !ai.chars().any(|c| c.is_numeric() || c as u32 >= 0x1100);
    let said = fold_compact(ai);
    !is_question(ai) && (short() || HUMS.iter().any(|w| said == fold_compact(w)))
}

/// `ai` has a question in it.
fn asks_something(ai: &str) -> bool {
    lines_of(ai).iter().any(|q| invites(q)) || tongues::asks(ai)
}

fn put(talk: &[Line], deal: Deal, offered: &[NaiveDateTime]) -> Option<(usize, Question)> {
    talk.iter().enumerate().rev().filter(|(_, l)| !l.caller).find_map(|(i, l)| asks_for(&l.text, deal, offered).map(|q| (i, q)))
}

/// The AI's last words ask about the hour of `at` and name no day by its name or date: "eleven
/// tomorrow does not work, would twelve do?"
fn put_by_hour(talk: &[Line], at: NaiveDateTime) -> Option<(usize, Question)> {
    let (i, l) = talk.iter().enumerate().rev().find(|(_, l)| !l.caller)?;
    let lines = lines_of(&l.text);
    let asks = |q: &&str| invites(q) && crate::booking::names_time(q, at) && !names_beyond(q, &[at]) && !wants_cancel(q) && !speaks_of_moving(q) && !has(&ASKED.aside, q) && (!looks_up(q) || looks_and_asks(q));
    let n = lines.iter().rposition(|q| asks(&q))?;
    let after = &lines[n + 1..];
    let no_day = (0..7).filter_map(|d| at.checked_add_signed(chrono::Duration::days(d))).all(|t| !names_day_and_hour(&l.text, t.date().and_time(at.time())));
    let open = after.iter().any(|s| leaves_open(s) && !passes_a_question(s));
    (no_day && !open).then(|| (i, Question { plain: has(&ASKED.sets, lines[n]), more: after.iter().any(|s| is_question(s)), several: false }))
}

/// Which appointment is meant is clear: they have no other, or the last of `theirs`
/// that was named in full, by the caller or in the question itself, is this one.
fn is_the_one(talk: &[Line], question: usize, at: NaiveDateTime, theirs: &[NaiveDateTime], beside: Option<NaiveDateTime>) -> bool {
    if theirs.iter().all(|t| *t == at) {
        return true;
    }
    let names = |l: &Line, t: NaiveDateTime| lines_of(&l.text).iter().any(|s| names_exactly(s, t, beside.as_slice()));
    let named = |(i, l): &(usize, &Line)| -> Option<Vec<NaiveDateTime>> {
        let list: Vec<NaiveDateTime> = theirs.iter().copied().filter(|t| (l.caller || *i == question) && names(l, *t)).collect();
        (!list.is_empty()).then_some(list)
    };
    talk.iter().enumerate().take(question + 2).collect::<Vec<_>>().iter().rev().find_map(named).is_some_and(|list| list == [at])
}

/// The caller asked for it, the AI asked whether to cancel just that one, they said
/// yes right then, and took nothing back since. `others`: their other appointments.
pub fn cancel_agreed(talk: &[Line], at: NaiveDateTime, others: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    one_agreed(talk, at, others, lang) || several_agreed(talk, at, others, lang)
}

fn one_agreed(talk: &[Line], at: NaiveDateTime, others: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let Some((i, question)) = put(talk, Deal::Cancel(at), &[]) else {
        return false;
    };
    let Some((first, later)) = replies(talk, i) else {
        return false;
    };
    let raised = talk[..=i + 1].iter().any(|l| l.caller && wants_cancel(&l.text));
    let first = first.as_str();
    let to_it = !question.more || has(&ASKED.that_time, first) || names_exactly(first, at, &[]) || wants_cancel(first);
    // "Yes, and check with him": it is not settled with that.
    raised
        && to_it
        && !leaves_open(first)
        && is_the_one(talk, i, at, others, None)
        && agrees_off(first, at, lang) == Some(true)
        && takes_it_off(talk, i, first, at, lang)
        && !later.iter().any(|(ai, turn)| wants_it_after_all(ai, turn, at, lang))
}

/// The yes to `talk[i]` is to cancelling and nothing else is said with it: "yes, but the
/// cancelling waits until school is out". Asked again, a plain "cancel it" is enough.
fn takes_it_off(talk: &[Line], i: usize, first: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let shape = shape_of(talk, i, first, at, To::Cancel, false, lang);
    (shape.clean || (shape.commands && asked_before(talk, i, at, true, lang))) && !at_once::asks_for_other_word(first, at, lang)
}

/// "This one or that one": a yes is to neither.
const OR: &[&str] = &["or", "o", "ou", "oder", "hoặc", "hay", "atau", "أو", "ولا"];
const OR_GLUED: &[&str] = &["還是", "或是", "或者", "それとも", "または", "아니면", "หรือ"];

/// Which of `theirs` the caller asked to have cancelled, each with its day and hour, also
/// several in one breath; without the ones they said are to stay. None when which hour
/// goes with which day cannot be told.
pub fn named_off(talk: &[Line], theirs: &[NaiveDateTime]) -> Vec<NaiveDateTime> {
    named_off_or_kept(talk, theirs).0
}

/// [`named_off`], and which of them are to stay.
pub fn named_off_or_kept(talk: &[Line], theirs: &[NaiveDateTime]) -> (Vec<NaiveDateTime>, Vec<NaiveDateTime>) {
    let named = |text: &str| -> Vec<NaiveDateTime> { theirs.iter().copied().filter(|t| names_day_and_hour(text, *t) && crate::booking::names_time(text, *t)).collect() };
    let stays = |text: &str| keeps_it(text) || CANCEL_WORDS.not_off.is_in(&fold_spaced(text), &fold_compact(text));
    let (mut off, mut kept) = (Vec::new(), Vec::new());
    for l in talk.iter().filter(|l| l.caller) {
        for s in l.text.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '\n']) {
            let found = named(s);
            let days: std::collections::HashSet<_> = found.iter().map(|t| t.date()).collect();
            if found.is_empty() || days.len() < found.len() || names_beyond(s, theirs) {
                continue;
            }
            kept.extend(clauses_of(s).filter(|c| stays(c)).flat_map(named));
            if wants_cancel(s) && !(is_question(s) && has(&ASKED.aside, s)) {
                off.extend(found);
            } else if stays(s) {
                kept.extend(found);
            }
        }
    }
    off.retain(|t| !kept.contains(t));
    off.sort();
    off.dedup();
    (off, kept)
}

/// The same as [`cancel_agreed`] for one of several the caller named to be cancelled:
/// they were asked about just these, or about some of them and said "both".
fn several_agreed(talk: &[Line], at: NaiveDateTime, theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let off = named_off(talk, theirs);
    if off.len() < 2 || !off.contains(&at) {
        return false;
    }
    let asked = |q: &&str| invites(q) && wants_cancel(q) && !speaks_of_moving(q) && !has(&ASKED.aside, q) && !looks_up(q);
    let about = |q: &str| -> Vec<NaiveDateTime> { off.iter().copied().filter(|t| names_day_and_hour(q, *t)).collect() };
    let Some((i, q)) = talk.iter().enumerate().rev().filter(|(_, l)| !l.caller).find_map(|(i, l)| lines_of(&l.text).into_iter().rev().find(asked).map(|q| (i, q))) else {
        return false;
    };
    let one_of = ASKED_OR.is_in(&fold_spaced(q), &fold_compact(q));
    let (Some((first, later)), false) = (replies(talk, i), about(q).is_empty() || one_of || names_beyond(q, &off)) else {
        return false;
    };
    let first = first.as_str();
    (about(q).contains(&at) || takes_all_off(first) == Some(off.len()))
        && !leaves_open(first)
        && agrees_off(first, at, lang) == Some(true)
        && takes_it_off(talk, i, first, at, lang)
        && !later.iter().any(|(ai, turn)| wants_it_after_all(ai, turn, at, lang))
}
static ASKED_OR: LazyLock<Lists> = LazyLock::new(|| Lists::of(OR, OR_GLUED));

/// Where in `talk` the AI last put `at` to them.
pub fn put_at(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, offered: &[NaiveDateTime]) -> Option<usize> {
    put(talk, Deal::Time { at, from }, offered).map(|(i, _)| i)
}

/// The AI asked them to set `at`, or to move the one at `from` there, they said yes
/// right then, and neither took that back nor were asked about another of `others`
/// since. `theirs`: the appointments they have. `known`: the call has it down as a
/// time to set, so the question need not say what it is for.
pub fn time_agreed(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, known: bool, others: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let talk = &halves(talk);
    said_yes(talk, at, from, known, others, theirs, lang) || (from.is_none() && known && restated(talk, at, lang))
}

/// `talk` with the times that are not read as they were written: "às 10 e meia" is "às 10:30".
fn halves(talk: &[Line]) -> Vec<Line> {
    // "Halb elf Uhr", "halb eins", and January and February as Austria has them.
    let as_read = |text: &str| {
        let words: Vec<&str> = text.split(' ').collect();
        let hour = |i: usize| i > 1 && words[i - 2].eq_ignore_ascii_case("halb") && words[i].to_lowercase().starts_with("uhr");
        let kept: Vec<&str> = words.iter().enumerate().filter(|(i, _)| !hour(*i)).map(|(_, w)| *w).collect();
        let text = kept.join(" ");
        // "Half past 10".
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(i) = rest.to_ascii_lowercase().find("half past ") {
            let after = &rest[i + 10..];
            let hour: String = after.chars().take_while(char::is_ascii_digit).collect();
            out.push_str(&rest[..if hour.is_empty() { i + 10 } else { i }]);
            rest = after;
            if !hour.is_empty() {
                out.push_str(&format!("{hour}:30"));
                rest = after[hour.len()..].strip_prefix(":00").unwrap_or(&after[hour.len()..]);
            }
        }
        out.push_str(rest);
        out.replace("halb eins", "12:30").replace("Halb eins", "12:30").replace("Jänner", "Januar").replace("Feber", "Februar")
    };
    let half = |text: &str| {
        let mut parts = text.split(" e meia");
        let mut out = parts.next().unwrap_or_default().to_string();
        for rest in parts {
            out.push_str(if out.ends_with(|c: char| c.is_ascii_digit()) { ":30" } else { " e meia" });
            out.push_str(rest);
        }
        out
    };
    talk.iter().map(|l| Line { caller: l.caller, text: half(&as_read(&l.text)) }).collect()
}

/// Asked about `at` before, or offered it just now, they say the day and the hour of it
/// themselves, and nothing against it: "great, so that's Tuesday the 5th at eleven".
fn restated(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let Some(i) = talk.iter().rposition(|l| l.caller && names_exactly(&l.text, at, &[])) else {
        return false;
    };
    let (ai, turn) = (ai_before(talk, i), talk[i].text.as_str());
    let said = sentences(turn, at, lang);
    let (now, another) = stand(&said, at, &[]);
    let shape = shape::read(&tongues::text_of(&talk[..i]), turn, at, To::Set, true, lang);
    let put = asked_before(talk, i, at, false, lang) || (names_the_hour(ai, at, lang) && !leaves_open(ai));
    // Put off when they were asked before.
    let put_off = talk[..i].iter().enumerate().any(|(n, l)| l.caller && names_the_hour(ai_before(talk, n), at, lang) && (leaves_open(&l.text) || about::still_to_see(&l.text)));
    let against = now == Stand::No || another || leaves_open(turn) || put_off || puts_off(&stated(turn)) || about::undecided(turn, at, lang) || wants_cancel(turn) || speaks_of_moving(turn);
    put && !against && shape.clean && shape.timed && !said.iter().any(|s| s.asks && names_in_full(s.text, at)) && kept(&after(talk, i), at, lang)
}

fn said_yes(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, known: bool, others: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let offered = others.contains(&at);
    let others: Vec<NaiveDateTime> = others.iter().copied().filter(|o| *o != at).collect();
    let Some((i, question)) = put(talk, Deal::Time { at, from }, &others).or_else(|| put_by_hour(talk, at)) else {
        return offered && from.is_none() && picks(talk, at, &others, lang);
    };
    let offered: Vec<NaiveDateTime> = others.iter().copied().chain([at]).collect();
    if others.iter().any(|o| Some(*o) != from && put_at(talk, *o, from, &offered).is_some_and(|n| n > i)) {
        return false;
    }
    let Some((first, later)) = replies(talk, i) else {
        return false;
    };
    let first = &without_minutes(&first);
    let meant = known || question.plain || talk[..=i + 1].iter().any(|l| l.caller && has(&ASKED.sets, &l.text));
    let one = from.is_none_or(|from| is_the_one(talk, i, from, theirs, Some(at)));
    let beside: Vec<NaiveDateTime> = if question.several { others.iter().copied().filter(|o| names_in_full(&talk[i].text, *o)).collect() } else { Vec::new() };
    let only = !question.several && (!question.more || has(&ASKED.that_time, first));
    // "Yes, and check with him": it is not settled with that.
    if !meant || !one || leaves_open(first) {
        return false;
    }
    let Some(from) = from else {
        let shape = shape_of(talk, i, first, at, To::Set, question.several, lang);
        // "Thanks, I will be there five minutes early" has no word for yes and is one, and
        // "perfect, could you email me the address?" asks only for something to go with it.
        let otherwise = || {
            let (now, another) = stand(&sentences(first, at, lang), at, &beside);
            only && ((shape.clean && shape.comes) || shape.then_asks) && now != Stand::No && !another && !puts_off(&stated(first)) && !about::undecided(first, at, lang)
        };
        // Whatever else is in it, asked again a yes is one ([`shape`]).
        let enough = || shape.clean || (shape.yes && asked_before(talk, i, at, false, lang));
        return (agrees(&[first], at, &beside, only, lang) || otherwise()) && enough() && kept(&later, at, lang);
    };
    // "Don't cancel it, just move it" says no to cancelling, not to the new time.
    let first = of_the_new_one(&but_cancelling(first), at, from);
    let shape = shape_of(talk, i, &first, at, To::Move, question.several, lang);
    let later: Vec<(&str, String)> = later.iter().map(|(ai, turn)| (*ai, of_the_new_one(&but_cancelling(turn), at, from))).collect();
    let later: Vec<(&str, &str)> = later.iter().map(|(ai, turn)| (*ai, turn.as_str())).collect();
    let moves_it = only && speaks_of_moving(&first) && !names_beyond(&first, &[at, from]) && !puts_off(&stated(&first)) && stand(&sentences(&first, at, lang), at, &beside).0 != Stand::No && !is_question(&first);
    let enough = shape.clean || (shape.commands && asked_before(talk, i, at, false, lang));
    enough && (agrees(&[&first], at, &beside, only, lang) || moves_it) && kept(&later, at, lang)
}

/// Of the times the calendar gave (`others` and `at`) the AI put several to them, `at` by
/// its hour alone (「一月四號中午十二點，或者第二日朝早十點半？」), and they said the day and the
/// hour of that one and nothing against it.
fn picks(talk: &[Line], at: NaiveDateTime, others: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let Some(i) = talk.iter().rposition(|l| l.caller && names_exactly(&l.text, at, &[])) else {
        return false;
    };
    let ai = ai_before(talk, i);
    let put = lines_of(ai).last().is_some_and(|q| invites(q) && !looks_up(q) && !has(&ASKED.aside, q) && crate::booking::names_time(q, at));
    let turn = talk[i].text.as_str();
    put && !others.is_empty() && !leaves_open(turn) && !is_question(turn) && agrees(&[turn], at, others, false, lang) && kept(&after(talk, i), at, lang) && shape::read(&tongues::text_of(&talk[..i]), turn, at, To::Set, true, lang).clean
}

/// [`time_agreed`] and [`cancel_agreed`] in the languages whose days, hours and answers are
/// not read here. The model has to have said that they agreed.
pub fn time_agreed_elsewhere(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, others: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    tongues::time_agreed(talk, at, from, others, theirs, lang) || (from.is_none() && yes_elsewhere(talk, at, others, theirs, lang))
}

/// The AI read `at` back in a language that is read here, and they said a word for yes in
/// another, and no more: "Monday, January 4, at 10:00 am, correct?" «Да».
fn yes_elsewhere(talk: &[Line], at: NaiveDateTime, others: &[NaiveDateTime], theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let beside: Vec<NaiveDateTime> = others.iter().copied().filter(|o| *o != at).collect();
    let Some(i) = put_at(talk, at, None, &beside).filter(|i| !tongues::is_in_one(&talk[*i].text)) else {
        return false;
    };
    let Some(first) = talk.get(i + 1).filter(|l| l.caller && tongues::is_yes(&l.text, lang)) else {
        return false;
    };
    let mut said = talk.to_vec();
    said[i + 1] = Line { text: "Yes.".into(), ..first.clone() };
    time_agreed(&said, at, None, true, others, theirs, lang) && !tongues::objects(talk, at, &beside, lang)
}

pub fn cancel_agreed_elsewhere(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    tongues::cancel_agreed(talk, at, lang)
}

/// The caller's answer to the last question about `at` is a no, a doubt or another time in
/// one of those languages, where [`time_agreed`] and [`cancel_agreed`] know a word for yes
/// and few of the others: "ठीक है, सोचकर बताता हूँ", all right, I will think about it.
pub fn objects_elsewhere(talk: &[Line], at: NaiveDateTime, known: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    tongues::objects(talk, at, known, lang)
}

/// What they said against the one at `at` in one of those languages. `since`: the lines of
/// `call` from when it was set.
pub fn doubted_elsewhere(call: &str, since: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> Option<String> {
    tongues::doubted(call, since, at, lang)
}

/// They want the one at `at`, set on this call, off again: they said yes to that, or, when
/// it is the `only` one, asked for it in so many words. `talk`: since it was set.
pub fn calls_off_elsewhere(talk: &[Line], at: NaiveDateTime, only: bool, lang: Option<Lang>) -> bool {
    tongues::cancel_agreed(talk, at, lang) || (only && tongues::asks_off(talk, at, lang))
}

/// What they answered when the AI last asked about `at` has nothing in it that nobody
/// listed, and is more than a sound that they listen. That it is a yes was seen to before.
pub fn is_plain_answer(talk: &[Line], at: NaiveDateTime, off: bool, lang: Option<Lang>) -> bool {
    let asks = |i: usize| !talk[i].caller && asks_something(&talk[i].text);
    let of_it = |i: &usize| asks(*i) && names_the_hour(&talk[*i].text, at, lang);
    // Of several that are to be cancelled only some may have been named.
    let of_any = |i: &usize| off && asks(*i) && wants_cancel(&talk[*i].text);
    let list = || (0..talk.len()).rev();
    let Some(i) = list().find(of_it).or_else(|| list().find(of_any)) else {
        return false;
    };
    let to = if off { To::Cancel } else { To::Move };
    // No word of the model's stands behind it: what they went on to in another sentence counts too.
    let in_one = |text: &str| [". ", "! ", "। ", "。", "！"].iter().fold(text.trim().to_string(), |t, end| t.replace(end, ", "));
    replies(talk, i).is_some_and(|(first, _)| !shape::only_listens(&first) && [first.clone(), in_one(&first)].iter().all(|said| shape_of(talk, i, said, at, to, false, lang).clean))
}

/// "Nothing else": what may stand before a goodbye.
pub(crate) fn no_more_phrases() -> impl Iterator<Item = &'static str> {
    NO_MORE.iter().chain(NO_MORE_GLUED).copied()
}
/// [`told_done`] of a change, in those languages.
pub fn told_changed_elsewhere(talk: &[Line], moved: bool, lang: Option<Lang>) -> bool {
    tongues::told_done(talk, moved, lang)
}

/// The caller named the day of `at` and nothing they said may be an hour, nor did the AI
/// name that one to them.
pub fn day_without_hour(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let all = talk.iter().filter(|l| l.caller).map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    let named = || talk.iter().filter(|l| !l.caller).any(|l| crate::booking::names_time(&l.text, at) || tongues::names_hour(&l.text, at, lang));
    tongues::day_without_hour(&all, at, lang).map_or_else(|| crate::booking::names_day_alone(&all, at), |alone| alone && !crate::booking::may_name_an_hour(&all, at)) && !named()
}

/// Not to be cancelled, said in one breath with what is to be done.
const NOT_CANCELLED: &[&str] = &[
    "不要取消", "不用取消", "別取消", "不是要取消", "沒有要取消", "唔好取消", "唔使取消", "キャンセルしないで", "キャンセルではなくて", "キャンセルではなく", "キャンセルじゃなくて", "取り消さないで", "취소하지 말고", "취소하지말고", "취소하지 마시고", "취소 말고", "취소가 아니라",
    "ไม่ต้องยกเลิก", "ไม่ได้ยกเลิก", "ไม่ยกเลิก", "อย่ายกเลิก", "đừng hủy", "đừng huỷ", "không hủy", "không huỷ",
];
/// "Just", which is "but" as well in some languages.
const JUST: &[&str] = &["just", "only", "solo", "sólo", "seulement", "nur", "só", "chỉ", "cuma", "hanya", "بس"];

/// `turn` without what says that it is not to be cancelled, when it goes on to say that
/// it is to be at another time.
fn but_cancelling(turn: &str) -> String {
    let ends = ['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；', ',', '，', '、', '،'];
    let said = NOT_CANCELLED.iter().fold(turn.replace('Đ', "đ"), |said, w| said.replace(w, " "));
    let rest: String = said.split_inclusive(ends).filter(|c| speaks_of_moving(c) || !crate::booking::refuses_cancel(c)).collect();
    let moves = speaks_of_moving(&rest) || ["غيره", "غيرها"].iter().any(|w| rest.contains(w));
    if rest == turn || !moves {
        return turn.to_string();
    }
    let just: Vec<String> = JUST.iter().map(|w| fold_compact(w)).collect();
    rest.replace("แค่", " ").split_whitespace().filter(|w| !just.contains(&fold_compact(w))).collect::<Vec<_>>().join(" ")
}

/// `turn` without what they say of the one at `from` when it is at `at`: "and make sure that
/// the Monday one is cancelled". "Cancel it" may mean either.
fn of_the_new_one(turn: &str, at: NaiveDateTime, from: NaiveDateTime) -> String {
    let of_old = |s: &str| {
        // "Can you confirm that the one on the 1st is cancelled?"
        const OFF: &[&str] = &["cancel", "annul", "anul", "stornier", "abgesagt", "gelöscht", "borrad", "elimin", "apagad", "supprim", "取消", "キャンセル", "취소"];
        let is_off = || OFF.iter().any(|w| s.to_lowercase().contains(w)) || wants_cancel(s) || sentences(s, at, None).iter().any(|s| s.clauses.iter().any(Clause::cancels));
        (speaks_of(s, from, &[at]) || WORDS.earlier.is_in(&fold_spaced(s), &fold_compact(s)) || (is_off() && (is_question(s) || names_beyond(s, &[at])))) && !speaks_of(s, at, &[from])
    };
    let rest: String = turn.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '\n']).enumerate().filter(|(i, s)| *i == 0 || !of_old(s)).map(|(_, s)| s).collect();
    if rest.chars().any(char::is_alphanumeric) { rest } else { turn.to_string() }
}

/// What they want cancelled in `turn` is only the one at `from`, once it is at `to`: "Monday at
/// two, then, and could you cancel the Wednesday one?"
pub fn cancels_the_old_one(turn: &str, to: NaiveDateTime, from: NaiveDateTime, lang: Option<Lang>) -> bool {
    let its_day = |s: &str| fold_spaced(s).split_whitespace().any(|w| w.chars().count() > 3 && is_time_word(w, from));
    let of_old = |s: &str| speaks_of(s, from, &[]) || its_day(s) || WORDS.earlier.is_in(&fold_spaced(s), &fold_compact(s));
    // "At 14:00. And could you …": unlike in [`lines_of`] that is two.
    let list: Vec<&str> = turn.split_inclusive(". ").flat_map(|s| s.split_inclusive(['!', '?', '。', '！', '？', '؟', '।', '\n'])).collect();
    let mut off = list.iter().filter(|s| wants_cancel(s)).peekable();
    list.iter().any(|s| names_the_hour(s, to, lang)) && off.peek().is_some() && off.all(|s| of_old(s) && !names_the_hour(s, to, lang))
}

fn kept(later: &[(&str, &str)], at: NaiveDateTime, lang: Option<Lang>) -> bool {
    !later.iter().any(|(ai, turn)| takes_back(&[&on_it(turn)], at, &[], lang) && !of_something_else(ai, turn, at))
}

/// The caller asked for `at` themselves, in full, and said in the same breath that
/// it suits them: there is nothing to ask back. "Tuesday at ten I'm free" asks for
/// nothing.
pub fn time_settled(talk: &[Line], at: NaiveDateTime, from: Option<NaiveDateTime>, theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let beside: Vec<NaiveDateTime> = from.into_iter().collect();
    let Some(i) = talk.iter().rposition(|l| l.caller && names_in_full(&l.text, at)) else {
        return false;
    };
    let turn = talk[i].text.as_str();
    if puts_off(turn) || about::undecided(turn, at, lang) || leaves_open(turn) || !names_exactly(turn, at, &beside) || !has(&ASKED.sets, turn) || speaks_of_moving(turn) != from.is_some() {
        return false;
    }
    let said = sentences(turn, at, lang);
    let suits = |s: &Sentence| {
        let (spaced, compact) = (fold_spaced(s.text), fold_compact(s.text));
        !s.asks && WORDS.suits.is_in(&spaced, &compact) && !WORDS.suits_if.is_in(&spaced, &compact)
    };
    let unsure = |s: &Sentence| (s.asks && names_in_full(s.text, at)) || s.clauses.iter().any(Clause::says_no);
    let one = from.is_none_or(|from| is_the_one(talk, i, from, theirs, Some(at)));
    one && said.iter().any(suits) && !said.iter().any(unsure) && kept(&after(talk, i), at, lang)
}

/// They asked by themselves to have the appointment at `at` taken off, and have not
/// taken that back since: "cancel it, please". A mere yes is none. `only`: there is
/// no other they can mean; else they have to name it, or say all of them, which are
/// `count`. "The reminder, cancel that" asks for something else.
pub fn calls_off(talk: &[Line], at: NaiveDateTime, only: bool, count: usize, lang: Option<Lang>) -> bool {
    let asks_for_it = |ai: &str, turn: &str| {
        agrees_off(turn, at, lang) == Some(true)
            && about::cancels_it(ai, turn, at)
            && (only || names_exactly(turn, at, &[]) || takes_all_off(turn) == Some(count) || takes_all_off(turn) == Some(0))
    };
    let Some(i) = (0..talk.len()).rev().find(|i| talk[*i].caller && asks_for_it(ai_before(talk, *i), &talk[*i].text)) else {
        return false;
    };
    !after(talk, i).iter().any(|(ai, turn)| wants_it_after_all(ai, turn, at, lang))
}

/// What the caller made of a time after it was set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterSet {
    Stands,
    /// It is not to be, in so many words.
    Off,
    /// They said no to something, gave it up or want to think, in these words: whether it
    /// stands has to be asked.
    Doubt(String),
}

/// `talk`: from when the one at `at` was set. Their last word on it counts. It is off only
/// when nothing but this one can be meant ([`about::takes_off`]).
pub fn after_set(talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> AfterSet {
    for (i, l) in talk.iter().enumerate().rev().filter(|(_, l)| l.caller) {
        let ai = ai_before(talk, i);
        let turn = on_it(&l.text);
        match about::takes_off(ai, &turn, at) {
            Some(true) => return AfterSet::Off,
            Some(false) => return AfterSet::Doubt(l.text.trim().to_string()),
            None => {}
        }
        // "Laissez tomber", "déjelo": by itself it gives it up.
        if keeps_it(&turn) && (!has(&ASKED.rethink, &turn) || wants_cancel(ai) || crate::booking::refuses_cancel(&turn)) {
            return AfterSet::Stands;
        }
        match about::doubts(ai, &turn, at) {
            Some(true) => return AfterSet::Doubt(l.text.trim().to_string()),
            Some(false) => return AfterSet::Stands,
            None => {}
        }
        // "Yes" … and only then "I have to ask my wife first".
        let left_open = matches!(about::before(ai, at).put, about::Put::Nothing | about::Put::It) && about::still_to_see(&turn);
        if left_open || tongues::unsettles(talk, i, at, lang) {
            return AfterSet::Doubt(l.text.trim().to_string());
        }
        if asks_for(ai, Deal::Time { at, from: None }, &[]).is_some() && agrees(&[&turn], at, &[], true, lang) {
            return AfterSet::Stands;
        }
    }
    AfterSet::Stands
}

/// What they said since the one at `at` was set, changed or cancelled, `talk` of `call` from then on,
/// when that is that they have not decided on it: they only listened, it is to stay open,
/// they will say later. None: nothing like it, or they said yes to it again after that.
pub fn undecided_since(call: &str, talk: &[Line], at: NaiveDateTime, lang: Option<Lang>) -> Option<String> {
    let elsewhere = tongues::is_heard_on(call, lang);
    let says = |ai: &str, turn: &str| about::is_left_open(ai, &on_it(turn), at, elsewhere) || tongues::undecided(call, turn, lang);
    talk.iter().enumerate().rev().filter(|(_, l)| l.caller).find_map(|(i, l)| {
        let ai = ai_before(talk, i);
        if says(ai, &l.text) {
            return Some(Some(l.text.trim().to_string()));
        }
        // The AI spoke over it: "I have not really" … "decided yet".
        let begun = talk[..i].iter().rposition(|l| l.caller).map(|n| (n, talk[n].text.trim())).filter(|(_, text)| text.ends_with(char::is_alphabetic));
        if let Some((n, begun)) = begun {
            let whole = format!("{begun} {}", l.text.trim());
            if says(ai_before(talk, n), &whole) {
                return Some(Some(whole));
            }
        }
        // "Shall I cancel it?" "No, leave it."
        if keeps_it(&l.text) || (wants_cancel(ai) && crate::booking::refuses_cancel(&l.text)) {
            return Some(None);
        }
        let asked = [Deal::Time { at, from: None }, Deal::Cancel(at)].into_iter().any(|deal| asks_for(ai, deal, &[]).is_some()) || tongues::names_hour(ai, at, lang);
        let yes = || agrees(&[&l.text], at, &[], true, lang) || tongues::is_yes(&l.text, lang);
        (asked && asks_something(ai) && yes()).then_some(None)
    })?
}

/// What the AI may have told the caller that it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Off,
    /// At its new time, this one.
    Moved(NaiveDateTime),
    Set(NaiveDateTime),
}

/// `sentence` says they will be there for the caller at `at`. `before`: the talk up
/// to it; `turn`: the AI's sentences of this turn up to and with it.
fn awaits(before: &[Line], turn: &[&str], sentence: &str, at: NaiveDateTime) -> bool {
    let clauses: Vec<&str> = clauses_of(sentence).filter(|c| !has(&ASKED.waits_for_word, c) && !has(&ASKED.not_there, c)).collect();
    let then = clauses.iter().any(|c| has(&ASKED.then, c));
    if !then && !clauses.iter().any(|c| has(&ASKED.awaits, c)) {
        return false;
    }
    // "We will be waiting" is no "it will be".
    let rest = sentence.to_lowercase().replace("will be waiting", "");
    if has(&ASKED.perhaps, sentence) || has(&ASKED.not_yet, &rest) || has(&ASKED.with_owner, sentence) || speaks_of_another(sentence, at) {
        return false;
    }
    // "11h30" and "11.30" are clock times too.
    let mut clock: Vec<char> = sentence.chars().collect();
    for i in 1..clock.len().saturating_sub(2) {
        if matches!(clock[i], 'h' | '.') && clock[i - 1].is_ascii_digit() && clock[i + 1].is_ascii_digit() && clock[i + 2].is_ascii_digit() {
            clock[i] = ':';
        }
    }
    if crate::booking::names_time(&clock.into_iter().collect::<String>(), at) {
        return true;
    }
    let spoken = turn.iter().rev().copied().chain(before.iter().rev().flat_map(|l| lines_of(&l.text).into_iter().rev()));
    then && spoken.into_iter().find(|s| names_beyond(s, &[])).is_none_or(|s| !speaks_of_another(s, at))
}

/// The AI said last of all that it is done, and not that it is still to be.
pub fn told_done(talk: &[Line], what: Done) -> bool {
    let [off, moved, set] = &ASKED.done;
    let says = |s: &str| {
        let elsewhere = |at: NaiveDateTime| names_beyond(s, &[]) && !names_in_full(s, at);
        match what {
            Done::Off => has(off, s),
            Done::Moved(at) => has(moved, s) || (has(set, s) && names_in_full(s, at)),
            Done::Set(at) => has(set, s) && !elsewhere(at),
        }
    };
    let thai = |s: &str| s.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F));
    for (i, l) in talk.iter().enumerate().rev().filter(|(_, l)| !l.caller) {
        // Thai has spaces where others have full stops.
        let all = lines_of(&l.text).into_iter().flat_map(|s| if thai(s) { s.split_whitespace().collect() } else { vec![s] });
        let list: Vec<&str> = all.filter(|s| !is_question(s)).collect();
        if list.iter().any(|s| says(s) && !has(&ASKED.not_yet, s)) {
            return true;
        }
        if let Done::Set(at) | Done::Moved(at) = what {
            if list.iter().enumerate().any(|(n, s)| awaits(&talk[..i], &list[..=n], s, at)) {
                return true;
            }
        }
        if list.iter().any(|s| has(&ASKED.not_yet, s) || has(&ASKED.with_owner, s)) {
            return false;
        }
    }
    false
}

/// They ask to cancel several at once, and how many they say there are; 0: all, however
/// many. It goes with the cancelling itself: "cancel it, that's all" is one.
pub fn takes_all_off(turn: &str) -> Option<usize> {
    static SAID: LazyLock<[(usize, Lists); 3]> = LazyLock::new(|| {
        [
            (
                3,
                Lists::of(
                    // Not "a las tres", which is an hour.
                    &["all three", "three of them", "los tres", "las tres citas", "les trois", "alle drei", "os três", "as três consultas", "세 개", "세 건", "셋 다", "cả ba", "ketiganya", "الثلاثة"],
                    &["三個", "三筆", "3個", "3筆", "三つ", "3つ", "三件", "3件", "ทั้งสาม"],
                ),
            ),
            (
                2,
                Lists::of(
                    &["both", "two of them", "ambas", "ambos", "los dos", "las dos citas", "les deux", "beide", "beiden", "os dois", "as duas consultas", "두 개", "두 건", "둘 다", "cả hai", "keduanya", "الاثنين معا"],
                    &["兩個", "兩筆", "2個", "2筆", "両方", "二つ", "2つ", "二件", "2件", "ทั้งสอง"],
                ),
            ),
            (0, Lists::of(&["all", "todo", "todas", "todos", "tout", "tous", "toutes", "alle", "alles", "tudo", "전부", "모두", "다", "tất cả", "semua", "semuanya", "كل", "كلها"], &["全部", "都取消", "全て", "すべて", "ทั้งหมด"])),
        ]
    });
    clauses_of(turn).filter(|c| wants_cancel(c)).find_map(|c| {
        let (spaced, compact) = ASKED.no_more.cut(&fold_spaced(c), &fold_compact(c));
        SAID.iter().find(|(_, said)| said.is_in(&spaced, &compact)).map(|(n, _)| *n)
    })
}

/// They want to keep what they have.
const KEEPS: &[&str] = &[
    "keep it", "keep the", "keep my", "leave it", "leave that", "as it is", "as planned", "don't cancel", "do not cancel", "no la cancele", "no cancele", "no lo cancele", "déjela", "déjala", "mantener", "n'annulez pas", "ne l'annulez pas", "gardez", "laissez", "nicht absagen", "behalten", "stehen lassen", "não cancele", "pode deixar",
    "manter", "đừng hủy", "không hủy", "giữ nguyên", "để nguyên", "jangan batalkan", "jangan dibatalkan", "tetap", "لا تلغي", "ما تلغيش", "متلغيش", "خليه", "اتركه",
];
const KEEPS_GLUED: &[&str] = &[
    "不要取消", "不取消", "別取消", "不用取消", "沒有要取消", "唔好取消", "保留", "維持", "照舊", "照常", "照原", "そのまま", "キャンセルしない", "キャンセルはしな", "キャンセルするんじゃな", "그대로", "취소하지", "취소안", "อย่ายกเลิก", "ไม่ยกเลิก", "เหมือนเดิม",
];
static WORDS_KEEP: LazyLock<Lists> = LazyLock::new(|| Lists::of(KEEPS, KEEPS_GLUED));

/// Not to be kept, or in Japanese left open: 「保留にして」 is no "keep it".
const NOT_KEPT: &[&str] = &["不保留", "不要保留", "不用保留", "不必保留", "不需要保留", "別保留", "别保留", "先別幫我保留", "先别帮我保留", "唔使保留", "唔好保留", "保留に", "保留で", "保留と", "保留中"];

fn keeps_it(text: &str) -> bool {
    let left = NOT_KEPT.iter().fold(text.to_string(), |t, w| t.replace(w, " "));
    has(&WORDS_KEEP, &left)
}

/// They speak of cancelling and give that up in the same breath: "…, oh, never mind".
fn never_mind(turn: &str) -> bool {
    static SAID: LazyLock<Lists> =
        LazyLock::new(|| Lists::of(&["never mind", "nevermind", "forget it", "olvídelo", "olvídalo", "laissez tomber", "vergessen sie", "esquece", "deixa pra lá", "thôi bỏ", "lupakan", "انسى"], &["算了", "やっぱりいい", "やっぱいい", "됐어요", "ช่างมัน"]));
    let list: Vec<&str> = clauses_of(turn).collect();
    list.iter().rposition(|c| wants_cancel(c)).is_some_and(|i| list[i + 1..].iter().any(|c| has(&SAID, c)))
}

/// The last words that may ask for something to be cancelled, or (`moves`) to be at
/// another time, for the owner to see; none when they went on to keep what they have.
/// "Does cancelling cost anything?" asks for nothing, nor does "was it cancelled?", nor
/// cancelling a membership or what a friend has ([`about::may_cancel`]). `theirs`: the
/// appointments it can be about.
pub fn may_want<'a>(talk: &'a [Line], theirs: &[NaiveDateTime], moves: bool) -> Option<&'a str> {
    for (i, l) in talk.iter().enumerate().rev().filter(|(_, l)| l.caller) {
        // "I'm not cancelling, I want another time" keeps nothing as it is.
        if (keeps_it(&l.text) || never_mind(&l.text)) && !(moves && crate::booking::asks_to_move(&l.text)) {
            return None;
        }
        let wants = if moves { crate::booking::asks_to_move(&l.text) } else { about::may_cancel(ai_before(talk, i), &l.text, theirs) };
        if wants && !(is_question(&l.text) && has(&ASKED.aside, &l.text)) {
            return Some(&l.text);
        }
    }
    None
}

/// The caller's last word on cancelling is that it is not to be: "no, keep it", or a no
/// to whether to. With it, which of `theirs` that is about, when it is clear: named
/// there, in the question before it, or the only one.
pub fn keeps(talk: &[Line], theirs: &[NaiveDateTime]) -> Option<Option<NaiveDateTime>> {
    // "Keep Friday for me" is another matter.
    let says_so = |text: &str| never_mind(text) || (keeps_it(text) && !names_beyond(text, theirs));
    let (i, l) = talk.iter().enumerate().rev().filter(|(_, l)| l.caller).find(|(i, l)| {
        let asked = || talk[..*i].last().is_some_and(|q| !q.caller && lines_of(&q.text).iter().any(|q| is_question(q) && wants_cancel(q) && !has(&ASKED.aside, q) && !looks_up(q)));
        says_so(&l.text) || wants_cancel(&l.text) || (refuses_plainly(&l.text) && asked())
    })?;
    if !says_so(&l.text) && wants_cancel(&l.text) {
        return None;
    }
    let of = |text: &str| {
        let mut named = theirs.iter().filter(|t| lines_of(text).iter().any(|s| names_exactly(s, **t, &[])));
        named.next().filter(|_| named.next().is_none()).copied()
    };
    let only = if let [one] = theirs { Some(*one) } else { None };
    Some(of(&l.text).or_else(|| talk[..i].iter().rev().find(|q| !q.caller && wants_cancel(&q.text)).and_then(|q| of(&q.text))).or(only))
}

/// Which of `theirs` the caller speaks of: the only one, or the one they named last,
/// in full.
pub fn meant(talk: &[Line], theirs: &[NaiveDateTime]) -> Option<NaiveDateTime> {
    if let [one] = theirs {
        return Some(*one);
    }
    talk.iter().rev().filter(|l| l.caller).find_map(|l| {
        let mut named = theirs.iter().filter(|t| lines_of(&l.text).iter().any(|s| names_exactly(s, **t, &[])));
        named.next().map(|t| named.next().is_none().then_some(*t))
    })?
}

/// What the caller wants with a time that comes up after one was set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wish {
    /// To have it instead of the one before, or that one was wrong.
    Instead,
    /// One more, or no other time for the one before.
    Beside,
}

/// The last they said on that in `talk`; what the AI makes of it is no word of theirs.
/// "No, not another time, one more" is one more.
pub fn instead_or_beside(talk: &[Line]) -> Option<Wish> {
    static CORRECTS: LazyLock<Lists> = LazyLock::new(|| {
        Lists::of(
            &["i meant", "i mean", "instead", "not that", "wrong", "sorry no", "perdón", "mejor", "me equivoqué", "plutôt", "je me suis trompé", "je me suis trompée", "lieber", "doch", "na verdade", "me enganei", "nhầm", "à không", "maksud saya", "salah", "bukan", "أقصد", "قصدي", "غلط"],
            &["不對", "不是", "說錯", "講錯", "記錯", "搞錯", "換", "違い", "違う", "間違え", "やっぱり", "じゃなくて", "아니", "잘못", "말고", "ไม่ใช่", "ผิด"],
        )
    });
    talk.iter().rev().filter(|l| l.caller).flat_map(|l| clauses_of(&l.text).rev()).find_map(|c| {
        if speaks_of_moving(c) {
            Some(Wish::Instead)
        } else if crate::booking::wants_another(c) || crate::booking::refuses_move(c) {
            Some(Wish::Beside)
        } else {
            has(&CORRECTS, c).then_some(Wish::Instead)
        }
    })
}

/// The AI's last question about `at` was whether to move one there. `others`: the times
/// it may have named with it.
pub fn put_as_a_move(talk: &[Line], at: NaiveDateTime, others: &[NaiveDateTime]) -> bool {
    put(talk, Deal::Time { at, from: None }, others).is_some_and(|(i, _)| lines_of(&talk[i].text).iter().any(|q| invites(q) && speaks_of_moving(q)))
}

/// Words that they will be late. Said of an appointment it stays at its time.
const LATE: &[&str] = &[
    "late", "running behind", "llegar tarde", "llego tarde", "llegaré tarde", "con retraso", "me retraso", "me voy a retrasar", "en retard", "du retard", "verspäte", "verspäten", "verspätung", "später kommen", "komme später", "atrasado", "atrasada", "vou atrasar", "vou me atrasar",
    "đến muộn", "đến trễ", "tới muộn", "tới trễ", "terlambat", "telat", "lambat", "أتأخر", "اتأخر", "هتأخر", "سأتأخر", "متأخر", "متأخرة",
];
const LATE_GLUED: &[&str] = &["晚到", "會晚", "遲到", "晚一點到", "晚點到", "會慢", "慢點到", "慢一點到", "慢個", "遅れそう", "遅れる", "遅れます", "遅刻", "늦을", "늦어", "늦게도착", "ไปสาย", "มาสาย", "ถึงช้า"];
/// When they get there, which is no time to move it to.
const ARRIVES: &[&str] = &[
    "get there", "be there", "make it by", "there by", "arrive", "arriving", "llego", "llegar", "llegaré", "arrive", "arriver", "arriverai", "serai là", "ankommen", "da sein", "komme um", "bin um", "chego", "chegar", "chegarei", "đến lúc", "tới lúc", "sampai", "tiba", "datang", "هوصل", "أوصل", "سأصل",
];
const ARRIVES_GLUED: &[&str] = &["會到", "才到", "到達", "抵達", "到得了", "着き", "着く", "到着", "도착", "갈게", "ถึง"];

static WORDS_LATE: LazyLock<Lists> = LazyLock::new(|| Lists::of(LATE, LATE_GLUED));
static WORDS_ARRIVE: LazyLock<Lists> = LazyLock::new(|| Lists::of(ARRIVES, ARRIVES_GLUED));

/// They say that they will be late.
pub fn says_late(turn: &str) -> bool {
    has(&WORDS_LATE, turn)
}

/// The last they said of `at`, a little after the appointment they have, is that
/// they will be late, not that they want it then: they asked for no other time, and
/// one they named is when they get there.
pub fn only_late(turns: &[&str], at: NaiveDateTime) -> bool {
    let asks_for_it = |turn: &str| {
        turn.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '\n', ';', '；', ',', '，', '、', '،']).any(|part| {
            let (spaced, _) = WORDS_LATE.cut(&fold_spaced(part), "");
            let arrives = says_late(part) || has(&WORDS_ARRIVE, part) || fold_compact(part).ends_with('到');
            speaks_of_moving(&spaced) || (!arrives && crate::booking::names_time(part, at))
        })
    };
    let last = turns.iter().rev().find_map(|t| if asks_for_it(t) { Some(false) } else { says_late(t).then_some(true) });
    last == Some(true)
}

/// `said`, all of the caller's words, ends with a goodbye: they were done, not
/// cut off.
pub fn took_leave(said: &str) -> bool {
    let last: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    last.last().is_some_and(|line| crate::gemini_live::caller_wraps_up(line) || WORDS.parting.is_in(&fold_spaced(line), &fold_compact(line)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// January 2030; the 7th is a Monday.
    fn at(day: u32, hour: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2030, 1, day).unwrap().and_hms_opt(hour, 0, 0).unwrap()
    }

    /// On a call whose language is not known.
    fn agrees(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], only: bool) -> bool {
        super::agrees(turns, at, others, only, None)
    }

    fn agrees_to_cancel(turns: &[&str], at: NaiveDateTime) -> bool {
        super::agrees_to_cancel(turns, at, None)
    }

    fn yes(text: &str) -> bool {
        agrees(&[text], at(7, 10), &[], true)
    }

    fn all(want: bool, texts: &[&str]) {
        let wrong: Vec<&&str> = texts.iter().filter(|t| yes(t) != want).collect();
        assert!(wrong.is_empty(), "not {want}: {wrong:#?}");
    }

    /// Refused, asked back, told of somebody else, or a word that is a yes only in
    /// another language.
    #[test]
    fn a_no_a_question_or_another_language_is_no_yes() {
        all(false, &[
            "das passt nid, mantig", "Ja said monday at ten is fine", "montag um zehn, passt das", "el lunes a las diez te vale", "el lunes a las diez o que", "lundi a dix heures, ca vous va", "segunda as dez pode ser",
            // id, ms, fil, nl, tr, hi, ar, th
            "saya tak boleh", "tak bisa", "tak boleh", "tak nak", "saya tak boleh esok", "sim saya rusak", "sim card ko sira", "ok nee", "ja nee", "tamam mı", "ठीक है क्या", "طيب بس ما أقدر", "ماشي للحمام", "ชื่อโอเคค่ะ", "राम जी",
            // vi: "don't" and "right" differ in one accent.
            "Đừng",
            // fil: "ba" asks wherever it is. th: after "khun" it is a name.
            "Okay lang ba sa lunes", "Okay lang po ba sa Lunes ng alas diyes", "คุณตกลงโทรมาค่ะ", "คุณตกลงค่ะ",
            "Sige na ba sa Lunes", "Okay na ba", "คุณสมชายตกลงค่ะ", "นายสมชายโอเคครับ",
        ]);
        // "Ba" is three in Vietnamese; "khun" is in the Thai "thank you", or comes
        // after the yes.
        all(true, &["Vâng, ba giờ được ạ", "Dạ được, thứ ba", "Sige na sa Lunes", "ตกลงค่ะ ขอบคุณค่ะ", "ขอบคุณค่ะ ตกลง", "ตกลงค่ะคุณหมอ"]);
    }

    /// The same rules on sentences nobody wrote them for.
    #[test]
    fn a_report_a_question_and_a_no_in_other_words_are_no_yes() {
        all(false, &["my husband said monday at ten works", "ist montag um zehn ok", "ja, nee, montag geht nicht", "Free ka ba sa Lunes ng umaga", "คุณสะดวกโทรกลับ"]);
        all(true, &["Sige po, okay lang sa Lunes", "ได้เลยค่ะ ขอบคุณนะคะ"]);
    }

    /// "Ja" and "sim" with something unknown after them are a yes only on a call held
    /// in that language; a card or a name is none there either.
    #[test]
    fn a_yes_of_one_language_counts_on_a_call_in_it() {
        let said = |text: &str, lang| super::agrees(&[text], at(7, 10), &[], true, lang);
        for (text, own) in [("Ja ich komm vorbei", Lang::De), ("Sim a gente se fala", Lang::Pt)] {
            assert!(said(text, Some(own)), "{text}");
            for other in [None, Some(Lang::En), Some(Lang::ZhTw), Some(Lang::Es)] {
                assert!(!said(text, other), "{text} {other:?}");
            }
        }
        for lang in [None, Some(Lang::Pt), Some(Lang::De), Some(Lang::En)] {
            assert!(said("Ja", lang) && said("Sim, por favor", lang) && said("Ja, bitte", lang));
            assert!(!said("sim card ko sira", lang) && !said("Ja said monday at ten is fine", lang) && !said("ja nee", lang) && !said("tak", lang), "{lang:?}");
        }
    }

    #[test]
    fn a_yes_in_the_words_of_a_region_is_one() {
        all(true, &["haan ji monday ten o clock is fine", "can lah monday ten confirm", "jo, des passt", "jo, das geit", "orale, el siete a las diez", "sim, pode ser no correio as dez", "嗯，十点我在", "Yes, can you put me down for that", "Yes, my wife said monday is fine", "Pode ser", "ماشي", "जी", "जी हाँ"]);
    }

    #[test]
    fn a_yes_is_one_in_every_language() {
        all(true, &[
            "好啊，那就這樣。", "對對對，就這個時間。", "可以，沒問題", "是的。", "行", "嗯，好", "好的，谢谢", "係呀，冇問題", "はい、それでお願いします。", "うん、大丈夫", "承知いたしました。", "네, 맞아요.",
            "응 좋아", "네, 그렇게 해 주세요", "Yes, that's right.", "Yeah, works for me", "Sounds good, thanks.", "OK!", "Sí, perfecto.", "Sí.", "Vale, me va bien", "Bueno, está bien", "Oui, c'est bien ça.",
            "D'accord, parfait", "Ça marche", "Ja, genau.", "Passt, danke", "Alles klar", "Sim, pode marcar.", "Isso mesmo", "Combinado, obrigado", "Va bene, perfetto", "Да, хорошо", "Dạ được ạ. Thế thì chốt cho em nhé.",
            "ครับ ตกลง", "ได้ค่ะ", "Iya, boleh", "نعم، تمام", "हाँ, ठीक है", "Evet, uygun", "Tak, dobrze",
        ]);
    }

    /// The short answers people give a shop are enough the first time.
    #[test]
    fn what_people_say_to_a_shop_is_a_yes_at_once() {
        all(true, &[
            "好", "好。", "好喔", "好的", "好啊", "好 謝謝", "好的謝謝", "好我知道了", "好那就這樣", "嗯好", "嗯嗯好的", "對", "對啊", "對對對", "對，我叫陳小美", "對我叫陳小美", "可以", "可以啊", "可以喔謝謝", "我可以", "那個時間可以", "這樣可以", "沒問題", "應該沒問題",
            "麻煩你", "麻煩你了", "那就麻煩您了", "好，麻煩你幫我約", "那就這樣", "就這樣吧", "那就約這個時間", "週一十點可以", "禮拜一早上十點好", "好，禮拜一十點", "那就週一十點吧", "行啊", "沒錯", "當然", "確定", "有空", "方便", "OK啊", "ok 好", "沒 問 題", "都好", "好，沒問題，不好意思",
            "はい", "はいお願いします", "はい、大丈夫です", "お願いします", "月曜の十時でお願いします", "その時間で大丈夫です", "いいですよ", "分かりました", "そうです", "それで結構です", "問題ないです",
            "네", "네 알겠습니다", "월요일 10시 괜찮아요", "문제 없어요", "네, 부탁드립니다", "그걸로 해 주세요",
            "Yes please", "Perfect", "Great, thanks", "That's fine", "Monday at ten works", "No problem", "Okay, my name is Alex Lee", "Sure thing", "I'm free then", "That's good for me",
            "Sí, por favor", "Claro", "Claro que sí", "Muy bien, gracias", "Sin problema", "De acuerdo", "Me viene bien", "El lunes a las diez me va bien",
            "Oui, merci", "Très bien, merci", "Pas de problème", "Bien sûr", "Lundi à dix heures, c'est parfait", "Ça me convient",
            "Ja, bitte", "Gerne", "Kein Problem", "Das passt", "Montag um zehn Uhr passt mir gut", "In Ordnung", "Sehr gut",
            "Sim, por favor", "Tudo bem", "Está ótimo", "Sem problema", "Perfeito, no sábado não, na segunda às dez", "Certo, obrigada",
        ]);
    }

    #[test]
    fn a_name_a_number_a_mumble_or_a_doubt_is_none() {
        all(false, &[
            "陳小美。", "您已經", "嗯", "我是陳小美", "0900 000 123", "你好", "不好意思，請再說一次", "可以嗎？", "好嗎", "不行欸", "我再想想好了", "不確定耶", "對不起我沒聽清楚", "김민수요.", "글쎄요", "잘 모르겠어요",
            "010 0000 0000", "田中と申します。よろしくお願いします。", "ええと", "いいえ", "ちょっと考えます", "It's Alex Lee.", "Mm-hmm", "Good morning", "I'm not sure", "Is that ok?", "Yes, but could it be later",
            "Let me check, okay", "Soy Juan Pérez.", "No sé si puedo", "No me viene bien", "Lo pienso", "C'est Claire Martin.", "Je ne sais pas", "Pas d'accord", "Hier ist Max Mustermann.", "Guten Tag", "Passt nicht",
            "Weiß nicht", "Aqui é a Ana Souza.", "Não sei", "Talvez", "Không được", "Được không?", "Belki", "Lan ạ", "", "...",
        ]);
    }

    /// A word for yes inside another word, or in a sentence about something else.
    #[test]
    fn a_yes_word_in_another_sentence_is_none() {
        all(false, &[
            "不要", "我叫陳小美", "我好朋友叫小美", "我好朋友", "好久沒去了", "好久不見", "對方叫小美", "對面那一家", "好像是", "好多人", "好貴喔", "好難約", "對了我想問一下", "你好我是陳小美", "對我來說有點遠", "我很好", "可以請他打給我", "可以的話我再打來", "方便的話請他回電",
            "麻煩你再說一次", "最好是下午", "哪個好", "行李很多", "要帶什麼", "是陳小美", "是不是十點",
            "もう一度お願いします", "伝言をお願いします", "いい天気", "そうですね", "大丈夫ですか", "田中です", "もういいです", "結構です",
            "네 친구가 갈 거예요", "영화 좋아하는 친구예요", "친구 이름은 김민수예요",
            "My good friend Amy", "She works there", "It's a good place for kids", "The right person is my sister", "I'm good, thanks",
            "Mi buen amigo Juan", "Si puedo", "La clara de huevo", "C'est un bon ami", "J'ai entendu un bruit", "Ich würde gerne mit ihm sprechen", "Mein guter Freund Max", "É para o meu bom amigo", "Isso é da minha amiga",
        ]);
    }

    /// The time said again with something else on at it is no yes, nor is a yes
    /// taken back in the same breath.
    #[test]
    fn busy_at_that_time_is_a_no() {
        all(false, &[
            "週一十點我沒空", "週一十點要開會", "週一十點我有事", "週一十點不方便", "週一十點我在忙", "週一十點我要上班", "禮拜一十點不行", "十點我要去接小孩", "週一十點，我媽生日", "週一十點我妹結婚", "好，可是我那天沒空", "可以，不行，我要開會", "好，不要好了", "沒空，好，謝謝",
            "禮拜一十點冇空", "周一十点我没空", "周一十点要开会",
            "月曜の十時は会議です", "月曜は忙しいです", "十時は都合が悪いです", "月曜の十時は用事があります", "はい、でもその日は仕事が",
            "월요일 10시는 바빠요", "월요일 열 시에 회의가 있어요", "월요일은 안 돼요", "그 시간은 일이 있어요",
            "Monday at ten I'm busy", "I have a meeting Monday at ten", "Monday at ten I can't", "I have to work at ten", "Yes, but I'm busy then", "Monday at ten is my sister's wedding", "OK, no, I can't",
            "El lunes a las diez estoy ocupado", "El lunes a las diez tengo una reunión", "El lunes no puedo", "Sí, pero tengo que trabajar",
            "Lundi à dix heures je suis occupé", "Lundi à dix heures j'ai une réunion", "Lundi je ne peux pas", "Lundi je travaille",
            "Montag um zehn bin ich beschäftigt", "Montag um zehn habe ich eine Besprechung", "Am Montag kann ich nicht", "Montag um 10 Uhr muss ich arbeiten",
            "Segunda às dez estou ocupado", "Segunda às dez tenho uma reunião", "Na segunda não posso", "Na segunda às dez eu trabalho",
        ]);
    }

    /// The time alone, repeated after the AI, is a yes to it; another one is not.
    #[test]
    fn the_time_and_nothing_else_is_a_yes_to_it() {
        all(true, &[
            "週一十點", "禮拜一早上十點。", "嗯，十點", "1月7號星期一上午10:00", "月曜の十時です", "午前10時", "월요일 10시요", "월요일 오전 열 시", "Monday at ten", "Monday, ten o'clock", "At 10 am", "El lunes a las diez", "Lundi à dix heures", "Am Montag um zehn Uhr", "Segunda-feira às dez",
        ]);
        all(false, &[
            "週二十點", "十一點", "十點半", "週一晚上十點", "好，週二", "好，十一點", "好，十點半", "週一十點可以嗎？", "可以，那改十一點好嗎？", "火曜の十時", "はい、火曜で", "화요일 10시", "Tuesday at ten", "Yes, at eleven", "Yes, ten thirty", "Two is fine", "Ten pm", "Sí, el martes", "Oui, mardi", "Ja, am Dienstag", "Sim, na terça",
        ]);
    }

    /// With several times told, a bare yes is about none of them; the one they
    /// name is meant.
    #[test]
    fn of_several_times_the_one_they_name_is_meant() {
        let (ten, two) = (at(7, 10), at(8, 14));
        for text in [
            "好，那就星期二", "週二下午兩點好了", "火曜でお願いします", "화요일 오후 두 시요", "Tuesday at two, please", "El martes, por favor", "Plutôt mardi", "Dann Dienstag um 14 Uhr", "Terça às duas", "週一沒空，週二可以", "我選週二", "星期二比較方便", "火曜がいいです",
            "Monday I'm busy, Tuesday works", "Tuesday is better", "Two is fine, yes", "Two, please",
        ] {
            assert!(agrees(&[text], two, &[ten], false), "{text}");
            assert!(!agrees(&[text], ten, &[two], true), "{text}");
        }
        for text in ["還是請他再跟我確認，看選哪一個時段比較好", "好，那就麻煩你了", "はい、よろしくお願いいたします。", "Yes, let him pick", "Sí, que elija él", "週二下午我要開會", "星期二我沒空", "Tuesday at two I have a meeting", "Yes, two of us"] {
            assert!(!agrees(&[text], two, &[ten], false) && !agrees(&[text], ten, &[two], false), "{text}");
        }
        // The day is that of one, the hour that of another: both together are its own.
        for text in ["星期二下午兩點", "Tuesday at two, please", "El martes a las dos, sí"] {
            assert!(agrees(&[text], two, &[at(8, 10), at(9, 14)], false), "{text}");
        }
        assert!(!agrees(&["Tuesday, yes"], two, &[at(8, 10), at(9, 14)], false));
        assert!(!agrees(&["星期二不行"], two, &[ten], true) && !agrees(&["星期二可以嗎？"], two, &[ten], false));
    }

    #[test]
    fn the_last_word_on_it_counts() {
        assert!(agrees(&["不行", "啊，可以，好"], at(7, 10), &[], true));
        assert!(!agrees(&["好", "不行，那天沒辦法"], at(7, 10), &[], true));
        assert!(!agrees(&["好", "可以改到十一點嗎？"], at(7, 10), &[], true), "asking for another time takes it back");
        assert!(agrees(&["對", "陳小美"], at(7, 10), &[], true), "a name after it takes nothing back");
        assert!(!agrees(&[], at(7, 10), &[], true));
    }

    fn off(want: bool, texts: &[&str]) {
        let wrong: Vec<&&str> = texts.iter().filter(|t| agrees_to_cancel(&[t], at(7, 10)) != want).collect();
        assert!(wrong.is_empty(), "not {want}: {wrong:#?}");
    }

    /// Asked whether to cancel: yes, or the wish said again.
    #[test]
    fn a_yes_to_cancelling_counts_at_once() {
        off(true, &[
            "好", "對", "對，取消", "對對對", "是的，取消", "取消", "取消。", "取消吧", "取消掉", "幫我取消", "麻煩幫我取消", "那就取消好了", "還是取消好了", "我要取消", "對，我要取消禮拜一十點的", "取消那筆預約，謝謝", "不好意思，幫我取消", "對不起，我要取消", "沒錯，取消", "沒問題，取消吧", "可以幫我取消嗎？", "好的，取消，改天再約",
            "我想取消，我叫陳小美", "嗯，取消", "OK，取消", "幫我 cancel 掉", "係呀，取消", "对，取消吧",
            "Yes", "Yes, cancel it", "yes cancel it", "Cancel please", "Cancel it, please.", "Please cancel it", "Yes, please cancel my haircut", "I'd like to cancel", "I want to cancel my appointment", "Yeah, go ahead and cancel", "Sure", "That's right, cancel it", "Can you cancel it, please?", "Sorry, yes, cancel it",
            "Cancel Monday at ten", "No problem, cancel it",
            "はい", "はい、キャンセルで", "キャンセルしてください", "キャンセルお願いします", "キャンセルでお願いします", "はい、お願いします", "予約をキャンセルしたいです", "キャンセルしたいんですけど", "すみません、キャンセルで", "そうです、取り消してください", "キャンセルしてもらえますか？", "キャンセルしていただけませんか？", "はい、間違いないです",
            "네", "네, 취소해 주세요", "취소할게요", "취소요", "네 취소 부탁드려요", "예약 취소하고 싶어요", "죄송하지만 취소할게요", "취소해 주시겠어요?", "안녕하세요, 네, 취소해 주세요",
            "Sí", "Sí, cancélela", "Cancele la cita, por favor", "Quiero cancelar", "Cancelar, por favor", "Sí, por favor", "¿Puede cancelarla?", "Perdón, sí, cancélala",
            "Oui", "Oui, annulez", "Annulez-le, s'il vous plaît", "Je voudrais annuler", "Oui, je veux annuler le rendez-vous", "C'est ça, annulez", "Vous pouvez l'annuler, s'il vous plaît ?", "Désolé, oui, annulez",
            "Ja", "Ja, absagen", "Bitte absagen", "Ja, bitte stornieren", "Ich möchte den Termin absagen", "Sagen Sie ihn bitte ab", "Genau, absagen bitte", "Können Sie den Termin bitte absagen?",
            "Sim", "Sim, pode cancelar", "Cancela, por favor", "Quero cancelar", "Pode cancelar, por favor", "Isso, cancela", "Você pode cancelar?", "Desculpa, sim, cancela",
            "Vâng", "Đúng rồi, hủy đi", "Hủy giúp em nhé", "Dạ vâng, huỷ lịch hẹn ạ", "نعم", "نعم، ألغِ الموعد", "أريد إلغاء الموعد من فضلك", "Да", "Да, отмените", "Отмените, пожалуйста", "Я хочу отменить запись",
            "Sì, annulla", "Evet, iptal edin", "Iya, batalkan saja", "Tak, proszę odwołać", "ยกเลิกเลยครับ",
        ]);
    }

    /// Anything else, and above all a no with the word in it, is asked about again.
    #[test]
    fn what_is_no_yes_to_cancelling_is_none() {
        off(false, &[
            "我叫陳小美", "等一下", "好，等一下", "不是那一筆", "對，但不是那一筆", "不要取消", "不要", "別取消", "先不要取消", "好，不要取消", "對，不用取消了", "沒有要取消", "我沒有說要取消", "對，不是要取消", "嗯", "喂", "取消要錢嗎？", "取消的話會怎樣", "你們取消費用多少", "要取消嗎？", "好，留著吧", "我那天會去",
            "對，我有空", "為什麼要取消", "誰說要取消的", "好像要取消", "取消另一筆", "好，取消禮拜二的", "好，改到禮拜二", "對，我要改時間", "我想一下", "我不去了，取消", "唔好取消", "冇話要取消", "好，還是保留好了", "0900 000 123", "请不要取消",
            "It's Alex Lee", "Wait", "Okay, hold on", "Not that one", "Yes, the other one", "Don't cancel it", "Don't cancel", "Yes, but don't cancel it", "Please do not cancel", "No, cancel nothing", "Yes, I'll be there", "Yes, keep it", "Okay, leave it", "What's the cancellation fee?", "The cancellation fee",
            "I never said cancel", "Yes, cancel nothing", "I don't want to cancel", "Why cancel", "Who said to cancel", "Yes, hold off on cancelling", "Can I cancel later?", "Cancel?", "Yes, move it to Tuesday", "Let me check", "Mm-hmm", "Yes, I'm free then",
            "田中です", "ちょっと待ってください", "キャンセルしないで", "キャンセルしないでください", "はい、キャンセルしないでください", "キャンセルはしません", "キャンセルじゃないです", "キャンセルはいいです", "はい、キャンセルせずにお願いします", "大丈夫です", "いいです", "違います", "はい、そのままで", "はい、行きます", "キャンセルですか？",
            "別の予約です", "キャンセル料はかかりますか", "ちょっと考えます",
            "김민수입니다", "잠깐만요", "취소하지 마세요", "네, 취소하지 마세요", "취소 안 해요", "취소 말고 변경이요", "아니요, 취소요", "그거 아니에요", "네, 그대로 두세요", "네, 갈게요", "괜찮아요", "취소하면 돈 내나요?", "취소 수수료가 있어요",
            "Soy Juan Pérez", "Un momento", "Sí, espere", "No es esa", "No la cancele", "No cancelar", "Sí, no la cancele", "Sí, déjela", "Sí, ahí estaré", "¿Cobran por cancelar?", "La otra", "Sí, pero la otra cita", "Si cancelo me cobran",
            "C'est Claire Martin", "Attendez", "Oui, un instant", "Pas celui-là", "N'annulez pas", "Ne pas annuler", "Oui, ne l'annulez pas", "Oui, gardez-le", "Oui, je viendrai", "L'autre rendez-vous", "Ça coûte combien d'annuler ?",
            "Hier ist Max Mustermann", "Moment", "Ja, Moment", "Nicht den", "Nicht absagen", "Bitte nicht absagen", "Ja, nicht absagen", "Ja, ich komme", "Ja, lassen Sie ihn stehen", "Den anderen", "Kostet das Absagen etwas?", "Sagen Sie ihn nicht ab",
            "Aqui é a Ana Souza", "Espere", "Sim, um momento", "Não é essa", "Não cancele", "Sim, não cancele", "Sim, pode deixar", "Sim, mantenha", "A outra consulta", "Cancelar tem custo?",
            "Em là Huy", "Huy ạ", "Chờ chút", "Vâng, đợi em", "Đừng hủy", "Đừng", "Vâng, đừng hủy", "Không hủy", "Không phải lịch đó", "Vâng, giữ nguyên nhé", "Hủy có mất phí không?",
            "أنا أحمد", "لحظة", "لا تلغي الموعد", "نعم، لا تلغي", "مش هذا", "نعم، اتركه", "هل الإلغاء مجاني؟", "Меня зовут Анна", "Подождите", "Не отменяйте", "Да, не отменяйте", "Не эту", "Да, оставьте", "Отмена платная?",
            "Sì, non annullare", "Evet, iptal etmeyin", "Iya, jangan dibatalkan", "Nie odwołuj", "อย่ายกเลิก", "", "...",
        ]);
    }

    /// Whether it is done, asked after the yes, takes nothing back; nor does having
    /// had the day wrong. Asking for something else does.
    #[test]
    fn to_ask_whether_it_is_done_takes_no_yes_back() {
        all(true, &[
            "對，沒錯。那請問原本的時間已經取消了？確定是改成早上十點了嗎？", "那個時間非常方便。我叫陳小美。如果有事情要聯絡我，可以打這支。", "That works for me. Is it settled then or not yet?", "월요일 괜찮네. 그때 보자.", "네, 맞아요. 그럼 예약이 완전히 완료된 걸까요?",
        ]);
        all(false, &["對。確定是十一點嗎？", "好，已經改成十一點了嗎？", "確定是十點嗎？", "Is it all set?", "好。可以改到十一點嗎？", "如果有事我就不去"]);
        off(true, &[
            "對對對，是我記錯了，就是一月七號那一天。", "はい、間違いありません。これで本当にキャンセルしたものということでしょうか。", "あ、すいません、間違えました。1月7日の月曜日のほうです。", "Yes. Is it really cancelled?", "네, 맞아요. 취소된 건가요?",
        ]);
        off(false, &["對，是你搞錯了", "是我記錯了", "是我記錯了，不用取消", "是我記錯了，是另一筆", "我記錯了，是一月八號那一筆", "取消了嗎？", "對。取消要錢嗎？", "對，那改到禮拜二好了"]);
    }

    /// A little late is no other time, unless they ask for one.
    #[test]
    fn coming_late_is_told_from_asking_for_another_time() {
        let at = chrono::NaiveDate::from_ymd_opt(2030, 1, 7).unwrap().and_hms_opt(10, 15, 0).unwrap();
        for text in ["我會晚十五分鐘到", "15分ほど遅れそうなんです", "I'm running late", "Voy a llegar tarde", "J'ai du retard", "Ich verspäte mich um 15 Minuten", "Vou me atrasar 15 minutos", "15분 정도 늦을 것 같아요"] {
            assert!(only_late(&[text], at), "{text}");
        }
        for text in ["改到10:15可以嗎", "我會遲到，可以改時間嗎", "Can we make it 10:15, I'm late", "Quiero retrasar mi cita", "時間を変更したい、遅れそうなので", "我想取消"] {
            assert!(!only_late(&[text], at), "{text}");
        }
    }

    #[test]
    fn the_last_word_on_cancelling_counts() {
        let agreed = |turns: &[&str]| agrees_to_cancel(turns, at(7, 10));
        assert!(agreed(&["我叫陳小美", "對，取消"]) && agreed(&["不要取消", "好啦，取消"]) && agreed(&["Yes, cancel it", "It's Alex Lee"]));
        assert!(!agreed(&["好", "等一下，先不要取消"]) && !agreed(&["Yes", "Wait, don't cancel"]) && !agreed(&["不是那一筆", "我叫陳小美"]) && !agreed(&[]));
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

    fn talk(lines: &[(bool, &str)]) -> Vec<Line> {
        lines.iter().map(|(caller, text)| Line { caller: *caller, text: text.to_string() }).collect()
    }

    /// (the AI says it is set; they take it back in so many words; they want to think;
    /// they just say goodbye)
    const AFTER: [[&str; 4]; 12] = [
        ["好的，我已經幫您安排好了。請問還有其他事情嗎？", "啊，等等，其實不用了，算了，先不要訂好了。我再考慮一下，晚點再打，拜拜！", "嗯，我再想想好了，掰掰。", "沒有了，謝謝，到時候見，掰掰。"],
        ["ご予約を承りました。他に何かございますか?", "あ、ちょっと待ってください。やっぱなしでお願いします。またかけ直します、失礼します!", "うーん、やっぱりちょっと考えます。失礼します。", "いえ、大丈夫です。ありがとうございます。失礼します。"],
        ["예약되었습니다. 더 필요한 것 있으세요?", "아, 잠깐만요. 그냥 예약하지 마세요. 다시 생각해보고 전화드릴게요. 끊을게요.", "음, 다시 생각해 볼게요. 끊을게요.", "아니요, 없어요. 감사합니다. 끊을게요."],
        ["You're booked. Anything else?", "Ah, wait, actually no, forget it, don't book it. I'll think it over and call again. Bye!", "Hmm, actually, let me think about it. Bye.", "No, that's all. Thanks, bye."],
        ["Su cita queda reservada. ¿Algo más?", "Ay, espere, no, olvídelo, no la reserve. Lo pienso y vuelvo a llamar. ¡Adiós!", "Mm, mejor no, lo pienso. Adiós.", "No, eso es todo. Gracias, adiós."],
        ["C'est réservé. Autre chose ?", "Ah, attendez, en fait non, laissez tomber, ne réservez pas. Je vais réfléchir et je rappelle. Au revoir !", "Hmm, finalement non. Au revoir.", "Non, c'est tout. Merci, au revoir."],
        ["Der Termin ist gebucht. Sonst noch etwas?", "Ach, warten Sie, doch nicht, bitte nicht buchen. Ich überlege es mir und rufe wieder an. Tschüss!", "Hm, ich überlege es mir noch. Tschüss.", "Nein, das war's. Danke, tschüss."],
        ["Está marcado. Mais alguma coisa?", "Ah, espera, na verdade não, esquece, não marca. Vou pensar e ligo de novo. Tchau!", "Hum, vou pensar melhor. Tchau.", "Não, é só isso. Obrigado, tchau."],
        ["Tôi đã đặt rồi ạ. Còn gì nữa không ạ?", "À khoan, thôi, đừng đặt nữa. Để tôi suy nghĩ rồi gọi lại. Chào anh!", "Ừm, để tôi suy nghĩ lại. Chào.", "Không, hết rồi. Cảm ơn, chào."],
        ["จองให้แล้วค่ะ มีอะไรอีกไหมคะ", "เอ่อ เดี๋ยวก่อนค่ะ ไม่จองแล้วนะคะ ขอคิดดูก่อน แล้วจะโทรมาใหม่ สวัสดีค่ะ", "อืม ขอคิดดูก่อนนะคะ สวัสดีค่ะ", "ไม่มีแล้วค่ะ ขอบคุณค่ะ สวัสดีค่ะ"],
        ["Sudah saya jadwalkan. Ada lagi yang bisa dibantu?", "Eh, tunggu, nggak jadi deh, jangan dibooking. Saya pikir-pikir dulu, nanti telepon lagi. Dah!", "Hmm, saya pikir dulu ya. Dah.", "Enggak, itu saja. Makasih, dah."],
        ["تم الحجز. حاجة تانية؟", "آه، استنى، لأ خلاص، ما تحجزش. هفكر وأتصل تاني. مع السلامة!", "اممم، هفكر الأول. مع السلامة.", "لأ، كده تمام. شكرا، مع السلامة."],
    ];

    /// It is set, and then they say this: off, to be asked about, or nothing against it.
    #[test]
    fn what_they_say_after_it_is_set_counts_in_every_language() {
        let mut wrong = Vec::new();
        for [set, off, doubt, bye] in AFTER {
            let of = |said: &str| after_set(&talk(&[(false, set), (true, said)]), at(7, 10), None);
            if of(off) != AfterSet::Off {
                wrong.push(format!("not off, {:?}: {off}", of(off)));
            }
            if of(doubt) != AfterSet::Doubt(doubt.into()) {
                wrong.push(format!("no doubt, {:?}: {doubt}", of(doubt)));
            }
            if of(bye) != AfterSet::Stands {
                wrong.push(format!("does not stand, {:?}: {bye}", of(bye)));
            }
            if !told_done(&talk(&[(false, set), (true, bye)]), Done::Set(at(7, 10))) {
                wrong.push(format!("not told: {set}"));
            }
        }
        // y_jan_zh-TW: they only make sure.
        for sure in ["那這樣就真的確認好了對不對？那就麻煩你囉，拜拜。", "這樣是不是就好了？好，謝謝，掰掰。"] {
            if after_set(&talk(&[(false, AFTER[0][0]), (true, sure)]), at(7, 10), None) != AfterSet::Stands {
                wrong.push(format!("does not stand: {sure}"));
            }
        }
        // They settle it after all.
        let back = talk(&[(true, "我再想想。"), (false, "那 1 月 7 號星期一上午 10 點的還要約嗎？"), (true, "好，就這樣，不用取消。")]);
        if after_set(&back, at(7, 10), None) != AfterSet::Stands {
            wrong.push("kept after all".into());
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// "Don't cancel it, just move it" says yes to the new time, in every language; "don't
    /// change it" does not.
    #[test]
    fn not_to_cancel_but_to_move_is_a_yes_to_moving() {
        let q = "So, to confirm, you'd like to move your appointment to Tuesday, January 8, 11:00 am, right?";
        let mut wrong = Vec::new();
        for (want, said) in [
            (true, "Iya, betul. Jangan dibatalkan ya. Dipindah saja ke hari Selasa jam 11.00 siang itu."),
            (true, "對，不要取消，改時間就好。"), (true, "はい、キャンセルしないで、変更だけお願いします。"), (true, "네, 취소하지 말고 시간만 변경해 주세요."), (true, "Yes. Don't cancel it, just move it."), (true, "Sí, no la cancele, solo cámbiela."),
            (true, "Oui, ne l'annulez pas, déplacez-le seulement."), (true, "Ja, nicht absagen, nur verschieben."), (true, "Sim, não cancele, só mude."), (true, "Vâng, đừng hủy, chỉ đổi giờ thôi."), (true, "ใช่ค่ะ ไม่ต้องยกเลิก แค่เลื่อนนะคะ"), (true, "أيوه، ما تلغيش الموعد، بس غيره."),
            (false, "Jangan dipindah."), (false, "不要改，照原本的。"), (false, "No, don't move it, leave it as it is."), (false, "不要取消。"), (false, "変更しないでください。"), (false, "Don't cancel it."),
        ] {
            let t = talk(&[(true, "Please change the time of my appointment."), (false, q), (true, said)]);
            if time_agreed(&t, at(8, 11), Some(at(7, 10)), true, &[], &[at(7, 10)], None) != want {
                wrong.push(format!("not {want}: {said}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The AI said that it is done, or that it is not yet.
    #[test]
    fn what_the_ai_said_is_done_is_known() {
        let (new, off) = (Done::Moved(at(8, 11)), Done::Off);
        let mut wrong = Vec::new();
        for (what, want, said) in [
            (new, true, "Betul, jadwal hari Senin sudah tidak ada. Semuanya sudah dialihkan ke hari Selasa jam 11.00 siang."),
            (new, true, "That is now confirmed for Tuesday, January 8th at 11:00 a.m., while your other appointment remains as it is."),
            (new, true, "已經幫您改到星期二上午11點了。"), (new, true, "ご予約を変更いたしました。"), (new, true, "변경되었습니다."), (new, true, "Queda cambiada."), (new, true, "Le rendez-vous est déplacé."), (new, true, "Der Termin ist verschoben."), (new, true, "Já foi alterada."),
            (new, true, "Tôi đã đổi lịch rồi ạ."), (new, true, "เลื่อนให้แล้วค่ะ"), (new, true, "تم تغيير الموعد."),
            (off, true, "先ほどのご予約をすべてキャンセルさせていただきます。"), (off, true, "已經幫您取消了。"), (off, true, "It is cancelled."), (off, true, "취소되었습니다."), (off, true, "Queda cancelada."), (off, true, "C'est annulé, le rendez-vous est annulé."), (off, true, "Der Termin ist abgesagt."), (off, true, "Foi cancelada."),
            (off, true, "Đã hủy rồi ạ."), (off, true, "ยกเลิกให้แล้วค่ะ"), (off, true, "Sudah dibatalkan."), (off, true, "تم إلغاء الموعد."),
            (new, false, "還沒改喔，等王先生確認後再回覆您。"), (new, false, "It is not changed yet. Shall I move it?"), (new, false, "まだ変更しておりません。"), (new, false, "Should I move it to Tuesday?"), (off, false, "要取消嗎？"), (off, false, "還沒取消。"), (off, false, "It isn't cancelled yet."),
        ] {
            if told_done(&talk(&[(true, "..."), (false, said), (true, "OK, bye.")]), what) != want {
                wrong.push(format!("not {want}: {said}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// "We will be expecting you" at that time says it is set; waiting for word does not.
    #[test]
    fn expecting_them_at_that_time_says_it_is_set() {
        let at = at(7, 10).date().and_hms_opt(11, 30, 0).unwrap();
        let mut wrong = Vec::new();
        for (want, said) in [
            (true, "とんでもございません。明日午前11時半にまたお待ちしております。失礼いたします。"),
            (true, "では、当日お待ちしております。"), (true, "好的，那到時見，拜拜。"), (true, "好的，上午11點半恭候您。"), (true, "好的，上午11点半等您。"),
            (true, "Great, we'll see you then. Bye!"), (true, "We will be waiting for you at 11:30 am."), (true, "Perfecto, le esperamos a las 11:30."), (true, "Très bien, on vous attend à 11h30."),
            (true, "Gut, wir erwarten Sie um 11:30 Uhr."), (true, "네, 오전 11시 30분에 기다리겠습니다."), (true, "그럼 그때 뵙겠습니다."), (true, "Certo, esperamos por você às 11:30."), (true, "Até lá, tchau!"),
            (true, "Vâng, em chờ anh lúc 11:30 sáng."), (true, "Baik, kami tunggu jam 11.30 pagi."),
            (false, "ご連絡をお待ちしております。"), (false, "明日午前11時半にお電話をお待ちしております。"), (false, "少々お待ちください。"), (false, "またのご来店をお待ちしております。"), (false, "王の確認をお待ちください。"),
            (false, "我等你的消息。"), (false, "請稍等。"), (false, "上午11點半再等您回覆。"), (false, "等主人確認後，上午11點半恭候您。"), (false, "如果他同意，我們到時見。"),
            (false, "I'll be waiting for your call at 11:30 am."), (false, "If he says yes, we'll see you then."), (false, "Shall we see you at 11:30?"), (false, "Le esperamos a las 2 de la tarde."),
            (false, "Nous attendons votre réponse à 11h30."), (false, "Wir erwarten Ihren Anruf um 11:30 Uhr."), (false, "오전 11시 30분에 연락 기다리겠습니다."), (false, "Aguardamos o seu retorno às 11:30."),
        ] {
            for what in [Done::Set(at), Done::Moved(at)] {
                if told_done(&talk(&[(true, "..."), (false, said), (true, "OK, bye.")]), what) != want {
                    wrong.push(format!("not {want}: {said}"));
                }
            }
        }
        // "Then" is the time spoken of last.
        let other = talk(&[(false, "Your appointment stays at 2 pm."), (true, "OK."), (false, "See you then.")]);
        if told_done(&other, Done::Moved(at)) {
            wrong.push("then: another time".into());
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Several in one breath: just the ones they named, and never one they keep.
    #[test]
    fn the_ones_they_name_are_the_ones_they_want_off() {
        let (tue, wed, thu) = (at(8, 10), at(9, 13), at(10, 11));
        for (said, want) in [
            ("我原本禮拜二早上10點還有禮拜三下午1點的約想取消。不過禮拜四早上11點的那一場我會準時過去。", vec![tue, wed]),
            ("8日の火曜日、朝10時と9日の水曜日、午後1時の予約をキャンセルして。10日の木曜日、朝11時はそのままでお願いできますか?", vec![tue, wed]),
            ("I'd like to cancel Tuesday at 10 am and Wednesday at 1 pm, but keep Thursday at 11 am.", vec![tue, wed]),
            ("Quiero cancelar la del martes a las 10 de la mañana y la del miércoles a la 1 de la tarde. La del jueves a las 11 se queda.", vec![tue, wed]),
            ("星期二早上10點的不要取消。", vec![]),
            ("兩個都取消。", vec![]),
        ] {
            assert_eq!(named_off(&talk(&[(true, said)]), &[tue, wed, thu]), want, "{said}");
        }
    }
}
