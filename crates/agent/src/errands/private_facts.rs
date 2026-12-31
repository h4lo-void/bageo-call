// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner gives for one errand and its call alone (plan §14.0, no. 4):
//! an address and a date of birth.
//!
//! They are taken out of the owner's words where they stand ([`Masker`]): the
//! rest of the errand stays whole, a mark like 〔地址〕 stands in for the value,
//! and every text model, card, summary, notice and record has only the mark. The
//! values are kept with the errand until its call is over ([`super::Errand`]),
//! and only the AI on that call is told them ([`for_call`]).

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::locale::Lang;
use crate::preflight::{id_numbers, key_hits};

mod births;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Address,
    Birth,
    /// The number of a document. It has no mark: it is given on the call itself
    /// and never written down.
    Id,
}

/// One value for this errand's call alone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub kind: Kind,
    pub value: String,
}

/// Never the value: an errand may be written to the log.
impl std::fmt::Debug for Fact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fact({:?}, •••)", self.kind)
    }
}

const OPEN: char = '〔';
const CLOSE: char = '〕';

/// Language, what stands for an address, what stands for a date of birth.
const LABELS: &[(&str, &str, &str)] = &[
    ("en", "address", "date of birth"),
    ("zh-TW", "地址", "生日"),
    ("zh-CN", "地址", "生日"),
    ("ja", "住所", "生年月日"),
    ("ko", "주소", "생년월일"),
    ("es", "dirección", "fecha de nacimiento"),
    ("fr", "adresse", "date de naissance"),
    ("de", "Adresse", "Geburtsdatum"),
    ("pt", "endereço", "data de nascimento"),
    ("it", "indirizzo", "data di nascita"),
    ("nl", "adres", "geboortedatum"),
    ("pl", "adres", "data urodzenia"),
    ("ru", "адрес", "дата рождения"),
    ("uk", "адреса", "дата народження"),
    ("bg", "адрес", "дата на раждане"),
    ("tr", "adres", "doğum tarihi"),
    ("vi", "địa chỉ", "ngày sinh"),
    ("id", "alamat", "tanggal lahir"),
    ("ms", "alamat", "tarikh lahir"),
    ("th", "ที่อยู่", "วันเกิด"),
    ("ar", "العنوان", "تاريخ الميلاد"),
    ("fa", "آدرس", "تاریخ تولد"),
    ("he", "כתובת", "תאריך לידה"),
    ("hi", "पता", "जन्मतिथि"),
    ("bn", "ঠিকানা", "জন্ম তারিখ"),
    ("ta", "முகவரி", "பிறந்த தேதி"),
    ("sv", "adress", "födelsedatum"),
    ("da", "adresse", "fødselsdato"),
    ("nb", "adresse", "fødselsdato"),
    ("fi", "osoite", "syntymäaika"),
    ("cs", "adresa", "datum narození"),
    ("sk", "adresa", "dátum narodenia"),
    ("hu", "cím", "születési dátum"),
    ("ro", "adresă", "data nașterii"),
    ("el", "διεύθυνση", "ημερομηνία γέννησης"),
];

fn label(kind: Kind, code: &str) -> &'static str {
    let row = LABELS.iter().find(|(c, _, _)| *c == code).unwrap_or(&LABELS[0]);
    match kind {
        Kind::Address => row.1,
        Kind::Birth => row.2,
        Kind::Id => HIDDEN,
    }
}

/// What stands where the number of a document was.
const HIDDEN: &str = "****";

/// The mark of the `n`th (from 0) value of its kind.
fn mark(kind: Kind, n: usize, code: &str) -> String {
    let label = label(kind, code);
    if kind == Kind::Id {
        return label.to_string();
    }
    if n == 0 { format!("{OPEN}{label}{CLOSE}") } else { format!("{OPEN}{label} {}{CLOSE}", n + 1) }
}

/// The marks in `text`: where, of what, and which one (from 0).
fn marks_in(text: &str) -> Vec<(Range<usize>, Kind, usize)> {
    let mut out = Vec::new();
    for (a, _) in text.match_indices(OPEN) {
        let Some(len) = text[a..].find(CLOSE) else { break };
        let inner = text[a + OPEN.len_utf8()..a + len].trim();
        let name = inner.trim_end_matches(|c: char| c.is_ascii_digit());
        let n = inner[name.len()..].parse::<usize>().unwrap_or(1).max(1) - 1;
        let name = name.trim();
        let kind = LABELS.iter().find_map(|(_, address, birth)| {
            if *address == name { Some(Kind::Address) } else if *birth == name { Some(Kind::Birth) } else { None }
        });
        if let Some(kind) = kind {
            out.push((a..a + len + CLOSE.len_utf8(), kind, n));
        }
    }
    out
}

/// Takes the values out of the texts of one errand: the same value has the same
/// mark in each.
#[derive(Default)]
pub struct Masker {
    pub facts: Vec<Fact>,
}

impl Masker {
    pub fn mask(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for f in find(text) {
            out.push_str(&text[at..f.range.start]);
            out.push_str(&self.mark_for(f.kind, &text[f.range.clone()], f.lang));
            at = f.range.end;
        }
        out.push_str(&text[at..]);
        out
    }

    /// `value` is an address whole: the owner's answer to the question for one.
    pub fn address(&mut self, value: &str) -> String {
        let value = value.trim();
        if value.is_empty() || !marks_in(value).is_empty() {
            return value.to_string();
        }
        let lang = find(value).first().map_or_else(|| writing_of(value), |f| f.lang);
        self.mark_for(Kind::Address, value, lang)
    }

