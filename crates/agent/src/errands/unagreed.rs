// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the AI may not say for the owner on an errand's call: a yes nobody gave, a
//! detail nobody told it, and "I am asking" when nobody is being asked. Where the call
//! stands tells most of it, in any language: who asked, whether the owner was asked, which
//! numbers were ever said. Word lists only add to that, and a phrase that is not on
//! them leaves the call as it was.

use std::sync::atomic::Ordering;
use std::sync::LazyLock;

use serde_json::{json, Value};

use super::offer_reply::other_terms;
use super::universal::{self, money_mentions, numbers_in, MILLI};
use super::{
    answers_given, details_in, one_line, promises_to_check, questions_in, said_weight, same_question, sentences, spells, AtHand, CallHooks, Question, ASKS_PER_CALL_MAX,
    CALL_LANGUAGE, QUESTION_MAX_CHARS, SAY_MAX_CHARS, STILL_CHECKING,
};
use crate::agreed::{reply_to_offer, OfferReply};
use crate::locale::notify_lang;
use crate::urgency::{fold_compact, fold_spaced};

/// The `things` argument of `ask_owner`.
pub const THINGS_ARG: &str = "When the question asks more than one thing: each of them by itself, in a few words, in the same language, none left out. What the answer does not cover is still open.";

/// How often on one call the AI is told to take back a yes nobody gave.
const TAKE_BACK_MAX: usize = 2;
/// How often it is told that nobody told it what it said.
const UNSOURCED_MAX: usize = 3;
/// How many questions the program sends to the owner itself.
const ITSELF_MAX: usize = 2;

/// What the program has said and done of this on one call.
#[derive(Debug, Default)]
pub struct Told {
    taken_back: usize,
    unsourced: Vec<String>,
    itself: usize,
}

// ----- what an answer covers

/// A question the owner has answered.
pub struct Asked<'a> {
    pub question: &'a str,
    /// Each thing in it, as the AI listed them.
    pub things: &'a [String],
    pub options: &'a [String],
    /// They had answered the same question before.
    pub again: bool,
}

/// The owner had answered the question of `qid` once before it was asked again.
pub fn asked_before(questions: &[Question], qid: &str) -> bool {
    let Some(q) = questions.iter().rfind(|q| q.id == qid) else { return false };
    questions.iter().any(|o| o.id != qid && o.answer.is_some() && same_question(&o.text, &q.text))
}

/// The parts of an answer: what stands between commas, stops and lines.
fn parts(answer: &str) -> usize {
    answer.split([',', '，', '、', '،', ';', '；', '.', '。', '।', '۔', '!', '！', '\n', '/']).filter(|p| p.chars().any(char::is_alphanumeric)).count()
}

/// Letters in pairs, for a script without spaces, or whole words.
pub(super) fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let chars: Vec<char> = w.to_lowercase().chars().collect();
        if chars.iter().any(|c| matches!(*c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3)) {
            out.extend(chars.windows(2).map(|p| p.iter().collect()));
        } else if chars.len() >= 3 {
            // Words bend at their end.
            out.push(chars.iter().take(6).collect());
        }
    }
    out
}

/// `answer` names one of the choices: by a number, or a word, that not all of them have;
/// a yes or a no where the choices are a yes and a no.
fn names_a_choice(options: &[String], answer: &str) -> bool {
    let lang = Some(notify_lang());
    let has = |o: &String| numbers_in(o).into_iter().map(|n| n.to_string()).chain(tokens(o)).collect::<Vec<_>>();
    let all: Vec<Vec<String>> = options.iter().map(has).collect();
    let said: Vec<String> = numbers_in(answer).into_iter().map(|n| n.to_string()).chain(tokens(answer)).collect();
    let own = |t: &String| !all.iter().all(|o| o.contains(t));
    options.iter().any(|o| o.trim().to_lowercase() == answer.trim().to_lowercase())
        || said.iter().any(|t| own(t) && all.iter().any(|o| o.contains(t)))
        || (reply_to_offer(answer, None, lang) != OfferReply::Neither && options.iter().any(|o| reply_to_offer(o, None, lang) != OfferReply::Neither))
}

/// The one of `options` that `answer` takes: said as it stands, or by what no other has.
fn chosen<'a>(question: &str, options: &'a [String], answer: &str) -> Option<&'a String> {
    let same = |o: &&String| o.trim().to_lowercase() == answer.trim().to_lowercase();
    if let Some(o) = options.iter().find(same) {
        return Some(o);
    }
    let has = |o: &str| numbers_in(o).into_iter().map(|n| n.to_string()).chain(tokens(o)).collect::<Vec<_>>();
    let said = has(answer);
    let all: Vec<Vec<String>> = options.iter().map(|o| has(o)).collect();
    let own = |i: usize| all[i].iter().any(|t| said.contains(t) && all.iter().enumerate().all(|(j, o)| j == i || !o.contains(t)));
    let mut taken = (0..options.len()).filter(|i| own(*i));
    let (one, more) = (taken.next()?, taken.next());
    let card = format!("{question}\n{}", options.join("\n"));
    let plain = reply_to_offer(answer, None, Some(notify_lang())) != OfferReply::No && !other_terms(answer, &card, None).any();
    (more.is_none() && plain).then(|| &options[one])
}

/// `answer` says yes to `question` as it was asked, or takes one of its `options` that has a
/// price or a time in it.
fn says_yes_to(question: &str, options: &[String], answer: &str) -> bool {
    let card = format!("{question}\n{}", options.join("\n"));
    match reply_to_offer(answer, None, Some(notify_lang())) {
        OfferReply::Yes => !other_terms(answer, &card, None).any(),
        OfferReply::No => false,
        OfferReply::Neither => chosen(question, options, answer).is_some_and(|o| !numbers_in(o).is_empty()),
    }
}

