// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner's own words to an offer have beside a yes: 「好，改星期一」 and "Yes, fifty at
//! most" are a yes to something else than what was offered. The offer's card says what it
//! was, so what stands on it may be said back; a day, a time, a number, a limit or a word for
//! changing that is not on it is another offer, and the other side has to hear of it.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};

use super::universal::{day_or_count, has_words, is_offer_card, money_mentions, numbers_in, MILLI};
use crate::agreed::{agreed_alone, but_no_change, named_beside_a_yes, names_hour_there, refuses, reply_to_offer, takes_hour, undecided_parts, OfferReply};
use crate::appointments::said_day;
use crate::locale::notify_lang;

/// Another one is wanted, or this one moved.
const CHANGES: &[&str] = &[
    "改", "換", "换", "更改", "調整", "调整", "提早", "提前", "延後", "延后", "早一點", "早一点", "晚一點", "晚一点", "早點", "晚點", "便宜一點", "便宜一点", "便宜點", "便宜点", "少一點", "少一点", "多一點", "多一点", "変更", "変え", "かえて", "ずらし", "もっと", "바꿔", "바꾸", "변경", "대신", "말고", "옮겨", "더 싸게", "더 일찍", "더 늦게",
    "change", "make it", "make that", "move it", "switch", "instead", "rather", "reschedule", "earlier", "a bit later", "a little later", "cheaper", "cambia", "cambie", "cambiar", "cámbialo", "cámbiala", "que sea", "que sean", "en vez de", "en lugar de", "más temprano", "más tarde", "más barato",
    "change", "changez", "changer", "plutôt", "à la place", "déplacez", "déplacer", "décaler", "décalez", "plus tôt", "plus tard", "moins cher", "lieber", "stattdessen", "ändern", "ändere", "ändert", "verschieben", "verschiebe", "verschiebt", "früher", "später", "günstiger", "billiger",
    "muda", "mude", "mudar", "troca", "troque", "trocar", "em vez de", "mais cedo", "mais tarde", "mais barato", "เปลี่ยน", "เลื่อน", "ย้าย", "แทน", "ถูกกว่า", "غير", "غيّر", "غيره", "غيرها", "بدل", "بدلا", "بدلاً", "تغيير", "أبكر", "أرخص", "đổi", "dời", "chuyển", "thay", "sớm hơn", "muộn hơn", "rẻ hơn",
    "перенеси", "перенесите", "перенести", "измени", "измените", "поменяй", "поменяйте", "вместо", "лучше", "пораньше", "попозже", "дешевле", "краще", "замість", "zmień", "zamiast", "invece", "piuttosto", "liever", "ganti", "ubah", "değiştir", "yerine",
    // Talked down.
    "講價", "讲价", "殺價", "杀价", "砍價", "砍价", "議價", "议价", "値切", "値引", "値下げ", "安くして", "交渉", "흥정", "협상", "깎아", "negotiate", "haggle", "regatea", "negocia", "negocie", "négocie", "négociez", "verhandle", "verhandeln", "ต่อราคา", "ต่อรอง", "فاوض", "فاوضهم", "mặc cả", "thương lượng", "поторгуйся", "поторгуйтесь", "pazarlık",
];
/// No more than so much.
const LIMITS: &[&str] = &[
    "上限", "最多", "至多", "頂多", "顶多", "以內", "以内", "以下", "不超過", "不超过", "不要超過", "不要超过", "別超過", "最大", "最高", "이하", "최대", "이내", "ไม่เกิน", "สูงสุด", "at most", "at the most", "max", "maximum", "no more than", "not more than", "or less", "tops", "limit", "como mucho", "como máximo", "máximo", "no más de", "límite",
    "au plus", "au maximum", "pas plus de", "limite", "höchstens", "maximal", "nicht mehr als", "no máximo", "não mais de", "على الأكثر", "كحد أقصى", "بحد أقصى", "لا أكثر من", "tối đa", "không quá", "не больше", "не более", "максимум", "не дороже", "щонайбільше", "maksimal", "maksymalnie", "paling banyak", "en fazla", "al massimo", "massimo", "hooguit",
];
/// More words for "no more than so much", for [`price_stands`] alone: beside the price of the
/// card they keep it, where [LIMITS] in an answer is something the card did not say.
const UP_TO: &[&str] = &[
    "上濟", "上加", "袂使超過", "毋通超過", "唔好超過", "唔可以超過", "最多係", "まで", "以内で", "까지", "up to", "not over", "not above", "hasta", "tope", "jusqu'à", "bis zu", "bis", "até", "fino a", "tot", "до", "nie więcej niż", "najwyżej", "iki", "ne daugiau", "daugiausia", "līdz", "ne vairāk", "kuni", "enintään", "korkeintaan", "högst", "højst", "høyst", "maks",
    "nejvýše", "maximálně", "najviac", "legfeljebb", "cel mult", "maxim", "най-много", "највише", "najviše", "το πολύ", "μέχρι", "en çok", "azami", "לכל היותר", "מקסימום", "עד", "حداکثر", "تا", "لحد", "لغاية", "زیادہ سے زیادہ", "ज़्यादा से ज़्यादा", "ज्यादा से ज्यादा", "अधिकतम", "तक", "ਵੱਧ ਤੋਂ ਵੱਧ", "ਤੱਕ", "সর্বোচ্চ", "পর্যন্ত",
    "அதிகபட்சம்", "వరకు", "గరిష్టంగా", "hindi hihigit", "hanggang", "tidak lebih", "paling mahal", "sampai", "hingga", "isizidi", "mpaka",
];
/// The price is not taken as it is: too much, or to be brought down. Any one of these in an
/// answer and its price stands with nobody. A help only: what is in no list is no yes either
/// ([`price_stands`]).
const TOO_MUCH: &[&str] = &[
    "太貴", "太贵", "好貴", "好贵", "很貴", "很贵", "貴了", "贵了", "有點貴", "有点贵", "傷貴", "傷濟", "太濟", "咁貴", "貴得滯", "太多", "便宜", "折扣", "打折", "算少", "高い", "高すぎ", "高過ぎ", "安く", "割引", "まけて", "비싸", "비쌉", "할인", "깎아", "แพง", "ลด", "too much", "too expensive", "expensive", "pricey", "too high", "overpriced", "steep", "cheaper", "discount", "lower",
    "less than", "demasiado", "caro", "cara", "muy alto", "más barato", "rebaja", "descuento", "trop cher", "trop chère", "trop", "cher", "chère", "moins cher", "réduction", "remise", "zu teuer", "teuer", "zu viel", "zu hoch", "günstiger", "billiger", "rabatt", "muito caro", "caro demais", "mais barato", "desconto", "troppo", "costoso", "sconto",
    "дорого", "слишком", "дешевле", "скидк", "задорого", "занадто", "знижк", "غالي", "غالية", "غال", "كثير", "خصم", "تخفيض", "أرخص", "đắt", "mắc", "rẻ hơn", "giảm giá", "mahal", "kemahalan", "diskon", "murah", "pahalı", "indirim", "za drogo", "drogo", "taniej", "te duur", "duur", "korting", "för dyrt", "dyrt", "for dyrt", "liian", "kallis",
    "per brangu", "brangu", "pārāk dārgi", "dārgi", "liiga kallis", "příliš", "drahé", "drahý", "túl drága", "drága", "prea scump", "scump", "скъпо", "прескъпо", "preskupo", "skupo", "ακριβό", "ακριβά", "יקר", "گران", "مہنگا", "مہنگی", "महंगा", "महँगा", "महंगी", "ज़्यादा है", "ज्यादा है", "ਮਹਿੰਗਾ", "ਮਹਿੰਗੀ", "ਜ਼ਿਆਦਾ ਹੈ", "দামি", "বেশি দাম", "விலை அதிகம்", "ఎక్కువ", "ghali",
];
/// More than so much, for [`price_stands`]: with one of [NOT_THEN] in the same part it is the
/// most to pay ("not if it is over 520", 「超過五百二十元就不要」).
const OVER: &[&str] = &[
    "超過", "超过", "多過", "多过", "貴過", "贵过", "高過", "高过", "を超え", "超える", "超えた", "より高", "以上なら", "넘으면", "넘는", "넘어", "초과", "เกิน", "more than", "over", "above", "exceeds", "beyond", "higher than", "más de", "pasa de", "supera", "por encima de", "plus de", "dépasse", "au-dessus de", "mehr als", "über", "mais de", "passar de", "acima de",
    "più di", "oltre", "больше", "дороже", "выше", "більше", "дорожче", "أكثر من", "اكثر من", "فوق", "زاد عن", "hơn", "quá", "trên", "lebih dari", "di atas", "melebihi", "fazla", "üstü", "üzeri", "więcej niż", "powyżej", "meer dan", "boven", "mer än", "över", "mere end", "mer enn", "enemmän kuin", "yli", "daugiau nei", "virš", "vairāk par", "üle", "více než", "viac ako",
    "több mint", "peste", "mai mult de", "повече от", "над", "više od", "preko", "πάνω από", "יותר מ", "מעל", "بیشتر از", "بالاتر از", "سے زیادہ", "से ज़्यादा", "से ज्यादा", "से अधिक", "से ऊपर", "ਤੋਂ ਵੱਧ", "ਤੋਂ ਜ਼ਿਆਦਾ", "ਤੋਂ ਉੱਪਰ", "এর বেশি", "বেশি হলে", "மேல்", "కంటే ఎక్కువ", "higit sa", "lampas", "zaidi ya",
];
/// Then not: beside [OVER].
const NOT_THEN: &[&str] = &[
    "不要", "不用", "不訂", "不订", "不買", "不买", "算了", "不行", "免了", "唔要", "唔使", "唔好", "毋免", "莫愛", "袂使", "いりません", "いらない", "要りません", "要らない", "やめ", "結構です", "キャンセル", "안 해", "안 해요", "안해", "안해요", "안 돼", "안 돼요", "안돼", "안돼요", "말고", "됐어", "취소", "필요 없", "ไม่เอา", "ไม่ต้อง", "ยกเลิก", "no", "not", "don't", "do not", "forget it", "cancel", "skip it", "leave it",
    "olvídalo", "cancela", "cancele", "non", "pas", "annule", "annulez", "laisse tomber", "laissez tomber", "nein", "nicht", "kein", "keine", "lass es", "não", "nao", "esquece", "niente", "lascia stare", "нет", "не", "не надо", "отмена", "ні", "لا", "مش", "ما بدي", "ألغ", "الغ", "không", "khỏi", "thôi", "tidak", "jangan", "batal", "hayır", "olmaz", "istemiyorum", "iptal", "nie", "nee", "niet", "geen",
    "nej", "inte", "ikke", "ei", "älä", "ne", "nereikia", "nē", "nevajag", "ära", "nem", "nu", "няма", "όχι", "μην", "לא", "نه", "نمی‌خواهم", "نہیں", "مت", "नहीं", "मत", "ਨਹੀਂ", "ਨਾ", "না", "வேண்டாம்", "వద్దు", "huwag", "hindi", "hapana", "usi", "sitaki",
];
/// One, and no more.
const ONLY_ONE: &[&str] = &[
    "하나만", "한 개만", "한개만", "한 명만", "一つだけ", "ひとつだけ", "一個だけ", "only one", "just one", "one only", "solo uno", "solo una", "sólo uno", "sólo una", "seulement un", "seulement une", "un seul", "une seule", "nur ein", "nur eine", "nur einen", "nur eins", "só um", "só uma", "apenas um", "apenas uma", "อันเดียว", "ที่เดียว", "واحد فقط", "واحدة فقط", "chỉ một", "только один", "только одну",
];
/// Something the other side is to be asked, or to be talked into.
const ASKS: &[&str] = &[
    "問", "问", "試試", "试试", "試著", "试着", "講價", "讲价", "殺價", "杀价", "砍價", "砍价", "談談", "谈谈", "談一下", "能不能", "可不可以", "可否", "能否", "看看有沒有", "看能", "聞いて", "きいて", "訊いて", "尋ねて", "確認して", "交渉", "相談して", "頼んで", "試して", "물어", "여쭤", "확인해", "흥정", "협상", "깎아",
    "ask", "see if", "find out", "check if", "check whether", "try", "negotiate", "haggle", "pregunta", "pregunte", "pregúntales", "pregúntale", "a ver si", "mira si", "intenta", "intente", "negocia", "negocie", "regatea", "demande", "demandez", "demande-leur", "demandez-leur", "essaie", "essayez", "négocie", "négociez", "vois si", "voyez si",
    "frag", "frage", "fragen", "versuch", "versuche", "versuchen", "verhandle", "verhandeln", "schau ob", "schau mal ob", "pergunta", "pergunte", "tenta", "tente", "negocia", "vê se", "vê lá se", "veja se", "ถาม", "ลองถาม", "ต่อราคา", "ต่อรอง", "اسأل", "اسألي", "اسألهم", "حاول", "حاولي", "فاوض", "شوف إذا", "hỏi", "thử", "mặc cả", "thương lượng", "trả giá",
    "спроси", "спросите", "узнай", "узнайте", "попробуй", "попробуйте", "поторгуйся", "запитай", "спитай", "zapytaj", "spróbuj", "chiedi", "chieda", "prova a", "vraag", "probeer", "tanya", "tanyakan", "coba", "sorun", "pazarlık", "पूछ",
];
/// With one of [ASKS] in it, and no question.
const NO_QUESTION: &[&str] = &["問題", "问题", "問診", "问诊", "訪問", "访问", "問過", "问过"];
/// The longer first.
const COURTESY: &[&str] = &[
    "麻煩你們", "麻烦你们", "麻煩你", "麻煩您", "麻烦你", "麻烦您", "麻煩", "麻烦", "拜託你", "拜託您", "拜托你", "拜托您", "拜託", "拜托", "謝謝你", "謝謝", "谢谢", "お願いいたします", "お願い致します", "お願いします", "お願い", "よろしく", "頼みます", "頼む", "ありがとうございます", "ありがとう", "부탁드립니다", "부탁드려요", "부탁합니다", "부탁해요", "부탁해", "감사합니다", "please", "thank you", "thanks",
    "por favor", "gracias", "s'il vous plaît", "s'il te plaît", "merci", "bitte", "danke", "obrigado", "obrigada", "รบกวนด้วย", "ขอบคุณ", "من فضلك", "لو سمحت", "شكرا", "làm ơn", "cảm ơn", "пожалуйста", "спасибо", "будь ласка", "per favore", "grazie", "alstublieft", "alsjeblieft", "graag", "proszę", "tolong", "lütfen",
];
/// See you then: no day of the offer's.
pub(super) const GOODBYES: &[&str] = &["見", "见", "see you", "bis morgen", "hasta mañana", "nos vemos", "à demain", "até amanhã", "また", "봬", "뵙", "เจอกัน", "نراك", "أراك", "hẹn gặp", "до завтра"];