    /// `text`, what the owner says on the call: the answer to `question`, or their
    /// own words where that is empty. `options` are the AI's own words, and one of
    /// them is no address.
    pub fn answer(&mut self, text: &str, question: &str, options: &[String]) -> String {
        for value in id_numbers::given(text, question) {
            if !self.facts.iter().any(|f| f.kind == Kind::Id && fold(&f.value) == fold(&value)) {
                self.facts.push(Fact { kind: Kind::Id, value });
            }
        }
        let ids: Vec<Fact> = self.facts.iter().filter(|f| f.kind == Kind::Id).cloned().collect();
        let text = cover(text, &ids);
        let picked = options.iter().any(|o| o.trim() == text.trim());
        let mut found: Vec<(Range<usize>, Kind, &'static str)> = find(&text).into_iter().map(|f| (f.range, f.kind, f.lang)).collect();
        let lang = writing_of(&text);
        if births::asked(question) && !found.iter().any(|f| f.1 == Kind::Birth) {
            let days = births::answered(&text).into_iter().filter(|r| found.iter().all(|f| r.end <= f.0.start || f.0.end <= r.start)).collect::<Vec<_>>();
            found.extend(days.into_iter().map(|r| (r, Kind::Birth, lang)));
        }
        if !picked && asks_address(question) {
            whole_addresses(&text, &mut found, lang);
        }
        found.sort_by_key(|f| f.0.start);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (range, kind, lang) in found {
            out.push_str(&text[at..range.start]);
            out.push_str(&self.mark_for(kind, &text[range.clone()], lang));
            at = range.end;
        }
        out.push_str(&text[at..]);
        out
    }

    fn mark_for(&mut self, kind: Kind, value: &str, lang: &str) -> String {
        let value = value.trim();
        let same = |f: &Fact| fold(&f.value) == fold(value);
        let n = match self.facts.iter().filter(|f| f.kind == kind).position(same) {
            Some(n) => n,
            None => {
                self.facts.push(Fact { kind, value: value.to_string() });
                self.facts.iter().filter(|f| f.kind == kind).count() - 1
            }
        };
        mark(kind, n, lang)
    }
}

/// `text` with its addresses and dates of birth marked.
pub fn mask(text: &str) -> String {
    Masker::default().mask(text)
}

/// [`cover`], and what the call says in other words than the owner gave it (the
/// address in Latin letters, "Xingfu Road number 100"): for a text that is kept of
/// a call that was given such a value.
pub fn cover_kept(text: &str, facts: &[Fact]) -> String {
    let has = |kind: Kind| facts.iter().any(|f| f.kind == kind && !f.value.is_empty());
    let kinds = [Kind::Address, Kind::Birth].map(|k| (k, has(k)));
    if !has(Kind::Id) && kinds.iter().all(|k| !k.1) {
        return text.to_string();
    }
    let again = |line: &str| {
        let mut out = String::with_capacity(line.len());
        let mut at = 0;
        for f in find(line).into_iter().filter(|f| kinds.contains(&(f.kind, true))) {
            out.push_str(&line[at..f.range.start]);
            out.push_str(&mark(f.kind, 0, f.lang));
            at = f.range.end;
        }
        out.push_str(&line[at..]);
        out
    };
    cover(text, facts).split('\n').map(again).collect::<Vec<_>>().join("\n")
}

/// `text` with the values in the place of their marks: for the AI on the call.
pub fn opened(text: &str, facts: &[Fact]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, kind, n) in marks_in(text) {
        if let Some(f) = facts.iter().filter(|f| f.kind == kind).nth(n).filter(|f| !f.value.is_empty()) {
            out.push_str(&text[at..range.start]);
            out.push_str(&f.value);
            at = range.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

// ---------------------------------------------------------------- the owner's answer

/// Asks where to, with no word for "address".
const ASKS_WHERE: &[&str] = &[
    "送到哪", "送去哪", "寄到哪", "寄去哪", "住哪", "住在哪", "送边", "送邊", "どこに届け", "どこへ届け", "どちらに届け", "お届け先", "届け先", "配達先", "어디로 배달", "어디로 보내", "배송지", "배달지",
    "where should we deliver", "where do we deliver", "where to deliver", "deliver it to", "deliver to?", "where do you live", "where should it be sent", "where should i send", "dónde lo entreg", "dónde entreg", "a dónde", "dónde vive", "où livrer", "où faut-il livrer", "où habit", "wohin liefern", "wohin soll", "wohin geliefert", "wo wohn",
    "onde entreg", "onde mora", "dove consegn", "dove abit", "waar moet het", "waar bezorg", "dokąd dostarcz", "gdzie dostarcz", "куда доставить", "куда привезти", "куди доставити", "куди привезти", "nereye", "giao đến đâu", "giao ở đâu", "giao tới đâu", "ส่งที่ไหน", "ส่งไปที่ไหน", "أين نوصل", "إلى أين", "kirim ke mana", "hantar ke mana", "diantar ke mana", "कहाँ भेज", "कहाँ पहुँचा", "לאן",
];
/// An address of another sort.
const NO_PLACE: &[&str] = &["email", "e-mail", "mail", "電子郵件", "电子邮件", "電郵", "电邮", "郵箱", "邮箱", "信箱", "メール", "이메일", "메일", "correo", "courriel", "эл. адрес", "электронн", "website", "網址", "网址", "อีเมล", "بريد", "ईमेल"];

/// `question` where it does not ask for an address, else nothing.
pub fn without_address(question: &str) -> String {
    if asks_address(question) { String::new() } else { question.to_string() }
}

/// A mark stands somewhere in `text`.
pub fn has_mark(text: &str) -> bool {
    !marks_in(text).is_empty()
}

fn asks_address(question: &str) -> bool {
    let low = lower_same_len(question);
    let any = |words: &[&str]| words.iter().any(|w| low.contains(w));
    !any(NO_PLACE) && (any(ASKS_WHERE) || ADDRESS_KEYS.iter().any(|(k, _)| low.contains(k)))
}

const THANKS: &[&str] = &["謝謝", "谢谢", "感謝", "感谢", "麻煩你", "麻烦你", "拜託", "拜托", "ありがとう", "お願いします", "よろしく", "감사", "고마", "부탁", "thank", "please", "cheers", "gracias", "por favor", "merci", "s'il vous", "danke", "vielen dank", "bitte", "obrigad", "grazie", "per favore", "bedankt", "dank je", "dziękuj", "спасибо", "пожалуйста", "дякую", "teşekkür", "cảm ơn", "terima kasih", "tolong", "ขอบคุณ", "شكرا", "धन्यवाद", "תודה"];

/// A part of the answer that says something else than where: a yes or a no, a
/// time, a price, a telephone number.
fn says_else(part: &str) -> bool {
    use crate::agreed::{reply_to_offer, says_no_outright, OfferReply};
    let digits = part.chars().filter(|c| c.is_numeric()).count();
    let agrees = |lang| reply_to_offer(part, None, lang) == OfferReply::Yes;
    let plain = digits == 0 && (says_no_outright(part) || agrees(None) || agrees(Some(crate::locale::notify_lang())));
    let low = lower_same_len(part);
    let thanks = digits == 0 && THANKS.iter().any(|w| low.trim_start().starts_with(w));
    plain || thanks || digits >= 8 || part.contains(['?', '？', '؟', '*']) || tells_time(part) || !super::universal::money_mentions(part).is_empty()
}

/// Makes the answer to the question for an address one whole: from the street in
/// it on, or all of it where none is found.
fn whole_addresses(text: &str, found: &mut Vec<(Range<usize>, Kind, &'static str)>, lang: &'static str) {
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    for (i, c) in text.char_indices().chain([(text.len(), '\n')]) {
        // "Ring twice. Before 5 pm.", and not the dot of "St. Paul".
        let stop = c == '.' && text[i + 1..].chars().next().is_none_or(char::is_whitespace) && text[from..i].chars().rev().take_while(|c| c.is_alphabetic()).count() >= 4;
        if stop || matches!(c, ',' | '，' | '、' | '。' | ';' | '；' | '\n' | '！' | '!') {
            let part = &text[from..i];
            if part.chars().any(char::is_alphanumeric) {
                parts.push(from + part.len() - part.trim_start().len()..from + part.trim_end().len());
            }
            from = (i + c.len_utf8()).min(text.len());
        }
    }
    let taken: Vec<Range<usize>> = found.iter().filter(|f| f.1 != Kind::Address).map(|f| f.0.clone()).collect();
    let free = |r: &Range<usize>| taken.iter().all(|t| r.end <= t.start || t.end <= r.start) && !says_else(&text[r.clone()]);
    let mut streets: Vec<usize> = (0..found.len()).filter(|i| found[*i].1 == Kind::Address).collect();
    streets.sort_by_key(|i| found[*i].0.start);
    for (n, s) in streets.iter().enumerate() {
        let mut end = found[*s].0.end;
        let until = streets.get(n + 1).map_or(text.len(), |next| found[*next].0.start);
        let street = end;
        for p in parts.iter().filter(|p| p.end > street && p.start < until) {
            let rest = p.start.max(end)..p.end.min(until);
            if !free(&rest) {
                break;
            }
            if text[rest.clone()].chars().any(char::is_alphanumeric) {
                end = rest.end;
            }
        }
        found[*s].0.end = end;
    }
    if streets.is_empty() {
        let mut run: Option<Range<usize>> = None;
        for p in parts.iter().cloned().chain([text.len()..text.len()]) {
            if p.start < p.end && free(&p) {
                run = Some(run.map_or(p.clone(), |r| r.start..p.end));
            } else if let Some(r) = run.take().filter(|r| text[r.clone()].chars().count() >= 2) {
                found.push((r, Kind::Address, lang));
            }
        }
    }
}

// ---------------------------------------------------------------- for the call

/// `script` with each mark in the call's language, and what the marks stand for:
/// for the AI on the call only.
pub fn for_call(script: &str, facts: &[Fact], lang: Lang) -> String {
    let code = lang.code();
    let marks = marks_in(script);
    let mut out = String::with_capacity(script.len() + 400);
    let mut at = 0;
    for (range, kind, n) in &marks {
        out.push_str(&script[at..range.start]);
        out.push_str(&mark(*kind, *n, code));
        at = range.end;
    }
    out.push_str(&script[at..]);
    let mut lines = String::new();
    let mut unknown: Vec<String> = Vec::new();
    for kind in [Kind::Address, Kind::Birth] {
        let named: Vec<usize> = marks.iter().filter(|(_, k, _)| *k == kind).map(|(_, _, n)| *n).collect();
        let values: Vec<&str> = facts.iter().filter(|f| f.kind == kind).map(|f| f.value.as_str()).collect();
        for (n, value) in values.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            // One the owner replaced on the card is in no text of the call any more.
            if named.is_empty() || named.contains(&n) {
                lines.push_str(&format!("- {}: {}\n", mark(kind, n, code), value.replace(['\n', '\r'], " ")));
            }
        }
        for n in named.into_iter().filter(|n| values.get(*n).is_none_or(|v| v.is_empty())) {
            let m = mark(kind, n, code);
            if !unknown.contains(&m) {
                unknown.push(m);
            }
        }
    }
    if !lines.is_empty() {
        out.push_str(&format!(
            "\nWhat a mark in 〔 〕 above stands for. It is known, you may give it out, and it is for this call alone; never read a mark itself out:\n{lines}\
            Say an address when they need it: something is to be brought, sent or done there (then say it as you say what you call for), or they ask for it. Say a date of birth only when they ask for it. Say it whole and as it is written, in the way the call's language says one. When they say any part of an address back wrong (another street, another number), say the right one at once, before you answer anything else, and hear them say it right before you thank them or say goodbye.\n"
        ));
    }
    if !unknown.is_empty() {
        out.push_str(&format!(
            "\n{} stands for a detail you do not have on this call: never read the mark out. When they need it, call ask_owner for it.\n",
            unknown.join(", ")
        ));
    }
    out
}

/// `facts` without the values that stand in `task`, which came from outside (an MCP
/// client gives none, plan §14.0): their marks stay, and the call asks the owner.
pub fn not_from(task: &str, mut facts: Vec<Fact>) -> Vec<Fact> {
    let mut outside = Masker::default();
    outside.mask(task);
    for f in facts.iter_mut().filter(|f| outside.facts.contains(f)) {
        f.value.clear();
    }
    facts
}

/// They have just said the address back as another one, the AI answered without
/// saying the right one: the address, to say now. `before`: what the AI had said
/// until then (nobody reads back an address they were not given).
pub fn said_back_wrong(theirs: &str, reply: &str, before: &str, facts: &[Fact]) -> Option<String> {
    facts.iter().filter(|f| f.kind == Kind::Address).map(|f| f.value.as_str()).find(|own| wrong_in(theirs, reply, before, own)).map(str::to_string)
}

fn wrong_in(theirs: &str, reply: &str, before: &str, own: &str) -> bool {
    if own.chars().any(is_han) {
        let Some((road, number)) = han_road(own) else { return false };
        let has = |s: &str| fold(s).contains(&road);
        if !has(before) || has(reply) {
            return false;
        }
        let said = fold(theirs);
        return match said.find(&road) {
            Some(i) => {
                let after: String = said[i + road.len()..].chars().take_while(char::is_ascii_digit).collect();
                !number.is_empty() && !after.is_empty() && after != number
            }
            None => find(theirs).iter().any(|f| f.kind == Kind::Address) || han_road(theirs).is_some_and(|(r, n)| r != road && (n == number || n.is_empty())),
        };
    }
    let names = own_names(own);
    if names.is_empty() {
        return false;
    }
    let says = |s: &str| toks(s).iter().any(|t| names.iter().any(|n| alike(n, &t.low)));
    if !says(before) || says(reply) {
        return false;
    }
    let t = toks(theirs);
    let number: Option<String> = toks(own).iter().find_map(|x| number_in(x).map(|n| x.text[..n].to_string()));
    if let Some(i) = t.iter().position(|x| names.iter().any(|n| alike(n, &x.low))) {
        // The right street with another number.
        let near = i.saturating_sub(2)..(i + 4).min(t.len());
        let said: Vec<&str> = t[near].iter().filter_map(|x| number_in(x).map(|n| &x.text[..n])).collect();
        return number.is_some_and(|n| !said.is_empty() && !said.contains(&n.as_str()));
    }
    t.iter().enumerate().any(|(i, x)| match street_word(&x.low) {
        Some((Place::NameAfter, _)) => t.get(i + 1).is_some_and(|n| n.cap),
        Some((Place::NameBefore | Place::NameThenNumber, _)) => i > 0 && t[i - 1].cap && !EVERYDAY.contains(&x.low.as_str()),
        None => x.cap && has_suffix(&x.low).is_some(),
    })
}

/// The words of an address that name its street.
fn own_names(own: &str) -> Vec<String> {
    toks(own)
        .into_iter()
        .filter(|t| t.low.chars().filter(|c| c.is_alphabetic()).count() >= 3 && street_word(&t.low).is_none() && !UNITS.contains(&t.low.as_str()) && !PARTICLES.contains(&t.low.as_str()) && number_in(t).is_none())
        .map(|t| t.low)
        .collect()
}

/// The same name, bent as a language bends it (Leśna, Leśną, Leśnej) or misheard by a letter.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = (a.len().min(b.len()), a.len().max(b.len()));
    if short < 3 || long > short + 4 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same * 10 >= short * 7 {
        return true;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = if x == y { last } else { 1 + last.min(row[j]).min(row[j + 1]) };
            last = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[b.len()] * 4 <= long
}

/// The road of an address in Chinese characters and the number right after it, folded.
fn han_road(text: &str) -> Option<(String, String)> {
    let c: Vec<char> = text.chars().collect();
    (0..c.len()).find_map(|i| {
        let len = road_at(&c, i)?;
        let from = name_start(&c, i).max(i.saturating_sub(4));
        (from < i).then(|| {
            let road = fold(&c[from..i + len].iter().collect::<String>());
            let number = fold(&c[i + len..].iter().collect::<String>()).chars().take_while(char::is_ascii_digit).collect();
            (road, number)
        })
    })
}

// ---------------------------------------------------------------- what was said

/// `text` (a transcript, a result, a question for a chat) without the values:
/// each stretch that says one, or a good part of one, gives way to its mark.
pub fn cover(text: &str, facts: &[Fact]) -> String {
    if facts.is_empty() || text.is_empty() {
        return text.to_string();
    }
    text.split('\n').map(|l| cover_line(l, facts)).collect::<Vec<_>>().join("\n")
}

fn cover_line(line: &str, facts: &[Fact]) -> String {
    let chars: Vec<char> = line.chars().collect();
    let said = folded(&chars);
    let mut hits: Vec<(usize, usize, Kind, usize)> = Vec::new();
    for kind in [Kind::Address, Kind::Birth, Kind::Id] {
        for (n, f) in facts.iter().filter(|f| f.kind == kind).enumerate() {
            let own: Vec<char> = folded(&f.value.chars().collect::<Vec<_>>()).into_iter().map(|(c, _, _)| c).collect();
            let found = match kind {
                // An answer with no street or number in it is told by more than one word of it.
                Kind::Address => address_said(&chars, &said, &own, !f.value.chars().any(char::is_numeric) && find(&f.value).is_empty()),
                Kind::Birth => births::said(line, &f.value).into_iter().map(|r| (line[..r.start].chars().count(), line[..r.end].chars().count())).collect(),
                Kind::Id => said_exactly(&said, &own),
            };
            hits.extend(found.into_iter().map(|(a, b)| (a, b, kind, n)));
        }
    }
    if hits.is_empty() {
        return line.to_string();
    }
    hits.sort_by_key(|h| (h.0, std::cmp::Reverse(h.1)));
    let mut merged: Vec<(usize, usize, Kind, usize)> = Vec::new();
    for h in hits {
        match merged.last_mut() {
            Some(m) if h.0 <= m.1 || (m.2 == h.2 && chars[m.1..h.0].iter().filter(|c| c.is_alphanumeric()).count() <= 4 && h.0 - m.1 <= 8) => m.1 = m.1.max(h.1),
            _ => merged.push(h),
        }
    }
    let code = writing_of(line);
    let mut out = String::new();
    let mut at = 0;
    for (a, b, kind, n) in merged {
        out.extend(&chars[at..a]);
        out.push_str(&mark(kind, n, code));
        at = b;
    }
    out.extend(&chars[at..]);
    out
}

type Folded = Vec<(char, usize, usize)>;

/// Where `said` has a stretch of the address `own`.
fn address_said(chars: &[char], said: &Folded, own: &[char], loose: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < said.len() {
        let mut best = 0;
        for s in 0..own.len() {
            let len = said[i..].iter().zip(&own[s..]).take_while(|((c, _, _), o)| c == *o).count();
            best = best.max(len);
        }
        let mut len = best;
        let mut hit = None;
        while len > 0 && hit.is_none() {
            let part = &said[i..i + len];
            let (a, b) = (part[0].1, part[len - 1].2);
            if tells_address(chars, part, a, b, loose) {
                hit = Some((a, with_the_rest(chars, a, b)));
            } else {
                len -= 1;
            }
        }
        match hit {
            Some(h) => {
                out.push(h);
                i += len;
                while said.get(i).is_some_and(|x| x.1 < h.1) {
                    i += 1;
                }
            }
            None => i += 1,
        }
    }
    out
}

/// Where what follows a stretch of the address at `a..b` ends, when it goes on in
/// other words than the owner's: "12 Elm" + "Street, apartment 3".
fn with_the_rest(chars: &[char], a: usize, b: usize) -> usize {
    if chars[a..b].iter().any(|c| is_han(*c) || is_kana(*c) || is_hangul(*c)) {
        return b;
    }
    let (mut end, mut unit) = (b, false);
    loop {
        let mut i = end;
        while chars.get(i).is_some_and(|c| matches!(c, ' ' | ',' | '.')) {
            i += 1;
        }
        let word: String = chars[i.min(chars.len())..].iter().take_while(|c| c.is_alphanumeric()).collect();
        let (low, len) = (word.to_lowercase(), word.chars().count());
        let number = unit && len <= 5 && word.starts_with(|c: char| c.is_numeric());
        let named = len > 1 && (street_word(&low).is_some() && !EVERYDAY.contains(&low.as_str()) || UNITS.contains(&low.as_str()));
        if i == end || !(number || named) {
            return end;
        }
        unit = named;
        end = i + len;
    }
}

/// Where `said` has the number `own`, spaces and marks aside.
fn said_exactly(said: &Folded, own: &[char]) -> Vec<(usize, usize)> {
    if own.len() < 5 {
        return Vec::new();
    }
    said.windows(own.len()).filter(|w| w.iter().map(|x| x.0).eq(own.iter().copied())).map(|w| (w[0].1, w[w.len() - 1].2)).collect()
}

/// A stretch that says where: enough of the characters, or whole words with one
/// that is no plain "street" or "floor" among them.
fn tells_address(chars: &[char], part: &[(char, usize, usize)], a: usize, b: usize, loose: bool) -> bool {
    let no_spaces = |c: char| is_han(c) || is_kana(c) || is_hangul(c) || ('\u{0E00}'..='\u{0EFF}').contains(&c);
    if part.iter().any(|(c, _, _)| no_spaces(*c)) {
        let last = part[part.len() - 1].0;
        return part.len() >= 4 || (part.len() == 3 && matches!(last, '路' | '街' | '道' | '巷' | '로' | '길'));
    }
    let edge = |i: usize| i == 0 || i >= chars.len() || !chars[i - 1].is_alphanumeric() || !chars[i].is_alphanumeric();
    if !edge(a) || !edge(b) {
        return false;
    }
    let words: Vec<String> = chars[a..b].iter().collect::<String>().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let telling = words.iter().filter(|w| w.chars().any(char::is_alphabetic) && street_word(w).is_none() && !UNITS.contains(&w.as_str()) && !PARTICLES.contains(&w.as_str())).map(|w| w.chars().count()).max().unwrap_or(0);
    (telling >= 5 && !(loose && words.len() < 2)) || (telling >= 3 && words.len() >= 2)
}

/// The letters and digits of `chars` as they compare, each with the characters it
/// came from: lower case, half width, a number in Chinese characters in digits.
fn folded(chars: &[char]) -> Folded {
    let mut out: Folded = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let run = chars[i..].iter().take_while(|c| han_digit(**c).is_some() || matches!(c, '十' | '百' | '千')).count();
        if run > 0 {
            let part = &chars[i..i + run];
            if part.iter().any(|c| matches!(c, '十' | '百' | '千')) {
                for d in han_number(part).to_string().chars() {
                    out.push((d, i, i + run));
                }
            } else {
                out.extend(part.iter().enumerate().filter_map(|(k, c)| Some((char::from_digit(han_digit(*c)?, 10)?, i + k, i + k + 1))));
            }
            i += run;
            continue;
        }
        let c = super::halfwidth(chars[i]);
        // 台 and 臺, and the letters the owner and the speech-to-text write differently.
        let c = match c {
            '臺' => '台',
            '号' => '號',
            '楼' => '樓',
            c => c,
        };
        if c.is_alphanumeric() {
            match c.to_digit(10) {
                Some(d) => out.extend(char::from_digit(d, 10).map(|d| (d, i, i + 1))),
                None => out.extend(c.to_lowercase().map(|l| (l, i, i + 1))),
            }
        }
        i += 1;
    }
    out
}

fn fold(s: &str) -> String {
    folded(&s.chars().collect::<Vec<_>>()).into_iter().map(|(c, _, _)| c).collect()
}

fn han_digit(c: char) -> Option<u32> {
    match c {
        '零' | '〇' => Some(0),
        '兩' | '两' => Some(2),
        c => "一二三四五六七八九".chars().position(|d| d == c).map(|p| p as u32 + 1),
    }
}

fn han_number(part: &[char]) -> u32 {
    let (mut sum, mut digit) = (0, None);
    for c in part {
        let unit = match c {
            '十' => 10,
            '百' => 100,
            '千' => 1000,
            c => {
                digit = han_digit(*c);
                continue;
            }
        };
        sum += digit.take().unwrap_or(1) * unit;
    }
    sum + digit.unwrap_or(0)
}

// ---------------------------------------------------------------- finding them

struct Found {
    range: Range<usize>,
    kind: Kind,
    lang: &'static str,
}

/// The addresses and dates of birth in `text`, in order, none inside a mark.
fn find(text: &str) -> Vec<Found> {
    let marked: Vec<Range<usize>> = marks_in(text).into_iter().map(|(r, _, _)| r).collect();
    let apart = |r: &Range<usize>, all: &[Range<usize>]| all.iter().all(|m| r.end <= m.start || m.end <= r.start);
    let mut out: Vec<Found> = Vec::new();
    let mut taken = marked;
    let mut add = |kind: Kind, found: Vec<(Range<usize>, &'static str)>, out: &mut Vec<Found>| {
        for (range, lang) in found {
            if range.start < range.end && apart(&range, &taken) {
                taken.push(range.clone());
                out.push(Found { range, kind, lang });
            }
        }
    };
    add(Kind::Birth, births::births(text), &mut out);
    let words = toks(text);
    add(Kind::Address, han_addresses(text), &mut out);
    add(Kind::Address, korean_addresses(text, &words), &mut out);
    add(Kind::Address, street_addresses(text, &words), &mut out);
    let streets: Vec<Range<usize>> = out.iter().filter(|f| f.kind == Kind::Address).map(|f| f.range.clone()).collect();
    add(Kind::Address, keyed_addresses(text, &words, &streets), &mut out);
    out.sort_by_key(|f| f.range.start);
    out
}

struct Tok<'a> {
    range: Range<usize>,
    text: &'a str,
    low: String,
    /// Written with a capital, or in letters that have none.
    cap: bool,
}

fn is_mark(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '，' | '、' | '。' | '.' | ';' | '；' | ':' | '：' | '!' | '！' | '?' | '？' | '؟' | '،' | '؛' | '।' | '۔' | '(' | ')' | '（' | '）' | '[' | ']' | '「' | '」' | '『' | '』' | '«' | '»' | '"' | '“' | '”' | '„' | '…' | OPEN | CLOSE)
}

