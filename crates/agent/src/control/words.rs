// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the chat replies say, in the owner's notification language.
//!
//! The nine core languages are built into `data/i18n/chat`. Another language
//! reads its language pack ([crate::locales_store::texts]) when that language
//! is at Notify: a missing key, or one that failed the checks, stays English,
//! and no pack is English. Command names stay the English [COMMANDS]; the
//! menu's right-hand line and argument hint are `cmd_<command>` and
//! `cmd_<command>_args`. [render] turns an action's structured result
//! ([super::Outcome]) into the text an adapter shows; the menu doubles as the
//! platform's command list.

use std::sync::{Arc, Mutex, OnceLock};

use crate::locale::Lang;
use crate::locales_store::{texts, TextFile, Texts};

use super::command::COMMANDS;
use super::Outcome;

/// The phrases of one language. Templates fill {1}, {2}, {3} in order ([fmt]).
pub struct Words {
    /// One entry per [COMMANDS] entry, in that order: (arguments, what it does).
    pub menu: [(&'static str, &'static str); 18],
    pub help_head: &'static str,
    /// The label before [Self::help_url]. Split so a non-Latin translation is
    /// not rejected for the Latin letters in the address.
    pub help_more: &'static str,
    /// The address of the full command list, appended to [Self::help_more]
    /// with nothing between them. It may match the English one (`same_ok`).
    pub help_url: &'static str,
    pub help_free: &'static str,
    pub hint: &'static str,
    pub usage: &'static str,
    pub phones: &'static str,
    pub no_phones: &'static str,
    pub mode_ai: &'static str,
    pub mode_normal: &'static str,
    pub offline: &'static str,
    pub busy_line: &'static str,
    pub live: &'static str,
    pub calls_head: &'static str,
    pub no_calls: &'static str,
    pub hidden: &'static str,
    pub no_summary: &'static str,
    pub summary: &'static str,
    pub transcript: &'static str,
    pub open: &'static str,
    pub tasks_head: &'static str,
    pub no_tasks: &'static str,
    pub tasks_how: &'static str,
    pub errands_head: &'static str,
    pub no_errands: &'static str,
    pub contacts_head: &'static str,
    pub no_contacts: &'static str,
    pub started: &'static str,
    pub cancelled: &'static str,
    pub said: &'static str,
    pub answered: &'static str,
    pub mode_done: &'static str,
    pub mode_failed: &'static str,
    /// offline, unsupported, in_call, timeout.
    pub mode_why: [&'static str; 4],
    pub ask_errand: &'static str,
    pub ask_mode: &'static str,
    pub ask_confirm: &'static str,
    pub ask_ignore: &'static str,
    pub ask_say: &'static str,
    pub ask_answer: &'static str,
    pub confirm_how: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    /// Typed 1 / 2 cannot pick a card (several are waiting, or the one waiting
    /// came from an MCP client): say this.
    pub use_button: &'static str,
    /// A chat with no buttons already has a card: say this instead, so a
    /// typed 1 or 2 can finish that one.
    pub finish_first: &'static str,
    pub expired: &'static str,
    pub e_decided: &'static str,
    pub dropped: &'static str,
    pub too_many: &'static str,
    pub question: &'static str,
    pub question_how: &'static str,
    /// The question was not translated: the owner is reading what was said on the call.
    pub untranslated: &'static str,
    pub closed: &'static str,
    pub not_found: &'static str,
    pub no_contact: &'static str,
    pub many_contacts: &'static str,
    pub failed: &'static str,
    pub e_bad_number: &'static str,
    pub e_not_allowed: &'static str,
    pub e_no_phone: &'static str,
    pub e_no_sim: &'static str,
    pub e_no_task: &'static str,
    pub e_too_long: &'static str,
    pub e_not_on_call: &'static str,
    /// A plain reply with no AI call on the line and no question open.
    pub e_nothing_to_answer: &'static str,
    pub e_busy: &'static str,
    pub list_blocked: &'static str,
    pub list_stall: &'static str,
    pub list_white: &'static str,
    pub list_unblocked: &'static str,
}

/// {1}, {2}, {3} of a template, in order.
pub fn fmt(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'}') {
                let inner = &template[i + 1..i + 1 + rel_end];
                if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(idx) = inner.parse::<usize>() {
                        if let Some(arg) = idx.checked_sub(1).and_then(|k| args.get(k)) {
                            out.push_str(arg);
                            i += rel_end + 2;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// A typed yes, besides 1: the button's word and the short yes, in each language.
const YES_WORDS: &[&str] = &[
    "go ahead",
    "執行",
    "执行",
    "実行",
    "실행",
    "adelante",
    "lancer",
    "ausführen",
    "seguir",
    "是",
    "對",
    "对",
    "同意",
    "yes",
    "はい",
    "네",
    "예",
    "sí",
    "si",
    "oui",
    "ja",
    "sim",
];

/// A typed no, besides 2.
const NO_WORDS: &[&str] = &[
    "drop",
    "取消",
    "取り消し",
    "취소",
    "descartar",
    "abandonner",
    "verwerfen",
    "否",
    "不要",
    "no",
    "いいえ",
    "아니요",
    "non",
    "nein",
    "não",
    "nao",
];

fn fold_word(s: &str) -> String {
    s.trim().chars().flat_map(char::to_lowercase).collect()
}

/// 1 or 2, or a whole-message yes / no in one of the nine languages.
/// A longer sentence is not one ("是的，兩位" is an answer, not a yes).
pub fn typed_yes_no(text: &str) -> Option<bool> {
    let raw = text.trim();
    if raw == "1" || raw == "１" {
        return Some(true);
    }
    if raw == "2" || raw == "２" {
        return Some(false);
    }
    let folded = fold_word(raw);
    if folded.is_empty() {
        return None;
    }
    if YES_WORDS.iter().any(|w| fold_word(w) == folded) {
        return Some(true);
    }
    if NO_WORDS.iter().any(|w| fold_word(w) == folded) {
        return Some(false);
    }
    None
}

/// The command list for a platform's menu: (command, what it does).
pub fn menu(w: &Words) -> Vec<(&'static str, &'static str)> {
    COMMANDS.iter().zip(w.menu.iter())
        .filter(|(c, _)| **c != "answer" || !crate::errands::simple::on())
        .map(|(c, (_, what))| (*c, *what)).collect()
}

/// "/errand <number or contact> <what to get done>".
pub fn usage_line(w: &Words, command: &str) -> String {
    match COMMANDS.iter().position(|c| *c == command) {
        Some(i) => format!("/{command} {}", w.menu[i].0).trim_end().to_string(),
        None => format!("/{command}"),
    }
}

const HELP_COMMANDS: [usize; 6] = [1, 2, 3, 4, 7, 12];

fn help(w: &Words) -> String {
    let mut s = String::from(w.help_head);
    for i in HELP_COMMANDS {
        let c = COMMANDS[i];
        let (args, what) = w.menu[i];
        let head = format!("/{c} {args}");
        s.push_str(&format!("\n{} — {what}", head.trim_end()));
    }
    s.push_str("\n\n");
    s.push_str(w.help_more);
    s.push_str(w.help_url);
    s.push('\n');
    s.push_str(w.help_free);
    s
}

fn mode_label(w: &Words, mode: &str) -> &'static str {
    if mode == "normal" {
        w.mode_normal
    } else {
        w.mode_ai
    }
}

/// "王小明 (0912345678)", the number alone, or "hidden number".
pub fn person(w: &Words, who: &str, number: &str) -> String {
    let who = who.trim();
    let number = number.trim();
    match (who.is_empty(), number.is_empty()) {
        (true, true) => w.hidden.to_string(),
        (true, false) => number.to_string(),
        (false, true) => who.to_string(),
        (false, false) if who == number => who.to_string(),
        (false, false) => format!("{who} ({number})"),
    }
}

/// `{who}` and `{when}` in one pass ([crate::prompt_book::fill_in]): a store
/// name that itself says `{when}` is written as it is, not turned into the time.
fn fill_held(text: &str, who: &str, when: &str) -> String {
    crate::prompt_book::fill_in(text, &[("who", &who), ("when", &when)])
}

/// The text for an error code of an action (the codes of the web API).
pub fn error_text(w: &Words, code: &str) -> String {
    match code {
        "bad_number" | "no_number" => w.e_bad_number.to_string(),
        "not_allowed" => w.e_not_allowed.to_string(),
        "no_phone" => w.e_no_phone.to_string(),
        "no_sim_for_country" | "sim_unknown" => w.e_no_sim.to_string(),
        "no_task" | "empty_text" => w.e_no_task.to_string(),
        "task_too_long" | "text_too_long" => w.e_too_long.to_string(),
        "not_on_call" => w.e_not_on_call.to_string(),
        "nothing_to_answer" => w.e_nothing_to_answer.to_string(),
        "busy" => w.e_busy.to_string(),
        "question_closed" => w.closed.to_string(),
        "already_decided" => w.e_decided.to_string(),
        crate::errands::MODEL_UNREACHABLE => crate::errands::model_unreachable_text(crate::locale::notify_lang()),
        other => match crate::errand_plan::error_text(crate::locale::notify_lang(), other) {
            // The errand holding the line comes with LineHeld; without it, a dash.
            Some(text) => fill_held(&text, "—", "—"),
            None => fmt(w.failed, &[other]),
        },
    }
}

/// The same facts the notification lists, for a chat reply. One line each,
/// label then the separator, no emoji. Empty when none of them apply.
pub fn errand_notice(lang: crate::locale::Lang, outcome: &str, over_limit: bool, exceeded: &[String], do_not_call: bool) -> String {
    crate::notify::errand_notice_lines(
        lang,
        &crate::notify::ErrandNotice { outcome, over_limit, exceeded, do_not_call },
    )
    .join("\n")
}

/// The reply text of an action's result.
pub fn render(o: &Outcome, w: &Words) -> String {
    match o {
        Outcome::Help => help(w),
        Outcome::Hint => w.hint.to_string(),
        Outcome::Usage { command } => fmt(w.usage, &[&usage_line(w, command)]),
        Outcome::Status { version, phones, live_calls } => {
            let mut s = format!("Bageo {version}\n{}\n\n{}", fmt(w.live, &[&live_calls.to_string()]), w.phones);
            if phones.is_empty() {
                s.push('\n');
                s.push_str(w.no_phones);
            }
            for (i, p) in phones.iter().enumerate() {
                let state = if !p.connected {
                    w.offline.to_string()
                } else if p.in_call {
                    format!("{} · {}", mode_label(w, &p.mode), w.busy_line)
                } else {
                    mode_label(w, &p.mode).to_string()
                };
                s.push_str(&format!("\n{}. {} — {state}", i + 1, p.label));
            }
            s
        }
        Outcome::Calls { calls } => {
            if calls.is_empty() {
                return w.no_calls.to_string();
            }
            let mut s = String::from(w.calls_head);
            for (i, c) in calls.iter().enumerate() {
                let summary = if c.summary.is_empty() { w.no_summary } else { c.summary.as_str() };
                s.push_str(&format!("\n{}. {} · {} · {summary}", i + 1, c.when, person(w, &c.who, &c.number)));
            }
            s
        }
        Outcome::Call { call } => {
            let mut s = format!("{} · {}\n\n{}\n", call.when, person(w, &call.who, &call.number), w.summary);
            s.push_str(if call.summary.is_empty() { w.no_summary } else { call.summary.as_str() });
            if !call.transcript.is_empty() {
                s.push_str(&format!("\n\n{}\n{}", w.transcript, call.transcript));
            }
            if !call.link.is_empty() {
                s.push_str(&format!("\n\n{}: {}", w.open, call.link));
            }
            s
        }
        Outcome::Tasks { tasks } => {
            if tasks.is_empty() {
                return w.no_tasks.to_string();
            }
            let mut s = String::from(w.tasks_head);
            for (i, t) in tasks.iter().enumerate() {
                s.push_str(&format!("\n{}. {} · {}", i + 1, person(w, &t.who, &t.number), t.summary));
            }
            s.push_str("\n\n");
            s.push_str(w.tasks_how);
            s
        }
        Outcome::Decided { text, .. } => text.clone(),
        Outcome::ErrandStarted { errand, note } => {
            let started = fmt(w.started, &[&person(w, &errand.who, &errand.number), &errand.state]);
            if note.is_empty() { started } else { format!("{started}\n{note}") }
        }
        Outcome::Errands { errands } => {
            if errands.is_empty() {
                return w.no_errands.to_string();
            }
            let mut s = String::from(w.errands_head);
            for (i, e) in errands.iter().enumerate() {
                s.push_str(&format!("\n{}. {} — {}", i + 1, person(w, &e.who, &e.number), e.state));
            }
            s
        }
        Outcome::ErrandStopped { errand } => fmt(w.cancelled, &[&person(w, &errand.who, &errand.number)]),
        Outcome::Said => w.said.to_string(),
        Outcome::Answered => w.answered.to_string(),
        Outcome::ModeSet { phone, mode } => fmt(w.mode_done, &[phone, mode_label(w, mode)]),
        Outcome::ModeFailed { phone, reason } => {
            let why = match reason.as_str() {
                "offline" => w.mode_why[0].to_string(),
                "unsupported" => w.mode_why[1].to_string(),
                "in_call" => w.mode_why[2].to_string(),
                "timeout" => w.mode_why[3].to_string(),
                other => other.to_string(),
            };
            fmt(w.mode_failed, &[phone, &why])
        }
        Outcome::Contacts { contacts } => {
            if contacts.is_empty() {
                return w.no_contacts.to_string();
            }
            let mut s = String::from(w.contacts_head);
            for (i, c) in contacts.iter().enumerate() {
                s.push_str(&format!("\n{}. {} — {}", i + 1, c.name, c.phones.join(", ")));
            }
            s
        }
        Outcome::Confirm { code, summary } => {
            let shown: String = code.chars().take(super::confirm::CODE_SHOWN).collect();
            format!("{summary}\n\n{}", fmt(w.confirm_how, &[&shown]))
        }
        Outcome::Dropped => w.dropped.to_string(),
        Outcome::Expired => w.expired.to_string(),
        Outcome::TooMany { limit } => fmt(w.too_many, &[&limit.to_string()]),
        Outcome::Closed => w.closed.to_string(),
        Outcome::NotFound { what } => fmt(w.not_found, &[what]),
        Outcome::NoContact { what } => fmt(w.no_contact, &[what]),
        Outcome::ManyContacts { names } => fmt(w.many_contacts, &[&names.join(", ")]),
        Outcome::ContactKindSet { list, number, name } => {
            let who = person(w, name, number);
            match list.as_str() {
                "blacklist" => fmt(w.list_blocked, &[&who]),
                "stall" => fmt(w.list_stall, &[&who]),
                "whitelist" => fmt(w.list_white, &[&who]),
                _ => fmt(w.list_unblocked, &[&who]),
            }
        }
        Outcome::LineHeld { code, who, when } => match crate::errand_plan::error_text(crate::locale::notify_lang(), code) {
            Some(text) => fill_held(&text, who, when),
            None => error_text(w, code),
        },
        Outcome::Failed { code } => error_text(w, code),
    }
}

/// The confirmation question for an errand: who (name and number, or the
/// number alone) and the task.
pub fn ask_errand(w: &Words, who: &str, number: &str, task: &str) -> String {
    fmt(w.ask_errand, &[&person(w, who, number), task])
}

pub fn ask_mode(w: &Words, phone: &str, mode: &str) -> String {
    fmt(w.ask_mode, &[phone, mode_label(w, mode)])
}

/// English first. An extra language with no pack reads this same English value.
const CORE: [Lang; 9] = [Lang::En, Lang::ZhTw, Lang::ZhCn, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt];

fn core_index(lang: Lang) -> usize {
    CORE.iter().position(|c| *c == lang).unwrap_or(0)
}

/// The phrase lives for the process, as the old constants did. Empty stays a
/// static empty string so a missing argument hint does not allocate.
fn leak(s: &str) -> &'static str {
    if s.is_empty() {
        ""
    } else {
        Box::leak(s.to_string().into_boxed_str())
    }
}

fn kept(t: &Texts, key: &str) -> &'static str {
    leak(t.get(key).unwrap_or(""))
}

fn from_texts(t: &Texts) -> Words {
    let mut menu = [("", ""); 18];
    for (i, c) in COMMANDS.iter().enumerate() {
        menu[i] = (kept(t, &format!("cmd_{c}_args")), kept(t, &format!("cmd_{c}")));
    }
    let why = |key: &str| kept(t, key);
    Words {
        menu,
        help_head: kept(t, "help_head"),
        help_more: kept(t, "help_more"),
        help_url: kept(t, "help_url"),
        help_free: kept(t, "help_free"),
        hint: kept(t, "hint"),
        usage: kept(t, "usage"),
        phones: kept(t, "phones"),
        no_phones: kept(t, "no_phones"),
        mode_ai: kept(t, "mode_ai"),
        mode_normal: kept(t, "mode_normal"),
        offline: kept(t, "offline"),
        busy_line: kept(t, "busy_line"),
        live: kept(t, "live"),
        calls_head: kept(t, "calls_head"),
        no_calls: kept(t, "no_calls"),
        hidden: kept(t, "hidden"),
        no_summary: kept(t, "no_summary"),
        summary: kept(t, "summary"),
        transcript: kept(t, "transcript"),
        open: kept(t, "open"),
        tasks_head: kept(t, "tasks_head"),
        no_tasks: kept(t, "no_tasks"),
        tasks_how: kept(t, "tasks_how"),
        errands_head: kept(t, "errands_head"),
        no_errands: kept(t, "no_errands"),
        contacts_head: kept(t, "contacts_head"),
        no_contacts: kept(t, "no_contacts"),
        started: kept(t, "started"),
        cancelled: kept(t, "cancelled"),
        said: kept(t, "said"),
        answered: kept(t, "answered"),
        mode_done: kept(t, "mode_done"),
        mode_failed: kept(t, "mode_failed"),
        mode_why: [why("mode_why_offline"), why("mode_why_unsupported"), why("mode_why_in_call"), why("mode_why_timeout")],
        ask_errand: kept(t, "ask_errand"),
        ask_mode: kept(t, "ask_mode"),
        ask_confirm: kept(t, "ask_confirm"),
        ask_ignore: kept(t, "ask_ignore"),
        ask_say: kept(t, "ask_say"),
        ask_answer: kept(t, "ask_answer"),
        confirm_how: kept(t, "confirm_how"),
        yes: kept(t, "yes"),
        no: kept(t, "no"),
        use_button: kept(t, "use_button"),
        finish_first: kept(t, "finish_first"),
        expired: kept(t, "expired"),
        e_decided: kept(t, "e_decided"),
        dropped: kept(t, "dropped"),
        too_many: kept(t, "too_many"),
        question: kept(t, "question"),
        question_how: kept(t, "question_how"),
        untranslated: kept(t, "untranslated"),
        closed: kept(t, "closed"),
        not_found: kept(t, "not_found"),
        no_contact: kept(t, "no_contact"),
        many_contacts: kept(t, "many_contacts"),
        failed: kept(t, "failed"),
        e_bad_number: kept(t, "e_bad_number"),
        e_not_allowed: kept(t, "e_not_allowed"),
        e_no_phone: kept(t, "e_no_phone"),
        e_no_sim: kept(t, "e_no_sim"),
        e_no_task: kept(t, "e_no_task"),
        e_too_long: kept(t, "e_too_long"),
        e_not_on_call: kept(t, "e_not_on_call"),
        e_nothing_to_answer: kept(t, "e_nothing_to_answer"),
        e_busy: kept(t, "e_busy"),
        list_blocked: kept(t, "list_blocked"),
        list_stall: kept(t, "list_stall"),
        list_white: kept(t, "list_white"),
        list_unblocked: kept(t, "list_unblocked"),
    }
}

static CACHE: [OnceLock<Words>; 9] = [const { OnceLock::new() }; 9];

/// The built-in phrases of a core language, read from `data/i18n/chat` the
/// first time. An extra language is English, the same value, so a caller that
/// does not know about packs still matches English ([for_lang] is the one
/// that reads a pack).
pub fn words(lang: Lang) -> &'static Words {
    let i = core_index(lang);
    CACHE[i].get_or_init(|| from_texts(&texts(TextFile::Chat, CORE[i])))
}

