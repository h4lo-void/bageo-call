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

#[cfg(test)]
mod tests {
    use super::*;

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
