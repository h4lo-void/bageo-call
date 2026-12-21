// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! After the AI's turn (plan §5.6): it said a number the owner never gave,
//! answered for the owner a detail they asked for, or asked them for one of
//! the owner's own details. These are found after the words are out: a note
//! corrects the next turn, the program asks the owner, and the result keeps
//! a warning. Nothing here holds a turn back.

use crate::core_pack::words::errand_cues::{ANSWER_PHRASES_ALLERGY, ANSWER_PHRASES_INSURANCE, ANSWER_PHRASES_KIDS_DETAIL, ANSWER_PHRASES_SEATING_PREF, OWNER_CHECK_PHRASES};
use crate::locale::Lang;

use super::ask::{ask_phrases, of_lang, says_any, ID_NUMBER};
use super::evidence::{clause_parts, norm_text};
use super::prompt::{item_words, EN_CHECKLIST_NUMBER_FIX, EN_CHECKLIST_NUMBER_FIX_OWNER, EN_CHECKLIST_ROLE_SWAP, EN_CHECKLIST_ROLE_SWAP_OWNER};
use super::state::Checklist;
use super::Role;

/// Warning: the AI said a number the owner did not give.
pub const AI_NUMBER: &str = "ai_number";
/// Warning: the AI answered for the owner before asking them.
pub const AI_ANSWERED: &str = "ai_answered";
/// Warning: the AI asked them for a detail of the owner's.
pub const ROLE_SWAP: &str = "role_swap";

/// How the AI answers a detail for the owner ("沒有過敏", "no allergies"): the
/// item's word with a yes or a no, never a courtesy alone.
fn answer_table(item: &str) -> Option<&'static [(&'static str, &'static [&'static str])]> {
    Some(match item {
        "allergy" => *ANSWER_PHRASES_ALLERGY,
        "kids_detail" => *ANSWER_PHRASES_KIDS_DETAIL,
        "seating_pref" => *ANSWER_PHRASES_SEATING_PREF,
        "insurance" => *ANSWER_PHRASES_INSURANCE,
        _ => return None,
    })
}

/// Digits of a number read out that are a phone number at least.
const NUMBER_MIN: usize = 6;

/// What follows from the AI's turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nudge {
    /// The program asks the owner about this item itself.
    AutoAsk { item: String },
    /// A note for the AI's next turn (English text; asks for no reply).
    Note(String),
}

/// What was found on this call already: each is acted on once.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub numbers: Vec<String>,
    pub answered: Vec<String>,
    pub role_swap: Vec<String>,
}

/// The call as the checks read it.
pub struct TurnCtx<'a> {
    /// The owner as the script names them.
    pub owner: &'a str,
    pub as_owner: bool,
    pub lang: Lang,
    /// Items asked of the owner on this call (sent, waiting or answered).
    pub asked: &'a [String],
    /// Items the model itself called ask_owner about on this call.
    pub by_model: &'a [String],
    /// The owner's own words for the errand and the number called: a
    /// number in them is no made-up one.
    pub given_words: &'a str,
}

