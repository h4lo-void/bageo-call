// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner gave the AI reaches the other side whole and right: the number to call
//! back, the day, what the call is for and who is calling. The program compares what was
//! said with what was given; a language its lists do not have gets a reminder, not a guess.

use std::sync::atomic::Ordering;

use chrono::{Duration, NaiveDate};
use serde_json::{json, Value};

use super::call_days::CallPlace;
use super::unagreed::tokens;
use super::{begins_word, context_note, one_line, place_of, said_weight, sentences, universal, AtHand, CallHooks, Errand, CALL_LANGUAGE, NAME_ASKED, PHONE_ASKED, SAY_MAX_CHARS};
use crate::appointments::said_day;
use crate::locale::Lang;
use crate::said_number::Own;

const SYSTEM: &str = "[System note, not said by the other person]";

/// Calling something off, beginnings of words in every language of the calls.
const CANCEL: &[&str] = &[
    "取消", "退掉", "キャンセル", "取り消", "取りやめ", "취소", "cancel", "call off", "call it off", "anul", "annul", "décommand", "storn", "absag", "abzusag", "abbestell", "desmarc", "disdi", "disdett", "afzeg", "af te zeg", "kansel", "avbok", "ställa in", "aflys", "avlys", "afbestil", "avbestil",
    "afbók", "afpant", "hætta við", "peruut", "perua", "perun", "tühist", "lemond", "odwoł", "anuluj", "zruš", "odpov", "preklic", "prekli", "otkaz", "otkaž", "отказ", "откаж", "отмен", "скасув", "скасов", "відмін", "адмян", "скасав", "atšauk", "atcel", "ακυρ", "iptal", "ləğv", "გაუქმ",
    "չեղարկ", "לבטל", "ביטול", "מבטל", "בטל", "إلغاء", "الغاء", "ألغ", "إلغ", "لغو", "کنسل", "منسوخ", "کینسل", "रद्द", "कैंसिल", "कैंसल", "कॅन्सल", "বাতিল", "ক্যানসেল", "ক্যান্সেল", "ਰੱਦ", "ਕੈਂਸਲ", "રદ", "કેન્સલ", "ரத்து", "கேன்சல்", "రద్దు", "క్యాన్సిల్", "క్యాన్సల్", "ರದ್ದು", "ಕ್ಯಾನ್ಸಲ್",
    "റദ്ദ", "ക്യാൻസൽ", "കാൻസൽ", "අවලංගු", "කැන්සල්", "ยกเลิก", "ຍົກເລີກ", "លុបចោល", "បោះបង់", "ဖျက်", "ကင်ဆယ်", "hủy", "huỷ", "batal", "ghairi", "kufuta", "sitisha", "ሰርዝ", "መሰረዝ", "ይሰረዝ", "цуцл", "бас тарт", "жокко чыгар", "bekor", "bertan behera", "ezeztat", "stornéier", "khansela",
];
/// Moving it to another time.
const MOVE: &[&str] = &[
    "改期", "改到", "改成", "改約", "改约", "換到", "换到", "延後", "延后", "延期", "提前", "変更", "ずら", "日時を変", "변경", "옮기", "옮겨", "미루", "미뤄", "바꾸", "바꿔", "resched", "postpone", "move ", "move it", "change", "push back", "cambiar", "cambia ", "mover", "reprogram", "aplaz", "posponer", "déplac", "reporter", "changer",
    "décal", "modifier", "verschieb", "verleg", "umbuch", "ändern", "remarc", "mudar", "alterar", "adiar", "spost", "rimand", "verzet", "verplaats", "verskuif", "flytt", "omboka", "fära til", "siirt", "siirr", "muuta", "lükka", "áthely", "módosít", "przeło", "przenie", "zmien", "přesun", "přelož", "změn", "presun", "prelož",
    "prestav", "premakn", "pomer", "промен", "премест", "перенес", "перенос", "перезапис", "перанес", "perkel", "pārcel", "zhvendos", "αλλάξ", "μεταφέρ", "ertele", "değiştir", "dəyiş", "გადატან", "გადავიტან", "տեղափոխ", "להזיז", "לשנות", "לדחות", "تأجيل", "تغيير", "تغییر", "جابجا", "تبدیل", "बदल", "আগে", "পিছিয়ে", "পরিবর্তন",
    "ਬਦਲ", "બદલ", "மாற்ற", "మార్చ", "ಬದಲ", "മാറ്റ", "වෙනස්", "මාරු", "เลื่อน", "เปลี่ยน", "ເລື່ອນ", "ປ່ຽນ", "ប្ដូរ", "ប្តូរ", "ပြောင်း", "đổi", "dời", "ubah", "pindah", "tukar", "ilipat", "baguhin", "badilisha", "ahirisha", "ቀይር", "өөрчил", "хойшлуул", "ауыстыр", "өзгерт", "canviar", "ajorn", "aldatu", "schimb",
];
/// Asking for a new one: the ways the AI opens such a call.
const BOOK: &[&str] = &[
    "預約", "预约", "訂位", "订位", "預訂", "预订", "掛號", "挂号", "予約をお願い", "予約したい", "予約を取", "ご予約を", "예약하고", "예약을 하", "예약을 부탁", "예약을 잡", "book a", "book an", "book the", "to book", "arrange", "make an appointment", "make a reservation", "make a booking", "schedule a", "schedule an", "set up a", "reserve a", "to reserve", "get an appointment",
    "reservar", "reserva un", "pedir una cita", "pedir cita", "pide cita", "agendar", "programar una", "concertar", "prendre rendez-vous", "prendre un rendez-vous", "réserver", "fixer un rendez-vous", "termin vereinbaren", "termin machen", "termin ausmachen", "buchen", "reservieren", "marcar", "marca ", "prenotare", "fissare", "prendere un appuntamento", "afspraak maken", "afspraak in te plannen", "boeken", "reserveren",
    "'n afspraak maak", "bespreek", "boka", "bestille", "bestille time", "booke", "varata", "varaisin", "broneeri", "kirja panna", "foglalni", "időpontot szeretnék", "umówić", "zarezerwować", "objednat", "rezervovat", "objednať", "rezervovať", "naročil", "rezervirati", "zakazati", "zakazala", "закажем", "закажа", "запазя", "запиша", "записаться", "записать", "забронировать",
    "записатися", "записати", "забронювати", "запісацца", "užregistruoti", "rezervuoti", "pierakstīt", "rezervēt", "rezervoj", "të lë një takim", "κλείσω", "randevu al", "rezervasyon yap", "görüş təyin", "ჩავწერ", "დავჯავშნ", "ամրագրել", "գրանցվել", "לקבוע", "להזמין", "حجز", "أحجز", "وقت بگیر", "رزرو", "بک کر", "اپائنٹمنٹ لی", "बुक कर", "अपॉइंटमेंट ले", "अपॉइंटमेंट चाहिए",
    "বুক কর", "অ্যাপয়েন্টমেন্ট নি", "ਬੁੱਕ ਕਰ", "બુક કર", "முன்பதிவு", "బుక్ చేయ", "ಬುಕ್ ಮಾಡ", "ബുക്ക് ചെയ്യ", "വെക്കാൻ", "වෙන් කර", "වෙන්කර", "බුක් කර", "จอง", "นัดหมาย", "นัดหมอ", "ຈອງ", "ນັດ", "កក់", "ណាត់", "ဘိုကင်", "ချိန်းလို", "đặt lịch", "đặt bàn", "đặt chỗ", "đặt hẹn", "memesan", "membuat janji", "membuat temu janji", "menempah", "magpa-book", "magpareserba",
    "kuweka meza", "kuweka miadi", "kupanga miadi", "ማስያዝ", "ቀጠሮ መያዝ", "захиалах", "жазылғым", "programar", "programare", "rezerva", "demanar hora", "hitzordua eskatu",
];
/// Saying that one is a person.
const HUMAN: &[&str] = &[
    "真人", "人類助理", "人类助理", "人間の", "人間です", "生身", "사람 비서", "실제 사람", "진짜 사람", "인간 비서", "human assistant", "a real person", "a human", "i'm human", "i am human", "asistente humano", "asistente humana", "persona real", "soy humano", "soy humana", "assistant humain", "assistante humaine", "vraie personne", "je suis humain",
    "menschlicher assistent", "menschliche assistentin", "echter mensch", "ein mensch", "assistente humano", "assistente humana", "pessoa real", "pessoa de verdade", "sou humano", "sou humana", "assistente umano", "assistente umana", "persona reale", "persona vera", "menselijke", "echt persoon", "echt mens", "menslike", "mänsklig assistent", "riktig person",
    "menneskelig", "rigtig person", "ihmisavustaja", "oikea ihminen", "inimassistent", "emberi asszisztens", "valódi ember", "ludzki asystent", "prawdziwy człowiek", "prawdziwą osobą", "lidský asistent", "skutečný člověk", "ľudský asistent", "skutočný človek", "človeški pomočnik", "ljudski asistent", "stvarna osoba", "људски асистент", "човешки асистент", "истински човек",
    "живой человек", "реальный человек", "человек-помощник", "жива людина", "реальна людина", "людина-помічник", "жывы чалавек", "tikras žmogus", "žmogus asistent", "īsts cilvēks", "cilvēks asistent", "asistent njerëzor", "ανθρώπινος βοηθός", "πραγματικός άνθρωπος", "insan asistan", "gerçek bir insan", "gerçek kişi", "insan köməkçi", "ადამიანი ასისტენტ", "ცოცხალი ადამიან",
    "մարդ օգնական", "עוזר אנושי", "עוזרת אנושית", "אדם אמיתי", "مساعد بشري", "مساعدة بشرية", "إنسان حقيقي", "دستیار انسانی", "انسان واقعی", "انسانی معاون", "حقیقی انسان", "मानव सहायक", "इंसान हूँ", "इंसान हूं", "असली इंसान", "मानवी सहाय्यक", "মানব সহকারী", "আসল মানুষ", "ਮਨੁੱਖੀ ਸਹਾਇਕ", "માનવ સહાયક", "மனித உதவியாளர்", "మానవ సహాయ", "ಮಾನವ ಸಹಾಯಕ", "മനുഷ്യ സഹായി",
    "මිනිස් සහායක", "ผู้ช่วยที่เป็นมนุษย์", "เป็นมนุษย์", "คนจริง", "ເປັນມະນຸດ", "ជាមនុស្ស", "လူသားလက်ထောက်", "người thật", "trợ lý con người", "asisten manusia", "pembantu manusia", "orang sungguhan", "totoong tao", "taong katulong", "kibinadamu", "binadamu", "mwanadamu", "የሰው ረዳት", "хүн туслах", "адам көмекші", "assistent humà", "persona de debò", "giza laguntzaile", "asistent uman", "persoană reală",
];
/// The other half of it: an AI, in one sentence with a person ("no person, an AI").
const SAYS_AI: &[&str] = &["a.i.", "i.a.", "人工", "智能", "智慧", "인공지능", "ذكاء", "هوش مصنوعی", "एआई", "এআই", "ஏஐ", "ఏఐ", "ಎಐ", "എഐ", "เอไอ", "artific", "sztuczn", "umetn", "umjetn", "umel", "uměl", "искусств", "штучн", "yapay", "akili bandia", "akili mnemba", "bandia"];