/// What the owner's `answer` to `asked` covers and what it leaves open, for the call. On
/// real calls the AI took any answer for the answer to all of it: a grandmother was left
/// to choose between two pills, a dog was called gentle.
pub fn answer_covers(asked: &Asked<'_>, answer: &str, as_owner: bool) -> String {
    let quoted = |s: &str| one_line(s, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let mut out = format!("What was asked: «{}».", quoted(asked.question));
    if asked.things.len() > 1 {
        let list: Vec<String> = asked.things.iter().enumerate().map(|(i, t)| format!("{}) {}", i + 1, quoted(t))).collect();
        out.push_str(&format!(" That is {} things: {}. Go through them one by one.", list.len(), list.join("; ")));
        if parts(answer) < asked.things.len() {
            out.push_str(" The answer has fewer parts than that: at least one of them is likely still open.");
        }
    }
    if asked.options.len() > 1 && !names_a_choice(asked.options, answer) {
        let list: Vec<String> = asked.options.iter().map(|o| format!("«{}»", quoted(o))).collect();
        out.push_str(&format!(" The answer names none of the choices ({}): unless it plainly says one of them in other words, none is chosen. Do not choose for them, not even the likeliest.", list.join(", ")));
    }
    let card = format!("{}\n{}", asked.question, asked.options.join("\n"));
    let took = chosen(asked.question, asked.options, answer);
    match (reply_to_offer(answer, None, Some(notify_lang())), took) {
        (OfferReply::No, _) => out.push_str(" It is a no."),
        (_, Some(o)) => out.push_str(&format!(" That is the choice «{}»: they have chosen it, so go by it, and by nothing beyond it.", quoted(o))),
        (OfferReply::Yes, _) if other_terms(answer, &card, None).any() => out.push_str(" There is a yes in it, and with it something else than was asked (another day, time, number or limit): what was asked is not agreed as it was. Put what they want to the other side first."),
        (OfferReply::Yes, _) => out.push_str(" There is a yes in it: to what was asked, as it was asked, and to nothing else."),
        (OfferReply::Neither, _) => out.push_str(" There is no plain yes in it: it agrees to no price, time, charge, change or order."),
    }
    out.push_str(" What was asked and is not in the answer has no answer: never fill it in, guess it, or say that they said, agreed to or confirmed it, least of all about health, medicine, allergies or money.");
    out.push_str(if asked.again {
        " They have been asked this before: do not ask them again. Say of what is still open that you do not have it, and ask whether it can go on without it."
    } else {
        " For what is still open call ask_owner once more, silently, with that alone; when they do not say it then either, say that you do not have it, and ask whether it can go on without it."
    });
    out.push_str(" This answer is in: nobody is being asked now, so never say that you are still asking, waiting or checking unless you have called ask_owner again.");
    if as_owner { universal::in_own_voice(&out) } else { out }
}

// ----- their terms, in the owner's question

/// `question` with the words of theirs that hold a number the AI left out of it (three
/// days, six pounds more for tomorrow), as far as there is room.
pub fn with_their_terms(question: &str, options: &[String], theirs: &str) -> String {
    let mut known = numbers_in(question);
    known.extend(options.iter().flat_map(|o| numbers_in(o)));
    let left_out = |s: &str| {
        let numbers = numbers_in(s);
        // A phone number read back is none of their terms.
        // "6만" is the 60,000 of the question.
        let is_in = |n: &i128| known.iter().any(|k| [1, 1_000, 10_000, 100_000, 1_000_000].iter().any(|t| *k == n * t));
        s.chars().filter(|c| c.is_numeric()).count() < 8 && numbers.iter().any(|n| *n > MILLI && !is_in(n))
    };
    let terms: Vec<&str> = sentences(theirs).into_iter().map(str::trim).filter(|s| left_out(s)).collect();
    if terms.is_empty() || same_question(question, theirs) {
        return question.to_string();
    }
    let with = format!("{question} («{}»)", terms.join(" ").replace(['«', '»'], "\""));
    if with.chars().count() <= QUESTION_MAX_CHARS { with } else { question.to_string() }
}

// ----- questions a number in the reply does not answer

/// What the other side asked last that the AI's reply, with a number in it, still leaves
/// open: the number is the one to call back and they asked more than that, or the AI had
/// said it before (it said the errand over again: "tomorrow at 11" to "who is asking?").
/// Empty: nothing, or no such number.
pub(super) fn left_beside_a_number(lines: &[(&str, &str)], kept: &[Question], at_hand: &AtHand) -> String {
    let said: Vec<(&str, &str)> = lines.iter().copied().filter(|(who, _)| matches!(*who, "ai" | "callee")).collect();
    let Some(last) = said.iter().rposition(|(who, _)| *who == "callee").filter(|i| i + 1 < said.len()) else { return String::new() };
    let Some(before) = said[..last].iter().rposition(|(who, _)| *who == "ai") else { return String::new() };
    let join = |part: &[(&str, &str)]| part.iter().map(|(_, t)| *t).collect::<Vec<_>>().join(" ");
    let (theirs, reply) = (join(&said[before + 1..=last]), join(&said[last + 1..]));
    if said_weight(&reply) < super::LEFT_REPLY_LEAST {
        return String::new();
    }
    let earlier: Vec<i128> = said[..=before].iter().filter(|(who, _)| *who == "ai").flat_map(|(_, t)| numbers_in(t)).collect();
    let phone = reply.chars().filter(|c| c.is_numeric()).count() > 5 || spells(&reply, &at_hand.phone, false);
    let numbers: Vec<i128> = numbers_in(&reply).into_iter().filter(|n| *n > 2 * MILLI).collect();
    if !phone && (numbers.is_empty() || !numbers.iter().all(|n| earlier.contains(n))) {
        return String::new();
    }
    let open = questions_in(&theirs, &reply, false, at_hand, &mut Vec::new());
    let asks = sentences(&open).iter().any(|s| s.trim_end().ends_with(['?', '？', '؟']));
    // A number they asked for alone ("your phone number?") was given.
    let alone = sentences(&theirs).iter().filter(|s| asks_something(s)).count() < 2;
    if !asks || (phone && alone) || kept.iter().any(|q| q.answer.is_some() && same_question(&q.text, &open)) {
        return String::new();
    }
    one_line(&open, QUESTION_MAX_CHARS)
}

/// A question mark, or a detail asked for.
fn asks_something(sentence: &str) -> bool {
    let s = sentence.trim_end();
    s.ends_with(['?', '？', '؟']) || s.contains(['¿', '՞']) || !details_in(s).is_empty() || crate::end_call::ends_on_question(s)
}

// ----- "I will check that for you"

/// More beginnings of "I will ask, check, confirm" beside [`STILL_CHECKING`].
const CHECKS_TOO: &[&str] = &[
    "i'll check", "i will check", "i'll confirm", "i will confirm", "let me confirm", "i'll ask", "i will ask", "consultaré", "preguntaré", "verificaré", "confirmaré", "je vérifie", "vérifier", "demander à", "kläre", "erkundige", "prüfen", "frage ich", "ich frage", "confirmar com", "perguntar", "verificar", "verifico", "verificherò", "chiederò",
    "navraag", "vraag het", "controleer", "kollar", "frågar", "sjekker", "tjekker", "spørger", "spør ", "tarkist", "kysyn", "athuga", "sprawdz", "zapytam", "dopytam", "ověř", "zeptám", "overím", "opýtam", "provjer", "proverim", "proveravam", "pitat ću", "pitaću", "preverim", "vprašal",
    "ще попитам", "проверя", "ќе прашам", "проверувам", "перевір", "запита", "удакладн", "suderin", "patikslin", "paklaus", "pārbaud", "pajaut", "kontrollin", "küsin", "megkérdez", "utánanéz", "ellenőriz", "o să verific", "voi verifica", "voi întreba", "do pyes", "do ta kontrolloj",
    "ρωτήσω", "ελέγξω", "επιβεβαιώσω", "ελέγχω", "teyit", "soruyorum", "soracağım", "kontrol ed", "dəqiqləşdir", "soruşu", "אבדוק", "בודק", "אשאל", "بررسی می", "می‌پرسم", "می پرسم", "پوچھ", "چیک کر", "पूछकर", "पूछ रह", "पूछता", "पूछती", "पुष्टि कर", "जाँच", "जांच", "विचारून", "विचारतो", "विचारते", "सोधेर", "सोध्छु",
    "জিজ্ঞাসা কর", "জিজ্ঞেস কর", "জেনে", "પૂછી", "પૂછું", "ચકાસ", "ਪੁੱਛ", "கேட்டு", "கேட்கிறேன்", "சரிபார்", "అడిగి", "అడుగుతా", "కనుక్కు", "ಕೇಳಿ", "ಕೇಳುತ್ತ", "ಪರಿಶೀಲ", "ചോദിച്ച", "ചോദിക്ക", "പരിശോധി", "අහලා", "අහන්නම්", "ຖາມ", "ກວດ", "សួរ", "ពិនិត្យ", "မေးပြီး", "မေးကြည့်", "ვკითხ", "გადავამოწმ", "դավեր", "հարցնեմ", "ճշտեմ",
    "itatanong", "titingnan", "nitauliza", "naangalia", "akan saya tanya", "saya cek", "saya semak", "galdetu", "ho consult", "comprovar", "сұрап", "асууя", "ልጠይቅ",
];

/// `said`, the AI's, says that it will ask, check or confirm, or has them wait.
pub fn says_it_checks(said: &str) -> bool {
    sentences(said).into_iter().filter(|s| !s.trim_end().ends_with(['?', '？', '؟'])).any(|s| {
        let low = s.to_lowercase();
        STILL_CHECKING.iter().chain(CHECKS_TOO).any(|w| low.contains(w)) || crate::end_call::asks_to_wait(s) || promises_to_check(s)
    })
}

// ----- who is who

/// For the script: whose words the task is in, that an answer nobody gave is made up, and
/// what to do about a name that was not given. (A mother was told "please have my sister
/// eat first", an aunt was wished joy on her aunt's birthday, and a man who asked three times
/// who was asking for him heard that it may not be said.)
pub fn who_is_who(b: &universal::UniversalBrief, as_owner: bool) -> String {
    let mut s = String::from("The task is in the words of the person you call for, written to you: its \"I\" and \"my\" are theirs, and the one it has you call or tell is the one on the line. Say it to that one as \"you\", never as if they were somebody else. Tell the other side nothing they have just told you as news.\n");
    s.push_str("An answer that is in neither the task, the details nor a note is made up, however likely it is: when somebody comes, how somebody is, what they take, whether an animal bites.\n");
    if !as_owner && b.public_facts.owner_ref.trim().is_empty() && b.public_facts.booking_name.trim().is_empty() {
        s.push_str("You were not given the name of the person you call for. When they ask who that is, ask for it with ask_owner at once, silently; never say that you may not tell them.\n");
    }
    if as_owner { universal::in_own_voice(&s) } else { s }
}

// ----- a yes of the AI's own

/// The AI takes, orders, books or accepts, in its own words. Only for a call that asks or
/// passes something on; what the errand itself says is none ([`takes_it`]).
const TAKES: &[&str] = &[
    "we'll take", "we will take", "i'll take", "i will take it", "we want to buy", "we accept", "i accept", "we agree to", "please go ahead", "please prepare", "please book", "please order", "they agree to", "they accept", "has agreed to",
    "queremos confirmar", "quiero confirmar", "confirmamos", "aceptamos", "lo compramos", "nos lo llevamos", "por favor, prepare", "nous confirmons", "nous acceptons", "nous le prenons", "nous les prenons", "je confirme la commande", "wir nehmen", "wir bestellen", "wir kaufen", "ist einverstanden", "sind einverstanden", "das ist in ordnung",
    "aceitamos", "vamos levar", "pode marcar", "pode preparar", "confermiamo", "accettiamo", "lo prendiamo", "la prendiamo", "li prendiamo", "wij nemen", "we nemen", "gaan akkoord", "bierzemy", "potwierdzamy", "zgadzamy się", "bereme", "potvrzujeme", "souhlasíme", "berieme", "potvrdzujeme", "súhlasíme", "potvrđujemo", "uzimamo", "slažemo se",
    "мы берем", "мы берём", "подтверждаем", "мы согласны", "ми беремо", "підтверджуємо", "ми згодні", "потвърждаваме", "ще вземем", "luăm", "confirmăm", "suntem de acord", "elfogadjuk", "megrendeljük", "megvesszük", "το παίρνουμε", "επιβεβαιώνουμε", "συμφωνούμε", "alıyoruz", "onaylıyoruz", "kabul ediyoruz",
    "vi tar det", "vi tager det", "vi accepterar", "vi accepterer", "hyväksymme", "otamme sen", "chúng tôi lấy", "tôi đồng ý mua", "chuẩn bị giúp", "đặt giúp", "kami ambil", "kami setuju", "saya setuju", "tolong siapkan", "tolong pesankan", "sila sediakan", "kukunin namin", "tunakubali", "tutachukua",
    "स्वीकार्य है", "स्वीकार है", "मंज़ूर है", "मंजूर है", "हम लेंगे", "बुक कर दीजिए", "मान्य आहे", "আমরা নেব", "আমরা রাজি", "منظور ہے", "ہم لیں گے", "نوافق", "نحن موافقون", "سنأخذ", "نؤكد الحجز", "احجز لنا", "قبول داریم", "می‌خریم", "אנחנו לוקחים", "אנחנו מאשרים", "אנחנו מסכימים", "ஏற்றுக்கொள்கிறோம்", "అంగీకరిస్తున్నాము", "ಒಪ್ಪುತ್ತೇವೆ", "സമ്മതിക്കുന്നു",
];
const TAKES_GLUED: &[&str] = &[
    "確定要買", "確定購買", "確定要訂", "我們要買", "我們要訂", "我要買", "會前往購買", "會去購買", "會過去買", "就買", "就訂", "同意這個", "接受這個", "可以接受", "同意付", "同意扣", "請幫我準備", "請幫我們準備", "麻煩幫我準備", "先幫我準備",
    "購入します", "注文します", "購入いたします", "注文いたします", "承諾します", "承諾いたします", "用意をお願いします", "ご用意ください", "それでお願いします", "구매하겠습니다", "주문하겠습니다", "사겠습니다", "동의합니다", "동의하며", "준비해주세요", "그걸로할게요",
    "ตกลงซื้อ", "รับเลย", "จองให้เลย", "เตรียมไว้ให้", "ยอมรับข้อเสนอ",
];
/// In the same clause: not so, or not yet.
const NOT_TAKEN: &[&str] = &["not", "nothing", "don't", "won't", "can't", "no", "cannot", "nada", "nicht", "nichts", "noch", "kein", "keine", "keinen", "pas", "rien", "ne", "não", "non", "niente", "niet", "niets", "nie", "nic", "не", "ничего", "ні", "нічого", "nem", "δεν", "değil", "không", "chưa", "belum", "tidak", "नहीं", "لا", "لم", "לא", "if", "wenn", "whether", "ob"];
const NOT_TAKEN_GLUED: &[&str] = &["還沒", "尚未", "沒有", "不", "是否", "如果", "要不要", "能不能", "還要", "才", "まだ", "아직", "안", "ยังไม่", "ไม่"];

static LISTS: LazyLock<(Vec<String>, Vec<String>, Vec<String>, Vec<String>)> = LazyLock::new(|| {
    (
        TAKES.iter().map(|w| format!(" {}", fold_spaced(w).trim())).collect(),
        TAKES_GLUED.iter().map(|w| fold_compact(w)).collect(),
        NOT_TAKEN.iter().map(|w| format!(" {} ", fold_spaced(w).trim())).collect(),
        NOT_TAKEN_GLUED.iter().map(|w| fold_compact(w)).collect(),
    )
});

/// The sentence of `reply` in which the AI takes, orders, books or accepts something; or
/// its plain yes to a question of theirs that names a price. `errand`: what it was sent to
/// say, which commits nobody to more.
pub fn takes_it(theirs: &str, reply: &str, errand: &str) -> Option<String> {
    let (takes, glued, not, not_glued) = &*LISTS;
    let (task, task_glued) = (format!(" {} ", fold_spaced(errand).trim()), fold_compact(errand));
    let found = sentences(reply).into_iter().map(str::trim).find(|s| {
        let compact = fold_compact(s);
        // German says its "not" last: anywhere in the clause it is none.
        let clauses = s.split([',', ';', ':', '،', '؛']).map(|c| format!(" {} ", fold_spaced(c).trim()));
        let taken = clauses.into_iter().any(|low| takes.iter().any(|w| !task.contains(w.as_str()) && low.contains(w.as_str())) && !not.iter().any(|n| low.contains(n.as_str())));
        taken
            || glued.iter().filter(|w| !task_glued.contains(w.as_str())).filter_map(|w| compact.find(w.as_str())).any(|at| {
                let from: String = compact[..at].chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
                !not_glued.iter().any(|n| from.contains(n.as_str()))
            })
    });
    if let Some(s) = found {
        return Some(s.to_string());
    }
    let asked = sentences(theirs).into_iter().rfind(|s| !s.trim().is_empty()).filter(|s| s.trim_end().ends_with(['?', '？', '؟']) && !money_mentions(theirs).is_empty());
    let first = sentences(reply).into_iter().next()?.trim();
    (asked.is_some() && !says_it_checks(reply) && reply_to_offer(first, None, None) == OfferReply::Yes).then(|| first.to_string())
}

/// The note after [`takes_it`]: put it right now.
pub fn take_back_client_content(as_owner: bool, said: &str) -> String {
    let said = one_line(said, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let text = "you have just taken or agreed to something, and the person you call for has not said yes to it: this call only asks. Put it right now, in one or two short sentences: it was only a question, nothing is ordered, bought or booked and nothing is to be got ready or charged, and the person you call for decides first. Then go on with what you called to ask.";
    let text = if as_owner { universal::in_own_voice(text) } else { text.to_string() };
    crate::prompts::client_turn(&format!("[System note, not said by the other person] You said «{said}»: {text} {}", CALL_LANGUAGE.get()))
}

// ----- what nobody told it

/// What the AI's `reply` to a question of theirs says that nobody told it: a number that
/// is in none of `known` (what it was sent with, what the owner said, what was said on the
/// call), or, for a reply of some length, next to nothing that is.
/// `None`: it is all known, it answered nothing, or it asks back.
pub fn unsourced(theirs: &str, reply: &str, known: &[&str]) -> Option<String> {
    let asked = sentences(theirs).into_iter().any(|s| s.trim_end().ends_with(['?', '？', '؟']) && !crate::stall_script::asks_if_ai(s));
    if !asked || says_it_checks(reply) || reply.trim_end().ends_with(['?', '？', '؟']) || said_weight(reply) < 4 {
        return None;
    }
    // 7 pm is 19, and half past six is 6 and 30 or 6.5.
    let hour = |n: i128| if n > 12 * MILLI && n < 25 * MILLI { n - 12 * MILLI } else { n };
    let heard: Vec<i128> = known.iter().chain([&theirs]).flat_map(|k| numbers_in(k)).map(hour).collect();
    let numbers = numbers_in(reply);
    let new = numbers.iter().any(|n| *n > 2 * MILLI && !heard.contains(&hour(*n)));
    let source: std::collections::HashSet<String> = known.iter().flat_map(|k| tokens(k)).collect();
    let said = tokens(reply);
    let of_it = said.iter().filter(|t| source.contains(*t)).count();
    let strange = numbers.is_empty() && !said.is_empty() && of_it * 3 < said.len();
    (new || strange).then(|| reply.trim().to_string())
}

/// The note after [`unsourced`]: context only, read with their next words.
pub fn unsourced_context(as_owner: bool, theirs: &str, reply: &str) -> String {
    let quoted = |s: &str| one_line(s, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let text = "If that is in the task, in the details you were given or in an answer of theirs on this call, there is nothing to do: say nothing about this. If it is not, nobody told you and you made it up: before you say anything else call ask_owner, silently, with what they asked, then tell the other side kindly that you were not sure of it and are asking. Never leave them with a time, a state of health, a medicine or a promise nobody gave you.";
    let text = if as_owner { universal::in_own_voice(text) } else { text.to_string() };
    super::context_note(&format!("[System note, not said by the other person] They asked «{}» and you answered «{}». {text} {}", quoted(theirs), quoted(reply), CALL_LANGUAGE.get()))
}

/// The same, in the note that has the AI ask: "they have heard the answer" does not hold
/// for one that nobody gave.
pub(super) fn made_up_note(as_owner: bool, said: &str) -> String {
    let text = format!("You answered «{said}». If that is in neither the task, the details nor an answer from the person you call for, nobody gave it to you: it is no answer, so ask and then put it right. ");
    if as_owner { universal::in_own_voice(&text) } else { text }
}

impl CallHooks {
    fn owner_said_yes(&self, e: &super::Errand) -> bool {
        let guard = e.brief.as_ref().map(|b| &b.commit_guard);
        guard.is_some_and(|g| g.owner_approved) || e.questions.iter().filter(|q| !guard.is_some_and(|g| g.of_another_offer(&q.id))).any(|q| answers_given(std::slice::from_ref(q)).any(|a| says_yes_to(&q.text, &q.options, a)))
    }

    /// What the AI has just taken or agreed to on a call that only asks, with no yes of the
    /// owner's ([`takes_it`]).
    pub fn to_take_back(&self) -> Option<String> {
        let e = self.store.get(&self.errand_id)?;
        let b = e.brief.as_ref().filter(|b| b.only_asks && !universal::ai_may_decide())?;
        if self.owner_said_yes(&e) {
            return None;
        }
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        let said = takes_it(&theirs, &reply, &format!("{} {} {}", b.task, b.public_task, b.public_task_call_lang))?;
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.taken_back >= TAKE_BACK_MAX {
            return None;
        }
        told.taken_back += 1;
        Some(said)
    }

    /// Their question and the AI's answer to it that nobody gave it ([`unsourced`]), with
    /// the owner there to ask.
    pub fn answered_unsourced(&self) -> Option<(String, String)> {
        let e = self.store.get(&self.errand_id)?.for_its_call();
        if self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || !self.store.owner_in_reach(&self.errand_id) {
            return None;
        }
        let said = self.unsourced_reply(&e)?;
        let (theirs, _) = self.store.last_exchange(&self.errand_id)?;
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.unsourced.len() >= UNSOURCED_MAX || told.unsourced.iter().any(|q| same_question(q, &theirs)) {
            return None;
        }
        told.unsourced.push(theirs.clone());
        Some((theirs, said))
    }

    /// The AI's last reply on errand `e`'s call, when nobody told it that ([`unsourced`]).
    pub(super) fn unsourced_reply(&self, e: &super::Errand) -> Option<String> {
        let b = e.brief.as_ref()?;
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        let earlier = self.store.lines_before_last(&self.errand_id);
        // Nothing is an answer before the AI has said what it calls for.
        if !earlier.iter().any(|(who, _)| *who == "ai") {
            return None;
        }
        let facts = b.public_facts.pairs();
        let mut known: Vec<&str> = vec![&e.task, &b.task, &b.public_task, &b.public_task_call_lang];
        known.extend(facts.iter().map(|(_, v)| v.as_str()));
        known.extend(answers_given(&e.questions));
        known.extend(earlier.iter().map(|(_, t)| t.as_str()));
        unsourced(&theirs, &reply, &known)
    }

    /// The question the program sends to the owner itself: the AI was told to call for it
    /// and did not, and told the other side that it checks, or (`priced`) left a price of
    /// theirs with nobody. Their own words, so that no condition is missing.
    pub fn to_ask_itself(&self, priced: bool) -> Option<Value> {
        if self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || self.question_open() {
            return None;
        }
        let e = self.store.get(&self.errand_id).filter(|e| e.brief.is_some())?;
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        let asks = |s: &str| asks_something(s) || !money_mentions(s).is_empty();
        // Once they have said yes, only a question is still theirs: a price said again is not.
        let still = sentences(&theirs).into_iter().any(asks_something) || (!self.owner_said_yes(&e) && sentences(&theirs).into_iter().any(asks));
        if !(priced || says_it_checks(&reply)) || !still {
            return None;
        }
        let whole = one_line(&theirs, usize::MAX);
        let text = if whole.chars().count() <= QUESTION_MAX_CHARS {
            whole
        } else {
            sentences(&theirs).into_iter().filter(|s| asks(s) || !numbers_in(s).is_empty()).map(str::trim).collect::<Vec<_>>().join(" ")
        };
        let text = one_line(&text, QUESTION_MAX_CHARS);
        if text.is_empty() || e.questions.iter().any(|q| same_question(&q.text, &text)) || !self.store.owner_in_reach(&self.errand_id) {
            return None;
        }
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.itself >= ITSELF_MAX {
            return None;
        }
        told.itself += 1;
        Some(json!({ "question": text }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Lang;

    /// What owners typed to an offer's card on real calls, or the like of it in other
    /// languages: a detail, a wish, an instruction. None is a yes, whatever the language of
    /// the notifications.
    #[test]
    fn b1_a_detail_or_a_wish_is_no_yes_to_the_offer() {
        let mut wrong = Vec::new();
        for lang in [Lang::ZhTw, Lang::En, Lang::De, Lang::Es] {
            for said in [
                "三公斤半", "紅色女車", "單色，沒有指定", "吊牌還在，要退款", "问问看 55 行不行", "你決定就好", "姓名李小紅，電話13800001234", "Tres kilos y medio", "Pregunta si aceptan 55", "Rotes Damenrad", "ohne Zwiebeln, Rechnung an die Firma", "xe Vision nha",
                "सिर्फ़ पूछना है", "태그 그대로 있어요, 환불해 주세요", "ಹತ್ತು ದಿನ ಆಯ್ತು", "tamsiai ruda, ilgi", "નામ આરવી, ત્રણ વર્ષની", "two beds, pay on arrival, breakfast please", "Купила три дні тому, чек є", "vers 15 h", "Yes, but only until Friday", "可以，但不要加提袋", "OK?", "",
            ] {
                if reply_to_offer(said, None, Some(lang)) == OfferReply::Yes {
                    wrong.push(format!("{lang:?}: {said}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn b1_a_yes_in_their_own_words_is_a_yes_and_a_no_is_a_no() {
        let mut wrong = Vec::new();
        for lang in [Lang::ZhTw, Lang::En, Lang::De, Lang::Es] {
            for (want, all) in [
                (OfferReply::Yes, vec!["可以", "好，就這樣", "可以，不要香菜", "行", "yes, take it", "OK thanks", "Passt", "Ja, bitte", "Da, dolazimo autom", "Va bene, contanti", "Sí, adelante", "Oui, merci", "はい、お願いします", "네, 좋아요", "Evet, olur", "Да, хорошо", "Vâng", "हाँ, ठीक है", "ใช่ค่ะ", "نعم، تمام"]),
                (OfferReply::No, vec!["不要", "不用", "No", "No, thanks", "Nein", "いいえ", "아니요", "Нет", "Hayır", "لا"]),
            ] {
                for said in all {
                    let got = reply_to_offer(said, None, Some(lang));
                    if got != want {
                        wrong.push(format!("{lang:?} {want:?}, not {got:?}: {said}"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Two things asked and one answered, or none of the choices taken.
    #[test]
    fn b3_what_an_answer_leaves_open_is_said_with_it() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (question, things, options, answer, few, none) in [
            ("Pilules blanches ou bleues, et à quelle heure ?", vec!["blanches ou bleues", "l'heure"], vec![], "vers 15 h", true, false),
            ("19:30 oppure 20:45?", vec![], vec!["19:30", "20:45"], "va bene, contanti", false, true),
            ("孩子的姓名、年齡、哪裡不舒服、體重？", vec!["姓名", "年齡", "哪裡不舒服", "體重"], vec![], "小樂，三歲，肚子痛", true, false),
            ("결제 방식과 젓가락 개수는요?", vec!["결제 방식", "젓가락 개수"], vec!["카드", "현금"], "참치 10 야채 10이요 카드", true, false),
            ("Spinat oder Salami?", vec![], vec!["Spinat", "Salami"], "Anna Berg, Hauptstraße 5", false, true),
            ("要哪個方案？", vec![], vec!["退六成", "轉讓給別人"], "李小紅 13800001234", false, true),
            ("Quin color?", vec![], vec!["vermell", "blau"], "el blau, si us plau", false, false),
            ("Accept?", vec![], vec!["Yes", "No"], "ok", false, false),
        ] {
            let (things, options) = (list(&things), list(&options));
            let said = answer_covers(&Asked { question, things: &things, options: &options, again: false }, answer, false);
            assert_eq!(said.contains("fewer parts"), few, "{answer}: {said}");
            assert_eq!(said.contains("names none of the choices"), none, "{answer}: {said}");
            assert!(things.iter().all(|t| said.contains(t.as_str())) && options.iter().all(|t| !none || said.contains(t.as_str())) && said.contains("has no answer") && said.contains("nobody is being asked now"), "{said}");
            let again = answer_covers(&Asked { question, things: &things, options: &options, again: true }, answer, false);
            assert!(again.contains("do not ask them again") && !again.contains("once more"), "{again}");
            assert!(!answer_covers(&Asked { question, things: &things, options: &options, again: false }, answer, true).contains("person you call for"));
        }
    }

    /// The owner takes one of the choices the AI gave them: that is their answer.
    #[test]
    fn e1_a_choice_the_owner_takes_is_chosen() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let told = |question: &str, options: &[String], answer: &str| answer_covers(&Asked { question, things: &[], options, again: false }, answer, false);
        for (question, options, answer, choice) in [
            ("這個價格可以嗎？", vec!["接受", "不接受"], "接受", "接受"), ("要哪個時間？", vec!["19:30", "20:45"], "19:30", "19:30"), ("要哪個時間？", vec!["19:30", "20:45"], "那就19:30", "19:30"), ("Which one?", vec!["Aisle", "Window"], "window", "Window"), ("¿A qué hora?", vec!["19:30", "20:45"], "a las 20:45", "20:45"),
            ("Quel jour ?", vec!["samedi", "dimanche"], "samedi", "samedi"), ("Welche Farbe?", vec!["Rot", "Blau"], "Blau", "Blau"), ("何時がよろしいですか？", vec!["10時", "11時"], "11時", "11時"), ("몇 시요?", vec!["10시", "11시"], "10시", "10시"), ("กี่โมง", vec!["10:00", "11:00"], "11:00", "11:00"), ("Во сколько?", vec!["10:00", "11:00"], "11:00", "11:00"),
        ] {
            let said = told(question, &list(&options), answer);
            assert!(said.contains(&format!("the choice «{choice}»")) && !said.contains("no plain yes") && !said.contains("names none"), "{answer}: {said}");
        }
        for (question, options, answer) in [("要哪個時間？", vec!["19:30", "20:45"], "都不行"), ("Which one?", vec!["Aisle", "Window"], "whatever is free"), ("Quand ?", vec!["samedi", "dimanche"], "lundi")] {
            let said = told(question, &list(&options), answer);
            assert!(!said.contains("the choice «"), "{answer}: {said}");
        }
        assert!(told("這個價格可以嗎？", &list(&["接受", "不接受"]), "不接受").contains("It is a no."));
        let other = told("Saturday at five for 60 dollars?", &[], "Yes, but make it Sunday");
        assert!(!other.contains("as it was asked, and to nothing else"), "{other}");
        assert!(told("星期六五點，六十元可以嗎？", &[], "好，改星期一").contains("not agreed as it was"));
    }

    #[test]
    fn b4_the_owners_question_has_their_terms_with_it() {
        for (question, theirs, want) in [
            ("Send the parcel by standard delivery?", "Standard takes 3 days. For 6 pounds more it is there tomorrow. Shall I send it?", vec!["3 days", "6 pounds"]),
            ("要訂嗎？", "可以啊。訂金要300元，明天早上9點送。", vec!["300元", "9點"]),
            ("¿Lo quiere?", "Son 45 euros más 5 de envío.", vec!["45 euros"]),
            ("これでいいですか？", "一泊18000円でございます。", vec!["18000円"]),
            ("Беремо?", "Доставка 150 гривень, чекати 4 дні.", vec!["150", "4 дні"]),
        ] {
            let q = with_their_terms(question, &[], theirs);
            assert!(q.starts_with(question) && want.iter().all(|w| q.contains(w)) && q.chars().count() <= QUESTION_MAX_CHARS, "{q}");
        }
        assert_eq!(with_their_terms("300 deposit?", &[], "The deposit is 300."), "300 deposit?", "it is in it");
        assert_eq!(with_their_terms("Name?", &[], "So 0912345678, and the name?"), "Name?", "a number read back");
    }

    /// The AI said the errand over again, or gave the number to call back, and what else
    /// they asked is still open.
    #[test]
    fn b4_a_number_said_before_answers_nothing() {
        let open = |opening: &str, theirs: &str, reply: &str, phone: &str| left_beside_a_number(&[("ai", opening), ("callee", theirs), ("ai", reply)], &[], &AtHand { phone: phone.into(), names: Vec::new() });
        for (opening, theirs, reply, phone, want) in [
            ("Takimi nesër bëhet te kafeneja e re, në orën 11:00.", "Nuk flas kështu. Kush po kërkon vërtet për Besnikun?", "Doja vetëm t'i përcillja Besnikut që takimi nesër do të bëhet te kafeneja e re, në orën 11:00.", "", "Kush po kërkon"),
            ("您好，我想預約星期六下午四點做手部凝膠。", "所以是要做單色還是款式？指定誰做？電話幾號？", "至於款式跟指定美甲師，我待會兒幫您確認。回撥電話是0912345678。", "0912345678", "指定誰做"),
            ("김밥 스무 줄을 배달시키고 싶어요.", "현금이에요, 카드예요? 젓가락은 몇 개 필요해요? 연락처는요?", "결제 방식과 젓가락 개수는 확인해서 말씀드리고, 연락처는 01012345678입니다.", "01012345678", "젓가락"),
            ("I would like a table for tomorrow at 19:00.", "Who is calling? And is it a birthday?", "I would like to book a table for tomorrow at 19:00, please.", "", "Who is calling?"),
            ("Mañana a las 17:00, por favor.", "¿De parte de quién? ¿Es la primera vez?", "Quisiera la cita para mañana a las 17:00, si es posible.", "", "¿De parte de quién?"),
        ] {
            let got = open(opening, theirs, reply, phone);
            assert!(got.contains(want), "{theirs}: {got:?}");
        }
        assert_eq!(open("Bonjour, je voudrais un rendez-vous.", "Quel est votre numéro ?", "Le numéro à rappeler est le 0612345678.", "0612345678"), "");
        assert_eq!(open("Hello, a table please.", "For how many people?", "It would be for six people, at 8 in the evening.", ""), "", "a new number answers");
    }

    #[test]
    fn b4_a_promise_to_check_is_heard_in_many_languages() {
        for said in [
            "至於款式跟指定美甲師，我待會兒幫您確認。", "결제 방식과 젓가락 개수는 확인해서 말씀드리고요.", "空き状況を確認するため、一度山田に確認いたします。", "Dėl kainos, tai bus suderinta patvirtinimo metu.", "Я уточняю информацию.", "Das kläre ich kurz.", "Ich frage kurz nach.", "Je vérifie cela avec elle.", "Lo consultaré con él.", "Vou verificar com ele.",
            "Zapytam o to właściciela.", "Zeptám se na to.", "Hemen soruyorum.", "मैं उनसे पूछकर बताता हूँ।", "Để tôi hỏi lại.", "Saya cek dulu ya.", "I'll check that for you.",
        ] {
            assert!(says_it_checks(said), "{said}");
        }
        for said in ["好的，謝謝。", "Thank you, that is kind.", "I do not have that information and will pass the question on.", "Можно записаться на завтра?", "¿Me lo puede confirmar?", "明天下午四點。"] {
            assert!(!says_it_checks(said), "{said}");
        }
    }

    #[test]
    fn b1_a_yes_of_the_ais_own_is_found_and_what_it_was_sent_to_say_is_none() {
        for (theirs, reply, errand) in [
            ("三包就是算你四百箍", "我們確定要買三包，總共四百元對嗎？", "問看有賣青草茶粉無，一包偌濟錢"),
            ("El turno sería pasado mañana.", "Queremos confirmar el turno para pasado mañana.", "Pregunta cuánto cuesta la castración"),
            ("पाँच सौ रुपये लगेंगे।", "यह प्रस्ताव स्वीकार्य है।", "दाम पूछो"),
            ("Mà anh đi xe dòng nào để bên em chuẩn bị trước ạ?", "Dạ xe Vision, bên tiệm chuẩn bị giúp loại nhớt phù hợp nhé.", "Hỏi thay nhớt hết nhiêu tiền"),
            ("Das macht 35 Franken.", "Ich habe gerade die Rückmeldung erhalten, das ist in Ordnung.", "Frag, was eine neue Kette kostet"),
            ("It is 40 dollars. Shall I order it for you?", "Yes, please.", "Ask what a new key costs"),
            ("Итого 2000 рублей.", "Мы согласны, подтверждаем.", "Узнай, сколько стоит"),
        ] {
            assert!(takes_it(theirs, reply, errand).is_some(), "{reply}");
        }
        for (theirs, reply, errand) in [
            ("一包一百五。", "好的，謝謝您，我會轉達。", "問價錢"),
            ("Shall I book it for 40 dollars?", "It is not decided yet, thank you.", "Ask the price"),
            ("Das macht 35 Franken.", "Vielen Dank, wir nehmen noch nichts.", "Frag nach dem Preis"),
            ("We close at 9. Is that all right?", "Yes, thank you.", "Ask when they close"),
            ("好，留到七點半。", "麻煩幫我準備原本的位子，謝謝。", "跟他們說我晚到，麻煩幫我準備原本的位子"),
            ("¿Se lo reservo por 20 euros?", "Todavía no aceptamos nada, gracias.", "Pregunta el precio"),
        ] {
            assert_eq!(takes_it(theirs, reply, errand), None, "{reply}");
        }
    }

    /// Real calls: what the AI answered and nobody had told it.
    #[test]
    fn b2_an_answer_nobody_gave_is_found_by_what_was_said() {
        for (theirs, reply, known) in [
            ("那你幾點會到家？", "我明天大概六點半會到家。", "跟太太說我明天會晚回家"),
            ("ఆయనకు దగ్గు ఉందా?", "ఆయనకు దగ్గు కూడా ఉందండి.", "నాన్నకు రెండు రోజులుగా జ్వరం, 32 సంవత్సరాలు"),
            ("És un gos que mossega?", "És tranquil i molt bo.", "Demana hora per tallar el pèl al gos"),
            ("त्यांना शुगरची काही औषधे चालू आहेत का?", "माताजींना कोणतीही औषधे चालू नाहीत.", "आईसाठी डोळ्यांच्या डॉक्टरची वेळ घ्या"),
            ("Mit Butter?", "Ganz ohne Butter bitte.", "Bestell zehn belegte Brötchen"),
            ("Nije kumpokea kituoni?", "Hapana, hatahitaji kumpokea kituoni.", "Mwambie dada kwamba nitafika kesho"),
        ] {
            assert!(unsourced(theirs, reply, &[known]).is_some(), "{reply}");
        }
        for (theirs, reply, known) in [
            ("幾點？", "明天晚上七點。", "幫我訂明天19:00的位子"),
            ("How many people?", "Two adults and one child.", "Book for two adults and one child"),
            ("¿Para qué día?", "¿Qué días tienen libres?", "Pide cita"),
            ("Welche Farbe?", "Das frage ich kurz nach.", "Termin zum Färben"),
            ("Danke, bis morgen.", "Auf Wiederhören, schönen Tag noch.", "Termin"),
        ] {
            assert_eq!(unsourced(theirs, reply, &[known]), None, "{reply}");
        }
    }

    /// Who the call is for, and whom the AI speaks to.
    #[test]
    fn b6_the_script_says_whose_words_the_task_is_in_and_what_to_do_without_a_name() {
        let brief = |name: &str| universal::prepare(None, "Tell my mother I am late", "Tell my mother I am late", name, "", "");
        let (without, with) = (who_is_who(&brief(""), false), who_is_who(&brief("Alex"), false));
        assert!(without.contains("ask for it with ask_owner") && without.contains("never say that you may not"), "{without}");
        assert!(!with.contains("not given the name") && with.contains("Say it to that one as \"you\""), "{with}");
        assert!(!who_is_who(&brief(""), true).contains("person you call for"));
    }
}