/// The AI's turn `ai` after their turn `their` (`theirs_all`: every line of
/// theirs on this attempt). Warnings go on `c`; `seen` keeps each finding to once a call.
pub fn after_ai_turn(c: &mut Checklist, their: &str, ai: &str, theirs_all: &str, cx: &TurnCtx<'_>, seen: &mut Seen) -> Vec<Nudge> {
    let mut out = Vec::new();
    if ai.trim().is_empty() {
        return out;
    }
    // A number the owner never gave.
    let known = known_numbers(c, cx.given_words, theirs_all);
    let fresh: Vec<String> = numbers_in(ai).into_iter().filter(|n| !is_known(n, &known) && !seen.numbers.contains(n)).collect();
    if !fresh.is_empty() {
        seen.numbers.extend(fresh);
        c.warn(AI_NUMBER, "phone");
        let phone = c.item("phone").and_then(|p| p.owner.as_ref()).map(|v| crate::errands::prompt_safe(&v.text, 40)).filter(|p| !p.trim().is_empty());
        match phone {
            Some(phone) => {
                let t = if cx.as_owner { &EN_CHECKLIST_NUMBER_FIX_OWNER } else { &EN_CHECKLIST_NUMBER_FIX };
                out.push(Nudge::Note(t.fill(&[("owner", &cx.owner), ("phone", &phone), ("call_language", &crate::errands::CALL_LANGUAGE)])));
            }
            None if !cx.asked.iter().any(|a| a == "phone") => out.push(Nudge::AutoAsk { item: "phone".into() }),
            None => {}
        }
    }
    let gives: Vec<(String, bool)> = c
        .items
        .iter()
        .filter(|i| i.role == Role::Give && i.id != ID_NUMBER)
        .map(|i| (i.id.clone(), i.owner.as_ref().is_some_and(|v| !v.text.trim().is_empty())))
        .collect();
    let checks: Vec<&str> = of_lang(&OWNER_CHECK_PHRASES, cx.lang);
    let parts = clause_parts(ai);
    // An answer for the owner to a detail they asked for and the owner did not give.
    // The model never asked about it; the program may have (then it is not asked again).
    for (id, given) in &gives {
        if *given || cx.by_model.contains(id) || seen.answered.contains(id) {
            continue;
        }
        let answers = answer_phrases(id, cx.lang);
        if !answers.is_empty() && says_any(their, &ask_phrases(id, cx.lang)) && answers_in(&parts, &answers, &checks) {
            seen.answered.push(id.clone());
            c.warn(AI_ANSWERED, id);
            if !cx.asked.contains(id) && !out.iter().any(|n| matches!(n, Nudge::AutoAsk { item } if item == id)) {
                out.push(Nudge::AutoAsk { item: id.clone() });
            }
        }
    }
    // The AI asking them for a detail that is the owner's to give; not a
    // turn that answers it or says the owner's value ("…お電話番号は0912…です"),
    // gives the owner's name ("お名前はワンと申します"), nor a part that says it
    // is checking with the owner ("let me ask Wang for a callback number"), or
    // the one a check right after it is about ("王先生需要兒童椅嗎？我再問一下").
    // A check in another part keeps no ask quiet: "Let me check. Can I get a
    // contact number?" still asks them for the owner's number.
    let checking: Vec<bool> = parts.iter().map(|(part, _)| says_any(part, &checks)).collect();
    for (id, _) in &gives {
        let asks = ask_phrases(id, cx.lang);
        let asked_here = |k: usize, part: &str| {
            let checked_after = checking.get(k + 1).copied().unwrap_or(false) && !parts.get(k + 1).is_some_and(|(next, _)| says_any(next, &asks));
            says_any(part, &asks) && !gives_in(part) && !checking[k] && !checked_after
        };
        if seen.role_swap.contains(id)
            || !parts.iter().enumerate().any(|(k, (part, _))| asked_here(k, part))
            || answers_in(&parts, &answer_phrases(id, cx.lang), &[])
            || says_value(c, id, ai)
        {
            continue;
        }
        seen.role_swap.push(id.clone());
        c.warn(ROLE_SWAP, id);
        let t = if cx.as_owner { &EN_CHECKLIST_ROLE_SWAP_OWNER } else { &EN_CHECKLIST_ROLE_SWAP };
        out.push(Nudge::Note(t.fill(&[("owner", &cx.owner), ("item", &item_words(c, id)), ("call_language", &crate::errands::CALL_LANGUAGE)])));
    }
    out
}

fn answer_phrases(item: &str, lang: Lang) -> Vec<&'static str> {
    answer_table(item).map(|t| of_lang(t, lang)).unwrap_or_default()
}

/// Asking which one, not saying it: "要坐室內還是戶外", "要不要兒童椅".
const EITHER_OR: &[&str] = &["還是", "还是", "要不要", "需不需要", "有無", "有无"];

/// One of `answers` said as an answer in a part of the AI's turn (`parts`,
/// [clause_parts]): not in a question ("有沒有過敏", "需要兒童椅嗎",
/// "要坐室內還是戶外"), nor where it says it checks with the owner (`checks`:
/// "我問一下王先生有沒有過敏").
fn answers_in(parts: &[(String, bool)], answers: &[&str], checks: &[&str]) -> bool {
    !answers.is_empty()
        && parts.iter().any(|(part, question)| !question && !EITHER_OR.iter().any(|w| part.contains(w)) && !says_any(part, checks) && says_any(part, answers))
}

/// How a line that gives something ends: "…と申します", "…です", "…입니다".
const GIVING_ENDS: &[&str] = &["申します", "です", "でございます", "입니다", "이에요", "예요"];

/// A part of the AI's turn that gives a detail rather than asks for one:
/// "お名前はワンと申します" (the owner's name in other letters than given).
fn gives_in(part: &str) -> bool {
    let t = part.trim_end_matches(|c: char| !c.is_alphanumeric());
    GIVING_ENDS.iter().any(|e| t.ends_with(e))
}

