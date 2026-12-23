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
//! itself, fillers and thanks are known; anything else is asked about again.

use std::sync::LazyLock;

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::booking::{cut_time, is_time_word, names_day_and_hour, same_hour, speaks_of, speaks_of_another, wants_move};
use crate::urgency::{fold_compact, fold_spaced};

/// Yes when a clause begins with it, whatever follows.
const YES_FIRST: &[&str] = &[
    "yes", "yeah", "yep", "yup", "ok", "okay", "sure", "all right", "alright", "absolutely", "definitely", "certainly", "exactly", "oui", "ouais", "ja", "jawohl", "jep", "genau",
    "sim", "네", "넵", "네네", "예", "예예", "응", "응응", "그래", "그래요", "오케이",
];

/// 네 that is "your".
const YOUR: &[&str] = &["네 친구", "네 이름", "네 전화", "네 번호"];

/// Said before the answer itself.
const LEAD: &[&str] = &[
    "oh", "ah", "um", "uh", "er", "eh", "hm", "hmm", "mm", "well", "so", "and", "then", "bueno", "pues", "ay", "ben", "bah", "euh", "alors", "et", "ach", "also", "na", "ahm", "und", "dann", "bom", "entao", "e",
    "아", "어", "음", "그럼", "그러면", "저", "저기", "저는", "그",
];

/// Yes wherever it is in a clause that does not say no.
const YES: &[&str] = &[
    // en
    "perfect", "sounds good", "sounds great", "sounds fine", "of course", "go ahead", "please do", "book it", "book that", "book me in", "see you then", "that's it", "that's the one", "works for me",
    "works for us", "works for him", "works for her", "good for me", "fine by me", "fine with me", "ok with me", "i can make it", "i can do that", "i'll be there", "i'll take it", "i'll take that", "let's do it",
    "let's do that", "let's go with that", "that'll work", "that will work", "that works", "count me in",
    // es
    "perfecto", "de acuerdo", "está bien", "me va bien", "me viene bien", "me sirve", "me queda bien", "me parece bien", "me parece perfecto", "por supuesto", "así es", "eso es", "claro que sí", "ahí estaré", "allí estaré",
    // fr
    "d'accord", "parfait", "ça marche", "ça me va", "ça me convient", "c'est bon", "bien sûr", "c'est ça", "c'est bien ça", "avec plaisir", "ça roule", "c'est noté", "tout à fait", "je confirme", "volontiers", "je serai là",
    // de
    "in ordnung", "einverstanden", "passt mir", "das passt", "passt gut", "alles klar", "geht klar", "klingt gut", "hört sich gut an", "so machen wir", "machen wir so", "perfekt", "abgemacht", "auf jeden fall", "sehr gerne",
    "das stimmt", "ich bestätige", "natürlich", "selbstverständlich", "bin dabei", "das geht",
    // pt
    "isso mesmo", "tudo bem", "muito bem", "pode ser", "pode marcar", "pode agendar", "pode confirmar", "perfeito", "combinado", "está bem", "tá bem", "tá bom", "está bom", "está ótimo", "com certeza", "de acordo", "tudo certo", "fica bom", "fica ótimo",
    "claro que sim", "serve para mim", "para mim serve", "confirmo", "estarei lá",
];

/// Yes with a "no" in it; taken out before a no is looked for.
const YES_WITH_NO: &[&str] = &[
    "no problem", "no problem at all", "not a problem", "not a problem at all", "why not", "no doubt", "sin problema", "ningún problema", "no hay problema", "no hay ningún problema", "por qué no", "pas de problème", "aucun problème", "sans problème",
    "pas de souci", "pourquoi pas", "kein problem", "gar kein problem", "warum nicht", "sem problema", "não tem problema", "nenhum problema", "por que não", "non c'è problema", "nessun problema", "нет проблем", "без проблем", "không vấn đề gì", "không sao",
    "tidak masalah", "tidak apa-apa", "لا مشكلة", "문제 없어요", "문제없어요", "문제 없습니다", "문제없습니다", "geen probleem", "nie ma problemu",
];
const YES_WITH_NO_GLUED: &[&str] = &["沒問題", "沒有問題", "沒有什麼問題", "沒啥問題", "沒錯", "冇問題", "問題ない", "問題ありません", "問題ございません", "間違いない", "間違いありません", "ไม่มีปัญหา"];

/// Yes when all else in the clause is the time or in [`LIGHT`].
const YES_LIGHT: &[&str] = &[
    "right", "correct", "great", "fine", "good", "works", "work", "excellent", "lovely", "brilliant", "wonderful", "cool", "confirmed", "confirm", "free", "available", "convenient", "deal", "super", "sure", "ok", "okay",
    "vale", "claro", "correcto", "exacto", "exactamente", "genial", "listo", "adelante", "conforme", "estupendo", "dale", "confirmado", "bien", "disponible", "libre", "sirve", "queda", "va",
    "exact", "exactement", "impeccable", "nickel", "entendu", "dispo", "convient", "marche", "ok", "gern", "gerne", "gut", "passt", "richtig", "stimmt", "klar", "prima", "freilich", "bestätigt", "frei", "toll", "geht",
    "isso", "certo", "ótimo", "beleza", "fechado", "exato", "livre", "disponível", "posso",
];

