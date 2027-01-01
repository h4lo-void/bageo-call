// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The number a caller leaves for a call back, checked against the one they call
//! from. Digits get lost on the phone, and in speech-to-text: a number that is only a
//! digit or two off the caller ID was most likely misheard, and the AI is told so in
//! the next pause ([`to_tell`]), with the right digits to read; when it is about to
//! read the wrong ones, or just has, at once ([`misheard`], [`Own::said_wrong`]).
//!
//! Nothing here corrects a number by itself: one that is further off is another
//! number, and theirs to give.

use std::collections::HashMap;
use std::sync::LazyLock;

/// What the AI is to know of the number the caller left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tell {
    /// It is the one they call from. `digits`: that one, the way they said it.
    Same { digits: String },
    /// It was heard, or read back, as `said`, a digit or two off that one.
    Differs { said: String, digits: String },
}

/// A number a digit or two off the one they call from (`digits`, the way it was said).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slip {
    pub said: String,
    pub digits: String,
}

/// Fewer digits than this are no phone number left for a call back.
const MIN_DIGITS: usize = 6;
/// The digits that may be wrong, missing or too many; of a number of only six, one.
const MAX_OFF: usize = 2;
/// The last digits that may be missing of a number that was cut short.
const MAX_CUT: usize = 4;

/// The digits nought to nine as they are said, one language a line; the ones of a
/// language written without spaces are found inside a word (`~`).
const DIGITS: &[&str] = &[
    "~零,〇,洞|一,幺,么|二,兩,两|三|四|五|六|七,拐|八|九,勾,鉤,钩",
    "~ゼロ,れい,まる,零|いち,一|に,二|さん,三|よん,し,四|ご,五|ろく,六|なな,しち,七|はち,八|きゅう,く,九",
    "~공,영|일|이|삼|사|오|육,륙|칠|팔|구",
    "zero,oh,o,nought,nil|one|two|three|four|five|six|seven|eight|nine,niner",
    "cero|uno,una|dos|tres|cuatro|cinco|seis|siete|ocho|nueve",
    "zéro,zero|un,une|deux|trois|quatre|cinq|six|sept|huit|neuf",
    "null|eins,ein|zwei,zwo|drei|vier|fünf|sechs|sieben|acht|neun",
    "zero|um,uma|dois,duas|três|quatro|cinco|seis,meia|sete|oito|nove",
    "zero|uno|due|tre|quattro|cinque|sei|sette|otto|nove",
    "zero|unu|doi,două|trei|patru|cinci|șase,şase|șapte,şapte|opt|nouă",
    "zero|un,u|dos,dues|tres|quatre|cinc|sis|set|vuit|nou",
    "cero|un,unha|dous,dúas|tres|catro|cinco|seis|sete|oito|nove",
    "nul|een,één|twee|drie|vier|vijf|zes|zeven|acht|negen",
    "nul|een|twee|drie|vier|vyf|ses|sewe|agt|nege",
    "noll|ett,en|två|tre|fyra|fem|sex|sju|åtta|nio",
    "nul|en,et|to|tre|fire|fem|seks|syv|otte|ni",
    "null|en,ett|to|tre|fire|fem|seks|sju,syv|åtte|ni",
    "núll|einn,eitt|tveir,tvö|þrír,þrjú|fjórir,fjögur|fimm|sex|sjö|átta|níu",
    "nolla|yksi|kaksi|kolme|neljä|viisi|kuusi|seitsemän|kahdeksan|yhdeksän",
    "null|üks|kaks|kolm|neli|viis|kuus|seitse|kaheksa|üheksa",
    "nulla|egy|kettő,két|három|négy|öt|hat|hét|nyolc|kilenc",
    "zero|jeden|dwa|trzy|cztery|pięć|sześć|siedem|osiem|dziewięć",
    "nula|jedna,jeden|dva,dvě|tři|čtyři|pět|šest|sedm|osm|devět",
    "nula|jeden,jedna|dva,dve|tri|štyri|päť|šesť|sedem|osem|deväť",
    "nič,nula|ena|dva,dve|tri|štiri|pet|šest|sedem|osem|devet",
    "nula|jedan,jedna|dva,dve,dvije|tri|četiri|pet|šest|sedam|osam|devet",
    "нула|један,еден,едно,един|два,две|три|четири|пет|шест|седам,седум,седем|осам,осум,осем|девет",
    "ноль,нуль|один|два|три|четыре|пять|шесть|семь|восемь|девять",
    "нуль|один|два|три|чотири|п'ять,п’ять|шість|сім|вісім|дев'ять,дев’ять",
    "нуль|адзін|два|тры|чатыры|пяць|шэсць|сем|восем|дзевяць",
    "nulis|vienas|du|trys|keturi|penki|šeši|septyni|aštuoni|devyni",
    "nulle|viens|divi|trīs|četri|pieci|seši|septiņi|astoņi|deviņi",
    "zero|një|dy|tre|katër|pesë|gjashtë|shtatë|tetë|nëntë",
    "μηδέν|ένα|δύο|τρία|τέσσερα|πέντε|έξι|επτά,εφτά|οκτώ,οχτώ|εννέα,εννιά",
    "sıfır|bir|iki|üç|dört,dörd|beş|altı|yedi,yeddi|sekiz,səkkiz|dokuz,doqquz",
    "ნული|ერთი|ორი|სამი|ოთხი|ხუთი|ექვსი|შვიდი|რვა|ცხრა",
    "զրո|մեկ|երկու|երեք|չորս|հինգ|վեց|յոթ|ութ|ինը,ինն",
    "אפס|אחת,אחד|שתיים,שתים,שניים|שלוש|ארבע|חמש|שש|שבע|שמונה|תשע",
    "صفر|واحد|اثنين,اتنين,اثنان|ثلاثة,تلاتة|أربعة|خمسة|ستة|سبعة|ثمانية,تمانية|تسعة",
    "صفر|یک|دو|سه|چهار,چار|پنج|شش,شیش|هفت|هشت|نه",
    "صفر|یو|دوه|درې|څلور|پنځه|شپږ|اووه,اوه|اته|نهه",
    "صفر,زیرو|ایک|دو|تین|چار|پانچ|چھ|سات|آٹھ|نو",
    "शून्य,जीरो,ज़ीरो|एक|दो|तीन|चार|पांच,पाँच|छह,छः,छे|सात|आठ|नौ",
    "शून्य,सुन्ना|एक|दुई,दोन|तीन|चार|पाँच,पांच,पाच|छ,सहा|सात|आठ|नौ,नऊ",
    "শূন্য|এক|দুই|তিন|চার|পাঁচ|ছয়|সাত|আট|নয়",
    "பூஜ்ஜியம்,பூஜ்யம்,சைபர்|ஒன்று,ஒன்னு|இரண்டு,ரெண்டு|மூன்று,மூணு|நான்கு,நாலு|ஐந்து,அஞ்சு|ஆறு|ஏழு|எட்டு|ஒன்பது",
    "సున్నా|ఒకటి|రెండు|మూడు|నాలుగు|ఐదు|ఆరు|ఏడు|ఎనిమిది|తొమ్మిది",
    "බිංදුව,බින්දුව|එක|දෙක|තුන|හතර|පහ|හය|හත|අට|නවය,නමය",
    "പൂജ്യം,സീറോ|ഒന്ന്|രണ്ട്|മൂന്ന്|നാല്|അഞ്ച്|ആറ്|ഏഴ്|എട്ട്|ഒൻപത്,ഒമ്പത്,ഒന്‍പത്",
    "ಸೊನ್ನೆ,ಶೂನ್ಯ|ಒಂದು|ಎರಡು|ಮೂರು|ನಾಲ್ಕು|ಐದು|ಆರು|ಏಳು|ಎಂಟು|ಒಂಬತ್ತು",
    "શૂન્ય,ઝીરો|એક|બે|ત્રણ|ચાર|પાંચ,પાઁચ|છ|સાત|આઠ|નવ",
    "ਸਿਫ਼ਰ,ਸਿਫਰ,ਜ਼ੀਰੋ,ਜ਼ੀਰੋ|ਇੱਕ,ਇਕ|ਦੋ|ਤਿੰਨ|ਚਾਰ|ਪੰਜ|ਛੇ|ਸੱਤ|ਅੱਠ|ਨੌਂ,ਨੌ",
    "~ศูนย์|หนึ่ง|สอง,โท|สาม|สี่|ห้า|หก|เจ็ด|แปด|เก้า",
    "~ສູນ|ໜຶ່ງ,ຫນຶ່ງ,ນຶ່ງ|ສອງ|ສາມ|ສີ່|ຫ້າ|ຫົກ|ເຈັດ|ແປດ|ເກົ້າ",
    "~សូន្យ|មួយ|ពីរ|បី|បួន|ប្រាំ|ប្រាំមួយ|ប្រាំពីរ|ប្រាំបី|ប្រាំបួន",
    "~သုည|တစ်|နှစ်|သုံး|လေး|ငါး|ခြောက်|ခုနစ်,ခုနှစ်|ရှစ်|ကိုး",
    "không|một,mốt|hai|ba|bốn,tư|năm,lăm|sáu|bảy,bẩy|tám|chín",
    "nol,kosong,sifar|satu|dua|tiga|empat|lima|enam|tujuh|delapan,lapan|sembilan",
    "sero,zero|isa|dalawa|tatlo|apat|lima|anim|pito|walo|siyam",
    "sifuri|moja|mbili|tatu|nne|tano|sita|saba|nane|tisa",
    "ዜሮ|አንድ|ሁለት|ሶስት,ሦስት|አራት|አምስት|ስድስት|ሰባት|ስምንት|ዘጠኝ",
    "тэг|нэг|хоёр|гурав|дөрөв|тав|зургаа|долоо|найм|ес",
    "нөл|бір|екі|үш|төрт|бес|алты|жеті|сегіз|тоғыз",
];