/// A pack's phrases, kept while that text is the one in use. A later pack is
/// another value; the strings stay for the process, as the built-in ones do.
fn pack_words(t: Arc<Texts>) -> &'static Words {
    static PACKS: Mutex<Vec<(Arc<Texts>, &'static Words)>> = Mutex::new(Vec::new());
    let mut held = PACKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, w)) = held.iter().find(|(a, _)| Arc::ptr_eq(a, &t)) {
        return w;
    }
    let w: &'static Words = Box::leak(Box::new(from_texts(&t)));
    held.push((t, w));
    w
}

/// Chat replies for the language the owner reads. A core language is [words].
/// An extra language reads its language pack ([texts]) when that language is
/// at Notify; a key the pack lacks or that failed the checks stays English,
/// and no pack is English, the same value as [words].
pub fn for_lang(lang: Lang) -> &'static Words {
    if let Lang::Ext(e) = lang {
        if let Some(t) = crate::locales_store::current().texts(TextFile::Chat, e) {
            return pack_words(t);
        }
    }
    words(lang)
}

/// One line of the before/after export: language, key, sentence. Newlines and
/// tabs are escaped so a diff of the file is the sentences themselves.
pub(crate) fn export_sentence(lang: &str, key: &str, value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
    format!("{lang}\t{key}\t{value}")
}