/// Yes in other languages and Korean: only in a clause of a few words, there is
/// no telling what else a longer one says.
const YES_SHORT: &[&str] = &[
    // ko
    "좋아", "좋아요", "좋습니다", "좋죠", "좋네요", "맞아", "맞아요", "맞습니다", "괜찮아", "괜찮아요", "괜찮습니다", "괜찮을 것 같아요", "물론", "물론이죠", "당연하지", "당연하죠", "돼요", "됩니다", "알겠습니다", "알겠어요", "그럼요", "그렇게 해",
    "그렇게 해요", "그렇게 해 주세요", "그렇게 해주세요", "그렇게 할게요", "가능해요", "가능합니다", "그걸로 해 주세요", "그걸로 해주세요", "부탁드려요", "부탁드립니다",
    // it, nl, sv, pl, cs, ru, uk, el, he
    "va bene", "perfetto", "esatto", "ottimo", "giusto", "certo", "certamente", "volentieri", "akkoord", "klopt", "goed", "graag", "tak", "dobrze", "pasuje", "zgoda", "jasne", "ano", "dobře", "да", "хорошо", "подходит", "ладно",
    "конечно", "верно", "правильно", "отлично", "договорились", "согласен", "согласна", "добре", "гаразд", "ναι", "εντάξει", "כן", "בסדר",
    // vi, id, ms, fil, tr, ar, hi
    "vâng", "được", "đồng ý", "đúng rồi", "đúng", "chốt", "nhất trí", "iya", "boleh", "baik", "setuju", "betul", "oke", "benar", "cocok", "sige", "opo", "evet", "tamam", "olur", "uygun", "doğru", "kesinlikle", "نعم", "ايوه",
    "أيوة", "تمام", "موافق", "حسنا", "أكيد", "صحيح", "ماشي", "طيب", "بالتأكيد", "हाँ", "हां", "जी", "ठीक", "सही", "बिल्कुल",
];
const SHORT_WORDS: usize = 4;

const YES_THAI: &[&str] = &["โอเค", "ตกลง", "ได้ครับ", "ได้ค่ะ", "ได้เลย", "ใช่", "ถูกต้อง", "สะดวก"];
const NO_YES_THAI: &[&str] = &["ใช่ไหม", "ได้ไหม", "สะดวกไหม"];

/// What has a yes in it and is none: taken out first.
const NO_YES: &[&str] = &[
    "right now", "right away", "make sure", "good morning", "good afternoon", "good evening", "good day", "good night", "good one", "great day", "great one", "great evening", "i'm good", "we're good", "i'm fine", "i'm great", "bien merci",
    "vale la pena", "eh bien", "ou bien", "si bien", "buenos días", "buenas tardes", "buenas noches", "estoy bien", "mach's gut", "guten tag", "mir geht es gut", "mir geht's gut", "würde gern", "würde gerne", "hätte gern", "hätte gerne",
    "möchte gern", "möchte gerne", "pode ser que", "bom dia", "boa tarde", "boa noite", "olur mu", "uygun mu",
];