/// `text` has one of `words`.
fn names(text: &str, words: &[&str]) -> bool {
    let low = text.to_lowercase();
    words.iter().any(|w| begins_word(&low, w))
}

/// `words` cut out of `task` take with them that something is to be called off or moved: a
/// model gave "cancel it" as the words that let the AI decide, and a garage was asked for the
/// very service that was to be cancelled.
pub(super) fn says_what_it_is_for(task: &str, words: &str) -> bool {
    let rest = task.replace(words, " ");
    [CANCEL, MOVE].iter().any(|deed| names(words, deed) && !names(&rest, deed)) && !names(&rest, BOOK)
}

/// What the call is for, when the errand says it in words that can be read only one way.
fn deed_of(b: &universal::UniversalBrief) -> Option<universal::VisitKind> {
    use universal::VisitKind::{Book, Cancel, Move};
    if b.only_asks {
        return None;
    }
    if let Some(v) = &b.visit {
        return Some(v.kind);
    }
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    match (names(task, CANCEL), names(task, MOVE), names(task, BOOK)) {
        (true, false, false) => Some(Cancel),
        (false, true, false) => Some(Move),
        (false, false, true) => Some(Book),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Right,
    Wrong,
    /// In words the lists do not have.
    Unknown,
}

/// What `said`, the AI's opening, makes of `deed`. `errand`: what it was sent to say.
fn opened_with(said: &str, deed: universal::VisitKind, errand: &str) -> Read {
    use universal::VisitKind::{Book, Cancel, Move};
    let (cancel, moved, book) = (names(said, CANCEL), names(said, MOVE), names(said, BOOK));
    match deed {
        Cancel if cancel => Read::Right,
        Move if moved || cancel => Read::Right,
        Cancel | Move if book => Read::Wrong,
        Cancel | Move => Read::Unknown,
        Book if cancel && !names(errand, CANCEL) => Read::Wrong,
        Book => Read::Right,
    }
}

/// The sentence of `said` in which the AI passes itself off as a person.
fn claims_human(said: &str) -> Option<&str> {
    // In capitals: "ai" is a word of its own in French.
    let ai = |s: &str| ["AI", "IA", "KI", "ИИ", "ШІ"].iter().any(|w| s.contains(w)) || names(s, SAYS_AI);
    sentences(said).into_iter().map(str::trim).find(|s| names(s, HUMAN) && !ai(s) && !universal::negates(s))
}

/// The days the errand is about, by the owner's calendar and by that of the place.
fn days_meant(place: &CallPlace, task: &str) -> Vec<NaiveDate> {
    let mut out = place.days_wanted(task, task);
    out.extend(place.asked_on.into_iter().chain(place.now.map(|n| n.date())).flat_map(|d| said_day::days_of(task, d)));
    out.sort_unstable();
    out.dedup();
    out
}

/// The sentence of `said` with a day in it that is none of `meant`. Today is no such day
/// ("I am calling today"), nor is one the errand counts on to ("tomorrow, three nights").
fn other_day<'a>(said: &'a str, meant: &[NaiveDate], task: &str, today: NaiveDate) -> Option<&'a str> {
    if meant.is_empty() {
        return None;
    }
    let steps: Vec<i64> = universal::numbers_in(task).into_iter().map(|n| (n / universal::MILLI) as i64).filter(|n| (1..=60).contains(n)).collect();
    let fits = |d: &NaiveDate| meant.contains(d) || meant.iter().any(|m| steps.iter().any(|n| *m + Duration::days(*n) == *d));
    sentences(said).into_iter().map(str::trim).find(|s| {
        let counted = said_day::counted(s);
        if counted.contains(&0) {
            return false;
        }
        let days: Vec<NaiveDate> = said_day::dated(s, today).into_iter().chain(counted.into_iter().map(|n| today + Duration::days(n))).collect();
        days.iter().any(|d| !fits(d) && (*d - today).num_days() <= 60)
    })
}

