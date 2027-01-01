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
use super::verdict::NumberHeld;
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
    "改期", "改到", "改成", "改約", "改约", "更改", "變更", "变更", "改時間", "改时间", "改日期", "調整時間", "调整时间", "調整預約", "调整预约", "調整日期", "调整日期", "換到", "换到", "延後", "延后", "延期", "提前", "変更", "ずら", "日時を変", "변경", "옮기", "옮겨", "미루", "미뤄", "바꾸", "바꿔", "resched", "postpone", "move ", "move it", "change", "push back", "cambiar", "cambia ", "mover", "reprogram", "aplaz", "posponer", "déplac", "reporter", "changer",
    "décal", "modifier", "verschieb", "verleg", "umbuch", "ändern", "remarc", "mudar", "alterar", "adiar", "spost", "rimand", "verzet", "verplaats", "verskuif", "flytt", "omboka", "fära til", "siirt", "siirr", "muuta", "lükka", "áthely", "módosít", "przeło", "przenie", "zmien", "přesun", "přelož", "změn", "presun", "prelož",
    "prestav", "premakn", "pomer", "промен", "премест", "перенес", "перенос", "перезапис", "перанес", "perkel", "pārcel", "zhvendos", "αλλάξ", "μεταφέρ", "ertele", "değiştir", "dəyiş", "გადატან", "გადავიტან", "տեղափոխ", "להזיז", "לשנות", "לדחות", "تأجيل", "تغيير", "تغییر", "جابجا", "تبدیل", "बदल", "আগে", "পিছিয়ে", "পরিবর্তন",
    "ਬਦਲ", "બદલ", "மாற்ற", "మార్చ", "ಬದಲ", "മാറ്റ", "වෙනස්", "මාරු", "เลื่อน", "เปลี่ยน", "ເລື່ອນ", "ປ່ຽນ", "ប្ដូរ", "ប្តូរ", "ပြောင်း", "đổi", "dời", "ubah", "pindah", "tukar", "ilipat", "baguhin", "badilisha", "ahirisha", "ቀይር", "өөрчил", "хойшлуул", "ауыстыр", "өзгерт", "canviar", "ajorn", "aldatu", "schimb",
];
/// More of its words, that say something else in an errand ("adjust my glasses", "change the
/// tyres"): only for what the AI says when it is known to call for this.
const ALSO_MOVE: &[&str] = &[
    "調整", "调整", "挪", "移到", "改一下", "改個", "改个", "往後", "往后", "往前", "リスケ", "早め", "延ばし", "延期", "振り替え", "振替", "移動", "移し", "조정", "앞당", "연기", "늦추", "당기", "rearrange", "adjust", "alter ", "amend", "modify", "shift", "bring forward", "push it", "different time", "different day", "another time", "another day", "modific", "ajust", "reagend", "trasladar", "adelantar", "atrasar",
    "antecip", "trocar", "avancer", "repouss", "reprogramm", "umlegen", "umzulegen", "vorverleg", "vorzieh", "anpass", "abänder", "änder", "verschob", "verlegen", "cambiare", "anticip", "posticip", "riprogramm", "wijzig", "verander", "aanpass", "verschuiv", "vervroeg", "verzetten", "ändra", "boka om", "senarelägg", "tidigarelägg", "ændre", "rykke", "endre", "vaihta", "aikaista", "nihuta", "átten", "változtat", "elhalaszt",
    "zmian", "przesu", "posun", "přehod", "zmen", "измен", "передвин", "сдвин", "скоррект", "змін", "зсун", "пересун", "отлож", "pomak", "pomjer", "promijen", "promen", "izmijen", "izmen", "odgod", "spremen", "muta", "mută", "amân", "decal", "pakeis", "nukel", "mainī", "pārlik", "ndrysho", "shty", "μεταθ", "τροποπ", "μετακιν", "değişik", "kaydır", "öne al", "keçir", "تعديل", "أعدل", "نقل", "أغير", "أؤجل", "عوض", "جابه‌جا", "آگے", "بدل", "שינוי", "להקדים",
    "आगे बढ़", "संशोध", "বদল", "แก้ไข", "ปรับ", "ย้าย", "ຍ້າຍ", "chuyển", "lùi", "hoãn", "điều chỉnh", "mengubah", "merubah", "diubah", "mengganti", "ganti", "jadwal ulang", "menjadwalkan ulang", "memindah", "geser", "menunda", "menukar", "anjak", "tunda", "kubadilisha", "kuahirisha", "kusogeza",
];
/// The appointment there already is, with a word of [`BOOK`] in it.
const THERE_ALREADY: &[&str] = &["的預約", "的预约", "預約的", "预约的", "預約時間", "预约时间", "預約日期", "预约日期", "有預約", "有预约", "有個預約", "有个预约", "原預約", "原预约", "的訂位", "的订位", "訂位時間", "订位时间", "有訂位", "有订位"];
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
    let new = THERE_ALREADY.iter().fold(said.to_string(), |s, w| s.replace(w, " "));
    let (cancel, moved, book) = (names(said, CANCEL), names(said, MOVE) || names(said, ALSO_MOVE), names(&new, BOOK));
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