/// The next digit is said once for two or three.
const TWICE: &[&str] = &["double", "doble", "doppel", "doppelt", "dubbel", "dobbel", "dobbelt", "doppio", "डबल", "ডাবল"];
const THRICE: &[&str] = &["triple", "treble", "tripel", "triplo", "ट्रिपल"];
/// Noughts after the digit before them.
const NOUGHTS: &[(&str, &str)] = &[("hundred", "00"), ("thousand", "000"), ("cent", "00"), ("cents", "00"), ("honderd", "00"), ("hundra", "00"), ("hundre", "00"), ("hundrede", "00")];
/// English tens and teens: "ninety nine" is 99.
const TENS: &[(&str, &str)] = &[
    ("ten", "10"), ("eleven", "11"), ("twelve", "12"), ("thirteen", "13"), ("fourteen", "14"), ("fifteen", "15"), ("sixteen", "16"), ("seventeen", "17"),
    ("eighteen", "18"), ("nineteen", "19"), ("twenty", "20"), ("thirty", "30"), ("forty", "40"), ("fifty", "50"), ("sixty", "60"), ("seventy", "70"), ("eighty", "80"), ("ninety", "90"),
];
/// Said between the digits of one number (the last is Pashto "is": "it is 079, 844512").
const BETWEEN: &[&str] = &["and", "dash", "hyphen", "space", "then", "y", "e", "et", "und", "en", "tiret", "strich", "guion", "ده"];

struct Words {
    unspaced: bool,
    digits: HashMap<Vec<char>, char>,
    longest: usize,
}

static WORDS: LazyLock<Vec<Words>> = LazyLock::new(|| {
    DIGITS
        .iter()
        .map(|line| {
            let mut digits = HashMap::new();
            for (n, words) in line.trim_start_matches('~').split('|').enumerate() {
                let digit = char::from_digit(n as u32, 10).unwrap_or('0');
                for w in words.split(',') {
                    digits.insert(fold(w), digit);
                }
            }
            Words { unspaced: line.starts_with('~'), longest: digits.keys().map(Vec::len).max().unwrap_or(0), digits }
        })
        .collect()
});

/// Lower case, and the Arabic letters speech-to-text writes one way or the other as one.
fn fold(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| !matches!(*c, '\u{064B}'..='\u{0652}' | '\u{0640}' | '\u{200B}'..='\u{200F}'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            'ي' | 'ى' => 'ی',
            'ك' => 'ک',
            c => c,
        })
        .collect()
}

/// It ends a group of digits, and may end the number.
fn is_mark(c: char) -> bool {
    matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '\n' | '…' | '，' | '。' | '、' | '；' | '：' | '！' | '？' | '،' | '؛' | '؟' | '।' | '፣' | '።' | '՝' | '։' | '၊' | '။')
}

/// It stands between the digits of one group.
fn is_gap(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '–' | '—' | '－' | '/' | '(' | ')' | '+' | '＋' | '"' | '“' | '”' | '«' | '»' | '「' | '」' | '·' | '・')
}

/// The numbers in `text`, each as the groups of digits it was said in.
fn runs(text: &[char], words: &Words) -> Vec<Vec<String>> {
    runs_and_open(text, words).0
}

/// [`runs`], and how many digits stand at the very end: more of them may follow.
fn runs_and_open(text: &[char], words: &Words) -> (Vec<Vec<String>>, usize) {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut run: Vec<String> = vec![String::new()];
    let mut times = 1;
    let mut after_ten = false;
    let mut i = 0;
    let digit_at = |i: usize| text.get(i).and_then(|&c| crate::extract::typed_digit(c));
    while i < text.len() {
        let c = text[i];
        if let Some(d) = digit_at(i) {
            let group = run.last_mut().expect("never empty");
            (0..times).for_each(|_| group.push(d));
            (times, after_ten) = (1, false);
            i += 1;
            continue;
        }
        if is_gap(c) {
            i += 1;
            continue;
        }
        if is_mark(c) {
            if run.last().is_some_and(|g| !g.is_empty()) {
                run.push(String::new());
            }
            i += 1;
            continue;
        }
        let end = (i..text.len()).find(|&j| is_gap(text[j]) || is_mark(text[j]) || digit_at(j).is_some()).unwrap_or(text.len());
        let (word, len) = if words.unspaced {
            let len = (1..=words.longest.min(end - i)).rev().find(|n| words.digits.contains_key(&text[i..i + n]));
            (&text[i..i + len.unwrap_or(1)], len.unwrap_or(1))
        } else {
            (&text[i..end], end - i)
        };
        i += len;
        let group = run.last_mut().expect("never empty");
        if let Some(&d) = words.digits.get(word) {
            if after_ten && d != '0' {
                group.pop();
            }
            (0..times).for_each(|_| group.push(d));
            (times, after_ten) = (1, false);
            continue;
        }
        after_ten = false;
        let said: String = word.iter().collect();
        let said = said.as_str();
        if TWICE.contains(&said) {
            times = 2;
        } else if THRICE.contains(&said) {
            times = 3;
        } else if let Some((_, noughts)) = NOUGHTS.iter().find(|(w, _)| *w == said && !group.is_empty()) {
            group.push_str(noughts);
        } else if let Some((_, ten)) = TENS.iter().find(|(w, _)| *w == said) {
            group.push_str(ten);
            after_ten = ten.ends_with('0') && *ten != "10";
        } else if !BETWEEN.contains(&said) {
            times = 1;
            out.push(std::mem::replace(&mut run, vec![String::new()]));
        }
    }
    let open = run.iter().map(String::len).sum();
    out.push(run);
    for r in &mut out {
        r.retain(|g| !g.is_empty());
    }
    out.retain(|r| !r.is_empty());
    (out, open)
}

