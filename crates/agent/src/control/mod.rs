// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Remote control from a chat: away from the web console, the owner looks up
//! calls, has the AI make a call, decides to-dos and answers the AI's
//! questions from the chat the notifications go to.
//!
//! # Layers
//!
//! - [command]: what the owner can ask for ([Action]), from a slash command
//!   ("/calls today") or, for free text, from a small Gemini model ([nlu]).
//!   Both go through the same checks ([command::validate]).
//! - [Controller]: who may ask ([access]: off by default, one switch per chat,
//!   an optional list of senders, rate limits), the confirmation of anything
//!   with side effects ([confirm]), and the actions. These call what the web
//!   console's API calls (errands::create / cancel / say, the phone mode
//!   switch, fulfill and appointments for to-dos, the call and contact
//!   stores), with the same checks; nothing goes through HTTP.
//! - Platform adapters, thin transports: [telegram], [discord] (Gateway),
//!   [slack] (Socket Mode) and [matrix] (/sync); the last three share [link].
//!
//! # Writing an adapter (Discord Gateway, Slack Socket Mode, Matrix sync, ntfy, LINE, MCP)
//!
//! An adapter does three things and nothing else.
//!
//! 1. Receive. Turn each message or button press into an [Inbound]:
//!    channel_id = the notification channel's id on the settings page
//!    (notify::Channel::id; [ENV_TELEGRAM] for the environment's bot),
//!    platform = that channel's kind ("telegram", "discord"…), chat_id = the
//!    conversation, written as the channel's target is, sender_id = the
//!    platform's user id of who wrote, body = [Body::Text] or [Body::Button]
//!    (the data of the pressed button, as [Button::data] set it),
//!    message_id = the platform's id of that message (for a press: the
//!    message carrying the button), reply_to_bot = it answers a message the
//!    bot sent. In a group, pass on only what is addressed to the bot: a
//!    command, a mention, a reply to the bot.
//! 2. Hand it to [Controller::handle]. None means: send nothing. The chat or
//!    sender is not allowed, or is over its limit; answering would tell a
//!    stranger that the bot is there.
//! 3. Send the [Outbound]: text (plain, at most 4000 characters), buttons
//!    (a label, and the data to give back in [Body::Button] when pressed; a
//!    platform without buttons shows only the text, which always says how to
//!    answer by typing: 1 / 2, or a reply), edit (edit that message instead
//!    of sending a new one). Also subscribe ([Controller::subscribe]) and send
//!    every [Push] whose channel_id is one of yours (the AI's questions during
//!    a call).
//!
//! What a chat may do is decided here: an adapter never filters, rewords or
//! adds commands. A new kind needs its name in [COMMAND_KINDS] (the settings
//! page then shows the switch for its channels). An MCP tool interface maps
//! each tool to an [Action] ([crate::mcp]): [Controller::perform] runs the
//! ones without side effects; a call goes through [Controller::request_errand],
//! which waits for the owner's yes in the command chats unless the owner set
//! `mcp_calls` to `direct`. Deciding a to-do, answering the AI, switching a
//! phone and changing a contact list go through
//! [Controller::request_owner_action], the same way, under `mcp_actions`.
//!
//! # Safety
//!
//! Off by default; one switch per channel; only that channel's chat, and only
//! the listed senders when there is a list; no answer at all to anything
//! else (logged). Messages per minute and AI calls per hour are limited per
//! chat. Calls go through errands::create (its number checks, SIM rules and
//! queue). Replies never carry a key or token (they are cut out before
//! sending); transcript excerpts are short. Only the owner's own message is
//! read as a command: transcripts and summaries are never given to the model.

pub mod access;
pub mod command;
pub mod confirm;
pub mod discord;
pub mod link;
pub mod matrix;
pub mod nlu;
pub mod slack;
pub mod telegram;
pub mod words;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod sec_tests;
#[cfg(test)]
mod chat_tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tracing::{info, warn};

use crate::calls::{CallListFilter, CallRecord};
use crate::calls_http::CallsState;
use crate::errands::{self, Errand};
use crate::locale;
use crate::settings_store::RuntimeSettings;
use crate::tasks::{TaskRecord, TaskStatus};

use command::{Action, CallQuery, Only, Parsed};
use confirm::{Confirmations, Job};
use words::{for_lang, Words};
#[cfg(test)]
use words::words;

/// The environment's Telegram bot (TELEGRAM_BOT_TOKEN + TELEGRAM_CHAT_ID), as
/// the notifications name it.
pub const ENV_TELEGRAM: &str = "env-telegram";
/// Channel kinds that can take commands (an adapter exists for them).
pub const COMMAND_KINDS: &[&str] = &["telegram", "discord", "slack", "matrix"];
/// How long a confirmation waits for the owner.
pub const CONFIRM_TTL: Duration = Duration::from_secs(120);
/// At most this much of a call's transcript goes to a chat.
pub const TRANSCRIPT_MAX_CHARS: usize = 600;
const SUMMARY_MAX_CHARS: usize = 1200;
const OUT_MAX_CHARS: usize = 4000;
const LIST_MAX: usize = 10;
/// Telegram's limit for a button's data; the shortest of the platforms.
pub const BUTTON_DATA_MAX: usize = 64;
/// A question's buttons still answer this long after the AI stopped waiting
/// (the answer then comes back as too late).
const QUESTION_GRACE: Duration = Duration::from_secs(5);

/// What a message carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Text(String),
    /// The data of a pressed button ([Button::data]).
    Button(String),
}

/// A message or button press from a chat (see the module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbound {
    pub channel_id: String,
    pub platform: String,
    pub chat_id: String,
    pub sender_id: String,
    pub body: Body,
    pub message_id: String,
    pub reply_to_bot: bool,
    /// Known to be a private chat with the bot (a Discord direct message, a
    /// Matrix room of only the owner and the bot): it needs no list of who may
    /// give commands. Telegram and Slack tell it by the chat's id instead.
    pub direct: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Button {
    pub label: String,
    pub data: String,
}

/// What to show in the chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Outbound {
    pub text: String,
    pub buttons: Vec<Button>,
    /// Edit this message (the platform's id) instead of sending a new one.
    pub edit: Option<String>,
}

/// A message the agent starts: to one chat of one channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub channel_id: String,
    pub chat_id: String,
    pub out: Outbound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PhoneLine {
    pub serial: String,
    pub label: String,
    pub connected: bool,
    /// "ai" or "normal".
    pub mode: String,
    pub in_call: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CallLine {
    pub id: String,
    /// Local time, "11/14 20:31".
    pub when: String,
    /// The contact's name; empty when the number is not a contact.
    pub who: String,
    /// Empty: hidden number.
    pub number: String,
    /// The first line of the summary.
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CallDetail {
    pub id: String,
    pub when: String,
    pub who: String,
    pub number: String,
    pub summary: String,
    /// The start of the dialogue, at most [TRANSCRIPT_MAX_CHARS].
    pub transcript: String,
    /// The call in the web console; empty when it has no address.
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskLine {
    pub id: String,
    pub who: String,
    pub number: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrandLine {
    pub id: String,
    pub who: String,
    pub number: String,
    /// errands::QUEUED, DIALING, ON_CALL, DONE…
    pub status: String,
    /// Where it stands, in the owner's words (errands::owner_status).
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContactLine {
    pub name: String,
    pub phones: Vec<String>,
}

/// What an action came to: the structured result ([words::render] makes the
/// text in the owner's language).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Help,
    Hint,
    Usage { command: String },
    Status { version: String, phones: Vec<PhoneLine>, live_calls: usize },
    Calls { calls: Vec<CallLine> },
    Call { call: CallDetail },
    Tasks { tasks: Vec<TaskLine> },
    Decided { task: String, text: String },
    ErrandStarted { errand: ErrandLine },
    Errands { errands: Vec<ErrandLine> },
    ErrandStopped { errand: ErrandLine },
    Said,
    Answered,
    ModeSet { phone: String, mode: String },
    ModeFailed { phone: String, reason: String },
    Contacts { contacts: Vec<ContactLine> },
    ContactKindSet { list: String, number: String, name: String },
    Confirm { code: String, summary: String },
    Dropped,
    Expired,
    TooMany { limit: u32 },
    Closed,
    NotFound { what: String },
    NoContact { what: String },
    ManyContacts { names: Vec<String> },
    /// The line a scheduled call needs is held then (`line_taken`), or a call
    /// now would run into a scheduled one (`line_reserved`): by `who` at `when`.
    LineHeld { code: String, who: String, when: String },
    Failed { code: String },
}

/// What the pre-dial look knows for a chat's errand: whether the owner's name
/// is set and where the number called is (the same look as the console's,
/// without the model).
fn errand_known(rt: &RuntimeSettings, number: &str) -> crate::preflight::Known {
    crate::preflight::Known {
        owner_named: !rt.owner_name.trim().is_empty(),
        region: crate::place_habits::for_number(number, &errands::home_region(rt)),
    }
}

/// An error code of an action (the web API's codes) as an outcome.
pub fn error_outcome(code: &str) -> Outcome {
    match code {
        "question_closed" => Outcome::Closed,
        other => Outcome::Failed { code: other.to_string() },
    }
}

/// The model's reading of the owner's `text`. Its time to call stands; only
/// when it gave none is one read from the text itself, and only a plain one
/// ([crate::errand_plan::call_time_in]: a full date and time before the words
/// asking for the call, no weekday, no booking named before). Either way the
/// owner confirms the date, weekday, time and phone before anything is set.
fn with_call_time(action: Action, text: &str) -> Action {
    match action {
        Action::Errand { target, task, when, grab_min } if when.trim().is_empty() => {
            let read = crate::errand_plan::call_time_in(text, chrono::Local::now().naive_local(), locale::notify_lang());
            let when = read.map(|t| t.format("%Y-%m-%dT%H:%M").to_string()).unwrap_or_default();
            Action::Errand { target, task, when, grab_min }
        }
        other => other,
    }
}

/// A scheduled call's minutes of redialing, read from the owner's `text`
/// ("打 10 分鐘", "keep calling for 45 minutes";
/// [crate::errand_plan::grab_minutes_in]) when none is set yet. None read:
/// the default. The owner sees them on the card before anything is set. A
/// call now from a chat never redials: nothing is read for it.
fn with_grab_minutes(action: Action, text: &str) -> Action {
    match action {
        Action::Errand { target, task, when, grab_min: None } if !when.trim().is_empty() => {
            let grab_min = crate::errand_plan::grab_minutes_in(text);
            Action::Errand { target, task, when, grab_min }
        }
        other => other,
    }
}

/// An errand refused ([errands::Refusal]), with the errand holding the line when it says one.
fn refusal_outcome(r: errands::Refusal) -> Outcome {
    match r.holder {
        Some(h) => {
            let who = if h.name.trim().is_empty() { h.number.trim().to_string() } else { h.name.trim().to_string() };
            let when = crate::errand_plan::stamp_label(locale::notify_lang(), &h.scheduled_at);
            Outcome::LineHeld { code: r.code.to_string(), who, when }
        }
        None => error_outcome(r.code),
    }
}

/// A question from the AI on a call, open in a chat.
#[derive(Debug, Clone)]
struct OpenQuestion {
    errand: String,
    id: String,
    options: Vec<String>,
    until: Instant,
}

/// What one chat was shown last (the numbers in its lists), and the AI's
/// question open in it.
#[derive(Default)]
struct Memory {
    calls: Vec<String>,
    tasks: Vec<String>,
    errands: Vec<String>,
    phones: Vec<String>,
    question: Option<OpenQuestion>,
}

/// A secret as it may appear in a reply: as it is, and percent-encoded the
/// way a URL carries it (upper- and lower-case hex).
fn secret_forms(s: &str) -> Vec<String> {
    let mut up = String::new();
    let mut low = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            up.push(b as char);
            low.push(b as char);
        } else {
            up.push_str(&format!("%{b:02X}"));
            low.push_str(&format!("%{b:02x}"));
        }
    }
    let mut out = vec![s.to_string()];
    for f in [up, low] {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn first_line(s: &str, max: usize) -> String {
    clip(s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""), max)
}

fn local_time(stamp: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(stamp.trim())
        .map(|t| t.with_timezone(&chrono::Local).format("%m/%d %H:%M").to_string())
        .unwrap_or_else(|_| stamp.chars().take(16).collect())
}

fn local_day(stamp: &str) -> Option<NaiveDate> {
    chrono::DateTime::parse_from_rfc3339(stamp.trim())
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

fn in_progress(c: &CallRecord) -> bool {
    matches!(c.status.as_str(), "ringing" | "active")
}

/// Never picked up: no "active" mark (the AI or the owner never answered).
fn missed(c: &CallRecord) -> bool {
    !in_progress(c) && !c.events.iter().any(|e| e == "active")
}

/// What a chat or MCP lookup may send ([crate::errands::dialogue_for_models]):
/// an errand's masked words, none when its values can no longer be masked.
/// A call that is not an errand is unchanged.
fn transcript_for_outside(errands: &crate::errands::ErrandStore, rec: &CallRecord, notes: &crate::calls::CallNotes) -> String {
    crate::errands::dialogue_for_models(errands, &rec.id, crate::errands::is_errand_record(&rec.events), notes).unwrap_or_default()
}

fn scam(c: &CallRecord) -> bool {
    c.status == "blocked_spam" || c.events.iter().any(|e| e == "persona_stall_spam" || e == "blocked_spam")
}

/// An item named in a chat: its number in the list last shown there ("2",
/// "#2"), its id, or a unique start of its id (at least 4 characters).
fn pick_ref(listed: &[String], known: &[String], r: &str) -> Option<String> {
    let r = r.trim();
    if r.is_empty() {
        return None;
    }
    let n = r.trim_start_matches('#');
    if n.len() <= 3 {
        if let Ok(i) = n.parse::<usize>() {
            return (i >= 1).then(|| listed.get(i - 1).cloned()).flatten();
        }
    }
    if let Some(k) = known.iter().find(|k| k.eq_ignore_ascii_case(r)) {
        return Some(k.clone());
    }
    if r.chars().count() >= 4 {
        let low = r.to_ascii_lowercase();
        let hits: Vec<&String> = known.iter().filter(|k| k.to_ascii_lowercase().starts_with(&low)).collect();
        if hits.len() == 1 {
            return Some(hits[0].clone());
        }
    }
    None
}

/// A typed answer to a confirmation: 1 = go ahead, 2 = drop it, and the
/// same in the nine languages' yes / no words. The whole message only.
fn yes_no(text: &str) -> Option<bool> {
    words::typed_yes_no(text)
}

/// A short reply that means "don't call" (any language), so it is not taken
/// as the answer to a card's questions. Longer text (「不要吧台的位子」) is an answer.
fn looks_like_cancel(text: &str) -> bool {
    let t: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation() && !"，。！？、～…".contains(*c))
        .flat_map(char::to_lowercase)
        .collect();
    const EXACT: &[&str] = &[
        "2", "２", "no", "nope", "stop", "cancel", "dontcall", "nevermind", "不要", "不用", "取消", "算了", "不打了",
        "不要打了", "不用打了", "別打了", "别打了", "先不要", "やめて", "やめる", "キャンセル", "いいです", "취소", "그만",
        "하지마", "cancelar", "annuler", "abbrechen", "nein", "não", "nao",
    ];
    const LEAD: &[&str] = &["取消", "不要打", "不用打", "別打", "别打", "算了", "cancel", "キャンセル", "취소"];
    EXACT.contains(&t.as_str()) || (t.chars().count() <= 8 && LEAD.iter().any(|l| t.starts_with(l)))
}

/// A number of one or two digits typed alone: what a checklist card that asks
/// "which time" or "how many" may be answered with.
fn typed_number(text: &str) -> bool {
    let t = text.trim();
    let n = t.chars().count();
    (1..=2).contains(&n) && t.chars().all(|c| c.is_ascii_digit() || ('０'..='９').contains(&c))
}

fn json_strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn json_choices(v: Option<&Value>) -> Vec<crate::errands::checklist::Choice> {
    let Some(rows) = v.and_then(Value::as_array) else { return Vec::new() };
    rows.iter()
        .filter_map(|row| {
            let item = row.get("item").and_then(Value::as_str)?.to_string();
            let candidates = json_strings(row.get("candidates"));
            (!item.is_empty() && !candidates.is_empty()).then_some(crate::errands::checklist::Choice { item, candidates })
        })
        .collect()
}

fn body_has_answer(body: &Value, id: &str) -> bool {
    body.get("answers").and_then(|a| a.get(id)).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

fn merge_filled(body: &mut Value, filled: &crate::errands::checklist::Filled) {
    let answers = body.as_object_mut().unwrap().entry("answers").or_insert_with(|| json!({}));
    let Some(map) = answers.as_object_mut() else { return };
    // A value given only for this call is not a note. The chat stores one through
    // [merge_popup], on the same answers map the console's popup uses.
    let private = crate::errands::checklist::each_time_ids();
    for (k, v) in filled.answers.iter().chain(filled.extra.iter()).filter(|(k, _)| !private.contains(k)) {
        map.insert(k.clone(), json!(v));
    }
    if !filled.left_over.trim().is_empty() {
        let prev = map.get("note").and_then(Value::as_str).unwrap_or("").trim();
        let note = if prev.is_empty() { filled.left_over.clone() } else { format!("{prev}\n{}", filled.left_over) };
        map.insert("note".into(), json!(note));
    }
}

/// Popup answers onto the same `answers` map the console sends. [crate::errands::checklist::take_each_time]
/// pulls them off that map onto the snapshot, so they are not the task, the note, or the script.
fn merge_popup(body: &mut Value, taken: &BTreeMap<String, String>) {
    if taken.is_empty() {
        return;
    }
    let Some(map) = body.as_object_mut().and_then(|o| o.entry("answers").or_insert_with(|| json!({})).as_object_mut()) else {
        return;
    };
    for (k, v) in taken {
        map.insert(k.clone(), json!(v));
    }
}

/// The owner's own card, one line per popup item just taken: the label and the words they typed.
fn popup_echo(lang: locale::Lang, taken: &BTreeMap<String, String>) -> String {
    let template = chat_phrase(lang, "ck_got");
    if template.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for (id, value) in taken {
        let Some(label) = known_label(lang, id) else { continue };
        lines.push(words::fmt(&template, &[&label, value]));
    }
    lines.join("\n")
}

/// `key` filled with the labels of `ids`. None when there is no label or no sentence.
fn item_line(lang: locale::Lang, key: &str, ids: &[String]) -> Option<String> {
    let labels: Vec<String> = ids.iter().filter_map(|id| known_label(lang, id)).collect();
    let template = chat_phrase(lang, key);
    (!labels.is_empty() && !template.is_empty()).then(|| words::fmt(&template, &[&join_labels(lang, &labels)]))
}

/// The number a card's errand calls: the one written, else the one its contact
/// resolved to when the card was made (`ck_number`, dropped before the call).
fn errand_number(body: &Value) -> String {
    ["number", "ck_number"]
        .iter()
        .filter_map(|k| body.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|n| !n.is_empty())
        .unwrap_or("")
        .to_string()
}

/// The line saying the chat did not take an address, a birthday or an id
/// number (`kinds`), and where to fill them in. None when nothing was dropped.
fn private_line(lang: locale::Lang, kinds: &[String]) -> Option<String> {
    let labels: Vec<String> = kinds.iter().filter_map(|id| known_label(lang, id)).collect();
    let template = chat_phrase(lang, "ck_private_not_taken");
    (!labels.is_empty() && !template.is_empty()).then(|| words::fmt(&template, &[&join_labels(lang, &labels)]))
}

/// `text` with one more line under it, when there is one.
fn with_line(text: &str, line: Option<&str>) -> String {
    match line {
        Some(line) if text.trim().is_empty() => line.to_string(),
        Some(line) => format!("{text}\n{line}"),
        None => text.to_string(),
    }
}

fn chat_phrase(lang: locale::Lang, key: &str) -> String {
    let texts = crate::locales_store::texts(crate::locales_store::TextFile::Chat, lang);
    texts.get(key).unwrap_or("").to_string()
}

fn errand_phrase(lang: locale::Lang, key: &str) -> Option<String> {
    let texts = crate::locales_store::texts(crate::locales_store::TextFile::Errand, lang);
    let line = texts.get(key)?;
    if line.is_empty() || line == key { None } else { Some(line.to_string()) }
}

/// The name of an item in the owner's language, when there is one. An item
/// without a name is never shown under its code.
fn known_label(lang: locale::Lang, id: &str) -> Option<String> {
    errand_phrase(lang, &format!("ek_item_{id}")).filter(|s| !hidden_marker(s))
}

fn item_label(lang: locale::Lang, id: &str) -> String {
    known_label(lang, id).unwrap_or_else(|| id.to_string())
}

fn join_labels(lang: locale::Lang, labels: &[String]) -> String {
    let sep = match lang {
        locale::Lang::ZhTw | locale::Lang::ZhCn | locale::Lang::Ja => "、",
        _ => ", ",
    };
    labels.join(sep)
}

/// `{"set": true}` is how the API hides an address, a birthday or an id number.
/// It is not a value to show, store or echo.
fn hidden_marker(text: &str) -> bool {
    let t = text.trim();
    if !t.starts_with('{') {
        return false;
    }
    serde_json::from_str::<Value>(t).ok().is_some_and(|v| v.get("set").and_then(Value::as_bool) == Some(true) && v.get("text").is_none())
}

fn shown_piece(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || hidden_marker(t) { None } else { Some(t.to_string()) }
}

fn filled_echo(filled: &crate::errands::checklist::Filled) -> String {
    let mut parts: Vec<String> = filled.answers.values().chain(filled.extra.values()).filter_map(|v| shown_piece(v)).collect();
    if let Some(left) = shown_piece(&filled.left_over) {
        parts.push(left);
    }
    parts.join("\n")
}

/// The line a question is shown under: its own words, else the item's name.
fn question_line(lang: locale::Lang, questions: &Value, id: &str) -> Option<String> {
    let asked = questions.get(id).and_then(Value::as_str).and_then(shown_piece);
    asked.or_else(|| known_label(lang, id))
}

fn again_block(lang: locale::Lang, ids: &[String], questions: &Value, choices: &[crate::errands::checklist::Choice], echo: &str) -> String {
    let lines_of: Vec<(String, String)> = ids.iter().filter_map(|id| Some((id.clone(), question_line(lang, questions, id)?))).collect();
    let mut lines = Vec::new();
    if !echo.trim().is_empty() {
        lines.push(echo.trim().to_string());
    }
    let head = chat_phrase(lang, "ck_card_again");
    let labels: Vec<String> = ids.iter().filter_map(|id| known_label(lang, id)).collect();
    if !head.is_empty() && !labels.is_empty() {
        lines.push(words::fmt(&head, &[&join_labels(lang, &labels)]));
    }
    for (_, line) in &lines_of {
        lines.push(format!("- {line}"));
    }
    for choice in choices {
        if !ids.contains(&choice.item) {
            continue;
        }
        for (i, cand) in choice.candidates.iter().enumerate().take(2) {
            if let Some(shown) = shown_piece(cand) {
                lines.push(format!("{}. {shown}", i + 1));
            }
        }
    }
    lines.join("\n")
}

struct Offer {
    spec: String,
    sure: bool,
    text: String,
    missing: Vec<String>,
    questions: Value,
    /// Missing items a typed number answers (how many people).
    digits: Vec<String>,
    choices: Value,
    optional: Vec<String>,
    /// Popup item ids (address, birthday, id number) this card may take.
    popup: Vec<String>,
    gaps: bool,
}

/// `{key, question}` rows from the spec-derived preflight fields.
fn asked_pairs(rows: &[Value]) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|row| {
            let key = row.get("key").and_then(Value::as_str)?.trim().to_string();
            if key.is_empty() || hidden_marker(&key) {
                return None;
            }
            let question = row.get("question").and_then(Value::as_str).unwrap_or("").trim().to_string();
            Some((key, question))
        })
        .collect()
}

/// Whether the card may list `id` under "can also add": it has a name in the
/// owner's language. Which details are offered is the checklist's own list
/// (its `optional`): a choice made ahead with a question (a waiting list, a
/// substitute) is on it, an alternative they offer or an extra fee is not, as
/// it is decided on the call. The card only never shows one by its code.
fn listable(lang: locale::Lang, id: &str) -> bool {
    known_label(lang, id).is_some()
}

fn offer_of(lang: locale::Lang, view: &Value, missing_rows: &[Value], optional_rows: &[Value]) -> Offer {
    offer_card(lang, view, missing_rows, optional_rows, true)
}

/// [offer_of] for a chat card (`takes_private`: the owner can reply with a popup
/// item) or an MCP client's card (they still fill those in the console or the app).
fn offer_card(lang: locale::Lang, view: &Value, missing_rows: &[Value], optional_rows: &[Value], takes_private: bool) -> Offer {
    let spec = view.get("spec").and_then(Value::as_str).unwrap_or("").to_string();
    let confirm = json_strings(view.get("confirm"));
    // An address, a birthday or an id number. A chat can reply with one; an MCP client's card cannot.
    let popup: Vec<String> = view
        .get("popup")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.get("item").and_then(Value::as_str).map(str::to_string)).collect())
        .unwrap_or_default();
    let choices = view.get("time_choices").cloned().unwrap_or_else(|| json!([]));
    let asked = asked_pairs(missing_rows);
    let missing: Vec<String> = asked.iter().map(|(key, _)| key.clone()).collect();
    let digits: Vec<String> =
        missing_rows.iter().filter(|r| r.get("type").and_then(Value::as_str) == Some("party")).filter_map(|r| r.get("key").and_then(Value::as_str).map(str::to_string)).collect();
    let questions: serde_json::Map<String, Value> = asked.iter().filter(|(_, q)| shown_piece(q).is_some()).map(|(k, q)| (k.clone(), json!(q))).collect();
    let mut lines = Vec::new();
    if let Some(label) = view.get("label").and_then(Value::as_str).and_then(shown_piece) {
        lines.push(label);
    }
    if !confirm.is_empty() {
        let head = chat_phrase(lang, "ck_card_confirm");
        if !head.is_empty() {
            lines.push(words::fmt(&head, &[&join_labels(lang, &confirm)]));
        }
    }
    for (id, question) in &asked {
        if let Some(line) = shown_piece(question).or_else(|| known_label(lang, id)) {
            lines.push(format!("- {line}"));
        }
    }
    if let Some(rows) = choices.as_array() {
        for row in rows {
            for (i, cand) in json_strings(row.get("candidates")).iter().enumerate().take(2) {
                if let Some(shown) = shown_piece(cand) {
                    lines.push(format!("{}. {shown}", i + 1));
                }
            }
        }
    }
    let mut optional: Vec<String> = Vec::new();
    for (id, _) in asked_pairs(optional_rows) {
        if !missing.contains(&id) && !popup.contains(&id) && !optional.contains(&id) && listable(lang, &id) {
            optional.push(id);
        }
    }
    if !optional.is_empty() {
        let labels: Vec<String> = optional.iter().filter_map(|id| known_label(lang, id)).collect();
        let head = chat_phrase(lang, "ck_card_more");
        if !head.is_empty() {
            lines.push(words::fmt(&head, &[&join_labels(lang, &labels)]));
        }
    }
    let private: Vec<String> = popup.iter().filter_map(|id| known_label(lang, id)).collect();
    let head = chat_phrase(lang, if takes_private { "ck_card_optional" } else { "ck_mcp_private" });
    if !head.is_empty() && !private.is_empty() {
        lines.push(words::fmt(&head, &[&join_labels(lang, &private)]));
    }
    if let Some(warns) = view.get("warn").and_then(Value::as_array) {
        for warn in warns {
            if let Some(line) = warn.as_str().and_then(shown_piece) {
                lines.push(line);
            }
        }
    }
    let gaps = !missing.is_empty() || choices.as_array().is_some_and(|a| !a.is_empty()) || !optional.is_empty();
    let sure = view.get("sure").and_then(Value::as_bool) == Some(true);
    Offer { spec, sure, text: lines.join("\n"), missing, questions: Value::Object(questions), digits, choices, optional, popup, gaps }
}

