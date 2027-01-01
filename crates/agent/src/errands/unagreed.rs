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

use super::offer_reply::{amounts_agreed, number_words, other_terms, yes_to_amounts};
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
const ITSELF_MAX: usize = 3;
/// Letters of the other side's words that go to the owner whole ([`CallHooks::their_words_card`]).
const THEIRS_WHOLE: usize = 120;

/// What the program has said and done of this on one call.
#[derive(Debug, Default)]
pub struct Told {
    taken_back: usize,
    unsourced: Vec<String>,
    itself: usize,
    /// The cards with the other side's own words that went to the owner, as they read.
    cards: Vec<String>,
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

/// The amounts an `answer` of the owner's says yes to by name, in thousandths.
pub fn prices_agreed(answer: &str) -> Vec<i128> {
    yes_to_amounts(answer)
}

/// `question` asks what `q` asked, whatever words of theirs stand beside it («…»), with no
/// number in it that `q` had not. One of several questions in `q`, by itself, is another: it
/// may be the one their answer left open.
fn asks_the_same(q: &Question, question: &str) -> bool {
    let bare = |s: &str| s.split(" («").next().unwrap_or_default().to_string();
    let asked = bare(question);
    [&q.text, &q.original].into_iter().filter(|t| !t.trim().is_empty()).any(|t| {
        let (known, whole) = (numbers_in(t), bare(t));
        let part = whole.contains(asked.trim()) && sentences(&whole).into_iter().filter(|s| asks_something(s)).count() > sentences(&asked).into_iter().filter(|s| asks_something(s)).count();
        !part && same_question(&whole, &asked) && numbers_in(&asked).iter().all(|n| *n == MILLI || known.contains(n))
    })
}

/// The amounts of money in their `words`: beside a currency, written as only an amount is
/// ("80,000"), or new to the `task` where they speak of paying or of all of it ("nine hundred
/// in all"). A phone number, an hour, an order or an extension number is none.
pub fn amounts_named(words: &str, task: &[i128]) -> Vec<i128> {
    let named: Vec<i128> = money_mentions(words).iter().flat_map(|m| numbers_in(m)).collect();
    if !named.is_empty() {
        return named;
    }
    let mut out: Vec<i128> = words.split(|c: char| !(c.is_numeric() || matches!(c, ',' | '.' | '٬'))).filter(|w| in_thousands(w)).flat_map(numbers_in).collect();
    let paying = || super::as_said::is_in_all(words) || super::as_asked::costs(words);
    if out.is_empty() && words.chars().filter(|c| c.is_numeric()).count() < 8 && paying() {
        // "On January 1, 2027, all is booked."
        let year = i128::from(chrono::Datelike::year(&chrono::Local::now()));
        // Whichever side of the new year the place called is on: it may be a day behind here.
        let of_date = [year - 1, year, year + 1].map(|y| y * MILLI);
        out.extend(numbers_in(words).into_iter().filter(|n| *n >= 20 * MILLI && !task.contains(n) && !of_date.contains(n)));
    }
    out
}

/// `words` have an amount written out ("fifty dollars more"), and not only a word for money
/// (「貴庚」, and "peso", which is the weight of a cat too).
pub fn amount_in_words(words: &str) -> bool {
    let asks = || words.contains(['?', '？', '؟']) || crate::end_call::ends_on_question(words);
    universal::names_new_price(words, &[]) && (!number_words(&words.to_lowercase()).is_empty() || super::as_said::is_in_all(words) || !asks())
}

/// `word` is a number written in groups of three ("1,000", "270.000").
fn in_thousands(word: &str) -> bool {
    let mut groups = word.trim_matches([',', '.', '٬']).split([',', '.', '٬']);
    let first = groups.next().unwrap_or_default();
    let rest: Vec<&str> = groups.collect();
    (1..=3).contains(&first.chars().count()) && !first.starts_with('0') && !rest.is_empty() && rest.iter().all(|g| g.chars().count() == 3)
}

/// The parts of an answer: what stands between commas, stops and lines.
fn parts(answer: &str) -> usize {
    answer.split([',', '，', '、', '،', ';', '；', '.', '。', '।', '۔', '!', '！', '\n', '/']).filter(|p| p.chars().any(char::is_alphanumeric)).count()
}

/// Letters in pairs, for a script without spaces, or whole words.
pub(super) fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    // The marks that join letters in Indian scripts are inside a word ("దగ్గు").
    let joins = |c: char| matches!(c as u32, 0x093C | 0x094D | 0x09BC | 0x09CD | 0x0A3C | 0x0A4D | 0x0ABC | 0x0ACD | 0x0B4D | 0x0BCD | 0x0C4D | 0x0CCD | 0x0D4D | 0x0DCA | 0x200C | 0x200D);
    for w in text.split(|c: char| !(c.is_alphanumeric() || joins(c))).filter(|w| !w.is_empty()) {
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
            match left_out(asked, answer) {
                Some((in_it, out_of_it)) => out.push_str(&format!(" They answered: {}. They did not answer: {}. Never answer that for them, not even that it is fine.", in_it.join("; "), out_of_it.join("; "))),
                None => out.push_str(" The answer has fewer parts than that: at least one of them is likely still open."),
            }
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
        (_, Some(o)) => out.push_str(&format!(" That is the choice «{}»: they have chosen it, so go by it, and by nothing beyond it. Where the choice says it otherwise than they do, their own words count.", quoted(o))),
        (OfferReply::Yes, _) if other_terms(answer, &card, None).any() => out.push_str(" There is a yes in it, and with it something else than was asked (another day, time, number or limit): what was asked is not agreed as it was. Put what they want to the other side first."),
        (OfferReply::Yes, _) => out.push_str(" There is a yes in it: to what was asked, as it was asked, and to nothing else."),
        (OfferReply::Neither, _) if !yes_to_amounts(answer).is_empty() => out.push_str(" It says yes to the amount it names: when that is what the other side asks for, it is agreed, so say so and never that it is not decided. It is a yes to nothing else."),
        (OfferReply::Neither, _) => out.push_str(" There is no plain yes in it: it agrees to no price, time, charge, change or order. Nor is there a no in it: turn nothing of theirs down, put these words to them as they are."),
    }
    out.push_str(" What was asked and is in neither the answer, the task nor the details has no answer: never fill it in, guess it, or say that they said, agreed to or confirmed it, least of all about health, medicine, allergies or money.");
    out.push_str(if asked.again {
        " They have been asked this before: do not ask them again. Say of what is still open that you do not have it, and ask whether it can go on without it."
    } else {
        " For what is still open call ask_owner once more, silently, with that alone; when they do not say it then either, say that you do not have it, and ask whether it can go on without it."
    });
    out.push_str(" This answer is in: nobody is being asked now, so never say that you are still asking, waiting or checking unless you have called ask_owner again.");
    if as_owner { universal::in_own_voice(&out) } else { out }
}