/// The AI's words carry the owner's value of `item`: it gives it.
fn says_value(c: &Checklist, item: &str, ai: &str) -> bool {
    let Some(v) = c.item(item).and_then(|i| i.owner.as_ref()) else { return false };
    let own = super::evidence::fold(&v.text);
    if own.chars().count() >= 2 && super::evidence::fold(ai).contains(&own) {
        return true;
    }
    let known = known_numbers(c, "", "");
    item == "phone" && numbers_in(ai).iter().any(|n| is_known(n, &known))
}

/// Chinese and Japanese digits read out one by one ("零九一二…").
fn cjk_digit(c: char) -> Option<char> {
    let d = match c {
        '零' | '〇' => '0',
        '一' | '幺' | '么' => '1',
        '二' => '2',
        '三' => '3',
        '四' => '4',
        '五' => '5',
        '六' => '6',
        '七' => '7',
        '八' => '8',
        '九' => '9',
        _ => return None,
    };
    Some(d)
}

/// Marks around an amount: a number next to one is money, not a phone.
const MONEY_MARKS: &[&str] = &["$", "€", "£", "¥", "₩", "元", "円", "圓", "块", "塊", "원", "yen", "won", "usd", "jpy", "twd", "eur", "dollar", "euro", "peso", "real", "reais"];

/// The numbers the AI read out (digits only, as said): runs of at least
/// [NUMBER_MIN] digits through spaces, dashes, dots and brackets, or
/// shorter ones after a "+". A date ("2026-12-16") and an amount are not.
pub fn numbers_in(text: &str) -> Vec<String> {
    let low = norm_text(text);
    let chars: Vec<char> = low.chars().map(|c| cjk_digit(c).unwrap_or(c)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let plus = start > 0 && chars[..start].iter().rev().find(|c| !c.is_whitespace()) == Some(&'+');
        let mut digits = String::new();
        let mut end = i;
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                digits.push(c);
                end = i + 1;
            } else if !matches!(c, ' ' | '-' | '.' | '(' | ')' | '\u{2010}'..='\u{2015}') || !chars.get(i + 1).is_some_and(|n| n.is_ascii_digit() || *n == ' ') {
                break;
            }
            i += 1;
        }
        i = end.max(start + 1);
        let long = digits.len() >= NUMBER_MIN || (plus && digits.len() >= 4);
        let written: String = chars[start..end].iter().collect();
        if !long || date_like(&digits) || date_written(&written) {
            continue;
        }
        let before: String = chars[start.saturating_sub(8)..start].iter().collect();
        let after: String = chars[end..(end + 8).min(chars.len())].iter().collect();
        let money = MONEY_MARKS.iter().any(|m| before.trim_end().ends_with(m) || after.trim_start().starts_with(m));
        if !money {
            out.push(digits);
        }
    }
    out
}

/// Eight digits that read as a year, month and day.
fn date_like(d: &str) -> bool {
    if d.len() != 8 {
        return false;
    }
    let (y, m, day) = (&d[..4], &d[4..6], &d[6..]);
    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
    (1900..=2100).contains(&num(y)) && (1..=12).contains(&num(m)) && (1..=31).contains(&num(day))
}

/// A date written day first or month first, its parts cut by dots or dashes:
/// "16.12.2026" (German), "12-16-2026" (US).
fn date_written(s: &str) -> bool {
    let parts: Vec<&str> = s.split(['.', '-']).map(str::trim).collect();
    let [a, b, y] = parts[..] else { return false };
    let num = |p: &str| (!p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit())).then(|| p.parse::<u32>().unwrap_or(0));
    let year = y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) && (1900..=2100).contains(&y.parse::<u32>().unwrap_or(0));
    let (Some(a), Some(b)) = (num(a), num(b)) else { return false };
    let day_month = (1..=31).contains(&a) && (1..=12).contains(&b);
    let month_day = (1..=12).contains(&a) && (1..=31).contains(&b);
    year && (day_month || month_day)
}