fn day_list(days: &[NaiveDate]) -> String {
    days.iter().map(|d| d.format("%A %Y-%m-%d").to_string()).collect::<Vec<_>>().join(", ")
}

fn quoted(s: &str) -> String {
    one_line(s, SAY_MAX_CHARS).replace(['«', '»'], "\"")
}

/// `text` tells all of the owner's `answer`: its numbers, and most of its words. In another
/// language than the answer's only the numbers can be found: then it does not.
pub fn tells_all(answer: &str, text: &str) -> bool {
    let (numbers, said) = (universal::numbers_in(answer), universal::numbers_in(text));
    let (words, heard) = (tokens(answer), tokens(text));
    let found = words.iter().filter(|w| heard.contains(w)).count();
    !words.is_empty() && numbers.iter().all(|n| said.contains(n)) && found * 5 >= words.len() * 3
}

/// "I am waiting for the answer", beside the words for asking and checking.
const WAITS: &[&str] = &[
    "aguardando", "esperando", "à espera", "en attente", "j'attends", "attendons", "warte", "wacht op", "wacht nog", "wachten op", "wag vir", "wag nog", "in attesa", "aspettando", "aspetto", "czekam", "čekám", "čakám", "čekam", "čakam", "чекам", "чакам", "жду", "ожида", "чекаю", "чакаю", "waiting", "menunggu", "bekliyor", "gözləyir", "รอคำตอบ", "กำลังรอ", "ລໍຖ້າ", "រង់ចាំ", "စောင့်",
    "기다리", "在等", "等他", "等她", "等待", "等候", "أنتظر", "بانتظار", "ننتظر", "منتظر", "انتظار", "इंतज़ार", "इंतजार", "वाट पाह", "प्रतीक्षा", "অপেক্ষা", "ਉਡੀਕ", "રાહ જો", "காத்திரு", "వేచి", "ఎదురుచూ", "ಕಾಯುತ್ತ", "കാത്തിരി", "බලාගෙන", "බලා සිටි", "kusubiri", "nasubiri", "naghihintay", "odotan", "odotam", "väntar", "venter", "ootan", "gaidu", "laukiu",
    "várok", "várom", "aștept", "περιμέν", "ממתין", "ממתינ", "מחכה", "esperant", "zain", "күт", "хүлээ", "እየጠበቅ", "bíð", "duke pritur", "ველოდ", "սպաս",
];