/// Words that add nothing to an answer.
const LIGHT: &[&str] = &[
    // en
    "a", "the", "it", "it's", "that", "that's", "this", "is", "was", "be", "will", "would", "would be", "could", "can", "do", "does", "i", "i'm", "i'll", "me", "us", "you", "him", "her", "we", "we're", "for", "to", "with", "by", "at", "in", "on", "of", "and",
    "so", "then", "just", "all", "very", "really", "pretty", "quite", "thanks", "thank", "please", "oh", "ah", "um", "uh", "hmm", "well", "yes", "yeah", "looks", "looking", "sounds", "seems", "time", "day", "one", "next", "actually", "much",
    // es
    "el", "la", "los", "las", "lo", "un", "una", "al", "de", "del", "en", "por", "para", "mí", "mi", "me", "nos", "es", "está", "sería", "muy", "todo", "eso", "ese", "esa", "este", "y", "sí", "pues", "bueno", "gracias", "muchas", "favor", "señor",
    "señora", "que", "entonces", "próximo", "día", "viene", "hora", "horas", "perfectamente",
    // fr
    "le", "les", "l", "une", "à", "au", "du", "d", "moi", "nous", "vous", "c", "ce", "cela", "ça", "est", "serait", "sera", "te", "t", "s", "il", "plaît", "merci", "beaucoup", "très", "tout", "et", "alors", "donc", "oui", "heure", "jour", "je", "j", "suis", "prochain", "stp",
    // de
    "der", "die", "das", "den", "dem", "ein", "eine", "ist", "wäre", "wird", "mir", "mich", "uns", "für", "bei", "mit", "um", "am", "im", "an", "und", "dann", "doch", "auch", "mal", "also", "sehr", "ganz", "alles", "danke", "bitte", "vielen", "dank", "schon",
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
    "嗯", "恩", "呃", "喔", "哦", "噢", "啊", "阿", "欸", "唉", "哎", "那麼", "那", "就", "也", "都", "還", "應該", "我覺得", "我想", "這樣子", "這樣", "這個時間", "那個時間", "這時間", "那時間", "這個時段", "那個時段", "這個", "那個", "時間上", "時間", "時段",
    "那天", "當天", "其實", "隨便", "很", "太", "蠻", "滿", "我這邊", "我這裡", "我們", "我", "再", "是", "下個", "這", "下", "本", "的", "月",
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
            "好", "對", "是", "係", "啱", "ok", "okay", "沒問題", "沒有問題", "沒錯", "冇問題", "當然", "確定", "就這樣", "就這個", "就那個", "就約", "就訂", "就定", "就好", "麻煩你", "麻煩您", "麻煩你們", "麻煩了", "拜託你", "拜託您", "拜託了", "了解", "承知",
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
const NO_ANSWER: &[&str] = &["對了", "我很好", "我好", "そうですね", "そうですか", "そうか", "いいえ", "いいですか", "大丈夫ですか", "大丈夫じゃ", "大丈夫でしょうか", "ええと", "ええっと", "うんと", "うーん", "はいり", "はいる", "はいっ", "それでは", "それでも"];

/// They will see, or do not know yet: no yes, whatever else is in it.
const LATER: &[&str] = &[
    "not sure", "maybe", "perhaps", "might", "probably", "let me check", "let me see", "let me think", "think about it", "have to check", "need to check", "i don't know", "i'll see", "it depends", "call you back", "call back later", "get back to you",
    "lo pienso", "pensarlo", "no lo sé", "no sé", "quizás", "quizá", "tal vez", "a lo mejor", "depende", "déjame ver", "tengo que mirar", "tengo que consultar", "réfléchir", "pas sûr", "pas sûre", "peut-être", "je ne sais pas", "je sais pas", "je vais voir",
    "je verrai", "ça dépend", "je dois vérifier", "je vérifie", "vielleicht", "überlegen", "überlege", "nicht sicher", "weiß nicht", "mal sehen", "mal schauen", "kommt drauf an", "eventuell", "muss erst", "vou pensar", "vou ver", "não sei", "talvez",
    "não tenho certeza", "deixa eu ver", "tenho que ver", "preciso ver", "forse", "non lo so", "может быть", "не знаю", "để xem", "chưa biết", "mungkin", "belki", "bilmiyorum", "ربما", "शायद", "글쎄요", "글쎄", "아마", "나중에",
];
const LATER_GLUED: &[&str] = &[
    "再想", "想一下", "想想", "再看看", "我看看", "看一下", "考慮", "不確定", "不一定", "不知道", "可能", "也許", "或許", "我問一下", "我再問", "問看看", "問問看", "商量", "討論", "再說", "考え", "検討", "わからない", "分からない", "分かりません", "わかりません", "確認して",
    "確認しま", "相談", "多分", "たぶん", "かも", "後ほど", "折り返し", "생각해볼", "생각해보", "모르겠", "확인해", "상의", "ขอคิดดู", "ไม่แน่ใจ", "ยังไม่รู้",
];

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
/// A clause that begins with it says no.
const NO_FIRST_GLUED: &[&str] = &["いや", "いえ", "不", "唔"];

/// What has a no in it and is none: taken out first.
const NO_NO: &[&str] = &["no sábado", "no domingo", "no dia", "no horário", "no mesmo", "no próximo", "no fim", "no nosso", "no meu", "no período", "no início", "안 바빠요", "안 바빠"];
const NO_NO_GLUED: &[&str] = &[
    "不好意思", "不客氣", "不用客氣", "不用謝", "不錯", "不過", "不然", "幫忙", "不忙", "有沒有空", "有沒有時間", "沒有事", "有事再", "有事情再", "有事打", "沒有約", "有約好", "不會", "不要緊", "不介意", "不用擔心", "唔該", "唔緊要", "お忙し", "忙しくな", "予定が空い", "ご無理",
];

/// "Yes, but …": what comes after it is a condition.
const BUT: &[&str] = &["but", "although", "except", "however", "pero", "aunque", "mais", "sauf", "aber", "allerdings", "nur", "mas", "porém", "근데", "그런데", "하지만", "но", "ma", "nhưng", "tapi", "ama", "لكن", "लेकिन"];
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
const ASKS_END: &[&str] = &["嗎", "呢", "ですか", "ますか", "でしょうか", "ませんか", "까", "까요", "나요"];
const ASKS_GLUED: &[&str] = &["好不好", "可不可以", "行不行", "對不對", "是不是", "能不能", "要不要", "方不方便", "會不會", "有沒有"];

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
    parting: Lists,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| Words {
    yes: Lists::of(YES, &[]),
    first: Lists::of(YES_FIRST, &[]),
    with_no: Lists::of(YES_WITH_NO, YES_WITH_NO_GLUED),
    short: Lists::of(YES_SHORT, &[]),
    thai: Lists::of(&[], YES_THAI),
    no_thai: Lists::of(&[], NO_YES_THAI),
    no_yes: Lists::of(NO_YES, &[]),
    later: Lists::of(LATER, LATER_GLUED),
    no: Lists::of(NO, NO_GLUED),
    no_no: Lists::of(NO_NO, NO_NO_GLUED),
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
    parting: Lists::of(PARTING, PARTING_GLUED),
});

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
}