/// A number read out digit by digit in the words of any language here ("ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ…",
/// "nine one two three"), figures among them or not: the digits of each such run, in the
/// language that reads the most of them, and whether most of what `text` says is that (five
/// words or more that are each one digit, and more than every other word of it). Whose number
/// it is, or whether it is right, is not asked. A run counts only word by word: a word that
/// is a digit only in part ("이상" in Korean, whose "이" is two) ends it, and so a sentence
/// that has such syllables among its words is none. Figures alone are not looked at here.
pub fn spelled_out(text: &str) -> (Vec<String>, bool) {
    let folded = fold(text);
    let tokens: Vec<&[char]> = folded.split(|c| is_gap(*c) || is_mark(*c)).filter(|t| !t.is_empty()).collect();
    let mut best: (Vec<String>, bool) = (Vec::new(), false);
    let mut most = 0;
    for words in WORDS.iter() {
        // Some: the token is digits and nothing else; true: said in words.
        let digits = |t: &[char]| -> Option<(String, bool)> {
            if let Some(typed) = t.iter().map(|c| crate::extract::typed_digit(*c)).collect::<Option<String>>() {
                return Some((typed, false));
            }
            if !words.unspaced {
                return words.digits.get(t).map(|d| (d.to_string(), true));
            }
            let (mut out, mut i) = (String::new(), 0);
            while i < t.len() {
                let len = (1..=words.longest.min(t.len() - i)).rev().find(|n| words.digits.contains_key(&t[i..i + n]))?;
                out.push(words.digits[&t[i..i + len]]);
                i += len;
            }
            Some((out, true))
        };
        let (mut runs, mut run, mut worded, mut said) = (Vec::new(), String::new(), false, 0);
        for t in &tokens {
            match digits(t) {
                Some((d, in_words)) => {
                    run.push_str(&d);
                    worded |= in_words;
                    said += usize::from(in_words);
                }
                None if !run.is_empty() && BETWEEN.contains(&t.iter().collect::<String>().as_str()) => {}
                None => {
                    if worded {
                        runs.push(run.clone());
                    }
                    run.clear();
                    worded = false;
                }
            }
        }
        if worded {
            runs.push(run);
        }
        // Thai, Lao, Khmer and Burmese write a sentence without a space in it, and their
        // words for the digits are no part of other words: a long row of them inside one.
        let inside = words.unspaced && words.digits.keys().next().and_then(|k| k.first()).is_some_and(|c| matches!(*c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'));
        if inside {
            let (mut i, mut row) = (0, String::new());
            while i < folded.len() {
                let len = (1..=words.longest.min(folded.len() - i)).rev().find(|n| words.digits.contains_key(&folded[i..i + n]));
                match len {
                    Some(n) => {
                        row.push(words.digits[&folded[i..i + n]]);
                        i += n;
                    }
                    None if is_gap(folded[i]) || is_mark(folded[i]) => i += 1,
                    None => {
                        if row.len() >= MIN_DIGITS + 1 {
                            runs.push(row.clone());
                        }
                        row.clear();
                        i += 1;
                    }
                }
            }
            if row.len() >= MIN_DIGITS + 1 {
                runs.push(row);
            }
        }
        let all: usize = runs.iter().map(String::len).sum();
        if all > most {
            most = all;
            best = (runs, !words.unspaced && said >= 5 && said * 2 > tokens.len());
        }
    }
    best
}

/// How many digits are wrong, missing, too many or the wrong way round.
fn apart(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        rows[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let swap = usize::from(a[i - 1] != b[j - 1]);
            let mut n = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + swap);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                n = n.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = n;
        }
    }
    rows[a.len()][b.len()]
}

/// The digits of a number that are the same however it is written: no country code, no
/// trunk 0.
const CORE_DIGITS: usize = 8;
/// A shorter run of digits is no phone number of its own.
const RUN_MIN: usize = 6;

/// `text` without the number `caller_id` where it is written in digits of any script, with
/// or without its country code and however it is grouped (setting `gemini_caller_number`
/// off: the owner may have put it in a contact's name or note).
pub fn without_caller(text: &str, caller_id: &str) -> String {
    let typed = crate::extract::typed_digit;
    let number: String = caller_id.chars().filter_map(typed).collect();
    let number = number.trim_start_matches('0');
    if number.len() < RUN_MIN || caller_id.chars().any(char::is_alphabetic) {
        return text.to_string();
    }
    let core = &number[number.len().saturating_sub(CORE_DIGITS)..];
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if typed(chars[i]).is_none() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // The run: digits with at most two marks or spaces between them.
        let (mut end, mut digits) = (i, String::new());
        let mut at = i;
        while at < chars.len() && at <= end + 2 {
            match typed(chars[at]) {
                Some(d) => {
                    digits.push(d);
                    end = at + 1;
                }
                None if chars[at].is_alphanumeric() || chars[at] == '\n' => break,
                None => {}
            }
            at += 1;
        }
        let run = digits.trim_start_matches('0');
        if run.contains(core) || (run.len() >= RUN_MIN && number.ends_with(run)) {
            while out.ends_with(['+', '＋', '(', '（']) {
                out.pop();
            }
            out.push('…');
        } else {
            out.extend(&chars[i..end]);
        }
        i = end;
    }
    out
}

/// Whether the last four digits of `number` are in `text`, however they are grouped: what
/// no text for Gemini may have with setting `gemini_caller_number` off.
#[cfg(test)]
pub(crate) fn gives_away(text: &str, number: &str) -> bool {
    let end: String = number.chars().filter(char::is_ascii_digit).collect();
    let close: String = text.chars().filter(|c| !is_gap(*c) && !matches!(c, ' ' | '-' | '.' | '(' | ')')).collect();
    close.contains(&end[end.len() - 4..])
}

/// The caller's number the ways it is said: at home, and from abroad.
pub struct Own {
    ways: Vec<String>,
    /// Without country code or trunk prefix.
    national: String,
}

impl Own {
    /// None: hidden, or too short to tell a slip from another number.
    pub fn of(caller_id: &str, region: Option<&str>) -> Option<Self> {
        let digits: String = caller_id.chars().filter(char::is_ascii_digit).collect();
        if caller_id.chars().any(char::is_alphabetic) {
            return None;
        }
        let known = crate::phone_region::normalize(caller_id, region).and_then(|n| {
            let code = crate::phone_region::calling_code(n.country)?;
            Some((code, n.e164.strip_prefix('+')?.strip_prefix(code)?.to_string()))
        });
        let (ways, national) = match known {
            Some((code, national)) => {
                let trunk = match code {
                    "7" | "375" => "8",
                    "36" => "06",
                    _ => "0",
                };
                let mut ways = vec![format!("{trunk}{national}"), national.clone(), format!("{code}{national}"), format!("00{code}{national}"), format!("{code}0{national}")];
                // A number dialled at home as it came in counts as well.
                ways.push(digits);
                (ways, national)
            }
            None => (vec![digits.clone(), format!("0{digits}")], digits.trim_start_matches('0').to_string()),
        };
        (national.len() >= MIN_DIGITS).then_some(Self { ways, national })
    }

    /// `said` is this number or nearly: how far off it is, and the way it was said.
    fn near(&self, said: &str) -> Option<(usize, &str)> {
        if said.len() < MIN_DIGITS {
            return None;
        }
        self.ways
            .iter()
            .filter_map(|way| {
                let off = apart(said, way);
                if off <= MAX_OFF.min(self.national.len() - MIN_DIGITS + 1) {
                    return Some((off, way.as_str()));
                }
                if self.misses_a_pair(said, way) {
                    return Some((MAX_OFF, way.as_str()));
                }
                // The end of it is missing, and one digit of the rest may be wrong.
                let cut = way.len().checked_sub(said.len()).filter(|n| (1..=MAX_CUT).contains(n))?;
                (apart(said, &way[..said.len()]) <= 1).then_some((MAX_OFF + cut, way.as_str()))
            })
            .min_by_key(|(off, way)| (*off, *way == self.ways[0] && !said.starts_with(&way[..1])))
    }

    /// Digits are said two by two in French or Danish, and a whole pair gets lost
    /// ("vingt-deux, quarante-deux" as 42): that is one slip, and one more digit of the
    /// rest may be wrong. A number as long as this one is never taken for it so, nor one
    /// with another end: only its beginning may have been said.
    fn misses_a_pair(&self, said: &str, way: &str) -> bool {
        self.national.len() >= MIN_DIGITS + MAX_OFF
            && said.len() < way.len()
            && said[said.len() - 2..] == way[way.len() - 2..]
            && (way.len().saturating_sub(self.national.len())..way.len() - 1).any(|i| apart(said, &[&way[..i], &way[i + 2..]].concat()) <= 1)
    }