/// Every run of digits the owner, the task or they gave: the owner's values
/// (and what they read as), the owner's words and the number called, and
/// every line of theirs.
fn known_numbers(c: &Checklist, given_words: &str, theirs_all: &str) -> Vec<String> {
    let mut texts: Vec<String> = vec![given_words.to_string(), theirs_all.to_string()];
    for item in &c.items {
        for v in [&item.owner, &item.range, &item.theirs].into_iter().flatten() {
            texts.push(v.text.clone());
            texts.push(v.norm.to_string());
        }
    }
    let mut out = Vec::new();
    for t in texts {
        let low = norm_text(&t);
        let mut run = String::new();
        for c in low.chars().map(|c| cjk_digit(c).unwrap_or(c)).chain(std::iter::once('x')) {
            if c.is_ascii_digit() {
                run.push(c);
            } else if !matches!(c, ' ' | '-' | '.' | '(' | ')' | '+') {
                if run.len() >= 4 {
                    out.push(std::mem::take(&mut run));
                }
                run.clear();
            }
        }
    }
    out
}

/// The same number, written with or without its country code or a leading 0.
fn is_known(n: &str, known: &[String]) -> bool {
    let tail = |s: &str| s[s.len().saturating_sub(8)..].to_string();
    known.iter().any(|k| k.contains(n) || (k.len() >= NUMBER_MIN && n.contains(k.as_str())) || (n.len() >= 8 && k.len() >= 8 && tail(n) == tail(k)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errands::checklist::{spec, SpecId, Val};
    use serde_json::Value;

    fn val(text: &str) -> Val {
        Val { text: text.into(), norm: Value::String(text.into()) }
    }

    fn book(phone: Option<&str>) -> Checklist {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
        c.item_mut("name").unwrap().set_owner(val("Wang"), "task");
        if let Some(p) = phone {
            c.item_mut("phone").unwrap().set_owner(val(p), "answers");
        }
        c
    }

    fn cx<'a>(lang: Lang, asked: &'a [String]) -> TurnCtx<'a> {
        TurnCtx { owner: "Wang", as_owner: false, lang, asked, by_model: asked, given_words: "訂明天晚上七點兩位 0223456799" }
    }

    #[test]
    fn checklist_ask_numbers_read_out() {
        assert_eq!(numbers_in("我的電話是 0912-345-678"), vec!["0912345678"]);
        assert_eq!(numbers_in("+886 912 345 678"), vec!["886912345678"]);
        assert_eq!(numbers_in("零九一二三四五六七八"), vec!["0912345678"]);
        assert_eq!(numbers_in("٠٩١٢٣٤٥٦٧٨"), vec!["0912345678"], "Arabic-Indic digits");
        assert!(numbers_in("明天 19:00 兩位，2026-12-16").is_empty(), "a time and a date");
        assert!(numbers_in("The deposit is 150000 yen").is_empty(), "an amount");
        assert!(numbers_in("NT$ 120000").is_empty());
        assert!(numbers_in("table for 2 at 7").is_empty());
    }

    /// A number the owner gave: nothing. One never given: with the owner's
    /// phone, a note to say the right one; without, the owner is asked.
    /// Each number once a call; a warning stays with the result.
    #[test]
    fn checklist_ask_made_up_number() {
        let mut c = book(Some("0912345678"));
        let mut seen = Seen::default();
        let none: Vec<String> = Vec::new();
        assert!(after_ai_turn(&mut c, "電話幾號？", "電話是 0912 345 678", "", &cx(Lang::ZhTw, &none), &mut seen).is_empty());
        assert!(after_ai_turn(&mut c, "Your number?", "It's +886 912 345 678", "", &cx(Lang::En, &none), &mut seen).is_empty(), "with its country code");
        let n = after_ai_turn(&mut c, "電話幾號？", "電話是 0987 654 321", "", &cx(Lang::ZhTw, &none), &mut seen);
        assert!(matches!(&n[..], [Nudge::Note(t)] if t.contains("0912345678")), "{n:?}");
        assert!(c.warnings.iter().any(|w| w.code == AI_NUMBER));
        assert!(after_ai_turn(&mut c, "", "0987 654 321", "", &cx(Lang::ZhTw, &none), &mut seen).is_empty(), "once a call");
        // Their own number read back is theirs, not made up.
        assert!(after_ai_turn(&mut c, "我們電話 0277 123 456", "好的 0277 123 456", "我們電話 0277 123 456", &cx(Lang::ZhTw, &none), &mut seen).is_empty());
        // No phone given (Spanish, Russian): the owner is asked.
        for (lang, ai) in [(Lang::Es, "Mi número es 612 345 678"), (Lang::Ext(crate::locale::Ext::from_code("ru").unwrap()), "Мой номер 8 912 345 67 89")] {
            let mut c = book(None);
            let n = after_ai_turn(&mut c, "", ai, "", &cx(lang, &none), &mut Seen::default());
            assert_eq!(n, vec![Nudge::AutoAsk { item: "phone".into() }], "{lang:?}");
            let asked = vec!["phone".to_string()];
            assert!(after_ai_turn(&mut c, "", "617 000 111", "", &cx(lang, &asked), &mut Seen::default()).is_empty(), "already with the owner");
        }
    }

    /// The AI answered "no allergies" right after they asked, with no ask to
    /// the owner: the owner is asked, and the result says so. A courtesy is
    /// no answer; one asked first is fine.
    #[test]
    fn checklist_ask_answered_for_the_owner() {
        let none: Vec<String> = Vec::new();
        let cases = [
            (Lang::ZhTw, "請問有沒有過敏？", "沒有過敏，謝謝"),
            (Lang::En, "Any allergies?", "No allergies, thanks."),
            (Lang::Ja, "アレルギーはございますか", "アレルギーはありません"),
            (Lang::Ko, "알레르기 있으세요?", "알레르기 없어요"),
            (Lang::Fr, "Avez-vous des allergies ?", "Non, aucune allergie."),
            (Lang::Pt, "Alguma alergia?", "Não, sem alergias."),
        ];
        for (lang, their, ai) in cases {
            let mut c = book(Some("0912345678"));
            let n = after_ai_turn(&mut c, their, ai, their, &cx(lang, &none), &mut Seen::default());
            assert!(n.contains(&Nudge::AutoAsk { item: "allergy".into() }), "{lang:?} {n:?}");
            assert!(c.warnings.iter().any(|w| w.code == AI_ANSWERED && w.item == "allergy"), "{lang:?}");
        }
        let mut c = book(Some("0912345678"));
        assert!(after_ai_turn(&mut c, "請問有沒有過敏？", "不好意思，沒關係", "", &cx(Lang::ZhTw, &none), &mut Seen::default()).is_empty());
        let asked = vec!["allergy".to_string()];
        assert!(after_ai_turn(&mut c, "請問有沒有過敏？", "沒有過敏", "", &cx(Lang::ZhTw, &asked), &mut Seen::default()).is_empty());
        assert!(!c.warnings.iter().any(|w| w.code == AI_ANSWERED), "the model asked first");
        // The program asked already, the model did not: no second question, still a warning.
        let none: Vec<String> = Vec::new();
        let program = TurnCtx { owner: "Wang", as_owner: false, lang: Lang::ZhTw, asked: &asked, by_model: &none, given_words: "" };
        assert!(after_ai_turn(&mut c, "請問有沒有過敏？", "沒有過敏", "", &program, &mut Seen::default()).is_empty());
        assert!(c.warnings.iter().any(|w| w.code == AI_ANSWERED && w.item == "allergy"));
    }

    /// The AI asking them for the owner's name or number: one note an item.
    #[test]
    fn checklist_ask_role_swap() {
        let none: Vec<String> = Vec::new();
        for (lang, ai, item) in [
            (Lang::ZhTw, "請問貴姓？", "name"),
            (Lang::En, "Can I have your phone number?", "phone"),
            (Lang::Ext(crate::locale::Ext::from_code("vi").unwrap()), "What name is the booking under?", "name"),
        ] {
            let mut c = book(Some("0912345678"));
            let mut seen = Seen::default();
            let n = after_ai_turn(&mut c, "", ai, "", &cx(lang, &none), &mut seen);
            assert!(matches!(&n[..], [Nudge::Note(t)] if t.contains("Wang")), "{lang:?} {n:?}");
            assert!(c.warnings.iter().any(|w| w.code == ROLE_SWAP && w.item == item), "{lang:?}");
            assert!(after_ai_turn(&mut c, "", ai, "", &cx(lang, &none), &mut seen).is_empty(), "once an item");
        }
        // Giving the details is no ask.
        let mut c = book(Some("0912345678"));
        assert!(after_ai_turn(&mut c, "請問貴姓？", "姓王，電話 0912345678", "", &cx(Lang::ZhTw, &none), &mut Seen::default()).is_empty());
    }

    /// The AI checking with the owner, asking which one, or giving the
    /// owner's name is no answer for the owner and no ask of theirs (#380
    /// review): "有沒有過敏" holds "沒有過敏", "要坐室內還是戶外" holds "坐室內".
    /// Nothing is warned and the owner is not asked for it. The controls
    /// still warn.
    #[test]
    fn checklist_ask_no_false_alarm_when_checking_with_the_owner() {
        let none: Vec<String> = Vec::new();
        let quiet = [
            (Lang::ZhTw, "請問有沒有過敏？", "不好意思，我問一下王先生有沒有過敏"),
            (Lang::ZhTw, "要坐室內還是戶外？", "我問一下王先生要坐室內還是戶外"),
            (Lang::ZhTw, "需要兒童椅嗎？", "我確認一下王先生需要兒童椅嗎"),
            (Lang::ZhTw, "有小朋友嗎？", "王先生需要兒童椅嗎？我再問一下"),
            (Lang::ZhCn, "请问有没有过敏？", "我问一下王先生有没有过敏"),
            (Lang::En, "Any allergies?", "One moment, let me check with Wang if anyone has any allergies."),
            (Lang::En, "Can I get a callback number?", "Let me ask Wang for a callback number."),
            (Lang::En, "Any children with you?", "Let me check if they need a high chair."),
            (Lang::Fr, "Combien de personnes ?", "Nous venons avec des enfants."),
            (Lang::Ja, "お名前は？", "お名前はワンと申します"),
            (Lang::Ja, "アレルギーはございますか", "確認してまいりますので少々お待ちください"),
            (Lang::Ko, "알레르기 있으세요?", "확인해 보고 말씀드릴게요"),
            (Lang::Es, "¿Alguna alergia?", "Déjeme preguntar si hay alguna alergia."),
            (Lang::De, "Haben Sie Allergien?", "Ich frage kurz nach, ob jemand Allergien hat."),
            (Lang::Pt, "Alguma alergia?", "Vou perguntar se tem alguma alergia."),
        ];
        for (lang, their, ai) in quiet {
            let mut c = book(Some("0912345678"));
            let n = after_ai_turn(&mut c, their, ai, their, &cx(lang, &none), &mut Seen::default());
            assert!(n.is_empty(), "{lang:?} {ai}: {n:?}");
            assert!(c.warnings.is_empty(), "{lang:?} {ai}: {:?}", c.warnings);
        }
        // The controls: an answer for the owner, and asking them for the owner's details.
        let warned = [
            (Lang::ZhTw, "請問有沒有過敏？", "沒有過敏喔", AI_ANSWERED),
            (Lang::ZhTw, "要坐室內還是戶外？", "坐室內就好", AI_ANSWERED),
            (Lang::En, "Any allergies?", "No allergies, thanks.", AI_ANSWERED),
            (Lang::ZhTw, "", "請問您貴姓？", ROLE_SWAP),
            (Lang::En, "", "Can I get a contact number?", ROLE_SWAP),
            (Lang::Ja, "", "お名前はなんですか", ROLE_SWAP),
            // A check in another part of the turn keeps no ask quiet (#380 review P1).
            (Lang::En, "", "Let me check. Can I get a contact number?", ROLE_SWAP),
            (Lang::Ja, "", "確認します。お名前はなんですか", ROLE_SWAP),
        ];
        for (lang, their, ai, code) in warned {
            let mut c = book(Some("0912345678"));
            after_ai_turn(&mut c, their, ai, their, &cx(lang, &none), &mut Seen::default());
            assert!(c.warnings.iter().any(|w| w.code == code), "{lang:?} {ai}: {:?}", c.warnings);
        }
    }

    /// A date said day first or month first is no phone number (#380
    /// review): "16.12.2026" (de), "12-16-2026" (en). Six digits or more
    /// that read as no date still are.
    #[test]
    fn checklist_ask_dates_are_no_numbers() {
        for said in ["Am 16.12.2026 um 19 Uhr für zwei", "On 12-16-2026 at 7 pm", "le 16.12.2026", "1.2.2027 passt", "2026-12-16", "16-12-2026"] {
            assert!(numbers_in(said).is_empty(), "{said}: {:?}", numbers_in(said));
        }
        let mut c = book(Some("0912345678"));
        let none: Vec<String> = Vec::new();
        assert!(after_ai_turn(&mut c, "", "Also am 16.12.2026 um 19 Uhr für zwei Personen", "", &cx(Lang::De, &none), &mut Seen::default()).is_empty());
        assert!(after_ai_turn(&mut c, "", "So that's 12-16-2026 at 7 pm for two", "", &cx(Lang::En, &none), &mut Seen::default()).is_empty());
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        // The controls: a number that is no date, a month past 12 either way.
        assert_eq!(numbers_in("Meine Nummer ist 0151.2345.678"), vec!["01512345678"]);
        assert_eq!(numbers_in("call 13-14-2026"), vec!["13142026"]);
    }
}