const MORNING: &[&str] = &["早上", "上午", "清晨", "一早", "午前", "오전", "아침", "ตอนเช้า", "in the morning", "morning", "por la mañana", "de la mañana", "le matin", "du matin", "morgens", "vormittag", "vormittags", "de manhã", "da manhã", "صباحا", "صباحًا", "الصباح", "buổi sáng", "sáng", "утром", "утра"];
const LATER_IN_THE_DAY: &[&str] = &["下午", "晚上", "傍晚", "午後", "夕方", "夜に", "오후", "저녁", "ตอนบ่าย", "ตอนเย็น", "afternoon", "in the evening", "evening", "at night", "por la tarde", "de la tarde", "por la noche", "de la noche", "l'après-midi", "le soir", "du soir", "nachmittag", "nachmittags", "abends", "à tarde", "da tarde", "à noite", "da noite", "مساء", "مساءً", "المساء", "buổi chiều", "buổi tối", "вечером", "вечера"];
const GREETINGS: &[&str] = &["good morning", "good afternoon", "good evening", "早上好", "上午好", "下午好", "晚上好"];
/// An hour is said beside one of these.
const OF_THE_CLOCK: &[&str] = &["點", "点", "時", "时", "시", "โมง", "ทุ่ม", "o'clock", "uhr", "am", "pm", "a las", "a la", "heures", "heure", "h", "às", "giờ", "الساعة", "час", "часа", "часов", "half", "y media", "et demie", "halb"];

/// Years of age after a number.
const AGES: &[&str] = &["歲", "岁", "歳", "세", "살", "years old", "year old", "años", "anys", "ans", "jahre alt", "anos", "anni", "лет", "года", "років", "سنة", "سنوات", "ปี", "ขวบ", "tuổi", "tahun", "yaşında", "lat"];
/// Of two ages in one breath with no word for years.
const A_CHILD: i128 = 17 * MILLI;
/// Between two numbers of one kind ("sind 7 und 11").
const AND: &[&str] = &["und", "and", "y", "et", "e", "和", "跟", "と", "와", "과", "и", "та", "و", "และ", "và", "en", "i", "dan", "ve"];
/// They say when they will be there.
const ARRIVES: &[&str] = &[
    "arrive", "arriving", "i'll be there", "we'll be there", "check in", "llego", "llegamos", "llegaré", "llegaremos", "j'arrive", "arrivons", "arriverai", "arriverons", "komme", "kommen", "ankunft", "chego", "chegamos", "chegaremos", "arrivo", "arriviamo", "arriverò", "arriveremo",
    "抵達", "抵达", "到達", "到达", "入住", "點到", "点到", "着きます", "到着", "伺います", "도착", "갈게요", "приеду", "приедем", "буду", "будем", "приїду", "приїдемо", "tôi đến", "sẽ đến", "đến lúc", "ถึง", "سأصل", "سنصل", "أصل", "نصل", "arribo", "arribem", "arribarem", "przyjadę", "przyjedziemy", "aankomen", "aankomst",
];
/// Beside [OF_THE_CLOCK], before the hour.
const BEFORE_THE_HOUR: &[&str] = &["alle", "verso le", "a las", "a la", "às", "as", "at", "um", "gegen", "around", "about", "by", "vers", "à", "в", "о", "к", "الساعة", "lúc", "jam", "o", "om", "a les"];

#[cfg(test)]
thread_local! {
    /// The owner's day for the test on this thread.
    pub(super) static OWNER_TODAY: std::cell::Cell<Option<NaiveDate>> = const { std::cell::Cell::new(None) };
}

/// The day where the owner is. What they type themselves ("tomorrow at three is fine")
/// counts from it, also on a call to a place where it is another day: it is their own
/// calendar they read. The card they answer has the date of the place in figures; where their
/// word and that date do not meet (their tomorrow is the day after there), the answer names
/// another day than the card, is no yes to it, and they are asked once more.
fn owner_today() -> NaiveDate {
    #[cfg(test)]
    {
        if let Some(day) = OWNER_TODAY.with(|d| d.get()) {
            return day;
        }
    }
    chrono::Local::now().date_naive()
}

/// What an answer has that is not on the card.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Other {
    /// A word for changing it, a limit, another part of the day.
    pub word: bool,
    pub day: bool,
    pub number: bool,
}

impl Other {
    pub fn any(self) -> bool {
        self.word || self.day || self.number
    }
}

/// The owner's own words to the card of an offer. A yes after a detail ("The children are 7 and
/// 11. That works"), a yes to what the card says (「低消可以」) and a change to what is on it
/// already (「可以換魚排」) are a yes as one at the beginning is; none of them is when anything in
/// the answer is other than on the card.
///
/// With a price on the card a yes is to that: the hour said back alone is none. The price said
/// back is one, and so is the hour where nothing is to be paid.
pub(super) fn reply(answer: &str, card: &str, at: Option<NaiveDateTime>) -> OfferReply {
    let said = without_echoed_change(answer, card);
    let (hours, on) = (han_hours(answer), han_hours(card));
    let prices = prices_on(card);
    let yes = || match prices.is_empty() {
        true => agrees(&said, card, at) || at.is_some_and(|at| takes(&said, at, |p| takes_the_hour(p, at)) && !(only_the_hour(&said, card, at) && pieces(&said).into_iter().any(|p| refuses(&[p], at, &[], Some(notify_lang()))))),
        false => (agrees(&said, card, at) && !at.is_some_and(|at| only_the_hour(&said, card, at))) || takes_the_price(&said, at.unwrap_or_default(), &prices),
    };
    match reply_to_offer(answer, at, Some(notify_lang())) {
        OfferReply::No => OfferReply::No,
        _ if at.is_none() && !on.is_empty() && hours.iter().any(|h| !on.contains(h)) => OfferReply::Neither,
        _ if yes() && !other_terms(&without_details(&said, card, at), card, at).any() => OfferReply::Yes,
        _ => OfferReply::Neither,
    }
}

/// What the card has to be paid, in thousandths; "0.00" is nothing.
pub(super) fn prices_on(card: &str) -> Vec<i128> {
    let bare = card.split(" · ").filter(|s| s.contains('.') && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')));
    bare.map(str::to_string).chain(money_mentions(card)).flat_map(|m| numbers_in(&m)).filter(|n| *n > 0).collect()
}

/// `text` between its stops; a mark inside a number is none.
pub(super) fn pieces(text: &str) -> Vec<&str> {
    let c: Vec<(usize, char)> = text.char_indices().collect();
    let digit = |i: Option<usize>| i.and_then(|i| c.get(i)).is_some_and(|(_, c)| c.is_ascii_digit());
    let mut out = Vec::new();
    let mut from = 0;
    for (i, (at, ch)) in c.iter().enumerate() {
        let stop = matches!(ch, ',' | '，' | '、' | '،' | ';' | '；' | '.' | '。' | '।' | '۔' | '!' | '！' | '\n');
        if stop && !(digit(i.checked_sub(1)) && digit(Some(i + 1))) {
            out.push(&text[from..*at]);
            from = at + ch.len_utf8();
        }
    }
    out.push(&text[from..]);
    out.into_iter().map(str::trim).filter(|p| p.chars().any(char::is_alphanumeric)).collect()
}

/// A part of `said`, no yes and no no as a whole, takes the offer by its price or its hour.
fn takes(said: &str, at: NaiveDateTime, by: impl Fn(&str) -> bool) -> bool {
    !asks_them(said) && !undecided_parts(said, Some(at), Some(notify_lang())).is_empty() && pieces(said).into_iter().any(by)
}

/// `part` without the `prices` in it: "ok with" of "ok with 800", nothing of 「18塊」. None: it
/// has none of them.
fn beside_the_price(part: &str, prices: &[i128]) -> Option<String> {
    let is = |t: &str| numbers_in(t).iter().any(|n| prices.contains(n));
    let mut left = money_mentions(part).iter().filter(|m| is(m)).fold(part.to_lowercase(), |t, m| t.replace(&m.to_lowercase(), " "));
    let numeric = |c: char| c.is_ascii_digit() || "一二兩两三四五六七八九十百千萬万".contains(c);
    let c: Vec<char> = left.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let mut j = i;
        while j < c.len() && (numeric(c[j]) || (j > i && matches!(c[j], '.' | ',') && c.get(j + 1).is_some_and(char::is_ascii_digit))) {
            j += 1;
        }
        let number: String = c[i..j].iter().collect();
        if j > i && !is(&number) {
            out.push_str(&number);
        } else if j > i {
            out.push(' ');
        } else {
            out.push(c[i]);
        }
        i = j.max(i + 1);
    }
    left = out;
    let worded = number_words(&left);
    if !worded.is_empty() && worded.iter().all(|n| prices.contains(&(i128::from(*n) * MILLI))) {
        left = left.split_whitespace().filter(|w| number_words(w).is_empty()).collect::<Vec<_>>().join(" ");
    }
    let left = left.split_whitespace().collect::<Vec<_>>().join(" ");
    (left != part.to_lowercase()).then_some(left)
}