    /// The number the AI has read out in `reply` is a digit or two off this one. `over`:
    /// the reply has ended; until then only a number with other words after it counts,
    /// since the rest of its digits may still be coming.
    pub fn said_wrong(&self, reply: &str, over: bool) -> Option<Slip> {
        let mut reply = reply;
        if !over {
            // The last word may be cut in two.
            let end = reply.char_indices().rev().find(|(_, c)| is_gap(*c) || is_mark(*c)).map(|(i, c)| i + c.len_utf8())?;
            reply = &reply[..end];
            let said = fold(reply);
            if WORDS.iter().any(|words| runs_and_open(&said, words).1 >= 3) {
                return None;
            }
        }
        slip(number_in(reply, self)?)
    }

    /// `said` has as many digits as this number has in one of the ways it is said: none of
    /// it is missing, nor was it read as something else.
    pub fn as_long_as(&self, said: &str) -> bool {
        self.ways.iter().any(|way| way.len() == said.len())
    }

    /// `text` has this very number in it, whole.
    pub fn reads_right(&self, text: &str) -> bool {
        matches!(number_in(text, self), Some(Number::Theirs { off: 0, .. }))
    }

    /// `heard`, a reply that was cut off, ends in the middle of this number: its first
    /// digits are the last thing in it, and it was not in there whole before.
    pub fn broken_off(&self, heard: &str) -> bool {
        let text = fold(heard);
        !self.reads_right(heard)
            && WORDS.iter().any(|words| {
                let (runs, open) = runs_and_open(&text, words);
                let said = runs.last().filter(|_| open >= 3).map(|r| r.concat()).unwrap_or_default();
                !said.is_empty() && self.ways.iter().any(|way| said.len() < way.len() && apart(&said, &way[..said.len()]) <= usize::from(said.len() > 4))
            })
    }

    /// The AI has read this very number out to them.
    fn was_read(&self, talk: &[(bool, String)]) -> bool {
        talk.iter().any(|(caller, text)| !caller && matches!(number_in(text, self), Some(Number::Theirs { off: 0, .. })))
    }

    /// The wrong number the AI read out (`slip`) is the caller's own word for it: another
    /// number, or this one given again after the right one was read to them, or after the
    /// AI was told how it differs (`told`).
    pub fn is_what_they_left(&self, slip: &Slip, talk: &[(bool, String)], told: bool) -> bool {
        let left = talk.iter().enumerate().rev().filter(|(_, (caller, _))| *caller).find_map(|(i, (_, text))| Some((i, number_in(text, self)?)));
        match left {
            Some((_, Number::Another)) => true,
            Some((at, Number::Theirs { said, off, .. })) => {
                off > 0 && said.trim_start_matches('0') == slip.said.trim_start_matches('0') && (told || self.was_read(&talk[..at]))
            }
            None => false,
        }
    }

    /// `said` is only the last digits of it, put right: "it ends in 7939".
    fn is_the_end(&self, said: &str) -> bool {
        said.len() < self.national.len() && apart(said, &self.national[self.national.len() - said.len()..]) <= MAX_OFF
    }
}

/// The last phone number in some words.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Number {
    Theirs { said: String, off: usize, digits: String },
    Another,
}

fn number_in(text: &str, own: &Own) -> Option<Number> {
    let text = fold(text);
    let mut best: Option<Number> = None;
    let mut another = false;
    for words in WORDS.iter() {
        for run in runs(&text, words).iter().rev() {
            let whole = run.concat();
            // Said twice over in one breath: each time by itself.
            let twice = whole.len() > own.national.len() * 8 / 5 + 3;
            let groups = if twice { run.len() } else { 0 };
            let parts = (0..groups).flat_map(|from| (from + 1..=groups).map(move |to| run[from..to].concat()));
            let found = std::iter::once(whole.clone())
                .chain(parts)
                .filter_map(|said| own.near(&said).map(|(off, way)| Number::Theirs { off, digits: way.to_string(), said }))
                .min_by_key(|n| if let Number::Theirs { off, .. } = n { *off } else { usize::MAX });
            if let Some(Number::Theirs { off, .. }) = &found {
                if !matches!(&best, Some(Number::Theirs { off: o, .. }) if o <= off) {
                    best = found;
                }
                break;
            }
            if whole.len() > MIN_DIGITS && !own.is_the_end(&whole) {
                another = true;
                break;
            }
        }
    }
    best.or(another.then_some(Number::Another))
}

fn slip(n: Number) -> Option<Slip> {
    match n {
        Number::Theirs { said, off, digits } if (1..=MAX_OFF).contains(&off) => Some(Slip { said, digits }),
        _ => None,
    }
}

/// The caller's last words hold a number heard a digit or two off the one they call from,
/// and the AI is about to answer them. None too when the right one was read to them
/// before: then the one they give is theirs to give.
pub fn misheard(talk: &[(bool, String)], own: &Own) -> Option<Slip> {
    let at = talk.iter().rposition(|(caller, _)| *caller)?;
    slip(number_in(&talk[at].1, own)?).filter(|_| !own.was_read(&talk[..at]))
}

/// On a call the AI makes the number is the one it gives out: their last word on it has a
/// digit or two wrong, and the AI has not read the right one to them since.
pub fn taken_down_wrong(talk: &[(bool, String)], own: &Own) -> Option<Slip> {
    let from = talk.iter().rposition(|(theirs, text)| !theirs && own.reads_right(text)).map_or(0, |i| i + 1);
    talk[from..].iter().rev().filter(|(theirs, _)| *theirs).find_map(|(_, text)| number_in(text, own)).and_then(slip)
}

/// The same once the call is over: the last time either side said this number whole it had a
/// digit or two wrong.
pub fn left_wrong(talk: &[(bool, String)], own: &Own) -> Option<Slip> {
    let said = |text: &str| match number_in(text, own) {
        Some(Number::Theirs { off, said, digits }) if off <= MAX_OFF => Some(Number::Theirs { off, said, digits }),
        _ => None,
    };
    talk.iter().rev().find_map(|(_, text)| said(text)).and_then(slip)
}

/// What the AI is to be told of the number the caller left, now that it has answered
/// them. `talk`: who spoke (true: the caller) and what, in order. None: there is
/// nothing to tell, for they left none or another one, the number is hidden, or the AI
/// has just read the right one to them.
pub fn to_tell(talk: &[(bool, String)], caller_id: &str, region: Option<&str>) -> Option<Tell> {
    let own = Own::of(caller_id, region)?;
    let (at, heard) = talk.iter().enumerate().rev().filter(|(_, (caller, _))| *caller).find_map(|(i, (_, text))| Some((i, number_in(text, &own)?)))?;
    let Number::Theirs { said, off, digits } = heard else {
        return None;
    };
    let answers: Vec<&str> = talk[at + 1..].iter().filter(|(caller, _)| !caller).map(|(_, text)| text.as_str()).collect();
    if answers.is_empty() {
        return None;
    }
    match answers.iter().rev().find_map(|text| number_in(text, &own)) {
        Some(Number::Theirs { off: 0, .. }) => None,
        Some(Number::Theirs { said, digits, .. }) => Some(Tell::Differs { said, digits }),
        _ if off == 0 => Some(Tell::Same { digits }),
        _ => Some(Tell::Differs { said, digits }),
    }
}