/// The line under a row of the errand list: what is still missing, for a call
/// that has not ended. Nothing for a call that is over or has nothing missing.
fn checklist_list_state(e: &Errand) -> Option<String> {
    if e.is_final() {
        return None;
    }
    let list = e.checklist.as_ref()?;
    let lang = locale::notify_lang();
    let open: Vec<String> = list
        .items
        .iter()
        .filter(|i| i.need == crate::errands::checklist::Need::BeforeDial && i.share != crate::errands::checklist::Share::EachTime && i.owner.is_none())
        .filter_map(|i| known_label(lang, &i.id))
        .collect();
    let template = chat_phrase(lang, "ck_list_open");
    if open.is_empty() || template.is_empty() {
        return None;
    }
    Some(words::fmt(&template, &[&join_labels(lang, &open)]))
}

/// The lines the notification adds to an errand's result (an order past the
/// owner's limit, what the AI said past their leave, "do not call again"),
/// for a chat reply; empty for a result with none of them. A fallback is
/// named by the status already.
fn errand_result_notice(e: &Errand) -> String {
    let Some(r) = e.result.as_ref() else { return String::new() };
    let exceeded: Vec<String> = r
        .said_commitments
        .iter()
        .filter(|c| c.exceeded_authority && !c.text.trim().is_empty())
        .map(|c| c.text.trim().to_string())
        .collect();
    let do_not_call = r.next_call_hint.as_ref().is_some_and(|h| h.do_not_call);
    let outcome = if r.outcome == "fallback" { "" } else { r.outcome.as_str() };
    words::errand_notice(locale::notify_lang(), outcome, r.over_limit_accepted, &exceeded, do_not_call)
}

fn errand_line_listed(e: &Errand) -> ErrandLine {
    let mut line = Controller::errand_line(e);
    if let Some(extra) = checklist_list_state(e) {
        line.state = format!("{}\n{}", line.state, extra);
    }
    line
}

fn reply(o: &Outcome, w: &Words) -> Outbound {
    if let Some(text) = checklist_fail_text(o) {
        return Outbound { text, ..Default::default() };
    }
    Outbound { text: words::render(o, w), ..Default::default() }
}

/// A checklist refusal the owner can read. The sentence, never the English code.
pub fn owner_fail_line(code: &str) -> Option<String> {
    let key = match code {
        "bad_spec" => "ck_bad_spec",
        "spec_mismatch" => "ck_spec_mismatch",
        "need_reference" => "ck_need_reference",
        "model_unreachable" => "ck_model_unreachable",
        _ => return None,
    };
    let text = chat_phrase(locale::notify_lang(), key);
    (!text.is_empty()).then_some(text)
}

/// A checklist refusal the chat room received. The owner sees the chat line,
/// never the English code.
fn checklist_fail_text(o: &Outcome) -> Option<String> {
    let Outcome::Failed { code } = o else { return None };
    owner_fail_line(code)
}

/// [nlu::read] with several Gemini keys (the main key, then the backup keys):
/// the first that is not resting; on at once to the next when one reaches its
/// limit or is refused ([crate::gemini_live::key_ring::with_keys], the resting
/// times Live calls share). Anything else, or no answer within [nlu::TIMEOUT]
/// for all of it: None. The keys never show in the log.
async fn read_with_keys(http: &reqwest::Client, base: &str, keys: &[String], text: &str, today: chrono::NaiveDate) -> Option<Action> {
    let url = format!("{}/v1beta/models/{}:generateContent", base.trim_end_matches('/'), nlu::MODEL);
    let url = url.as_str();
    let ask = crate::gemini_live::key_ring::with_keys(keys, "chat command", |key| async move {
        let mut strict = true;
        loop {
            let resp = http
                .post(url)
                .header("x-goog-api-key", key.as_str())
                .json(&nlu::request_body(text, today, strict))
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("chat command request: {}", e.without_url()))?;
            let status = resp.status();
            let body = resp.text().await.map_err(|e| anyhow::anyhow!("chat command answer: {}", e.without_url()))?;
            // A setting the model does not take comes back as a bare 400: once more without it.
            if status.as_u16() == 400 && strict {
                strict = false;
                continue;
            }
            if !status.is_success() {
                let body: String = body.chars().take(300).collect();
                anyhow::bail!("chat command model status {}: {body}", status.as_u16());
            }
            return Ok(body);
        }
    });
    match tokio::time::timeout(nlu::TIMEOUT, ask).await {
        Ok(Ok(body)) => nlu::parse_answer(&body),
        Ok(Err(e)) => {
            let why = e.to_string();
            warn!("chat command model refused the request or failed: {}", why.split(": ").next().unwrap_or(""));
            None
        }
        Err(_) => {
            warn!("chat command model did not answer in {} s", nlu::TIMEOUT.as_secs());
            None
        }
    }
}

/// A typed 1 / 2 cannot pick one card. The buttons still can.
fn use_button(w: &Words) -> Outbound {
    Outbound { text: w.use_button.to_string(), ..Default::default() }
}

/// This chat has no buttons, and a card is already waiting.
fn finish_first(w: &Words) -> Outbound {
    Outbound { text: w.finish_first.to_string(), ..Default::default() }
}

/// Telegram, Discord and Slack show the yes / no buttons. Matrix does not,
/// so a card that can be answered only by its button is not sent there.
fn channel_has_buttons(rt: &RuntimeSettings, channel_id: &str) -> bool {
    let kind = if channel_id == ENV_TELEGRAM {
        "telegram"
    } else {
        match rt.notify_channels.iter().find(|c| c.id == channel_id) {
            Some(c) => c.kind.as_str(),
            None => return false,
        }
    };
    matches!(kind, "telegram" | "discord" | "slack")
}

fn chat_has_buttons(rt: &RuntimeSettings, chat: &str) -> bool {
    let channel = chat.split_once('|').map(|(id, _)| id).unwrap_or(chat);
    channel_has_buttons(rt, channel)
}

/// A confirmation card: the summary, its code, yes / no buttons.
fn confirm_card(code: &str, summary: String, w: &Words) -> Outbound {
    Outbound {
        text: words::render(&Outcome::Confirm { code: code.to_string(), summary }, w),
        buttons: vec![
            Button { label: w.yes.to_string(), data: format!("k:{code}:y") },
            Button { label: w.no.to_string(), data: format!("k:{code}:n") },
        ],
        edit: None,
    }
}

/// [confirm_card], for a card that asks which time or how many: a typed number
/// answers it, so its last line does not also say 1 is yes and 2 is no. The
/// buttons settle it.
fn confirm_card_for(code: &str, summary: String, w: &Words, digits: bool) -> Outbound {
    let mut card = confirm_card(code, summary.clone(), w);
    if digits {
        let how = chat_phrase(locale::notify_lang(), "ck_card_how");
        if !how.is_empty() {
            let shown: String = code.chars().take(confirm::CODE_SHOWN).collect();
            card.text = format!("{summary}\n\n{}", words::fmt(&how, &[&shown]));
        }
    }
    card
}

/// The code of the confirmation card `out` is (its yes button), for a client
/// without buttons to answer it ([Controller::settle_external]).
pub fn confirm_code_of(out: &Outbound) -> Option<String> {
    out.buttons
        .iter()
        .find_map(|b| b.data.strip_prefix("k:")?.strip_suffix(":y").map(str::to_string))
        .filter(|c| !c.is_empty())
}

/// In an errand card's job that asked questions: the card's text without
/// them ([the task line, what follows it]), to show it again once answered.
const CARD_KEY: &str = "card";

/// The kind of an action, for the log (its text stays out of the log).
fn action_kind(a: &Action) -> &'static str {
    match a {
        Action::Help => "help",
        Action::Status => "status",
        Action::Calls(_) => "calls",
        Action::Call { .. } => "call",
        Action::Tasks => "tasks",
        Action::Decide { confirm: true, .. } => "confirm",
        Action::Decide { .. } => "ignore",
        Action::Errand { .. } => "errand",
        Action::Errands => "errands",
        Action::Cancel { .. } => "cancel",
        Action::Say { .. } => "say",
        Action::Answer { .. } => "answer",
        Action::Mode { .. } => "mode",
        Action::Contacts { .. } => "contacts",
        Action::SetContactKind { .. } => "set_contact_kind",
    }
}

