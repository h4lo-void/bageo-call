// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner's own words to an offer have beside a yes: 「好，改星期一」 and "Yes, fifty at
//! most" are a yes to something else than what was offered. The offer's card says what it
//! was, so what stands on it may be said back; a day, a time, a number, a limit or a word for
//! changing that is not on it is another offer, and the other side has to hear of it.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};

use super::universal::{has_words, numbers_in, MILLI};
use crate::agreed::{but_no_change, named_beside_a_yes, reply_to_offer, OfferReply};
use crate::appointments::said_day;
use crate::locale::notify_lang;

/// Another one is wanted, or this one moved.
const CHANGES: &[&str] = &[
    "改", "換", "换", "更改", "調整", "调整", "提早", "提前", "延後", "延后", "早一點", "早一点", "晚一點", "晚一点", "早點", "晚點", "便宜一點", "便宜一点", "便宜點", "便宜点", "少一點", "少一点", "多一點", "多一点", "変更", "変え", "かえて", "ずらし", "もっと", "바꿔", "바꾸", "변경", "대신", "말고", "옮겨", "더 싸게", "더 일찍", "더 늦게",
    "change", "make it", "make that", "move it", "switch", "instead", "rather", "reschedule", "earlier", "a bit later", "a little later", "cheaper", "cambia", "cambie", "cambiar", "cámbialo", "cámbiala", "que sea", "que sean", "en vez de", "en lugar de", "más temprano", "más tarde", "más barato",
    "change", "changez", "changer", "plutôt", "à la place", "déplacez", "déplacer", "décaler", "décalez", "plus tôt", "plus tard", "moins cher", "lieber", "stattdessen", "ändern", "ändere", "ändert", "verschieben", "verschiebe", "verschiebt", "früher", "später", "günstiger", "billiger",
    "muda", "mude", "mudar", "troca", "troque", "trocar", "em vez de", "mais cedo", "mais tarde", "mais barato", "เปลี่ยน", "เลื่อน", "ย้าย", "แทน", "ถูกกว่า", "غير", "غيّر", "غيره", "غيرها", "بدل", "بدلا", "بدلاً", "تغيير", "أبكر", "أرخص", "đổi", "dời", "chuyển", "thay", "sớm hơn", "muộn hơn", "rẻ hơn",
    "перенеси", "перенесите", "перенести", "измени", "измените", "поменяй", "поменяйте", "вместо", "лучше", "пораньше", "попозже", "дешевле", "краще", "замість", "zmień", "zamiast", "invece", "piuttosto", "liever", "ganti", "ubah", "değiştir", "yerine",
];
/// No more than so much.
const LIMITS: &[&str] = &[
    "上限", "最多", "至多", "頂多", "顶多", "以內", "以内", "以下", "不超過", "不超过", "不要超過", "不要超过", "別超過", "最大", "最高", "이하", "최대", "이내", "ไม่เกิน", "สูงสุด", "at most", "at the most", "max", "maximum", "no more than", "not more than", "or less", "tops", "limit", "como mucho", "como máximo", "máximo", "no más de", "límite",
    "au plus", "au maximum", "pas plus de", "limite", "höchstens", "maximal", "nicht mehr als", "no máximo", "não mais de", "على الأكثر", "كحد أقصى", "بحد أقصى", "لا أكثر من", "tối đa", "không quá", "не больше", "не более", "максимум", "не дороже", "щонайбільше", "maksimal", "maksymalnie", "paling banyak", "en fazla", "al massimo", "massimo", "hooguit",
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
/// See you then: no day of the offer's.
const GOODBYES: &[&str] = &["見", "见", "see you", "bis morgen", "hasta mañana", "nos vemos", "à demain", "até amanhã", "また", "봬", "뵙", "เจอกัน", "نراك", "أراك", "hẹn gặp", "до завтра"];

const MORNING: &[&str] = &["早上", "上午", "清晨", "一早", "午前", "오전", "아침", "ตอนเช้า", "in the morning", "morning", "por la mañana", "de la mañana", "le matin", "du matin", "morgens", "vormittag", "vormittags", "de manhã", "da manhã", "صباحا", "صباحًا", "الصباح", "buổi sáng", "sáng", "утром", "утра"];
const LATER_IN_THE_DAY: &[&str] = &["下午", "晚上", "傍晚", "午後", "夕方", "夜に", "오후", "저녁", "ตอนบ่าย", "ตอนเย็น", "afternoon", "in the evening", "evening", "at night", "por la tarde", "de la tarde", "por la noche", "de la noche", "l'après-midi", "le soir", "du soir", "nachmittag", "nachmittags", "abends", "à tarde", "da tarde", "à noite", "da noite", "مساء", "مساءً", "المساء", "buổi chiều", "buổi tối", "вечером", "вечера"];
const GREETINGS: &[&str] = &["good morning", "good afternoon", "good evening", "早上好", "上午好", "下午好", "晚上好"];
/// An hour is said beside one of these.
const OF_THE_CLOCK: &[&str] = &["點", "点", "時", "时", "시", "โมง", "ทุ่ม", "o'clock", "uhr", "am", "pm", "a las", "a la", "heures", "heure", "h", "às", "giờ", "الساعة", "час", "часа", "часов", "half", "y media", "et demie", "halb"];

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
    let hour = at.is_some_and(|at| (OF_THE_CLOCK.iter().any(|w| has_words(&low, w)) || clock_hours(answer).next().is_some()) && crate::booking::names_beyond(answer, &[at]));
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
fn without_weekdays(text: &str) -> String {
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
    let today = chrono::Local::now().date_naive();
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
    let other = other_terms(answer, card, at);
    if other.word || other.day || (other.number && yes(answer)) {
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
}