/// They take back what was said or read out ("no", "sorry", "it should be"), folded
/// ([`crate::urgency::fold_spaced`]) as whole words.
const CORRECTS: &[&str] = &[
    "no", "nope", "not", "wrong", "incorrect", "correction", "actually", "sorry", "i mean", "mistake", "should be", "perdón", "corrijo", "me equivoqué", "en realidad", "mejor dicho", "não", "desculpe", "aliás", "errado", "na verdade", "quase", "non", "pardon", "erreur", "plutôt", "en fait",
    "nein", "nicht", "falsch", "entschuldigung", "korrektur", "sondern", "scusi", "sbagliato", "anzi", "correggo", "nee", "niet", "fout", "nie", "przepraszam", "pomyłka", "poprawka", "ne", "není", "oprava", "správně", "správne", "špatně", "zle", "omlouvám se", "nem", "bocsánat", "helyesen", "tévedtem",
    "nu", "scuze", "greșit", "corect este", "нет", "не", "извините", "ошибка", "ошибся", "ошиблась", "неправильно", "правильно", "точнее", "ні", "вибачте", "помилка", "помилився", "помилилась", "грешка", "извинете", "поправка", "pogrešno", "greška", "ispravno", "ispravka", "погрешно", "исправно",
    "όχι", "λάθος", "συγγνώμη", "σωστό", "hayır", "değil", "yanlış", "düzeltiyorum", "doğrusu", "xeyr", "yox", "səhv", "jo", "gabim", "saktë", "không", "sai", "nhầm", "xin lỗi", "bukan", "salah", "maaf", "tidak", "koreksi", "ralat", "hapana", "samahani", "hindi", "mali", "nej", "nei", "fel", "forkert", "feil", "inte", "ikke", "ei", "väärin", "anteeksi",
    "لا", "خطأ", "غلط", "عفوا", "آسف", "الصحيح", "تصحيح", "نه", "اشتباه", "ببخشید", "לא", "טעות", "סליחה", "תיקון", "नहीं", "गलत", "माफ", "सही", "না", "ভুল", "দুঃখিত", "সঠিক", "نہیں", "معاف", "არა", "შეცდომა", "ბოდიში", "ոչ", "սխալ", "ներեցեք",
];
const CORRECTS_GLUED: &[&str] = &[
    "不是", "不對", "錯", "更正", "應該是", "抱歉", "唔係", "いいえ", "いや", "違い", "違う", "ちがう", "ちがいます", "訂正", "間違", "正しくは", "じゃなく", "ではなく", "すみません", "아니", "틀렸", "틀려", "잘못", "정정", "죄송", "ไม่ใช่", "ผิด", "ขอโทษ", "แก้ไข", "ບໍ່ແມ່ນ", "မဟုတ်", "មិនមែន", "ខុស",
];
/// Right before a number (or, where the language has it so, right after): not that one.
const NOT_THIS: &[&str] = &["not", "nicht", "pas", "non", "no", "não", "nie", "ne", "не", "nije", "није", "niet", "inte", "ikke", "không phải", "bukan", "değil", "नहीं", "ليس", "مش", "לא"];
const NOT_THIS_GLUED: &[&str] = &["不是", "唔係", "じゃなく", "ではなく", "아니라", "아니고", "말고", "ไม่ใช่"];
/// It is the last digits, or the first, that they say again.
const THE_END: &[&str] = &["end", "ends", "ending", "last", "final", "termina", "terminan", "últimos", "últimas", "finit", "derniers", "ende", "endet", "letzten", "finisce", "ultime", "ultimi", "eindigt", "laatste", "koniec", "końcówka", "ostatnie", "konec", "končí", "poslední", "конец", "конце", "последние", "кінці", "останні", "sonu", "cuối", "akhir", "terakhir", "hulihan", "الآخر", "آخر", "नंबर के आखिर", "आखिरी", "שיגמר", "בסוף"];
const THE_END_GLUED: &[&str] = &["最後", "後面", "末", "尾", "下三", "終わり", "끝", "뒤", "마지막", "ลงท้าย", "สุดท้าย"];
const THE_START: &[&str] = &["start", "starts", "starting", "begins", "beginning", "empieza", "comienza", "principio", "começa", "início", "commence", "début", "beginnt", "anfang", "vorne", "inizia", "inizio", "begint", "zaczyna", "początek", "začíná", "začátek", "начинается", "начало", "починається", "başı", "đầu", "awal", "depan", "أوله", "بداية", "शुरू"];
const THE_START_GLUED: &[&str] = &["開頭", "前面", "最初", "はじめ", "앞", "처음", "ขึ้นต้น"];
/// A country code said in words: "plus four two zero".
const PLUS: &[&str] = &["plus", "más", "mas", "mais", "più", "плюс", "συν", "artı", "cộng", "زائد", "بلس", "प्लस", "plusz"];
const PLUS_GLUED: &[&str] = &["加", "プラス", "플러스", "บวก"];

struct Cues {
    spaced: Vec<String>,
    glued: Vec<String>,
}

impl Cues {
    fn of(spaced: &[&str], glued: &[&str]) -> Self {
        Self { spaced: spaced.iter().map(|w| crate::urgency::fold_spaced(w)).collect(), glued: glued.iter().map(|w| crate::urgency::fold_compact(w)).collect() }
    }

    fn is_in(&self, text: &str) -> bool {
        let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
        self.spaced.iter().any(|w| spaced.contains(w.as_str())) || self.glued.iter().any(|w| compact.contains(w.as_str()))
    }

    fn begins(&self, text: &str) -> bool {
        let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
        self.spaced.iter().any(|w| spaced.starts_with(w.as_str())) || self.glued.iter().any(|w| compact.starts_with(w.as_str()))
    }

    fn ends(&self, text: &str) -> bool {
        let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
        self.spaced.iter().any(|w| spaced.ends_with(w.as_str())) || self.glued.iter().any(|w| compact.ends_with(w.as_str()))
    }
}

static CORRECT: LazyLock<Cues> = LazyLock::new(|| Cues::of(CORRECTS, CORRECTS_GLUED));
static NOT_THAT: LazyLock<Cues> = LazyLock::new(|| Cues::of(NOT_THIS, NOT_THIS_GLUED));
static AT_END: LazyLock<Cues> = LazyLock::new(|| Cues::of(THE_END, THE_END_GLUED));
static AT_START: LazyLock<Cues> = LazyLock::new(|| Cues::of(THE_START, THE_START_GLUED));
static PLUS_SAID: LazyLock<Cues> = LazyLock::new(|| Cues::of(PLUS, PLUS_GLUED));

/// What a caller made, in what they said next, of a number they had given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Given {
    /// Nothing: it stands.
    AsSaid,
    /// They put a part of it right: the whole number now.
    PutRight(String),
    /// They took it back, and what they said for it does not make a whole number.
    TakenBack,
}

/// Digits they said, fewer than a whole number has, in one sentence.
struct Part {
    digits: String,
    /// With a plus: a country code.
    code: bool,
    /// The plus is written, not a word that has other uses.
    typed: bool,
    /// "Not that one".
    denied: bool,
}

/// `text` begins the way one does who takes back what was said ("No, …", "Sorry, …").
pub fn begins_correcting(text: &str) -> bool {
    CORRECT.begins(text)
}

/// `number` (digits, a plus before them or not), the last whole one the caller gave,
/// after `next`, their own words from there on: "no, the code is +420", "it ends in 0194,
/// not 0193". Two numbers they give one after the other are two: only words that take
/// something back, or a country code by itself, change it.
pub fn put_right(number: &str, next: &str) -> Given {
    let mut number = number.to_string();
    let mut given = Given::AsSaid;
    let mut before = false;
    // "Not 0193." waits for what it is instead.
    let mut denied: Vec<Part> = Vec::new();
    for sentence in sentences(next) {
        let here = CORRECT.is_in(&sentence);
        let mut parts = parts_of(&sentence);
        if parts.is_empty() {
            before = here;
            continue;
        }
        parts.splice(0..0, denied.drain(..));
        let says = here || before;
        before = here;
        // Something else with a number in it: "no, at half past ten".
        let other = crate::preflight::names_clock(&sentence) || crate::preflight::names_date(&sentence);
        match fitted(&number, &parts, says, &sentence) {
            Some(Given::PutRight(n)) => {
                number = n.clone();
                given = Given::PutRight(n);
            }
            Some(Given::TakenBack) if (here || AT_END.is_in(&sentence)) && !other => {
                given = Given::TakenBack;
                denied = parts.into_iter().filter(|p| p.denied).collect();
            }
            _ => {}
        }
    }
    given
}