/// Asking or wishing: a day in such a sentence is theirs to answer with another one.
const ASKS: &[&str] = &[
    "請問", "请问", "想問", "想问", "問一下", "问一下", "詢問", "询问", "想知道", "想確認", "想确认", "希望", "想要", "想請", "想请", "想約", "想约", "需要", "伺い", "お尋ね", "でしょうか", "たいの", "たいと", "たいです", "여쭤", "여쭙", "문의", "궁금", "싶", "알려", "ask", "inquir", "enquir", "wonder", "know if", "know whether", "find out", "would like", "'d like", "want", "need", "looking for", "hoping", "check if", "check whether",
    "pregunt", "saber si", "quisiera", "quiere", "quiero", "querría", "gustaría", "necesit", "demander", "savoir si", "voudrai", "souhait", "aimerai", "besoin", "frag", "wissen, ob", "wissen ob", "möchte", "hätte gern", "brauch", "pergunt", "gostaria", "quer ", "queria", "precis", "chieder", "sapere se", "vorrei", "vorrebbe", "bisogno", "vraag", "vragen", "weten of", "wil graag", "zou graag", "pyta", "zapyta", "chciał", "czy ", "zept", "chtěl", "opýta", "chcel",
    "спрос", "узнать", "уточнить", "хотел", "хотим", "нужн", "запита", "дізнат", "хотів", "потріб", "ρωτήσ", "ήθελα", "θα ήθελ", "sormak", "öğrenmek", "istiyor", "לשאול", "לברר", "רוצה", "أسأل", "أستفسر", "أريد", "يريد", "بپرس", "می‌خواه", "پوچھ", "چاہ", "पूछ", "जानना", "चाह", "জিজ্ঞ", "জানতে", "চাই", "hỏi", "muốn", "cho biết", "tanya", "ingin", "mau ", "nak ", "สอบถาม", "อยาก", "ต้องการ", "kuuliza", "ningependa", "angependa", "fråga", "vill ", "spørge", "spørre", "vil gerne", "vil gjerne", "kysy", "haluai", "kérdez", "szeret", "întreb", "vrea", "dori",
];
/// With another day in their sentence: it is one of their own, not the errand's said back.
const DAY_OF_THEIRS: &[&str] = &[
    "才有", "才能", "才會", "才会", "才可以", "才行", "才開", "才开", "才在", "方便", "有空", "可以嗎", "可以吗", "好不好", "要不要", "有開", "有开", "營業", "营业", "公休", "店休", "有休息", "比較好", "比较好", "方がい", "ほうがい", "休み", "定休", "営業", "空い", "都合", "しか", "좋겠", "나을", "나아", "휴무", "쉬는", "쉽니다", "영업", "가능", "better", "instead", "prefer", "rather", "open", "closed", "available", "'m free", "suit", "how about", "what about", "busy",
    "mejor", "prefier", "prefer", "cerrad", "abiert", "abrimos", "libre", "dispon", "plutôt", "mieux", "préfér", "fermé", "ouvert", "occup", "lieber", "besser", "geschlossen", "geöffnet", "offen", "melhor", "fechad", "abert", "livre", "meglio", "chius", "apert", "libero", "liever", "beter", "gesloten", "geopend", "лучше", "закрыт", "открыт", "свобод", "удоб", "только", "краще", "зачинен", "відчинен", "вільн", "тільки", "lepiej", "zamkn", "otwart", "czynne", "woln", "dopiero",
    "raději", "zavřen", "otevřen", "voln", "tốt hơn", "đóng cửa", "mở cửa", "rảnh", "lebih baik", "tutup", "buka", "ปิด", "เปิด", "ว่าง", "สะดวก", "ดีกว่า", "أفضل", "مغلق", "مفتوح", "متاح", "فقط", "daha iyi", "kapalı", "açık", "müsait", "ancak", "बेहतर", "बंद", "खुला", "खाली", "hellre", "bättre", "stängt", "öppet", "καλύτερα", "κλειστ", "ανοιχτ", "millor", "tancat", "obert",
];