/// `part` says the hour of `at` back, its day named or not ("the day after tomorrow at ten is
/// fine"), or begins with a yes and names it.
fn takes_the_hour(part: &str, at: NaiveDateTime) -> bool {
    let lang = Some(notify_lang());
    let today = owner_today();
    let of_the_day = |w: &str| said_day::counted(w).into_iter().any(|n| today + chrono::Duration::days(n) == at.date());
    let undated = part.split_whitespace().filter(|w| !of_the_day(w)).collect::<Vec<_>>().join(" ");
    let words: Vec<&str> = part.split_whitespace().collect();
    let begins = || !part.chars().any(is_han) && (1..=words.len().min(3)).any(|n| agreed_alone(&words[..n].join(" "), None, lang));
    takes_hour(part, at, lang) || takes_hour(&undated, at, lang) || (crate::booking::names_time(part, at) && !refuses(&[part], at, &[], lang) && begins())
}

/// `said` takes the offer by one of its `prices`: named with a yes, or by itself where nothing
/// but a yes stands beside it. "Too expensive, 800" does not.
fn takes_the_price(said: &str, at: NaiveDateTime, prices: &[i128]) -> bool {
    let lang = Some(notify_lang());
    let rest: Vec<&str> = pieces(said).into_iter().filter(|p| beside_the_price(p, prices).is_none()).collect();
    // 「退这份就行」
    let ends_on_yes = |p: &str| !refuses(&[p], at, &[], lang) && p.char_indices().any(|(i, c)| (i == 0 || is_han(c) || p[..i].ends_with(' ')) && agreed_alone(&p[i..], None, lang));
    let alone = rest.iter().all(|p| is_courtesy(p)) || rest.iter().any(|p| ends_on_yes(p));
    takes(said, at, |p| beside_the_price(p, prices).is_some_and(|left| (alone && is_courtesy(&left)) || agreed_alone(&left, None, lang)))
}

/// The owner's own `words` to a card leave its `prices` (each with its readings) standing: no
/// word in them is one for too much, and every part that names one of the prices either is a
/// yes by itself, is the price and nothing else beside a yes, or keeps it as the most to pay
/// ("600 at most"). `no`: they begin as a no, and then only the last of these will do.
///
/// "Three is fine, but 600 is too much" has the numbers of the card and is no yes to it. What
/// a part says of the price is told by the lists of yes, of limits and of too much; in a
/// language that is in none of them the price stands with nobody, and the owner is asked
/// once more. That is the safe side: a yes to the price is never read out of its number alone.
pub(super) fn price_stands(words: &str, prices: &[Vec<i128>], at: Option<NaiveDateTime>, no: bool) -> bool {
    let lang = Some(notify_lang());
    let all: Vec<i128> = prices.iter().flatten().copied().collect();
    let low = words.to_lowercase();
    if TOO_MUCH.iter().any(|w| has_words(&low, w)) {
        return false;
    }
    let named = |p: &str| {
        let worded = number_words(&p.to_lowercase()).into_iter().map(|n| i128::from(n) * MILLI);
        numbers_in(p).into_iter().chain(worded).any(|n| all.contains(&n))
    };
    pieces(words).into_iter().filter(|p| named(p)).all(|p| {
        let low = p.to_lowercase();
        // Only with the floor on: "not if it is over 520" keeps 520 as the most to pay.
        let over = || super::consent::on() && OVER.iter().any(|w| has_words(&low, w)) && NOT_THEN.iter().any(|w| has_words(&low, w));
        let at_most = LIMITS.iter().chain(UP_TO).any(|w| has_words(&low, w)) || over();
        let taken = || {
            reply_to_offer(p, at, lang) == OfferReply::Yes
                || beside_the_price(p, &all).is_some_and(|left| !left.chars().any(char::is_alphanumeric) || is_courtesy(&left) || agreed_alone(&left, None, lang))
        };
        at_most || (!no && taken())
    })
}

/// A number that may be money where no word says what it is: more than the days of a month,
/// or not a whole one. A day, an hour or a few people are less ([`day_or_count`] takes a year
/// for one of those too; a year is the price of a night as often).
pub(super) fn may_be_money(n: i128) -> bool {
    n % MILLI != 0 || n > 31 * MILLI
}

/// The numbers in the owner's own `words` that they leave standing when the other side had
/// named them: no word in them is one for too much, and one that may be money
/// ([`may_be_money`]) stands as a price on a card does ([`price_stands`]: a yes, the number
/// and nothing else, or the most to pay). "520 is too much" and "520?" keep nothing; "two
/// o'clock" and "two hours will do" keep their two as they did. Whether the words begin as a
/// no is the caller's to tell.
pub(super) fn numbers_kept(words: &str) -> Vec<i128> {
    let low = words.to_lowercase();
    if words.contains(['?', '？', '؟']) || TOO_MUCH.iter().any(|w| has_words(&low, w)) {
        return Vec::new();
    }
    numbers_in(words).into_iter().filter(|n| !may_be_money(*n) || price_stands(words, &[vec![*n]], None, false)).collect()
}

/// `answer` to `question` keeps something back, whatever yes is in it: a no, a "but", a doubt,
/// something to ask first, a limit or a change that was not in the question.
fn holds_back(question: &str, answer: &str) -> bool {
    let lang = Some(notify_lang());
    let (low, asked) = (but_no_change(answer), question.to_lowercase());
    answer.contains(['?', '？', '؟'])
        || asks_them(answer)
        || CHANGES.iter().chain(LIMITS).any(|w| has_words(&low, w) && !has_words(&asked, w))
        || match reply_to_offer(answer, None, lang) {
            OfferReply::Yes => false,
            OfferReply::No => true,
            OfferReply::Neither => undecided_parts(answer, None, lang).is_empty(),
        }
}

/// The amounts `answer` says yes to by name ("ok with 800"), whatever it was asked: in
/// thousandths. None when it keeps something back, or names other money too.
pub(super) fn yes_to_amounts(answer: &str) -> Vec<i128> {
    if holds_back("", answer) {
        return Vec::new();
    }
    let yes = |p: &str, n: &i128| beside_the_price(p, &[*n]).is_some_and(|left| agreed_alone(&left, None, Some(notify_lang())));
    let agreed: Vec<i128> = pieces(answer).into_iter().flat_map(|p| {
        let named = numbers_in(p).into_iter().chain(number_words(&p.to_lowercase()).into_iter().map(|n| i128::from(n) * MILLI));
        named.filter(|n| *n > 2 * MILLI && yes(p, n)).collect::<Vec<_>>()
    }).collect();
    let other = money_mentions(answer).iter().any(|m| !numbers_in(m).iter().any(|n| agreed.contains(n)));
    if other { Vec::new() } else { agreed }
}

/// The money `text`, a question to the owner or a choice of theirs, is about. An hour, a day
/// or a number of people is none.
fn money_in(text: &str) -> Vec<i128> {
    let named = [prices_on(text), super::unagreed::amounts_named(text, &[])].concat();
    if !named.is_empty() {
        return named;
    }
    let c: Vec<char> = text.chars().collect();
    let of_clock = |i: usize| {
        let from = c[..i].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |n| n + 1);
        let to = c[i..].iter().position(|c| !c.is_ascii_digit()).map_or(c.len(), |n| i + n);
        let colon = |j: Option<usize>| j.and_then(|j| c.get(j)).is_some_and(|c| matches!(c, ':' | '：'));
        c[i].is_ascii_digit() && (colon(from.checked_sub(1)) || colon(Some(to)))
    };
    let rest: String = (0..c.len()).map(|i| if of_clock(i) { ' ' } else { c[i] }).collect();
    let worded = number_words(&rest.to_lowercase()).into_iter().map(|n| i128::from(n) * MILLI);
    numbers_in(&rest).into_iter().chain(worded).filter(|n| !day_or_count(*n)).collect()
}

/// The amounts, in thousandths, the owner's `answer` to `question` agrees to: those in the
/// choice they took, in the question they said yes to, or named with a yes. `beside`: what the
/// other side had named and the question did not ask: only naming it is a yes to that. The one
/// reading of it, for the call and for its result.
pub(super) fn amounts_agreed(question: &str, options: &[String], beside: &[String], answer: &str) -> Vec<i128> {
    let lang = Some(notify_lang());
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    let no = reply_to_offer(answer, None, lang) == OfferReply::No;
    let held = holds_back(question, answer);
    let taken = match options.iter().position(|o| same(o, answer)) {
        // "Do not take the 80", beside "Take the 80"; 「不加湯，九百元」 is a choice like another.
        Some(i) if no && (is_offer_card(options) || options.iter().enumerate().any(|(j, o)| j != i && numbers_in(o) == numbers_in(&options[i]))) => Vec::new(),
        Some(1) if is_offer_card(options) => return Vec::new(),
        Some(i) => money_in(&options[i]),
        // Both choices of a card have all of the offer in them: "17:00" picks neither.
        None if held || is_offer_card(options) => Vec::new(),
        None => super::as_said::choices_taken(options, answer).iter().flat_map(|o| money_in(o)).collect(),
    };
    if !taken.is_empty() || no {
        return taken;
    }
    let mut out = yes_to_amounts(answer);
    let asked = money_in(question);
    // 「接受兩盒九百元優惠」
    let again = || !held && super::as_asked::takes_it_up(answer) && numbers_in(answer).iter().any(|n| asked.contains(n));
    // Which of two prices a bare yes is to nobody can tell.
    let several = !is_offer_card(options) && options.iter().filter(|o| !money_in(o).is_empty()).count() > 1;
    if !several && (reply(answer, question, None) == OfferReply::Yes || again()) {
        out.extend(asked);
    }
    let beside: Vec<i128> = beside.iter().flat_map(|m| numbers_in(m)).collect();
    if !held && !beside.is_empty() && takes_the_price(answer, NaiveDateTime::default(), &beside) {
        out.extend(numbers_in(answer).into_iter().filter(|n| beside.contains(n)));
    }
    out
}

/// `said` names the hour of `at`.
pub(super) fn names_the_hour(said: &str, at: NaiveDateTime) -> bool {
    pieces(said).into_iter().any(|p| takes_the_hour(p, at))
}

/// The yes in `said` is the hour of `at` said back, with no word for yes.
fn only_the_hour(said: &str, card: &str, at: NaiveDateTime) -> bool {
    let lang = Some(notify_lang());
    let yes = |part: &str| {
        let ends: Vec<usize> = match part.chars().any(is_han) {
            true => part.char_indices().map(|(i, _)| i).collect(),
            false => part.match_indices(' ').map(|(i, _)| i + 1).collect(),
        };
        std::iter::once(0).chain(ends).any(|i| agreed_alone(part[i..].trim(), None, lang) || agreed_alone(part[..i].trim(), None, lang))
    };
    names_the_hour(said, at) && !agrees(said, card, None) && !pieces(said).into_iter().any(yes)
}