/// `number` with `parts` put in their place. None: they are about something else.
fn fitted(number: &str, parts: &[Part], says: bool, sentence: &str) -> Option<Given> {
    let plus = number.starts_with('+');
    let digits = number.trim_start_matches('+');
    if let Some(code) = parts.iter().rev().find(|p| p.code && !p.denied).map(|p| p.digits.as_str()) {
        if !says && (plus || !parts.iter().any(|p| p.typed)) {
            return None;
        }
        if plus && digits.starts_with(code) {
            return Some(Given::AsSaid);
        }
        let known = crate::phone_region::country_of_code(code).is_some();
        let with = |rest: &str| Some(format!("+{code}{}", rest)).filter(|n| known && crate::phone_region::normalize(n, None).is_some());
        let put = if plus {
            // As many digits as they say now; else after the code it was taken for.
            let was = crate::phone_region::normalize(number, None).and_then(|n| crate::phone_region::calling_code(n.country)).map(str::len);
            std::iter::once(code.len()).chain(was).find_map(|cut| with(digits.get(cut..)?))
        } else {
            with(digits.trim_start_matches('0'))
        };
        return match put {
            Some(n) => Some(Given::PutRight(n)),
            None => says.then_some(Given::TakenBack),
        };
    }
    if !says {
        return None;
    }
    let sign = if plus { "+" } else { "" };
    let set = |at: usize, new: &str| Some(Given::PutRight(format!("{sign}{}{new}{}", &digits[..at], &digits[at + new.len()..])));
    let places = |part: &str| (0..=digits.len().saturating_sub(part.len())).filter(|&i| digits[i..].starts_with(part)).collect::<Vec<_>>();
    let (there, new): (Vec<&Part>, Vec<&Part>) = parts.iter().filter(|p| !p.code && p.digits.len() < digits.len()).partition(|p| !places(&p.digits).is_empty());
    // "Not 0194": the number has something else there already.
    let Some(part) = new.iter().rev().find(|p| !p.denied) else {
        let whole = parts.iter().any(|p| p.digits.len() >= digits.len());
        return Some(if whole || there.iter().any(|p| p.denied) { Given::TakenBack } else { Given::AsSaid });
    };
    let part = part.digits.as_str();
    let len = part.len();
    // "0194, not 0193": in the place of the one that is wrong.
    if let Some(old) = there.iter().rev().find(|p| p.digits.len() == len) {
        if let [at] = places(&old.digits)[..] {
            return set(at, part);
        }
    }
    for (cue, at) in [(&*AT_END, digits.len() - len), (&*AT_START, 0)] {
        if cue.is_in(sentence) {
            // Most of it as before: else it is the end of something else.
            return if apart(&digits[at..at + len], part) <= len.div_ceil(2) { set(at, part) } else { Some(Given::TakenBack) };
        }
    }
    if len < 3 {
        return Some(Given::AsSaid);
    }
    let off: Vec<(usize, usize)> = (0..=digits.len() - len).map(|i| (apart(&digits[i..i + len], part), i)).collect();
    let least = off.iter().map(|(n, _)| *n).min().unwrap_or(usize::MAX);
    let near: Vec<usize> = off.iter().filter(|(n, _)| *n == least).map(|(_, i)| *i).collect();
    match near[..] {
        [at] if least <= if len < 5 { 1 } else { MAX_OFF } => set(at, part),
        _ => Some(Given::TakenBack),
    }
}

/// The sentences of `text`; the points inside a number end none.
fn sentences(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut from = 0;
    for i in 0..c.len() {
        let end = matches!(c[i], '。' | '！' | '？' | '؟' | '।' | '۔' | '\n') || (matches!(c[i], '.' | '!' | '?') && c.get(i + 1).is_none_or(|n| n.is_whitespace()));
        if end || i + 1 == c.len() {
            out.push(c[from..=i].iter().collect());
            from = i + 1;
        }
    }
    out
}

/// The digits said in `sentence`: typed, else in the words of the language that reads
/// the most.
fn parts_of(sentence: &str) -> Vec<Part> {
    // Clause by clause: "0194, not 0193" is two.
    let clauses: Vec<&str> = sentence.split([',', ';', '，', '；', '、', '،', '؛']).collect();
    let read = |words: &Words| -> Vec<(usize, String)> {
        clauses.iter().enumerate().flat_map(|(i, clause)| runs(&fold(clause), words).into_iter().map(move |run| (i, run.concat()))).filter(|(_, d)| d.len() >= 2).collect()
    };
    // Typed digits are the number: a word beside them may only sound like one.
    let typed = read(&Words { unspaced: false, digits: HashMap::new(), longest: 0 });
    let best = if typed.is_empty() { WORDS.iter().map(read).max_by_key(|parts| parts.iter().map(|(_, d)| d.len()).sum::<usize>()).unwrap_or_default() } else { typed };
    let folded: Vec<String> = clauses.iter().map(|c| fold(c).into_iter().collect()).collect();
    best.into_iter()
        .map(|(i, digits)| {
            let clause = folded[i].as_str();
            // Where typed digits of it stand in the clause, for the words beside them.
            let ascii: String = clause.chars().map(|c| crate::extract::typed_digit(c).unwrap_or(c)).collect();
            let at = ascii.find(digits.as_str());
            let (head, tail) = match at {
                Some(at) => (&ascii[..at], &ascii[at + digits.len()..]),
                None => (ascii.as_str(), ""),
            };
            let typed_plus = head.trim_end().ends_with(['+', '＋']);
            let code = digits.len() <= 4 && (typed_plus || PLUS_SAID.is_in(if at.is_some() { head } else { clause }));
            let only_after = ["じゃなく", "ではなく", "아니라", "아니고", "말고", "değil", "नहीं"].iter().any(|w| crate::urgency::fold_compact(tail).starts_with(&crate::urgency::fold_compact(w)));
            let denied = only_after || (at.is_some() && NOT_THAT.ends(head));
            Part { digits, code, typed: typed_plus, denied }
        })
        .collect()
}

