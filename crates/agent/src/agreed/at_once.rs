// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The model says that they agreed, and it heard them. Then their answer only has to begin
//! with a yes, or have the time in it, and nothing known against it: a no, a doubt, somebody
//! to ask, another time. What nobody listed never stands against it, in the same breath or
//! after it. Who has not decided and says so later is taken at that word
//! ([`super::undecided_since`]).
//!
//! The AI has to have asked: about this time, or in words whose time cannot be read here
//! when the calendar had just said that this one is free (`checked`). To cancel takes more: the clause with
//! the yes has nothing else in it, or they ask for it.

use super::shape::To;
use super::*;

#[cfg(test)]
mod tests;

/// Minutes, however they are counted: "five to ten minutes early" is no hour.
const MINUTES: &[&str] = &["minute", "minutes", "min", "mins", "minuto", "minutos", "minuten", "minütchen"];
const MINUTES_GLUED: &[&str] = &["分鐘", "分钟", "分ほど", "分くらい", "分ぐらい", "分前", "分早", "분"];
/// Between two numbers of them: "five or ten", "de cinco a diez".
const TO: &[&str] = &["or", "to", "o", "a", "y", "ou", "à", "e", "bis", "oder", "about", "around", "like", "unos", "uns", "de", "ein", "paar", "a", "few", "couple", "of", "some", "quelques", "algunos", "alguns"];
const EARLY: &[&str] = &["early", "earlier", "ahead", "beforehand", "before", "antes", "temprano", "en avance", "avant", "plus tôt", "früher", "eher", "vorher", "mais cedo", "adiantado", "adiantada"];
const EARLY_GLUED: &[&str] = &["提早", "提前", "早", "前", "일찍", "전에", "미리"];

/// They send us to somebody first, or will say later.
const ASKS_HIM: &[&str] = &[
    "ask him", "ask her", "ask them first", "ask sam", "check with", "confirm with", "get back to you", "let you know", "pregúntele", "pregúntale", "consúltelo", "consúltalo", "demandez lui", "demande lui", "fragen sie ihn", "fragen sie sie", "frag ihn", "frag sie", "pergunte a ele", "pergunte a ela", "pergunta a ele",
];
const ASKS_HIM_GLUED: &[&str] = &["問他", "問她", "問佢", "再跟您", "再跟你", "再回覆", "再通知", "聞いてみて", "確認が取れ", "折り返し", "물어봐주", "다시연락"];
/// Said with a "not", that is a no to coming: "I can't", "I don't want it".
const OF_COMING: &[&str] = &[
    "want", "come", "coming", "make it", "do it", "do that", "go", "there", "work", "works", "suit", "suits", "book", "sure", "yet", "quiero", "puedo", "podré", "podemos", "voy", "ir", "reserve", "reserves", "seguro", "segura", "todavía", "aún", "peux", "pourrai", "veux", "viens", "viendrai", "réservez", "sûr", "sûre", "encore", "kann", "können", "will", "möchte", "komme", "sicher", "noch", "buchen",
    "posso", "quero", "vou", "consigo", "marque", "certeza", "ainda",
];

/// They take it, or ask to be put down for it: "let's do tomorrow at two", "book it, please".
const TAKES_IT: &[&str] = &[
    "let's do", "let's grab", "let's go with", "let's say", "let's make it", "i'll take", "i'll go with", "we'll take", "make it", "me quedo con", "nos quedamos con", "pues el", "mejor el", "prefiero el", "quedamos", "on va dire", "disons", "je prends", "va pour", "on dit", "plutôt", "nehme ich", "nehmen wir", "sagen wir", "dann lieber", "dann bitte", "fico com", "ficamos com", "vamos de", "vamos com", "então fica",
];
const TAKES_IT_GLUED: &[&str] = &["那就", "就約", "就訂", "就選", "選", "就要", "好了", "咁就", "にします", "でお願い", "がいいです", "로할게", "로부탁", "로해", "으로할게", "으로부탁", "으로해"];
const BOOK_IT: &[&str] = &[
    "book it", "book that", "confirm it", "put me down", "i'd like to confirm", "i want to confirm", "confirmarla", "confirmarlo", "confírmela", "confírmelo", "confírmala", "resérvela", "resérvelo", "resérvamela", "anótela", "anótelo", "apúnteme", "apúntame", "réservez le", "réservez moi", "notez le", "notez moi", "confirmez le", "je le prends", "buchen sie", "tragen sie mich", "tragen sie es", "notieren sie", "bestätigen sie", "confirma para", "confirma pra", "pode marcar", "pode confirmar", "pode reservar", "marque para",
];
const BOOK_IT_GLUED: &[&str] = &["幫我約", "幫我訂", "幫我登記", "幫我預約", "幫我留", "予約してください", "入れてください", "予約をお願い", "예약해주세요", "잡아주세요", "예약부탁"];