/// Operates the agent for the chats that may (see the module documentation).
pub struct Controller {
    state: CallsState,
    confirms: Confirmations,
    limits: access::Limits,
    memory: Mutex<HashMap<String, Memory>>,
    pushes: broadcast::Sender<Push>,
    gemini_base: String,
    /// Groups told how to add a sender list ([access::Verdict::NeedsList]): when.
    hinted: Mutex<HashMap<String, Instant>>,
}

/// Who sent a command through the API (`POST /calls/api/control/inbound`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiCaller {
    /// With the console password (or none is set): the owner.
    Owner,
    /// With the MCP token (MCP switched on): what an MCP client may do
    /// ([crate::mcp]), under its limits.
    Mcp,
}

/// Why an API command got no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiRefused {
    /// The sender is not on the list of who may give commands there.
    NotOnList,
    /// Over the messages-per-minute limit.
    TooMany,
}

/// How often a group without a sender list is told how to add one.
const LIST_HINT_EVERY: Duration = Duration::from_secs(10 * 60);

/// What a group without a sender list is told (`{id}`: the sender's id).
fn list_hint_text(lang: locale::Lang) -> &'static str {
    use locale::Lang;
    match lang {
        Lang::ZhTw => "要在這裡下指令，請先到 Bageo 控制台的設定頁，在這個聊天室的「可以下指令的人」填上你的 ID。你的 ID：{id}",
        Lang::ZhCn => "要在这里下指令，请先到 Bageo 控制台的设置页，在这个聊天室的“可以下指令的人”填上你的 ID。你的 ID：{id}",
        Lang::Ja => "ここから操作するには、Bageo コンソールの設定ページで、このチャットの「操作できる人」にあなたの ID を入れてください。あなたの ID：{id}",
        Lang::Ko => "여기서 명령하려면 Bageo 콘솔 설정 페이지에서 이 채팅의 '명령할 수 있는 사람'에 내 ID를 넣으세요. 내 ID: {id}",
        Lang::Es => "Para dar comandos aquí, en la configuración de la consola de Bageo añade tu ID en «Quién puede dar comandos» de este chat. Tu ID: {id}",
        Lang::Fr => "Pour donner des commandes ici, ajoutez votre ID dans « Qui peut donner des commandes » de ce chat, dans les réglages de la console Bageo. Votre ID : {id}",
        Lang::De => "Um hier Befehle zu geben, trage in den Einstellungen der Bageo-Konsole deine ID unter „Wer Befehle geben darf“ für diesen Chat ein. Deine ID: {id}",
        Lang::Pt => "Para dar comandos aqui, coloque seu ID em “Quem pode dar comandos” deste chat, nas configurações do console do Bageo. Seu ID: {id}",
        Lang::En | Lang::Ext(_) => "To give commands here, add your ID under “Who may give commands” for this chat in the Bageo console's settings. Your ID: {id}",
    }
}

impl Controller {
    pub fn new(state: CallsState) -> Arc<Self> {
        Self::with(state, CONFIRM_TTL, nlu::GEMINI_BASE)
    }

    /// [Controller::new] with another confirmation time and Gemini address (tests).
    pub fn with(state: CallsState, confirm_ttl: Duration, gemini_base: &str) -> Arc<Self> {
        let (pushes, _) = broadcast::channel(32);
        Arc::new(Self {
            state,
            confirms: Confirmations::new(confirm_ttl),
            limits: access::Limits::default(),
            memory: Mutex::new(HashMap::new()),
            pushes,
            gemini_base: gemini_base.trim_end_matches('/').to_string(),
            hinted: Mutex::new(HashMap::new()),
        })
    }

    /// The agent's settings now.
    pub fn settings(&self) -> Arc<RuntimeSettings> {
        self.state.settings_store.snapshot()
    }

    /// Where errand `id`'s result stands on its checklist, item codes and
    /// states only ([crate::mcp]'s list adds it). None without one.
    pub(crate) fn errand_checklist_brief(&self, id: &str) -> Option<serde_json::Value> {
        errands::checklist_brief(&self.state.errands, id)
    }

    /// Messages the agent starts (the AI's questions during a call).
    pub fn subscribe(&self) -> broadcast::Receiver<Push> {
        self.pushes.subscribe()
    }

    fn mem<R>(&self, chat: &str, f: impl FnOnce(&mut Memory) -> R) -> R {
        let mut all = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        f(all.entry(chat.to_string()).or_default())
    }

    /// The answer to one message, or None: send nothing (see the module documentation).
    pub async fn handle(&self, m: &Inbound) -> Option<Outbound> {
        let rt = self.settings();
        let grant = match access::check(&rt, m) {
            access::Verdict::Allow(grant) => grant,
            access::Verdict::NeedsList => {
                warn!(
                    channel = m.channel_id.as_str(),
                    platform = m.platform.as_str(),
                    chat = m.chat_id.as_str(),
                    sender = m.sender_id.as_str(),
                    "chat command in a group without a list of who may give commands: not run"
                );
                return self.list_hint(&rt, m);
            }
            access::Verdict::Deny => {
                warn!(
                    channel = m.channel_id.as_str(),
                    platform = m.platform.as_str(),
                    chat = m.chat_id.as_str(),
                    sender = m.sender_id.as_str(),
                    "chat command from a chat or sender that may not give commands: no answer"
                );
                return None;
            }
        };
        if !self.limits.allow_message(&grant.chat, rt.control_commands_per_minute) {
            warn!(chat = grant.chat.as_str(), "chat over its messages-per-minute limit: no answer");
            return None;
        }
        let w = for_lang(locale::notify_lang());
        let out = match &m.body {
            Body::Button(data) => self.on_button(&rt, &grant.chat, m, data, w).await?,
            Body::Text(text) => self.on_text(&rt, &grant.chat, m, text, w).await?,
        };
        Some(self.scrub(&rt, out))
    }

    /// A group switched on without a list of who may give commands: say how
    /// to add one (with the sender's id), at most once per [LIST_HINT_EVERY]
    /// per chat, only for a typed message.
    fn list_hint(&self, rt: &RuntimeSettings, m: &Inbound) -> Option<Outbound> {
        if !matches!(m.body, Body::Text(_)) || m.sender_id.trim().is_empty() {
            return None;
        }
        let key = access::chat_key(&m.channel_id, &m.chat_id);
        {
            let mut hinted = self.hinted.lock().unwrap_or_else(|e| e.into_inner());
            if hinted.get(&key).is_some_and(|t| t.elapsed() < LIST_HINT_EVERY) {
                return None;
            }
            hinted.insert(key, Instant::now());
        }
        let sender: String = m.sender_id.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        let text = list_hint_text(locale::notify_lang()).replace("{id}", &sender);
        Some(self.scrub(rt, Outbound { text, ..Default::default() }))
    }