impl Clause {
    fn new(text: &str, at: NaiveDateTime) -> Self {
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
        Self { text: text.to_string(), spaced, compact, pieces, tokens }
    }

    fn says_no(&self) -> bool {
        let w = &*WORDS;
        let (spaced, compact) = w.with_no.cut(&self.spaced, &self.compact);
        let (spaced, compact) = w.no_no.cut(&spaced, &compact);
        let first = self.pieces.is_some() && compact.split(' ').next().is_some_and(|c| begins(c, &w.no_first).is_some());
        first || w.no.is_in(&spaced, &compact)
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
        let from = format!(" {} ", list.join(" "));
        let first = w.first.words.iter().any(|y| from.starts_with(y.as_str())) && !YOUR.iter().any(|y| from.trim_start().starts_with(y));
        if first || w.yes.is_in(&spaced, "") || self.says_si() {
            return true;
        }
        let of_the_time = |t: &&str| self.tokens.iter().all(|k| k != t);
        let light = |t: &str| w.light.contains(t) || of_the_time(&t);
        let rest: Vec<&str> = list.iter().copied().filter(|t| !light(t) || w.yes_light.contains(*t)).collect();
        if !rest.is_empty() && rest.iter().all(|t| w.yes_light.contains(*t)) && rest.iter().any(|t| !w.light.contains(*t)) {
            return true;
        }
        let words = self.tokens.iter().filter(|t| !w.light.contains(*t)).count();
        let (_, thai) = w.no_thai.cut("", &self.compact);
        (words <= SHORT_WORDS && w.short.is_in(&spaced, "")) || w.thai.is_in("", &thai)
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

fn sentences(text: &str, at: NaiveDateTime) -> Vec<Sentence<'_>> {
    text.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；'])
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .map(|s| {
            let compact = fold_compact(s);
            let asks = s.trim_end().ends_with(['?', '？', '؟']) || WORDS.asks_end.iter().any(|w| compact.ends_with(w.as_str())) || WORDS.asks.iter().any(|w| compact.contains(w.as_str()));
            let clauses = s.split([',', '，', '、', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).map(|c| Clause::new(c, at)).collect();
            Sentence { text: s, asks, clauses }
        })
        .collect()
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
            // Asking for another time takes a yes back.
            if wants_move(s.text) || names_other(s.text) || s.clauses.iter().any(Clause::says_no) {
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
pub fn agrees(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime], only: bool) -> bool {
    for turn in turns.iter().rev() {
        if WORDS.later.is_in(&fold_spaced(turn), &fold_compact(turn)) {
            return false;
        }
        match stand(&sentences(turn, at), at, others) {
            (Stand::Yes { named }, another) => return named || (only && !another),
            (Stand::No, _) => return false,
            // Another time, and nothing on this one.
            (Stand::Open, true) => return false,
            (Stand::Open, false) => {}
        }
    }
    false
}

/// They have taken back a yes to `at` in `turns`, put it off, or gone on to
/// another time.
pub fn takes_back(turns: &[&str], at: NaiveDateTime, others: &[NaiveDateTime]) -> bool {
    turns.iter().any(|turn| {
        let (now, another) = stand(&sentences(turn, at), at, others);
        WORDS.later.is_in(&fold_spaced(turn), &fold_compact(turn)) || now == Stand::No || (another && now != Stand::Yes { named: true })
    })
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

    fn yes(text: &str) -> bool {
        agrees(&[text], at(7, 10), &[], true)
    }

    fn all(want: bool, texts: &[&str]) {
        let wrong: Vec<&&str> = texts.iter().filter(|t| yes(t) != want).collect();
        assert!(wrong.is_empty(), "not {want}: {wrong:#?}");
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