static TAKES: LazyLock<(Lists, Lists)> = LazyLock::new(|| (Lists::of(TAKES_IT, TAKES_IT_GLUED), Lists::of(BOOK_IT, BOOK_IT_GLUED)));

/// What the digits before an "h", an "Uhr" or a 時 say: "14 horas", "15h30".
fn on_the_clock(text: &str, at: NaiveDateTime) -> bool {
    const HOURS: &[&str] = &["heures", "heure", "horas", "hora", "uhr", "hs", "h", "時", "點", "点", "시"];
    let text = text.to_lowercase();
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>();
    text.char_indices().filter(|(i, c)| c.is_ascii_digit() && !text[..*i].ends_with(|c: char| c.is_ascii_digit() || matches!(c, ':' | '.' | ','))).any(|(i, _)| {
        let hour = digits(&text[i..]);
        let rest = text[i + hour.len()..].trim_start();
        let Some(rest) = HOURS.iter().find_map(|w| rest.strip_prefix(w)) else { return false };
        let minutes = digits(rest.trim_start());
        // "14 horas y media", 「2時半」.
        let half = [" y media", " e meia", " et demie", "半", "반"].iter().any(|w| rest.trim_start().starts_with(w.trim_start()));
        let said = if half { 30 } else if minutes.len() == 2 { minutes.parse().unwrap_or(99) } else { 0 };
        let begun = rest.starts_with(char::is_alphabetic) && rest.is_ascii();
        !begun && hour.parse::<u32>().is_ok_and(|h| h == at.hour() || (h < 13 && h % 12 == at.hour() % 12)) && said == at.minute()
    })
}

static MINUTES_EARLY: LazyLock<(Lists, Lists)> = LazyLock::new(|| (Lists::of(MINUTES, MINUTES_GLUED), Lists::of(EARLY, EARLY_GLUED)));

/// `turn` without how many minutes early they come, and without a "maybe" in that breath.
fn without_early(turn: &str) -> String {
    let (minutes, early) = &*MINUTES_EARLY;
    let ends = ['.', '!', '?', '。', '！', '？', '…', '\n', ';', '；', ',', '，', '、'];
    let cut = |c: &str| -> String {
        if !has(minutes, c) {
            return c.to_string();
        }
        // Said by itself it is nothing but that.
        let own = |w: &str| about::still_to_see(w) || Clause::new(w, NaiveDateTime::default(), None).says_no();
        if has(early, c) && !own(c) {
            return " ".into();
        }
        let mut out: Vec<&str> = Vec::new();
        for w in c.split_whitespace() {
            let word = fold_spaced(w);
            if MINUTES.iter().any(|m| fold_spaced(m) == word) {
                let count = |w: &&str| w.chars().all(|c| c.is_ascii_digit() || c == '-') || shape::is_number(w) || TO.contains(&w.to_lowercase().as_str());
                while out.last().is_some_and(count) {
                    out.pop();
                }
                continue;
            }
            out.push(w);
        }
        format!("{} ", out.join(" "))
    };
    without_minutes(&turn.split_inclusive(ends).map(cut).collect::<String>())
}