/// The owner takes another hour than that of `at`, which the other side offered beside it on
/// the same day ("nine or ten").
pub(super) fn other_hour_taken(answer: &str, at: NaiveDateTime, theirs: &[String], there: Option<NaiveDate>) -> Option<NaiveDateTime> {
    // Their "tomorrow" counts from the day it is where they are.
    let there = there.unwrap_or_else(owner_today);
    let lang = Some(notify_lang());
    if answer.contains(['?', '？', '؟']) || asks_them(answer) || reply_to_offer(answer, None, lang) == OfferReply::No {
        return None;
    }
    let names = |text: &str, t: NaiveDateTime| crate::booking::names_time(text, t) || names_hour_there(text, t);
    let far = |t: &NaiveDateTime| (*t - at).num_minutes().abs();
    theirs.iter().rev().flat_map(|t| super::sentences(t)).filter(|s| names(s, at)).find_map(|s| {
        let mut all = vec![at];
        for t in (0..96).filter_map(|n| at.date().and_hms_opt(n / 4, n % 4 * 15, 0)).filter(|t| t.hour() % 12 != at.hour() % 12 || t.minute() != at.minute()) {
            // Nine or ten in the morning, not ten at night.
            let twin = at.date().and_hms_opt((t.hour() + 12) % 24, t.minute(), 0);
            if twin.is_some_and(|w| far(&w) > far(&t)) && names(s, t) {
                all.push(t);
            }
        }
        if crate::booking::names_beyond_on(s, &all, there) {
            return None;
        }
        let taken: Vec<NaiveDateTime> = all[1..].iter().copied().filter(|t| pieces(answer).into_iter().any(|p| takes_hour(p, *t, lang))).collect();
        match taken[..] {
            [t] if !names_the_hour(answer, at) => Some(t),
            _ => None,
        }
    })
}

/// There is a yes in `said`, whatever else it names.
fn agrees(said: &str, card: &str, at: Option<NaiveDateTime>) -> bool {
    let lang = Some(notify_lang());
    if reply_to_offer(said, at, lang) == OfferReply::Yes {
        return true;
    }
    // "Have them throw in breakfast, please": that is what the please is for.
    let alone = |part: &str| !is_courtesy(part) && agreed_alone(part, at, lang);
    undecided_parts(said, at, lang).into_iter().any(|part| alone(part) || {
        let part = part.split_once(' ').filter(|(w, _)| AND.contains(&w.to_lowercase().as_str())).map_or(part, |(_, rest)| rest);
        let rest = without_the_cards(part, card);
        rest != part && alone(rest.trim())
    })
}

/// `part` is a "please" and no more.
fn is_courtesy(part: &str) -> bool {
    let rest = COURTESY.iter().fold(part.to_lowercase().replace('\u{2019}', "'"), |t, w| t.replace(w, " "));
    rest.chars().all(|c| !c.is_alphanumeric() || "了喔哦啊啦囉吧呢ねよ".contains(c))
}

/// The owner sends the AI to ask, to try or to haggle.
pub(super) fn asks_them(answer: &str) -> bool {
    let low = NO_QUESTION.iter().fold(answer.to_lowercase(), |t, w| t.replace(w, " "));
    ASKS.iter().any(|w| has_words(&low, w))
}

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF)
}

/// `part` without the words that are on the `card`, small ones aside; in Chinese and Japanese
/// what it begins with.
fn without_the_cards(part: &str, card: &str) -> String {
    let card = card.to_lowercase();
    if part.chars().any(is_han) {
        let ends: Vec<usize> = part.char_indices().map(|(i, c)| i + c.len_utf8()).skip(1).collect();
        return ends.into_iter().rev().find(|i| card.contains(&part[..*i].to_lowercase())).map_or(part, |i| &part[i..]).to_string();
    }
    // "l'acompte" of a card with "acompte".
    let bare = |w: &str| w.rsplit(['\'', '\u{2019}']).next().unwrap_or(w).to_string();
    part.split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphanumeric()).count() < 3 || !(has_words(&card, w) || has_words(&card, &bare(w)))).collect::<Vec<_>>().join(" ")
}

/// `answer` without a change to what the card says already: 「換魚排」 where it has 「炸魚便當」 and
/// 「排骨」, "make it Wednesday" where it is on one. Nothing is changed by that.
fn without_echoed_change(answer: &str, card: &str) -> String {
    let low = card.to_lowercase();
    let ends = |c: char| matches!(c, ',' | '，' | '、' | '،' | '.' | '。' | '!' | '！' | ';' | '；' | '\n');
    let mut out = String::new();
    for part in answer.split_inclusive(ends) {
        let Some((at, word)) = ["換成", "换成", "改成", "改為", "改为", "換", "换"].iter().find_map(|w| part.find(w).map(|i| (i, *w))) else {
            out.push_str(part);
            continue;
        };
        let to = part[at + word.len()..].trim_end_matches(|c: char| ends(c) || "的吧啊喔哦好了".contains(c)).trim();
        let numeric = |c: char| c.is_numeric() || "一二兩两三四五六七八九十百千半點点早晚".contains(c);
        // 「無雞腿」 is on the card because there is none.
        let had = !["無", "无", "沒", "没", "沒有", "没有", "缺"].iter().any(|none| low.contains(&format!("{none}{to}")));
        let echoed = had && to.chars().count() > 1 && to.chars().all(|c| is_han(c) && !numeric(c) && low.contains(c));
        if echoed {
            let end = part.rfind(to).map_or(part.len(), |i| i + to.len());
            out.push_str(&part[..at]);
            out.push_str(&part[end..]);
        } else {
            out.push_str(part);
        }
    }
    out
}

/// `said` without numbers that are no term of an offer: a long one far beyond any on the card (a
/// part's, a member's), an age, two children's where the offer has neither ("7 and 11"), and
/// when they arrive where the offer has no time of day.
fn without_details(said: &str, card: &str, at: Option<NaiveDateTime>) -> String {
    let on = numbers_on(card, at);
    let biggest = on.iter().copied().max().unwrap_or(0).max(MILLI);
    let low_card = card.to_lowercase();
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let chars: Vec<char> = said.chars().collect();
    let low: Vec<char> = chars.iter().map(|c| lower(*c)).collect();
    let timed = at.is_some() || clock_hours(card).next().is_some() || hour_said(&low_card);
    // Where each number stands.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        match spans.last_mut() {
            Some((_, end)) if *end == i && (c.is_ascii_digit() || (*c == ':' && chars.get(i + 1).is_some_and(char::is_ascii_digit))) => *end = i + 1,
            _ if c.is_ascii_digit() => spans.push((i, i + 1)),
            _ => {}
        }
    }
    let text = |from: usize, to: usize| low[from..to].iter().collect::<String>();
    let after = |i: usize| text(i, low.len()).trim_start().to_string();
    let before = |i: usize| text(0, i).trim_end().to_string();
    let edge = |rest: &str| !rest.chars().next().is_some_and(|c| c.is_alphabetic() && !is_han(c));
    let begins = |t: &str, w: &str| t.strip_prefix(w).is_some_and(|rest| edge(rest) || w.chars().any(|c| !c.is_ascii()));
    let of_a_child = |s: &(usize, usize)| numbers_in(&text(s.0, s.1)).iter().all(|n| !on.contains(n) && *n <= A_CHILD);
    // The words right before a number.
    let led_by = |i: usize, w: &str| {
        let said = before(i);
        let words: Vec<&str> = said.split_whitespace().collect();
        has_words(&words[words.len().saturating_sub(2)..].join(" "), w)
    };
    let mut gone = vec![false; spans.len()];
    for (i, s) in spans.iter().enumerate() {
        let number = text(s.0, s.1);
        let digits = number.chars().filter(char::is_ascii_digit).count();
        let long = digits >= 5 && number.parse::<i128>().is_ok_and(|n| n * MILLI > biggest * 20);
        let money = after(s.1).starts_with(['元', '円', '원', '€', '$', '塊', '块']) || before(s.0).ends_with(['$', '€', '¥', '£']);
        let aged = AGES.iter().any(|w| begins(&after(s.1), w) && !has_words(&low_card, w));
        gone[i] |= (long && !money) || aged;
        if let Some(next) = spans.get(i + 1) {
            let between = text(s.1, next.0);
            let last = !after(next.1).chars().next().is_some_and(|c| c.is_alphanumeric()) || AGES.iter().any(|w| begins(&after(next.1), w));
            if AND.contains(&between.trim()) && last && !money && of_a_child(s) && of_a_child(next) && !hour_said(said_part(said, s.0).to_lowercase().as_str()) {
                gone[i] = true;
                gone[i + 1] = true;
            }
        }
        let part = said_part(said, s.0).to_lowercase();
        let of_clock = number.contains(':') || OF_THE_CLOCK.iter().any(|w| begins(&after(s.1), w)) || BEFORE_THE_HOUR.iter().any(|w| led_by(s.0, w));
        let an_hour = number.split(':').next().and_then(|h| h.parse::<u32>().ok()).is_some_and(|h| h < 25);
        gone[i] |= !timed && !money && an_hour && of_clock && ARRIVES.iter().any(|w| has_words(&part, w));
    }
    let mut left: Vec<char> = Vec::new();
    for (i, c) in low.iter().enumerate() {
        if !spans.iter().zip(&gone).any(|(s, gone)| *gone && (s.0..s.1).contains(&i)) {
            left.push(*c);
        }
    }
    let left = without_time_ago(&left.into_iter().collect::<String>());
    if timed {
        return left;
    }
    left.split_inclusive([',', '，', '.', '。', '、', '\n']).map(|part| if ARRIVES.iter().any(|w| has_words(part, w)) { without_the_hour(part) } else { part.to_string() }).collect()
}

/// How one language says how long ago something was: `before` the number or `after` the unit,
/// one of the two. `unless`: with one of these in the same clause it may well be a deadline
/// ("cancel two days before"), which is a term.
struct Ago {
    before: &'static [&'static str],
    units: &'static [&'static str],
    after: &'static [&'static str],
    unless: &'static [&'static str],
}

const AGO: &[Ago] = &[
    Ago { before: &[], units: &["day", "days", "week", "weeks", "month", "months", "year", "years"], after: &["ago"], unless: &[] },
    Ago { before: &[], units: &["天", "週", "周", "星期", "禮拜", "礼拜", "月", "年"], after: &["前", "以前", "之前"], unless: &["前後", "前后", "取消", "通知", "告知", "聯絡", "联系", "提前", "提早", "事先", "最晚", "最遲", "最迟", "付", "訂金", "定金", "確認", "确认", "須", "需", "要"] },
    Ago { before: &[], units: &["日"], after: &["前から", "前に", "前より", "前です"], unless: &["まで", "キャンセル", "取消", "連絡", "必要", "支払"] },
    Ago { before: &[], units: &["週間"], after: &["前"], unless: &["まで", "キャンセル", "連絡", "必要", "支払"] },
    Ago { before: &[], units: &["일", "주", "주일", "달", "개월", "년"], after: &["전", "전부터요", "전부터", "전에"], unless: &["까지", "취소", "연락", "미리", "해야", "필요"] },
    Ago { before: &["hace"], units: &["día", "días", "semana", "semanas", "mes", "meses", "año", "años"], after: &[], unless: &[" de "] },
    Ago { before: &["il y a"], units: &["jour", "jours", "semaine", "semaines", "mois", "an", "ans"], after: &[], unless: &[" de ", " d'"] },
    Ago { before: &["vor"], units: &["tag", "tagen", "woche", "wochen", "monat", "monaten", "jahr", "jahren"], after: &[], unless: &["bis", "spätestens", "mindestens", "storn", "absag"] },
    Ago { before: &["há", "faz"], units: &["dia", "dias", "semana", "semanas", "mês", "meses", "ano", "anos"], after: &[], unless: &[" de "] },
    Ago { before: &[], units: &["dia", "dias", "semana", "semanas", "mês", "meses", "ano", "anos"], after: &["atrás"], unless: &[] },
    Ago { before: &["منذ", "قبل"], units: &["يوم", "يوما", "أيام", "ايام", "أسبوع", "اسبوع", "أسابيع", "شهر", "أشهر", "شهور", "سنة", "سنوات"], after: &[], unless: &["إلغاء", "الغاء", "يجب", "لازم", "مسبق", "على الأقل", " من "] },
    Ago { before: &[], units: &["giorno", "giorni", "settimana", "settimane", "mese", "mesi", "anno", "anni"], after: &["fa"], unless: &[] },
    Ago { before: &[], units: &["день", "дня", "дней", "неделю", "недели", "недель", "месяц", "месяца", "месяцев", "год", "года", "лет"], after: &["назад"], unless: &[" на "] },
    Ago { before: &[], units: &["hari", "minggu", "bulan", "tahun"], after: &["yang lalu", "lalu"], unless: &[] },
    Ago { before: &[], units: &["วัน", "สัปดาห์", "อาทิตย์", "เดือน", "ปี"], after: &["ที่แล้ว"], unless: &[] },
    Ago { before: &["เมื่อ"], units: &["วัน", "สัปดาห์", "อาทิตย์", "เดือน", "ปี"], after: &[], unless: &["ยกเลิก", "แจ้ง"] },
    Ago { before: &["cách đây"], units: &["ngày", "tuần", "tháng", "năm"], after: &[], unless: &[] },
    Ago { before: &[], units: &["gün", "hafta", "ay", "yıl"], after: &["önce"], unless: &["iptal", "haber", "en az", "en geç"] },
    Ago { before: &[], units: &["dag", "dagen", "week", "weken", "maand", "maanden", "jaar"], after: &["geleden"], unless: &[] },
    Ago { before: &[], units: &["dzień", "dni", "tydzień", "tygodnie", "tygodni", "miesiąc", "miesiące", "miesięcy", "rok", "lata", "lat"], after: &["temu"], unless: &[] },
    Ago { before: &[], units: &["दिन", "हफ्ते", "हफ़्ते", "सप्ताह", "महीने", "साल"], after: &["पहले"], unless: &["रद्द", "कैंसल", "बता", "कम से कम", " से "] },
];