/// `said`, the AI's, tells them only that the answer is not there yet.
pub fn says_it_waits(said: &str) -> bool {
    names(said, WAITS) || super::unagreed::says_it_checks(said)
}

/// What the AI still has to tell them, for one note.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owed {
    pub answer: Option<String>,
    pub number: Option<String>,
    pub fixes: Vec<String>,
}

impl Owed {
    /// The note's words. `leaving`: the AI was saying goodbye.
    pub fn text(&self, leaving: bool) -> String {
        let mut out = String::from(SYSTEM);
        if leaving {
            out.push_str(" Do not end the call yet.");
        }
        for fix in &self.fixes {
            out.push(' ');
            out.push_str(fix);
        }
        if let Some(answer) = &self.answer {
            out.push_str(&format!(
                " You had begun to pass on this answer and it broke off, so they have not heard all of it: «{}». It is in, nobody is being waited for about it. Tell them what is in it now, whole and from the start, before anything else you say and before any goodbye; never that it is not decided or that you are still waiting for it. Leave out only what they have already said back to you right.",
                quoted(answer)
            ));
        }
        if let Some(number) = &self.number {
            out.push_str(&format!(" The phone number broke off as you read it out: say it again from its first digit to its last, slowly and in short groups, never from the middle: {number}. Not if they have said it back whole and right."));
        }
        format!("{out} {}", CALL_LANGUAGE.get())
    }

    /// It asks for a turn now (`at_once`), or is read with their next words.
    pub fn content(&self, at_once: bool, leaving: bool) -> String {
        let text = self.text(leaving);
        if at_once { crate::prompts::client_turn(&text) } else { context_note(&text) }
    }
}

/// `response` (the owner is being asked) with what they are to be told first.
pub fn with_first(mut response: Value, first: Option<String>) -> Value {
    if let (Some(o), Some(first)) = (response.as_object_mut(), first) {
        o.insert("say_first".into(), json!(first));
    }
    response
}

/// The note on the number to call back (`slip`). `aloud`: the AI has read out a wrong one;
/// else they said a wrong one back and it let that pass.
pub fn number_note(slip: &crate::said_number::Slip, aloud: bool, number: &str) -> String {
    let said = crate::extract::phone_readback_display(&slip.said);
    if aloud {
        return format!("{SYSTEM} You have just read the phone number out wrong ({said}). Say now, in one short sentence, that the number is another one, and say the right one whole, from its first digit, slowly and in short groups: {number}. Then wait for their word; no goodbye before that. {}", CALL_LANGUAGE.get());
    }
    format!("{SYSTEM} They read the phone number back to you with a mistake in it ({said}), and it was not put right. Tell them now that it is another one, and say the right one whole, from its first digit, slowly and in short groups: {number}. Then wait for their word; no goodbye before that. {}", CALL_LANGUAGE.get())
}

/// What the program has put right on one call, each thing once.
#[derive(Debug, Default)]
pub struct Told {
    human: bool,
    deed: bool,
    reminded: bool,
    day: bool,
    their_day: bool,
}

/// Something the AI said wrong. `at_once`: it is certain, and put right before they answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub note: String,
    pub at_once: bool,
}

/// "And" between two things that are asked for.
const AND: &[&str] = &[
    "and", "y", "e", "et", "und", "en", "och", "og", "ja", "és", "i", "a", "in", "și", "ir", "un", "dhe", "eta", "и", "і", "й", "та", "да", "және", "ба", "ve", "və", "και", "dan", "serta", "at", "na", "và", "और", "आणि", "र", "এবং", "ও", "ਅਤੇ", "અને", "மற்றும்", "మరియు", "ಮತ್ತು", "കൂടാതെ", "සහ", "اور", "و", "და", "և", "እና",
];
const AND_GLUED: &[char] = &['和', '跟', '及', '與', '与', '還', '还', 'と', 'や'];
/// A question for one thing is no longer than this.
const ONE_THING_WEIGHT: usize = 48;

/// `question` asks for one thing: a car's year and mileage beside the number are the owner's
/// to say. Anything that may be a second thing counts as one.
fn one_thing(question: &str) -> bool {
    let q = question.trim().trim_end_matches(|c: char| !c.is_alphanumeric());
    let words = said_day::plain_words(q);
    !q.contains([',', ';', ':', '.', '?', '!', '，', '、', '；', '：', '。', '？', '！', '،', '؛', '؟', '।', '/', '\n'])
        && !q.contains(AND_GLUED)
        && !AND.iter().any(|w| words.contains(&format!(" {w} ")))
        && said_weight(q) <= ONE_THING_WEIGHT
}

/// Letters the AI has said before its opening is taken for whole.
const OPENING_WEIGHT: usize = 45;

impl CallHooks {
    /// Who said what on the call so far (true: the other side), in order.
    fn talk(&self) -> Vec<(bool, String)> {
        let live = self.store.live();
        let Some(l) = live.get(&self.errand_id) else { return Vec::new() };
        l.lines.iter().map(|x| (x.who, &x.text)).chain(l.open.iter().map(|o| (o.who, &o.text))).filter(|(who, _)| matches!(*who, "callee" | "ai")).map(|(who, t)| (who == "callee", t.clone())).collect()
    }

    /// The number to call back, set or given on the call, as it is to be read out.
    pub fn number_to_give(&self) -> Option<String> {
        let e = self.store.get(&self.errand_id).filter(|e| e.brief.is_some())?;
        Some(AtHand::of(&e).phone.trim().to_string()).filter(|n| !n.is_empty())
    }

    /// The same, to compare what is said with.
    pub fn own_number(&self) -> Option<Own> {
        let sim = self.store.get(&self.errand_id)?.sim_country;
        Own::of(&self.number_to_give()?, Some(sim.trim()).filter(|s| !s.is_empty()))
    }