/// The AI asks about `at` in `talk[i]`, or says it back to them: whether something else is
/// asked after it. None: it does neither, or leaves it to somebody else.
fn asks_about(talk: &[Line], i: usize, at: NaiveDateTime, from: Option<NaiveDateTime>, others: &[NaiveDateTime], checked: bool, off: bool, lang: Option<Lang>) -> Option<bool> {
    let ai = talk[i].text.as_str();
    let lines = lines_of(ai);
    let named = |s: &str| names_the_hour(s, at, lang) || on_the_clock(s, at) || tongues::hour_in(talk, s, at, lang);
    let asks = |s: &str| invites(s) || tongues::asks_in(talk, s, lang);
    let cancels = |s: &str| wants_cancel(s) || tongues::cancels_in(talk, s, lang);
    let last = lines.iter().rposition(|s| asks(s));
    let at_n = lines.iter().rposition(|s| named(s) && (!off || cancels(s)) && (off || from.is_some() || !cancels(s)));
    let open = |s: &&str| {
        let s = &tongues::for_core(talk, s, lang);
        leaves_open(s) && !passes_a_question(s) && !about::only_passes_on(s)
    };
    // "Anything else?" is about nothing of this.
    let aside = |q: &str| {
        let own = &tongues::for_core(talk, q, lang);
        has(&ASKED.other, own) || has(&ASKED.aside, own) || (looks_up(own) && !looks_and_asks(q))
    };
    // "I'll check with the boss. Just to be sure, that was ten, right?"
    let first_word = |s: &&str| about::needs_the_owner(s) || about::waits_for_owner(s) || tongues::takes_a_word(talk, s, lang);
    let Some(n) = at_n else {
        let known: Vec<NaiveDateTime> = std::iter::once(at).chain(from).collect();
        let q = last.filter(|q| checked && cancels(lines[*q]) == off && !aside(lines[*q]))?;
        // "Eleven is taken. Would half past twelve do?"
        let said = if names_beyond(lines[q], &[]) { lines[q] } else { ai };
        let another = names_beyond(said, &known) || tongues::beyond_in(talk, said, &known, lang);
        return (!another && !lines[..q].iter().any(first_word) && !lines[q + 1..].iter().any(open)).then_some(false);
    };
    // The hour is that of `at`, and the day or the month another.
    let all: Vec<NaiveDateTime> = std::iter::once(at).chain(from).chain(others.iter().copied()).collect();
    if (names_beyond(lines[n], &all) && (off || !names_in_full(lines[n], at))) || lines[..n].iter().any(first_word) || lines[n + 1..].iter().any(open) || tongues::left_to_others(talk, &lines[n..], lang) {
        return None;
    }
    match last {
        // Said back, and nothing asked: "so that is Monday at eleven."
        None => ((off || n + 1 == lines.len()) && !lines.iter().any(open)).then_some(false),
        Some(q) if q < n => (n + 1 == lines.len()).then_some(false),
        // "… Would that suit you? And may I have your name?"
        Some(q) => (n..=q).find(|i| asks(lines[*i]) && !aside(lines[*i])).map(|first| q > first),
    }
}

/// The answer begins with a yes, once "oh", "well" and thanks are gone.
fn begins(list: &[Sentence]) -> bool {
    let w = &*WORDS;
    for s in list {
        for (n, c) in s.clauses.iter().enumerate() {
            if c.says_yes() && shape::begins_with_yes(c) {
                // "Yes?" and "yes, right?" ask back.
                return !s.asks || s.clauses[n + 1..].iter().any(|c| !c.says_yes());
            }
            let nothing = match &c.pieces {
                Some(pieces) => pieces.iter().all(|p| all_of(p, &[&w.fillers])),
                None => c.spaced.split_whitespace().all(|t| w.light.contains(t) || w.lead.contains(t)),
            };
            if s.asks || !nothing {
                return false;
            }
        }
    }
    false
}

/// A time to set, or the new one of an appointment, that the model says they agreed to.
#[derive(Debug, Clone, Copy)]
pub struct Claim<'a> {
    pub at: NaiveDateTime,
    pub from: Option<NaiveDateTime>,
    /// The calendar said last that it is free, and the AI and then the caller have spoken since.
    pub checked: bool,
    /// The times put to them on the call, and the appointments they have.
    pub others: &'a [NaiveDateTime],
    pub theirs: &'a [NaiveDateTime],
    pub lang: Option<Lang>,
}