impl Own {
    /// `number` is this one, or a slip or two off it.
    pub fn is_nearly(&self, number: &str) -> bool {
        let digits: String = number.chars().filter(char::is_ascii_digit).collect();
        self.near(&digits).is_some_and(|(off, _)| off <= MAX_OFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_callers_number_is_taken_out_however_it_is_written() {
        for (caller, text) in [
            ("+886912345678", "Lee 0912-345-678, office"),
            ("0912345678", "王先生（+886 912 345 678）"),
            ("+886912345678", "0912345678"),
            ("+12025550143", "Ana (202) 555-0143 trabajo"),
            ("+12025550143", "Анна, +1 202 555 0143"),
            ("+12025550143", "سامي ٢٠٢٥٥٥٠١٤٣"),
            ("+12025550143", "สมชาย ๒๐๒-๕๕๕-๐๑๔๓"),
            ("+12025550143", "राम २०२५५५०१४३"),
            ("+12025550143", "call 5550143 after six"),
        ] {
            let left = without_caller(text, caller);
            assert!(left.contains('…') && !left.chars().any(char::is_numeric), "{caller} {text}: {left}");
        }
        assert_eq!(without_caller("Lee 0912-345-678, office 0223456789.\nRoom 12", "+886912345678"), "Lee …, office 0223456789.\nRoom 12");
        // Another number, a date, a hidden caller, a short number: untouched, letter for letter.
        for (caller, text) in [
            ("+12025550143", "Ben 415 555 0199, since 2026-11-14 (10:30)"),
            ("+12025550143", "👩‍👩‍👧 ครอบครัว 12 คน, नमस्ते"),
            ("", "Lee 0912345678"),
            ("unknown (from abroad)", "Lee 0912345678"),
            ("110", "call 110 in an emergency"),
        ] {
            assert_eq!(without_caller(text, caller), text, "{caller}");
        }
    }

    /// The last whole number, and the caller's words after it.
    #[test]
    fn a_part_they_put_right_goes_into_the_number_before() {
        let right = |n: &str| Given::PutRight(n.to_string());
        for (number, next, want) in [
            // The simulated Czech call: the code was wrong, the rest was not.
            ("+402600000719", " Raději to po mně zopakujte.\nNe, ne, tam je trojka. Správně je +420. Takže už by to mělo být v pořádku. Děkuji, na shledanou.", right("+420600000719")),
            ("+402600000719", "\nNe, správně je plus čtyři dva nula.", right("+420600000719")),
            ("+48600000123", "\nNein, die Vorwahl ist +49.", right("+49600000123")),
            ("0600000123", "\nEl prefijo es +34.", right("+34600000123")),
            ("2025550193", "\nSorry, it's 0194, not 0193.", right("2025550194")),
            ("2025550193", "\nNo, not 0193. 0194.", right("2025550194")),
            ("0900000719", "\n不對，最後是729。", right("0900000729")),
            ("0900000719", "\n不是719，是729", right("0900000729")),
            ("09000000719", "\n違います。719じゃなくて729です。", right("09000000729")),
            ("01000000719", "\n아니요, 끝이 729예요.", right("01000000729")),
            ("0600000719", "\nNon, pardon, ça finit par 729.", right("0600000729")),
            ("99000000719", "\nНет, в конце 729.", right("99000000729")),
            ("0500000719", "\nلا، الصحيح 729.", right("0500000729")),
            ("0800000719", "\nไม่ใช่ครับ ลงท้าย 729", right("0800000729")),
        ] {
            assert_eq!(put_right(number, next), want, "{number} {next}");
        }
    }

    #[test]
    fn what_does_not_fit_takes_the_number_back() {
        for (number, next) in [
            ("+402600000719", "\nNe, správně je +999."),
            ("2025550193", "\nNo, it's 4477."),
            ("0900000719", "\n不對，是8866。"),
            ("0600000719", "\nNon, c'est 4477."),
        ] {
            assert_eq!(put_right(number, next), Given::TakenBack, "{number} {next}");
        }
    }

    #[test]
    fn other_numbers_and_the_same_one_again_change_nothing() {
        for (number, next) in [
            ("2025550193", " Extension 123. Thank you."),
            ("2025550193", "\nNo, that's all. My order number is 4471."),
            ("2025550193", "\nNo, tomorrow at 10:30."),
            ("2025550193", "\nYes, 0193."),
            ("2025550193", "\nNo, it ends in 0193."),
            ("2025550193", "\nNo, not 0194."),
            ("+420600000719", "\nNe, správně je +420."),
            ("0900000719", "\n不用了，謝謝。"),
            ("0600000719", "\nLe code postal est 75011."),
            ("0500000719", "\nשלום, 15 דקות."),
            ("0600000719", "\nÇa fait plus 20 euros."),
        ] {
            assert_eq!(put_right(number, next), Given::AsSaid, "{number} {next}");
        }
    }

    fn told(caller: &str, ai: &str, id: &str, region: &str) -> Option<Tell> {
        to_tell(&[(false, "Hello?".into()), (true, caller.into()), (false, ai.into())], id, Some(region))
    }

    fn differs(said: &str, digits: &str) -> Option<Tell> {
        Some(Tell::Differs { said: said.into(), digits: digits.into() })
    }

    fn same(digits: &str) -> Option<Tell> {
        Some(Tell::Same { digits: digits.into() })
    }

    #[test]
    fn a_digit_wrong_missing_or_too_many_is_told_with_the_right_number() {
        // One is another digit: 么 heard as nine.
        assert_eq!(told("號碼是0992。345。678。你可以確認一下嗎？", "您留的電話是零九九二、三四五、六七八，對嗎？", "+886912345678", "tw"), differs("0992345678", "0912345678"));
        // One is missing.
        assert_eq!(told("زما شمیره 079 ده. 234567.", "ستاسو شمیره صفر، اووه، نهه، دوه، درې، څلور، پنځه، شپږ، اووه ده، سمه ده؟", "+93791234567", "af"), differs("079234567", "0791234567"));
        assert_eq!(told("شماره من ۰۷۹۲۳۴۵۶۷ است", "سمه ده؟", "+93791234567", "af"), differs("079234567", "0791234567"));
        // One too many, in the middle and at the beginning.
        assert_eq!(told("Mijn nummer is 997336668.", "Klopt dat?", "+29799733668", "aw"), differs("997336668", "99733668"));
        assert_eq!(told("o contacto é 1 9 2 3 4 5 6 7 8 9", "Certo.", "+244923456789", "ao"), differs("1923456789", "923456789"));
        // Two the wrong way round, only in what the AI read back.
        assert_eq!(told("10 23 89 55", "10 23 98 55, ikke?", "+4510238955", "dk"), differs("10239855", "10238955"));
        // Greenland has six: 10 23 98 for 10 23 89, but no two of them.
        assert_eq!(told("ringe tilbage på 10 23 98?", "Ti, treogtyve, otteoghalvfems?", "+299102389", "gl"), differs("102398", "102389"));
        assert_eq!(told("ringe tilbage på 10 32 98?", "Ja.", "+299102389", "gl"), None);
        // One is missing at first, and the AI only asks whether to read it.
        assert_eq!(told("رقمي ده. 0919986654 ممكن تعيد ورايا؟", "تحب أأكده؟", "+249199866564", "sd"), differs("0919986654", "0199866564"));
        // The end is missing.
        assert_eq!(told("ჩემი ნომერია +995992785. სწორად ჩაიწერეთ?", "უკვე მაქვს", "+995992789252", "ge"), differs("995992785", "995992789252"));
        // A country code of another place in front.
        assert_eq!(told("+778 99 25 412", "C'est noté.", "+6789925412", "vu"), differs("7789925412", "6789925412"));
    }

    #[test]
    fn the_same_number_however_said_is_settled() {
        assert_eq!(told("Broj je +38299112871, neka mi pročita.", "Zabeležio sam broj sa kog zovete.", "+38299112871", "me"), same("38299112871"));
        assert_eq!(told("Номерът ми е 0999 395 78. Ще го повторите ли?", "Виждам, че се обаждате точно от него.", "+35999939578", "bg"), same("099939578"));
        // Read to them already: nothing to say.
        assert_eq!(told("It's 202 555 0143.", "So that's two oh two, five five five, oh one four three?", "+12025550143", "us"), None);
        // Not answered yet.
        assert_eq!(to_tell(&[(true, "202 555 0143".into())], "+12025550143", Some("us")), None);
    }

    #[test]
    fn another_number_and_a_hidden_one_are_left_alone() {
        assert_eq!(told("Call me on 415 555 0199.", "Got it.", "+12025550143", "us"), None);
        for hidden in ["", "unknown", "private", "110"] {
            assert_eq!(told("Call me on 202 555 0143.", "Got it.", hidden, "us"), None, "{hidden:?}");
        }
        assert_eq!(told("See you on 2027-01-05 at 10:30.", "Fine.", "+12025550143", "us"), None);
        // The number they gave last counts.
        let talk = [(true, "It's 202 555 0193.".to_string()), (false, "202 555 0193?".into()), (true, "Take my office, 415 555 0199.".into()), (false, "Sure.".into())];
        assert_eq!(to_tell(&talk, "+12025550143", Some("us")), None);
    }

    fn own(id: &str, region: &str) -> Own {
        Own::of(id, Some(region)).unwrap()
    }

    fn slipped(said: &str, digits: &str) -> Option<Slip> {
        Some(Slip { said: said.into(), digits: digits.into() })
    }

    /// Words of simulated calls: what the caller's number was taken for is known before
    /// the AI reads it back.
    #[test]
    fn a_number_heard_wrong_is_known_before_it_is_read_back() {
        for (heard, id, region, said, digits) in [
            ("ورقمي هو 01998666564. ممكن تعيد ورايا؟", "+249199866564", "sd", "01998666564", "0199866564"),
            ("reach me on 991111469. Can you read that back?", "+97399111469", "bh", "991111469", "99111469"),
            ("ဦးရဲ့ ဖုန်းနံပါတ်က 09962671 ဖြစ်ပါတယ်။", "+9599624671", "mm", "09962671", "099624671"),
            // A pair of digits is gone, and a 3 is in it.
            ("Mon numéro, c'est le 039.96.21.42. Vous pouvez me le relire ?", "+261996212242", "mg", "039962142", "0996212242"),
            ("我電話是0900-000-799。", "+886900000719", "tw", "0900000799", "0900000719"),
            ("Det var faktisk 29 99 10 23 89.", "+299102389", "gl", "2999102389", "299102389"),
        ] {
            let talk = [(false, "Hello?".to_string()), (true, heard.to_string())];
            assert_eq!(misheard(&talk, &own(id, region)), slipped(said, digits), "{heard}");
        }
        // Right, another one, or only the beginning of one: nothing.
        for heard in ["It's 202 555 0143.", "Call 415 555 0199.", "It's 202 555.", "It's 202 555 0.", "Tomorrow at 10:30."] {
            assert_eq!(misheard(&[(true, heard.into())], &own("+12025550143", "us")), None, "{heard}");
        }
    }

    #[test]
    fn a_number_they_give_again_after_the_right_one_is_theirs() {
        let me = own("+12025550143", "us");
        let mut talk = vec![(true, "It's 202 555 0193.".to_string()), (false, "Got it, 202 555 0193?".into()), (true, "No, it's 202 555 0193.".into())];
        assert_eq!(misheard(&talk, &me), slipped("2025550193", "2025550143"), "the right one was never read to them");
        talk[1].1 = "So 202 555 0143?".into();
        assert_eq!(misheard(&talk, &me), None);
        let read = me.said_wrong("Then it is 202 555 0193.", true).unwrap();
        assert!(me.is_what_they_left(&read, &talk, false));
    }

    #[test]
    fn a_number_the_ai_reads_wrong_is_put_right_unless_it_is_what_they_left() {
        let dk = own("+299102389", "gl");
        let read = dk.said_wrong("Selvfølgelig, jeg har noteret dit nummer som 29 99 10 23 89, og jeg giver det videre.", true);
        assert_eq!(read, slipped("2999102389", "299102389"));
        // They said it right.
        assert!(!dk.is_what_they_left(&read.unwrap(), &[(true, "Der er 2 99 10 23 89.".to_string())], true));
        assert!(own("+5599217737939", "br").said_wrong("É 99 2177 376939. Certo?", true).is_some());
        let tw = own("+886912345678", "tw");
        let read = tw.said_wrong("您留的電話是零九九二、三四五、六七八，對嗎？", true).unwrap();
        assert_eq!(Some(read.clone()), slipped("0992345678", "0912345678"));
        assert!(tw.is_what_they_left(&read, &[(true, "打0988123456".into())], false), "another number");
        assert!(tw.is_what_they_left(&read, &[(true, "0992345678".into())], true), "told, and it is still read so");
        assert!(!tw.is_what_they_left(&read, &[(true, "0992345678".into())], false));
    }

    /// A reply is read as it comes: the right number is never taken for a wrong one while
    /// its last digits are on their way, and a wrong one is seen soon after its last.
    #[test]
    fn a_number_half_said_is_waited_for() {
        for (id, region, right, wrong) in [
            ("+12025550143", "us", "Sure, it is two oh two, five five five, oh one four three. Is that right?", "Sure, it is two oh two, five five five, oh one nine three. Is that right?"),
            ("+249199866564", "sd", "الرقم هو صفر واحد تسعة تسعة ثمانية ستة ستة خمسة ستة أربعة. تمام كده؟", "الرقم هو صفر واحد تسعة تسعة ثمانية ستة ستة ستة خمسة ستة أربعة. تمام كده؟"),
            ("+261996212242", "mg", "Je relis : zéro neuf neuf six deux un deux deux quatre deux. C'est bien ça ?", "Je relis : zéro trois neuf neuf six deux un quatre deux. C'est bien ça ?"),
            ("+886912345678", "tw", "您的電話是零九一二、三四五、六七八，對嗎？謝謝", "您的電話是零九九二、三四五、六七八，對嗎？謝謝"),
            ("+4798765432", "no", "Nummeret er ni åtte sju seks fem fire tre to. Stemmer det?", "Nummeret er ni åtte sju seks fem fire tre tre. Stemmer det?"),
            ("+9599624671", "mm", "ဖုန်းနံပါတ်က သုည ကိုး ကိုး ခြောက် နှစ် လေး ခြောက် ခုနစ် တစ် ဖြစ်ပါတယ်ခင်ဗျာ။ ဟုတ်လား။", "ဖုန်းနံပါတ်က သုည ကိုး ကိုး ခြောက် နှစ် ခြောက် ခုနစ် တစ် ဖြစ်ပါတယ်ခင်ဗျာ။ ဟုတ်လား။"),
            ("+919876543210", "in", "नंबर है नौ आठ सात छह पांच चार तीन दो एक शून्य। ठीक है जी?", "नंबर है नौ आठ सात छह पांच चार तीन दो दो शून्य। ठीक है जी?"),
        ] {
            let me = own(id, region);
            for (i, c) in right.char_indices() {
                let so_far = &right[..i + c.len_utf8()];
                assert_eq!(me.said_wrong(so_far, false), None, "{so_far}");
            }
            assert_eq!(me.said_wrong(right, true), None, "{right}");
            assert!(me.said_wrong(wrong, false).is_some(), "{wrong}");
        }
    }

    /// "No, it ends in 767 939" is about the number before it.
    #[test]
    fn a_correction_of_the_end_goes_with_the_number_before() {
        let talk = [
            (true, "Anota aí. É DDD 99 9 2177 3679 39.".to_string()),
            (false, "É 99 9 2177 3679 39, certo?".into()),
            (true, "Quase isso. No final é 3767 939.".into()),
            (false, "Perfeito, corrigido.".into()),
        ];
        assert_eq!(to_tell(&talk, "+5599217737939", Some("br")), differs("9992177367939", "99217737939"));
    }

    #[test]
    fn the_ways_people_say_digits_are_read() {
        let first = |text: &str| -> Vec<String> { WORDS.iter().flat_map(|w| runs(&fold(text), w)).map(|r| r.concat()).filter(|r| r.len() >= 6).collect() };
        for (text, digits) in [
            ("零九么二三四五六七八", "0912345678"),
            ("洞九幺二三四五拐八勾", "0912345789"),
            ("double five five, oh one treble nine", "55501999"),
            ("eight hundred, five five five, ninety nine twelve", "8005559912"),
            ("zero trinta", ""),
            ("nove, dois, um, sete, sete, três, meia", "9217736"),
            ("null eins sieben zwo drei vier", "017234"),
            ("صفر، تسعة، واحد، تسعة، تمانية، ستة", "091986"),
            ("صفر، اووه، نهه، نهه، اته، څلور", "079984"),
            ("სამი ცხრა ცხრა ხუთი ორი შვიდი", "399527"),
            ("ศูนย์หกหนึ่งเก้าห้าสี่", "061954"),
            ("ສູນ ສອງ ສູນ ຫ້າ ຫ້າ ຫ້າ", "020555"),
            ("သုည ကိုး ကိုး ခြောက် နှစ် လေး", "099624"),
            ("ноль девять девять один пять три", "099153"),
            ("공일공 일이삼사", "0101234"),
        ] {
            let got = first(text);
            assert!(if digits.is_empty() { got.is_empty() } else { got.iter().any(|r| r == digits) }, "{text}: {got:?}");
        }
    }

    #[test]
    fn every_language_has_ten_digits() {
        for (line, words) in DIGITS.iter().zip(WORDS.iter()) {
            assert_eq!(line.split('|').count(), 10, "{line}");
            assert_eq!(words.digits.values().collect::<std::collections::HashSet<_>>().len(), 10, "{line}");
        }
    }
}