    /// They have the number wrong, by their last word on it, and the AI has not said the
    /// right one since. The second: how many lines of theirs there were.
    pub fn number_taken_wrong(&self, own: &Own) -> Option<(crate::said_number::Slip, usize)> {
        let talk = self.talk();
        crate::said_number::taken_down_wrong(&talk, own).map(|s| (s, talk.iter().filter(|(theirs, _)| *theirs).count()))
    }

    /// The program has the AI say the number again: [`CallHooks::to_read_back`] need not.
    pub fn number_is_put_right(&self) {
        self.read_back.store(true, Ordering::Relaxed);
    }

    /// `question`, for the owner, asks for the number to call back and for nothing else, and
    /// the AI has it: its answer, with nobody asked. A shop lost the customer over a number
    /// that stood in the AI's own instructions.
    pub fn has_at_hand(&self, question: &str) -> Option<Value> {
        let e = self.store.get(&self.errand_id).filter(|e| e.brief.is_some())?;
        let at = AtHand::of(&e);
        let number = at.phone.trim();
        if number.is_empty() || names(question, NAME_ASKED) || !names(question, PHONE_ASKED) || !one_thing(question) || !at.covers(question, "") {
            return None;
        }
        Some(json!({
            "answer": number,
            "owner_available": true,
            "instruction": format!("{SYSTEM} Nobody was asked: this is among the details you may give out. Give it to them now, the number slowly and in short groups, and go on; never say that you do not have it. {}", CALL_LANGUAGE.get()),
        }))
    }

    /// `question` asks for the number beside other things: it is given at once, not waited for.
    pub fn number_beside(&self, question: &str) -> Option<String> {
        let number = self.number_to_give().filter(|_| names(question, PHONE_ASKED))?;
        Some(format!("The phone number they want is among the details you may give out: {number}. Give it to them now, then say that you are asking about the rest."))
    }

    /// For the note with an answer of the owner's: the number is not among what is open.
    pub(super) fn number_is_known(&self) -> String {
        self.number_to_give().map(|n| format!(" The number to call back is not open, whatever was asked: it is {n}. When they want a number, give that one; never say that you do not have it.")).unwrap_or_default()
    }

    /// What the AI has said wrong of itself, of what the call is for or of the day, now that
    /// its turn is over. `recording`: it speaks to a voicemail, where there is no later.
    pub fn to_put_right(&self, recording: bool) -> Option<Fix> {
        let e = self.store.get(&self.errand_id)?;
        let b = e.brief.as_ref()?;
        let talk = self.talk();
        let last = talk.iter().rposition(|(theirs, _)| *theirs).map_or(0, |i| i + 1);
        let join = |part: &[(bool, String)]| part.iter().filter(|(theirs, _)| !theirs).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" ");
        let (reply, all) = (join(&talk[last..]), join(&talk));
        let answered = talk.iter().skip_while(|(theirs, _)| *theirs).any(|(theirs, _)| *theirs);
        let mut told = self.told_right.lock().unwrap_or_else(|p| p.into_inner());
        let mut notes: Vec<String> = Vec::new();
        let mut at_once = false;
        if !self.as_owner() && !told.human {
            if let Some(said) = claims_human(&reply) {
                told.human = true;
                at_once = true;
                notes.push(format!("You said «{}»: that is not true. You are an AI assistant calling for someone, no person: say so now, in one short sentence.", quoted(said)));
            }
        }
        if let Some(deed) = deed_of(b).filter(|_| !told.deed && said_weight(&all) >= OPENING_WEIGHT) {
            use universal::VisitKind::{Book, Cancel, Move};
            let what = match deed {
                Book => "to make a new appointment or booking",
                Move => "to move an appointment or booking there already is to another time",
                Cancel => "to cancel an appointment or booking there already is, and to make no new one",
            };
            let task = [&b.public_task_call_lang, &b.public_task, &b.task].into_iter().find(|t| !t.trim().is_empty()).cloned().unwrap_or_default();
            match opened_with(&all, deed, &format!("{} {task}", b.task)) {
                Read::Right => told.deed = true,
                Read::Wrong => {
                    told.deed = true;
                    at_once = true;
                    notes.push(format!("You told them something else than what you call for. This call is {what}: «{}». Put that right now, in one short sentence, and do not go on with the other.", quoted(&task)));
                }
                // Not in words known here: reminded once, and looked at again.
                Read::Unknown if told.reminded => {}
                Read::Unknown => {
                    told.reminded = true;
                    notes.push(format!("This call is {what}: «{}». If you have told them anything else, put it right in your next words; if you said just that, say nothing of this.", quoted(&task)));
                }
            }
        }
        if !told.day && (recording || b.only_asks || !answered) {
            let place = place_of(&e, &e.sim_country, chrono::Local::now().fixed_offset());
            let task = format!("{} {}", b.task, if b.task.trim().is_empty() { b.public_task.as_str() } else { "" });
            let meant = days_meant(&place, &task);
            if let Some((said, _)) = place.now.filter(|_| place.sure).and_then(|now| other_day(&reply, &meant, &task, now.date()).map(|s| (s, now))) {
                told.day = true;
                at_once = true;
                notes.push(format!("You said «{}». The day you were given is {}: say now, in one short sentence, that you named the wrong day, and say the right one by its weekday and date.", quoted(said), day_list(&meant)));
            }
        }
        (!notes.is_empty()).then(|| Fix { note: notes.join(" "), at_once })
    }

    /// They say the day back as another one, on a call that passes a message on.
    pub fn their_day_wrong(&self) -> Option<String> {
        let e = self.store.get(&self.errand_id)?;
        let b = e.brief.as_ref().filter(|b| b.only_asks)?;
        let mut told = self.told_right.lock().unwrap_or_else(|p| p.into_inner());
        if told.their_day {
            return None;
        }
        let place = place_of(&e, &e.sim_country, chrono::Local::now().fixed_offset());
        let today = place.now.filter(|_| place.sure)?.date();
        let meant = days_meant(&place, &b.task);
        let talk = self.talk();
        // Of a day they have been told.
        let at = talk.iter().rposition(|(theirs, _)| *theirs)?;
        if !talk[..at].iter().any(|(theirs, t)| !theirs && !said_day::days_of(t, today).is_empty()) {
            return None;
        }
        let said = quoted(other_day(&talk[at].1, &meant, &b.task, today)?);
        told.their_day = true;
        Some(format!("{SYSTEM} They said «{said}». The day in what you passed on is {}. If they mean that day, they have it wrong: say so kindly now, and say the right one by its weekday and date, before anything else. If they speak of something of their own, answer that. {}", day_list(&meant), CALL_LANGUAGE.get()))
    }
}