/// They agreed to it. Only to be asked when the model says so.
pub fn time_agreed(talk: &[Line], claim: &Claim) -> bool {
    let Claim { at, from, checked, theirs, lang, .. } = *claim;
    let talk = &halves(talk);
    let others: Vec<NaiveDateTime> = claim.others.iter().copied().filter(|o| *o != at && Some(*o) != from).collect();
    let offered = claim.others.contains(&at);
    let answered: Vec<usize> = (0..talk.len()).rev().filter(|i| !talk[*i].caller && talk.get(i + 1).is_some_and(|l| l.caller)).collect();
    let asked = answered.iter().enumerate().find_map(|(n, i)| asks_about(talk, *i, at, from, &others, checked && n == 0, false, lang).map(|more| (*i, more)));
    // The calendar had it among others: then they have to say the hour.
    let Some((i, more)) = asked.or_else(|| answered.first().filter(|_| offered).and_then(|i| asks_about(talk, *i, at, from, &others, true, false, lang).map(|_| (*i, true)))) else {
        return false;
    };
    let names = |text: &str, o: NaiveDateTime| names_the_hour(text, o, lang) || on_the_clock(text, o) || tongues::hour_in(talk, text, o, lang);
    // Asked about another one since.
    let went_on = |l: &Line| !l.caller && asks_something(&l.text) && !names(&l.text, at) && others.iter().any(|o| names(&l.text, *o));
    if talk[i + 1..].iter().any(went_on) || from.is_some_and(|from| !is_the_one(talk, i, from, theirs, Some(at))) {
        return false;
    }
    // They had put it off, and all the AI did since was to say it back: "I'll keep it for you,
    // and you can confirm it then." "All right."
    let asks = lines_of(&talk[i].text).iter().any(|s| invites(s) || tongues::asks_in(talk, s, lang));
    let put_off = || (1..i).any(|n| talk[n].caller && names(ai_before(talk, n), at) && about::still_to_see(&talk[n].text));
    if !asks && put_off() {
        return false;
    }
    let Some((first, later)) = replies(talk, i) else {
        return false;
    };
    let ai = talk[i].text.as_str();
    let several = others.iter().any(|o| o.time() != at.time() && names(ai, *o));
    let known: Vec<NaiveDateTime> = std::iter::once(at).chain(from).collect();
    let to = if from.is_some() { To::Move } else { To::Set };
    let first = without_early(&first);
    let elsewhere = tongues::heard(talk, i, &first, at, &known, to, lang);
    let text = from.map_or_else(|| first.clone(), |from| of_the_new_one(&but_cancelling(&first), at, from));
    let mut list = sentences(&text, at, lang);
    let mut n = 0;
    list.retain(|s| {
        n += 1;
        n == 1 || s.asks || !s.clauses.iter().any(Clause::says_no) || !of_something(s, at)
    });
    // "What good news. I'd like to confirm it, please."
    let books_it = list.iter().take(2).any(|s| !s.asks && has(&TAKES.1, s.text));
    let mut yes = begins(&list) || books_it || shape::read(ai, &text, at, to, several, lang).comes;
    let mut hour = says_hour(&list, at);
    // Read in full in a language that is not read here.
    let mut against = false;
    let mut here = true;
    if let Some(heard) = &elsewhere {
        (yes, hour, against, here) = (yes || heard.yes, hour || heard.hour, heard.against.is_some(), heard.core);
    }
    if here {
        against |= stands_against(&text, &list, at, from, lang);
    }
    // Whether they put it as a question or not: "I'll ring you to confirm, all right?"
    against |= tongues::settles_later(&first);
    let stands = if elsewhere.as_ref().is_some_and(|h| !h.core) { tongues::still_stands(talk, &later, at, &known, to, lang) } else { kept(&later, at, lang) };
    !against && stands && (hour || (yes && !several && !more))
}

/// They say the hour of `at`, and it is no mere mention: there is a yes too, they ask to be
/// put down for it, or there is little else in that breath.
fn says_hour(list: &[Sentence], at: NaiveDateTime) -> bool {
    let yes = || list.iter().filter(|s| !s.asks).flat_map(|s| &s.clauses).any(|c| c.says_yes() || WORDS.without_time.is_in(&c.spaced, ""));
    let says = |c: &Clause| (crate::booking::names_time(&c.text, at) || on_the_clock(&c.text, at) || c.begins_with_hour(at)) && !c.says_no();
    // "So Monday the 4th at eleven, then? Perfect."
    let answers_itself = |i: usize| list.get(i + 1).is_some_and(|s| begins(std::slice::from_ref(s)));
    list.iter().enumerate().any(|(i, s)| s.clauses.iter().any(|c| says(c) && if s.asks { answers_itself(i) } else { yes() || has(&ASKED.sets, s.text) || has(&TAKES.0, s.text) || c.is_only_time(true) }))
}

/// Whether `s`, which comes after their answer, has a "not" in it that is about something else:
/// "I don't know the area". What says that they cannot come is about this.
fn of_something(s: &Sentence, at: NaiveDateTime) -> bool {
    static COMING: LazyLock<Lists> = LazyLock::new(|| Lists::of(OF_COMING, &[]));
    let glued = s.clauses.iter().any(|c| c.pieces.is_some()) || s.text.chars().any(|c| matches!(c as u32, 0x1100..=0x11FF | 0xAC00..=0xD7A3 | 0x0E00..=0x0E7F));
    let not = |c: &&Clause| c.says_no();
    let bare = clauses_of(s.text).next().is_some_and(bare_no) || s.clauses.first().is_some_and(Clause::is_but);
    // "Busy", "a meeting" and the like are a no by themselves.
    let only_not = s.clauses.iter().filter(not).all(|c| c.spaced.split_whitespace().any(|w| matches!(w, "no" | "not" | "don" | "doesn" | "isn" | "didn" | "pas" | "nicht" | "nao" | "kein" | "keine" | "keinen" | "never" | "ne")));
    !glued && !bare && only_not && !has(&COMING, s.text) && !about::cannot_come(s.text) && !s.clauses.iter().any(Clause::says_yes) && !crate::booking::may_name_an_hour(s.text, at)
}