fn toks(text: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let mut from = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if !is_mark(c) {
            from.get_or_insert(i);
        } else if let Some(a) = from.take() {
            let word = &text[a..i];
            let first = word.chars().next().unwrap_or(' ');
            out.push(Tok { range: a..i, text: word, low: word.to_lowercase(), cap: first.is_alphabetic() && !first.is_lowercase() });
        }
    }
    out
}

#[derive(PartialEq, Clone, Copy)]
enum Gap {
    Space,
    Comma,
    Stop,
}

/// What stands between word `i` and the next.
fn gap(text: &str, t: &[Tok<'_>], i: usize) -> Gap {
    const SHORT: &[&str] = &["ul", "jl", "jln", "str", "st", "no", "nr", "n", "av", "avda", "ave", "rd", "bd", "bul", "blvd", "cad", "sk", "sok", "кв", "д", "ул", "вул", "буд", "пр", "пер", "бул", "apt", "apto", "app", "int", "m", "lok", "ln", "dr", "ct", "hwy", "sq", "pkwy"];
    let Some(next) = t.get(i + 1) else { return Gap::Stop };
    let between = text[t[i].range.end..next.range.start].trim();
    match between {
        "" => Gap::Space,
        "." if SHORT.contains(&t[i].low.as_str()) => Gap::Space,
        ":" if NUMBER_WORDS.contains(&t[i].low.as_str()) => Gap::Space,
        "," | "，" | "،" | "、" => Gap::Comma,
        _ => Gap::Stop,
    }
}

/// How much of the word is a house number ("12b", "45-3", "15" of "15'e").
fn number_in(t: &Tok<'_>) -> Option<usize> {
    let c: Vec<(usize, char)> = t.text.char_indices().collect();
    let at = |i: usize| c.get(i).map(|x| x.1);
    let digits = |mut i: usize| {
        while at(i).is_some_and(char::is_numeric) {
            i += 1;
        }
        i
    };
    let mut i = usize::from(matches!(at(0), Some('#' | '№')));
    let start = i;
    i = digits(i);
    if i == start || i - start > 5 {
        return None;
    }
    while matches!(at(i), Some('-' | '/')) && at(i + 1).is_some_and(char::is_numeric) {
        i = digits(i + 1);
    }
    if at(i).is_some_and(char::is_alphabetic) && !at(i + 1).is_some_and(char::is_alphanumeric) {
        i += 1;
    }
    if at(i).is_some_and(char::is_alphanumeric) {
        return None;
    }
    Some(c.get(i).map_or(t.text.len(), |x| x.0))
}

/// What stands at `at` goes on with a number: the 00 of "115.00".
fn in_a_number(text: &str, at: usize) -> bool {
    let mut before = text[..at].chars().rev();
    matches!(before.next(), Some('.' | ',')) && before.next().is_some_and(|c| c.is_ascii_digit())
}

/// Word `i` is a number of something else: an hour, people, things.
fn counts(text: &str, t: &[Tok<'_>], i: usize) -> bool {
    const AFTER: &[&str] = &[
        "uhr", "am", "pm", "a.m", "p.m", "h", "heure", "heures", "horas", "hora", "hrs", "o'clock", "часов", "часа", "час", "годин", "saat", "people", "persons", "personas", "personen", "personnes", "pessoas", "persone", "persoon",
        "osób", "osoby", "человек", "kişi", "orang", "người", "minutes", "minuten", "minutos", "minuti", "min", "km", "kg", "euro", "euros", "dollars",
    ];
    let rest = &text[t[i].range.end..];
    if rest.starts_with([':', '%', '€', '$']) || (rest.starts_with('.') && rest[1..].starts_with(|c: char| c.is_ascii_digit())) {
        return true;
    }
    gap(text, t, i) == Gap::Space && AFTER.contains(&t[i + 1].low.as_str())
}

const NUMBER_WORDS: &[&str] = &["no", "nr", "n", "nº", "n°", "nro", "num", "número", "numero", "numéro", "number", "nummer", "numer", "номер", "дом", "дома", "д", "будинок", "буд", "رقم", "नंबर", "नं", "نمبر", "nomor", "số", "číslo", "kapı", "เลขที่", "bil", "مبنى"];
const PARTICLES: &[&str] = &[
    "de", "la", "las", "los", "el", "del", "di", "della", "dei", "degli", "delle", "da", "das", "dos", "do", "du", "des", "le", "les", "van", "der", "den", "het", "von", "zum", "zur", "am", "an", "dem", "saint", "san", "santa", "st",
];
/// Words no street is named with.
const NOT_A_NAME: &[&str] = &[
    "a", "à", "ai", "to", "the", "of", "in", "on", "for", "at", "from", "and", "or", "by", "with", "minute", "minutes", "hour", "mile", "km", "y", "e", "o", "para", "per", "pour", "por", "con", "com", "com", "alle", "um", "ab", "und", "et", "i", "и", "в", "на", "к", "с", "w", "na", "z", "do",
    "ve", "va", "và", "dan", "di", "في", "الساعة", "على", "إلى", "में", "को", "पर", "से", "कल", "है", "ساعت", "در", "lúc", "ngày", "tới", "đến", "jam", "pukul",
];

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// "calle Flores 45", "8 rue des Lilas".
    NameAfter,
    /// "12 Elm Street".
    NameBefore,
    /// "Gül Sokak 15".
    NameThenNumber,
}

fn street_word(low: &str) -> Option<(Place, &'static str)> {
    use Place::*;
    const WORDS: &[(Place, &str, &[&str])] = &[
        (NameBefore, "en", &["street", "road", "avenue", "ave", "rd", "lane", "boulevard", "blvd", "drive", "court", "terrace", "crescent", "highway", "st", "dr", "ln", "ct", "way", "close", "parkway", "pkwy", "hwy", "square", "sq", "grove", "gardens", "mews", "circle", "trail"]),
        (NameAfter, "fr", &["rue", "chemin", "allée", "impasse", "quai", "route", "place"]),
        (NameAfter, "es", &["calle", "avenida", "avda", "carrera", "paseo", "plaza", "carretera", "colonia", "carrer"]),
        (NameAfter, "pt", &["rua", "travessa", "praça", "largo", "estrada", "alameda", "rúa"]),
        (NameAfter, "it", &["via", "viale", "piazza", "corso", "vicolo"]),
        (NameAfter, "pl", &["ulica", "ulicy", "ulicę", "ulicą", "ul", "aleja", "alei", "aleję", "osiedle", "osiedlu", "plac"]),
        (NameAfter, "cs", &["ulice", "ulici"]),
        (NameAfter, "ro", &["strada", "străzii", "bulevardul"]),
        (NameAfter, "ru", &["улица", "улице", "улицу", "улицы", "ул", "проспект", "проспекте", "переулок", "пер", "шоссе", "бульвар", "площадь", "набережная"]),
        (NameAfter, "uk", &["вулиця", "вулицю", "вулиці", "вул", "провулок"]),
        (NameAfter, "bg", &["булевард", "бул"]),
        (NameAfter, "vi", &["đường", "phố", "ngõ", "hẻm"]),
        (NameAfter, "id", &["jalan", "jln", "jl", "gang", "lorong"]),
        (NameAfter, "ar", &["شارع", "طريق"]),
        (NameAfter, "fa", &["خیابان", "کوچه"]),
        (NameAfter, "he", &["רחוב", "ברחוב", "לרחוב"]),
        (NameAfter, "el", &["οδός", "οδό", "οδού", "λεωφόρος"]),
        (NameThenNumber, "tr", &["sokak", "sokağı", "sokağa", "sok", "sk", "caddesi", "cadde", "cad", "bulvarı", "mahallesi"]),
        (NameThenNumber, "hu", &["utca", "út", "tér", "körút"]),
        (NameThenNumber, "de", &["straße", "strasse", "str", "allee", "platz", "gasse"]),
        (NameThenNumber, "nl", &["straat", "laan", "plein"]),
        (NameThenNumber, "hi", &["रोड", "मार्ग", "सड़क", "गली", "नगर", "कॉलोनी"]),
        (NameThenNumber, "en", &["gatvė", "gatvės", "iela", "ielā", "tänav", "cesta", "सोसायटी", "সড়ক", "রোড", "சாலை", "தெரு"]),
    ];
    WORDS.iter().find(|(_, _, w)| w.contains(&low)).map(|(p, l, _)| (*p, *l))
}

/// Street words that are everyday words too: only with a name in capitals after them.
const EVERYDAY: &[&str] = &["via", "place", "plaza", "route", "largo", "gang", "corso", "plac", "phố", "drive", "court", "way", "close", "square", "sq", "grove", "gardens", "circle", "trail", "طريق"];

/// "Lindenweg", "Kerkstraat", "Storgatan": the language of a street written as one word.
fn has_suffix(low: &str) -> Option<&'static str> {
    const ENDS: &[(&str, &[&str])] = &[
        ("de", &["straße", "strasse", "weg", "platz", "allee", "gasse", "damm", "ufer", "chaussee"]),
        ("nl", &["straat", "laan", "plein", "gracht", "kade", "dijk", "singel"]),
        ("sv", &["gatan", "vägen", "gränd"]),
        ("da", &["gade", "vej", "stræde"]),
        ("nb", &["gata", "veien", "gate"]),
        ("fi", &["katu", "kuja", "polku", "intie"]),
    ];
    const NONE: &[&str] = &["heimweg", "rückweg", "hinweg", "umweg", "parkplatz", "sitzplatz", "stellplatz", "arbeitsplatz", "fensterplatz", "spielplatz", "marktplatz", "stehplatz", "onderweg", "halfweg", "sportplatz", "campingplatz", "zeltplatz"];
    if NONE.contains(&low) {
        return None;
    }
    ENDS.iter().find(|(_, ends)| ends.iter().any(|e| low.ends_with(e) && low.chars().count() >= e.chars().count() + 3)).map(|(l, _)| *l)
}