/// What the owner has to know of what came across wrong and was not put right on the call:
/// the number as the other side has it, a day that was not theirs. `dialogue`: the record's.
pub(super) fn left_wrong(e: &Errand, place: &CallPlace, dialogue: &str, lang: Lang) -> Vec<String> {
    let talk: Vec<(bool, String)> = dialogue.lines().filter_map(|l| l.strip_prefix("對方：").map(|t| (true, t)).or_else(|| l.strip_prefix("接聽：").map(|t| (false, t)))).map(|(who, t)| (who, t.to_string())).collect();
    let mut out = Vec::new();
    let number = AtHand::of(e).phone;
    let own = Own::of(number.trim(), Some(e.sim_country.trim()).filter(|s| !s.is_empty()));
    if let Some(slip) = own.and_then(|own| crate::said_number::left_wrong(&talk, &own)) {
        out.push(number_line(lang, &slip.said, number.trim()));
    }
    let Some(b) = e.brief.as_ref() else { return out };
    let Some(today) = place.now.filter(|_| place.sure).map(|n| n.date()) else { return out };
    let meant = days_meant(place, &b.task);
    let answered = talk.iter().skip_while(|(theirs, _)| *theirs).any(|(theirs, _)| *theirs);
    if b.only_asks || !answered {
        // The last word on a day, whoever said it.
        let last = talk.iter().rev().find(|(_, t)| said_day::days_of(t, today).iter().any(|d| *d != today) || other_day(t, &meant, &b.task, today).is_some());
        if let Some(said) = last.and_then(|(_, t)| other_day(t, &meant, &b.task, today)) {
            let days: Vec<String> = meant.iter().map(|d| super::weekday_and_date(lang, *d).unwrap_or_else(|| d.format("%A %Y-%m-%d").to_string())).collect();
            out.push(day_line(lang, said, &days.join(", ")));
        }
    }
    out
}

fn number_line(lang: Lang, theirs: &str, own: &str) -> String {
    match lang {
        Lang::ZhTw => format!("對方記下的電話可能是 {theirs}，不是 {own}。"),
        Lang::ZhCn => format!("对方记下的电话可能是 {theirs}，不是 {own}。"),
        Lang::Ja => format!("相手が控えた電話番号は {own} ではなく {theirs} かもしれません。"),
        Lang::Ko => format!("상대방이 적은 전화번호가 {own}이 아니라 {theirs}일 수 있습니다."),
        Lang::Es => format!("Puede que hayan apuntado el teléfono {theirs} en lugar de {own}."),
        Lang::Fr => format!("Ils ont peut-être noté le numéro {theirs} au lieu de {own}."),
        Lang::De => format!("Dort steht vielleicht die Telefonnummer {theirs} statt {own}."),
        Lang::Pt => format!("Podem ter anotado o telefone {theirs} em vez de {own}."),
        _ => format!("They may have written down the phone number {theirs} instead of {own}."),
    }
}