    async fn on_text(&self, rt: &RuntimeSettings, chat: &str, m: &Inbound, text: &str, w: &'static Words) -> Option<Outbound> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        // A reply to the bot while a live call question waits answers that call
        // first, ahead of confirmation/cancel shortcuts (e.g. "1", "2", "no", "cancel").
        if !text.starts_with('/') && m.reply_to_bot {
            if let Some(q) = self.open_question(chat) {
                return Some(reply(&self.answer_with(chat, Some(q), text), w));
            }
        }
        // A stateless API call is not a reply in the chat, and it is not a
        // typed yes or no to a card waiting under that call's own key.
        // A number typed to a card that asks which time or how many answers that card.
        // It is not yes or no, and the card is the one the reply names, not one left in the chat.
        let picking = m.platform != "api" && typed_number(text) && self.confirms.digit_answers(chat, &m.sender_id, m.reply_to_bot);
        if m.platform != "api" && !picking {
            if let Some(yes) = yes_no(text) {
                match self.confirms.typed(chat) {
                    confirm::TypedReply::Absent => {}
                    // Several cards, or the one card is from an MCP client.
                    confirm::TypedReply::UseButton => {
                        if !chat_has_buttons(rt, chat) {
                            if let Some(job) = self.confirms.take_oldest_owner(chat, &m.sender_id) {
                                let o = if yes { self.execute(rt, chat, job).await } else { Outcome::Dropped };
                                return Some(reply(&o, w));
                            }
                            return Some(finish_first(w));
                        }
                        return Some(use_button(w));
                    }
                    confirm::TypedReply::One => {
                        return Some(reply(&self.settle(rt, chat, &m.sender_id, None, yes).await, w));
                    }
                }
            }
        }
        // A reply to a card that asked questions is their answer: the call goes ahead with it.
        // A short "cancel" (不要打了／cancel) to that card drops it instead.
        // An MCP client's card is not one of these, and is not replaced by the new card.
        if !text.starts_with('/') && (m.reply_to_bot || picking) {
            let n = self.confirms.live_gapped(chat, &m.sender_id);
            if looks_like_cancel(text) && !picking && self.confirms.has_gapped_errand(chat) {
                if n > 1 {
                    return Some(if chat_has_buttons(rt, chat) { use_button(w) } else { finish_first(w) });
                }
                let dropped = self.confirms.take_gapped_errand(chat, &m.sender_id).is_some();
                let o = if dropped { Outcome::Dropped } else { Outcome::Expired };
                return Some(reply(&o, w));
            }
            if n > 1 {
                return Some(if chat_has_buttons(rt, chat) { use_button(w) } else { finish_first(w) });
            }
            if let Some(Job::Errand { body }) = self.confirms.take_gapped_errand(chat, &m.sender_id) {
                if body.get("ck_on").and_then(Value::as_bool) == Some(true) {
                    return Some(self.checklist_answered(rt, chat, &m.sender_id, body, text, w).await);
                }
                let mut body = body;
                let (note, cut) = self.old_path_note(rt, &body, text);
                let line = private_line(locale::notify_lang(), &cut);
                if !cut.is_empty() && note.trim().is_empty() {
                    return Some(self.old_card_again(chat, &m.sender_id, body, line.as_deref().unwrap_or(""), w));
                }
                body["answers"] = json!({ "note": note });
                // A scheduled call never goes ahead on a reply: its card comes
                // again with the answer in it, for the owner's yes.
                if body.get("scheduled_at").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) {
                    return Some(self.card_again(chat, &m.sender_id, body, &with_line(&note, line.as_deref()), w));
                }
                let out = reply(&self.execute(rt, chat, Job::Errand { body }).await, w);
                return Some(Outbound { text: with_line(&out.text, line.as_deref()), ..out });
            }
            // None of the sender's own: the one MCP client's card in this chat
            // that asked questions takes the reply (the sender may give commands
            // here). It stays the MCP client's card: shown again with the
            // answer, settled only by its button.
            if n == 0 && self.confirms.live_gapped_mcp(chat) == 1 {
                if looks_like_cancel(text) && !picking {
                    return Some(use_button(w));
                }
                if let Some(Job::Errand { body }) = self.confirms.take_gapped_mcp(chat) {
                    if body.get("ck_on").and_then(Value::as_bool) == Some(true) {
                        return Some(self.checklist_answered(rt, chat, confirm::ANY_SENDER, body, text, w).await);
                    }
                    let mut body = body;
                    let (note, cut) = self.old_path_note(rt, &body, text);
                    let line = private_line(locale::notify_lang(), &cut);
                    if !cut.is_empty() && note.trim().is_empty() {
                        return Some(self.old_card_again(chat, confirm::ANY_SENDER, body, line.as_deref().unwrap_or(""), w));
                    }
                    body["answers"] = json!({ "note": note });
                    return Some(self.card_again(chat, confirm::ANY_SENDER, body, &with_line(&note, line.as_deref()), w));
                }
            }
        }
        let action = if text.starts_with('/') {
            match command::parse_slash(text) {
                Parsed::Action(a) => a,
                Parsed::Usage(c) => return Some(reply(&Outcome::Usage { command: c.to_string() }, w)),
                Parsed::Unknown => return Some(reply(&Outcome::Hint, w)),
            }
        } else {
            match self.understand(rt, text).await {
                Some(a) => a,
                None => return Some(reply(&Outcome::Hint, w)),
            }
        };
        let action = with_grab_minutes(action, text);
        info!(chat, action = action_kind(&action), "chat command");
        Some(self.run(rt, chat, &m.sender_id, action, !text.starts_with('/'), w).await)
    }

    async fn on_button(&self, rt: &RuntimeSettings, chat: &str, m: &Inbound, data: &str, w: &'static Words) -> Option<Outbound> {
        if let Some(rest) = data.strip_prefix("k:") {
            let (code, yes) = rest.rsplit_once(':')?;
            let yes = match yes {
                "y" => true,
                "n" => false,
                _ => return None,
            };
            let o = self.settle(rt, chat, &m.sender_id, Some(code), yes).await;
            let edit = (!m.message_id.is_empty()).then(|| m.message_id.clone());
            return Some(Outbound { edit, ..reply(&o, w) });
        }
        if let Some(rest) = data.strip_prefix("q:") {
            let mut parts = rest.splitn(3, ':');
            let (errand, qid) = (parts.next()?, parts.next()?);
            let i: usize = parts.next()?.parse().ok()?;
            let open = self.open_question(chat).filter(|q| q.errand == errand && q.id == qid);
            // By its place: the label the chat got may have a private value masked.
            let o = match open.as_ref().and_then(|q| errands::question_option(&self.state.errands, &q.errand, &q.id, i).or_else(|| q.options.get(i).cloned())) {
                Some(text) => self.answer_with(chat, open, &text),
                None => Outcome::Closed,
            };
            return Some(reply(&o, w));
        }
        None
    }

    /// The owner's free text read by the model: with the main key, then the
    /// backup keys ([read_with_keys]); a main key left empty with a backup set
    /// reads on the backup.
    async fn understand(&self, rt: &RuntimeSettings, text: &str) -> Option<Action> {
        let keys = rt.gemini_keys();
        let today = chrono::Local::now().date_naive();
        let action = match keys.as_slice() {
            [] => return None,
            [one] => nlu::read(&self.state.http, &self.gemini_base, one, text, today).await?,
            _ => read_with_keys(&self.state.http, &self.gemini_base, &keys, text, today).await?,
        };
        Some(with_call_time(action, text))
    }

    /// from_model: the action is the model's reading of free text. What it
    /// would say for the owner on a live call (a line for the AI, an answer to
    /// its question) then waits for the owner's yes too: the reading may be wrong.
    async fn run(&self, rt: &RuntimeSettings, chat: &str, sender: &str, action: Action, from_model: bool, w: &'static Words) -> Outbound {
        let speaks = matches!(action, Action::Say { .. } | Action::Answer { .. });
        if !action.needs_confirmation() && !(from_model && speaks) {
            return reply(&self.perform(rt, chat, action).await, w);
        }
        match self.prepare(rt, chat, action, w).await {
            Ok((job, summary)) => {
                if !chat_has_buttons(rt, chat) && self.confirms.has_live_owner(chat) {
                    return finish_first(w);
                }
                let digits = confirm::digit_question(&job);
                match self.confirms.ask(chat, sender, job) {
                    Some(code) => confirm_card_for(&code, summary, w, digits),
                    None => reply(&Outcome::Failed { code: "confirm_full".into() }, w),
                }
            }
            Err(o) => reply(&o, w),
        }
    }

    /// The owner answered the questions on a scheduled call's card: the card
    /// again, the answer under the task and the questions gone, waiting for
    /// a yes. A typed 1 counts when it is the only card in the chat; the
    /// button always does. Other cards in the chat stay. An MCP client's
    /// card (`sender` [confirm::ANY_SENDER]) comes again as one: only its
    /// button settles it.
    fn card_again(&self, chat: &str, sender: &str, mut body: Value, answer: &str, w: &Words) -> Outbound {
        let part = |i: usize| body.get(CARD_KEY).and_then(|c| c.get(i)).and_then(Value::as_str).unwrap_or("").to_string();
        let (ask, rest) = (part(0), part(1));
        if let Some(o) = body.as_object_mut() {
            o.remove("preflight_gaps");
            o.remove(CARD_KEY);
        }
        let Some(code) = self.confirms.ask(chat, sender, Job::Errand { body }) else {
            return reply(&Outcome::Failed { code: "confirm_full".into() }, w);
        };
        let card = confirm_card(&code, format!("{ask}\n{}{rest}", answer.trim()), w);
        if sender == confirm::ANY_SENDER {
            info!(chat, "MCP errand card answered: shown again for its button");
            return Outbound { text: format!("MCP · {}", card.text), ..card };
        }
        info!(chat, "scheduled errand card answered: shown again for a yes");
        card
    }

    /// The owner replied to a checklist card. Filled items go to their keys.
    /// A note does not clear a required item: that item is asked once more,
    /// then the call can go ahead with it still open. A number that answers
    /// nothing on the card asks again: it is not a note and not a yes. An
    /// address, a birthday or an id number the card's popup asks for is kept on
    /// the answers map, the same path as the console popup: this call only, not
    /// the task. The owner's card shows which item was taken, in their words.
    /// A value that fails its check is asked again. Two or more popup items, and
    /// words that do not read as one of them, are asked, not guessed. An MCP
    /// client's card still does not keep these, and points to the console or the app.
    async fn checklist_answered(&self, rt: &RuntimeSettings, chat: &str, sender: &str, mut body: Value, text: &str, w: &Words) -> Outbound {
        let lang = locale::notify_lang();
        let number = errand_number(&body);
        let home = errands::home_region(rt);
        let missing = json_strings(body.get("ck_missing"));
        let already = json_strings(body.get("ck_again"));
        let offered = |ids: Vec<String>| -> Vec<crate::errands::checklist::Offered> {
            ids.into_iter().filter_map(|id| Some(crate::errands::checklist::Offered { label: known_label(lang, &id)?, id })).collect()
        };
        let optional = offered(json_strings(body.get("ck_optional")));
        let choices = json_choices(body.get("ck_choices"));
        let open: Vec<String> = missing.iter().filter(|id| !body_has_answer(&body, id)).cloned().collect();
        let open_now = |body: &Value| -> Vec<String> {
            let mut ids: Vec<String> = missing.iter().filter(|id| !body_has_answer(body, id)).cloned().collect();
            for choice in &choices {
                if !body_has_answer(body, &choice.item) && !ids.contains(&choice.item) {
                    ids.push(choice.item.clone());
                }
            }
            ids
        };
        if typed_number(text) && !confirm::number_answers(&body, text) {
            let ids = open_now(&body);
            return self.again_card(chat, sender, body, &ids, "", None, w);
        }
        let asked = offered(open.clone());
        let popup_ids = json_strings(body.get("ck_popup"));
        let mcp = sender == confirm::ANY_SENDER;
        let bounds: Vec<String> = asked.iter().chain(&optional).map(|o| o.label.clone()).collect();
        let bound_refs: Vec<&str> = bounds.iter().map(String::as_str).collect();
        let (parse_text, labelled) = if !mcp && !popup_ids.is_empty() {
            crate::errands::checklist::cut_labelled_private(text, &bound_refs, lang)
        } else {
            (text.to_string(), Vec::new())
        };
        let mut filled = crate::errands::checklist::parse_reply_for(&parse_text, &open, &choices, &asked, &optional, lang, &number, &home);
        let mut taken: BTreeMap<String, String> = BTreeMap::new();
        let mut bad: Vec<String> = Vec::new();
        let mut dropped: Vec<String> = Vec::new();
        let mut unclear = false;
        if !mcp && !popup_ids.is_empty() {
            for (kind, value) in labelled {
                if !popup_ids.iter().any(|id| id == &kind) {
                    if !dropped.iter().any(|d| d == &kind) {
                        dropped.push(kind);
                    }
                    continue;
                }
                match crate::errands::checklist::check_popup(&kind, &value, lang, &number, &home) {
                    Some(v) => {
                        taken.insert(kind, v);
                    }
                    None => {
                        if !bad.iter().any(|b| b == &kind) {
                            bad.push(kind);
                        }
                    }
                }
            }
            let left = filled.left_over.trim().to_string();
            let open_popup: Vec<String> = popup_ids
                .iter()
                .filter(|id| !taken.contains_key(*id) && !body_has_answer(&body, id) && !bad.iter().any(|b| b == *id))
                .cloned()
                .collect();
            if bad.is_empty() && !left.is_empty() && !open_popup.is_empty() {
                match crate::errands::checklist::read_popup_text(&left, &popup_ids, &open_popup, lang, &number, &home) {
                    crate::errands::checklist::PopupRead::Taken { id, value } => {
                        taken.insert(id, value);
                        filled.left_over.clear();
                    }
                    crate::errands::checklist::PopupRead::Bad { id } => {
                        bad.push(id);
                        filled.left_over.clear();
                    }
                    crate::errands::checklist::PopupRead::Unclear => {
                        unclear = true;
                        filled.left_over.clear();
                    }
                }
            }
        }
        let private_kinds = if mcp || popup_ids.is_empty() { filled.private.clone() } else { dropped };
        let private = private_line(lang, &private_kinds);
        let ask_line = if !bad.is_empty() {
            item_line(lang, "ck_refill", &bad)
        } else if unclear {
            item_line(lang, "ck_which", &popup_ids)
        } else {
            None
        };
        let hold = !bad.is_empty() || unclear;
        let got = popup_echo(lang, &taken);
        let echo = with_line(&filled_echo(&filled), (!got.is_empty()).then_some(got.as_str()));
        let note = ask_line.as_deref().or(private.as_deref());
        let nothing_else = filled.answers.is_empty() && filled.extra.is_empty() && filled.left_over.trim().is_empty() && taken.is_empty() && !hold;
        if !private_kinds.is_empty() && nothing_else {
            let ids = open_now(&body);
            return self.again_card(chat, sender, body, &ids, "", private.as_deref(), w);
        }
        if hold && taken.is_empty() && filled.answers.is_empty() && filled.extra.is_empty() && filled.left_over.trim().is_empty() {
            let ids = open_now(&body);
            return self.again_card(chat, sender, body, &ids, "", note, w);
        }
        merge_popup(&mut body, &taken);
        merge_filled(&mut body, &filled);
        let still: Vec<String> = missing.iter().filter(|id| !body_has_answer(&body, id)).cloned().collect();
        let mut ask_now: Vec<String> = still.into_iter().filter(|id| !already.contains(id)).collect();
        for choice in &choices {
            if !body_has_answer(&body, &choice.item) && !already.contains(&choice.item) && !ask_now.contains(&choice.item) {
                ask_now.push(choice.item.clone());
            }
        }
        if hold || !ask_now.is_empty() {
            if !ask_now.is_empty() {
                let mut asked_again = already;
                for id in &ask_now {
                    if !asked_again.contains(id) {
                        asked_again.push(id.clone());
                    }
                }
                body["ck_again"] = json!(asked_again);
            }
            body["preflight_gaps"] = json!(true);
            return self.again_card(chat, sender, body, &ask_now, &echo, note, w);
        }
        let scheduled = body.get("scheduled_at").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
        let shown = with_line(&echo, note);
        if scheduled || sender == confirm::ANY_SENDER {
            return self.card_again(chat, sender, body, &shown, w);
        }
        let out = reply(&self.execute(rt, chat, Job::Errand { body }).await, w);
        let tail = (!shown.trim().is_empty()).then_some(shown.as_str());
        Outbound { text: with_line(&out.text, tail), ..out }
    }

    /// A checklist card shown again: the task, what the reply filled (`echo`),
    /// the questions `ids` still open, and a line (`note`) when one is due. It
    /// waits for the owner again; an MCP client's card stays the client's.
    #[allow(clippy::too_many_arguments)]
    fn again_card(&self, chat: &str, sender: &str, body: Value, ids: &[String], echo: &str, note: Option<&str>, w: &Words) -> Outbound {
        let lang = locale::notify_lang();
        let ask = body.get(CARD_KEY).and_then(|c| c.get(0)).and_then(Value::as_str).unwrap_or("").to_string();
        let questions = body.get("ck_questions").cloned().unwrap_or_else(|| json!({}));
        let choices = json_choices(body.get("ck_choices"));
        let block = with_line(&again_block(lang, ids, &questions, &choices, echo), note);
        let summary = format!("{ask}\n\n{block}");
        let job = Job::Errand { body };
        let digits = confirm::digit_question(&job);
        let Some(code) = self.confirms.ask(chat, sender, job) else {
            return reply(&Outcome::Failed { code: "confirm_full".into() }, w);
        };
        let card = confirm_card_for(&code, summary, w, digits);
        if sender == confirm::ANY_SENDER {
            return Outbound { text: format!("MCP · {}", card.text), ..card };
        }
        card
    }

    /// A reply to a card on the old path: its words go to the note as they were.
    /// With the checklist on, an address, a birthday or an id number is cut out
    /// of them first, as on a checklist card; with it off nothing changes.
    /// The note, and the kinds that were cut out of it.
    fn old_path_note(&self, rt: &RuntimeSettings, body: &Value, text: &str) -> (String, Vec<String>) {
        if crate::errands::checklist::open_codes(&rt.errand_checklist).is_empty() {
            return (text.to_string(), Vec::new());
        }
        let lang = locale::notify_lang();
        let filled = crate::errands::checklist::parse_reply_for(text, &[], &[], &[], &[], lang, &errand_number(body), &errands::home_region(rt));
        if filled.private.is_empty() {
            return (text.to_string(), Vec::new());
        }
        (filled.left_over, filled.private)
    }

    /// A reply to a card on the old path that held only an address, a birthday
    /// or an id number: nothing is taken, and the card waits again with the
    /// line pointing to the console.
    fn old_card_again(&self, chat: &str, sender: &str, body: Value, line: &str, w: &Words) -> Outbound {
        let part = |i: usize| body.get(CARD_KEY).and_then(|c| c.get(i)).and_then(Value::as_str).unwrap_or("").to_string();
        let (ask, rest) = (part(0), part(1));
        let Some(code) = self.confirms.ask(chat, sender, Job::Errand { body }) else {
            return reply(&Outcome::Failed { code: "confirm_full".into() }, w);
        };
        let card = confirm_card(&code, format!("{ask}\n{line}{rest}"), w);
        if sender == confirm::ANY_SENDER {
            return Outbound { text: format!("MCP · {}", card.text), ..card };
        }
        card
    }

    /// The checklist object a preflight response would add, or nothing when the
    /// flag is off or this task is not one of those specs. The body gains `spec`
    /// and, when the card has something to answer, the `ck_*` fields. The old
    /// card is left untouched when this returns [Ok(None)]. [Err] is
    /// `model_unreachable`: the kind could not be read, so no card and no call.
    async fn checklist_extra(
        &self,
        rt: &RuntimeSettings,
        number: &str,
        task: &str,
        known: &crate::preflight::Known,
        body: &mut Value,
        takes_private: bool,
    ) -> Result<Option<String>, &'static str> {
        if crate::errands::checklist::open_codes(&rt.errand_checklist).is_empty() {
            return Ok(None);
        }
        let lang = locale::notify_lang();
        let keys = rt.gemini_keys();
        let read = crate::errands::checklist::kind_alongside(
            &self.state.http,
            &self.gemini_base,
            &keys,
            task,
            known,
            lang,
            &rt.errand_checklist,
            crate::preflight::MODEL_TIMEOUT,
        )
        .await;
        let guess = match read {
            crate::errands::checklist::KindRead::Unreachable => return Err("model_unreachable"),
            crate::errands::checklist::KindRead::Guess(guess) => guess,
        };
        let Some(id) = guess.spec else {
            return Ok(None);
        };
        let home = errands::home_region(rt);
        let clock = errands::CallClock::for_number(number, &home);
        let owner = crate::errands::checklist::OwnerFacts { name: &rt.owner_name };
        let Some(view) = crate::errands::checklist::card(guess, &rt.errand_checklist, known.region.as_deref(), task, &owner, &clock, number, &home, &rt.country_code, lang) else {
            return Ok(None);
        };
        let (missing, optional) = crate::errands::checklist::asked(id, known.region.as_deref(), task, &owner, &clock, number, &home, lang).unwrap_or_default();
        let offer = offer_card(lang, &view, &missing, &optional, takes_private);
        // Only a read that was sure names the spec: a named spec can be refused
        // (`need_reference`, `spec_mismatch`), a guess goes the old way when unsure.
        if offer.sure {
            body["spec"] = json!(offer.spec);
        }
        if offer.gaps || !offer.popup.is_empty() {
            body["ck_on"] = json!(true);
            body["ck_missing"] = json!(offer.missing);
            body["ck_again"] = json!([]);
            body["ck_choices"] = offer.choices;
            body["ck_digits"] = json!(offer.digits);
            body["ck_questions"] = offer.questions;
            body["ck_optional"] = json!(offer.optional);
            if !offer.popup.is_empty() {
                body["ck_popup"] = json!(offer.popup);
            }
            // A contact's errand has no number in its body: the reply reads dates on this one's clock.
            body["ck_number"] = json!(number);
        }
        Ok(Some(offer.text))
    }

    /// The owner's yes or no to the confirmation waiting in the chat.
    async fn settle(&self, rt: &RuntimeSettings, chat: &str, sender: &str, code: Option<&str>, yes: bool) -> Outcome {
        match self.confirms.take(chat, sender, code) {
            None => Outcome::Expired,
            Some(_) if !yes => Outcome::Dropped,
            Some(job) => self.execute(rt, chat, job).await,
        }
    }

    /// An action without side effects (anything else needs a confirmation).
    /// chat: whose list numbers it reads and keeps.
    pub async fn perform(&self, rt: &RuntimeSettings, chat: &str, action: Action) -> Outcome {
        match action {
            Action::Help => Outcome::Help,
            Action::Status => self.status(chat).await,
            Action::Calls(q) => self.calls(chat, &q).await,
            Action::Call { r } => self.call(rt, chat, &r).await,
            Action::Tasks => self.tasks(chat).await,
            Action::Errands => self.errands(chat),
            Action::Cancel { r } => self.cancel(chat, &r).await,
            Action::Say { r, text } => match self.errand_ref(chat, &r, |e| e.status == errands::ON_CALL) {
                Ok(id) => match errands::say(&self.state.errands, &id, &text, None) {
                    Ok(()) => Outcome::Said,
                    Err(code) => error_outcome(code),
                },
                Err(o) => o,
            },
            Action::Answer { text } => self.answer_with(chat, None, &text),
            Action::Contacts { query } => self.contacts(&query),
            Action::SetContactKind { kind, number, name } => self.set_contact_kind(&kind, &number, &name).await,
            Action::Errand { .. } | Action::Mode { .. } | Action::Decide { .. } => {
                Outcome::Failed { code: "needs_confirmation".to_string() }
            }
        }
    }

    /// Execute a command or natural-language message from an authenticated API /
    /// webhook client (`POST /calls/api/control/inbound`). The sender lists of
    /// the chat it names apply, and the messages-per-minute limit: the owner's
    /// under that chat's own key, an MCP client's under the MCP clients' one.
    /// An MCP client does what MCP lets it ([Self::mcp_text]).
    pub async fn handle_external(&self, chat: &str, sender: &str, text: &str, caller: ApiCaller) -> Result<Outbound, ApiRefused> {
        let rt = self.settings();
        if !access::api_sender_ok(&rt, chat, sender) {
            warn!(chat, sender, "API command from a sender not on the chat's list: refused");
            return Err(ApiRefused::NotOnList);
        }
        let (key, per_minute) = match caller {
            ApiCaller::Owner => (format!("api|{}", chat.trim()), rt.control_commands_per_minute),
            ApiCaller::Mcp => (crate::mcp::MCP_CHAT.to_string(), crate::mcp::PER_MINUTE),
        };
        if !self.limits.allow_message(&key, per_minute) {
            return Err(ApiRefused::TooMany);
        }
        let w = for_lang(locale::notify_lang());
        if caller == ApiCaller::Mcp {
            let out = self.mcp_text(&rt, text, w).await;
            return Ok(self.scrub(&rt, out));
        }
        let dummy = Inbound {
            channel_id: chat.to_string(),
            platform: "api".to_string(),
            chat_id: chat.to_string(),
            sender_id: sender.to_string(),
            body: Body::Text(text.to_string()),
            message_id: String::new(),
            reply_to_bot: false,
            direct: false,
        };
        let out = self
            .on_text(&rt, &key, &dummy, text, w)
            .await
            .unwrap_or_else(|| reply(&Outcome::Hint, w));
        Ok(self.scrub(&rt, out))
    }

    /// The owner's yes (`yes`) or no through the API (`POST
    /// /calls/api/control/inbound` with `confirm_code` and `confirm`) to the
    /// card an earlier command of the same chat and sender left waiting
    /// ([confirm_code_of]): the API shows no buttons, and its text is never
    /// taken as a typed yes or no. The chat's sender list and its limit apply
    /// as to a command. An MCP client never answers a card.
    pub async fn settle_external(&self, chat: &str, sender: &str, code: &str, yes: bool, caller: ApiCaller) -> Result<Outbound, ApiRefused> {
        let rt = self.settings();
        if caller != ApiCaller::Owner || !access::api_sender_ok(&rt, chat, sender) {
            warn!(chat, sender, "API confirmation from an MCP client or a sender not on the chat's list: refused");
            return Err(ApiRefused::NotOnList);
        }
        let key = format!("api|{}", chat.trim());
        if !self.limits.allow_message(&key, rt.control_commands_per_minute) {
            return Err(ApiRefused::TooMany);
        }
        let w = for_lang(locale::notify_lang());
        let o = self.settle(&rt, &key, sender, Some(code.trim()), yes).await;
        Ok(self.scrub(&rt, reply(&o, w)))
    }

    /// A command from an MCP client through the API: what MCP's tools allow and
    /// nothing more. Reading always; a call or stopping one only when MCP may
    /// make calls (`mcp_calls` confirm / direct, a call then waiting for the
    /// owner's yes unless direct, within `mcp_errands_per_hour`); a line for the
    /// AI on a call only with direct, typed as a command. A to-do, an answer to
    /// the AI, a phone's mode and a contact list only when `mcp_actions` is
    /// confirm or direct ([Self::request_owner_action]). Never a yes to a
    /// confirmation: that stays with the owner in the chat.
    async fn mcp_text(&self, rt: &RuntimeSettings, text: &str, w: &'static Words) -> Outbound {
        let text = text.trim();
        if text.is_empty() {
            return reply(&Outcome::Hint, w);
        }
        let typed = text.starts_with('/');
        let action = if typed {
            match command::parse_slash(text) {
                Parsed::Action(a) => a,
                Parsed::Usage(c) => return reply(&Outcome::Usage { command: c.to_string() }, w),
                Parsed::Unknown => return reply(&Outcome::Hint, w),
            }
        } else {
            match self.understand(rt, text).await {
                Some(a) => a,
                None => return reply(&Outcome::Hint, w),
            }
        };
        let action = match command::validate(with_grab_minutes(action, text)) {
            Ok(a) => a,
            Err(code) => return reply(&Outcome::Failed { code: code.to_string() }, w),
        };
        let mode = rt.mcp_calls.as_str();
        let calls = mode == "confirm" || mode == "direct";
        let actions = rt.mcp_actions.as_str();
        let owner = actions == "confirm" || actions == "direct";
        info!(action = action_kind(&action), mcp_calls = mode, mcp_actions = actions, "API command with the MCP token");
        let o = match action {
            a @ (Action::Help
            | Action::Status
            | Action::Calls(_)
            | Action::Call { .. }
            | Action::Tasks
            | Action::Errands
            | Action::Contacts { .. }) => self.perform(rt, crate::mcp::MCP_CHAT, a).await,
            Action::Errand { target, task, when, grab_min } if calls => {
                self.request_errand(rt, crate::mcp::MCP_CHAT, &target, &task, &when, grab_min, mode == "direct", rt.mcp_errands_per_hour).await
            }
            a @ Action::Cancel { .. } if calls => self.perform(rt, crate::mcp::MCP_CHAT, a).await,
            a @ Action::Say { .. } if mode == "direct" && typed => self.perform(rt, crate::mcp::MCP_CHAT, a).await,
            a @ (Action::Decide { .. } | Action::Answer { .. } | Action::Mode { .. } | Action::SetContactKind { .. }) if owner => {
                self.request_owner_action(rt, a, actions == "direct").await
            }
            _ => Outcome::Failed { code: "not_allowed".to_string() },
        };
        reply(&o, w)
    }

    async fn set_contact_kind(&self, kind: &str, number: &str, name: &str) -> Outcome {
        if kind == "unblock" {
            // Only the contacts: a Blacklist prefix with these digits goes too
            // (`/unblock 0800` lifts `0800*`).
            let found_name = self.state.contacts.lookup(number, None).map(|c| c.name).unwrap_or_default();
            let changed = self.state.contacts.unblock(number, &["blacklist", "stall"]).await.ok().flatten();
            return Outcome::ContactKindSet {
                list: "unblock".to_string(),
                number: number.to_string(),
                name: if found_name.is_empty() { changed.unwrap_or_default() } else { found_name },
            };
        }
        match self.state.contacts.upsert_by_number(number, name, "", kind).await {
            Ok(c) => Outcome::ContactKindSet {
                list: kind.to_string(),
                number: c.phones.first().cloned().unwrap_or_else(|| number.to_string()),
                name: c.name,
            },
            Err(_) => error_outcome("bad_number"),
        }
    }

    fn name_of(&self, number: &str, region: Option<&str>) -> String {
        if number.trim().is_empty() {
            return String::new();
        }
        self.state.contacts.lookup(number, region).map(|c| c.name).unwrap_or_default()
    }

    fn call_line(&self, c: &CallRecord) -> CallLine {
        CallLine {
            id: c.id.clone(),
            when: local_time(&c.started_at),
            who: self.name_of(&c.caller_id, c.sim_country.as_deref()),
            number: c.caller_id.trim().to_string(),
            summary: first_line(c.summary.as_deref().unwrap_or(""), 80),
        }
    }

    fn task_line(&self, t: &TaskRecord) -> TaskLine {
        TaskLine {
            id: t.id.clone(),
            who: self.name_of(&t.caller_id, None),
            number: t.caller_id.trim().to_string(),
            summary: first_line(&t.summary, 100),
        }
    }

    async fn status(&self, chat: &str) -> Outcome {
        let live = self.state.store.live_calls().await;
        let agent_calls: Vec<String> = live.iter().map(|c| c.serial.clone()).collect();
        let phones: Vec<PhoneLine> = self
            .state
            .phones
            .list_json(&agent_calls)
            .iter()
            .map(|p| {
                let serial = p["serial"].as_str().unwrap_or("").to_string();
                PhoneLine {
                    label: crate::notify::device_label(&serial),
                    connected: p["connected"].as_bool().unwrap_or(false),
                    mode: p["mode"].as_str().unwrap_or("ai").to_string(),
                    in_call: p["in_call"].as_bool().unwrap_or(false),
                    serial,
                }
            })
            .collect();
        self.mem(chat, |m| m.phones = phones.iter().map(|p| p.serial.clone()).collect());
        Outcome::Status { version: env!("CARGO_PKG_VERSION").to_string(), phones, live_calls: live.len() }
    }

    async fn calls(&self, chat: &str, q: &CallQuery) -> Outcome {
        let text = q.text.trim().to_string();
        let index = if text.is_empty() {
            None
        } else {
            Some(crate::calls_http::transcript_index(&self.state.task_store).await)
        };
        let filter = CallListFilter { q: (!text.is_empty()).then(|| text.clone()), ..Default::default() };
        let page = self.state.store.list_filtered(&filter, index.as_ref()).await;
        let day = q.day.map(|d| d.date(chrono::Local::now().date_naive()));
        let calls: Vec<CallLine> = page
            .calls
            .iter()
            .filter(|c| day.map_or(true, |d| local_day(&c.started_at) == Some(d)))
            .filter(|c| match q.only {
                Only::All => true,
                Only::Missed => missed(c),
                Only::Scam => scam(c),
            })
            .take(q.limit)
            .map(|c| self.call_line(c))
            .collect();
        self.mem(chat, |m| m.calls = calls.iter().map(|c| c.id.clone()).collect());
        Outcome::Calls { calls }
    }

    async fn call(&self, rt: &RuntimeSettings, chat: &str, r: &str) -> Outcome {
        let listed = self.mem(chat, |m| m.calls.clone());
        let known: Vec<String> = self.state.store.list().await.into_iter().map(|c| c.id).collect();
        let not_found = || Outcome::NotFound { what: r.to_string() };
        let Some(id) = pick_ref(&listed, &known, r) else {
            return not_found();
        };
        let Some(rec) = self.state.store.get(&id).await else {
            return not_found();
        };
        let notes = self.state.store.load_notes(&id).await;
        let summary = notes
            .as_ref()
            .map(|n| n.summary.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| rec.summary.clone())
            .unwrap_or_default();
        let transcript = notes.as_ref().map(|n| clip(transcript_for_outside(&self.state.errands, &rec, n).trim(), TRANSCRIPT_MAX_CHARS)).unwrap_or_default();
        let link = crate::notify::call_detail_url(&rt.effective(&self.state.settings), &id);
        let line = self.call_line(&rec);
        Outcome::Call {
            call: CallDetail {
                id,
                when: line.when,
                who: line.who,
                number: line.number,
                summary: clip(summary.trim(), SUMMARY_MAX_CHARS),
                transcript,
                link,
            },
        }
    }

    async fn pending_tasks(&self) -> Vec<TaskRecord> {
        self.state
            .task_store
            .list(200)
            .await
            .into_iter()
            .filter(|t| matches!(t.status, TaskStatus::Pending))
            .collect()
    }

    async fn tasks(&self, chat: &str) -> Outcome {
        let tasks: Vec<TaskLine> = self.pending_tasks().await.iter().take(LIST_MAX).map(|t| self.task_line(t)).collect();
        self.mem(chat, |m| m.tasks = tasks.iter().map(|t| t.id.clone()).collect());
        Outcome::Tasks { tasks }
    }

    fn errand_line(e: &Errand) -> ErrandLine {
        let mut state = errands::owner_status(e);
        let notice = errand_result_notice(e);
        if !notice.is_empty() {
            state = format!("{state}\n{notice}");
        }
        ErrandLine {
            id: e.id.clone(),
            who: e.name.trim().to_string(),
            number: e.number.trim().to_string(),
            status: e.status.clone(),
            state,
        }
    }

    fn errands(&self, chat: &str) -> Outcome {
        let errands: Vec<ErrandLine> = self.state.errands.list().iter().take(LIST_MAX).map(errand_line_listed).collect();
        self.mem(chat, |m| m.errands = errands.iter().map(|e| e.id.clone()).collect());
        Outcome::Errands { errands }
    }

    /// The errand a ref names; an empty ref: the only one matching when.
    fn errand_ref(&self, chat: &str, r: &str, when: impl Fn(&Errand) -> bool) -> Result<String, Outcome> {
        let all = self.state.errands.list();
        if r.trim().is_empty() {
            let hits: Vec<&Errand> = all.iter().filter(|e| when(e)).collect();
            return match hits.as_slice() {
                [one] => Ok(one.id.clone()),
                _ => Err(Outcome::Failed { code: "not_on_call".to_string() }),
            };
        }
        let listed = self.mem(chat, |m| m.errands.clone());
        let known: Vec<String> = all.into_iter().map(|e| e.id).collect();
        pick_ref(&listed, &known, r).ok_or_else(|| Outcome::NotFound { what: r.to_string() })
    }

    async fn cancel(&self, chat: &str, r: &str) -> Outcome {
        let id = match self.errand_ref(chat, r, |e| !e.is_final()) {
            Ok(id) => id,
            Err(o) => return o,
        };
        let now = errands::now_of(&self.state).await;
        match errands::cancel(&errands::env_of(&self.state, &now), &id).await {
            Ok(e) => {
                info!(errand = id.as_str(), "errand cancelled from a chat");
                Outcome::ErrandStopped { errand: Self::errand_line(&e) }
            }
            Err(code) => error_outcome(code),
        }
    }

    fn open_question(&self, chat: &str) -> Option<OpenQuestion> {
        self.mem(chat, |m| {
            if m.question.as_ref().is_some_and(|q| q.until <= Instant::now()) {
                m.question = None;
            }
            m.question.clone()
        })
    }

    /// The owner's answer to the AI's question (q: the one open in the chat;
    /// else the card open on the call, asked on the console or the phone), or
    /// to the AI on the line when none is open: the same as answering on the
    /// web console (errands::say); whichever comes first counts. Without the
    /// card's id the words would wait as an instruction until it closes.
    fn answer_with(&self, chat: &str, q: Option<OpenQuestion>, text: &str) -> Outcome {
        let (errand, qid) = match q.or_else(|| self.open_question(chat)) {
            Some(q) => (q.errand, Some(q.id)),
            None => match self.errand_ref(chat, "", |e| e.status == errands::ON_CALL) {
                Ok(id) => {
                    let card = errands::open_question_id(&self.state.errands, &id);
                    (id, card)
                }
                // No AI call is on the line at all: say so, rather than that
                // some call has ended.
                Err(_) if !self.state.errands.list().iter().any(|e| e.status == errands::ON_CALL) => {
                    return Outcome::Failed { code: "nothing_to_answer".to_string() };
                }
                Err(o) => return o,
            },
        };
        match errands::say(&self.state.errands, &errand, text, qid.as_deref()) {
            Ok(()) => {
                if qid.is_some() {
                    self.mem(chat, |m| m.question = None);
                }
                info!(errand = errand.as_str(), "errand answered from a chat");
                Outcome::Answered
            }
            Err(code) => {
                if code == "question_closed" {
                    self.mem(chat, |m| m.question = None);
                }
                error_outcome(code)
            }
        }
    }

    fn contacts(&self, query: &str) -> Outcome {
        let contacts = self
            .state
            .contacts
            .list(query)
            .into_iter()
            .take(LIST_MAX)
            .map(|c| ContactLine { name: c.name, phones: c.phones })
            .collect();
        Outcome::Contacts { contacts }
    }

    /// The number or contact an errand is for: (errands::create body, who, number).
    fn errand_target(&self, target: &str) -> Result<(Value, String, String), Outcome> {
        if let Some(n) = errands::clean_number(target) {
            let who = crate::contacts::lookup(&n, None).map(|c| c.name).unwrap_or_default();
            return Ok((json!({ "number": n }), who, n));
        }
        let found = self.state.contacts.list(target);
        let exact: Vec<_> = found.iter().filter(|c| c.name.trim().eq_ignore_ascii_case(target.trim())).collect();
        let pick = match (exact.as_slice(), found.as_slice()) {
            ([one], _) => Some((*one).clone()),
            (_, [one]) => Some(one.clone()),
            _ => None,
        };
        match pick {
            Some(c) => {
                let number = c.phones.first().cloned().unwrap_or_default();
                if number.trim().is_empty() {
                    return Err(error_outcome("no_number"));
                }
                Ok((json!({ "contact_id": c.id }), c.name, number))
            }
            None if found.is_empty() => Err(Outcome::NoContact { what: target.to_string() }),
            None => Err(Outcome::ManyContacts { names: found.iter().take(5).map(|c| c.name.clone()).collect() }),
        }
    }

    /// The phone a ref names: its number in /status, its serial, or its name.
    fn phone_ref(&self, chat: &str, r: &str) -> Result<String, Outcome> {
        let serials: Vec<String> = self
            .state
            .phones
            .list_json(&[])
            .iter()
            .filter_map(|p| p["serial"].as_str().map(str::to_string))
            .collect();
        let listed = self.mem(chat, |m| m.phones.clone());
        if let Some(s) = pick_ref(&listed, &serials, r) {
            return Ok(s);
        }
        let low = r.trim().to_lowercase();
        let named = |exact: bool| -> Vec<String> {
            serials
                .iter()
                .filter(|s| {
                    let label = crate::notify::device_label(s).to_lowercase();
                    if exact { label == low } else { label.contains(&low) }
                })
                .cloned()
                .collect()
        };
        for exact in [true, false] {
            if let [one] = named(exact).as_slice() {
                return Ok(one.clone());
            }
        }
        Err(Outcome::NotFound { what: r.to_string() })
    }

    /// A call to `number` scheduled for `when`: the time is read and checked,
    /// and a line free at that time picked, all into the create `body`
    /// (grab mode on, for `grab_min` minutes: None,
    /// [crate::errand_plan::GRAB_MIN_DEFAULT]). The lines for the
    /// confirmation: the date and time with its weekday, the line, what grab
    /// mode does and for how many minutes: the owner's (the line with its
    /// SIM's number) and an MCP client's (the phone's name only, never the
    /// owner's number). Err: said at once.
    #[allow(clippy::result_large_err)]
    fn plan_errand(&self, now: &errands::Now, number: &str, when: &str, grab_min: Option<u32>, body: &mut Value) -> Result<(String, String), Outcome> {
        let lang = locale::notify_lang();
        let min = grab_min.unwrap_or(crate::errand_plan::GRAB_MIN_DEFAULT);
        if !crate::errand_plan::grab_min_ok(min as u64) {
            return Err(error_outcome("bad_grab_min"));
        }
        let naive = crate::errand_plan::resolve_when(when, chrono::Local::now().naive_local(), lang).ok_or_else(|| error_outcome("bad_time"))?;
        let at = crate::errand_plan::local_of(naive).ok_or_else(|| error_outcome("time_skipped"))?;
        let utc = at.with_timezone(&chrono::Utc);
        crate::errand_plan::check_at(utc, chrono::Utc::now()).map_err(error_outcome)?;
        let pick = errands::free_line_at(&self.state.errands, &now.phones, number, &errands::home_region(&now.rt), utc, Some(min)).map_err(refusal_outcome)?;
        body["scheduled_at"] = json!(at.to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
        body["serial"] = json!(pick.serial);
        body["sub_id"] = json!(pick.sub_id);
        body["grab"] = json!(true);
        body["grab_min"] = json!(min);
        let label = crate::errand_plan::when_label(lang, at.naive_local(), chrono::Local::now().naive_local());
        let lines = |line: &str| crate::errand_plan::card_lines(lang, &label, line, min);
        Ok((lines(&self.state.errands.line_label(&pick.serial, pick.sub_id)), lines(&crate::notify::device_label(&pick.serial))))
    }

    /// Resolve an action that needs a confirmation into its job and the
    /// summary the owner confirms; Err: why not (said at once).
    async fn prepare(&self, rt: &RuntimeSettings, chat: &str, action: Action, w: &Words) -> Result<(Job, String), Outcome> {
        match action {
            Action::Errand { target, task, when, grab_min } => {
                let cap = rt.control_errands_per_hour.min(access::ERRANDS_PER_HOUR_MAX);
                if !self.limits.errand_room(chat, cap) {
                    return Err(Outcome::TooMany { limit: cap });
                }
                let (mut body, who, number) = self.errand_target(&target)?;
                // The same check errands::create makes, now: a number it will
                // refuse is said before the owner confirms it.
                let now = errands::now_of(&self.state).await;
                errands::pick_phone(&now.phones, &number, "", &errands::home_region(&now.rt)).map_err(error_outcome)?;
                body["task"] = json!(task);
                let ask = words::ask_errand(w, &who, &number, &task);
                let planned = if when.is_empty() { String::new() } else { format!("\n\n{}", self.plan_errand(&now, &number, &when, grab_min, &mut body)?.0) };
                let known = errand_known(&now.rt, &number);
                let extra = match self.checklist_extra(&now.rt, &number, &task, &known, &mut body, true).await {
                    Ok(extra) => extra,
                    Err(code) => return Err(error_outcome(code)),
                };
                if let Some(extra) = extra {
                    // The card's own warning lines stand in for the old fixed note.
                    let asked = if extra.is_empty() { String::new() } else { format!("\n\n{extra}") };
                    if body.get("ck_on").and_then(Value::as_bool) == Some(true) {
                        body["preflight_gaps"] = json!(true);
                        body[CARD_KEY] = json!([ask, planned.clone()]);
                    }
                    return Ok((Job::Errand { body }, format!("{ask}{planned}{asked}")));
                }
                // No checklist card: the universal errand, made ready as on the console (plan §5.2).
                let brief = errands::universal_body(&now, &self.state.http, &self.gemini_base, &number, &task, &mut body).await;
                let gaps = crate::preflight::with_universal_gaps(&crate::preflight::chat_gaps(&task, &known), &task, &brief);
                let asked = if gaps.is_empty() { String::new() } else { format!("\n\n{}", crate::preflight::card_text_for(locale::notify_lang(), &gaps, !planned.is_empty())) };
                // What such places there are like, before the owner confirms,
                // and what the AI may do on its own (never a bare "yes").
                let note = crate::preflight::local_note(locale::notify_lang(), &task, &known);
                let note = confirm::with_actions(&note, &brief);
                if !gaps.is_empty() {
                    body["preflight_gaps"] = json!(true);
                    body[CARD_KEY] = json!([ask, format!("{planned}{note}")]);
                }
                Ok((Job::Errand { body }, format!("{ask}{planned}{asked}{note}")))
            }
            Action::Mode { phone, mode } => {
                let serial = self.phone_ref(chat, &phone)?;
                let label = crate::notify::device_label(&serial);
                Ok((Job::Mode { serial, mode }, words::ask_mode(w, &label, mode.as_str())))
            }
            Action::Decide { r, confirm } => {
                let pending = self.pending_tasks().await;
                let known: Vec<String> = pending.iter().map(|t| t.id.clone()).collect();
                let listed = self.mem(chat, |m| m.tasks.clone());
                let task = pick_ref(&listed, &known, &r)
                    .and_then(|id| pending.iter().find(|t| t.id == id))
                    .ok_or_else(|| Outcome::NotFound { what: r.clone() })?;
                let line = self.task_line(task);
                let what = format!("{} · {}", words::person(w, &line.who, &line.number), line.summary);
                let ask = if confirm { w.ask_confirm } else { w.ask_ignore };
                Ok((Job::Decide { task_id: line.id, confirm }, words::fmt(ask, &[&what])))
            }
            Action::Say { r, text } => {
                let summary = words::fmt(w.ask_say, &[&text]);
                Ok((Job::Act { action: Action::Say { r, text } }, summary))
            }
            Action::Answer { text } => {
                let summary = words::fmt(w.ask_answer, &[&text]);
                Ok((Job::Act { action: Action::Answer { text } }, summary))
            }
            // Chat commands do this at once. MCP's confirm mode asks first,
            // with the same card as a call.
            Action::SetContactKind { kind, number, name } => {
                let who = words::person(w, &name, &number);
                let phrase = match kind.as_str() {
                    "blacklist" => w.menu[14].1,
                    "stall" => w.menu[15].1,
                    "whitelist" => w.menu[16].1,
                    _ => w.menu[17].1,
                };
                Ok((Job::Act { action: Action::SetContactKind { kind, number, name } }, format!("{phrase}: {who}?")))
            }
            _ => Err(Outcome::Failed { code: "not_confirmable".to_string() }),
        }
    }

    /// Run a confirmed job.
    async fn execute(&self, rt: &RuntimeSettings, chat: &str, job: Job) -> Outcome {
        let st = &self.state;
        match job {
            Job::Act { action } => self.perform(rt, chat, action).await,
            Job::Errand { mut body } => {
                let cap = rt.control_errands_per_hour.min(access::ERRANDS_PER_HOUR_MAX);
                if !self.limits.errand_room(chat, cap) {
                    return Outcome::TooMany { limit: cap };
                }
                if let Some(o) = body.as_object_mut() {
                    o.remove(CARD_KEY);
                    for key in ["ck_on", "ck_missing", "ck_again", "ck_choices", "ck_digits", "ck_questions", "ck_optional", "ck_number"] {
                        o.remove(key);
                    }
                }
                let now = errands::now_of(st).await;
                match errands::create_with(&errands::env_of(st, &now), &body).await {
                    Ok(e) => {
                        self.limits.note_errand(chat);
                        self.mem(chat, |m| m.errands = vec![e.id.clone()]);
                        info!(errand = e.id.as_str(), chat, "errand created from a chat");
                        Outcome::ErrandStarted { errand: Self::errand_line(&e) }
                    }
                    Err(r) => refusal_outcome(r),
                }
            }
            Job::Mode { serial, mode } => {
                let agent_call = st.store.live_calls().await.iter().any(|c| c.serial == serial);
                let r = st.phones.set_mode(&serial, mode, agent_call).await;
                info!(serial = serial.as_str(), target = mode.as_str(), ok = r.ok, error = r.error.as_str(), "phone mode switch from a chat");
                let phone = crate::notify::device_label(&serial);
                if r.ok {
                    Outcome::ModeSet { phone, mode: r.mode.unwrap_or(mode).as_str().to_string() }
                } else {
                    Outcome::ModeFailed { phone, reason: r.error }
                }
            }
            Job::Decide { task_id, confirm } => {
                // The web console (or a card) may have decided it while the owner
                // was asked here: the first decision stands.
                match st.task_store.get(&task_id).await {
                    Some(t) if matches!(t.status, crate::tasks::TaskStatus::Pending) => {}
                    Some(_) => return Outcome::Failed { code: "already_decided".to_string() },
                    None => return Outcome::NotFound { what: task_id },
                }
                let appointment = st.task_store.get(&task_id).await.is_some_and(|t| t.appointment.is_some());
                let done = if appointment {
                    // The console address the web API passes (the calendar link of a
                    // confirmed appointment opens the call's page there).
                    let console = crate::settings_store::effective_console_url(&rt.effective(&st.settings));
                    crate::appointments::decide_from_web(
                        &st.http,
                        rt,
                        &console,
                        &st.task_store,
                        &st.store,
                        Some(st.control.as_ref()),
                        &task_id,
                        confirm,
                        None,
                    )
                    .await
                    .map(|(_, text)| text)
                } else if confirm {
                    crate::fulfill::on_confirm(&st.http, rt, &st.task_store, &task_id, Some(st.control.as_ref()))
                        .await
                        .map(|t| crate::fulfill::tg_result_text(&t, true))
                } else {
                    crate::fulfill::on_ignore(&st.task_store, &task_id)
                        .await
                        .map(|t| crate::fulfill::tg_result_text(&t, false))
                };
                match done {
                    Ok(text) => {
                        info!(task = task_id.as_str(), confirm, "to-do decided from a chat");
                        Outcome::Decided { task: task_id, text }
                    }
                    Err(e) => {
                        warn!(task = task_id.as_str(), "to-do decision from a chat failed: {e:#}");
                        Outcome::Failed { code: "fulfill_failed".to_string() }
                    }
                }
            }
        }
    }

    /// Every key, token and password the agent holds.
    fn secrets(&self, rt: &RuntimeSettings) -> Vec<String> {
        let mut secrets: Vec<String> = vec![
            rt.telegram_bot_token.clone(),
            rt.gemini_api_key.clone(),
            rt.openrouter_api_key.clone(),
            rt.summary_api_key.clone(),
            rt.gmail_app_password.clone(),
            rt.openclaw_token.clone(),
            rt.mcp_token.clone(),
            rt.trtc_secret_key.clone(),
            rt.trtc_secret_id.clone(),
            rt.trtc_cloud_secret_key.clone(),
            self.state.settings.notify_webhook_url.clone(),
            self.state.settings.calls_ui_token.clone(),
            crate::settings_store::active_ui_token(&self.state.settings.calls_ui_token),
            self.state.settings.device_token.clone(),
            // The key phones use over Wi-Fi (crate::phone_wifi), when one was made.
            crate::phone_wifi::pairing().peek().unwrap_or_default(),
        ];
        secrets.extend(rt.gemini_api_keys_backup.iter().cloned());
        for c in &rt.notify_channels {
            secrets.push(c.token.clone());
            secrets.push(c.url.clone());
            secrets.push(c.app_token.clone());
        }
        let mut out: Vec<String> = secrets
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| {
                let n = s.chars().count();
                if s.contains("://") {
                    n >= 8
                } else {
                    n >= 6
                }
            })
            .collect();
        // UI passwords/tokens may be as short as 4 characters, but avoid
        // scrubbing pure 4-5 digit strings like years ("2026") from summaries.
        for pw in [
            rt.ui_password.as_str(),
            rt.backup_password.as_str(),
            self.state.settings.calls_ui_token.as_str(),
            &crate::settings_store::active_ui_token(&self.state.settings.calls_ui_token),
        ] {
            let s = pw.trim();
            let n = s.chars().count();
            if n >= 6 || (n >= 4 && !s.chars().all(|c| c.is_ascii_digit())) {
                out.push(s.to_string());
            }
        }
        out
    }

    /// Cut every key and token the agent holds out of a reply.
    fn scrub(&self, rt: &RuntimeSettings, mut out: Outbound) -> Outbound {
        let mut text = locale::for_owner(&out.text);
        for s in self.secrets(rt) {
            // Also as written in a URL (a request error names its address).
            for form in secret_forms(&s) {
                text = text.replace(&form, "•••");
                for b in out.buttons.iter_mut() {
                    b.label = b.label.replace(&form, "•••");
                }
            }
        }
        out.text = clip(&text, OUT_MAX_CHARS);
        out
    }

    /// An outcome as JSON for an MCP client ([crate::mcp]), every key and
    /// token cut out of it as from a chat reply.
    pub fn outcome_json(&self, rt: &RuntimeSettings, o: &Outcome) -> Value {
        let mut raw = serde_json::to_string(o).unwrap_or_else(|_| "{}".to_string());
        for s in self.secrets(rt) {
            for form in secret_forms(&s) {
                // As JSON writes it (a quote or backslash in a secret is escaped).
                let written = serde_json::to_string(&form).unwrap_or_default();
                let inner = written.trim_matches('"');
                if !inner.is_empty() {
                    raw = raw.replace(inner, "•••");
                }
            }
        }
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "kind": "failed", "code": "scrubbed" }))
    }

    /// Chats that take commands and that a running adapter reaches: a
    /// Telegram channel without a bot token gets nothing, and no one may be
    /// left waiting for an answer from there.
    fn reached_chats(&self, rt: &RuntimeSettings) -> Vec<(String, String)> {
        let reached: Vec<(String, String)> = access::telegram_bots(rt).into_iter().flat_map(|b| b.chats).collect();
        let is_telegram = |id: &str| id == ENV_TELEGRAM || rt.notify_channels.iter().any(|c| c.id == id && c.kind == "telegram");
        access::command_chats(rt)
            .into_iter()
            .filter(|c| !is_telegram(&c.0) || reached.contains(c))
            .collect()
    }

    /// Room for one more message from this caller this minute (an MCP
    /// client counts as one chat, [crate::mcp::MCP_CHAT]).
    pub fn allow(&self, chat: &str, per_minute: u32) -> bool {
        self.limits.allow_message(chat, per_minute)
    }

    /// An AI call an MCP client asks for ([crate::mcp]). origin: the chat key
    /// its list numbers and limits are kept under; cap: requests per hour.
    /// direct: queued at once through errands::create. Otherwise the owner
    /// gets the summary with yes / no in every command chat an adapter
    /// reaches; the first answer counts, and the call is made only on a yes
    /// (then within that chat's own hourly limit too). grab_min: a scheduled
    /// call's minutes of redialing (None: the default; with no `when`,
    /// refused as `grab_needs_time`).
    #[allow(clippy::too_many_arguments)]
    pub async fn request_errand(&self, rt: &RuntimeSettings, origin: &str, target: &str, task: &str, when: &str, grab_min: Option<u32>, direct: bool, cap: u32) -> Outcome {
        let asked = Action::Errand { target: target.to_string(), task: task.to_string(), when: when.to_string(), grab_min };
        let (target, task, when, grab_min) = match command::validate(asked) {
            Ok(Action::Errand { target, task, when, grab_min }) => (target, task, when, grab_min),
            Ok(_) => return Outcome::Failed { code: "bad_request".to_string() },
            Err(code) => return Outcome::Failed { code: code.to_string() },
        };
        let cap = cap.min(access::ERRANDS_PER_HOUR_MAX);
        if !self.limits.errand_room(origin, cap) {
            return Outcome::TooMany { limit: cap };
        }
        let (mut body, who, number) = match self.errand_target(&target) {
            Ok(t) => t,
            Err(o) => return o,
        };
        let now = errands::now_of(&self.state).await;
        if let Err(code) = errands::pick_phone(&now.phones, &number, "", &errands::home_region(&now.rt)) {
            return error_outcome(code);
        }
        body["task"] = json!(task);
        let (planned, planned_told) = if when.is_empty() {
            (String::new(), String::new())
        } else {
            match self.plan_errand(&now, &number, &when, grab_min, &mut body) {
                Ok(lines) => lines,
                Err(o) => return o,
            }
        };
        // A scheduled call always waits for the owner's yes on its card, `direct` or not.
        if direct && planned.is_empty() {
            // The universal errand unless the checklist setting reads the kind first (its own path).
            if crate::errands::checklist::open_codes(&now.rt.errand_checklist).is_empty() {
                errands::universal_body(&now, &self.state.http, &self.gemini_base, &number, &task, &mut body).await;
            }
            return match errands::create_with(&errands::env_of(&self.state, &now), &body).await {
                Ok(e) => {
                    self.limits.note_errand(origin);
                    self.mem(origin, |m| m.errands = vec![e.id.clone()]);
                    info!(errand = e.id.as_str(), "errand created from MCP");
                    Outcome::ErrandStarted { errand: Self::errand_line(&e) }
                }
                Err(r) => refusal_outcome(r),
            };
        }
        let chats = self.reached_chats(rt);
        if chats.is_empty() || self.pushes.receiver_count() == 0 {
            return Outcome::Failed { code: "no_owner_chat".to_string() };
        }
        // A card from an MCP client is answered only by its button, so a chat
        // whose adapter has none (Matrix) is not offered it.
        let chats: Vec<_> = chats.into_iter().filter(|(id, _)| channel_has_buttons(rt, id)).collect();
        if chats.is_empty() {
            return Outcome::Failed { code: "no_button_chat".to_string() };
        }
        // Each request counts, answered or not: a client cannot flood the
        // owner's chats with cards.
        self.limits.note_errand(origin);
        let w = for_lang(locale::notify_lang());
        let ask = words::ask_errand(w, &who, &number, &task);
        let known = errand_known(&now.rt, &number);
        let planned_at = |planned: &str| if planned.is_empty() { String::new() } else { format!("\n\n{planned}") };
        let extra = match self.checklist_extra(&now.rt, &number, &task, &known, &mut body, false).await {
            Ok(extra) => extra,
            Err(code) => return error_outcome(code),
        };
        let (asked, note) = if let Some(extra) = extra {
            let asked = if extra.is_empty() { String::new() } else { format!("\n\n{extra}") };
            if body.get("ck_on").and_then(Value::as_bool) == Some(true) {
                body["preflight_gaps"] = json!(true);
                body[CARD_KEY] = json!([ask, planned_at(&planned)]);
            }
            (asked, String::new())
        } else {
            // No checklist card: the universal errand, made ready as on the console (plan §5.2).
            let brief = errands::universal_body(&now, &self.state.http, &self.gemini_base, &number, &task, &mut body).await;
            let gaps = crate::preflight::with_universal_gaps(&crate::preflight::chat_gaps(&task, &known), &task, &brief);
            let asked = if gaps.is_empty() { String::new() } else { format!("\n\n{}", crate::preflight::card_text_for(locale::notify_lang(), &gaps, !planned.is_empty())) };
            let note = crate::preflight::local_note(locale::notify_lang(), &task, &known);
            let note = confirm::with_actions(&note, &brief);
            if !gaps.is_empty() {
                body["preflight_gaps"] = json!(true);
                body[CARD_KEY] = json!([ask, format!("{}{note}", planned_at(&planned))]);
            }
            (asked, note)
        };
        let with = |planned: &str| format!("{ask}{}{asked}{note}", planned_at(planned));
        let keys: Vec<String> = chats.iter().map(|(c, i)| access::chat_key(c, i)).collect();
        let job = Job::Errand { body };
        let digits = confirm::digit_question(&job);
        let Some(code) = self.confirms.ask_many(&keys, confirm::ANY_SENDER, job) else {
            return Outcome::Failed { code: "confirm_full".to_string() };
        };
        // The owner's card names the line with its SIM's number; the MCP
        // client is told the phone only.
        let confirm = Outcome::Confirm { code: code.clone(), summary: with(&planned_told) };
        let shown = confirm_card_for(&code, with(&planned), w, digits);
        let card = Outbound { text: format!("MCP · {}", shown.text), ..shown };
        for (channel_id, chat_id) in chats {
            let out = self.scrub(rt, card.clone());
            let _ = self.pushes.send(Push { channel_id, chat_id, out });
        }
        info!(code = code.as_str(), "errand from MCP waits for the owner's yes");
        confirm
    }

    /// The only phone connected, for an MCP mode switch that names none.
    /// Err `bad_phone` when there is not exactly one.
    fn only_phone(&self) -> Result<String, Outcome> {
        let serials: Vec<String> = self
            .state
            .phones
            .list_json(&[])
            .iter()
            .filter_map(|p| p["serial"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
            .collect();
        match serials.as_slice() {
            [one] => Ok(one.clone()),
            _ => Err(Outcome::Failed { code: "bad_phone".to_string() }),
        }
    }

    /// A to-do, an answer to the AI, a phone's mode or a contact list an MCP
    /// client asks for ([crate::mcp]). direct: done at once. Otherwise the
    /// owner gets yes / no in every command chat an adapter reaches; the first
    /// answer counts, and nothing changes until a yes. An empty phone is the
    /// only connected phone. Limited to [crate::mcp::ACTIONS_PER_HOUR] per hour
    /// for all MCP clients together (each request that reaches a chat counts,
    /// agreed or not).
    pub async fn request_owner_action(&self, rt: &RuntimeSettings, action: Action, direct: bool) -> Outcome {
        let action = match action {
            Action::Mode { phone, mode } if phone.trim().is_empty() => match self.only_phone() {
                Ok(serial) => Action::Mode { phone: serial, mode },
                Err(o) => return o,
            },
            other => other,
        };
        let action = match command::validate(action) {
            Ok(a) => a,
            Err(code) => return Outcome::Failed { code: code.to_string() },
        };
        if !matches!(
            action,
            Action::Decide { .. } | Action::Answer { .. } | Action::Mode { .. } | Action::SetContactKind { .. }
        ) {
            return Outcome::Failed { code: "not_allowed".to_string() };
        }
        let cap = crate::mcp::ACTIONS_PER_HOUR.min(access::ERRANDS_PER_HOUR_MAX);
        if !self.limits.action_room(crate::mcp::MCP_CHAT, cap) {
            return Outcome::TooMany { limit: cap };
        }
        let w = for_lang(locale::notify_lang());
        let (job, summary) = match self.prepare(rt, crate::mcp::MCP_CHAT, action, w).await {
            Ok(pair) => pair,
            Err(o) => return o,
        };
        if direct {
            self.limits.note_action(crate::mcp::MCP_CHAT);
            return self.execute(rt, crate::mcp::MCP_CHAT, job).await;
        }
        let chats = self.reached_chats(rt);
        if chats.is_empty() || self.pushes.receiver_count() == 0 {
            return Outcome::Failed { code: "no_owner_chat".to_string() };
        }
        let chats: Vec<_> = chats.into_iter().filter(|(id, _)| channel_has_buttons(rt, id)).collect();
        if chats.is_empty() {
            return Outcome::Failed { code: "no_button_chat".to_string() };
        }
        self.limits.note_action(crate::mcp::MCP_CHAT);
        let keys: Vec<String> = chats.iter().map(|(c, i)| access::chat_key(c, i)).collect();
        let Some(code) = self.confirms.ask_many(&keys, confirm::ANY_SENDER, job) else {
            return Outcome::Failed { code: "confirm_full".to_string() };
        };
        let confirm = Outcome::Confirm { code: code.clone(), summary };
        let card = Outbound {
            text: format!("MCP · {}", words::render(&confirm, w)),
            buttons: vec![
                Button { label: w.yes.to_string(), data: format!("k:{code}:y") },
                Button { label: w.no.to_string(), data: format!("k:{code}:n") },
            ],
            edit: None,
        };
        for (channel_id, chat_id) in chats {
            let out = self.scrub(rt, card.clone());
            let _ = self.pushes.send(Push { channel_id, chat_id, out });
        }
        info!(code = code.as_str(), "owner action from MCP waits for the owner's yes");
        confirm
    }

    /// What errands::ErrandStore calls when the AI on a call asks the owner
    /// something: the question goes to every chat that takes commands, and
    /// the AI waits for an answer from there as it does for the web console.
    pub fn question_hook(self: &Arc<Self>) -> errands::QuestionHook {
        let me = Arc::downgrade(self);
        Arc::new(move |q: &errands::OwnerQuestion| me.upgrade().is_some_and(|c| c.push_question(q)))
    }

    /// True when the question went out to at least one chat.
    fn push_question(&self, q: &errands::OwnerQuestion) -> bool {
        let rt = self.settings();
        let chats = self.reached_chats(&rt);
        if chats.is_empty() || self.pushes.receiver_count() == 0 {
            return false;
        }
        let w = for_lang(locale::notify_lang());
        // A translated question comes again, with the words the AI asked in under it.
        let asked = if q.original.trim().is_empty() { String::new() } else { format!("\n{}", q.original.trim()) };
        // Its own line, in the owner's language, so a right-to-left question does not swallow the mark.
        let mark = if q.untranslated { format!("{}\n", w.untranslated) } else { String::new() };
        let text = format!(
            "{mark}{}{asked}\n\n{}",
            words::fmt(w.question, &[&q.who, &q.text]),
            words::fmt(w.question_how, &[&q.wait.as_secs().to_string()])
        );
        let buttons: Vec<Button> = q
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| Button { label: o.clone(), data: format!("q:{}:{}:{i}", q.errand_id, q.question_id) })
            .filter(|b| b.data.len() <= BUTTON_DATA_MAX)
            .collect();
        let until = Instant::now() + q.wait + QUESTION_GRACE;
        let mut sent = false;
        for (channel_id, chat_id) in chats {
            let key = access::chat_key(&channel_id, &chat_id);
            self.mem(&key, |m| {
                m.question = Some(OpenQuestion {
                    errand: q.errand_id.clone(),
                    id: q.question_id.clone(),
                    options: q.options.clone(),
                    until,
                })
            });
            let out = self.scrub(&rt, Outbound { text: text.clone(), buttons: buttons.clone(), edit: None });
            sent |= self.pushes.send(Push { channel_id, chat_id, out }).is_ok();
        }
        info!(errand = q.errand_id.as_str(), question = q.question_id.as_str(), sent, "errand question sent to the command chats");
        sent
    }
}