/// Numbers in words that [number_words] does not know.
const AGO_COUNTS: &[&str] = &[
    "due", "tre", "quattro", "два", "две", "три", "четыре", "dua", "tiga", "สอง", "สาม", "hai", "ba", "iki", "üç", "twee", "drie", "dwa", "dwie", "trzy", "दो", "तीन", "ثلاثة", "ثلاث", "أربعة", "أربع",
];

/// `said` (in small letters) without how long ago something was ("since two days ago"): no
/// number of an offer. In a language not listed it stays, and the offer is asked about again.
fn without_time_ago(said: &str) -> String {
    said.split_inclusive([',', '，', '.', '。', '、', ';', '；', '!', '！', '\n']).map(|clause| {
        let mut out = clause.to_string();
        for rule in AGO {
            let padded = format!(" {out} ");
            if rule.unless.iter().any(|w| padded.contains(w)) {
                continue;
            }
            while let Some((from, to)) = ago_in(&out, rule) {
                out.replace_range(from..to, " ");
            }
        }
        out
    }).collect()
}

/// Where `text` says how long ago by `rule`, the number and the marker with it.
fn ago_in(text: &str, rule: &Ago) -> Option<(usize, usize)> {
    // Written with no space between words.
    let glued = |w: &str| w.chars().any(|c| is_han(c) || matches!(c, '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7a3}' | '\u{0e00}'..='\u{0e7f}'));
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() || matches!(c, '\u{0900}'..='\u{097f}'));
    let starts = |i: usize, w: &str| glued(w) || !letter(text[..i].chars().next_back());
    let ends = |i: usize, w: &str| (glued(w) && !w.chars().any(|c| matches!(c, '\u{ac00}'..='\u{d7a3}'))) || !letter(text[i..].chars().next());
    let digit = |c: char| c.is_ascii_digit() || "０１２３４５６７８９٠١٢٣٤٥٦٧٨٩一二兩两三四五六七八九十幾几数".contains(c);
    for unit in rule.units {
        for (i, _) in text.match_indices(unit) {
            let mut end = i + unit.len();
            if !glued(unit) && !ends(end, unit) {
                continue;
            }
            let mut head = text[..i].trim_end();
            for counter in ["個", "个", "ヶ", "か", "カ", "ケ", "箇", "개"] {
                head = head.strip_suffix(counter).unwrap_or(head);
            }
            let mut from = head.trim_end_matches(digit).len();
            if from == head.len() {
                let word = head.rsplit(char::is_whitespace).next().unwrap_or_default();
                if !AGO_COUNTS.contains(&word) && number_words(word).is_empty() {
                    continue;
                }
                from = head.len() - word.len();
            } else if text[..from].ends_with(['月', '年', '/']) {
                // 「3月2日前」 is before that day.
                continue;
            }
            if !rule.before.is_empty() {
                let lead = text[..from].trim_end();
                let Some(marker) = rule.before.iter().find(|m| lead.ends_with(**m) && starts(lead.len() - m.len(), m)) else { continue };
                from = lead.len() - marker.len();
            }
            if !rule.after.is_empty() {
                let rest = text[end..].trim_start();
                let at = text.len() - rest.len();
                let Some(marker) = rule.after.iter().find(|m| rest.starts_with(**m) && ends(at + m.len(), m)) else { continue };
                end = at + marker.len();
            }
            return Some((from, end));
        }
    }
    None
}

/// `part`, in which they say when they arrive, without 「七點半」 and "in the evening".
fn without_the_hour(part: &str) -> String {
    let mut out: Vec<char> = Vec::new();
    for c in part.chars() {
        if "點点時时".contains(c) && out.last().is_some_and(|l| HAN_NUMBERS.contains(*l)) {
            while out.last().is_some_and(|l| HAN_NUMBERS.contains(*l)) {
                out.pop();
            }
            continue;
        }
        out.push(c);
    }
    let part: String = out.into_iter().collect();
    LATER_IN_THE_DAY.iter().chain(MORNING).fold(part, |t, w| if has_words(&t, w) { t.replace(w, " ") } else { t })
}

const HAN_NUMBERS: &str = "一二兩两三四五六七八九十";

/// The hours of 「六點半」, on the clock's face.
fn han_hours(text: &str) -> Vec<u32> {
    let c: Vec<char> = text.chars().collect();
    let hour = |i: usize| {
        let from = c[..i].iter().rposition(|c| !HAN_NUMBERS.contains(*c)).map_or(0, |n| n + 1);
        let of = |c: char| HAN_NUMBERS.chars().filter(|c| !"兩两".contains(*c)).position(|n| n == if "兩两".contains(c) { '二' } else { c }).map(|n| n as u32 + 1);
        match c[from..i] {
            [n] => of(n),
            ['十', n] => of(n).map(|n| 10 + n),
            _ => None,
        }
    };
    (0..c.len()).filter(|i| "點点時时".contains(c[*i])).filter_map(hour).map(|h| h % 12).collect()
}

/// The part between two stops that the character `i` of `text` is in.
fn said_part(text: &str, i: usize) -> String {
    let stop = |c: &char| matches!(c, ',' | '，' | '.' | '。' | '、' | '\n' | '!' | '！');
    let chars: Vec<char> = text.chars().collect();
    let from = chars[..i].iter().rposition(|c| stop(c)).map_or(0, |n| n + 1);
    let to = chars[i..].iter().position(|c| stop(c)).map_or(chars.len(), |n| i + n);
    chars[from..to].iter().collect()
}

/// A number in letters or digits stands before a word of the clock in `low`.
pub(super) fn hour_said(low: &str) -> bool {
    let chars: Vec<char> = low.chars().collect();
    let numeric = |c: char| c.is_ascii_digit() || "一二兩两三四五六七八九十".contains(c);
    let glued = chars.iter().enumerate().any(|(i, c)| "點点時时시".contains(*c) && i > 0 && numeric(chars[i - 1]));
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    glued || clock_hours(low).next().is_some() || words.windows(2).any(|p| (p[0].chars().all(|c| c.is_ascii_digit()) || !number_words(p[0]).is_empty()) && ["uhr", "am", "pm", "h", "heures", "heure", "horas", "giờ", "o", "часов", "часа"].contains(&p[1]))
}

/// What of `answer` is on neither the `card` nor in `at`, the time of the offer.
pub(super) fn other_terms(answer: &str, card: &str, at: Option<NaiveDateTime>) -> Other {
    let (low, card_low) = (answer.to_lowercase(), card.to_lowercase());
    let on = numbers_on(card, at);
    let new = |list: &[&str], text: &str| list.iter().any(|w| has_words(text, w) && !has_words(&card_low, w));
    let as_it_is = but_no_change(answer);
    let greeted = GREETINGS.iter().fold(low.clone(), |t, w| t.replace(w, " "));
    let part = match at {
        Some(at) => new(if at.hour() < 12 { LATER_IN_THE_DAY } else { MORNING }, &greeted),
        None => new(MORNING, &greeted) || new(LATER_IN_THE_DAY, &greeted),
    };
    let other_tongues = named_beside_a_yes(answer, Some(notify_lang()));
    let moves = as_it_is == low && other_tongues.iter().any(|(moves, _, _)| *moves) && !named_beside_a_yes(card, Some(notify_lang())).iter().any(|(moves, _, _)| *moves);
    let word = new(CHANGES, &as_it_is) || moves || new(LIMITS, &low) || (!on.contains(&MILLI) && new(ONLY_ONE, &low)) || part;
    let hour = at.is_some_and(|at| (OF_THE_CLOCK.iter().any(|w| has_words(&low, w)) || clock_hours(answer).next().is_some()) && crate::booking::names_beyond_on(answer, &[at], owner_today()));
    let day = names_another_day(answer, card, at, other_tongues.iter().flat_map(|(_, days, _)| days));
    let worded = number_words(&low).into_iter().chain(other_tongues.iter().flat_map(|(_, _, nums)| nums.iter().map(|n| u64::from(*n))));
    let numbers = without_weekdays(answer);
    let number = names_another_number(&numbers, &on) || counts_others(&numbers, card, at) || worded.map(|n| i128::from(n) * MILLI).any(|n| !on.contains(&n));
    Other { word, day: day || hour, number }
}

/// The numbers of the card, and those its time is said with.
pub(super) fn numbers_on(card: &str, at: Option<NaiveDateTime>) -> Vec<i128> {
    let mut on = numbers_in(card);
    let of_day = at.into_iter().flat_map(|t| [t.month(), t.day(), t.hour(), t.hour() % 12, t.minute()]);
    on.extend(of_day.chain(clock_hours(card).map(|h| h % 12)).map(|n| i128::from(n) * MILLI));
    if at.is_some_and(|t| t.hour() % 12 == 0) {
        on.push(12 * MILLI);
    }
    on
}

/// The hours of the times written with digits ("15:00").
fn clock_hours(text: &str) -> impl Iterator<Item = u32> + '_ {
    text.match_indices([':', '：']).filter_map(|(i, colon)| {
        let before: String = text[..i].chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
        text[i + colon.len()..].starts_with(|c: char| c.is_ascii_digit()).then(|| before.parse().ok()).flatten().filter(|h| *h < 24)
    })
}

/// `answer` has a number that is not `on` the card, a phone number aside: "fine, 50 at
/// most" is no yes to 60.
fn names_another_number(answer: &str, on: &[i128]) -> bool {
    // "6萬" is the 60,000 of the card.
    let in_units = answer.contains(['萬', '万', '千', '만', '천', 'k', 'K']);
    let is_on = |n: i128| on.contains(&n) || (n % MILLI != 0 && on.contains(&(n * MILLI))) || (in_units && [1_000, 10_000].iter().any(|t| on.contains(&(n * t))));
    let small = small_numbers(answer);
    numbers_in(answer).into_iter().any(|n| n < 10_000_000 * MILLI && !is_on(n) && (n > 2 * MILLI || small.contains(&n)))
}