/// What a line has to say of the days of an errand that asks or passes something on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfDays<'a> {
    Nothing,
    Right,
    /// Another day, and theirs to name: an answer, or the AI taking theirs up.
    Theirs,
    /// The errand's day said wrong, in this sentence.
    Wrong(&'a str),
}

/// The errand's days on a call, for [`days_told`].
struct Meant<'a> {
    days: &'a [NaiveDate],
    task: &'a str,
    place: &'a CallPlace,
    today: NaiveDate,
}

/// `s` asks something, or says what is wished for.
fn asks_for(s: &str) -> bool {
    crate::end_call::ends_on_question(s) || names(s, ASKS)
}

/// `line` begins with a yes ("OK, Friday then").
fn takes_it_up(line: &str) -> bool {
    use crate::agreed::{reply_to_offer, OfferReply};
    let first = line.trim().split([',', '.', '!', '，', '。', '！', '、', '،']).next().unwrap_or_default();
    [first, first.split_whitespace().next().unwrap_or_default()].iter().any(|p| reply_to_offer(p, None, None) == OfferReply::Yes)
}

/// Each line of `talk`. A day of theirs that is not the errand's is an answer, unless the AI
/// has told them the errand's day (told, not asked) and they say it back as another one.
/// `heard`: they hear the AI, no recording; `own`: days that are right as well, the owner's
/// answers on the call.
fn days_told<'a>(talk: &'a [(bool, String)], m: &Meant, heard: bool, mut own: Vec<NaiveDate>) -> Vec<OfDays<'a>> {
    let named = |t: &str| said_day::days_of(t, m.today);
    let meant = |d: &NaiveDate| m.days.contains(d);
    // A week on is the same weekday, said another way.
    let known = |own: &[NaiveDate], d: &NaiveDate| own.iter().any(|o| (*d - *o).num_days() % 7 == 0);
    let (mut told, mut right_before, mut asked) = (false, false, false);
    let mut before = String::new();
    let mut out = Vec::new();
    for (i, (theirs, t)) in talk.iter().enumerate() {
        let days = named(t);
        let right = days.iter().any(meant);
        let mut read = if right { OfDays::Right } else { OfDays::Nothing };
        if *theirs {
            let other = other_day(t, m.days, m.task, m.today);
            let new = days.iter().any(|d| !meant(d) && !known(&own, d));
            let back = told && new && !right && (!asked || takes_it_up(t)) && !universal::negates(t) && ![MOVE, ALSO_MOVE, DAY_OF_THEIRS].iter().any(|words| names(t, words));
            match other {
                Some(s) if back => read = OfDays::Wrong(s),
                _ => {
                    if heard {
                        let earlier = m.place.named(&[&before]);
                        own.extend(m.place.named(&[&before, t]).into_iter().filter(|d| !earlier.contains(d)));
                        own.extend(&days);
                        if super::call_days::names_weekend(t) {
                            use chrono::Datelike;
                            own.extend((0..7).map(|n| m.today + Duration::days(n)).filter(|d| d.weekday().num_days_from_monday() >= 5));
                        }
                    }
                    if other.is_some() && !right {
                        read = OfDays::Theirs;
                    }
                }
            }
        } else {
            if i > 0 && talk[i - 1].0 {
                asked = false;
            }
            for s in sentences(t) {
                let asking = asks_for(s);
                let of = named(s);
                if let Some(wrong) = other_day(s, m.days, m.task, m.today) {
                    let theirs = of.iter().all(|d| meant(d) || known(&own, d));
                    // "And on Saturday?", once they have been asked about the errand's day.
                    if theirs || (heard && right_before && crate::end_call::ends_on_question(s)) {
                        read = if read == OfDays::Nothing { OfDays::Theirs } else { read };
                    } else if !matches!(read, OfDays::Wrong(_)) {
                        read = OfDays::Wrong(wrong);
                    }
                }
                asked |= asking;
                told |= !asking && of.iter().any(meant);
                right_before |= of.iter().any(meant);
            }
        }
        out.push(read);
        before.push(' ');
        before.push_str(t);
    }
    out
}