/// What an address goes on with: a flat, a floor, a door, the name on the bell.
const UNITS: &[&str] = &[
    "apartment", "apt", "ste", "flat", "floor", "unit", "suite", "room", "building", "bldg", "piso", "puerta", "depto", "departamento", "apartamento", "apto", "andar", "bloco", "bloque", "escalera", "interno", "int", "citofono", "scala", "piano", "palazzina",
    "étage", "appartement", "appt", "bâtiment", "bât", "interphone", "escalier", "etage", "stock", "stiege", "tür", "wohnung", "hinterhaus", "klingel", "verdieping", "bel", "дом", "дома", "д", "квартира", "квартиру", "кв", "этаж", "подъезд", "корпус", "корп", "офис", "домофон",
    "будинок", "буд", "під'їзд", "поверх", "mieszkanie", "mieszkania", "m", "lok", "piętro", "klatka", "domofon", "byt", "patro", "daire", "kat", "blok", "apartman", "hộ", "căn", "tầng", "phòng", "lantai", "kamar", "blok", "rt", "rw", "unit", "شقة", "الطابق", "طابق", "مبنى", "عمارة", "واحد", "طبقه",
    "मकान", "फ्लैट", "मंजिल", "घर", "ชั้น", "ห้อง", "อาคาร", "דירה", "קומה", "våning", "lägenhet", "sal", "etasje", "kerros", "asunto", "emelet", "ajtó",
];