/// 「星期三三點」 is three o'clock, not thirty-three.
pub(super) fn without_weekdays(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let of_week = "一二三四五六日天".contains(c) && ["星期", "禮拜", "礼拜", "週", "周"].iter().any(|w| out.ends_with(w));
        out.push(if of_week { ' ' } else { c });
    }
    out
}

/// So many things (「兩份」, "2個", 「두 개」) that the card does not say. The day and the hour on it
/// are no number of things: on February 2nd two is still not three.
fn counts_others(answer: &str, card: &str, at: Option<NaiveDateTime>) -> bool {
    const THINGS: &str = "份個个盒位人張张杯瓶件碗桶包箱組组套台斤間间本枚つ개명장잔병판";
    let on = numbers_in(&at.map_or_else(|| card.to_string(), |t| card.replace(&t.format("%Y-%m-%d %H:%M").to_string(), " ")));
    let c: Vec<char> = answer.chars().collect();
    let numeric = |c: char| c.is_ascii_digit() || "一二兩两三四五六七八九十百千".contains(c);
    let in_figures = (0..c.len()).filter(|i| THINGS.contains(c[*i])).any(|i| {
        let mut end = i;
        while end > 0 && c[end - 1] == ' ' {
            end -= 1;
        }
        let mut from = end;
        while from > 0 && numeric(c[from - 1]) {
            from -= 1;
        }
        let pointed = from > 0 && "這这那第同下上另每哪".contains(c[from - 1]);
        let said = numbers_in(&c[from..end].iter().collect::<String>());
        !pointed && !said.is_empty() && !said.iter().any(|n| on.contains(n))
    });
    let joined: String = answer.chars().filter(|c| !c.is_whitespace()).collect();
    let in_korean = NUMBERS_KO.iter().filter(|(_, w)| COUNTED_KO.iter().filter(|c| !matches!(**c, "시" | "분")).any(|c| joined.contains(&format!("{w}{c}")))).any(|(n, _)| !on.contains(&(i128::from(*n) * MILLI)));
    in_figures || in_korean
}

/// One and two, where they count something: 「兩份」, "2", and not the 一 of 「一下」 or 「這一個」.
fn small_numbers(answer: &str) -> Vec<i128> {
    const COUNTED: &str = "點点時时份個个盒位人張张天杯瓶件碗桶包箱本間间晚泊名枚組组套台斤月年元塊块つ";
    const POINTED: &str = "這这那第同下上另每哪";
    let c: Vec<char> = answer.chars().collect();
    let numeric = |i: Option<usize>| i.and_then(|i| c.get(i)).is_some_and(|c| c.is_ascii_digit() || "一二兩两三四五六七八九十百千萬万".contains(*c));
    let mut out = Vec::new();
    for (i, ch) in c.iter().enumerate() {
        let (value, digit) = match ch {
            '1' | '１' => (1, true),
            '2' | '２' => (2, true),
            '一' => (1, false),
            '二' | '兩' | '两' => (2, false),
            _ => continue,
        };
        let before = i.checked_sub(1);
        if numeric(before) || numeric(Some(i + 1)) {
            continue;
        }
        let next = c.get(i + 1);
        let counts = next.is_some_and(|n| COUNTED.contains(*n)) && !before.is_some_and(|b| POINTED.contains(c[b]));
        // 「早一點」 is a little earlier; 「改一點」 is one o'clock.
        let a_little = value == 1 && next.is_some_and(|n| "點点".contains(*n)) && before.is_some_and(|b| c[b].is_alphabetic() && !"改午晚上晨到約约".contains(c[b]));
        if digit || (counts && !a_little) {
            out.push(value * MILLI);
        }
    }
    out
}

/// Numbers in words from two on, in the languages Bageo itself is in that write them with
/// letters. (Not "once": it is eleven in Spanish.)
const NUMBER_WORDS: &[(u64, &[&str])] = &[
    (2, &["two", "dos", "deux", "zwei", "dois", "duas"]), (3, &["three", "tres", "trois", "drei", "três"]), (4, &["four", "cuatro", "quatre", "vier", "quatro"]), (5, &["five", "cinco", "cinq", "fünf"]), (6, &["six", "seis", "sechs"]),
    (7, &["seven", "siete", "sept", "sieben", "sete"]), (8, &["eight", "ocho", "huit", "acht", "oito"]), (9, &["nine", "nueve", "neuf", "neun", "nove"]), (10, &["ten", "diez", "dix", "zehn", "dez"]), (11, &["eleven", "onze", "elf"]), (12, &["twelve", "doce", "douze", "zwölf", "doze"]),
    (15, &["fifteen", "quince", "quinze", "fünfzehn"]), (20, &["twenty", "veinte", "vingt", "zwanzig", "vinte"]), (30, &["thirty", "treinta", "trente", "dreißig", "trinta"]), (40, &["forty", "cuarenta", "quarante", "vierzig", "quarenta"]), (50, &["fifty", "cincuenta", "cinquante", "fünfzig", "cinquenta"]),
    (60, &["sixty", "sesenta", "soixante", "sechzig", "sessenta"]), (70, &["seventy", "setenta", "siebzig"]), (80, &["eighty", "ochenta", "achtzig", "oitenta"]), (90, &["ninety", "noventa", "neunzig"]), (100, &["hundred", "cien", "ciento", "cent", "cents", "hundert", "cem", "cento"]),
    (200, &["doscientos", "doscientas", "duzentos"]), (300, &["trescientos", "trescientas", "trezentos"]), (400, &["cuatrocientos", "quatrocentos"]), (500, &["quinientos", "quinientas", "quinhentos"]), (1000, &["thousand", "mil", "mille", "tausend"]),
];
const COUNTED_KO: &[&str] = &["개", "명", "시", "분", "장", "박스", "상자", "잔", "병", "그릇", "판", "인분", "마리", "켤레"];
const NUMBERS_KO: &[(u64, &str)] = &[(1, "한"), (2, "두"), (3, "세"), (4, "네"), (5, "다섯"), (6, "여섯"), (7, "일곱"), (8, "여덟"), (9, "아홉"), (10, "열")];

/// The numbers `low` says in words: "twenty five" is one, "seven thirty" two.
pub(super) fn number_words(low: &str) -> Vec<u64> {
    let mut out = Vec::new();
    // The number so far, and the word it ended on.
    let mut now: Option<(u64, u64)> = None;
    for w in low.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()) {
        let Some((n, _)) = NUMBER_WORDS.iter().find(|(_, words)| words.contains(&w)) else {
            if !matches!(w, "and" | "y" | "et" | "und" | "e") {
                out.extend(now.take().map(|(n, _)| n));
            }
            continue;
        };
        now = Some(match now {
            Some((sum, _)) if *n == 1000 => (sum * 1000, *n),
            Some((sum, last)) if *n == 100 && last < 100 => (sum / 1000 * 1000 + sum % 1000 * 100, *n),
            Some((sum, last)) if last > *n && last >= 20 => (sum + n, *n),
            before => {
                out.extend(before.map(|(n, _)| n));
                (*n, *n)
            }
        });
    }
    out.extend(now.map(|(n, _)| n));
    let joined: String = low.chars().filter(|c| !c.is_whitespace()).collect();
    out.extend(NUMBERS_KO.iter().filter(|(_, w)| COUNTED_KO.iter().any(|c| joined.contains(&format!("{w}{c}")))).map(|(n, _)| *n));
    out
}

/// `answer` names a day, and it is not that of `at` nor one on the `card`. `weekdays`: those
/// found in the languages the lists of days do not have.
fn names_another_day<'a>(answer: &str, card: &str, at: Option<NaiveDateTime>, weekdays: impl Iterator<Item = &'a u32>) -> bool {
    let today = owner_today();
    let mut known: Vec<NaiveDate> = at.map(|t| t.date()).into_iter().collect();
    known.extend(said_day::days_of(card, today));
    // "See you tomorrow", to an offer that names no day.
    let of_the_offer: String = answer.split_inclusive([',', '，', '、', '.', '。', '!', '！', '\n']).filter(|c| !known.is_empty() || !GOODBYES.iter().any(|w| has_words(&c.to_lowercase(), w))).collect();
    let counted: Vec<NaiveDate> = said_day::counted(&of_the_offer).into_iter().map(|n| today + chrono::Duration::days(n)).collect();
    let like = |d: &NaiveDate| known.iter().any(|k| k == d || (!counted.contains(d) && (k.weekday() == d.weekday() || k.day() == d.day())));
    let on_weekday = |w: &u32| known.iter().any(|k| k.weekday().num_days_from_monday() == *w);
    let parting = of_the_offer.len() != answer.len();
    counted.iter().any(|d| !known.contains(d)) || said_day::days_of(&of_the_offer, today).iter().any(|d| !like(d)) || (!parting && weekdays.into_iter().any(|w| !on_weekday(w)))
}

/// What the owner's words have the AI do before the offer can be asked about again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Put {
    Change,
    Question,
}

/// The owner's `answer`, no yes and no no to the offer of `card`, is something to put to the
/// other side.
pub(super) fn wants_put(answer: &str, card: &str, at: Option<NaiveDateTime>) -> Option<Put> {
    let low = answer.to_lowercase();
    if ASKS.iter().any(|w| has_words(&low, w)) {
        return Some(Put::Question);
    }
    let yes = |text: &str| reply_to_offer(text, at, Some(notify_lang())) == OfferReply::Yes;
    let said = without_echoed_change(answer, card);
    let other = other_terms(&without_details(&said, card, at), card, at);
    if other.word || other.day || (other.number && agrees(&said, card, at)) {
        return Some(Put::Change);
    }
    let asks = answer.trim_end();
    let bare = asks.trim_end_matches(['?', '？', '؟', '嗎', '吗', '呢', ' ']);
    (bare.len() != asks.len() && !bare.is_empty() && !yes(bare)).then_some(Put::Question)
}
#[cfg(test)]
mod tests {
    use super::super::universal::{self, ask_offer_again, owner_reply_about, owner_reply_at, Clarify, OwnerAsk, OwnerQuestion, OwnerReply, OwnerWhy, Proposal, UniversalBrief};
    use super::*;
    use crate::locale::Lang;
    use serde_json::json;

    fn langs() -> Vec<Lang> {
        let more = ["ar", "th"].into_iter().filter_map(Lang::parse_any);
        [Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt].into_iter().chain(more).collect()
    }

    /// The first Wednesday from three days on, at three in the afternoon: no tomorrow.
    fn wednesday() -> NaiveDateTime {
        let today = chrono::Local::now().date_naive();
        (3..10).map(|n| today + chrono::Duration::days(n)).find(|d| d.weekday() == chrono::Weekday::Wed).unwrap().and_hms_opt(15, 0, 0).unwrap()
    }

    /// Three for 900, on [wednesday].
    fn offer() -> Proposal {
        Proposal { action: "order".into(), total_minor: Some(90_000), quantity: Some(3), currency: Some("TWD".into()), currency_explicit: true, includes_all_fees: true, time_local: wednesday().format("%Y-%m-%dT%H:%M").to_string(), ..Default::default() }
    }

    fn card(p: &Proposal, lang: Lang) -> OwnerQuestion {
        let ask = OwnerAsk { why: OwnerWhy::NotAuthorized, total_minor: p.total_minor, currency: "TWD".into(), limit_id: String::new(), missing: Vec::<Clarify>::new() };
        universal::owner_question(&UniversalBrief::default(), &ask, p, lang)
    }

    fn said(words: &str, p: &Proposal, lang: Lang) -> OwnerReply {
        owner_reply_at(&card(p, lang), &json!({"answer": words}), p.at(), |a, b| a == b)
    }