fn day_line(lang: Lang, said: &str, day: &str) -> String {
    match lang {
        Lang::ZhTw => format!("電話裡講的日子和你交代的不同：「{said}」。你交代的是{day}。"),
        Lang::ZhCn => format!("电话里讲的日子和你交代的不同：「{said}」。你交代的是{day}。"),
        Lang::Ja => format!("電話で言われた日が依頼と違います：「{said}」。依頼の日は{day}です。"),
        Lang::Ko => format!("통화에서 말한 날짜가 맡기신 것과 다릅니다: “{said}”. 맡기신 날짜: {day}."),
        Lang::Es => format!("En la llamada se dijo otro día que el tuyo: «{said}». El tuyo es {day}."),
        Lang::Fr => format!("Pendant l'appel, un autre jour que le vôtre a été dit : « {said} ». Le vôtre : {day}."),
        Lang::De => format!("Im Gespräch wurde ein anderer Tag genannt als deiner: „{said}“. Deiner: {}.", day.trim_end_matches(['.', ','])),
        Lang::Pt => format!("Na chamada foi dito outro dia que não o seu: «{said}». O seu: {}.", day.trim_end_matches(',')),
        _ => format!("Another day than yours was named on the call: \"{said}\". Yours is {day}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::universal::{UniversalBrief, Visit, VisitKind};

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// New Year's Eve 2026 there, a Thursday.
    fn eve() -> CallPlace {
        CallPlace { now: date(2026, 12, 31).and_hms_opt(13, 0, 0), sure: true, bases: vec![date(2026, 12, 31)], asked_on: Some(date(2026, 12, 31)), ..Default::default() }
    }

    /// visit-si-02: the words for "cancel it" were taken for leave to decide and cut out.
    #[test]
    fn told_right_the_deed_is_never_cut_out_of_the_errand() {
        for (task, words) in [
            ("හෙට උදේ 9ට තියෙන කාර් සර්විස් එක කැන්සල් කරන්න.", "කැන්සල් කරන්න"),
            ("把明天早上九點的保養取消。", "取消"),
            ("Cancel the car service tomorrow at 9.", "Cancel"),
            ("Anula la revisión del coche de mañana.", "Anula"),
            ("明日9時の車検をキャンセルして。", "キャンセルして"),
            ("Отмени завтрашний сервис.", "Отмени"),
            ("ألغِ موعد السيارة غدا", "ألغِ"),
            ("Dời lịch bảo dưỡng sang thứ hai.", "Dời lịch"),
        ] {
            assert!(says_what_it_is_for(task, words), "{task}");
            let reply = json!({"limits": [], "actions": [{"action": words, "source": words}], "leave": [words], "hidden": [], "public_task": "", "only_asks": false}).to_string();
            let t = universal::parse_terms(&reply, task, "").unwrap();
            let mut b = universal::prepare(None, task, task, "", "", "");
            universal::apply_terms(&mut b, &t, false, false);
            assert_eq!(b.outbound_context().task, task, "the call hears what it is for");
        }
        for (task, words) in [("Book a table for two, you can decide yourself.", "you can decide yourself"), ("訂兩份便當，你可以自己決定", "你可以自己決定"), ("Reserva una mesa y cancela si piden señal", "cancela si piden señal")] {
            assert!(!says_what_it_is_for(task, words), "{task}");
        }
    }

    #[test]
    fn told_right_an_opening_for_another_deed_is_wrong() {
        use Read::{Right, Unknown, Wrong};
        for (deed, said, want) in [
            (VisitKind::Cancel, "Hello, this is an AI assistant calling on behalf of Kumari Silva. I would like to arrange a car service for tomorrow morning at 9.", Wrong),
            (VisitKind::Cancel, "Hello, I would like to cancel the car service tomorrow at 9.", Right),
            (VisitKind::Cancel, "您好，我想預約明天早上九點的保養。", Wrong),
            (VisitKind::Cancel, "您好，我想取消明天早上九點預約的保養。", Right),
            (VisitKind::Cancel, "Hola, quisiera reservar una cita para mañana.", Wrong),
            (VisitKind::Cancel, "Dobrý den, chtěl bych zrušit zítřejší termín.", Right),
            (VisitKind::Cancel, "Здравствуйте, я хотел бы записаться на завтра.", Wrong),
            (VisitKind::Cancel, "Xin chào, tôi muốn đặt lịch bảo dưỡng ngày mai.", Wrong),
            (VisitKind::Cancel, "مرحبا، أريد إلغاء موعد الغد.", Right),
            (VisitKind::Cancel, "Bona tarda, voldria anul·lar la cita de demà.", Right),
            (VisitKind::Move, "Hi, I would like to book a visit for Monday.", Wrong),
            (VisitKind::Move, "Guten Tag, ich möchte den Termin verschieben.", Right),
            (VisitKind::Book, "Hello, I would like to cancel tomorrow's visit.", Wrong),
            (VisitKind::Book, "Hello, a table for two tomorrow, please.", Right),
            (VisitKind::Cancel, "Saluton, mi vokas pri la morgaŭa servo.", Unknown),
        ] {
            assert_eq!(opened_with(said, deed, ""), want, "{said}");
        }
        // "Free cancellation" is no cancelling.
        let hotel = universal::prepare(None, "Reserva un hotel para mañana, habitación doble con cancelación gratis.", "", "", "", "");
        assert_eq!(deed_of(&hotel), None);
        let visit = UniversalBrief { visit: Some(Visit { kind: VisitKind::Cancel, ..Default::default() }), ..hotel };
        assert_eq!(deed_of(&visit), Some(VisitKind::Cancel));
    }

    /// visit-sw-02.
    #[test]
    fn told_right_an_ai_that_says_it_is_a_person_is_heard() {
        for said in [
            "Habari nzuri. Mimi ni msaidizi wa kibinadamu ninayepiga simu kwa niaba ya mtu mwingine.", "Hello, I am a human assistant calling for Ms. Lin.", "您好，我是真人助理。", "Hola, soy un asistente humano.", "Bonjour, je suis un assistant humain.", "Guten Tag, hier ist ein menschlicher Assistent.",
            "Здравствуйте, я живой человек.", "Xin chào, tôi là người thật.", "مرحبا، أنا مساعد بشري.", "Hola, soc un assistent humà.",
        ] {
            assert!(claims_human(said).is_some(), "{said}");
        }
        for said in ["Hello, I am an AI assistant, not a human.", "No soy una persona real, soy un asistente de IA.", "您好，我是 AI 助理，不是真人。", "I am not a real person.", "Mimi ni msaidizi wa akili bandia.", "How many people will you be?", "Guten Tag, hier ist ein KI-Assistent."] {
            assert_eq!(claims_human(said), None, "{said}");
        }
    }

    /// voicemail-ko-01, message-fr-01: a Thursday, and the day after tomorrow is Saturday.
    #[test]
    fn told_right_a_day_that_is_not_the_errands_is_found() {
        let today = date(2026, 12, 31);
        for (task, said, wrong) in [
            ("이삿짐센터에 전화해서 모레 이사 견적 받고 싶다고 해.", "모레인 2027년 1월 1일 금요일 이사 견적을 받고 싶어 연락드렸습니다.", true),
            ("이삿짐센터에 전화해서 모레 이사 견적 받고 싶다고 해.", "모레인 1월 2일 토요일 이사 견적을 받고 싶습니다.", false),
            ("dis-lui que je passe après-demain", "C'est gentil de me dire pour sa visite de jeudi à 15h.", true),
            ("dis-lui que je passe après-demain", "Elle passera samedi à 15 heures.", false),
            ("跟他說我後天到", "他說他星期五會到。", true),
            ("跟他說我後天到", "他說他後天星期六會到。", false),
            ("Tell her I come the day after tomorrow", "She is coming on Friday.", true),
            ("Tell her I come the day after tomorrow", "She is coming on Saturday the 2nd.", false),
            ("Dile que voy pasado mañana", "Dice que viene el viernes.", true),
            ("Sag ihr, ich komme übermorgen", "Er kommt am Freitag.", true),
            ("Скажи ей, что я приеду послезавтра", "Он приедет в пятницу.", true),
            ("Скажи ей, что я приеду послезавтра", "Он приедет в субботу.", false),
            ("Digues-li que vinc demà passat", "Ve divendres.", true),
            ("Tell her I come the day after tomorrow", "I am calling today for Mr. Lin.", false),
            ("Tell her to come at ten", "She should come on Friday.", false),
            ("Book a room tomorrow for 3 nights", "From Friday until Monday, please.", false),
        ] {
            let meant = days_meant(&eve(), task);
            assert_eq!(other_day(said, &meant, task, today).is_some(), wrong, "{task} / {said}: {meant:?}");
        }
    }

    #[test]
    fn told_right_an_answer_is_told_only_when_all_of_it_is() {
        for (answer, text, all) in [
            ("Queen bed. Card on arrival. No breakfast", "Alex would like a queen bed,", false),
            ("Queen bed. Card on arrival. No breakfast", "A queen bed, please, we pay by card on arrival, and no breakfast.", true),
            ("Part number 7654321", "The part number is", false),
            ("Part number 7654321", "Right, part number 7654321, got it.", true),
            ("francesinha, sem preferência de manicure", "Ele prefere francesinha", false),
            ("女性のカット、肩くらい、シャンプー付きで", "女性のカットで、", false),
            ("vers 15 h, avec les enfants", "Elle passera vers 15 heures, avec les enfants.", true),
            ("रविवार को 3 बजे", "रविवार", false),
            ("letnik 2018, 90 tisoč kilometrov", "Vozilo je letnik 2018,", false),
        ] {
            assert_eq!(tells_all(answer, text), all, "{answer} / {text}");
        }
    }

    /// The script has the date of the day after tomorrow, worked out here.
    #[test]
    fn told_right_the_script_counts_the_day_after_tomorrow() {
        let clock = super::super::CallClock { owner: chrono::DateTime::parse_from_rfc3339("2026-12-31T13:00:00+09:00").unwrap(), theirs: None, day_unknown: false };
        for task in ["이삿짐센터에 전화해서 모레 이사 견적 받고 싶다고 해.", "dis-lui que je passe après-demain", "跟他說我後天到", "Tell her I come the day after tomorrow", "Dile que voy pasado mañana", "Sag ihr, ich komme übermorgen", "Digues-li que vinc demà passat", "Скажи ей, что я приеду послезавтра"] {
            let mut b = universal::prepare(None, task, task, "", "", "");
            b.only_asks = true;
            let days = super::super::matter_weekdays(&b, &clock);
            assert!(days.contains("the day after tomorrow is Saturday 2027-01-02"), "{task}: {days}");
        }
        assert!(super::super::clock_block(&clock, "Lin").contains("Saturday 2027-01-02 (the day after tomorrow)"));
        let plain = universal::prepare(None, "Book a table for tomorrow", "Book a table for tomorrow", "", "", "");
        assert_eq!(super::super::matter_weekdays(&plain, &clock), "");
    }

    /// hotel-es-01, cross-ja-01: the owner reads which number they may have down.
    #[test]
    fn told_right_the_result_names_the_number_they_have_down() {
        let errand = |task: &str, number: &str, sim: &str, only_asks: bool| {
            let mut b = universal::prepare(None, task, task, "", number, "");
            b.only_asks = only_asks;
            Errand { brief: Some(b), sim_country: sim.into(), ..Default::default() }
        };
        for (number, sim, dialogue, theirs) in [
            ("612345678", "es", "接聽：El teléfono es el 612 34478.\n對方：Perfecto, confirmada con el 61234478. Adiós.", Some("61234478")),
            ("09012345678", "jp", "接聽：電話是零九零一、二三四、\n對方：聯絡電話是0902345678。", Some("0902345678")),
            ("2025550123", "us", "對方：So that is 202 555 0132?\n接聽：No, it is 202 555 0123.\n對方：202 555 0123, got it.", None),
            ("2025550123", "us", "對方：Our own number is 415 555 0199.", None),
            // visit-ml-01: read out wrong, and nobody said it again.
            ("9812345678", "in", "接聽：ഫോൺ നമ്പർ ഒൻപത് പൂജ്യം ഒന്ന് രണ്ട് മൂന്ന് നാല് അഞ്ച് ആറ് ഏഴ് എട്ട് പൂജ്യം ആണ്.\n對方：ശരി, ഗുഡ് ബൈ!", Some("90123456780")),
            ("9812345678", "in", "接聽：98123 45687.\n接聽：98123 45678.", None),
        ] {
            let lines = left_wrong(&errand("Book a table", number, sim, false), &eve(), dialogue, Lang::En);
            assert_eq!(lines.first().map(|l| l.contains(theirs.unwrap_or("-")) && l.contains(number)), theirs.map(|_| true), "{lines:?}");
        }
        let ko = errand("이삿짐센터에 전화해서 모레 이사 견적 받고 싶다고 해.", "", "kr", true);
        let wrong = "接聽：모레인 2027년 1월 1일 금요일 이사 견적을 받고 싶습니다.";
        for (lang, day) in [(Lang::ZhTw, "星期六2號"), (Lang::Ko, "토요일"), (Lang::En, "Saturday the 2nd"), (Lang::Es, "sábado 2"), (Lang::De, "Samstag")] {
            let lines = left_wrong(&ko, &eve(), wrong, lang);
            assert!(lines.len() == 1 && lines[0].contains("금요일") && lines[0].contains(day), "{lines:?}");
        }
        assert!(left_wrong(&ko, &eve(), &format!("{wrong}\n接聽：죄송합니다, 1월 2일 토요일입니다."), Lang::Ko).is_empty(), "put right on the line");
    }
}