/// Something known in `text`, in the languages read here, is against `at`.
fn stands_against(text: &str, list: &[Sentence], at: NaiveDateTime, from: Option<NaiveDateTime>, lang: Option<Lang>) -> bool {
    let beside: Vec<NaiveDateTime> = from.into_iter().collect();
    static HIM: LazyLock<Lists> = LazyLock::new(|| Lists::of(ASKS_HIM, ASKS_HIM_GLUED));
    let (now, another) = stand(list, at, &beside);
    // "Then change it to five", when another did not work.
    let changes = from.is_none() && (wants_cancel(text) || (speaks_of_moving(text) && !says_hour(list, at)));
    now == Stand::No || another || changes || puts_off(&stated(text)) || about::undecided(&stated(text), at, lang) || about::says_undecided(text) || about::needs_the_owner(text) || has(&HIM, text)
}

/// The same for cancelling the one at `at`. `theirs`: the appointments they have.
pub fn cancel_agreed(talk: &[Line], at: NaiveDateTime, theirs: &[NaiveDateTime], lang: Option<Lang>) -> bool {
    let answered = (0..talk.len()).rev().filter(|i| !talk[*i].caller && talk.get(i + 1).is_some_and(|l| l.caller));
    // They have no other that it could be.
    let only = theirs == [at];
    let Some((i, more)) = answered.enumerate().find_map(|(n, i)| asks_about(talk, i, at, None, &[], only && n == 0, true, lang).map(|more| (i, more))) else {
        return false;
    };
    let raised = talk[..=i + 1].iter().any(|l| l.caller && (wants_cancel(&l.text) || tongues::speaks_of_cancelling(talk, &l.text, lang)));
    let (Some((first, later)), true) = (replies(talk, i), raised && !more && is_the_one(talk, i, at, theirs, None)) else {
        return false;
    };
    let heard = tongues::heard(talk, i, &first, at, &[at], To::Cancel, lang);
    if let Some(heard) = heard.as_ref().filter(|h| !h.core) {
        return heard.yes && heard.against.is_none() && tongues::still_stands(talk, &later, at, &[at], To::Cancel, lang);
    }
    let list = sentences(&first, at, lang);
    // "Something came up that I cannot get out of": a reason, and no "no" to this.
    let reason = |s: &Sentence| {
        let own = [WORDS_KEEP.is_in(&fold_spaced(s.text), &fold_compact(s.text)), CANCEL_WORDS.not_off.is_in(&fold_spaced(s.text), &fold_compact(s.text))];
        !own.contains(&true) && !s.asks && !wants_cancel(s.text) && !clauses_of(s.text).next().is_some_and(bare_no) && !s.clauses.first().is_some_and(Clause::is_but) && s.text.split_whitespace().count() > 4 && !about::still_to_see(s.text) && !puts_off(s.text)
    };
    let said: String = list.iter().enumerate().filter(|(n, s)| *n == 0 || !reason(s)).map(|(_, s)| s.text).collect();
    // "Yes, but the cancelling waits": asked for it is, or whether it is done.
    let done = |c: &Clause| WORDS.if_done.is_in(&c.spaced, &c.compact);
    let about_it = |c: &Clause| wants_cancel(&c.text) || CANCEL_WORDS.said_glued.iter().any(|w| c.compact.contains(w.as_str())) || shape::names_change(c);
    let plain = list.first().is_some_and(|s| s.clauses.iter().all(|c| c.cancels() || done(c) || !about_it(c)));
    let yes = heard.as_ref().is_some_and(|h| h.yes) || shape::begins_plainly(&talk[i].text, &first, at, lang) || list.iter().any(|s| s.clauses.iter().any(Clause::cancels));
    yes && plain && !leaves_open(&first) && agrees_off(&said, at, lang) == Some(true) && !heard.is_some_and(|h| h.against.is_some()) && !later.iter().any(|(ai, turn)| wants_it_after_all(ai, turn, at, lang))
}

/// The AI asks them something in `ai`, and not only whether there is anything else.
pub fn asks_them(ai: &str) -> bool {
    lines_of(ai).into_iter().any(|q| (invites(q) || tongues::asks(q)) && !has(&ASKED.other, q))
}