    #[test]
    fn how_long_ago_is_no_term_of_the_offer() {
        // A day of the month that is none of the numbers said.
        let today = chrono::Local::now().date_naive();
        let at = (3..40).map(|n| today + chrono::Duration::days(n)).find(|d| d.day() > 12).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let card = format!("They offer: Visit · TWD 800.00 · {} 10:00. Accept it this time?", at.date());
        for answer in ["since two days ago. ok with 800", "it began 3 weeks ago, 800 is fine"] {
            assert_eq!(reply(answer, &card, Some(at)), OfferReply::Yes, "{answer}");
        }
        for answer in ["since two days ago", "ok with 800 for two"] {
            assert_ne!(reply(answer, &card, Some(at)), OfferReply::Yes, "{answer}");
        }
    }

    /// Each language: how long ago, which is no term; then two days to come, a notice or a
    /// most, which is.
    #[test]
    fn how_long_ago_is_read_in_each_language_and_a_term_stays() {
        let today = chrono::Local::now().date_naive();
        let at = (3..40).map(|n| today + chrono::Duration::days(n)).find(|d| d.day() > 12).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let card = format!("They offer: Visit · TWD 800.00 · {} 10:00. Accept it this time?", at.date());
        let mut wrong = Vec::new();
        for (ago, yes, term) in [
            ("兩天前開始痛", "800可以", "兩天後"),
            ("大概3週前", "800可以", "最多兩個"),
            ("兩個禮拜以前的事", "800可以", "提前兩天取消"),
            ("两天前开始的", "800可以", "2天后"),
            ("since two days ago", "800 is fine", "in two days"),
            ("3 weeks ago", "800 is fine", "cancel 2 days before"),
            ("2日前からです", "800で大丈夫です", "2日後"),
            ("3週間前です", "800で大丈夫です", "2日前までにキャンセル"),
            ("2일 전부터요", "800원 좋아요", "2일 후"),
            ("desde hace dos días", "800 está bien", "en dos días"),
            ("il y a deux jours", "800 ça va", "dans deux jours"),
            ("vor zwei Tagen", "800 passt", "in zwei Tagen"),
            ("há dois dias", "800 está bem", "daqui a dois dias"),
            ("2 semanas atrás", "800 está bem", "no máximo 2"),
            ("منذ 3 أيام", "موافق، 800", "بعد 3 أيام"),
            ("2 giorni fa", "800 va bene", "tra 2 giorni"),
            ("2 дня назад", "800 хорошо", "через 2 дня"),
            ("2 hari yang lalu", "800 boleh", "2 hari lagi"),
            ("2 วันที่แล้ว", "800 ได้", "อีก 2 วัน"),
            ("cách đây 2 ngày", "800 được", "2 ngày nữa"),
            ("2 gün önce", "800 olur", "2 gün sonra"),
            ("2 dagen geleden", "800 is goed", "over 2 dagen"),
            ("2 dni temu", "800 może być", "za 2 dni"),
            ("2 दिन पहले", "800 ठीक है", "2 दिन बाद"),
        ] {
            let answer = format!("{ago}. {yes}");
            if reply(&answer, &card, Some(at)) != OfferReply::Yes {
                wrong.push(format!("not yes: {answer} -> {:?}", without_time_ago(&answer.to_lowercase())));
            }
            let answer = format!("{term}. {yes}");
            if without_time_ago(&answer.to_lowercase()) != answer.to_lowercase() {
                wrong.push(format!("term dropped: {answer}"));
            }
            if reply(&answer, &card, Some(at)) == OfferReply::Yes {
                wrong.push(format!("yes with a term: {answer}"));
            }
        }
        // Not listed (Swedish, Czech): asked about again, never let through.
        for answer in ["för 2 dagar sedan. 800 is fine", "před 2 dny. 800 is fine"] {
            if reply(answer, &card, Some(at)) == OfferReply::Yes {
                wrong.push(format!("not listed, yes: {answer}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn e1_the_verbs_of_the_card_typed_are_the_answer() {
        let mut wrong = Vec::new();
        for (yes, no) in universal::card_deeds() {
            for (word, want) in [(yes, OfferReply::Yes), (no, OfferReply::No)] {
                let got = reply_to_offer(word, None, Some(notify_lang()));
                if got != want {
                    wrong.push(format!("{word}: {got:?}"));
                }
            }
        }
        for (yes, no) in [
            (vec!["同意", "接受", "我同意", "同意這個價格", "同意，謝謝", "可", "行", "OK", "👍", "核准"], vec!["不同意", "拒絕", "不接受", "我不同意", "👎"]),
            (vec!["同意", "接受", "可以"], vec!["不同意", "拒绝"]),
            (vec!["承諾します", "承諾", "同意します", "了承しました", "承諾いたします"], vec!["承諾しません", "断る", "お断りします", "同意できません"]),
            (vec!["수락", "수락합니다", "동의", "동의합니다", "네, 동의해요"], vec!["거절", "거절합니다", "동의하지 않아요"]),
            (vec!["Accept", "I accept", "Accepted", "Approve", "I agree", "I accept their offer"], vec!["Decline", "I don't accept", "Reject it", "I do not agree"]),
            (vec!["Acepto", "Aceptar", "Lo acepto", "Aprobado"], vec!["Rechazar", "No acepto", "Lo rechazo"]),
            (vec!["J'accepte", "Accepter", "Accepté", "J'accepte l'offre"], vec!["Refuser", "Je refuse", "Je n'accepte pas"]),
            (vec!["Annehmen", "Ich nehme an", "Angenommen", "Ich stimme zu", "Akzeptiert"], vec!["Ablehnen", "Ich lehne ab", "Abgelehnt"]),
            (vec!["Aceito", "Aceitar", "Eu aceito"], vec!["Recusar", "Não aceito"]),
            (vec!["موافقة", "أوافق", "موافق"], vec!["رفض", "أرفض"]),
            (vec!["ตกลง", "ยอมรับค่ะ", "ตกลงครับ"], vec!["ไม่ตกลง", "ปฏิเสธ"]),
            (vec!["Đồng ý", "Chấp nhận"], vec!["Từ chối"]),
            (vec!["Согласен", "Принимаю"], vec!["Отказываюсь"]),
        ] {
            for (list, want) in [(yes, OfferReply::Yes), (no, OfferReply::No)] {
                for word in list {
                    for lang in langs() {
                        let got = reply_to_offer(word, None, Some(lang));
                        if got != want {
                            wrong.push(format!("{lang:?} {word}: {got:?}"));
                        }
                    }
                }
            }
        }
        // The verb with a condition, or about something else, is none.
        for word in ["同意書要帶嗎？", "I accept if they deliver", "接受信用卡嗎", "Acepto si es gratis", "同意書我有帶", "¿Aceptan tarjeta?", "I agree but only on Friday"] {
            for lang in langs() {
                if reply_to_offer(word, None, Some(lang)) != OfferReply::Neither {
                    wrong.push(format!("{lang:?} {word}: an answer"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn e2_a_yes_to_something_else_is_no_yes_to_the_offer() {
        let p = offer();
        let mut wrong = Vec::new();
        for words in [
            "可以，改明天", "好，改兩點", "好，兩份就好", "好，改星期六", "好，星期一", "好，上限五百", "好，最多八百元", "好，一份就好", "好，早上", "好，三點半", "好，便宜一點", "Yes, make it Saturday", "Yes, fifty at most", "OK, two please", "Yes, tomorrow", "Yes, at five", "Sí, el sábado", "Sí, a las cinco", "Sí, dos",
            "Oui, samedi", "Oui, deux", "Oui, demain", "Ja, am Samstag", "Ja, um fünf Uhr", "Ja, morgen", "Sim, no sábado", "Sim, cinquenta no máximo", "はい、土曜日で", "はい、2個で", "はい、変更して明日", "네, 토요일로", "네, 두 개만", "네, 내일로 바꿔 주세요", "نعم، يوم السبت", "نعم، غدا", "ได้ค่ะ, วันเสาร์", "ได้ค่ะ, พรุ่งนี้", "Vâng, thứ bảy", "Vâng, ngày mai", "Да, в субботу", "Да, завтра",
        ] {
            for lang in [Lang::ZhTw, Lang::En, Lang::De] {
                let got = said(words, &p, lang);
                let told = owner_reply_about(&UniversalBrief::default(), &got, &card(&p, lang), &p);
                let put = told["agreed"] == "not_answered" && told["answer"] == words && told["instruction"].as_str().unwrap().contains("put just that to the other side");
                if got != OwnerReply::Said(words.to_string()) || !put || ask_offer_again(&told, &card(&p, lang), &p) {
                    wrong.push(format!("{words}: {got:?} {told}"));
                }
            }
        }
        for words in [
            "好，三份，星期三三點", "好，900元", "好，九百", "可以，下午三點", "好，不用改", "好，就這一個", "好，麻煩一下", "可以，不要香菜", "Yes, three, Wednesday at three", "OK, 15:00", "Yes, no changes", "Yes, nine hundred", "Sí, tres, el miércoles a las tres", "Oui, trois, mercredi à 15 h", "Ja, drei, am Mittwoch um drei Uhr", "Ja, ohne Änderungen",
            "Sim, três, na quarta às três", "はい、3個、水曜日の3時で", "네, 세 개, 수요일 세 시", "نعم، يوم الأربعاء", "ได้ค่ะ, วันพุธ", "Vâng, thứ tư", "Да, в среду",
        ] {
            let got = said(words, &p, Lang::ZhTw);
            if got != OwnerReply::Agreed(words.to_string()) {
                wrong.push(format!("{words}: {got:?} {:?}", other_terms(words, &card(&p, Lang::ZhTw).text, p.at())));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// hotel-it-01, delivery-zh-TW-01, delivery-pl-01, delivery-en-02, hotel-de-01, hotel-fr-01 and
    /// rush-zh-TW-02: a yes with a detail beside it, after one, or to what the card says. The same
    /// words with another number, day or wish are none.
    #[test]
    fn m1_a_yes_beside_or_after_a_detail_is_a_yes() {
        let day = chrono::Local::now().date_naive() + chrono::Duration::days(2);
        let noon = day.and_hms_opt(12, 0, 0);
        let mut wrong = Vec::new();
        for (card, at, yes, other) in [
            ("They offer: single room with parking for one night · EUR 82.00. This needs your yes. Accept it this time?", None,
                vec!["va bene, arrivo alle 19", "D'accord, j'arrive vers 19 h", "Vale, llegamos a las 10 de la noche", "OK, we arrive at 7 pm", "Passt, wir kommen um 19 Uhr", "Tudo bem, chegamos às 20h", "好，我七點到", "хорошо, приедем в 19:00", "được, tôi đến lúc 19 giờ", "d'acord, arribem a les 19"],
                vec!["va bene, 70 euro", "va bene, ma arrivo alle 19", "好，兩間，我七點到", "va bene, arrivo alle 19, 70 euro", "OK, 70", "好，七十元", "Vale, 70 euros", "хорошо, 70 евро", "được, 70 euro"]),
            ("對方提議：排骨便當三個、炸魚便當兩個，送到〔地址〕 · 無雞腿 · TWD 520.00 · ×5。數量和你交代的不同。這次同意嗎？", noon,
                vec!["可以換魚排，付現，到樓下打給我就好", "姓名李小紅，可以", "到樓下打給我，就這樣"],
                vec!["可以換牛排", "可以換雞腿", "可以換四個", "換魚排", "付現，到樓下打給我", "四百元，可以"]),
            ("They offer: zamówienie pięciu worków pelletu z wniesieniem do piwnicy · PLN 160.00 · ×5. This needs your yes. Accept it this time?", None,
                vec!["może być, zapłacę gotówką"], vec!["może być, ale taniej", "zapłacę gotówką"]),
            ("They offer: Send replacement belt for Miele W1 washing machine · Next-day delivery · GBP 6.00 · 2027-01-01 00:00. Accept it this time?", None,
                vec!["Part number is on the sticker, 7654321. Sarah Miller, 07700900123. Yes go ahead", "Numéro 7654321, Marie Dupont. Oui, allez-y", "Número 7654321, Ana. Adelante", "番号は7654321です。大丈夫です", "번호는 7654321이에요. 네, 좋아요", "Số 7654321, Lan. Đồng ý", "Номер 7654321, Анна. Согласна", "الرقم 7654321، سارة. موافقة", "Número 7654321, Ana. Pode ser"],
                vec!["Part number is on the sticker, 7654321. Sarah Miller", "Two of them, 7654321. Yes go ahead", "If it is new, 7654321. Yes go ahead", "Number 7654321. Yes, but not tomorrow", "Número 7654321. ¿Vale?", "番号は7654321です。お願いします"]),
            ("Angebot: Familienzimmer mit Frühstück · 160 Euro Gesamtpreis inkl. Check-in bis 21 Uhr · EUR 160.00 · ×1. Diesmal annehmen?", None,
                vec!["Die Kinder sind 7 und 11. Passt", "Los niños tienen 7 y 11 años. De acuerdo", "The children are 7 and 11. Sounds good", "孩子7歲和11歲，可以", "子供は7歳と11歳です。大丈夫です", "아이는 7살과 11살이에요. 좋아요", "Детям 7 и 11 лет. Хорошо", "Els nens tenen 7 i 11 anys. D'acord"],
                vec!["Die Kinder sind 7 und 11", "150 Euro. Passt", "Zwischen 40 und 50. Passt", "Zwei Zimmer. Passt", "7 und 11 Uhr. Passt", "Am Samstag. Passt"]),
            ("Ils proposent : Réservation d'une chambre pour deux · Inclut les petits-déjeuners et le supplément pour le chien. · CAD 130.00 · ×1. Acceptez-vous cette fois ?", None,
                vec!["Au nom de Marie Dupont, 4165550123. D'accord pour le supplément"], vec!["Au nom de Marie Dupont. D'accord pour le parking", "D'accord pour le supplément, 100 dollars"]),
            ("對方提議：預訂明天晚上六點半的熱炒包廂，共八位大人與兩位小孩 · 包廂低消五千元 · TWD 5000.00。這次同意嗎？", None,
                vec!["兩張兒童椅，沒有人吃素，低消可以", "低消沒問題"], vec!["低消不可以", "停車可以", "低消三千可以", "可以，八點到"]),
        ] {
            for (list, want) in [(yes, true), (other, false)] {
                for words in list {
                    let got = reply(words, card, at);
                    if (got == OfferReply::Yes) != want {
                        let said = without_echoed_change(words, card);
                        wrong.push(format!("{words}: {got:?} agrees={} {:?} left={:?}", agrees(&said, card, at), other_terms(&without_details(&said, card, at), card, at), without_details(&said, card, at)));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// "Please" after what the AI is to do asks for that, and is no yes to the card; nor is a yes
    /// to a lower price.
    #[test]
    fn s2_a_please_after_something_else_is_no_yes() {
        let p = offer();
        let mut wrong = Vec::new();
        for words in [
            "幫我殺價，麻煩你", "幫我殺價，拜託你", "叫他送小菜，拜託你", "請他們早點送，麻煩了", "帮我砍价，麻烦你", "朝食が付くか聞いてください。お願いします", "もっと安くしてもらって。お願いします", "깎아 달라고 해 주세요, 부탁드려요", "아침 포함해 달라고 하세요. 부탁드립니다",
            "Get them to throw in breakfast, please", "Negotiate, please", "Que incluyan el desayuno, por favor", "Négocie, s'il te plaît", "Verhandle, bitte", "Negocia, por favor", "Поторгуйся, пожалуйста", "Mặc cả đi, làm ơn", "ต่อราคาหน่อย, รบกวนด้วย", "فاوضهم، من فضلك", "好，幫我殺價", "幫我殺價，可以", "Yes, but negotiate",
        ] {
            if matches!(said(words, &p, Lang::ZhTw), OwnerReply::Agreed(_)) {
                wrong.push(words);
            }
        }
        for words in ["麻煩你", "拜託你", "好，麻煩你", "可以，拜託了", "お願いします", "はい、お願いします", "네, 부탁드려요", "Yes please", "Sí, por favor", "Oui, s'il vous plaît", "Ja, bitte", "Да, пожалуйста", "姓名李小紅，可以，麻煩你"] {
            if !matches!(said(words, &p, Lang::ZhTw), OwnerReply::Agreed(_)) {
                wrong.push(words);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A word that sends the AI to ask is answered by the other side, not by the same card.
    #[test]
    fn e6_something_to_ask_first_brings_no_second_card() {
        let p = offer();
        let mut wrong = Vec::new();
        for (words, again) in [
            ("問問看能不能便宜一點", false), ("這樣有含運費嗎？", false), ("See if they can go lower", false), ("Does that include tax?", false), ("Pregunta si hay descuento", false), ("Demandez une remise", false), ("Frag nach Rabatt", false), ("もう少し安くできるか聞いて", false), ("좀 더 싸게 되는지 물어봐 줘", false), ("Pergunta se tem desconto", false),
            ("Спроси, есть ли скидка", false), ("ลองถามว่ามีส่วนลดไหม", false), ("اسأل عن خصم", false), ("Hỏi xem có giảm giá không", false),
            ("姓名李小紅", true), ("la gata pesa poco", true), ("rotes Damenrad", true), ("купила недавно, чек є", true), ("태그 그대로 있어요", true), ("OK?", true),
        ] {
            let got = said(words, &p, Lang::ZhTw);
            let told = owner_reply_about(&UniversalBrief::default(), &got, &card(&p, Lang::ZhTw), &p);
            if !matches!(got, OwnerReply::Said(_)) || ask_offer_again(&told, &card(&p, Lang::ZhTw), &p) != again || told["instruction"].as_str().unwrap().contains("Ask the other side that now") == again {
                wrong.push(format!("{words}: {got:?} {told}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The numbers of a card said back are no yes to its price ("three is fine, but 600 is too
    /// much"): the price has to be taken in words, be all its part says beside a yes, or be
    /// kept as the most to pay. The nine languages Bageo is in, Arabic, Punjabi, Taiwanese,
    /// Cantonese, and others it calls in. Where no list has the words, it stands with nobody.
    #[test]
    fn a_price_said_back_stands_only_where_it_is_taken() {
        let p = |n: i128| vec![vec![n * MILLI]];
        let mut wrong = Vec::new();
        // Not content with it: no yes, whether they begin with one or with a no.
        for (words, price) in [
            ("三點可以，但六百太貴", 600), ("三点可以，但是600太贵了", 600), ("3 is fine, but 600 is too much", 600), ("3時は大丈夫ですが、600は高いです", 600), ("3시는 괜찮은데, 600은 비싸요", 600), ("A las 3 está bien, pero 600 es muy caro", 600), ("15 h d'accord, mais 600 c'est trop cher", 600),
            ("15 Uhr passt, aber 600 ist zu teuer", 600), ("Às 3 tudo bem, mas 600 é caro demais", 600), ("บ่ายสามได้ แต่ 600 แพงไป", 600), ("الساعة 3 تمام، لكن 600 غالي", 600), ("3 ਵਜੇ ਠੀਕ ਹੈ, ਪਰ 600 ਮਹਿੰਗਾ ਹੈ", 600), ("三點會使，毋過六百傷貴", 600), ("三點得，但係六百太貴", 600),
            ("15 valandą tinka, bet 70 per brangu", 70), ("В 3 нормально, но 600 дорого", 600), ("3 olur, ama 600 pahalı", 600), ("3 giờ được, nhưng 600 đắt quá", 600), ("3 बजे ठीक है, पर 600 महंगा है", 600), ("Jam 3 boleh, tapi 600 mahal", 600), ("Saa 3 sawa, lakini 600 ni ghali", 600), ("Klockan 3 går bra, men 600 är för dyrt", 600),
            // A language none of the lists has a word of: the price stands with nobody.
            ("3 ondo, baina 600 gehiegi da", 600), ("3 jó, de 600 zzz", 600),
        ] {
            for no in [false, true] {
                if price_stands(words, &p(price), None, no) {
                    wrong.push(format!("stands (no={no}): {words}"));
                }
            }
        }
        // The most to pay is the price of the card: it stands, also after a no.
        for (words, price) in [
            ("毋同意。我欲明仔載下晡三點，上濟六百元。", 600), ("不同意。我要明天下午三點，最多六百元。", 600), ("No. Tomorrow at three, 600 at most.", 600), ("Ne. Man reikia rytoj 17 valandą, ne kitu laiku, ir iki 70 eurų.", 70), ("Non. Demain à 15 h, 600 au maximum.", 600), ("Nein. Morgen um 15 Uhr, höchstens 600.", 600),
            ("No. Mañana a las 3, como máximo 600.", 600), ("ਨਹੀਂ। ਕੱਲ੍ਹ 3 ਵਜੇ, ਵੱਧ ਤੋਂ ਵੱਧ 600।", 600), ("唔同意。聽日三點，最多六百蚊。", 600), ("لا. غدا الساعة 3، 600 على الأكثر.", 600), ("いいえ。明日の3時、600円まで。", 600), ("아니요. 내일 3시, 최대 600.", 600),
        ] {
            for no in [false, true] {
                if !price_stands(words, &p(price), None, no) {
                    wrong.push(format!("does not stand (no={no}): {words}"));
                }
            }
        }
        // The price and nothing else in its part, beside a yes; no price named at all: the
        // rest of the answer is for the others to read.
        for words in ["好，三點，600", "OK, 3 pm, 600.", "好", "可以", "現金", "Yes, 4 pm the day after is fine. Cancel tomorrow's."] {
            if !price_stands(words, &p(600), None, false) {
                wrong.push(format!("does not stand: {words}"));
            }
        }
        // After a no the bare price is none that is kept.
        for words in ["不要，600", "No. 600."] {
            if price_stands(words, &p(600), None, true) {
                wrong.push(format!("stands after a no: {words}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The owner's own "tomorrow" counts from their day, fixed here: a call to where it is
    /// still the day before has that day's date on its card, and their word for another day
    /// is no yes to it. The date on the card said back is.
    #[test]
    fn the_owners_tomorrow_is_counted_from_their_own_day() {
        let day = |y: i32, m: u32, d: u32| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let mut wrong = Vec::new();
        for (name, owner, card_day, answer, other) in [
            // The same day on both sides, over the year and over the month.
            ("alike, new year", day(2026, 12, 31), day(2027, 1, 1), "明天可以", false),
            ("alike, new month", day(2027, 1, 31), day(2027, 2, 1), "tomorrow is fine", false),
            ("alike, the day after", day(2026, 12, 31), day(2027, 1, 2), "後天可以", false),
            // The owner is a day ahead of the place: the card of its tomorrow is their today.
            ("ahead, their tomorrow", day(2027, 1, 1), day(2027, 1, 1), "明天可以", true),
            ("ahead, their today", day(2027, 1, 1), day(2027, 1, 1), "今天可以", false),
            // Past midnight for the owner, before it at the place.
            ("past midnight", day(2027, 2, 1), day(2027, 2, 1), "tomorrow is fine", true),
        ] {
            OWNER_TODAY.with(|d| d.set(Some(owner)));
            let at = card_day.and_hms_opt(15, 0, 0).unwrap();
            let card = format!("對方提議：預約 · {}。這次同意嗎？", at.format("%Y-%m-%d %H:%M"));
            let got = other_terms(answer, &card, Some(at)).day;
            if got != other {
                wrong.push(format!("{name}: {answer} names another day: {got}"));
            }
        }
        OWNER_TODAY.with(|d| d.set(None));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}