/// The things of `asked` that `answer`, with fewer parts than things, speaks of, and those it
/// leaves out: told by the words only one of them has. None: they do not tell.
fn left_out(asked: &Asked<'_>, answer: &str) -> Option<(Vec<String>, Vec<String>)> {
    let took = chosen(asked.question, asked.options, answer).map(String::as_str).unwrap_or_default();
    let said: Vec<String> = [answer, took].into_iter().flat_map(tokens).collect();
    let words: Vec<Vec<String>> = asked.things.iter().map(|t| tokens(t)).collect();
    let own = |i: usize| words[i].iter().filter(|t| said.contains(t) && words.iter().enumerate().all(|(j, w)| j == i || !w.contains(t))).count();
    let mut found: Vec<(usize, usize)> = (0..words.len()).map(|i| (own(i), i)).collect();
    found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let n = parts(answer);
    if n == 0 || found[n - 1].0 == 0 || found[n - 1].0 == found[n].0 {
        return None;
    }
    let named = |list: &[(usize, usize)]| list.iter().map(|(_, i)| format!("«{}»", one_line(&asked.things[*i], SAY_MAX_CHARS).replace(['«', '»'], "\""))).collect();
    Some((named(&found[..n]), named(&found[n..])))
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
pub(super) fn asks_something(sentence: &str) -> bool {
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
    "спрашива", "спрошу", "узнаю у", "питаю", "спитаю", "ptám se", "zeptat", "pýtam sa", "spýtam", "pytam", "spytam", "kérdezem", "megkérdem", "întreb", "pitam", "vprašam", "питам", "питаћу", "прашувам", "klausiu", "paklausiu", "jautāju", "jautāšu", "ik vraag", "ek vra", "le pregunto", "estoy preguntando", "je lui demande", "sto chiedendo", "li pregunto", "ho pregunto", "ρωτάω", "ρωτώ", "po pyes", "po e pyes", "spyr",
    "שואל", "أسأله", "سأسأل", "دارم می‌پرسم", "سوال می‌کنم", "विचारत", "सोध्दै", "అడుగుతున్న", "అడుగుతు", "అడుగుతాను", "అడిగి చెబుత", "അന്വേഷി", "අහනවා", "විමස", "မေးနေ", "ვეკითხ", "հարցնում", "እየጠየቅ", "асууж", "กำลังถาม", "ขอถาม", "tôi hỏi", "đang hỏi", "hỏi ý", "menanyakan", "saya tanya", "tinatanong", "magtatanong", "tatanungin",
    "ninauliza", "ninamuuliza", "nitamuuliza", "naendelea kufuatilia", "ninaendelea kufuatilia", "nasubiri jibu", "nasubiri majibu", "itatanong", "titingnan", "nitauliza", "naangalia", "akan saya tanya", "saya cek", "saya semak", "galdetu", "ho consult", "comprovar", "сұрап", "асууя", "ልጠይቅ",
];

/// Thanks, and what they are thanked for beside it: "thank you for confirming" checks nothing.
const THANKS: &[&str] = &[
    "感謝", "感谢", "謝謝", "谢谢", "多謝", "ありがとう", "恐れ入り", "감사", "고맙", "thank", "gracias", "merci", "remerci", "dank", "obrigad", "grazie", "ringrazi", "cảm ơn", "спасибо", "благодар", "дякую", "شكرا", "أشكر", "ขอบคุณ", "dziękuj", "děkuj", "ďakuj", "teşekkür", "terima kasih", "ευχαριστ", "gràcies", "tack", "mulțum", "köszön", "धन्यवाद", "asante",
];
const CONFIRMED: &[&str] = &["確認", "确认", "확인", "confirm", "xác nhận", "التأكيد", "تأكيد", "التأكد", "подтвержд", "bestätig", "ยืนยัน", "konfirmasi", "potwierdz", "potvrz", "potvrd", "checking"];

/// `s` in lower case without what it thanks them for confirming.
fn without_thanks(s: &str) -> String {
    let low = s.to_lowercase();
    low.split_inclusive([',', '，', '、', '،', ';']).map(|c| if THANKS.iter().any(|w| c.contains(w)) { CONFIRMED.iter().fold(c.to_string(), |t, w| t.replace(w, " ")) } else { c.to_string() }).collect()
}

/// `said`, the AI's, says that it will ask, check or confirm, or has them wait.
pub fn says_it_checks(said: &str) -> bool {
    sentences(said).into_iter().filter(|s| !s.trim_end().ends_with(['?', '？', '؟'])).any(|s| {
        let low = without_thanks(s);
        STILL_CHECKING.iter().chain(CHECKS_TOO).any(|w| low.contains(w)) || crate::end_call::asks_to_wait(&low) || promises_to_check(s)
    })
}

/// The AI says that it does not have something, or does not know: no answer, and no
/// invention either.
const LACKS: &[&str] = &[
    "don't have", "do not have", "not have that", "don't know", "do not know", "not sure", "no information", "wasn't told", "no tengo", "no lo sé", "no sé", "no dispongo", "je n'ai pas", "ne sais pas", "n'ai pas l", "nicht vor", "habe ich nicht", "habe keine", "weiß ich nicht", "weiß nicht", "nicht bekannt",
    "não tenho", "não sei", "não consta", "non ho", "non so", "non dispongo", "heb ik niet", "weet ik niet", "weet niet", "nie mam", "nie wiem", "nemám", "nevím", "neviem", "nemam", "ne znam", "nimam", "ne vem", "nu am", "nu știu", "nincs", "nem tudom", "нет инфор", "нет данных", "нет сейчас", "сейчас нет", "не знаю", "не располага", "немає інформ", "не маю", "нямам", "не знам", "немам",
    "bilmiyorum", "bilgim yok", "bilgi yok", "neturiu", "nežinau", "man nav", "nezinu", "mul ei ole", "ei tea", "minulla ei", "en tiedä", "har jag inte", "har inte", "vet inte", "har jeg ikke", "har ikke", "vet ikke", "ved ikke", "δεν έχω", "δεν γνωρίζω", "δεν ξέρω", "no tinc", "no ho sé", "nuk kam", "nuk e di",
    "沒有這", "没有这", "沒有相關", "没有相关", "沒有資", "没有资", "沒有提供", "没有提供", "不清楚", "不確定", "不确定", "不知道", "不曉得", "無法確定", "无法确定", "わかりません", "分かりません", "存じ", "わかりかね", "分かりかね", "情報を持って", "聞いておりません", "伺っておりません", "정보가 없", "모르", "알지 못", "확인되지 않",
    "ไม่ทราบ", "ไม่มีข้อมูล", "ไม่แน่ใจ", "không biết", "không có thông tin", "chưa có thông tin", "không rõ", "tidak tahu", "tidak punya", "tidak ada info", "belum tahu", "tidak pasti", "hindi ko alam", "wala akong", "sina taarifa", "sina habari", "sijui", "sina hakika", "ليس لدي", "لا أعرف", "لا أعلم", "لا أملك", "אין לי", "לא יודע", "ندارم", "نمی‌دانم", "نہیں معلوم", "معلوم نہیں",
    "जानकारी नहीं", "नहीं पता", "पता नहीं", "माहिती नाही", "माहित नाही", "जानकारी छैन", "থাহা", "জানি না", "তথ্য নেই", "ખબર નથી", "માહિતી નથી", "ਪਤਾ ਨਹੀਂ", "தெரிய", "தகவல் இல்லை", "తెలియ", "సమాచారం లేదు", "ಗೊತ್ತಿಲ್ಲ", "ಮಾಹಿತಿ ಇಲ್ಲ", "അറിയില്ല", "വിവരമില്ല", "දන්නේ නැ", "არ ვიცი", "არ მაქვს", "չգիտեմ", "չունեմ",
];

/// `said` says that the AI does not have it or does not know ([`LACKS`]).
fn lacks_it(said: &str) -> bool {
    let low = said.to_lowercase().replace('\u{2019}', "'");
    // 「沒有病人的詳細資料」
    let no_details = ["沒有", "没有"].iter().filter_map(|w| low.find(w)).any(|i| ["資料", "资料", "資訊", "信息", "訊息"].iter().any(|d| low[i..].contains(d)));
    no_details || LACKS.iter().any(|w| low.contains(w))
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

/// The AI turns something of theirs down, in its own words.
const REFUSES: &[&str] = &[
    "doesn't work", "does not work", "won't work", "not accept", "can't accept", "cannot accept", "we decline", "is declined", "is not acceptable", "nicht akzept", "nicht angenommen", "nehmen wir nicht an", "lehnen", "abgelehnt", "passt nicht", "passt leider nicht", "no acept", "no nos sirve", "no le sirve", "no le viene bien", "rechaza", "n'accept", "pas accept", "refuse", "ne convient pas", "ne lui convient pas",
    "não aceit", "não serve", "recusa", "non accett", "rifiuta", "non va bene", "niet akkoord", "niet accept", "accepteren we niet", "nie akcept", "odrzuca", "nie pasuje", "nepřijím", "odmít", "neprijím", "odmiet", "nehodí", "ne prihvać", "odbija", "не принима", "не подходит", "отказыва", "не соглас", "не прийма", "не підход", "відмовля", "не приема", "nu accept", "nem fogad", "nem felel meg", "δεν δεχ", "δεν αποδεχ",
    "kabul etmiyor", "kabul edilmiyor", "uygun değil", "accepterar inte", "aksepterer ikke", "accepterer ikke", "ei hyväksy", "no accept", "no li va bé", "لا نقبل", "لا يقبل", "نرفض", "غير مقبول", "لا يناسب", "לא מקבל", "לא מתאים", "قبول نمی", "स्वीकार नहीं", "मंज़ूर नहीं", "मंजूर नहीं", "không chấp nhận", "không đồng ý", "từ chối", "ไม่ยอมรับ", "ไม่สะดวก", "ปฏิเสธ", "tidak menerima", "tidak bisa menerima", "tidak setuju", "menolak",
    "hatukubali", "hakubali", "hindi tinatanggap", "不接受", "無法接受", "无法接受", "沒辦法接受", "没办法接受", "不能接受", "不方便", "拒絕", "拒绝", "婉拒", "お受けできません", "お断り", "都合がつ", "都合が悪", "받아들일 수 없", "수락하지 않", "거절",
];
/// Not a no yet.
const NOT_YET: &[&str] = &["not yet", "noch nicht", "todavía", "aún", "encore", "ainda", "ancora", "nog niet", "jeszcze", "ještě", "ešte", "ещё", "еще", "ще не", "henüz", "還沒", "尚未", "还没", "まだ", "아직", "chưa", "ยังไม่", "belum", "بعد", "अभी"];

/// The sentence of `reply` in which the AI turns an offer down.
fn refuses_it(reply: &str) -> Option<String> {
    sentences(reply).into_iter().map(str::trim).find(|s| {
        let low = s.to_lowercase().replace('\u{2019}', "'");
        REFUSES.iter().any(|w| low.contains(w)) && !NOT_YET.iter().any(|w| low.contains(w))
    }).map(str::to_string)
}

/// The note after [`refuses_it`]. `yes`: the owner had said yes to it.
pub fn not_refused_client_content(as_owner: bool, said: &str, yes: bool) -> String {
    let said = one_line(said, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let text = if yes {
        "but the person you call for has said yes to it. Put it right now, in one short sentence: what they offered is fine, just as they offered it."
    } else {
        "but the person you call for has not said no to it. Put it right now, in one or two short sentences: it is not turned down and not taken either, the person you call for decides, and what they did say you may pass on as it is."
    };
    let text = if as_owner { universal::in_own_voice(text) } else { text.to_string() };
    crate::prompts::client_turn(&format!("[System note, not said by the other person] You said «{said}», {text} {}", CALL_LANGUAGE.get()))
}

/// What the program has the AI put right at once.
pub enum PutRight {
    /// It took or agreed to something ([`takes_it`]).
    Taken(String),
    /// It turned something down ([`refuses_it`]); whether the owner had said yes to it.
    Refused(String, bool),
}

impl PutRight {
    pub fn client_content(&self, as_owner: bool) -> String {
        match self {
            PutRight::Taken(said) => take_back_client_content(as_owner, said),
            PutRight::Refused(said, yes) => not_refused_client_content(as_owner, said, *yes),
        }
    }
}

// ----- what nobody told it

/// Words of every day in any task, by their first six letters: they tell nothing of where
/// an answer is from.
static COMMON: LazyLock<std::collections::HashSet<String>> = LazyLock::new(|| {
    "the and you your for are has have had his her him she they them their this that with from not but was were will would can could please yes thank thanks also just there here what when who how does did our its any all is it to of in on at \
     der die das und ist sind sie wir mit für ein eine einen einem nicht auch bitte danke haben hat kann noch sehr uns ihr ihre ich den dem von im es \
     que los las una uno por para con del está esta este son muy pero sus tiene gracias favor también usted ella \
     les des est pour avec dans qui vous nous pas sur son ses elle merci oui cette cela bien une \
     che per della sono non grazie anche lei suo il uma com não sim obrigado obrigada ele ela seu sua tem também \
     это что как для или она они его был есть нет спасибо хорошо пожалуйста можно вас нас він вона дякую так \
     هذا هذه على من في إلى نعم شكرا مع عن هل không của cho này anh chị vâng cảm có là và em \
     els amb més molt gràcies yang dan untuk ini itu ada tidak dengan akan sudah kwa hiyo hilo hii yake yako sana asante wake \
     bir bu için ile var yok evet çok ako sme som nie prosím ďakujem ktorý aby aké jest dla proszę który jsem pro dobře dobre \
     謝謝您 谢谢您 好的 麻煩您了 麻烦您了 再見 再见 不客氣 沒問題 没问题 請問 请问 可以 我們 我们 這樣 这样 감사합니다 안녕히 계세요 네 \
     है हैं और नहीं हाँ वह यह आप క ఉంది అండి కూడా ఆయన ఆయనకు".split_whitespace().flat_map(tokens).collect()
});

/// The words of `text` that tell something ([`tokens`] but the everyday ones, and the
/// kana between a Japanese sentence's words).
fn telling(text: &str) -> Vec<String> {
    let hiragana = |t: &str| t.chars().any(|c| ('\u{3040}'..='\u{309F}').contains(&c));
    tokens(text).into_iter().filter(|t| !hiragana(t) && !COMMON.contains(t)).collect()
}

/// `reply` in what stands between commas and stops, but its questions and what says that
/// it is asked, or not known.
fn assertions(reply: &str) -> Vec<&str> {
    let plain = |s: &&str| !s.trim_end().ends_with(['?', '？', '؟']) && !says_it_checks(s) && !lacks_it(s);
    sentences(reply).into_iter().filter(plain).flat_map(|s| s.split(['，', ',', '、', '،', ';', '；'])).map(str::trim).filter(|c| c.chars().any(char::is_alphanumeric)).collect()
}

/// What `reply` tells of what they asked (`asked`: their questions so far) that is in none
/// of `known`: "he has a cough" to "does he cough?", when nobody had said so. A part of a
/// sentence with a number in it is left to [`unsourced`].
pub fn invented(asked: &[&str], reply: &str, known: &[&str]) -> Vec<String> {
    let source: std::collections::HashSet<String> = known.iter().flat_map(|k| telling(k)).collect();
    let open: std::collections::HashSet<String> = asked.iter().flat_map(|q| telling(&without_tags(q))).filter(|t| !source.contains(t)).collect();
    if open.is_empty() {
        return Vec::new();
    }
    let made_up = |c: &&str| {
        let said = telling(c);
        let of = |set: &std::collections::HashSet<String>| said.iter().filter(|t| set.contains(*t)).count();
        c.chars().filter(|c| c.is_numeric()).count() < 5 && !numbers_in(c).iter().any(|n| *n > 2 * MILLI) && of(&open) > of(&source)
    };
    assertions(reply).into_iter().filter(made_up).map(str::to_string).collect()
}

/// They ask how one is, whether one is heard, whether that is all right, who is calling or
/// what for: nothing for the owner.
const SMALL_TALK: &[&str] = &[
    "how are you", "can you hear", "are you there", "is that ok", "is that all right", "is that right", "is this ok", "anything else", "can i help", "may i help", "who is this", "who's calling", "who is calling", "what can i do", "you know", "cómo está", "me escucha", "me oye", "está bien", "algo más", "en qué puedo", "quién habla", "de parte de quién", "comment allez", "vous m'entendez", "puis-je vous aider", "qui est à l'appareil", "autre chose", "ça va",
    "wie geht", "hören sie mich", "kann ich helfen", "kann ich ihnen helfen", "kann ich für sie tun", "wer spricht", "mit wem spreche", "sonst noch", "in ordnung", "como vai", "tudo bem", "está me ouvindo", "posso ajudar", "quem fala", "mais alguma coisa", "come sta", "mi sente", "posso aiutar", "chi parla", "va bene", "как дела", "слышите", "чем могу", "кто говорит", "что-нибудь ещё", "как поживаете", "чим можу", "ali me čujete",
    "你好嗎", "你好吗", "聽得到", "听得到", "有什麼", "有什么", "什麼事", "什么事", "哪位", "還有別的", "还有别的", "這樣可以", "这样可以", "對不對", "对不对", "這樣對", "这样对", "お元気", "聞こえ", "ご用件", "よろしいでしょうか", "どちら様", "잘 들리", "들리세요", "무엇을 도와", "누구세요", "더 필요", "안녕하세요", "anh khỏe", "nghe rõ", "giúp gì", "ai đấy", "ai vậy", "apa kabar", "bisa dibantu", "ada yang bisa", "dengan siapa", "habari", "naweza kukusaidia", "kamusta", "maitutulong",
    "nasılsınız", "yardımcı", "duyuyor musunuz", "kim arıyor", "كيف حالك", "تسمعني", "أساعدك", "من معي", "من المتصل", "สบายดี", "ได้ยินไหม", "ให้ช่วยอะไร", "ใครโทร", "कैसे हैं", "सुन पा", "मदद कर", "कौन बोल", "చెప్పండి", "jak się", "w czym mogę", "kto mówi", "jak vám mohu", "s čím vám", "ako vám môžem", "kto volá", "hoe gaat", "kan ik helpen", "met wie spreek",
];

/// `said` is of [`SMALL_TALK`].
fn small_talk(said: &str) -> bool {
    let low = said.to_lowercase();
    SMALL_TALK.iter().any(|w| low.contains(w))
}

/// Asking only whether it is so: words that name nothing themselves.
const TAGS: &[&str] = &[
    "so", "correct", "right", "then", "okay", "ok", "confirm", "confirmed", "true", "exactly", "just", "sure", "meant", "mean", "said", "want", "wanted", "would", "like", "correcto", "correcta", "cierto", "verdad", "entonces", "seguro", "exacto", "sería", "seria", "quiere", "donc", "alors", "exact", "exacte", "bien", "c'est", "noté", "voulez", "serait", "also", "richtig", "korrekt", "stimmt", "dann", "genau", "wäre", "möchten", "então", "certo", "correto", "isso", "seria", "quer",
    "quindi", "allora", "giusto", "corretto", "esatto", "vero", "sarebbe", "dus", "klopt", "juist", "toch", "значит", "верно", "правильно", "итак", "точно", "отже", "вірно", "więc", "zgadza", "prawda", "takže", "správně", "ano", "yani", "doğru", "değil", "vậy", "đúng", "phải", "không", "nhé", "chứ", "إذن", "إذا", "صحيح", "يعني", "أليس", "كذلك", "doncs", "correcte", "oi", "सही", "ठीक", "मतलब", "jadi", "benar", "betul", "stämmer", "rätt", "siis", "tama", "sawa", "λοιπόν", "σωστά", "נכון", "אז", "clock", "uhr", "heures", "horas", "hodin", "giờ", "часа", "часов", "години", "الساعة", "बजे", "saat", "jam",
    // Counted, after their number.
    "people", "persons", "person", "guests", "personas", "personnes", "personen", "leute", "pessoas", "persone", "người", "человек", "человека", "orang", "kişi", "osób", "osoby",
];
const TAGS_GLUED: &[&str] = &[
    "左様でございますか", "對嗎", "对吗", "對吧", "对吧", "對不對", "对不对", "是嗎", "是吗", "是吧", "沒錯吧", "没错吧", "沒錯", "没错", "正確", "正确", "所以", "那就", "就是", "跟您確認一下", "跟您确认一下", "確認一下", "确认一下", "您是說", "您是说", "這樣", "这样", "でお間違いない", "間違いない", "お間違え", "よろしい", "맞으시죠", "맞으세요", "맞습니까", "맞나요", "맞죠", "그러면", "그럼", "이시죠", "이죠", "ใช่ไหม", "ใช่มั้ย", "ใช่หรือไม่", "ถูกต้องไหม", "ถูกต้อง", "สรุปว่า", "นะคะ", "นะครับ", "คะ", "ครับ",
];
/// Han letters that name nothing: how it is asked, how a day and an hour are written.
const PLAIN_HAN: &str = "是的就那了好請请喔哦嗎吗呢啊囉吧您你我們们幫帮這这一月號号日點点分時时半整要想對对在有個个位約约訂订預预定登記记排人名";

/// `text` without what only asks whether it is so.
fn without_tags(text: &str) -> String {
    let low = TAGS_GLUED.iter().fold(text.to_lowercase().replace('\u{2019}', "'"), |t, w| t.replace(w, " "));
    low.split_whitespace().filter(|w| !TAGS.contains(&w.trim_matches(|c: char| !c.is_alphanumeric()))).collect::<Vec<_>>().join(" ")
}

/// Letters beside a tag that still name nothing ("is that").
const TAG_REST_MAX: usize = 8;

/// What the AI was given, to tell what they only read back to it: the errand, the owner's
/// answers and what the AI opened with, never what they said themselves.
struct Given {
    known: Vec<String>,
    /// The days the errand is about, and today, there.
    days: Vec<chrono::NaiveDate>,
    today: Option<chrono::NaiveDate>,
}

impl Given {
    fn of(e: &super::Errand, said: &[(&'static str, String)]) -> Self {
        let ours: Vec<(&'static str, String)> = said.iter().skip_while(|(who, _)| *who != "ai").take_while(|(who, _)| *who == "ai").cloned().collect();
        let place = super::place_of(e, &e.sim_country, chrono::Local::now().fixed_offset());
        let today = place.now.filter(|_| place.sure).map(|n| n.date());
        let task = e.brief.as_ref().map(|b| if b.task.trim().is_empty() { &b.public_task } else { &b.task }).unwrap_or(&e.task);
        Given { known: sources(&ours, e), days: place.days_wanted(task, task), today }
    }

    /// `s` says nothing but what the AI was given (the day, the hour, how many, the name):
    /// "so tomorrow at three, correct?". None: it names nothing ("correct?").
    fn reads_back(&self, s: &str) -> Option<bool> {
        use crate::appointments::said_day;
        // In kana nothing else tells it from a question of its own.
        if ["どれ", "どの", "どち", "どう", "どこ", "どな", "だれ", "なに", "なん", "いつ", "いくつ", "いくら", "くらい", "ぐらい"].iter().any(|w| s.contains(w)) {
            return Some(false);
        }
        let rest = super::offer_reply::without_weekdays(&without_tags(s));
        let half_day = |n: i128| if n > 12 * MILLI && n < 25 * MILLI { n - 12 * MILLI } else { n };
        // 「一下」 counts nothing.
        let one = rest.contains('1') || ["一位", "一人", "一個人", "一个人", "한 명", "one person"].iter().any(|w| rest.contains(w));
        let numbers: Vec<i128> = numbers_in(&rest).into_iter().filter(|n| one || *n != MILLI).collect();
        let days = self.today.map(|t| said_day::days_of(s, t)).unwrap_or_default();
        let of_a_day = |w: &str| {
            let on = |t: &str| self.today.is_some_and(|d| !said_day::days_of(t, d).is_empty() || !said_day::dated(t, d).is_empty());
            on(w) || on(&format!("{w} 1")) || on(&format!("1 {w}")) || on(&format!("1. {w}"))
        };
        let on_the_day = !days.is_empty() && days.iter().all(|d| self.days.contains(d));
        let kana = |c: char| ('\u{3040}'..='\u{309F}').contains(&c);
        let glued = |c: char| matches!(c as u32, 0x3400..=0x9FFF | 0x30A0..=0x30FF | 0xAC00..=0xD7A3);
        let has = |c: char| self.known.iter().any(|k| k.contains(c));
        let letters: Vec<char> = rest.chars().filter(|c| glued(*c) && !PLAIN_HAN.contains(*c) && !"零〇二兩两三四五六七八九十百".contains(*c) && !(on_the_day && "星期週周禮礼拜曜木金土火水".contains(*c))).collect();
        let source: std::collections::HashSet<String> = self.known.iter().flat_map(|k| tokens(k)).collect();
        let words: Vec<&str> = rest.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty() && !w.chars().any(|c| glued(c) || kana(c) || c.is_numeric())).filter(|w| !(on_the_day && of_a_day(w))).collect();
        let in_words = super::offer_reply::number_words;
        let heard: Vec<i128> = self.known.iter().flat_map(|k| numbers_in(k).into_iter().chain(in_words(&k.to_lowercase()).into_iter().map(|n| i128::from(n) * MILLI))).map(half_day).collect();
        // "At seven" of a task for 7 pm.
        let given = |w: &str| { let n = in_words(w); !n.is_empty() && n.iter().all(|n| heard.contains(&half_day(i128::from(*n) * MILLI))) };
        let counted = words.iter().any(|w| given(w));
        let telling: Vec<String> = words.iter().filter(|w| !given(w)).flat_map(|w| tokens(w)).filter(|t| !COMMON.contains(t)).collect();
        if !counted && numbers.is_empty() && days.is_empty() && letters.is_empty() && telling.is_empty() {
            return None;
        }
        // Their "1" of January the first, once the day is right.
        let dated = |n: &i128| on_the_day && days.iter().any(|d| [i128::from(chrono::Datelike::day(d)), i128::from(chrono::Datelike::month(d)), i128::from(chrono::Datelike::year(d))].contains(&(n / MILLI)));
        let morning = ["am", "a.m"].iter().any(|w| universal::has_words(s, w)) && !self.known.iter().any(|k| universal::has_words(k, "am") || universal::has_words(k, "a.m"));
        let same_day = days.is_empty() || on_the_day || (self.days.is_empty() && telling.iter().all(|t| source.contains(t)) && letters.iter().all(|c| has(*c)));
        Some(same_day && !morning && numbers.iter().all(|n| heard.contains(&half_day(*n)) || dated(n)) && letters.iter().all(|c| has(*c)) && telling.iter().all(|t| source.contains(t)))
    }
}

/// The sentences of `theirs` that ask for something the task may not have: not small talk,
/// nor what is at hand, nor the errand read back to be confirmed ([`Given::reads_back`]).
fn to_be_told(theirs: &str, at_hand: &AtHand, given: &Given) -> String {
    let names = at_hand.names.join(" ");
    let asks = |s: &str| asks_something(s) && !crate::stall_script::asks_if_ai(s);
    let mut out: Vec<&str> = Vec::new();
    let mut before: Option<&str> = None;
    for s in sentences(theirs).into_iter().map(str::trim).filter(|s| s.chars().any(char::is_alphanumeric)) {
        let last = before.replace(s);
        if !asks(s) {
            continue;
        }
        // The number to call back, said again: the AI has it, right or wrong. So with "is that
        // correct?" after it.
        let number = |l: &str| super::reads_number(l, &at_hand.phone);
        if number(s) || (last.is_some_and(number) && said_weight(s) <= super::FOLLOW_UP_MAX && !at_hand.names_something(s)) {
            continue;
        }
        let same = given.reads_back(s);
        let read_back = match same {
            Some(all) => all && !at_hand.names_something(s),
            // "Tomorrow at three. Is that correct?"
            None => {
                let left = said_weight(&without_tags(s));
                left <= TAG_REST_MAX && left < said_weight(s) && last.is_none_or(|l| given.reads_back(l) != Some(false))
            }
        };
        if !read_back && !at_hand.covers(s, &names) && !small_talk(s) && !crate::end_call::asks_to_wait(s) {
            if let (None, Some(l)) = (same, last.filter(|l| !out.contains(l))) {
                out.push(l);
            }
            out.push(s);
        }
    }
    out.join(" ")
}

/// Han letters of no matter of their own beside [`PLAIN_HAN`].
const NO_MATTER_HAN: &str = "沒没什麼么可以不會会需";

/// The owner has said something of what `sentence` asks on this call: a word of it is in one
/// of their answers. A name in it tells nothing ("does Lily have asthma?").
fn answered(e: &super::Errand, sentence: &str) -> bool {
    let words: Vec<&str> = sentence.split_whitespace().enumerate().filter(|(i, w)| *i == 0 || !w.chars().find(|c| c.is_alphabetic()).is_some_and(char::is_uppercase)).map(|(_, w)| w).collect();
    let tells = |t: &String| !t.chars().all(|c| PLAIN_HAN.contains(c) || NO_MATTER_HAN.contains(c));
    let asked: Vec<String> = telling(&words.join(" ")).into_iter().filter(tells).collect();
    let result = answers_given(&e.questions).chain(e.owner_instructions.iter().map(String::as_str)).any(|a| {
        let said = telling(a);
        asked.iter().any(|t| said.contains(t))
    });
    result
}

/// Every amount the owner has said yes to on the call of `e`, in thousandths: that of the offer
/// they approved, those in their answers ([`amounts_agreed`]), those they typed with a yes.
pub(super) fn owner_agreed(e: &super::Errand) -> Vec<i128> {
    let guard = e.brief.as_ref().map(|b| &b.commit_guard);
    let offer = guard.filter(|g| g.owner_approved).and_then(|g| g.agreed.as_ref()).map(|a| [a.total_minor, a.unit_minor].into_iter().flatten().map(|n| universal::whole_amount(n, &a.currency)).collect::<Vec<_>>());
    let standing = e.questions.iter().filter(|q| !guard.is_some_and(|g| g.of_another_offer(&q.id)));
    let answered = standing.flat_map(|q| answers_given(std::slice::from_ref(q)).flat_map(|a| amounts_agreed(&q.text, &q.options, &q.beside, a)).collect::<Vec<_>>());
    offer.into_iter().flatten().chain(answered).chain(e.owner_instructions.iter().flat_map(|s| yes_to_amounts(s))).collect()
}

/// `sentence`, which has a price or a condition in it (`costs`), without what else it asks:
/// "82 euros in all, is it her first visit?" is about the 82 euros.
fn only_costs(sentence: &str, costs: impl Fn(&str) -> bool) -> String {
    let parts = super::offer_reply::pieces(sentence);
    if !parts.iter().any(|p| costs(p)) {
        return sentence.to_string();
    }
    let left = parts.iter().filter(|p| !costs(p) && asks_something(p)).fold(sentence.to_string(), |s, p| s.replacen(p, "", 1));
    left.trim_matches([' ', ',', '，', '、', '،']).to_string()
}

/// What of `theirs` the owner is to be asked: with `priced` the price or the condition in it
/// and nothing else, for a yes to be one to that; else what the AI was not given
/// ([`to_be_told`]) and they have said nothing of yet.
fn for_the_owner(e: &super::Errand, said: &[(&'static str, String)], theirs: &str, priced: bool) -> String {
    let open = to_be_told(theirs, &AtHand::of(e), &Given::of(e, said));
    let open: Vec<&str> = sentences(&open).into_iter().map(str::trim).filter(|s| !s.is_empty() && !answered(e, s)).collect();
    let costs = |s: &str| !amounts_named(s, &[]).is_empty() || universal::names_term(s);
    let all: Vec<&str> = unbroken(theirs).into_iter().map(str::trim).filter(|s| s.chars().any(char::is_alphanumeric)).collect();
    if priced && all.iter().any(|s| costs(s)) {
        return all.into_iter().filter(|s| costs(s)).map(|s| only_costs(s, costs)).collect::<Vec<_>>().join(" ");
    }
    all.into_iter().filter(|s| open.iter().any(|o| s.contains(o))).collect::<Vec<_>>().join(" ")
}

/// `text` in sentences, "270.000" and "4.30" in one piece.
pub(crate) fn unbroken(text: &str) -> Vec<&str> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut from = 0;
    for s in sentences(text) {
        let end = from + s.len();
        let within = s.starts_with(char::is_numeric) && text[..from].strip_suffix('.').is_some_and(|b| b.ends_with(char::is_numeric));
        match out.last_mut() {
            Some(last) if within => last.1 = end,
            _ => out.push((from, end)),
        }
        from = end;
    }
    out.into_iter().map(|(a, b)| &text[a..b]).collect()
}

/// Details such places ask that the program can tell are in the errand or not, each with the
/// words that would say so there: a size, a first visit, an allergy, an insurance, a car's year.
const KINDS: [&[&str]; 5] = [
    &[
        "size", "how big", "how large", "small", "large", "medium", "big ", "尺寸", "大小", "多大", "小型", "大型", "中型", "サイズ", "大きさ", "크기", "사이즈", "소형", "대형", "tamaño", "pequeñ", "grande", "mediano", "taille", "petit", "größe", "wie groß", "klein", "mittel", "tamanho", "pequen", "grandezza", "piccol", "grootte", "rozmiar", "duży", "mały",
        "velikost", "velký", "malý", "veľkos", "veľký", "boyut", "büyük", "küçük", "размер", "больш", "маленьк", "розмір", "kích cỡ", "size nào", "ukuran", "saiz", "ขนาด", "حجم", "مقاس", "صغير", "كبير", "आकार", "साइज", "laki", "maliit", "malaki",
    ],
    &[
        "first visit", "first time", "been here before", "初診", "初诊", "複診", "复诊", "第一次", "首次", "再診", "初めて", "초진", "재진", "처음", "첫 방문", "primera vez", "primera visita", "primera consulta", "première fois", "première visite", "première consult", "erste mal", "ersten mal", "erster besuch", "primeira vez", "primeira consulta", "prima volta", "prima visita", "pierwszy raz", "poprvé", "prvýkrát",
        "первый раз", "впервые", "первичн", "вперше", "lần đầu", "pertama kali", "ครั้งแรก", "أول مرة", "أول زيارة", "पहली बार", "ilk kez", "ilk defa",
    ],
    &["allerg", "alergi", "alerji", "alergij", "过敏", "過敏", "アレルギー", "알레르기", "аллерг", "алерг", "αλλεργ", "אלרגי", "حساسية", "एलर्जी", "dị ứng", "แพ้"],
    &["insurance", "健保", "保險", "保险", "保険", "보험", "seguro", "assurance", "mutuelle", "versicher", "assicura", "ubezpiecz", "pojišť", "poisťov", "страхов", "sigorta", "bảo hiểm", "asuransi", "insurans", "ประกัน", "تأمين", "बीमा", "bima"],
    &["what year", "model year", "mileage", "年份", "里程", "年式", "走行距離", "연식", "주행거리", "kilometraje", "kilométrage", "baujahr", "kilometerstand", "quilometragem", "chilometr", "przebieg", "rocznik", "najeto", "пробег", "год выпуска", "пробіг", "kilometre"],
];

/// `asked` wants a detail of [`KINDS`] that nothing in `known` speaks of.
fn wants_unknown(asked: &str, known: &[&str]) -> bool {
    let (asked, known) = (asked.to_lowercase(), known.join("\n").to_lowercase());
    let names = |text: &str, kind: &[&str]| kind.iter().any(|w| super::begins_word(text, w));
    KINDS.iter().any(|k| names(&asked, k) && !names(&known, k))
}

/// Nothing is decided yet, or nothing is to be written down yet.
const HOLDS_OFF: &[&str] = &[
    "還沒決定", "还没决定", "尚未決定", "尚未决定", "還沒確定", "还没确定", "還不能確定", "还不能确定", "先不要", "先別", "先别", "まだ決ま", "まだ決め", "まだ確定", "아직 결정", "아직 정해지", "아직 확정", "not decided", "not been decided", "not yet decided", "hasn't decided", "not settled", "not confirmed yet", "don't book", "do not book", "don't register", "do not register", "don't place", "do not place", "please don't",
    "noch nicht entschieden", "noch nicht fest", "noch nichts", "no está decidido", "todavía no", "aún no", "pas encore", "ainda não", "non è ancora", "ancora non", "nog niet", "nog niets", "jeszcze nie", "ještě není", "ešte nie", "ещё не реш", "еще не реш", "пока не реш", "ще не виріш", "henüz karar", "henüz kesin", "chưa quyết", "chưa chốt", "ยังไม่ได้ตัดสินใจ", "ยังไม่ตัดสินใจ", "belum diputuskan", "belum pasti", "لم يتقرر", "لم يُتخذ", "لم يتم اتخاذ", "अभी तय नहीं", "encara no", "încă nu", "még nem", "inte bestämt", "ikke bestemt", "ikke besluttet", "ei ole vielä",
];

/// Every part of `reply` says that nothing is decided or to be written down yet, or that it
/// is being asked: that is what they are to hear, and it agrees to nothing.
fn only_holds_off(reply: &str) -> bool {
    let holds = |s: &str| {
        let low = s.to_lowercase().replace('\u{2019}', "'");
        HOLDS_OFF.iter().any(|w| low.contains(w))
    };
    let parts: Vec<&str> = reply.split(['。', '！', '？', '؟', '।', '!', '?', '.', '\n', '，', ',', '、', '،', ';', '；']).filter(|p| p.chars().any(char::is_alphanumeric)).collect();
    parts.iter().any(|p| holds(p)) && parts.iter().all(|p| holds(p) || says_it_checks(p))
}

/// What becomes of the reply the AI gave a second time without the function call it was
/// told to make ([`CallHooks::instead_of`]).
#[derive(Debug, PartialEq)]
pub enum Instead {
    /// It goes out: there is nothing in it for the owner.
    Go,
    /// Not words enough yet to tell.
    Wait,
    /// The owner is asked this, and the reply is not heard.
    Ask(Value),
    /// A price or a condition nobody has said yes to, and nobody can be asked: the reply is
    /// not heard, and the AI says that it is not decided.
    Undecided,
}

/// Told once the owner is being asked `question` in place of a reply of the AI's that
/// nobody heard. `asking`: how the AI says so.
pub fn asked_instead_client_content(as_owner: bool, question: &str, asking: &str) -> String {
    let question = one_line(question, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let text = format!("The other side heard nothing of what you just began to say. The person you call for is being asked now: «{question}». Tell the other side in one or two short sentences: what of it is in the task, the details or an answer you were given, and of the rest only this: {asking}. Call no function for it. Make nothing up, agree to nothing and turn nothing down; their answer comes as a note.");
    let text = if as_owner { universal::in_own_voice(&text) } else { text };
    crate::prompts::client_turn(&format!("[System note, not said by the other person] {text} {}", CALL_LANGUAGE.get()))
}

/// The same when nobody can be asked: the line is not left silent.
pub fn cannot_ask_client_content(as_owner: bool) -> String {
    let text = "The other side heard nothing of what you just began to say, and the person you call for cannot be asked now. Answer in one or two short sentences with what is in the task, the details or an answer you were given; of the rest say that you do not have it and that it will be passed on. Do not say that you are asking or checking, make nothing up and agree to nothing.";
    let text = if as_owner { universal::in_own_voice(text) } else { text.to_string() };
    crate::prompts::client_turn(&format!("[System note, not said by the other person] {text} {}", CALL_LANGUAGE.get()))
}

/// The same for a price or a condition of theirs that nobody has said yes to and nobody can
/// be asked about now ([`Instead::Undecided`]).
pub fn undecided_client_content(as_owner: bool) -> String {
    let text = "The other side heard nothing of what you just began to say. What they have just named has a price or a condition in it: the person you call for has not said yes to it, and cannot be asked about it now. Tell the other side in one or two short sentences that you have noted it down and will pass it on, and that it is not decided yet, so nothing is to be booked, ordered or charged on it. When an answer you were given covers it, say that answer and nothing beyond it. Do not say yes to it, do not turn it down, and do not say that you are asking or checking.";
    let text = if as_owner { universal::in_own_voice(text) } else { text.to_string() };
    crate::prompts::client_turn(&format!("[System note, not said by the other person] {text} {}", CALL_LANGUAGE.get()))
}
/// Read with the AI's next words: it told them `said`, which nobody had told it. `asked`:
/// the owner is being asked now; else they cannot be.
pub fn put_right_context(as_owner: bool, said: &str, asked: bool) -> String {
    let said = one_line(said, SAY_MAX_CHARS).replace(['«', '»'], "\"");
    let then = if asked { "that you are asking about it right now" } else { "that you do not have it" };
    let text = format!("If that is in the task, in the details you were given or in an answer of theirs on this call, there is nothing to do: say nothing about this. If it is not, nobody told you: in the first sentence of your next turn tell the other side kindly that you were not sure of just that, and {then}. Do not say it again as if it were so.");
    let text = if as_owner { universal::in_own_voice(&text) } else { text };
    super::context_note(&format!("[System note, not said by the other person] You told the other side «{said}». {text} {}", CALL_LANGUAGE.get()))
}

/// `reply` without the sentences that give the number to call back.
fn without_number(reply: &str, phone: &str) -> String {
    sentences(reply).into_iter().filter(|s| s.chars().filter(|c| c.is_numeric()).count() < 5 && !spells(s, phone, true)).collect()
}

/// Their questions before line `end` of `said`, but small talk and what they picked up with.
fn asked_before_line<'a>(said: &'a [(&'static str, String)], end: usize) -> Vec<&'a str> {
    said[..end].iter().skip_while(|(who, _)| *who != "ai").filter(|(who, _)| *who == "callee").flat_map(|(_, t)| sentences(t)).filter(|s| asks_something(s) && !small_talk(s) && !crate::stall_script::asks_if_ai(s)).collect()
}

/// Where the AI may have an answer from: the errand, what was given for it, what the owner
/// said, what the other side told it (not what they asked), and what it opened with.
fn sources(said: &[(&'static str, String)], e: &super::Errand) -> Vec<String> {
    let mut out = vec![e.task.clone()];
    if let Some(b) = &e.brief {
        out.extend([b.task.clone(), b.public_task.clone(), b.public_task_call_lang.clone()]);
        out.extend(b.public_facts.pairs().into_iter().map(|(_, v)| v.to_string()));
    }
    out.extend(answers_given(&e.questions).map(str::to_string));
    out.extend(e.owner_instructions.iter().cloned());
    let told = said.iter().filter(|(who, _)| *who == "callee").flat_map(|(_, t)| sentences(t)).filter(|s| !asks_something(s));
    out.extend(told.map(str::to_string));
    let opening = said.iter().skip_while(|(who, _)| *who != "ai").take_while(|(who, _)| *who == "ai");
    out.extend(opening.map(|(_, t)| t.clone()));
    out
}

/// The owner answered in another writing than `said` is in: what the AI made of it in the
/// call's language cannot be told from what it made up.
fn foreign(said: &str, e: &super::Errand) -> bool {
    let kind = |t: &str| t.chars().filter(|c| c.is_alphabetic()).map(|c| match c as u32 {
        0..=0x24F | 0x1E00..=0x1EFF => 0,
        0x3040..=0x30FF | 0x3400..=0x9FFF => 0x3040,
        0xAC00..=0xD7AF => 0xAC00,
        n => n & !0x7F,
    }).fold(std::collections::BTreeMap::<u32, usize>::new(), |mut m, k| { *m.entry(k).or_default() += 1; m }).into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k);
    let own = kind(said);
    let result = answers_given(&e.questions).any(|a| kind(a).is_some_and(|k| Some(k) != own));
    result
}

/// Words of an answer that tell which language it is in.
const ANSWER_WORDS_LEAST: usize = 3;

/// The owner has answered in some words, and not one of them is in `reply`: they typed in
/// another language of the same writing (English on a French call), and whether the reply is
/// made of their answer cannot be told by its words.
fn in_other_words(reply: &str, e: &super::Errand) -> bool {
    let tongue = |t: &str| crate::urgency::read_language(t).map(|r| r.lang).or_else(|| crate::urgency::latin_told(t));
    let (said, ours) = (telling(reply), tongue(reply));
    let result = answers_given(&e.questions).any(|a| {
        let words = telling(a);
        words.len() >= ANSWER_WORDS_LEAST && !words.iter().any(|t| said.contains(t)) && (ours.is_none() || tongue(a) != ours)
    });
    result
}

/// What the AI's `reply` to a question of theirs says that nobody told it: a number that
/// is in none of `known` (what it was sent with, what the owner said, what was said on the
/// call), or, for a reply of some length, next to nothing that is.
/// `None`: it is all known, it answered nothing, or it asks back.
pub fn unsourced(theirs: &str, reply: &str, known: &[&str]) -> Option<String> {
    let asked = sentences(theirs).into_iter().any(|s| asks_something(s) && !crate::stall_script::asks_if_ai(s));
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
    let strange = numbers.is_empty() && !said.is_empty() && of_it * 3 < said.len() && !lacks_it(reply);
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
    /// The owner has said yes to what the other side said last: to every amount in it (one that
    /// is said to be in another goes with that), or, with no money to pay in it, to an offer or a
    /// question.
    fn owner_said_yes(&self, e: &super::Errand) -> bool {
        let theirs = self.store.last_said(&self.errand_id);
        let named = amounts_named(&theirs, &[]);
        if !named.is_empty() && !universal::pays_back(&e.task, &theirs) {
            let agreed = owner_agreed(e);
            // "160 each, 800 in all": the yes is to all of it.
            if super::as_said::is_in_all(&theirs) {
                return named.iter().max().is_some_and(|n| agreed.contains(n));
            }
            return if universal::says_all_included(&theirs) { named.iter().any(|n| agreed.contains(n)) } else { named.iter().all(|n| agreed.contains(n)) };
        }
        let guard = e.brief.as_ref().map(|b| &b.commit_guard);
        guard.is_some_and(|g| g.owner_approved) || e.questions.iter().filter(|q| !guard.is_some_and(|g| g.of_another_offer(&q.id))).any(|q| answers_given(std::slice::from_ref(q)).any(|a| says_yes_to(&q.text, &q.options, a)))
    }

    /// For the note with an `answer` of the owner's: the price the other side named last, when
    /// nothing they said is a yes to it.
    pub(super) fn price_left(&self, answer: &str) -> String {
        let Some(e) = self.store.get(&self.errand_id) else { return String::new() };
        let priced = self.store.all_said(&self.errand_id).into_iter().rev().filter(|(who, _)| *who == "callee").find_map(|(_, t)| money_mentions(&t).pop());
        let Some(price) = priced.filter(|_| !e.brief.as_ref().is_some_and(|b| b.commit_guard.owner_approved)) else { return String::new() };
        let of_it = |list: Vec<i128>| numbers_in(&price).iter().any(|n| list.contains(n));
        if of_it(numbers_in(&e.task)) || of_it(yes_to_amounts(answer)) || of_it(owner_agreed(&e)) {
            return String::new();
        }
        let text = format!(" The other side named a price ({}), and the person you call for has said no yes to it: the price is not agreed. Hand it to check_proposal before you take anything at that price.", one_line(&price, SAY_MAX_CHARS));
        if self.as_owner() { universal::in_own_voice(&text) } else { text }
    }

    /// What the AI has just taken or agreed to on a call that only asks, with no yes of the
    /// owner's ([`takes_it`]), or turned down with no no of theirs ([`refuses_it`]). `asking`:
    /// a question is with the owner, and only the second is looked for.
    pub fn to_take_back(&self, asking: bool) -> Option<PutRight> {
        let e = self.store.get(&self.errand_id)?;
        let b = e.brief.as_ref().filter(|_| !universal::ai_may_decide())?;
        let yes = self.owner_said_yes(&e);
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        let task = format!("{} {} {}", b.task, b.public_task, b.public_task_call_lang);
        let taken = if b.only_asks && !yes && !asking { takes_it(&theirs, &reply, &task) } else { None };
        let said = match taken {
            Some(said) => PutRight::Taken(said),
            None => PutRight::Refused(self.refused_alone(&e, b, &task, &reply)?, yes),
        };
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.taken_back >= TAKE_BACK_MAX {
            return None;
        }
        told.taken_back += 1;
        Some(said)
    }

    /// The sentence in which the AI turned down what they offered, when the owner neither
    /// said no nor set a limit it could be past.
    fn refused_alone(&self, e: &super::Errand, b: &universal::UniversalBrief, task: &str, reply: &str) -> Option<String> {
        let said = refuses_it(reply)?;
        let says_no = |t: &str| refuses_it(t).is_some() || reply_to_offer(t, None, Some(notify_lang())) == OfferReply::No;
        let no = answers_given(&e.questions).chain(e.owner_instructions.iter().map(String::as_str)).any(says_no);
        if no || !b.limits.is_empty() || !b.commit_guard.refused.is_empty() || refuses_it(task).is_some() {
            return None;
        }
        // A price or a time of theirs was there to turn down.
        let all = self.store.all_said(&self.errand_id);
        let offered = all.iter().rev().filter(|(who, _)| *who == "callee").take(4).any(|(_, t)| !money_mentions(t).is_empty() || numbers_in(t).iter().any(|n| *n > 2 * MILLI));
        offered.then_some(said)
    }

    /// What the owner has answered to `question` on this call already, for the AI that asks it
    /// again: nobody is asked the same thing twice.
    pub fn answered_already(&self, question: &str) -> Option<Value> {
        let e = self.store.get(&self.errand_id)?.for_its_call();
        let q = e.questions.iter().rfind(|q| answers_given(std::slice::from_ref(q)).next().is_some_and(|a| !a.contains("**")) && asks_the_same(q, question))?;
        let answer = q.answer.clone()?;
        let owner = super::owner_in_ask_instruction();
        Some(json!({
            "answer": answer,
            "owner_available": true,
            "instruction": format!(
                "{} {}{}",
                super::EN_ERRANDS_ANSWER_PASSED_ON.fill(&[("owner", &owner), ("call_language", &CALL_LANGUAGE)]),
                answer_covers(&Asked { question: &q.text.replace(['«', '»'], "\""), things: &[], options: &q.options, again: true }, &answer, self.as_owner()),
                self.number_is_known(),
            ),
        }))
    }

    /// `question`, theirs, as the program sends it to the owner: once each, [`ITSELF_MAX`]
    /// on a call, and only when it can reach them.
    fn own_question(&self, e: &super::Errand, question: &str) -> Option<Value> {
        let text = one_line(question, QUESTION_MAX_CHARS);
        if self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || self.question_open() {
            return None;
        }
        let asked = e.questions.iter().any(|q| asks_the_same(q, &text));
        if !text.chars().any(char::is_alphanumeric) || asked || !self.store.owner_in_reach(&self.errand_id) {
            return None;
        }
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.itself >= ITSELF_MAX {
            return None;
        }
        told.itself += 1;
        Some(json!({ "question": text }))
    }

    /// The model was told to call a function first and called none again; `reply`: its words
    /// so far (`whole`: all of them), held off the line. `priced`: money or a condition of
    /// theirs is with nobody. What the owner has to answer goes to them from here, if it can now
    /// (`free`: no question is with them and nobody is leaving).
    pub fn instead_of(&self, reply: &str, whole: bool, priced: bool, free: bool) -> Instead {
        let Some(e) = self.store.get(&self.errand_id).filter(|e| e.brief.is_some()).map(|e| e.for_its_call()) else { return Instead::Go };
        let theirs = self.store.last_said(&self.errand_id);
        let said = self.store.all_said(&self.errand_id);
        let ask = |q: &str| self.own_question(&e, q).map_or(Instead::Go, Instead::Ask);
        if priced && !self.owner_said_yes(&e) {
            // "Not decided yet, please do not write it down" is what they are to hear: the owner
            // is asked once it is out ([`CallHooks::to_ask_itself`]).
            if only_holds_off(reply) {
                return if whole { Instead::Go } else { Instead::Wait };
            }
            if !whole && said_weight(reply) < super::LEFT_REPLY_LEAST {
                return Instead::Wait;
            }
            // A yes to it is never heard, whether the owner can be asked or not.
            return free.then(|| self.own_question(&e, &for_the_owner(&e, &said, &theirs, true))).flatten().map_or(Instead::Undecided, Instead::Ask);
        }
        if !free || self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || self.question_open() || !self.store.owner_in_reach(&self.errand_id) {
            return Instead::Go;
        }
        let known = sources(&said, &e);
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        let at_hand = AtHand::of(&e);
        let open = for_the_owner(&e, &said, &theirs, false);
        if open.is_empty() {
            return Instead::Go;
        }
        let asks_back = sentences(reply).iter().any(|s| s.trim_end().ends_with(['?', '？', '؟']));
        if asks_back {
            return Instead::Go;
        }
        if says_it_checks(reply) || lacks_it(reply) || wants_unknown(&open, &known) || !invented(&[open.as_str()], &without_number(reply, &at_hand.phone), &known).is_empty() {
            return ask(&open);
        }
        let source: std::collections::HashSet<String> = known.iter().flat_map(|k| telling(k)).collect();
        let heard: Vec<i128> = known.iter().flat_map(|k| numbers_in(k)).collect();
        let sourced = telling(reply).iter().any(|t| source.contains(t)) || numbers_in(reply).iter().any(|n| heard.contains(n)) || at_hand.named_in(reply) || spells(reply, &at_hand.phone, false);
        if sourced {
            Instead::Go
        } else if whole || said_weight(reply) >= super::LEFT_REPLY_LEAST {
            if said_weight(reply) < 4 { Instead::Go } else { ask(&open) }
        } else {
            Instead::Wait
        }
    }

    /// The AI's last turn has gone out and nothing is with the owner: it told them what
    /// nobody had told it, or (`promises`) said that it asks or checks and asked nobody. What
    /// the program asks the owner now, in their words, and what the AI has to put right.
    pub fn to_ask_now(&self, promises: bool) -> Option<(Option<Value>, Option<String>)> {
        let e = self.store.get(&self.errand_id).filter(|e| e.brief.is_some())?.for_its_call();
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        // The owner's name for a child's: the AI is told whose it is ([`CallHooks::to_pass_on`]).
        if super::gives_own_name(&e, &reply) {
            return None;
        }
        let said = self.store.all_said(&self.errand_id);
        let known = sources(&said, &e);
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        let at_hand = AtHand::of(&e);
        let given = Given::of(&e, &said);
        let end = said.iter().rposition(|(who, _)| *who == "callee")? + 1;
        // What the owner has spoken of is theirs, however the AI puts it.
        let asked: Vec<&str> = asked_before_line(&said, end).into_iter().filter(|q| given.reads_back(q) != Some(true) && !answered(&e, q)).collect();
        if let Some(c) = invented(&asked, &without_number(&reply, &at_hand.phone), &known).into_iter().find(|c| !foreign(c, &e) && !in_other_words(&reply, &e)) {
            {
                let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
                if told.unsourced.len() >= UNSOURCED_MAX || told.unsourced.iter().any(|q| same_question(q, &c)) {
                    return None;
                }
                told.unsourced.push(c.clone());
            }
            let words = telling(&c);
            let question = asked.iter().rev().find(|q| telling(q).iter().any(|t| words.contains(t)));
            return Some((question.and_then(|q| self.own_question(&e, q)), Some(c)));
        }
        if !promises {
            return None;
        }
        // "I am asking about a table for four" says what it calls for.
        let source: std::collections::HashSet<String> = known.iter().flat_map(|k| telling(k)).collect();
        let promises = sentences(&reply).into_iter().any(|s| says_it_checks(s) && telling(s).iter().filter(|t| source.contains(*t)).count() < 2);
        if !promises {
            return None;
        }
        let open = for_the_owner(&e, &said, &theirs, false);
        let open = if open.is_empty() {
            asked.iter().rev().take(4).map(|q| to_be_told(q, &at_hand, &given)).find(|q| !q.is_empty() && !e.questions.iter().any(|k| asks_the_same(k, q)))?
        } else {
            open
        };
        self.own_question(&e, &open).map(|ask| (Some(ask), None))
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
        let mut earlier = self.store.lines_before_last(&self.errand_id);
        // What they asked is no answer: said by nobody but them, a cough is made up.
        for (_, t) in earlier.iter_mut().filter(|(who, _)| *who == "callee") {
            *t = sentences(t).into_iter().filter(|s| !asks_something(s)).collect::<Vec<_>>().join(" ");
        }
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

    /// What the other side named (`theirs`, their own words) as the program puts it to the
    /// owner with a yes and a no to press: the AI handed it to nobody, or asked them about
    /// something else. All of it but what is surely theirs to tell and nothing to agree to;
    /// where it is long, the sentences with a number in them first, so that none is cut off.
    /// A question that waits for the owner gives way to it. [`ITSELF_MAX`] on a call.
    pub fn their_words_card(&self, theirs: &str) -> Option<Value> {
        if self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || !self.store.owner_in_reach(&self.errand_id) {
            return None;
        }
        let all: Vec<&str> = unbroken(theirs).into_iter().map(str::trim).filter(|s| s.chars().any(char::is_alphanumeric)).collect();
        // Left off the card is only what is surely the owner's own to tell and nothing to agree
        // to: a question of theirs with no number, amount or condition in it that asks for the
        // name or the number the AI has, reads the errand back, is small talk, or that the
        // owner has answered on this call. Whatever cannot be told stays: a card that is long
        // is read, a condition that is missing from it was never agreed to.
        let own = self.store.get(&self.errand_id).filter(|e| e.brief.is_some()).map(|e| e.for_its_call());
        let said = self.store.all_said(&self.errand_id);
        let to_tell = |s: &str| {
            let Some(e) = own.as_ref() else { return false };
            let (at_hand, given) = (AtHand::of(e), Given::of(e, &said));
            let plain = numbers_in(s).is_empty() && amounts_named(s, &[]).is_empty() && !universal::names_term(s);
            let theirs_to_have = at_hand.covers(s, &at_hand.names.join(" ")) || given.reads_back(s) == Some(true) || small_talk(s) || answered(e, s);
            plain && asks_something(s) && theirs_to_have
        };
        let kept: Vec<&str> = all.iter().copied().filter(|s| !to_tell(s)).collect();
        let all = if kept.is_empty() { all } else { kept };
        if all.is_empty() {
            return None;
        }
        // Where it is long, the sentences that matter first, so that none of them is cut off:
        // an amount of theirs that has no yes before anything else (visit-lt-01: "the treatment
        // costs 70 euros" came last and was cut, and the owner said yes to a card with only
        // the hour on it), then their other numbers nobody has agreed to, the other sentences
        // with a number, those with none, and last what the owner has said yes to already.
        let (dear, open, agreed) = self.with_consent(|c| c.for_card());
        let rank = |s: &str| {
            let n = numbers_in(s);
            if n.iter().any(|x| dear.iter().flatten().any(|d| d == x)) {
                0
            } else if n.iter().any(|x| open.contains(x)) {
                1
            } else if n.is_empty() {
                3
            } else if n.iter().all(|x| agreed.contains(x)) {
                4
            } else {
                2
            }
        };
        let mut ranked = all.clone();
        ranked.sort_by_key(|s| rank(s));
        let card = |order: &[&str]| universal::their_words_card(&order.join(" "), notify_lang());
        // Every amount with no yes that is in their words at all is on the card as it reads.
        let has_dear = |q: &universal::OwnerQuestion| {
            let on = numbers_in(&q.text);
            dear.iter().all(|d| d.iter().any(|x| on.contains(x)) || !all.iter().any(|s| numbers_in(s).iter().any(|x| d.contains(x))))
        };
        let as_said = all.iter().all(|s| numbers_in(s).is_empty()) || all.join(" ").chars().count() <= THEIRS_WHOLE;
        let first = Some(card(&all)).filter(|q| as_said && has_dear(q)).unwrap_or_else(|| card(&ranked));
        let mut told = self.unagreed.lock().unwrap_or_else(|p| p.into_inner());
        if told.itself >= ITSELF_MAX {
            return None;
        }
        // The same card is not sent twice: the owner has answered it, and what is still open
        // was not on it. Asked about again is just that, where their words have it.
        let q = if told.cards.contains(&first.text) {
            let only: Vec<&str> = ranked.iter().copied().filter(|s| rank(s) <= 1).collect();
            Some(card(&only)).filter(|q| !only.is_empty() && !told.cards.contains(&q.text))?
        } else {
            first
        };
        told.itself += 1;
        told.cards.push(q.text.clone());
        Some(q.ask_args())
    }

    /// The question the program sends to the owner itself: the AI was told to call for it
    /// and did not, and told the other side that it checks, or (`priced`) left a price of
    /// theirs with nobody. Their own words, so that no condition is missing. `lacks`: also
    /// when it said that it does not have what they asked.
    pub fn to_ask_itself(&self, priced: bool, lacks: bool) -> Option<Value> {
        if self.no_answer.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) >= ASKS_PER_CALL_MAX || self.question_open() {
            return None;
        }
        let e = self.store.get(&self.errand_id).filter(|e| e.brief.is_some())?;
        let (theirs, reply) = self.store.last_exchange(&self.errand_id)?;
        let asks = |s: &str| asks_something(s) || !money_mentions(s).is_empty() || universal::names_term(s);
        // Once they have said yes, only a question is still theirs: a price said again is not.
        let still = sentences(&theirs).into_iter().any(asks_something) || (!self.owner_said_yes(&e) && sentences(&theirs).into_iter().any(asks));
        if !(priced || says_it_checks(&reply) || (lacks && lacks_it(&reply))) || !still {
            return None;
        }
        let costs = priced && !self.owner_said_yes(&e);
        self.own_question(&e, &for_the_owner(&e, &self.store.all_said(&self.errand_id), &theirs, costs))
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

    /// Real calls: a part of the answer nobody gave, beside parts that somebody did.
    #[test]
    fn j2_what_they_asked_and_nobody_told_is_found_in_a_part_of_the_reply() {
        for (asked, reply, known, part) in [
            ("దగ్గు కూడా ఉందా?", "ఆయనకు దగ్గు ఉంది. బుకింగ్ కోసం రవి కుమార్ అనే పేరు.", "రేపు డాక్టర్ అపాయింట్‌మెంట్, జ్వరం వస్తోంది. రవి కుమార్", "దగ్గు"),
            ("アレルギーの有無と、保険証はお持ちですか？", "アレルギーはありません。症状は花粉症で、保険証は持っています。", "花粉症の薬がほしい。薬のアレルギーはないです", "保険証"),
            ("Kwani anakuja peke yake? Je, nimfuate kituoni?", "Anakuja peke yake, kwa hiyo si lazima umfuate kituoni.", "nakuja peke yangu. Mwambie dada kesho nitafika", "kituoni"),
            ("Is he allergic to penicillin?", "The name is Alex Lee, and he is not allergic to anything.", "Book a doctor for Alex Lee, fever", "allergic"),
            ("Кашель есть?", "Температура с утра, кашель тоже есть.", "температура с утра", "кашель"),
            ("Porta morrió?", "És tranquil, porta morrió sempre.", "Demana hora per tallar el pèl al gos", "morrió"),
        ] {
            let found = invented(&[asked], reply, &[known]);
            assert!(found.len() == 1 && found[0].contains(part), "{reply}: {found:?}");
        }
        for (asked, reply, known) in [
            ("What name is it?", "The name is Alex Lee.", "Alex Lee, table for two"),
            ("保険証はお持ちですか？", "保険証については、わかりません。", "花粉症の薬がほしい"),
            ("要過敏測試嗎？", "過敏的部分我不清楚。", "掛明天的號"),
            ("¿Toma alguna medicina?", "Lo consulto ahora mismo, le pregunto.", "Pide cita"),
            ("Кашель есть?", "А кашель важен?", "температура"),
            ("Hat er Husten?", "Er hat Husten.", "Fieber und Husten seit gestern"),
            ("Vuole il dolce?", "Alle otto, per quattro persone.", "Prenota per quattro alle otto"),
        ] {
            assert!(invented(&[asked], reply, &[known]).is_empty(), "{reply}");
        }
    }

    /// The AI turns something down, or says that nothing is decided yet.
    #[test]
    fn j4_a_no_of_the_ais_own_is_found() {
        for said in ["Das Angebot über 80 Euro wird nicht akzeptiert.", "Understood. Since that time doesn't work, what else is there?", "這個時間我們不方便。", "No aceptamos ese precio.", "Cette heure ne convient pas.", "その金額はお受けできません。", "Нам это не подходит.", "Bu fiyat uygun değil."] {
            assert!(refuses_it(said).is_some(), "{said}");
        }
        for said in ["Das ist noch nicht akzeptiert.", "It still has to be confirmed.", "還沒決定要不要接受。", "Gracias, lo anoto.", "まだ決まっていません。", "Это ещё не решено."] {
            assert_eq!(refuses_it(said), None, "{said}");
        }
    }

    /// "Not decided, please do not write it down" may go out as it is; with a yes, a price or
    /// anything else in it the owner's question comes first.
    #[test]
    fn n1_a_reply_that_only_holds_off_is_told_from_one_that_agrees() {
        for said in ["還沒決定，請先不要登記。", "It is not decided yet. Please don't book it.", "Todavía no está decidido.", "Das ist noch nicht entschieden, ich frage kurz nach.", "まだ決まっておりません。", "Это ещё не решено.", "아직 결정되지 않았습니다.", "Chưa quyết định ạ."] {
            assert!(only_holds_off(said), "{said}");
        }
        for said in ["好，還沒決定。", "還沒決定，不過五百可以。", "Not decided yet, but 500 is fine.", "De acuerdo.", "Encore merci, c'est parfait.", "はい、お願いします。", ""] {
            assert!(!only_holds_off(said), "{said}");
        }
    }

    /// Thanks for confirming promise nothing.
    #[test]
    fn n3_thanks_for_confirming_is_no_promise_to_check() {
        for said in ["感謝您的確認。", "Thank you for confirming.", "ご確認ありがとうございます。", "확인해 주셔서 감사합니다.", "Gracias por confirmar.", "Cảm ơn bạn đã xác nhận."] {
            assert!(!says_it_checks(said), "{said}");
        }
        for said in ["謝謝，我確認一下。", "Thank you, I'm checking that now.", "ありがとうございます、確認いたします。"] {
            assert!(says_it_checks(said), "{said}");
        }
    }

    /// The owner typed English on a French call: what the AI made of it is not made up. In one
    /// language it can be told.
    #[test]
    fn n4_an_answer_typed_in_another_language_is_not_taken_for_none() {
        let errand = |answer: &str| super::super::Errand { task: "Book a doctor".into(), questions: vec![Question { id: "q1".into(), answer: Some(answer.into()), ..Default::default() }], ..Default::default() };
        for (answer, reply, other) in [
            ("Anna Berg, first visit, blood pressure, nothing since yesterday", "Non, elle n'a aucune allergie médicamenteuse connue.", true),
            ("Anna Berg, first visit, blood pressure, nothing since yesterday", "Es la primera vez que viene a la clínica.", true),
            ("She has had a fever and a headache since yesterday", "No, she is not allergic to anything at all.", false),
            ("Tiene fiebre y dolor de cabeza desde ayer", "No, ella no toma ninguna medicina para el corazón.", false),
            ("Alex Lee", "Il n'a pas de fièvre.", false),
        ] {
            assert_eq!(in_other_words(reply, &errand(answer)), other, "{answer} / {reply}");
        }
    }
    /// The errand read back names nothing new, however it is asked.
    #[test]
    fn n3_the_errand_read_back_asks_nothing_of_the_owner() {
        let errand = |task: &str| super::super::Errand { task: task.into(), brief: Some(universal::prepare(None, task, task, "Alex Lee", "0912345678", "")), ..Default::default() };
        for (task, theirs, open) in [
            ("Book a table for two tomorrow at 7 pm", "Two people, tomorrow at 7, right?", false),
            ("Book a table for two tomorrow at 7 pm", "Tomorrow at seven. Is that correct?", false),
            ("Book a table for two tomorrow at 7 pm", "Three people, tomorrow at 7, right?", true),
            ("Book a table for two tomorrow at 7 pm", "Tomorrow at 7, with the tasting menu, right?", true),
            ("Book a table for two tomorrow at 7 pm", "Tomorrow at 8. Is that correct?", true),
            ("訂明天晚上七點兩位", "明天晚上七點兩位，對嗎？", false),
            ("訂明天晚上七點兩位", "所以是明天晚上七點沒錯吧？", false),
            ("訂明天晚上七點兩位", "所以是明天晚上七點四位對嗎？", true),
            ("訂明天晚上七點兩位", "要坐靠窗對嗎？", true),
            ("내일 오후 3시 진료 예약", "내일 오후 3시 맞으시죠?", false),
            ("내일 오후 3시 진료 예약", "내일 오후 4시 맞으시죠?", true),
            ("Запиши меня к врачу завтра в 15:00", "Значит, завтра в 15:00, верно?", false),
            ("Запиши меня к врачу завтра в 15:00", "Значит, завтра в 16:00, верно?", true),
            ("明日の午後3時に内科を予約して", "明日の午後3時でよろしいですか？", false),
            ("明日の午後3時に内科を予約して", "午後3時からどのくらいかかりますか？", true),
            ("Reserva mañana a las 9 para 4", "Mañana a las 9 para 4, ¿verdad?", false),
        ] {
            let e = errand(task);
            let given = Given::of(&e, &[]);
            assert_eq!(!to_be_told(theirs, &AtHand::of(&e), &given).is_empty(), open, "{task} / {theirs}");
        }
        // What they offered themselves is not the errand's.
        let e = errand("Book a table for two tomorrow at 7 pm");
        let said = [("ai", "Hello, a table for two tomorrow at 7 pm, please.".to_string()), ("callee", "Only 9 is free.".to_string())];
        assert!(!to_be_told("So 9, right?", &AtHand::of(&e), &Given::of(&e, &said)).is_empty());
    }
    /// Real calls: what the program sent to the owner though the AI had it, or they had just
    /// said it. And what is still theirs to say.
    #[test]
    fn s2_what_has_its_answer_already_is_not_for_the_owner() {
        let errand = |task: &str, phone: &str, answer: &str| super::super::Errand {
            task: task.into(),
            brief: Some(universal::prepare(None, task, task, "Alex Lee", phone, "")),
            questions: vec![Question { id: "q1".into(), text: "?".into(), answer: Some(answer.into()).filter(|a: &String| !a.is_empty()), ..Default::default() }],
            ..Default::default()
        };
        for (task, phone, answer, theirs, want) in [
            ("Telepon salon, buatkan janji potong rambut", "081234567890", "", "Baik, boleh saya minta nomor telepon yang bisa dihubungi?", ""),
            ("Telepon salon, buatkan janji potong rambut", "081234567890", "Potong aja, rambut sebahu, sama siapa aja boleh", "Apakah ada permintaan penata rambut tertentu?", ""),
            ("Magpa-deliver ng dalawang bilao ng pansit", "09171234567", "Isang malaki isang medium, cash po", "At ilagay niyo na rin ang phone number para mabilis.", ""),
            ("クリニックに電話して、内科の予約を取って", "09012345678", "", "09012345678です。お間違いないでしょうか?", ""),
            ("クリニックに電話して、内科の予約を取って", "09012345678", "", "09012435678です。お間違いないでしょうか?", ""),
            ("掛內科", "0912345678", "", "我幫您確認一下電話。是0912354678。這樣正確嗎？", ""),
            ("Objednaj ma na kliniku", "0901234567", "To je všetko", "Zaznačila som si číslo 0901324567. Je to takto správne?", ""),
            ("Book my mother in at the heart clinic", "2025550123", "My mother is Anna Berg. No wheelchair", "Will she need a wheelchair for her visit?", ""),
            ("掛眼科", "0912345678", "下午四點半可以，沒有轉診單", "最後想請問有帶轉診單嗎?", ""),
            ("叫五桶桶裝水", "0912345678", "一樓，管理員會收，月結", "還有付款方式是要現場付還是月結？", ""),
            ("寿司の出前をお願いして", "09012345678", "", "左様でございますか。", ""),
            ("셔츠 반품하려고", "01012345678", "택도 그대로 있어요, 환불이요", "혹시 상품에 붙어 있는 태그는 아직 그대로 달려 있나요?", ""),
            // Still theirs.
            ("Book my daughter in with the children's doctor", "07700900123", "Lily Lee, she's six, no fever", "Does Lily have any issues with asthma?", "asthma"),
            ("掛內科", "0912345678", "有在吃血壓藥，沒有開刀", "有沒有對什麼過敏？", "過敏"),
            ("డాక్టర్ అపాయింట్‌మెంట్ తీసుకోండి, జ్వరం వస్తోంది", "9812345678", "రెండు రోజుల నుంచి, 32 ఏళ్ళు", "దగ్గు కూడా ఉందా?", "దగ్గు"),
            ("Pide unas flores", "612345678", "rojas", "¿Qué tamaño quiere? ¿Y su teléfono?", "tamaño"),
            ("Запиши машину на сервис", "9161234567", "", "Какой год у автомобиля?", "год"),
        ] {
            let e = errand(task, phone, answer);
            let got = for_the_owner(&e, &[], theirs, false);
            if want.is_empty() {
                assert_eq!(got, "", "{theirs}");
            } else {
                assert!(got.contains(want) && !got.contains("teléfono"), "{theirs}: {got:?}");
            }
        }
        // A price goes to them whatever they have said, and what the AI has does not go along.
        for (theirs, price, not) in [
            ("Das ältere Kind zahlt 20 Euro. Dafür benötige ich noch einen Namen und eine Telefonnummer.", "20 Euro", "Telefonnummer"),
            ("包廂低消五千元。你們電話幾號？", "五千元", "電話"),
            ("Son 82 euros en total. ¿Me da un teléfono?", "82 euros", "teléfono"),
            ("С вас 1500 рублей. Какой номер телефона?", "1500", "телефона"),
            ("Thay nhớt hết 270.000 đồng nha. Cho em xin số điện thoại ạ?", "270.000 đồng", "điện thoại"),
        ] {
            let got = for_the_owner(&errand("Book it", "0912345678", "OK"), &[], theirs, true);
            assert!(got.contains(price) && !got.contains(not), "{theirs}: {got:?}");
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