/// The end of an address whose words up to `end` (index after the last) are known,
/// with the flat, floor or bell that follows: "…, apartment 3", "…, дом 5, квартира 12".
fn with_units(text: &str, t: &[Tok<'_>], end: usize, to: usize) -> usize {
    let (mut end, mut to) = (end, to);
    while end < t.len() && end > 0 && gap(text, t, end - 1) != Gap::Stop {
        let (mut unit, mut told, mut i, mut last) = (false, false, end, None);
        while i < t.len() && (i == end || gap(text, t, i - 1) == Gap::Space) {
            let w = &t[i];
            let small = w.text.trim_start_matches('#').chars().next().is_some_and(char::is_numeric) && w.text.chars().count() <= 5;
            // "123 Main St #4".
            unit |= w.text.starts_with('#');
            let korean = small && w.text.ends_with(['동', '호', '층']);
            if UNITS.contains(&w.low.as_str()) || korean {
                unit = true;
                told |= korean;
            } else if NUMBER_WORDS.contains(&w.low.as_str()) {
            } else if small && !counts(text, t, i) {
                told = true;
            } else if unit && w.cap && w.text.chars().next().is_some_and(char::is_uppercase) {
                told = true;
            } else {
                break;
            }
            if unit && told {
                let len = number_in(w).unwrap_or(w.text.len());
                last = Some((i + 1, w.range.start + len));
            }
            i += 1;
        }
        match last {
            Some((e, b)) => (end, to) = (e, b),
            None => break,
        }
    }
    to
}

fn street_addresses(text: &str, t: &[Tok<'_>]) -> Vec<(Range<usize>, &'static str)> {
    let mut out: Vec<(Range<usize>, &'static str)> = Vec::new();
    // A house number from word `i` on, with a "no." before it: the word after it and its end.
    let number = |i: usize| -> Option<(usize, usize)> {
        let at = if t.get(i).is_some_and(|w| NUMBER_WORDS.contains(&w.low.as_str())) && gap(text, t, i) == Gap::Space { i + 1 } else { i };
        let w = t.get(at)?;
        let len = number_in(w)?;
        (!counts(text, t, at)).then_some((at + 1, w.range.start + len))
    };
    // Nothing follows it that it could count: "Via Roma, 2 pizze".
    let stands_alone = |i: usize| i >= t.len() || gap(text, t, i - 1) != Gap::Space || UNITS.contains(&t[i].low.as_str()) || NOT_A_NAME.contains(&t[i].low.as_str());
    for i in 0..t.len() {
        let w = &t[i];
        if out.last().is_some_and(|(r, _)| w.range.start < r.end) {
            continue;
        }
        let name = |j: usize| t[j].cap && number_in(&t[j]).is_none() && !NOT_A_NAME.contains(&t[j].low.as_str());
        if let Some(lang) = has_suffix(&w.low).filter(|_| w.cap && i + 1 < t.len() && gap(text, t, i) == Gap::Space) {
            if let Some((next, to)) = number(i + 1) {
                out.push((w.range.start..with_units(text, t, next, to), lang));
                continue;
            }
        }
        let Some((place, lang)) = street_word(&w.low) else {
            continue;
        };
        match place {
            Place::NameBefore => {
                // "2 visits St. Mary's", "5 pm Dr. Lee": a title before a name.
                let title = matches!(w.low.as_str(), "st" | "dr") && i > 0 && !t[i - 1].cap && w.cap && i + 1 < t.len() && gap(text, t, i) == Gap::Space && t[i + 1].cap && !UNITS.contains(&t[i + 1].low.as_str());
                let from = (1..=4usize).take_while(|k| *k <= i && gap(text, t, i - k) == Gap::Space && !NOT_A_NAME.contains(&t[i - k].low.as_str())).find(|k| number_in(&t[i - k]).is_some_and(|n| n == t[i - k].text.len()) && !counts(text, t, i - k)).filter(|k| !title && (!EVERYDAY.contains(&w.low.as_str()) || (1..*k).all(|n| t[i - n].cap)));
                let plain = EVERYDAY.contains(&w.low.as_str()) && !w.cap;
                if let Some(k) = from.filter(|k| *k >= 2 && !plain) {
                    out.push((t[i - k].range.start..with_units(text, t, i + 1, w.range.end), lang));
                } else if from.is_none() && !title && i + 1 < t.len() && !EVERYDAY.contains(&w.low.as_str()) {
                    // "Xingfu Road number 100", as another language's address is said in English.
                    let names = (1..=3usize).take_while(|k| *k <= i && gap(text, t, i - k) == Gap::Space && name(i - k)).count();
                    let numbered = NUMBER_WORDS.contains(&t[i + 1].low.as_str());
                    if let Some((next, to)) = number(i + 1).filter(|(next, _)| names > 0 && (numbered || gap(text, t, i) == Gap::Space && stands_alone(*next))) {
                        out.push((t[i - names].range.start..with_units(text, t, next, to), lang));
                    }
                }
            }
            Place::NameThenNumber => {
                let cased = w.text.chars().any(char::is_lowercase);
                let names = (1..=if cased { 3 } else { 1 }).take_while(|k| *k <= i && gap(text, t, i - k) == Gap::Space && name(i - k)).count();
                if names == 0 || gap(text, t, i) != Gap::Space && gap(text, t, i) != Gap::Comma {
                    continue;
                }
                if let Some((next, to)) = number(i + 1).filter(|(next, _)| gap(text, t, i) == Gap::Space || stands_alone(*next)) {
                    out.push((t[i - names].range.start..with_units(text, t, next, to), lang));
                }
            }
            Place::NameAfter => {
                // The 00 of "115.00 via Pix" is no house number, and an Italian one stands after the name.
                let first = i.checked_sub(1).filter(|j| gap(text, t, *j) == Gap::Space && number_in(&t[*j]).is_some_and(|n| n == t[*j].text.len()) && w.low != "via" && !in_a_number(text, t[*j].range.start));
                let mut j = i + 1;
                let mut named = None;
                while j < t.len() && j <= i + 5 && gap(text, t, j - 1) == Gap::Space && number_in(&t[j]).is_none() && !NUMBER_WORDS.contains(&t[j].low.as_str()) {
                    if name(j) {
                        named = Some(j);
                    } else if !PARTICLES.contains(&t[j].low.as_str()) {
                        break;
                    }
                    j += 1;
                }
                // "calle flores 45", typed without capitals.
                if named.is_none() && !EVERYDAY.contains(&w.low.as_str()) {
                    j = i + 1;
                    while j < t.len() && j <= i + 3 && gap(text, t, j - 1) == Gap::Space && number_in(&t[j]).is_none() && t[j].low.chars().count() >= 2 && !NOT_A_NAME.contains(&t[j].low.as_str()) {
                        named = Some(j);
                        j += 1;
                    }
                    if number(j).is_none() {
                        named = None;
                    }
                }
                let Some(named) = named else { continue };
                let after = if named + 1 == j && j < t.len() {
                    match gap(text, t, j - 1) {
                        // "via WhatsApp 2 pizze".
                        Gap::Space => number(j).filter(|(next, _)| !EVERYDAY.contains(&w.low.as_str()) || stands_alone(*next)),
                        Gap::Comma => number(j).filter(|(next, _)| *next == j + 2 || stands_alone(*next)),
                        Gap::Stop => None,
                    }
                } else {
                    None
                };
                let start = first.map_or(w.range.start, |f| t[f].range.start);
                match (after, first) {
                    (Some((next, to)), _) => out.push((start..with_units(text, t, next, to), lang)),
                    (None, Some(_)) => out.push((start..with_units(text, t, named + 1, t[named].range.end), lang)),
                    _ => {}
                }
            }
        }
    }
    out.extend(thai_addresses(text, t));
    out
}

/// Thai is written without spaces inside a phrase: the road starts in a word.
fn thai_addresses(text: &str, t: &[Tok<'_>]) -> Vec<(Range<usize>, &'static str)> {
    let mut out: Vec<(Range<usize>, &'static str)> = Vec::new();
    for (i, w) in t.iter().enumerate() {
        let Some(at) = ["บ้านเลขที่", "ถนน", "ซอย", "หมู่บ้าน"].iter().filter_map(|r| w.text.find(r)).min() else { continue };
        if out.last().is_some_and(|(r, _)| w.range.start < r.end) {
            continue;
        }
        let digit = |s: &str| s.chars().any(char::is_numeric);
        let head: usize = w.text[..at].chars().rev().take_while(|c| c.is_numeric() || *c == '/').map(char::len_utf8).sum();
        let before = i > 0 && head == 0 && at == 0 && gap(text, t, i - 1) == Gap::Space && number_in(&t[i - 1]).is_some();
        let start = if before { t[i - 1].range.start } else { w.range.start + at - head };
        let inner = w.text[at..].char_indices().filter(|(_, c)| c.is_numeric()).last().map(|(k, c)| k + c.len_utf8());
        let mut end = w.range.end;
        let mut told = before || head > 0;
        if i + 1 < t.len() && gap(text, t, i) == Gap::Space && number_in(&t[i + 1]).is_some() && !counts(text, t, i + 1) {
            end = t[i + 1].range.end;
            told = true;
            if i + 2 < t.len() && ["ถนน", "ซอย"].iter().any(|r| t[i + 2].text.starts_with(r)) {
                end = t[i + 2].range.end;
            }
        } else if inner.is_some() {
            told = true;
        }
        if told && digit(&text[start..end]) {
            out.push((start..end, "th"));
        }
    }
    out
}

fn korean_addresses(text: &str, t: &[Tok<'_>]) -> Vec<(Range<usize>, &'static str)> {
    const NOT_ROADS: &[&str] = &["바로", "따로", "서로", "새로", "그대로", "별로", "홀로", "스스로", "카드로", "전화로"];
    let mut out: Vec<(Range<usize>, &'static str)> = Vec::new();
    for i in 0..t.len().saturating_sub(1) {
        let w = t[i].text;
        let road = w.ends_with(['로', '길']) && !w.ends_with("으로") && !NOT_ROADS.contains(&w);
        if !(road && w.chars().all(|c| is_hangul(c) || c.is_ascii_digit()) && w.chars().count() >= 2 && gap(text, t, i) == Gap::Space) {
            continue;
        }
        let next = &t[i + 1];
        let digits = next.text.chars().take_while(|c| c.is_ascii_digit() || *c == '-').map(char::len_utf8).sum::<usize>();
        let rest = &next.text[digits..];
        let tail = ["번지", "호"].iter().find(|u| rest.starts_with(**u)).map_or(0, |u| u.len());
        if digits == 0 || !(rest.is_empty() || tail > 0 || ["에", "으로", "로", "입니다", "이에요", "이야", "이고", "인데"].iter().any(|u| rest == *u)) {
            continue;
        }
        let mut from = i;
        while from > 0 && gap(text, t, from - 1) == Gap::Space && t[from - 1].text.chars().count() >= 2 && t[from - 1].text.ends_with(['시', '도', '구', '군', '읍', '면', '동']) && t[from - 1].text.chars().all(is_hangul) {
            from -= 1;
        }
        let to = next.range.start + digits + tail;
        let to = if rest.len() == tail { with_units(text, t, i + 2, to) } else { to };
        out.push((t[from].range.start..to, "ko"));
    }
    out
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9FFF}' | '〇' | '々')
}
fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}')
}
fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}')
}

fn starts(c: &[char], at: usize, w: &str) -> bool {
    let mut n = at;
    w.chars().all(|x| {
        n += 1;
        c.get(n - 1) == Some(&x)
    })
}

/// A word for a road, an estate or a village at `i`: its length.
fn road_at(c: &[char], i: usize) -> Option<usize> {
    const ROADS: &[&str] = &["大道", "胡同", "新村", "小區", "小区", "社區", "社区", "花園", "花园", "大廈", "大厦", "大樓", "大楼", "公寓", "廣場", "广场", "路", "街", "道", "巷", "里", "村", "苑", "邨", "城", "町"];
    let w = ROADS.iter().find(|w| starts(c, i, w))?;
    (!(*w == "里" && i > 0 && c[i - 1] == '公')).then(|| w.chars().count())
}

/// The numbers after a road ("一段100號5樓", "3栋502", "1-2-3"): where they end.
fn numbers_after(c: &[char], from: usize) -> Option<usize> {
    const UNIT: &[&str] = &["丁目", "番地", "單元", "单元", "號", "号", "巷", "弄", "段", "樓", "楼", "層", "层", "室", "棟", "栋", "幢", "座", "戶", "户", "番", "階", "鄰", "期", "F"];
    let unit = |i: usize| UNIT.iter().find(|u| starts(c, i, u)).map(|u| (u.chars().count(), !matches!(*u, "段" | "期" | "巷" | "弄")));
    let mut k = from;
    if c.get(k).is_some_and(|x| "東西南北中东".contains(*x)) {
        k += 1;
    }
    let mut end = None;
    let mut told = false;
    loop {
        let mut p = k;
        while c.get(p).is_some_and(|x| *x == ' ') && p < k + 2 {
            p += 1;
        }
        if c.get(p).is_some_and(|x| matches!(x, '之' | '-' | '第' | 'の')) {
            p += 1;
        }
        let digits = c[p.min(c.len())..].iter().enumerate().take_while(|(n, x)| x.is_numeric() && !is_han(**x) || (**x == '-' || **x == '－') && *n > 0 && c.get(p + n + 1).is_some_and(|y| y.is_numeric())).count();
        let han = c[p.min(c.len())..].iter().take_while(|x| han_digit(**x).is_some() || matches!(x, '十' | '百')).count();
        let n = digits.max(han);
        if n == 0 || n > 9 {
            let door = end.is_some() && c.get(p).is_some_and(char::is_ascii_alphabetic);
            match unit(p + 1).filter(|_| door) {
                Some((len, _)) => {
                    k = p + 1 + len;
                    end = Some(k);
                    continue;
                }
                None => break,
            }
        }
        match unit(p + n) {
            Some((len, solid)) => {
                k = p + n + len;
                told |= solid;
                end = Some(k);
            }
            None if digits > 0 && !c.get(p + n).is_some_and(|x| "點点時时分月日年元塊块個个位人桶杯份天晚成倍%:：.".contains(*x) || *x == '~') => {
                k = p + n;
                if c.get(k).is_some_and(char::is_ascii_alphabetic) && !c.get(k + 1).is_some_and(char::is_ascii_alphanumeric) {
                    k += 1;
                }
                told = true;
                end = Some(k);
            }
            None => break,
        }
    }
    end.filter(|_| told)
}

/// Where the name of the road at `i` begins: after the word that leads to it.
fn name_start(c: &[char], i: usize) -> usize {
    const BEFORE: &[&str] = &[
        "到", "在", "是", "去", "往", "給", "给", "於", "的", "住", "約", "约", "找", "叫", "跟", "來", "来", "寄", "送", "問", "问", "從", "明天", "後天", "后天", "今天", "當天", "当天", "隔天", "上午", "下午", "中午", "晚上", "早上", "傍晚", "點", "点", "點前", "点前", "時前", "时前", "聽日", "听日", "下晝", "上晝",
        "今晚", "明晚", "明早", "週末", "周末", "地址", "住址", "住所", "は", "を", "に", "へ", "で", "が", "も", "と", "の", "から",
    ];
    let mut s = i;
    while s > 0 && i - s < 14 {
        let ch = c[s - 1];
        if !(is_han(ch) || is_kana(ch)) {
            return s;
        }
        if i - s >= 2 && BEFORE.iter().any(|w| w.chars().count() <= s && starts(c, s - w.chars().count(), w)) {
            return s;
        }
        s -= 1;
    }
    if s == 0 || !(is_han(c[s - 1]) || is_kana(c[s - 1])) { s } else { i.saturating_sub(6) }
}

fn han_addresses(text: &str) -> Vec<(Range<usize>, &'static str)> {
    let at: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let c: Vec<char> = text.chars().collect();
    if !c.iter().any(|x| is_han(*x)) {
        return Vec::new();
    }
    let lang = writing_of(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let road = road_at(&c, i).map(|n| (i, i + n)).or_else(|| {
            // 神南1丁目2-3, さいたま市南区5-6-7: a number straight after the name of a place.
            let block = c[i].is_numeric() && !is_han(c[i]) && i > 0 && (is_han(c[i - 1]) || is_kana(c[i - 1])) && !c[i - 1].is_numeric();
            let n = c[i..].iter().take_while(|x| x.is_ascii_digit()).count();
            let hyphens = c[i..].iter().take_while(|x| x.is_ascii_digit() || **x == '-').filter(|x| **x == '-').count();
            let district = c[name_start(&c, i)..i].iter().any(|x| "区市郡県府都町村".contains(*x));
            (block && n <= 3 && (starts(&c, i + n, "丁目") || (hyphens >= 1 && hyphens <= 3 && district))).then_some((i, i))
        });
        if let Some((name_end, from)) = road {
            let start = name_start(&c, name_end);
            if let Some(end) = numbers_after(&c, from).filter(|_| start < name_end) {
                let end = building_after(&c, end).unwrap_or(end);
                out.push((at[start]..at[end], lang));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// "…1-2-3 さくらビル301号室": the building and the room after a Japanese address.
fn building_after(c: &[char], from: usize) -> Option<usize> {
    let mut i = from;
    while c.get(i).is_some_and(|x| matches!(x, ' ' | '　' | 'の')) {
        i += 1;
    }
    let name = c[i..].iter().take(14).take_while(|x| is_han(**x) || is_kana(**x)).count();
    let digits = c[i + name..].iter().take(5).take_while(|x| x.is_ascii_digit()).count();
    let j = i + name + digits;
    let len = ["号室", "階", "号"].iter().find(|u| starts(c, j, u))?.chars().count();
    (i > from && digits > 0).then_some(j + len)
}

const ADDRESS_KEYS: &[(&str, &str)] = &[
    ("地址", ""), ("住址", ""), ("住所", "ja"), ("주소", "ko"), ("address", "en"), ("dirección", "es"), ("direccion", "es"), ("domicilio", "es"), ("adresse", "fr"), ("endereço", "pt"), ("morada", "pt"), ("indirizzo", "it"),
    ("adres", "nl"), ("adresa", "cs"), ("adresă", "ro"), ("adress", "sv"), ("osoite", "fi"), ("адрес", "ru"), ("عنوان", "ar"), ("آدرس", "fa"), ("כתובת", "he"), ("ที่อยู่", "th"), ("पता", "hi"), ("ঠিকানা", "bn"), ("முகவரி", "ta"),
    ("địa chỉ", "vi"), ("alamat", "id"), ("διεύθυνση", "el"),
];
/// They lead to an address only when one in letters and numbers follows.
const LEADS: &[&str] = &["送到", "寄到", "住在", "送去"];

/// What follows a word for "address", where no street was found in it.
fn keyed_addresses(text: &str, t: &[Tok<'_>], streets: &[Range<usize>]) -> Vec<(Range<usize>, &'static str)> {
    let mut out = Vec::new();
    let keys = ADDRESS_KEYS.iter().map(|(k, l)| (*k, *l, false)).chain(LEADS.iter().map(|k| (*k, "", true)));
    for (key, lang, lead) in keys {
        for (_, mut end) in key_hits(&lower_same_len(text), &[key]) {
            // The rest of the word where it bends (адресу, addresses).
            let bent = |c: char| c.is_alphabetic() && !is_han(c) && !is_kana(c) && !is_hangul(c) && !('\u{0E00}'..='\u{0E7F}').contains(&c);
            end += text[end..].chars().take_while(|c| bent(*c)).map(char::len_utf8).sum::<usize>();
            let (from, strong) = address_from(text, end);
            let rest = &text[from..];
            let len = rest.char_indices().find(|(i, c)| is_mark(*c) && !c.is_whitespace() && !(*c == '.' && rest[i + 1..].starts_with(|n: char| n.is_ascii_digit())) || *c == '\n').map_or(rest.len(), |(i, _)| i);
            let body = said_whole(&rest[..len]);
            if body.is_empty() || (lang == "hi" && ["कर", "लगा", "चल", "नहीं"].iter().any(|w| body.starts_with(w))) {
                continue;
            }
            let digit = body.chars().any(char::is_numeric);
            let first = body.chars().next().unwrap_or(' ');
            let asks = ["什麼", "什么", "哪", "嗎", "吗", "何", "どこ", "어디", "where", "what", "dónde", "où", "где", "कहाँ", "क्या", "أين", "ที่ไหน", "đâu", "mana"].iter().any(|w| body.to_lowercase().contains(w));
            let place = if lead {
                digit && first.is_ascii_alphabetic()
            } else {
                !asks && !first.is_lowercase() && ((strong && first.is_alphabetic()) || (digit && !tells_time(body)))
            };
            let to = from + body.len();
            if !place || streets.iter().any(|s| s.start < to + 40 && end <= s.start && !text[end..s.start].contains(['。', '\n', ';', '；']) || (from < s.end && s.start < to)) {
                continue;
            }
            let next = t.iter().position(|w| w.range.start >= to).unwrap_or(t.len());
            let to = with_units(text, t, next, to);
            out.push((from..to, if lang.is_empty() { writing_of(text) } else { lang }));
        }
    }
    out
}

/// `text` in lower case where that keeps every letter where it was.
pub(crate) fn lower_same_len(text: &str) -> String {
    text.chars().map(|c| {
        let mut low = c.to_lowercase();
        match (low.next(), low.next()) {
            (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
            _ => c,
        }
    }).collect()
}

/// After "address": the words that lead to it (is, :, 是, は), and whether one did.
fn address_from(text: &str, end: usize) -> (usize, bool) {
    const IS: &[&str] = &["is", "es", "est", "ist", "é", "è", "jest", "je", "er", "är", "on", "है", "हैं", "هو", "هي", "است", "là", "adalah", "ialah", "это", "este", "είναι", "va", "to"];
    let (mut at, mut strong) = (end, false);
    loop {
        let rest = &text[at..];
        let Some(c) = rest.chars().next() else { break };
        if c.is_whitespace() && c != '\n' {
            at += c.len_utf8();
        } else if matches!(c, ':' | '：' | '=' | '是' | '為' | '为' | 'は') || (matches!(c, '은' | '는') && at == end) {
            at += c.len_utf8();
            strong = true;
        } else if let Some(w) = IS.iter().find(|w| rest.get(..w.len()).is_some_and(|r| r.eq_ignore_ascii_case(w)) && rest[w.len()..].starts_with(char::is_whitespace)) {
            at += w.len();
            strong = true;
        } else if rest.starts_with("คือ") {
            at += "คือ".len();
            strong = true;
        } else {
            break;
        }
    }
    (at, strong)
}

/// `body` without the polite end of the sentence, or what comes after an "and".
fn said_whole(body: &str) -> &str {
    let mut b = body.trim_end();
    for joint in [" and ", " und ", " et ", " y ", " e ", " и ", " और ", " dan ", " và ", " en ", " och ", " og ", " ve ", " please", " por favor", " bitte"] {
        if let Some(i) = lower_same_len(b).find(joint) {
            b = &b[..i];
        }
    }
    for tail in ["でお願いします", "になります", "です", "だよ", "なので", "입니다", "이에요", "예요", "이야", "है", "ครับ", "ค่ะ"] {
        b = b.strip_suffix(tail).unwrap_or(b).trim_end();
    }
    b.trim_end()
}

/// The number in it is an hour.
fn tells_time(body: &str) -> bool {
    let c: Vec<char> = body.to_lowercase().chars().collect();
    (0..c.len()).any(|i| (c[i].is_numeric() || c[i] == '十' || han_digit(c[i]).is_some()) && (c.get(i + 1).is_some_and(|x| "點点時时시분:月日".contains(*x)) || [" uhr", " am", " pm", "pm", "am", "h "].iter().any(|w| starts(&c, i + 1, w))))
}

/// The language whose mark a text gets when nothing in the address tells.
fn writing_of(text: &str) -> &'static str {
    let has = |a: char, b: char| text.chars().any(|c| (a..=b).contains(&c));
    if text.chars().any(is_kana) {
        "ja"
    } else if text.chars().any(is_hangul) {
        "ko"
    } else if text.chars().any(is_han) {
        if text.chars().any(|c| "这给个们电话单号楼栋区园厦广场门送货后点说过还没请问吗时间东马车页".contains(c) && !"送".contains(c)) { "zh-CN" } else { "zh-TW" }
    } else if has('\u{0E00}', '\u{0E7F}') {
        "th"
    } else if has('\u{0600}', '\u{06FF}') {
        "ar"
    } else if has('\u{0590}', '\u{05FF}') {
        "he"
    } else if has('\u{0900}', '\u{097F}') {
        "hi"
    } else if has('\u{0980}', '\u{09FF}') {
        "bn"
    } else if has('\u{0B80}', '\u{0BFF}') {
        "ta"
    } else if has('\u{0370}', '\u{03FF}') {
        "el"
    } else if text.chars().any(|c| "іїєґІЇЄҐ".contains(c)) {
        "uk"
    } else if has('\u{0400}', '\u{04FF}') {
        "ru"
    } else {
        "en"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> (String, Vec<String>) {
        let mut m = Masker::default();
        let out = m.mask(text);
        (out, m.facts.iter().map(|f| f.value.clone()).collect())
    }

    /// The errands of the real calls (delivery-*): only the address goes, and
    /// everything before and after it stays.
    #[test]
    fn only_the_address_is_taken_out_and_the_rest_of_the_errand_stays() {
        for (task, want, value) in [
            ("跟水行叫五桶桶裝水，明天下午送到幸福路100號，舊的空桶有五個要收走。", "跟水行叫五桶桶裝水，明天下午送到〔地址〕，舊的空桶有五個要收走。", "幸福路100號"),
            ("幫我跟便當店訂明天中午的便當，排骨三個、雞腿兩個，十二點送到公司，幸福路100號5樓。", "幫我跟便當店訂明天中午的便當，排骨三個、雞腿兩個，十二點送到公司，〔地址〕。", "幸福路100號5樓"),
            ("幫我訂一個八吋的草莓蛋糕，後天下午三點前送到和平街20號，蛋糕上寫「媽媽生日快樂」。", "幫我訂一個八吋的草莓蛋糕，後天下午三點前送到〔地址〕，蛋糕上寫「媽媽生日快樂」。", "和平街20號"),
            ("幫我叫石油氣，聽日下晝送，太子道100號8樓B室，要一罐。", "幫我叫石油氣，聽日下晝送，〔地址〕，要一罐。", "太子道100號8樓B室"),
            ("给楼下送水站打电话，要两桶纯净水，明天上午送，地址是花园小区3栋502。", "给楼下送水站打电话，要两桶纯净水，明天上午送，地址是〔地址〕。", "花园小区3栋502"),
            ("明日の夕方6時に寿司の出前をお願いして。上にぎり4人前、住所はさくら町1-2-3です。", "明日の夕方6時に寿司の出前をお願いして。上にぎり4人前、住所は〔住所〕です。", "さくら町1-2-3"),
            ("내일 저녁 7시에 치킨 두 마리 배달시켜 줘. 후라이드 하나 양념 하나, 행복로 10, 101동 502호.", "내일 저녁 7시에 치킨 두 마리 배달시켜 줘. 후라이드 하나 양념 하나, 〔주소〕.", "행복로 10, 101동 502호"),
            ("모레 오전에 꽃다발 하나 배달 주문해 줘. 받는 사람은 이모, 주소는 사랑로 25. 5만원 정도로.", "모레 오전에 꽃다발 하나 배달 주문해 줘. 받는 사람은 이모, 주소는 〔주소〕. 5만원 정도로.", "사랑로 25"),
            ("गैस एजेंसी को फ़ोन करके एक सिलेंडर बुक कर दो, कल डिलीवरी चाहिए। पता है गांधी नगर, मकान नंबर 12।", "गैस एजेंसी को फ़ोन करके एक सिलेंडर बुक कर दो, कल डिलीवरी चाहिए। पता है 〔पता〕।", "गांधी नगर, मकान नंबर 12"),
            ("Order two large pepperoni pizzas and a Caesar salad for tomorrow at 6 pm, delivered to 12 Elm Street, apartment 3.", "Order two large pepperoni pizzas and a Caesar salad for tomorrow at 6 pm, delivered to 〔address〕.", "12 Elm Street, apartment 3"),
            ("Bestell bitte zwei Kisten Mineralwasser, Lieferung morgen Vormittag, Lindenweg 3.", "Bestell bitte zwei Kisten Mineralwasser, Lieferung morgen Vormittag, 〔Adresse〕.", "Lindenweg 3"),
            ("Pide tres garrafones de agua para mañana en la mañana, calle Flores 45, y que se lleven los vacíos.", "Pide tres garrafones de agua para mañana en la mañana, 〔dirección〕, y que se lleven los vacíos.", "calle Flores 45"),
            ("Commande un gâteau au chocolat pour dix personnes, livré après-demain à 16 h au 8 rue des Lilas.", "Commande un gâteau au chocolat pour dix personnes, livré après-demain à 16 h au 〔adresse〕.", "8 rue des Lilas"),
            ("Ordina quattro pizze margherita per domani sera alle otto, via Garibaldi 21, citofono Rossi.", "Ordina quattro pizze margherita per domani sera alle otto, 〔indirizzo〕.", "via Garibaldi 21, citofono Rossi"),
            ("Bestel bij de bloemist een boeket van 30 euro, morgen bezorgen op Kerkstraat 18.", "Bestel bij de bloemist een boeket van 30 euro, morgen bezorgen op 〔adres〕.", "Kerkstraat 18"),
            ("Zamów pięć worków pelletu na pojutrze, ulica Leśna 4, i zapytaj, czy wniosą do piwnicy.", "Zamów pięć worków pelletu na pojutrze, 〔adres〕, i zapytaj, czy wniosą do piwnicy.", "ulica Leśna 4"),
            ("Pede um botijão de gás pra amanhã de manhã, rua das Palmeiras 30.", "Pede um botijão de gás pra amanhã de manhã, 〔endereço〕.", "rua das Palmeiras 30"),
            ("Закажи две бутыли воды по 19 литров на завтра, улица Садовая, дом 5, квартира 12.", "Закажи две бутыли воды по 19 литров на завтра, 〔адрес〕.", "улица Садовая, дом 5, квартира 12"),
            ("Замов торт на два кілограми на післязавтра, доставка на вулицю Шевченка 10.", "Замов торт на два кілограми на післязавтра, доставка на 〔адреса〕.", "вулицю Шевченка 10"),
            ("Çiçekçiyi ara, yarın öğleden önce Gül Sokak 15'e bir orkide göndersinler.", "Çiçekçiyi ara, yarın öğleden önce 〔adres〕'e bir orkide göndersinler.", "Gül Sokak 15"),
            ("Gọi đặt 10 suất cơm trưa mai, giao 11 rưỡi tới 25 đường Hoa Sen.", "Gọi đặt 10 suất cơm trưa mai, giao 11 rưỡi tới 〔địa chỉ〕.", "25 đường Hoa Sen"),
            ("สั่งน้ำสองถัง ส่งพรุ่งนี้ที่ 25 ถนนสุขใจ เก็บถังเปล่าด้วย", "สั่งน้ำสองถัง ส่งพรุ่งนี้ที่ 〔ที่อยู่〕 เก็บถังเปล่าด้วย", "25 ถนนสุขใจ"),
        ] {
            let (out, values) = address(task);
            assert_eq!(out, want, "{task}");
            assert_eq!(values, [value], "{task}");
            assert_eq!(mask(&out), out, "marked once: {task}");
        }
    }

    /// A place, a time or a number that is no address of theirs stays.
    #[test]
    fn what_is_no_address_stays() {
        for task in [
            "請花店明天早上十點送一束向日葵到仁愛醫院住院部，收花的人是林阿姨，預算一千。",
            "約後天下午看房子，中山路那間兩房的，租金兩萬二。",
            "明天讓他們送到樓下，兩桶水",
            "问明天能不能送到。",
            "問一下你們店的地址在哪裡",
            "31號晚上去中山路那間餐廳，4位",
            "Ask the shop what their address is and until when they are open",
            "Reserve a table for 4 at the place on Main Street at 7 pm",
            "Der Pizzadienst soll morgen um 19 Uhr drei Pizzen bringen",
            "Auf dem Heimweg 3 Pizzen abholen",
            "Cena en la calle Flores a las 5",
            "Ordina via WhatsApp 2 pizze",
            "予約は明日の19時、4名で",
            "내일로 2명 예약해 줘, 카드로 결제",
            "Забронируй столик на 5 человек",
            "احجز طاولة لأربعة أشخاص الساعة 8",
            "उनका पता करो कि कल 5 बजे खुला है",
            "Book the birthday dinner for 8 on 2099-05-04",
        ] {
            assert_eq!(mask(task), task);
        }
    }

    #[test]
    fn a_date_of_birth_is_taken_out_beside_its_word() {
        for (task, value) in [
            ("幫我掛號，生日1990年5月4日，初診", "1990年5月4日"),
            ("Book me a check-up, my birthday is 1990-01-02, first visit", "1990-01-02"),
            ("Termin beim Zahnarzt, geboren am 4. Mai 1990, Neupatient", "4. Mai 1990"),
            ("Pide cita, fecha de nacimiento 4 de mayo de 1990, primera visita", "4 de mayo de 1990"),
            ("병원 예약해 줘, 생년월일 1990년 5월 4일, 초진", "1990년 5월 4일"),
            ("Запиши к врачу, дата рождения 04.05.1990, первый раз", "04.05.1990"),
        ] {
            let mut m = Masker::default();
            let out = m.mask(task);
            assert_eq!(m.facts, [Fact { kind: Kind::Birth, value: value.into() }], "{task}: {out}");
            assert!(!out.contains("1990") && out.contains(OPEN), "{out}");
            assert_eq!(out.matches([',', '，']).count(), task.matches([',', '，']).count(), "{out}");
        }
    }

    #[test]
    fn a_date_of_birth_is_found_as_people_write_it() {
        for (task, value) in [
            ("幫我掛號，生日民國79年5月4日，初診", "民國79年5月4日"),
            ("幫我掛號，79年5月4日生，初診", "79年5月4日"),
            ("幫我掛號，生日79/5/4，初診", "79/5/4"),
            ("帮我挂号，出生日期是一九九〇年五月四日，初诊", "一九九〇年五月四日"),
            ("Book me in, birthday 04/05/90, first visit", "04/05/90"),
            ("Book me in, born May 4, 90", "May 4, 90"),
            ("Book me in, DOB: 4 May 1990, first visit", "4 May 1990"),
            ("Book me in, 1990-05-04 is my birthday, first visit", "1990-05-04"),
            ("予約して、昭和55年5月4日生まれ、初診", "昭和55年5月4日"),
            ("병원 예약해 줘, 90년 5월 4일생, 초진", "90년 5월 4일"),
            ("Pide cita, nació el 4 de mayo de 1990, primera visita", "4 de mayo de 1990"),
            ("Prends rendez-vous, née le 4 mai 90, première visite", "4 mai 90"),
            ("Termin machen, geb. 4.5.90, Neupatient", "4.5.90"),
            ("Marca consulta, nascida em 04/05/1990, primeira vez", "04/05/1990"),
            ("Запиши, родилась 4 мая 1990, первый раз", "4 мая 1990"),
            ("จองคิว เกิดวันที่ 4 พฤษภาคม 2533", "4 พฤษภาคม 2533"),
            ("Đặt lịch, sinh ngày 4 tháng 5 năm 1990, lần đầu", "4 tháng 5 năm 1990"),
            ("احجز موعدا، تاريخ الميلاد 4 مايو 1990", "4 مايو 1990"),
        ] {
            let mut m = Masker::default();
            let out = m.mask(task);
            assert_eq!(m.facts, [Fact { kind: Kind::Birth, value: value.into() }], "{task}: {out}");
        }
        let soon = (chrono::Local::now() + chrono::Duration::days(20)).format("%Y-%m-%d").to_string();
        for task in [
            format!("生日聚餐{soon}，8位"),
            format!("Birthday {soon}, a table for 8"),
            "5月4日生日聚餐，8位".into(),
            "生日蛋糕一個，5月4日下午3點取".into(),
            "Birthday party on May 4 for 20 people".into(),
            "Tisch zum Geburtstag am 24.12. um 19 Uhr, 4 Personen".into(),
            "2杯生啤酒，5月4日7點，4位".into(),
            "Reserva para el cumpleaños de Ana, 4 personas a las 9".into(),
            "Book 04/05 at 7:30 for 90 minutes".into(),
        ] {
            assert_eq!(mask(&task), task);
        }
    }

    /// However it is said on the call: without the year, in the other order, in words.
    #[test]
    fn a_date_of_birth_is_covered_however_it_is_said() {
        let far = chrono::Local::now().date_naive() + chrono::Duration::days(150);
        let (m, d) = (chrono::Datelike::month(&far), chrono::Datelike::day(&far));
        let own = |v: String| [Fact { kind: Kind::Birth, value: v }];
        let months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let name = months[m as usize - 1];
        for (value, said) in [
            (format!("民國79年{m}月{d}日"), format!("他是{m}月{d}日")),
            (format!("79年{m}月{d}日"), format!("1990年{m}月{d}號")),
            (format!("1990-{m:02}-{d:02}"), format!("It is {name} {d}, thank you")),
            (format!("1990-{m:02}-{d:02}"), format!("It is {name} {d}th, 1990")),
            (format!("{d:02}/{m:02}/90"), format!("{d} {name} 1990")),
            (format!("{name} {d}, 90"), format!("{m}/{d}/1990")),
            (format!("昭和55年{m}月{d}日"), format!("1980年{m}月{d}日です")),
            (format!("90년 {m}월 {d}일"), format!("{m}월 {d}일입니다")),
            (format!("{d}.{m}.1990"), format!("{d}.{m}.90")),
            (format!("{d}/{m}/1990"), format!("ngày {d} tháng {m}")),
        ] {
            let out = cover(&said, &own(value.clone()));
            assert!(out.contains(OPEN) && !out.contains(&d.to_string()) && !out.contains("19"), "{value}: {said}: {out}");
        }
        let near = chrono::Local::now().date_naive() + chrono::Duration::days(10);
        let (m, d) = (chrono::Datelike::month(&near), chrono::Datelike::day(&near));
        for plain in [format!("約{m}月{d}日下午三點"), "一共1990元".into(), "3點半，4位".into(), "Room 1990".replace("1990", "19")] {
            assert_eq!(cover(&plain, &own(format!("1990年{m}月{d}日"))), plain);
        }
    }

    #[test]
    fn a_street_written_short_is_an_address_and_a_saint_or_a_doctor_is_none() {
        for (task, value) in [
            ("Two pizzas, deliver to 123 Main St, Apt 4", "123 Main St, Apt 4"),
            ("Two pizzas to 45 Oak Dr. by noon", "45 Oak Dr"),
            ("Two pizzas to 7 Maple Ln, unit 3, please", "7 Maple Ln, unit 3"),
            ("Two pizzas to 9 Kings Way at noon", "9 Kings Way"),
            ("Two pizzas to 3 Orchard Close at noon", "3 Orchard Close"),
            ("Two pizzas to 1200 Sunset Blvd #14, cash", "1200 Sunset Blvd #14"),
            ("two pizzas to 123 main st, no onions", "123 main st"),
            ("Bring it to Xingfu Road number 100, please", "Xingfu Road number 100"),
        ] {
            assert_eq!(address(task).1, [value], "{task}: {}", address(task).0);
        }
        for task in [
            "Ask St. Mary's Hospital if Dr. Lee is in on 4 May",
            "Book 2 visits with Dr. Lee at 5 pm",
            "Table for 4 people at St. James Tavern",
            "At 7 pm Dr. Smith calls",
            "They are 5 minutes from Main St",
            "Ask 3 shops on the way to close early",
            "Room for 2 nights near Times Square",
        ] {
            assert_eq!(mask(task), task);
        }
    }

    #[test]
    fn an_answer_that_is_no_address_is_not_made_one() {
        let kept = |question: &str, text: &str| Masker::default().answer(text, question, &["公司".into(), "家裡".into()]);
        for (question, answer) in [
            ("地址是幸福路附近，對嗎？", "對"),
            ("Is the address right?", "Yes, that's fine"),
            ("要送到公司還是家裡的地址？", "公司"),
            ("What is the email address?", "alex at example dot com"),
            ("¿La dirección es correcta?", "No, gracias"),
            ("What time should they come?", "At 7:30, 4 people"),
            ("住所はこれでいいですか？", "はい"),
        ] {
            assert_eq!(kept(question, answer), answer, "{question}");
        }
        assert_eq!(kept("送到哪裡？", "幸福路100號，總共830元可以"), "〔地址〕，總共830元可以");
    }

    /// The call hears the values, in its own language's marks; one the owner
    /// replaced on the card is left out, and one not at hand is asked for.
    #[test]
    fn the_call_is_told_what_the_marks_stand_for() {
        for (task, lang, m, value) in [
            ("送到幸福路100號", Lang::En, "〔address〕", "幸福路100號"),
            ("ulica Leśna 4", Lang::De, "〔Adresse〕", "ulica Leśna 4"),
            ("12 Elm Street", Lang::Ja, "〔住所〕", "12 Elm Street"),
            ("calle Flores 45", Lang::Es, "〔dirección〕", "calle Flores 45"),
            ("さくら町1-2-3", Lang::Ko, "〔주소〕", "さくら町1-2-3"),
        ] {
            let mut masker = Masker::default();
            let masked = masker.mask(task);
            assert!(!masked.contains(value));
            let script = for_call(&format!("What to get done: {masked}\n"), &masker.facts, lang);
            assert!(script.contains(&format!("- {m}: {value}\n")) && script.matches(m).count() == 2, "{script}");
        }
        let mut masker = Masker::default();
        masker.mask("送到幸福路100號");
        let changed = masker.mask("送到和平街20號");
        assert_eq!(changed, "送到〔地址 2〕");
        let script = for_call(&changed, &masker.facts, Lang::ZhTw);
        assert!(script.contains("和平街20號") && !script.contains("幸福路"), "{script}");
        // The model that put it in the call's language lost the mark.
        assert!(for_call("Bring it tomorrow", &masker.facts, Lang::En).contains("幸福路100號"));
        let gone = for_call("送到〔地址〕", &[], Lang::ZhTw);
        assert!(gone.contains("ask_owner") && !gone.contains("is known"), "{gone}");
        assert_eq!(for_call("no mark", &[], Lang::En), "no mark");
    }

    #[test]
    fn what_was_said_of_an_address_is_covered() {
        for (own, said, want) in [
            ("幸福路100號5樓", "接聽：請送到幸福路一百號五樓，謝謝", "接聽：請送到〔地址〕，謝謝"),
            ("和平街20號2樓", "對方：收到，和平街 20 號 2 樓，明天九點", "對方：收到，〔地址〕，明天九點"),
            ("12 Elm Street, apartment 3", "AI: To 12 Elm Street, apartment 3, please.", "AI: To 〔address〕, please."),
            ("ulica Leśna 4", "AI: Ulica Leśna cztery.", "AI: 〔address〕 cztery."),
            ("улица Садовая, дом 5, квартира 12", "улица Садовая, дом 5, квартира 12, верно?", "〔адрес〕, верно?"),
            ("행복로 10, 101동 502호", "행복로 10, 101동 502호 맞으시죠?", "〔주소〕 맞으시죠?"),
        ] {
            let f = [Fact { kind: Kind::Address, value: own.into() }];
            assert_eq!(cover(said, &f), want);
        }
        let birth = [Fact { kind: Kind::Birth, value: "1990-05-04".into() }];
        assert_eq!(cover("生日是1990年5月4日，對嗎", &birth), "生日是〔生日〕，對嗎");
        for plain in ["The street is closed, use the main door", "明天下午三點，共830元", "Montag um 12 Uhr", "五個空桶一起收"] {
            assert_eq!(cover(plain, &[Fact { kind: Kind::Address, value: "12 Main Street".into() }, Fact { kind: Kind::Address, value: "幸福路100號".into() }]), plain);
        }
        assert!(!format!("{:?}", birth[0]).contains("1990"));
    }

    /// delivery-pl-01: "Aha, na ulicę Wiślaną!" was answered with "Pasuje".
    #[test]
    fn an_address_said_back_wrong_is_noticed() {
        let own = |v: &str| [Fact { kind: Kind::Address, value: v.into() }];
        for (address, before, theirs, reply) in [
            ("ulica Leśna 4", "Ulica Leśna cztery.", "Aha, na ulicę Wiślaną! Pięć worków to będzie 130 złotych.", "To zamówienie musi zostać potwierdzone."),
            ("幸福路100號", "送到幸福路一百號", "好，幸福路10號，明天下午", "對，謝謝您"),
            ("和平街20號", "請送到和平街20號", "好的，平安街20號對嗎", "對的"),
            ("Lindenweg 3", "Bitte in den Lindenweg 3.", "Gut, Birkenstraße 3, morgen Vormittag.", "Ja, danke."),
            ("12 Elm Street", "To 12 Elm Street, please.", "Okay, 12 Oak Street, tomorrow at six.", "Yes, thank you."),
            ("calle Flores 45", "Es en la calle Flores 45.", "Muy bien, calle Flores 54, mañana.", "Sí, gracias."),
        ] {
            assert_eq!(said_back_wrong(theirs, reply, before, &own(address)).as_deref(), Some(address), "{theirs}");
            assert_eq!(said_back_wrong(theirs, before, before, &own(address)), None, "said right already: {theirs}");
            assert_eq!(said_back_wrong(before, reply, before, &own(address)), None, "said back right: {before}");
            assert_eq!(said_back_wrong(theirs, reply, "", &own(address)), None, "never given: {theirs}");
        }
        assert_eq!(said_back_wrong("Dobrze, na Leśnej 4, jutro.", "Tak, dziękuję.", "Ulica Leśna 4", &own("ulica Leśna 4")), None);
    }
}