#[cfg(test)]
mod cancel_reply_tests {
    use super::looks_like_cancel;

    #[test]
    fn a_short_cancel_drops_the_card_and_an_answer_does_not() {
        for t in ["取消", "不要打了！", "算了", "Cancel", "no", "キャンセル", "취소", "Nein"] {
            assert!(looks_like_cancel(t), "{t}");
        }
        for t in ["4 位，王先生", "不要吧台的位子", "0912345678", "two adults", "7 點半可以"] {
            assert!(!looks_like_cancel(t), "{t}");
        }
    }
}

#[cfg(test)]
mod p1_11_tests {
    use super::*;
    use crate::calls_http::PhoneDevices;
    use crate::config::Settings;
    use crate::settings_store::SettingsStore;

    struct LocalRig {
        root: std::path::PathBuf,
        state: CallsState,
    }

    impl LocalRig {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("bageo-p111-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&root).unwrap();
            let mut base = Settings::from_env();
            base.calls_data_dir = root.to_string_lossy().into_owned();
            base.telegram_bot_token = "123:TESTTOKEN".into();
            base.telegram_chat_id = "42".into();
            base.gemini_api_key = "".into();
            base.calls_ui_token = "console-secret-token".into();
            let state = CallsState {
                settings: base.clone(),
                store: crate::calls::CallStore::new(root.join("calls"), true, false),
                settings_store: SettingsStore::load(base),
                task_store: crate::tasks::TaskStore::new(root.join("tasks")),
                http: reqwest::Client::new(),
                control: crate::callback::ControlRegistry::new(),
                ambience: Arc::new(crate::ambience::AmbienceLibrary::load(&root, 16000)),
                previews: Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
                phones: PhoneDevices::new(),
                contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
                errands: crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory()),
                sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
            };
            let _ = state.settings_store.apply_patch(&json!({"telegram_control": true, "gemini_api_key_clear": true, "country_code": "886"}));
            Self { root, state }
        }
    }

    impl Drop for LocalRig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn reply_msg(text: &str) -> Inbound {
        Inbound {
            channel_id: ENV_TELEGRAM.into(),
            platform: "telegram".into(),
            chat_id: "42".into(),
            sender_id: "42".into(),
            body: Body::Text(text.into()),
            message_id: "99".into(),
            reply_to_bot: true,
            direct: false,
        }
    }

    /// The AI asked on the console or the phone (not in this chat): an answer
    /// typed in the chat answers that open card, instead of waiting behind it
    /// as an instruction while the chat says it went.
    #[tokio::test]
    async fn a_chat_answer_answers_the_card_open_on_the_call() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");
        let (sink, mut ph) = crate::callback::test_socket::phone_socket().await;
        rig.state
            .control
            .register_client("pixel-ctrl-card".into(), sink)
            .await;
        let now = errands::now_of(&rig.state).await;
        let mut rt = (*now.rt).clone();
        rt.gemini_live_enabled = true;
        rt.gemini_api_key = "test-key".into();
        let env = errands::Env {
            phones: vec![errands::PhoneView {
                serial: "pixel-ctrl-card".into(),
                normal: false,
                busy: false,
                sims: vec![(1, "tw".into())],
            }],
            rt: &rt,
            ..errands::env_of(&rig.state, &now)
        };
        let created = errands::create(&env, &json!({"number": "0223459207", "task": "訂位"}))
            .await
            .unwrap();
        let _ = crate::callback::test_socket::next_json(&mut ph, Duration::from_secs(2))
            .await
            .unwrap();
        let hooks = rig.state.errands.attach_call(&created.id, "rec-ctrl-card");
        hooks.picked_up();
        // The owner watches the call on the console: the AI's question opens a card there.
        rig.state.errands.live_view(&created.id, 0).unwrap();
        let h = hooks.clone();
        let ask = tokio::spawn(async move {
            h.ask_within(
                &json!({"question": "Window seat?", "options": ["yes", "no"]}),
                Duration::from_secs(3),
            )
            .await
        });
        let mut open = None;
        for _ in 0..100 {
            open = errands::open_question_id(&rig.state.errands, &created.id);
            if open.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(open.is_some(), "the card is open");
        assert!(
            c.open_question(&chat_key).is_none(),
            "never shown in this chat"
        );
        let out = c
            .perform(&rt, &chat_key, Action::Answer { text: "yes".into() })
            .await;
        assert!(matches!(out, Outcome::Answered), "{out:?}");
        let res = ask.await.unwrap();
        assert_eq!(res["answer"].as_str(), Some("yes"), "{res}");
        assert!(errands::open_question_id(&rig.state.errands, &created.id).is_none());
    }

    /// A reply typed when no AI call is on the line and nothing was asked:
    /// the chat says nothing is waiting, not that some call has ended.
    #[tokio::test]
    async fn an_answer_with_no_ai_call_on_the_line_says_nothing_is_waiting() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");
        let now = errands::now_of(&rig.state).await;
        let out = c
            .perform(&now.rt, &chat_key, Action::Answer { text: "確認".into() })
            .await;
        match &out {
            Outcome::Failed { code } => assert_eq!(code, "nothing_to_answer"),
            other => panic!("{other:?}"),
        }
        for lang in [
            crate::locale::Lang::En,
            crate::locale::Lang::ZhTw,
            crate::locale::Lang::ZhCn,
            crate::locale::Lang::Ja,
            crate::locale::Lang::Ko,
            crate::locale::Lang::Es,
            crate::locale::Lang::Fr,
            crate::locale::Lang::De,
            crate::locale::Lang::Pt,
        ] {
            let w = super::words::words(lang);
            let text = super::words::render(&out, w);
            assert_eq!(text, w.e_nothing_to_answer, "{lang:?}");
            assert_ne!(text, w.e_not_on_call, "{lang:?}");
            assert!(text.contains("/help"), "{lang:?}: {text}");
        }
    }

    #[tokio::test]
    async fn open_question_reply_beats_confirm_yes_no_and_gapped_cancel_shortcuts() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let _rx = c.subscribe();
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");

        // Keep an active errand call alive so `errands::say` routes answers to the open question.
        let (sink, mut ph) = crate::callback::test_socket::phone_socket().await;
        rig.state.control.register_client("pixel-ctrl-q".into(), sink).await;
        let now = errands::now_of(&rig.state).await;
        // An errand is dialed only with AI answering and a key (never used here: the chat has none).
        let mut rt = (*now.rt).clone();
        rt.gemini_live_enabled = true;
        rt.gemini_api_key = "test-key".into();
        let env = errands::Env {
            phones: vec![errands::PhoneView {
                serial: "pixel-ctrl-q".into(),
                normal: false,
                busy: false,
                sims: vec![(1, "tw".into())],
            }],
            rt: &rt,
            ..errands::env_of(&rig.state, &now)
        };
        let created = errands::create(&env, &json!({"number": "0223459201", "task": "訂位"})).await.unwrap();
        let _ = crate::callback::test_socket::next_json(&mut ph, Duration::from_secs(2)).await.unwrap();
        let hooks = rig.state.errands.attach_call(&created.id, "rec-ctrl-q");
        hooks.picked_up();
        rig.state.errands.live_view(&created.id, 0).unwrap();
        let errand_id = created.id;

        // Add a pending task confirmation in Confirmations AND test "1", "2", "對".
        let task: TaskRecord = serde_json::from_value(json!({
            "id": "task-p111",
            "created_at": "2026-11-18T10:00:00+08:00",
            "updated_at": "2026-11-18T10:00:00+08:00",
            "call_id": "",
            "serial": "pixel-test",
            "caller_id": "0912345678",
            "status": "pending",
            "intent": "message",
            "summary": "回電",
            "transcript": "",
            "reply_method": "other"
        }))
        .unwrap();
        rig.state.task_store.create(task).await.unwrap();
        let _code = c.confirms.ask(&chat_key, "42", Job::Decide { task_id: "task-p111".into(), confirm: false });
        assert!(c.confirms.waiting(&chat_key));

        for reply_text in ["1", "2", "對"] {
            let h = hooks.clone();
            let ask = tokio::spawn(async move {
                h.ask_within(&json!({"question": "要坐窗邊嗎？", "options": ["1", "2"]}), Duration::from_secs(5)).await
            });
            let mut qid = None;
            for _ in 0..100 {
                let v = rig.state.errands.live_view(&errand_id, 0).unwrap();
                if let Some(id) = v["question"]["id"].as_str().map(str::to_string) {
                    qid = Some(id);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let qid = qid.unwrap();
            assert!((c.question_hook())(&errands::OwnerQuestion {
                errand_id: errand_id.clone(),
                question_id: qid,
                who: "餐廳".into(),
                text: "要坐窗邊嗎？".into(),
                options: vec![],
                original: String::new(),
                untranslated: false,
                wait: Duration::from_secs(5),
            }));

            let out = c.handle(&reply_msg(reply_text)).await.unwrap();
            let res = ask.await.unwrap();
            assert_eq!(res["answer"].as_str(), Some(reply_text), "out={out:?}");
            assert!(c.confirms.waiting(&chat_key), "pending confirmation must stay untouched on {reply_text}");
            assert!(matches!(rig.state.task_store.get("task-p111").await.unwrap().status, TaskStatus::Pending));
        }

        // Now add a gapped errand confirmation and verify "no" / "cancel" go to an active open_question first.
        c.confirms
            .ask(
                &chat_key,
                "42",
                Job::Errand { body: json!({"number": "0912345678", "task": "訂餐廳", "preflight_gaps": true}) },
            )
            .unwrap();
        assert!(c.confirms.has_gapped_errand(&chat_key));

        for reply_text in ["no", "cancel"] {
            let h = hooks.clone();
            let ask = tokio::spawn(async move {
                h.ask_within(&json!({"question": "需要兒童椅嗎？"}), Duration::from_secs(5)).await
            });
            let mut qid = None;
            for _ in 0..100 {
                let v = rig.state.errands.live_view(&errand_id, 0).unwrap();
                if let Some(id) = v["question"]["id"].as_str().map(str::to_string) {
                    qid = Some(id);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let qid = qid.unwrap();
            assert!((c.question_hook())(&errands::OwnerQuestion {
                errand_id: errand_id.clone(),
                question_id: qid,
                who: "餐廳".into(),
                text: "需要兒童椅嗎？".into(),
                options: vec![],
                original: String::new(),
                untranslated: false,
                wait: Duration::from_secs(5),
            }));

            let _out = c.handle(&reply_msg(reply_text)).await.unwrap();
            let res = ask.await.unwrap();
            assert_eq!(res["answer"].as_str(), Some(reply_text));
            assert!(c.confirms.has_gapped_errand(&chat_key), "gapped errand must stay untouched on {reply_text}");
        }

        // Once no open question exists, replying "cancel" drops the gapped errand cleanly.
        let _dropped = c.handle(&reply_msg("cancel")).await.unwrap();
        assert!(!c.confirms.has_gapped_errand(&chat_key));
    }

    #[tokio::test]
    async fn handle_external_does_not_treat_stateless_api_calls_as_replies() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let api_chat = "api|42";
        c.confirms
            .ask(
                api_chat,
                "42",
                Job::Errand { body: json!({"number": "0912345678", "task": "訂餐廳", "preflight_gaps": true}) },
            )
            .unwrap();
        assert!(c.confirms.has_gapped_errand(api_chat));

        // Stateless follow-up calls must not hijack or cancel the earlier gapped errand.
        // "取消" would be a typed no in the chat. Here it is not a reply, and not an answer to the card.
        let cancel_try = c.handle_external("42", "42", "取消", ApiCaller::Owner).await.unwrap();
        assert!(!cancel_try.text.is_empty());
        assert!(c.confirms.has_gapped_errand(api_chat));

        let note_try = c.handle_external("42", "42", "昨天有誰打來", ApiCaller::Owner).await.unwrap();
        assert!(!note_try.text.is_empty());
        assert!(c.confirms.has_gapped_errand(api_chat));
    }

    #[test]
    fn secrets_and_scrub_redact_runtime_ui_password() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let mut rt = (*c.settings()).clone();
        rt.ui_password = "runtime-ui-secret-99".into();

        let scrubbed = c.scrub(
            &rt,
            Outbound {
                text: "token=runtime-ui-secret-99 and console-secret-token".into(),
                buttons: vec![Button { label: "pw: runtime-ui-secret-99".into(), data: "x".into() }],
                edit: None,
            },
        );
        assert!(!scrubbed.text.contains("runtime-ui-secret-99"), "{}", scrubbed.text);
        assert!(!scrubbed.text.contains("console-secret-token"), "{}", scrubbed.text);
        assert!(!scrubbed.buttons[0].label.contains("runtime-ui-secret-99"), "{:?}", scrubbed.buttons);

        let json_out = c.outcome_json(
            &rt,
            &Outcome::Failed { code: "err_runtime-ui-secret-99".into() },
        );
        assert!(!json_out.to_string().contains("runtime-ui-secret-99"), "{json_out}");
    }

    /// Every backup Gemini key and the backup password are cut out too, as
    /// written and as a URL carries them.
    #[test]
    fn secrets_and_scrub_redact_backup_keys_and_the_backup_password() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let mut rt = (*c.settings()).clone();
        rt.gemini_api_keys_backup =
            vec!["test-backup-key-one".into(), "test-backup-key-two".into()];
        rt.backup_password = "bk pw/ü!".into();
        let secrets = c.secrets(&rt);
        for s in ["test-backup-key-one", "test-backup-key-two", "bk pw/ü!"] {
            assert!(secrets.iter().any(|x| x == s), "{s}");
        }
        let text = "keys test-backup-key-one, ?key=test-backup-key-two and pw=bk%20pw%2F%C3%BC%21 or bk pw/ü!";
        let scrubbed = c.scrub(
            &rt,
            Outbound {
                text: text.into(),
                buttons: vec![],
                edit: None,
            },
        );
        for s in [
            "test-backup-key-one",
            "test-backup-key-two",
            "bk%20pw%2F%C3%BC%21",
            "bk pw/ü!",
        ] {
            assert!(!scrubbed.text.contains(s), "{s}: {}", scrubbed.text);
        }
        let json_out = c.outcome_json(
            &rt,
            &Outcome::Failed {
                code: "err test-backup-key-two bk pw/ü!".into(),
            },
        );
        assert!(
            !json_out.to_string().contains("test-backup-key-two")
                && !json_out.to_string().contains("bk pw/ü!"),
            "{json_out}"
        );
    }

    /// A reply to the bot answers the questions of the one MCP client's card
    /// waiting in the chat: the card comes again with the answer, still the
    /// MCP client's (only its button settles it); a typed cancel does not drop it.
    #[tokio::test]
    async fn a_reply_answers_the_questions_of_the_one_mcp_card_and_it_comes_again_for_its_button() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");
        let w = for_lang(locale::notify_lang());
        let body = json!({"number": "0912345678", "task": "訂位", "preflight_gaps": true, CARD_KEY: ["打給 0912345678：訂位", ""]});
        let old = c.confirms.ask(&chat_key, confirm::ANY_SENDER, Job::Errand { body }).unwrap();
        let out = c.handle(&reply_msg("不要打了")).await.unwrap();
        assert_eq!(out.text, w.use_button, "a cancel: only its button settles an MCP card");
        assert_eq!(c.confirms.live_gapped_mcp(&chat_key), 1);
        let out = c.handle(&reply_msg("4 位，王先生")).await.unwrap();
        assert!(out.text.starts_with("MCP · ") && out.text.contains("4 位，王先生"), "{}", out.text);
        let code = confirm_code_of(&out).expect("its buttons");
        assert_ne!(code, old);
        assert_eq!(c.confirms.typed(&chat_key), confirm::TypedReply::UseButton, "still an MCP card");
        assert_eq!(c.confirms.live_gapped_mcp(&chat_key), 0, "its questions are answered");
        assert_eq!(c.confirms.take(&chat_key, "42", Some(&old)), None, "the old card is gone");
        let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "7", Some(&code)) else { panic!("its button settles it") };
        assert_eq!(body["answers"]["note"], json!("4 位，王先生"));
        assert!(body.get("preflight_gaps").is_none() && body.get(CARD_KEY).is_none());
        // The owner's own card with questions goes first; the MCP card stays.
        let mcp_body = json!({"number": "0912345678", "task": "問營業時間", "preflight_gaps": true});
        c.confirms.ask(&chat_key, confirm::ANY_SENDER, Job::Errand { body: mcp_body }).unwrap();
        c.confirms.ask(&chat_key, "42", Job::Errand { body: json!({"number": "0912345679", "task": "訂位", "preflight_gaps": true, "scheduled_at": "2030-01-01T10:00:00+08:00"}) }).unwrap();
        let out = c.handle(&reply_msg("兩位")).await.unwrap();
        assert!(!out.text.starts_with("MCP · "), "{}", out.text);
        assert_eq!(c.confirms.live_gapped_mcp(&chat_key), 1, "the MCP card was not the one answered");
    }

    /// A card an API command left waiting is answered with its code (the API
    /// has no buttons): by the sender who asked, never by an MCP client, and
    /// the chat takes commands again.
    #[tokio::test]
    async fn an_api_card_is_answered_with_its_code_and_frees_the_chat() {
        let rig = LocalRig::new();
        let c = Controller::new(rig.state.clone());
        let api_chat = "api|42";
        let w = for_lang(locale::notify_lang());
        let card = confirm_card(&c.confirms.ask(api_chat, "42", Job::Decide { task_id: "t-api".into(), confirm: false }).unwrap(), "x".into(), w);
        let code = confirm_code_of(&card).unwrap();
        assert!(c.confirms.has_live_owner(api_chat), "the chat waits on it");
        // Typed text is no answer there.
        let _ = c.handle_external("42", "42", "1", ApiCaller::Owner).await.unwrap();
        assert!(c.confirms.has_live_owner(api_chat));
        assert_eq!(c.settle_external("42", "42", &code, true, ApiCaller::Mcp).await, Err(ApiRefused::NotOnList));
        let other = c.settle_external("42", "7", &code, true, ApiCaller::Owner).await.unwrap();
        assert_eq!(other.text, reply(&Outcome::Expired, w).text, "another sender");
        assert!(c.confirms.has_live_owner(api_chat));
        let no = c.settle_external("42", "42", &code.to_lowercase(), false, ApiCaller::Owner).await.unwrap();
        assert_eq!(no.text, reply(&Outcome::Dropped, w).text);
        assert!(!c.confirms.has_live_owner(api_chat), "the chat is free again");
        let again = c.settle_external("42", "42", &code, false, ApiCaller::Owner).await.unwrap();
        assert_eq!(again.text, reply(&Outcome::Expired, w).text, "used once");
        assert_eq!(confirm_code_of(&reply(&Outcome::Hint, w)), None);
    }

    /// A stand-in for Gemini: `refused` (status, body) to the key `bad`, a
    /// status command to any other; the keys it was asked with, in order.
    async fn keyed_model(bad: String, refused: (u16, &'static str)) -> (String, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let good = json!({"candidates": [{"content": {"parts": [{"text": "{\"action\":\"status\"}"}]}}]}).to_string();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (bad, good, log) = (bad.to_lowercase(), good.clone(), log.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head = loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                            if buf.len() >= p + 4 + want {
                                break head;
                            }
                        }
                    };
                    let key = head.lines().find_map(|l| l.strip_prefix("x-goog-api-key:")).map(|v| v.trim().to_string()).unwrap_or_default();
                    log.lock().unwrap().push(key.clone());
                    let (status, body) = if key == bad { (refused.0, refused.1.to_string()) } else { (200, good) };
                    let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (base, seen)
    }

    /// The owner's free text is read with a backup key at once when the main
    /// key is at its limit or refused; another failure does not try it; a
    /// backup key alone (no main key) reads it too.
    #[tokio::test]
    async fn free_text_is_read_with_a_backup_key_when_the_main_key_is_at_its_limit() {
        let http = reqwest::Client::new();
        let today = chrono::NaiveDate::from_ymd_opt(2030, 1, 2).unwrap();
        for (refused, moves) in [
            ((429, r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED"}}"#), true),
            ((403, r#"{"error":{"code":403,"status":"PERMISSION_DENIED"}}"#), true),
            ((503, r#"{"error":{"code":503,"status":"UNAVAILABLE"}}"#), false),
        ] {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let keys = vec![format!("test-nlu-main-{id}"), format!("test-nlu-backup-{id}")];
            let (base, seen) = keyed_model(keys[0].clone(), refused).await;
            let action = read_with_keys(&http, &base, &keys, "what is going on", today).await;
            let asked = seen.lock().unwrap().clone();
            if moves {
                assert!(matches!(action, Some(Action::Status)), "{refused:?}: {action:?}");
                assert_eq!(asked, [keys[0].to_lowercase(), keys[1].to_lowercase()], "{refused:?}");
            } else {
                assert!(action.is_none(), "{refused:?}");
                assert_eq!(asked, [keys[0].to_lowercase()], "{refused:?}: not the key's, no other key");
            }
        }
        // The chat with only a backup key set: the model is asked with it.
        let rig = LocalRig::new();
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (base, seen) = keyed_model(format!("test-nlu-none-{id}"), (429, "{}")).await;
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &base);
        let mut rt = (*c.settings()).clone();
        rt.gemini_api_key = String::new();
        rt.gemini_api_keys_backup = vec![format!("test-nlu-only-{id}")];
        assert!(matches!(c.understand(&rt, "what is going on").await, Some(Action::Status)));
        assert_eq!(seen.lock().unwrap().clone(), [format!("test-nlu-only-{id}")]);
        rt.gemini_api_keys_backup.clear();
        assert!(c.understand(&rt, "what is going on").await.is_none(), "no key at all: no model");
    }
}

#[cfg(test)]
mod tests_universal {
    //! The chat and MCP share the console's universal preparation (plan of
    //! 2026-12-21 §5.2): no kind read for an unknown trade, the SIM's contact
    //! filled in and never asked again, the card naming what the AI may do.
    //! Made-up values; most tasks are not Chinese.

    use super::*;
    use crate::calls_http::PhoneDevices;
    use crate::config::Settings;
    use crate::errands::universal::UniversalBrief;
    use crate::locale::Lang;
    use crate::settings_store::SettingsStore;

    struct Rig {
        root: std::path::PathBuf,
        state: CallsState,
    }

    impl Rig {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("bageo-universal-chat-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&root).unwrap();
            let mut base = Settings::from_env();
            base.calls_data_dir = root.to_string_lossy().into_owned();
            base.telegram_bot_token = "123:TESTTOKEN".into();
            base.telegram_chat_id = "42".into();
            base.gemini_api_key = "".into();
            base.calls_ui_token = "console-secret-token".into();
            let state = CallsState {
                settings: base.clone(),
                store: crate::calls::CallStore::new(root.join("calls"), true, false),
                settings_store: SettingsStore::load(base),
                task_store: crate::tasks::TaskStore::new(root.join("tasks")),
                http: reqwest::Client::new(),
                control: crate::callback::ControlRegistry::new(),
                ambience: Arc::new(crate::ambience::AmbienceLibrary::load(&root, 16000)),
                previews: Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
                phones: PhoneDevices::new(),
                contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
                errands: crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory()),
                sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
            };
            state
                .settings_store
                .apply_patch(&json!({
                    "telegram_bot_token": "123:TESTTOKEN", "telegram_chat_id": "42", "telegram_control": true,
                    "call_notify": false, "country_code": "886", "errand_checklist": "",
                    "gemini_api_key": "test-kind-key", "gemini_live_enabled": true,
                    "errand_booking_name": "Lee Wang", "errand_callback_number": "+1 555 0100",
                }))
                .unwrap();
            Rig { root, state }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn said(body: Body) -> Inbound {
        Inbound {
            channel_id: ENV_TELEGRAM.into(),
            platform: "telegram".into(),
            chat_id: "42".into(),
            sender_id: "42".into(),
            body,
            message_id: "77".into(),
            reply_to_bot: false,
            direct: false,
        }
    }

    #[tokio::test]
    async fn chat_and_mcp_make_the_universal_brief_and_name_what_the_ai_may_do() {
        let rig = Rig::new();
        let serial = "pixel-universal-chat";
        let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
        rig.state.control.register_client(serial.into(), sink).await;
        rig.state.errands.sims.note(serial, 1, "tw");
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &crate::preflight::echo_kind_base());
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");
        for task in [
            "Ask the falconry club whether a beginner may join on Saturday",
            "鷹匠の会に、土曜日に初心者が参加できるか聞いてください",
            "Pregunta al taller de vitrales si reparan una lámpara antigua",
            "Demande à l'apiculteur s'il vend du miel le dimanche",
            "Frag den Imker, ob er am Samstag Honig verkauft",
            "اسأل ورشة الخط العربي إن كانت تقبل طلابًا جددًا",
            "ถามร้านซ่อมกลองว่ารับซ่อมกลองยาวไหม",
            "Book a table for 2 at 19:00 tomorrow",
        ] {
            let card = c.handle(&said(Body::Text(format!("/errand 0223459877 {task}")))).await.unwrap_or_else(|| panic!("{task}: no card"));
            let code = confirm_code_of(&card).unwrap_or_else(|| panic!("{task}: {}", card.text));
            let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{task}: {}", card.text) };
            let b: UniversalBrief = serde_json::from_value(body["brief"].clone()).unwrap_or_else(|e| panic!("{task}: {e} {body}"));
            assert_eq!((b.public_facts.booking_name.as_str(), b.public_facts.callback_number.as_str()), ("Lee Wang", "+1 555 0100"), "{task}");
            assert!(body.get("spec").is_none() && body.get("ck_on").is_none(), "{task}: no kind, no card: {body}");
            assert!(body.get("preflight_gaps").is_none(), "{task}: the contact set is not asked again: {}", card.text);
        }
        // The owner's yes makes the universal errand.
        let card = c.handle(&said(Body::Text("/errand 0223459877 Ask the beekeeper whether he sells honey on Sunday".into()))).await.unwrap();
        let code = confirm_code_of(&card).expect("a card");
        let _ = c.handle(&said(Body::Button(format!("k:{code}:y")))).await;
        let made = rig.state.errands.list().into_iter().find(|e| e.task.contains("beekeeper")).expect("the errand");
        assert!(made.brief.is_some() && made.checklist.is_none(), "{made:?}");
        // MCP, straight to the call: the same preparation, no private value in the brief.
        let rt = rig.state.settings_store.snapshot();
        let o = c
            .request_errand(&rt, crate::mcp::MCP_CHAT, "0223459878", "Ask the clockmaker if he repairs a pocket watch; my birthday is 1990-01-02", "", None, true, 10)
            .await;
        assert!(matches!(o, Outcome::ErrandStarted { .. }), "{o:?}");
        let made = rig.state.errands.list().into_iter().find(|e| e.number.contains("0223459878")).expect("the MCP errand");
        let b = made.brief.expect("a brief");
        assert!(!b.task.contains("1990-01-02") && !b.public_task.contains("1990-01-02"), "{}", b.public_task);
    }

    /// A card for an errand that lets the AI act names the actions (never a
    /// bare yes); one that only asks keeps the card as it was.
    #[test]
    fn the_card_names_what_the_ai_may_do() {
        let only = UniversalBrief::default();
        assert_eq!(confirm::with_actions("", &only), "");
        assert_eq!(confirm::with_actions("note", &only), "\n\nnote");
        let mut acts = UniversalBrief::default();
        acts.allowed_actions = vec!["reschedule to 20:00".into()];
        let line = confirm::with_actions("note", &acts);
        assert!(line.starts_with("\n\nnote\n") && line.contains("reschedule to 20:00"), "{line}");
        for lang in [Lang::En, Lang::Ja, Lang::Es, Lang::Fr, Lang::De, Lang::ZhTw] {
            let l = crate::errands::universal::actions_line(&acts, lang);
            assert!(l.contains("reschedule to 20:00") && l != "reschedule to 20:00", "{lang:?}: {l}");
        }
    }

    /// The chat's card and an MCP request read the owner's terms before the
    /// dial, as the console does: the card names what the AI may really do,
    /// the limit goes with the errand to the program's check and never to
    /// the call. Made-up values.
    #[tokio::test]
    async fn the_chat_card_and_mcp_read_the_owners_terms() {
        use crate::errands::universal::{evaluate_proposal, LimitRule, Proposal, ProposalVerdict};
        let rig = Rig::new();
        let serial = "pixel-universal-terms";
        let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
        rig.state.control.register_client(serial.into(), sink).await;
        rig.state.errands.sims.note(serial, 1, "tw");
        let card_task = "Order two cakes for Friday pickup, at most USD 60 in total";
        let mcp_task = "Pide dos pasteles para el viernes, máximo 60 USD en total";
        let terms = |source: &str, action: &str, action_source: &str, public: &str| {
            json!({"limits": [{"kind": "money", "source": source, "amount": "60", "currency": "USD", "scope": "total", "strict": false}],
                "actions": [{"action": action, "source": action_source}], "public_task": public})
        };
        let base = crate::errands::terms_tests::terms_model(vec![
            (card_task.into(), terms("at most USD 60 in total", "order two cakes", "Order two cakes", "Order two cakes for Friday pickup")),
            (mcp_task.into(), terms("máximo 60 USD en total", "pedir dos pasteles", "Pide dos pasteles", "Pide dos pasteles para el viernes")),
        ])
        .await;
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &base);
        let chat_key = access::chat_key(ENV_TELEGRAM, "42");
        let check = |b: &UniversalBrief, action: &str| {
            assert!(b.limits.iter().any(|l| matches!(&l.kind, LimitRule::Money { currency, max_minor: 6000, .. } if currency == "USD")), "{:?}", b.limits);
            let o = b.outbound_context();
            assert!(!o.task.contains("60") && o.allowed_actions == vec![action.to_string()], "{o:?}");
            let offer = |total: i64| {
                let args = json!({"action": action, "total_minor": total, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
                evaluate_proposal(b, &Proposal::from_tool_args(&args, "p", b.revision, 1))
            };
            assert!(matches!(offer(7000), ProposalVerdict::AskOwner(_)), "{:?}", offer(7000));
            assert!(matches!(offer(6000), ProposalVerdict::Allow { .. }), "{:?}", offer(6000));
        };
        let card = c.handle(&said(Body::Text(format!("/errand 0223459877 {card_task}")))).await.expect("a card");
        assert!(card.text.contains("order two cakes"), "the card names what the AI may do: {}", card.text);
        let code = confirm_code_of(&card).unwrap_or_else(|| panic!("{}", card.text));
        let Some(Job::Errand { body }) = c.confirms.take(&chat_key, "42", Some(&code)) else { panic!("{}", card.text) };
        let b: UniversalBrief = serde_json::from_value(body["brief"].clone()).unwrap();
        check(&b, "order two cakes");
        // The owner's yes: the errand keeps the card's terms.
        let card = c.handle(&said(Body::Text(format!("/errand 0223459877 {card_task}")))).await.expect("a card");
        let code = confirm_code_of(&card).expect("a card");
        let _ = c.handle(&said(Body::Button(format!("k:{code}:y")))).await;
        let made = rig.state.errands.list().into_iter().find(|e| e.task == card_task).expect("the errand");
        check(&made.brief.expect("a brief"), "order two cakes");
        // MCP, straight to the call.
        let rt = rig.state.settings_store.snapshot();
        let o = c.request_errand(&rt, crate::mcp::MCP_CHAT, "0223459878", mcp_task, "", None, true, 10).await;
        assert!(matches!(o, Outcome::ErrandStarted { .. }), "{o:?}");
        let made = rig.state.errands.list().into_iter().find(|e| e.task == mcp_task).expect("the MCP errand");
        check(&made.brief.expect("a brief"), "pedir dos pasteles");
    }

    /// The chat's errand list says what the notification and the page say of
    /// a universal result (an order past the limit, what went past the
    /// owner's leave, do not call again); an older result reads as it was.
    #[tokio::test]
    async fn the_chat_list_carries_the_over_limit_authority_and_do_not_call_lines() {
        let rig = Rig::new();
        let c = Controller::with(rig.state.clone(), CONFIRM_TTL, &crate::preflight::echo_kind_base());
        let placed = crate::errands::Outcome {
            outcome: "need_owner".into(),
            summary: "They placed it".into(),
            reason_code: "over_limit_accepted".into(),
            over_limit_accepted: true,
            said_commitments: vec![
                crate::errands::universal::AiCommitment { text: "Please place the order".into(), kind: "order".into(), quote: "place it".into(), line: 2, exceeded_authority: true },
                crate::errands::universal::AiCommitment { text: "I will pick it up".into(), kind: "owner_will".into(), quote: "pick it up".into(), line: 3, exceeded_authority: false },
            ],
            next_call_hint: Some(crate::errands::universal::NextCallHint { do_not_call: true, ..Default::default() }),
            ..Default::default()
        };
        let old = crate::errands::Outcome { outcome: "done".into(), summary: "Open at nine".into(), ..Default::default() };
        for (id, number, result) in [("ue-chat", "0223459901", placed), ("old-chat", "0223459902", old)] {
            rig.state.errands.insert(crate::errands::Errand {
                id: id.into(),
                number: number.into(),
                task: "Order two boxes".into(),
                status: crate::errands::DONE.into(),
                attempts: 1,
                result: Some(result),
                ..Default::default()
            });
        }
        let listed = c.handle(&said(Body::Text("/errands".into()))).await.expect("a reply");
        let want = words::errand_notice(locale::notify_lang(), "need_owner", true, &["Please place the order".to_string()], true);
        assert_eq!(want.lines().count(), 3, "{want}");
        for line in want.lines() {
            assert!(listed.text.contains(line), "{line}: {}", listed.text);
        }
        assert!(!listed.text.contains("I will pick it up"), "only what went past the leave: {}", listed.text);
        let older = rig.state.errands.get("old-chat").expect("the older errand");
        assert_eq!(Controller::errand_line(&older).state, crate::errands::owner_status(&older), "an older result: as it was");
    }
}