/// The days the owner named on the call themselves.
fn days_answered(e: &Errand, place: &CallPlace) -> Vec<NaiveDate> {
    super::answers_given(&e.questions).chain(e.owner_instructions.iter().map(String::as_str)).flat_map(|a| place.own_days(a)).collect()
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
    /// They asked for the number and have heard nothing of it; else it broke off.
    pub not_given: bool,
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
        if let Some(number) = self.number.as_ref().filter(|_| self.not_given) {
            out.push_str(&format!(" They asked for the phone number to call back and you have not given it: say it now, from its first digit to its last, slowly and in short groups: {number}. It is among the details you may give out, and they may not be able to go on without it."));
        } else if let Some(number) = &self.number {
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

/// What the AI is to put right of the number to call back (`slip`), once what it is saying
/// has been heard to its end. `aloud`: it has read out a wrong one; else they said a wrong
/// one back and it let that pass.
pub fn number_fix(slip: &crate::said_number::Slip, aloud: bool, number: &str) -> String {
    let said = crate::extract::phone_readback_display(&slip.said);
    let what = if aloud {
        format!("You have just read the phone number out wrong ({said}). Say now, in one short sentence, that the number is another one,")
    } else {
        format!("They read the phone number back to you with a mistake in it ({said}), and it was not put right. Tell them now that it is another one,")
    };
    format!("{what} and say the right one whole, from its first digit, slowly and in short groups: {number}. Then wait for their word; no goodbye before that. Nobody has confirmed the wrong one: never say so.")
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

/// The patient, in a question for their phone.
const PATIENT: &[&str] = &["病人", "病患", "患者", "환자", "patient", "pacien", "pazient", "patiënt", "пациент", "пацієнт", "bệnh nhân", "pasien", "pesakit", "ผู้ป่วย", "คนไข้", "المريض", "بیمار", "مریض", "मरीज", "রোগী", "hastanın", "potilas", "ασθεν", "מטופל"];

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

    /// They have asked for the number to call back, and what the AI has said since has
    /// nothing of it. Not while their question has no answer at all yet.
    pub fn number_wanted(&self, own: &Own) -> bool {
        let talk = self.talk();
        let asks = |t: &str| sentences(t).into_iter().any(|s| names(s, PHONE_ASKED) && super::unagreed::asks_something(s) && !super::asks_other_phone(&s.to_lowercase()) && s.chars().filter(|c| c.is_numeric()).count() < 5);
        let Some(at) = talk.iter().rposition(|(theirs, t)| *theirs && asks(t)) else { return false };
        // They said it themselves since: they have it.
        let given = |t: &str| own.reads_right(t) || own.said_wrong(t, true).is_some() || own.broken_off(t);
        talk[at + 1..].iter().any(|(theirs, _)| !theirs) && !talk[at + 1..].iter().any(|(_, t)| given(t)) && !given(&talk[at + 1..].iter().filter(|(theirs, _)| !theirs).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" "))
    }

    /// The day and hour the errand is for, as far as they are set; none else.
    pub fn times_set(&self) -> Vec<chrono::NaiveDateTime> {
        let Some(e) = self.store.get(&self.errand_id) else { return Vec::new() };
        let Some(b) = e.brief.as_ref() else { return Vec::new() };
        let times = b.set_times();
        if !times.is_empty() {
            return times;
        }
        let place = place_of(&e, &e.sim_country, chrono::Local::now().fixed_offset());
        b.visit.as_ref().map(|v| super::as_asked::times_asked(b, v, &place)).unwrap_or_default()
    }

    /// The times the other side may name without it being something new: the simple errand
    /// may take any the errand leaves room for, else [Self::times_set].
    pub fn times_open(&self) -> Vec<chrono::NaiveDateTime> {
        let open = self.store.get(&self.errand_id).filter(|_| super::simple::on()).and_then(|e| {
            let b = e.brief.as_ref()?;
            let place = place_of(&e, &e.sim_country, chrono::Local::now().fixed_offset());
            Some(super::as_asked::times_open(b, b.visit.as_ref()?, &place))
        });
        open.filter(|t| !t.is_empty()).unwrap_or_else(|| self.times_set())
    }

    /// The AI has read the number out right at least twice: it need not once more.
    pub(super) fn number_said_twice(&self) -> bool {
        self.own_number().is_some_and(|own| self.talk().iter().filter(|(theirs, t)| !theirs && own.reads_right(t)).count() > 1)
    }

    /// They have said goodbye, and the AI's answer to that names a number (an hour, a day)
    /// that was not in it: it puts them right, and the line stays open for their word.
    pub fn answers_goodbye_with_news(&self) -> bool {
        let Some((theirs, reply)) = self.store.last_exchange(&self.errand_id) else { return false };
        let theirs = universal::numbers_in(&theirs);
        universal::numbers_in(&reply).iter().any(|n| *n > universal::MILLI && !theirs.contains(n))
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
        // Where the visit is for somebody else, the patient is not the owner.
        if names(question, PATIENT) && crate::preflight::for_someone_unnamed(&e.task) {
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
        let number = self.number_to_give().filter(|_| names(question, PHONE_ASKED) && !super::asks_other_phone(&question.to_lowercase()))?;
        Some(format!("The phone number they want is among the details you may give out: {number}. Give it to them now, then say that you are asking about the rest."))
    }

    /// For the note with an answer of the owner's: the number is not among what is open.
    pub(super) fn number_is_known(&self) -> String {
        self.number_to_give().map(|n| format!(" The number to call back is not open, whatever was asked: it is {n}. When they want the number to call back, give that one; never say that you do not have it. It is no order or member number and nobody else's phone, such as an emergency contact's: never give it for one of those.")).unwrap_or_default()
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
            // The AI's turn in one piece: a sentence may lie over two lines.
            let mut told_so = talk[..last].to_vec();
            told_so.push((false, reply.clone()));
            let wrong = place.now.filter(|_| place.sure).and_then(|now| {
                let m = Meant { days: &meant, task: &task, place: &place, today: now.date() };
                match days_told(&told_so, &m, !recording, days_answered(&e, &place)).pop() {
                    Some(OfDays::Wrong(said)) => Some(said),
                    _ => None,
                }
            });
            if let Some(said) = wrong {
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
        let at = talk.iter().rposition(|(theirs, _)| *theirs)?;
        let m = Meant { days: &meant, task: &b.task, place: &place, today };
        let Some(OfDays::Wrong(said)) = days_told(&talk[..=at], &m, true, days_answered(&e, &place)).pop() else { return None };
        let said = quoted(said);
        told.their_day = true;
        Some(format!("{SYSTEM} They said «{said}». The day in what you passed on is {}. If they mean that day, they have it wrong: say so kindly now, and say the right one by its weekday and date, before anything else. If they speak of something of their own, answer that. {}", day_list(&meant), CALL_LANGUAGE.get()))
    }
}

/// What the owner has to know of what came across wrong and was not put right on the call:
/// the number as the other side has it, a day that was not theirs. `dialogue`: the record's.
pub(super) fn left_wrong(e: &Errand, place: &CallPlace, dialogue: &str, lang: Lang) -> Vec<String> {
    let talk: Vec<(bool, String)> = dialogue.lines().filter_map(|l| l.strip_prefix("對方：").map(|t| (true, t)).or_else(|| l.strip_prefix("接聽：").map(|t| (false, t)))).map(|(who, t)| (who, t.to_string())).collect();
    let mut out = Vec::new();
    if let Some((NumberHeld::Wrong(theirs), number)) = number_of(e, dialogue) {
        out.push(number_line(lang, &theirs, number.trim()));
    }
    // A child is not registered under the owner's name.
    let name = e.brief.as_ref().filter(|_| !crate::preflight::for_someone_unnamed(&e.task)).map(|b| b.public_facts.booking_name.trim().to_string()).unwrap_or_default();
    if let Some(theirs) = super::verdict::name_held(&talk, &name) {
        out.push(name_line(lang, &theirs, &name));
    }
    let Some(b) = e.brief.as_ref() else { return out };
    let Some(today) = place.now.filter(|_| place.sure).map(|n| n.date()) else { return out };
    let meant = days_meant(place, &b.task);
    let answered = talk.iter().skip_while(|(theirs, _)| *theirs).any(|(theirs, _)| *theirs);
    if b.only_asks || !answered {
        // The last word on the errand's day, whoever said it: a day of theirs is an answer.
        let m = Meant { days: &meant, task: &b.task, place, today };
        let said = days_told(&talk, &m, answered, days_answered(e, place)).into_iter().rev().find(|d| matches!(d, OfDays::Right | OfDays::Wrong(_)));
        if let Some(OfDays::Wrong(said)) = said {
            let days: Vec<String> = meant.iter().map(|d| super::weekday_and_date(lang, *d).unwrap_or_else(|| d.format("%A %Y-%m-%d").to_string())).collect();
            out.push(day_line(lang, said, &days.join(", ")));
        }
    }
    out
}

/// What they hold of the number the AI gives for the owner ([`super::verdict::number_held`]),
/// with that number; None: there is none, or it is too short to tell.
fn number_of(e: &Errand, dialogue: &str) -> Option<(NumberHeld, String)> {
    let talk: Vec<(bool, String)> = dialogue.lines().filter_map(|l| l.strip_prefix("對方：").map(|t| (true, t)).or_else(|| l.strip_prefix("接聽：").map(|t| (false, t)))).map(|(who, t)| (who, t.to_string())).collect();
    let number = AtHand::of(e).phone;
    let own = Own::of(number.trim(), Some(e.sim_country.trim()).filter(|s| !s.is_empty()))?;
    Some((super::verdict::number_held(&talk, &own), number))
}

/// They may have another number down than the owner's: the result is not to show the
/// owner's own in its place.
pub(super) fn number_wrong(e: &Errand, dialogue: &str) -> bool {
    matches!(number_of(e, dialogue), Some((NumberHeld::Wrong(_), _)))
}

/// The line for a call on which the AI gave the owner's number and they never said it back.
pub(super) fn not_read_back(e: &Errand, dialogue: &str, lang: Lang) -> Option<String> {
    let line = match lang {
        Lang::ZhTw => "對方沒有覆誦電話。",
        Lang::ZhCn => "对方没有复述电话。",
        Lang::Ja => "先方は電話番号を復唱しませんでした。",
        Lang::Ko => "상대방이 전화번호를 다시 확인해 주지 않았습니다.",
        Lang::Es => "No repitieron el teléfono.",
        Lang::Fr => "Ils n'ont pas répété le numéro.",
        Lang::De => "Die Telefonnummer wurde dort nicht wiederholt.",
        Lang::Pt => "Não repetiram o telefone.",
        Lang::Ext(x) if x.code() == "ar" => "لم يعيدوا قراءة رقم الهاتف.",
        _ => "They did not read the phone number back.",
    };
    matches!(number_of(e, dialogue), Some((NumberHeld::NotReadBack, _))).then(|| line.to_string())
}

fn name_line(lang: Lang, theirs: &str, own: &str) -> String {
    match lang {
        Lang::ZhTw => format!("對方記下的姓名可能是 {theirs}，不是 {own}。"),
        Lang::ZhCn => format!("对方记下的姓名可能是 {theirs}，不是 {own}。"),
        Lang::Ja => format!("相手が控えた名前は {own} ではなく {theirs} かもしれません。"),
        Lang::Ko => format!("상대방이 적은 이름이 {own}이 아니라 {theirs}일 수 있습니다."),
        Lang::Es => format!("Puede que hayan apuntado el nombre {theirs} en lugar de {own}."),
        Lang::Fr => format!("Ils ont peut-être noté le nom {theirs} au lieu de {own}."),
        Lang::De => format!("Dort steht vielleicht der Name {theirs} statt {own}."),
        Lang::Pt => format!("Podem ter anotado o nome {theirs} em vez de {own}."),
        Lang::Ext(x) if x.code() == "ar" => format!("ربما سجّلوا الاسم {theirs} بدلًا من {own}."),
        _ => format!("They may have written down the name {theirs} instead of {own}."),
    }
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
mod theirs_tests;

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