/// Every core-language sentence the owner can read: each phrase, each menu
/// line, each usage line, and the full /help text.
pub(crate) fn export_sentences() -> String {
    let langs = [
        (Lang::En, "en"),
        (Lang::ZhTw, "zh-TW"),
        (Lang::ZhCn, "zh-CN"),
        (Lang::Ja, "ja"),
        (Lang::Ko, "ko"),
        (Lang::Es, "es"),
        (Lang::Fr, "fr"),
        (Lang::De, "de"),
        (Lang::Pt, "pt"),
    ];
    let mut lines = Vec::new();
    for (lang, code) in langs {
        let w = words(lang);
        let mut row = |key: &str, value: &str| lines.push(export_sentence(code, key, value));
        row("help", &render(&Outcome::Help, w));
        row("help_more_line", &format!("{}{}", w.help_more, w.help_url));
        row("help_head", w.help_head);
        row("help_free", w.help_free);
        row("hint", w.hint);
        row("usage", w.usage);
        row("phones", w.phones);
        row("no_phones", w.no_phones);
        row("mode_ai", w.mode_ai);
        row("mode_normal", w.mode_normal);
        row("offline", w.offline);
        row("busy_line", w.busy_line);
        row("live", w.live);
        row("calls_head", w.calls_head);
        row("no_calls", w.no_calls);
        row("hidden", w.hidden);
        row("no_summary", w.no_summary);
        row("summary", w.summary);
        row("transcript", w.transcript);
        row("open", w.open);
        row("tasks_head", w.tasks_head);
        row("no_tasks", w.no_tasks);
        row("tasks_how", w.tasks_how);
        row("errands_head", w.errands_head);
        row("no_errands", w.no_errands);
        row("contacts_head", w.contacts_head);
        row("no_contacts", w.no_contacts);
        row("started", w.started);
        row("cancelled", w.cancelled);
        row("said", w.said);
        row("answered", w.answered);
        row("mode_done", w.mode_done);
        row("mode_failed", w.mode_failed);
        for (i, why) in w.mode_why.iter().enumerate() {
            row(&format!("mode_why.{i}"), why);
        }
        row("ask_errand", w.ask_errand);
        row("ask_mode", w.ask_mode);
        row("ask_confirm", w.ask_confirm);
        row("ask_ignore", w.ask_ignore);
        row("ask_say", w.ask_say);
        row("ask_answer", w.ask_answer);
        row("confirm_how", w.confirm_how);
        row("yes", w.yes);
        row("no", w.no);
        row("use_button", w.use_button);
        row("finish_first", w.finish_first);
        row("expired", w.expired);
        row("e_decided", w.e_decided);
        row("dropped", w.dropped);
        row("too_many", w.too_many);
        row("question", w.question);
        row("question_how", w.question_how);
        row("untranslated", w.untranslated);
        row("closed", w.closed);
        row("not_found", w.not_found);
        row("no_contact", w.no_contact);
        row("many_contacts", w.many_contacts);
        row("failed", w.failed);
        row("e_bad_number", w.e_bad_number);
        row("e_not_allowed", w.e_not_allowed);
        row("e_no_phone", w.e_no_phone);
        row("e_no_sim", w.e_no_sim);
        row("e_no_task", w.e_no_task);
        row("e_too_long", w.e_too_long);
        row("e_not_on_call", w.e_not_on_call);
        row("e_nothing_to_answer", w.e_nothing_to_answer);
        row("e_busy", w.e_busy);
        row("list_blocked", w.list_blocked);
        row("list_stall", w.list_stall);
        row("list_white", w.list_white);
        row("list_unblocked", w.list_unblocked);
        for (i, c) in COMMANDS.iter().enumerate() {
            row(&format!("menu.{c}.args"), w.menu[i].0);
            row(&format!("menu.{c}.what"), w.menu[i].1);
            row(&format!("usage.{c}"), &usage_line(w, c));
        }
    }
    lines.sort();
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod export_tests {
    use super::export_sentences;

    #[test]
    fn simple_errand_menu_keeps_say_but_hides_answer() {
        let _simple = crate::errands::simple::testing::on();
        let items = super::menu(super::for_lang(crate::locale::Lang::En));
        assert!(items.iter().any(|(cmd, _)| *cmd == "say"));
        assert!(!items.iter().any(|(cmd, _)| *cmd == "answer"));
    }

    #[test]
    fn chat_errand_notice_matches_the_notification() {
        let exceeded = vec!["Please place the order".to_string()];
        let chat = super::errand_notice(crate::locale::Lang::En, "fallback", true, &exceeded, true);
        let note = crate::notify::errand_notice_lines(
            crate::locale::Lang::En,
            &crate::notify::ErrandNotice { outcome: "fallback", over_limit: true, exceeded: &exceeded, do_not_call: true },
        )
        .join("\n");
        assert_eq!(chat, note);
        assert!(chat.contains("Used fallback") && chat.contains("don't call again") && !chat.contains('✅'));
        assert!(super::errand_notice(crate::locale::Lang::ZhTw, "done", false, &[], false).is_empty());
    }

    #[test]
    fn chat_words_export_writes_when_asked() {
        let text = export_sentences();
        assert!(text.lines().count() > 100, "export is empty");
        if let Ok(path) = std::env::var("CHAT_WORDS_EXPORT") {
            if !path.is_empty() {
                std::fs::write(&path, &text).unwrap_or_else(|e| panic!("write {path}: {e}"));
            }
        }
    }
}

#[cfg(test)]
mod pack_tests {
    use super::{for_lang, menu, words};
    use crate::locale::{Ext, Lang};
    use crate::locales_store::{self, testing};
    use serde_json::json;
    use std::io::Write as _;

    fn ext(code: &str) -> Ext {
        Ext::from_code(code).expect(code)
    }

    fn no_marks(s: &str) -> bool {
        !s.chars().any(|c| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
    }

    fn pack(code: &str, version: u64, chat: serde_json::Value) -> Vec<u8> {
        use flate2::{write::GzEncoder, Compression};
        let e = ext(code);
        let table = locales_store::builtin();
        let loc = table.get(e).unwrap_or_else(|| panic!("{code} is not in the built-in translations"));
        let names = loc.names.clone();
        let notify = testing::notify(&names.native, &[]);
        let obj = json!({
            "format": bageo_packs::extras::EXTRAS_FORMAT,
            "code": code,
            "version": version,
            "built_at": "2026-12-20T08:00:00Z",
            "source_commit": "test",
            "names": names,
            "status": "ai_checked",
            "notify": notify,
            "chat": chat,
        });
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&serde_json::to_vec(&obj).unwrap()).unwrap();
        enc.finish().unwrap()
    }

    fn install(code: &str, gz: &[u8]) {
        let e = ext(code);
        let _ = locales_store::remove_extra_lang(e);
        let extras = locales_store::extras_dir(&locales_store::installed_dir());
        std::fs::create_dir_all(&extras).unwrap();
        let staged = locales_store::extra_incoming_path(&extras);
        std::fs::write(&staged, gz).unwrap();
        locales_store::install_extra_lang(&staged, e, None).unwrap_or_else(|i| panic!("{code}: {}", i[0]));
    }

    struct Restore(Vec<Ext>);
    impl Drop for Restore {
        fn drop(&mut self) {
            for e in &self.0 {
                let _ = locales_store::remove_extra_lang(*e);
            }
            testing::use_builtin();
        }
    }

    /// A made-up language pack: a hit, a missing key, no pack, and a translated
    /// command name. Command names on the left stay English.
    #[test]
    fn chat_words_extra_language_hits_falls_back_and_reads_english_without_a_pack() {
        let (th, ar, hi) = (ext("th"), ext("ar"), ext("hi"));
        let _restore = Restore(vec![th, ar]);
        testing::use_builtin();
        assert!(std::ptr::eq(for_lang(Lang::Ext(th)), words(Lang::En)), "no pack: English");
        assert!(std::ptr::eq(for_lang(Lang::Ext(hi)), words(Lang::En)), "never downloaded: English");

        let hint = "ไม่เข้าใจ ส่ง /help เพื่อดูคำสั่ง";
        let usage = "ใช้: {1}";
        let mode = "เปลี่ยนโหมดการรับสาย";
        let args = "<โทร> ai|normal";
        install(
            "th",
            &pack(
                "th",
                2026122091,
                json!({"strings": {
                    "hint": hint,
                    "usage": usage,
                    "cmd_mode": mode,
                    "cmd_mode_args": args,
                    "e_nothing_to_answer": "ไม่มีอะไร /ช่วย"
                }}),
            ),
        );
        let w = for_lang(Lang::Ext(th));
        assert_eq!((w.hint, w.usage, w.menu[12].1, w.menu[12].0), (hint, usage, mode, args));
        assert!(w.menu[12].0.contains("ai|normal"));
        assert_eq!(w.phones, words(Lang::En).phones, "a key the pack leaves out stays English");
        assert_eq!(w.e_nothing_to_answer, words(Lang::En).e_nothing_to_answer, "a translated command drops the sentence");
        assert!(no_marks(w.hint) && no_marks(usage));
        let expected: Vec<_> = crate::control::command::COMMANDS.into_iter().filter(|cmd| *cmd != "answer" || !crate::errands::simple::on()).collect();
        assert_eq!(menu(w).into_iter().map(|(c, _)| c).collect::<Vec<_>>(), expected);

        let ar_mode = "تبديل وضع الرد";
        install(
            "ar",
            &pack(
                "ar",
                2026122092,
                json!({"strings": { "cmd_mode": ar_mode, "cmd_mode_args": "<هاتف> ذكاء|عادي" }}),
            ),
        );
        let w = for_lang(Lang::Ext(ar));
        assert_eq!(w.menu[12].1, ar_mode);
        assert_eq!(w.menu[12].0, words(Lang::En).menu[12].0, "a translated ai|normal drops the argument hint");
        assert!(no_marks(w.menu[12].1));
        assert_eq!(for_lang(Lang::Ext(th)).hint, hint, "the other pack is still read");
        assert!(std::ptr::eq(for_lang(Lang::Ext(hi)), words(Lang::En)));
    }
}

