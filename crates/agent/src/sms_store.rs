// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Text messages the SMS forwarder hands to POST /calls/api/notify/send with
//! "kind": "sms", and the ones the owner sends from the console, kept on disk
//! so the console's SMS page can show them as conversations (one per number),
//! search and delete them.
//!
//! One JSON file (sms/messages.json under the calls data folder), written
//! whole on every change: to a temporary file first, then renamed over the old
//! one. Messages older than the retention_days setting are dropped, and at
//! most [MAX_MESSAGES] are kept.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many messages are kept; the oldest go first.
pub const MAX_MESSAGES: usize = 5000;
/// Longest text, in characters (an ellipsis is added after cutting).
pub const MAX_TEXT_CHARS: usize = 2000;
/// Longest text the console sends, in letters as a person counts them (a letter
/// with its marks, or an emoji made of several parts, is one). The page and the
/// phone use the same bound.
pub const SEND_MAX_LETTERS: usize = 500;
/// Longest sender, receiving number, phone name and serial, in characters.
pub const MAX_LABEL_CHARS: usize = 80;
/// Messages on one page of the list unless the request asks otherwise.
pub const PAGE_DEFAULT: usize = 50;
/// The most messages one page of the list can hold.
pub const PAGE_MAX: usize = 200;
const MAX_REF_CHARS: usize = 200;
const DAY_MS: u64 = 86_400_000;
/// The sender's time of one text is the service centre's stamp in the message
/// (whole seconds). The SMS hook and the messages app (date_sent) read it from
/// the same first part with the same Android call, so they agree to the
/// millisecond; a hook from before took the last part's stamp, and the parts of
/// one text are stamped one right after the other. Two readings of one text
/// differ by at most this.
const SENT_MATCH_MS: u64 = 2_000;
/// Hex digits kept of a message's [message_key] (128 bits).
const MATCH_KEY_HEX: usize = 32;
/// Sent times before 2000-01-01 are a phone that did not know its clock.
const SENT_MIN_MS: u64 = 946_684_800_000;
const FILE_NAME: &str = "messages.json";
/// The conversation of messages without a sender.
pub const NO_SENDER_KEY: &str = "~";
/// Directions of a message.
pub const DIR_IN: &str = "in";
pub const DIR_OUT: &str = "out";
/// States of a message sent from the console.
pub const STATUS_SENDING: &str = "sending";
pub const STATUS_SENT: &str = "sent";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_TIMEOUT: &str = "timeout";

fn dir_in() -> String {
    DIR_IN.to_string()
}

/// One stored text message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessage {
    pub id: u64,
    /// When the phone received it (Unix milliseconds).
    pub at_ms: u64,
    #[serde(default)]
    pub from: String,
    /// The number of the SIM that received it.
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub device: String,
    /// The forwarder's own key for this message: a second request with the
    /// same key is not stored again.
    #[serde(default, rename = "ref")]
    pub reference: String,
    /// "in" (received by a phone) or "out" (sent from the console). A sent
    /// message keeps the owner's line in from and the other party in to.
    #[serde(default = "dir_in")]
    pub dir: String,
    /// The SIM (Android subscription id) that received or sent it, when known.
    #[serde(default)]
    pub sub_id: Option<i64>,
    /// Sent messages: "sending", "sent", "failed" or "timeout"; "" for received ones.
    #[serde(default)]
    pub status: String,
    /// Why a sent message failed (the phone's code), else "".
    #[serde(default)]
    pub error: String,
    /// A received message nobody has opened in the console yet. Kept with the
    /// message, so every browser and phone shows the same; a file written
    /// before this existed has none, which reads as read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// A received message: the sender's time of it (Unix milliseconds) when
    /// the forwarder knew it, else 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sent_ms: u64,
    /// A received message: the ref of the one copy of it taken since
    /// ([Pushed::Replayed]), else "". One message stands for one copy only.
    #[serde(default, rename = "copy_ref", skip_serializing_if = "String::is_empty")]
    pub copy_ref: String,
    /// A received message: a digest of the sender and the text exactly as the
    /// request gave them ([message_key]), before anything is cleaned up or cut
    /// for showing; "" for one stored before this existed.
    #[serde(default, rename = "match", skip_serializing_if = "String::is_empty")]
    pub match_key: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl SmsMessage {
    pub fn is_out(&self) -> bool {
        self.dir == DIR_OUT
    }

    /// The other party: the sender of a received message, the recipient of a sent one.
    pub fn peer(&self) -> &str {
        if self.is_out() {
            &self.to
        } else {
            &self.from
        }
    }
}

/// A message as a request carries it, before it is cleaned up and stored.
#[derive(Clone, Copy, Debug, Default)]
pub struct NewSms<'a> {
    pub received_ms: u64,
    pub from: &'a str,
    pub to: &'a str,
    pub text: &'a str,
    pub serial: &'a str,
    pub device: &'a str,
    pub reference: &'a str,
    pub sub_id: Option<i64>,
    /// The sender's time of the message (Unix milliseconds), 0 when not known.
    pub sent_ms: u64,
}

/// A message the owner sends from the console, before it is stored.
#[derive(Clone, Copy, Debug, Default)]
pub struct NewOut<'a> {
    /// The other party's number.
    pub to: &'a str,
    pub text: &'a str,
    /// The number of the SIM it goes out from (may be empty).
    pub from: &'a str,
    pub serial: &'a str,
    pub device: &'a str,
    pub sub_id: Option<i64>,
}

/// What became of a pushed message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pushed {
    /// Stored under this id.
    Stored(u64),
    /// A message with the same ref is already there; nothing was stored.
    Duplicate,
    /// The same message under another ref from the other reader on the phone
    /// (`hook:` and `inbox:` refs): the same phone, sender, text and sent time.
    /// A phone left locked after a restart hands its texts to the messages app
    /// only at the unlock, days later; the forwarder may then send one it
    /// already sent. Nothing was stored.
    Replayed,
}

/// One page of the list, newest first.
#[derive(Clone, Debug)]
pub struct Page {
    /// Every stored message, whatever the search.
    pub total: usize,
    pub messages: Vec<SmsMessage>,
    /// Older messages that match are left after this page.
    pub has_more: bool,
}

/// One conversation: every message with the same other party.
#[derive(Clone, Debug)]
pub struct Thread {
    pub key: String,
    /// The other party as the newest message writes it.
    pub number: String,
    /// The newest message.
    pub last: SmsMessage,
    pub count: usize,
    /// When the newest received message arrived (0: none received).
    pub last_in_at: u64,
    /// Received messages not opened yet.
    pub unread: usize,
}

/// The messages in memory, oldest first. Nothing here reads the clock or the
/// disk: the caller passes the time, so tests can pick it.
#[derive(Debug, Default)]
pub struct SmsBook {
    messages: Vec<SmsMessage>,
    last_id: u64,
}

impl SmsBook {
    pub fn from_messages(mut messages: Vec<SmsMessage>) -> Self {
        messages.sort_by_key(|m| m.id);
        let last_id = messages.last().map(|m| m.id).unwrap_or(0);
        Self { messages, last_id }
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Add messages from elsewhere (a backup): the same time, direction,
    /// numbers and text (or the same ref) count as one already here. Each is
    /// cleaned up and cut like a pushed one; one with a direction or state
    /// this agent does not know is left out. The messages here all stay: of
    /// the others, only as many as there is room for up to [MAX_MESSAGES], the
    /// latest received. An id taken here, or one later than now, gets the next
    /// free one; one still "sending" has timed out. How many were added.
    pub fn merge(&mut self, now_ms: u64, incoming: Vec<SmsMessage>) -> usize {
        use std::collections::HashSet;
        type Key = (u64, String, String, String, String);
        let key = |m: &SmsMessage| -> Key { (m.at_ms, m.dir.clone(), m.from.clone(), m.to.clone(), m.text.clone()) };
        let soon = now_ms.saturating_add(DAY_MS);
        let mut seen: HashSet<Key> = self.messages.iter().map(key).collect();
        let mut refs: HashSet<String> = self.messages.iter().filter(|m| !m.reference.is_empty()).map(|m| m.reference.clone()).collect();
        let mut fresh: Vec<SmsMessage> = Vec::new();
        for m in incoming.into_iter().take(MAX_MESSAGES) {
            let Some(mut m) = cleaned(m, soon) else {
                continue;
            };
            if (!m.reference.is_empty() && refs.contains(&m.reference)) || !seen.insert(key(&m)) {
                continue;
            }
            if !m.reference.is_empty() {
                refs.insert(m.reference.clone());
            }
            if m.status == STATUS_SENDING {
                m.status = STATUS_TIMEOUT.to_string();
            }
            fresh.push(m);
        }
        let room = MAX_MESSAGES.saturating_sub(self.messages.len());
        if fresh.len() > room {
            fresh.sort_by_key(|m| (m.at_ms, m.id));
            fresh.drain(..fresh.len() - room);
        }
        let added = fresh.len();
        // With messages here, the restored ones take the ids just below the
        // oldest of them, in the order received: over the limit, pruning
        // (oldest id first) drops restored messages before any received here,
        // so a backup full of made-up texts cannot push real ones out later.
        let oldest_here = self.messages.iter().map(|m| m.id).min();
        if let Some(first) = oldest_here.filter(|&o| o > added as u64) {
            fresh.sort_by_key(|m| (m.at_ms, m.id));
            let base = first - added as u64;
            for (i, mut m) in fresh.into_iter().enumerate() {
                m.id = base + i as u64;
                self.messages.push(m);
            }
            if added > 0 {
                self.messages.sort_by_key(|m| m.id);
            }
            return added;
        }
        let mut ids: HashSet<u64> = self.messages.iter().map(|m| m.id).collect();
        for mut m in fresh {
            if m.id == 0 || m.id > now_ms || ids.contains(&m.id) {
                m.id = self.last_id.saturating_add(1);
            }
            ids.insert(m.id);
            self.last_id = self.last_id.max(m.id);
            self.messages.push(m);
        }
        if added > 0 {
            self.messages.sort_by_key(|m| m.id);
        }
        added
    }

    pub fn messages(&self) -> &[SmsMessage] {
        &self.messages
    }

    pub fn get(&self, id: u64) -> Option<&SmsMessage> {
        self.messages.iter().find(|m| m.id == id)
    }

    fn next_id(&mut self, now_ms: u64) -> u64 {
        let id = self.last_id.saturating_add(1).max(now_ms);
        self.last_id = id;
        id
    }

    /// Drop what is older than keep_days and what is over [MAX_MESSAGES].
    /// True when something was dropped.
    pub fn prune(&mut self, now_ms: u64, keep_days: u32) -> bool {
        let before = self.messages.len();
        let keep_ms = u64::from(keep_days.clamp(1, 365)) * DAY_MS;
        self.messages.retain(|m| m.at_ms.saturating_add(keep_ms) >= now_ms);
        if self.messages.len() > MAX_MESSAGES {
            let extra = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..extra);
        }
        self.messages.len() != before
    }

    /// Store a message unless its ref is already there, or the same message
    /// came before under another ref ([Pushed::Replayed]). The id is the larger
    /// of "previous id + 1" and the clock, so it never goes backwards.
    pub fn push(&mut self, now_ms: u64, keep_days: u32, new: NewSms<'_>) -> Pushed {
        self.prune(now_ms, keep_days);
        let reference: String = new.reference.trim().chars().take(MAX_REF_CHARS).collect();
        if !reference.is_empty() && self.messages.iter().any(|m| m.reference == reference) {
            return Pushed::Duplicate;
        }
        let sent_ms = if (SENT_MIN_MS..=now_ms.saturating_add(DAY_MS)).contains(&new.sent_ms) {
            new.sent_ms
        } else {
            0
        };
        // Compared as the request gave them; cleaned up and cut only for showing.
        let match_key = message_key(new.from, new.text);
        let serial = clean_label(new.serial);
        if !reference.is_empty() && self.messages.iter().any(|m| m.copy_ref == reference) {
            return Pushed::Replayed;
        }
        // The same sent time first, then the nearest within SENT_MATCH_MS: copies
        // that come in another order each still find their own message.
        let found = self
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| same_received(m, &match_key, &serial, sent_ms, &reference))
            .min_by_key(|(_, m)| (m.sent_ms.abs_diff(sent_ms), m.id))
            .map(|(i, _)| i);
        if let Some(i) = found {
            self.messages[i].copy_ref = reference;
            return Pushed::Replayed;
        }
        let from = clean_label(new.from);
        let text = clean_text(new.text);
        let id = self.next_id(now_ms);
        let at_ms = if new.received_ms > 0 && new.received_ms <= now_ms.saturating_add(DAY_MS) {
            new.received_ms
        } else {
            now_ms
        };
        self.messages.push(SmsMessage {
            id,
            at_ms,
            from,
            to: clean_label(new.to),
            text,
            serial,
            device: clean_label(new.device),
            reference,
            dir: dir_in(),
            sub_id: new.sub_id,
            status: String::new(),
            error: String::new(),
            unread: true,
            sent_ms,
            copy_ref: String::new(),
            match_key,
        });
        self.prune(now_ms, keep_days);
        Pushed::Stored(id)
    }

    /// Store a message sent from the console, as "sending"; its id.
    pub fn push_out(&mut self, now_ms: u64, keep_days: u32, new: NewOut<'_>) -> u64 {
        self.prune(now_ms, keep_days);
        let id = self.next_id(now_ms);
        self.messages.push(SmsMessage {
            id,
            at_ms: now_ms,
            from: clean_label(new.from),
            to: clean_label(new.to),
            text: clean_out_text(new.text),
            serial: clean_label(new.serial),
            device: clean_label(new.device),
            reference: String::new(),
            dir: DIR_OUT.to_string(),
            sub_id: new.sub_id,
            status: STATUS_SENDING.to_string(),
            error: String::new(),
            unread: false,
            sent_ms: 0,
            copy_ref: String::new(),
            match_key: String::new(),
        });
        self.prune(now_ms, keep_days);
        id
    }

    /// Record what became of a sent message; the message as it is now.
    pub fn set_status(&mut self, id: u64, status: &str, error: &str) -> Option<SmsMessage> {
        let m = self.messages.iter_mut().find(|m| m.id == id && m.is_out())?;
        m.status = status.to_string();
        m.error = error.chars().take(MAX_LABEL_CHARS).collect();
        Some(m.clone())
    }

    /// Sent messages still marked "sending" become "timeout": after a restart
    /// nobody waits for their result any more. True when one changed.
    fn settle_sending(&mut self) -> bool {
        let mut changed = false;
        for m in self.messages.iter_mut().filter(|m| m.is_out() && m.status == STATUS_SENDING) {
            m.status = STATUS_TIMEOUT.to_string();
            changed = true;
        }
        changed
    }

    /// The conversations, newest first. key_of gives a message's conversation
    /// ([thread_key] with the country of its SIM); name_of the contact name of
    /// a conversation's newest message. q (case is ignored) matches the name,
    /// the number or any message's text; an empty q matches everything.
    pub fn threads(&self, q: &str, key_of: &dyn Fn(&SmsMessage) -> String, name_of: &dyn Fn(&SmsMessage) -> String) -> Vec<Thread> {
        let needle = fold(q);
        let mut by_key: HashMap<String, (Thread, bool)> = HashMap::new();
        for m in &self.messages {
            let key = key_of(m);
            let hit = !needle.is_empty() && (fold(&m.text).contains(&needle) || fold(m.peer()).contains(&needle));
            let entry = by_key.entry(key.clone()).or_insert_with(|| {
                (Thread { key, number: String::new(), last: m.clone(), count: 0, last_in_at: 0, unread: 0 }, false)
            });
            let (t, found) = entry;
            t.count += 1;
            if m.id >= t.last.id {
                t.last = m.clone();
            }
            if !m.is_out() {
                t.last_in_at = t.last_in_at.max(m.at_ms);
                t.unread += usize::from(m.unread);
            }
            *found |= hit;
        }
        let mut out: Vec<Thread> = by_key
            .into_values()
            .filter_map(|(mut t, found)| {
                t.number = t.last.peer().to_string();
                let keep = needle.is_empty() || found || fold(&t.key).contains(&needle) || fold(&name_of(&t.last)).contains(&needle);
                keep.then_some(t)
            })
            .collect();
        out.sort_by(|a, b| (b.last.at_ms, b.last.id).cmp(&(a.last.at_ms, a.last.id)));
        out
    }

    /// Every message of the conversation key, oldest first.
    pub fn thread(&self, key: &str, key_of: &dyn Fn(&SmsMessage) -> String) -> Vec<SmsMessage> {
        self.messages.iter().filter(|m| key_of(m) == key).cloned().collect()
    }

    /// Mark the received messages of the conversation key read, those up to
    /// the id up_to (all when None): one that came in after the owner looked
    /// stays unread. How many changed.
    pub fn mark_read(&mut self, key: &str, up_to: Option<u64>, key_of: &dyn Fn(&SmsMessage) -> String) -> usize {
        let mut changed = 0;
        for m in self.messages.iter_mut().filter(|m| m.unread && up_to.map_or(true, |u| m.id <= u)) {
            if key_of(&*m) == key {
                m.unread = false;
                changed += 1;
            }
        }
        changed
    }

    /// Remove the conversation key; how many messages that was.
    pub fn delete_thread(&mut self, key: &str, key_of: &dyn Fn(&SmsMessage) -> String) -> usize {
        let before = self.messages.len();
        self.messages.retain(|m| key_of(m) != key);
        before - self.messages.len()
    }

    /// A page of messages, newest first: those with an id below before_id (all
    /// when None) whose sender, text or contact name holds q (case is ignored;
    /// an empty q matches everything). name_of gives the contact name of a
    /// sender, or an empty string.
    pub fn page(&self, q: &str, before_id: Option<u64>, limit: usize, name_of: &dyn Fn(&str) -> String) -> Page {
        let limit = limit.clamp(1, PAGE_MAX);
        let needle = fold(q);
        let mut names: HashMap<&str, String> = HashMap::new();
        let mut hits = self
            .messages
            .iter()
            .rev()
            .filter(|m| before_id.map_or(true, |b| m.id < b))
            .filter(|m| {
                needle.is_empty()
                    || fold(&m.from).contains(&needle)
                    || fold(&m.text).contains(&needle)
                    || names
                        .entry(m.from.as_str())
                        .or_insert_with(|| fold(&name_of(&m.from)))
                        .contains(&needle)
            });
        let messages: Vec<SmsMessage> = hits.by_ref().take(limit).cloned().collect();
        let has_more = hits.next().is_some();
        Page { total: self.messages.len(), messages, has_more }
    }

    /// True when a message with this id was there.
    pub fn delete(&mut self, id: u64) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != id);
        self.messages.len() != before
    }

    /// Remove everything; how many messages that was.
    pub fn clear(&mut self) -> usize {
        let n = self.messages.len();
        self.messages.clear();
        n
    }
}

/// Lower case with runs of whitespace as one space, for comparing.
fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A sender as compared for "the same message": the whole number, only the
/// marks between its digits left out ("+886 912-345 678" is "+886912345678");
/// a name exactly as given.
fn sender_id(s: &str) -> String {
    let t = s.trim();
    let mut chars = t.chars();
    let plus = t.starts_with('+');
    if plus {
        chars.next();
    }
    let rest = chars.as_str();
    let number = rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || " ()./-".contains(c));
    if !number {
        return t.to_string();
    }
    let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
    if plus {
        format!("+{digits}")
    } else {
        digits
    }
}

/// Which reader on the phone a forwarder's ref names: `hook` or `inbox`
/// before the first ':'. None for any other ref (an older forwarder, a script).
fn ref_source(reference: &str) -> Option<&str> {
    match reference.split_once(':') {
        Some((src @ ("hook" | "inbox"), _)) => Some(src),
        _ => None,
    }
}

/// What a received message is compared by: a digest of the sender's whole
/// number ([sender_id]) and the whole text, only the spaces around it left
/// out, each with its length in front so no two pairs read the same.
fn message_key(from: &str, text: &str) -> String {
    use sha2::{Digest, Sha256};
    let (from, text) = (sender_id(from), text.trim());
    let raw = format!("{}:{from}{}:{text}", from.len(), text.len());
    Sha256::digest(raw.as_bytes()).iter().take(MATCH_KEY_HEX / 2).map(|b| format!("{b:02x}")).collect()
}

/// `m` is a received message this one under `reference` may be a copy of:
/// from the other reader on the same phone, with the same sender and text
/// ([message_key]) and a sent time within [SENT_MATCH_MS], and not yet taken
/// as a copy of anything. Without a sent time, a phone, or a reader on either
/// side, nothing is the same: two messages from one reader are two texts.
fn same_received(m: &SmsMessage, match_key: &str, serial: &str, sent_ms: u64, reference: &str) -> bool {
    let (Some(here), Some(there)) = (ref_source(reference), ref_source(&m.reference)) else {
        return false;
    };
    !m.is_out()
        && here != there
        && m.copy_ref.is_empty()
        && sent_ms > 0
        && m.sent_ms > 0
        && m.sent_ms.abs_diff(sent_ms) <= SENT_MATCH_MS
        && !serial.is_empty()
        && m.serial == serial
        && !m.match_key.is_empty()
        && m.match_key == match_key
}

/// At most `max` characters of `s`, never cut inside a grapheme (a letter and
/// its vowel signs or marks stay together); true when something was cut off.
/// A single grapheme longer than `max` on its own (made up: one letter with
/// thousands of marks) is cut by characters, so the text never comes out empty.
fn cut_chars(s: &str, max: usize) -> (String, bool) {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = String::new();
    let mut n = 0;
    for g in s.graphemes(true) {
        let len = g.chars().count();
        if n + len > max {
            if len > max {
                out.extend(g.chars().take(max - n));
            }
            return (out, true);
        }
        out.push_str(g);
        n += len;
    }
    (out, false)
}

/// One line, at most [MAX_LABEL_CHARS] characters.
fn clean_label(s: &str) -> String {
    cut_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), MAX_LABEL_CHARS).0
}

/// Outgoing console text: line breaks kept as `\n`, trimmed, at most
/// [SEND_MAX_LETTERS] letters as written. The received-message cut
/// ([MAX_TEXT_CHARS] characters) would split a letter made of many parts and
/// drop text the page still allows.
fn clean_out_text(s: &str) -> String {
    let unified = s.replace("\r\n", "\n").replace('\r', "\n");
    crate::errands::take_graphemes(unified.trim(), SEND_MAX_LETTERS)
}

/// The text with its line breaks (as \n), trimmed, cut to [MAX_TEXT_CHARS]
/// characters (not bytes, nor inside a grapheme) with a trailing ellipsis.
fn clean_text(s: &str) -> String {
    let unified = s.replace("\r\n", "\n").replace('\r', "\n");
    let (mut text, cut) = cut_chars(unified.trim(), MAX_TEXT_CHARS);
    if cut {
        text.push('…');
    }
    text
}

/// A message from elsewhere (a backup) cleaned up the way a pushed or sent one
/// is; its time no later than `latest`. None: a direction, or a state for that
/// direction, this agent does not know.
fn cleaned(m: SmsMessage, latest: u64) -> Option<SmsMessage> {
    let known = match m.dir.as_str() {
        DIR_IN => m.status.is_empty(),
        DIR_OUT => [STATUS_SENDING, STATUS_SENT, STATUS_FAILED, STATUS_TIMEOUT].contains(&m.status.as_str()),
        _ => false,
    };
    if !known {
        return None;
    }
    let unread = m.unread && m.dir == DIR_IN;
    let sent_ms = if m.dir == DIR_IN && m.sent_ms >= SENT_MIN_MS { m.sent_ms } else { 0 };
    let copy_ref = if m.dir == DIR_IN { m.copy_ref.trim().chars().take(MAX_REF_CHARS).collect() } else { String::new() };
    let match_key = if m.dir == DIR_IN && m.match_key.len() == MATCH_KEY_HEX && m.match_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        m.match_key.clone()
    } else {
        String::new()
    };
    Some(SmsMessage {
        id: m.id,
        at_ms: m.at_ms.min(latest),
        from: clean_label(&m.from),
        to: clean_label(&m.to),
        text: if m.dir == DIR_OUT { clean_out_text(&m.text) } else { clean_text(&m.text) },
        serial: clean_label(&m.serial),
        device: clean_label(&m.device),
        reference: m.reference.trim().chars().take(MAX_REF_CHARS).collect(),
        dir: m.dir,
        sub_id: m.sub_id,
        status: m.status,
        error: clean_label(&m.error),
        unread,
        sent_ms,
        copy_ref,
        match_key,
    })
}

/// The clock in Unix milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Full-width digits and signs as plain ones ("０９１２", "＋886").
fn ascii_form(c: char) -> char {
    match c {
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
        '＋' => '+',
        '－' | '‐' | '‑' | '–' | '—' => '-',
        '（' => '(',
        '）' => ')',
        '．' => '.',
        '\u{3000}' => ' ',
        _ => c,
    }
}

/// A number a text can be sent to: the digits (3 to 20), with a leading + when
/// written so, once spaces, -, (, ) and . are taken out. None for anything else
/// (a sender name like "BankInfo", a short code with a #).
pub fn sendable_number(raw: &str) -> Option<String> {
    let plain: String = raw
        .trim()
        .chars()
        .map(ascii_form)
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')' | '.'))
        .collect();
    let digits = plain.strip_prefix('+').unwrap_or(&plain);
    ((3..=20).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit())).then_some(plain)
}

/// Validate a recipient number before sending a text or offering a reply:
/// rejects short codes (`<= 7` digits such as emergency `110`/`119`/`911`/`112`)
/// and, via [`crate::errands::check_number`], premium-rate or malformed numbers.
///
/// `+...` numbers are checked against their destination country (`phone_region::normalize`)
/// so international texts remain allowed; local numbers are checked against `region`.
pub fn check_send_number(raw: &str, region: Option<&str>) -> Result<String, &'static str> {
    let to = sendable_number(raw).ok_or("bad_number")?;
    if to.trim_start_matches('+').len() <= 7 {
        return Err("not_allowed");
    }
    let dest_region = if to.starts_with('+') {
        crate::phone_region::normalize(&to, None)
            .map(|p| p.country.to_string())
            .ok_or("bad_number")?
    } else {
        match region.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => r.to_ascii_lowercase(),
            None => return Ok(to),
        }
    };
    crate::errands::check_number(&to, &dest_region).map(|_| to)
}

/// The conversation a message with the other party peer belongs to. A phone
/// number in international form when it reads as one (its digits taken in
/// region, the country of the SIM, when it has no country code), so 0912…
/// and +886912… meet; else its digits. A sender name (letters) in lower case;
/// no sender at all is [NO_SENDER_KEY].
pub fn thread_key(peer: &str, region: Option<&str>) -> String {
    let plain: String = peer.trim().chars().map(ascii_form).collect();
    if plain.trim().is_empty() {
        return NO_SENDER_KEY.to_string();
    }
    let digits: String = plain.chars().filter(char::is_ascii_digit).collect();
    if plain.chars().any(char::is_alphabetic) || !(3..=20).contains(&digits.len()) {
        return fold(&plain);
    }
    if let Some(n) = crate::phone_region::normalize(&plain, region) {
        // "+886 0912…": the trunk 0 written after the country code (Italy keeps its 0).
        let split = crate::phone_region::calling_code(n.country)
            .and_then(|code| n.e164.strip_prefix('+')?.strip_prefix(code).map(|national| (code, national)));
        return match split {
            Some((code, national)) if code != "39" && national.starts_with('0') => {
                format!("+{code}{}", national.trim_start_matches('0'))
            }
            _ => n.e164,
        };
    }
    let intl = plain.chars().find(|c| c.is_ascii_digit() || *c == '+') == Some('+');
    match (intl, digits.strip_prefix("00")) {
        (true, _) => format!("+{digits}"),
        (false, Some(rest)) if rest.len() >= 3 => format!("+{rest}"),
        _ => digits,
    }
}

#[derive(Deserialize)]
struct SmsFile {
    #[serde(default, deserialize_with = "first_messages")]
    messages: Vec<SmsMessage>,
}

/// The first [MAX_MESSAGES] messages of the list; the rest are read past, not kept.
fn first_messages<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SmsMessage>, D::Error> {
    struct First;
    impl<'de> serde::de::Visitor<'de> for First {
        type Value = Vec<SmsMessage>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a list of text messages")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_MESSAGES {
                match seq.next_element()? {
                    Some(m) => out.push(m),
                    None => return Ok(out),
                }
            }
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }
    d.deserialize_seq(First)
}

#[derive(Serialize)]
struct SmsFileRef<'a> {
    messages: &'a [SmsMessage],
}

/// The book and its file. Every call that changes the book writes the file
/// before it returns; the time and the retention come from the caller.
pub struct SmsStore {
    path: PathBuf,
    book: Mutex<SmsBook>,
    /// Bageo inside the phone app ([`SmsStore::off`]): no text page, nothing
    /// is kept and no file is written.
    off: bool,
}

impl SmsStore {
    /// The messages kept in dir (none while the file does not exist), without
    /// those that are too old by now.
    pub fn open(dir: PathBuf, now_ms: u64, keep_days: u32) -> Arc<Self> {
        let path = dir.join(FILE_NAME);
        drop_old_unreadable(&dir, now_ms, keep_days);
        let mut book = SmsBook::from_messages(load_file(&path));
        let settled = book.settle_sending();
        let pruned = book.prune(now_ms, keep_days);
        let store = Self { path, book: Mutex::new(book), off: false };
        if pruned || settled {
            store.save(&store.lock());
        }
        Arc::new(store)
    }

    /// No texts at all (the phone app: the phone's own messages app has them).
    /// Nothing is read, kept or written; the folder is never made.
    pub fn off() -> Arc<Self> {
        Arc::new(Self { path: PathBuf::new(), book: Mutex::new(SmsBook::from_messages(Vec::new())), off: true })
    }

    /// True for [`SmsStore::off`]: the console has no text page.
    pub fn is_off(&self) -> bool {
        self.off
    }

    fn lock(&self) -> MutexGuard<'_, SmsBook> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The folder the messages are kept in.
    pub fn dir(&self) -> PathBuf {
        self.path.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// Add the messages of a backup that are not here yet; how many.
    pub fn merge(&self, messages: Vec<SmsMessage>) -> usize {
        if self.off {
            return 0;
        }
        let mut book = self.lock();
        let added = book.merge(now_ms(), messages);
        if added > 0 {
            self.save(&book);
        }
        added
    }

    /// Write the file. A failure is logged and the messages stay in memory.
    fn save(&self, book: &SmsBook) {
        if self.off {
            return;
        }
        let body = match serde_json::to_vec(&SmsFileRef { messages: book.messages() }) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("sms store: encode failed: {e}");
                return;
            }
        };
        if let Err(e) = write_atomic(&self.path, &body) {
            tracing::warn!("sms store: write {} failed: {e}", self.path.display());
        }
    }

    pub fn push(&self, now_ms: u64, keep_days: u32, new: NewSms<'_>) -> Pushed {
        if self.off {
            return Pushed::Duplicate;
        }
        let mut book = self.lock();
        let before = book.len();
        let pushed = book.push(now_ms, keep_days, new);
        // A copy marks the message it is a copy of: saved too.
        if matches!(pushed, Pushed::Stored(_) | Pushed::Replayed) || book.len() != before {
            self.save(&book);
        }
        pushed
    }

    pub fn list(&self, now_ms: u64, keep_days: u32, q: &str, before_id: Option<u64>, limit: usize, name_of: &dyn Fn(&str) -> String) -> Page {
        let mut book = self.lock();
        if book.prune(now_ms, keep_days) {
            self.save(&book);
        }
        book.page(q, before_id, limit, name_of)
    }

    /// Store a message sent from the console ("sending"); the message.
    pub fn push_out(&self, now_ms: u64, keep_days: u32, new: NewOut<'_>) -> SmsMessage {
        let mut book = self.lock();
        let id = book.push_out(now_ms, keep_days, new);
        self.save(&book);
        book.get(id).cloned().expect("just stored")
    }

    pub fn get(&self, id: u64) -> Option<SmsMessage> {
        self.lock().get(id).cloned()
    }

    /// Drop the messages older than keep_days (the setting as it is now), and
    /// the old copies of a file that could not be read; how many messages went.
    pub fn purge(&self, now_ms: u64, keep_days: u32) -> usize {
        let mut book = self.lock();
        let before = book.len();
        if book.prune(now_ms, keep_days) {
            self.save(&book);
        }
        if let Some(dir) = self.path.parent() {
            drop_old_unreadable(dir, now_ms, keep_days);
        }
        before - book.len()
    }

    /// Record what became of a sent message; None when it is gone.
    pub fn set_status(&self, id: u64, status: &str, error: &str) -> Option<SmsMessage> {
        let mut book = self.lock();
        let m = book.set_status(id, status, error)?;
        self.save(&book);
        Some(m)
    }

    /// The conversations, newest first, and how many messages there are in all
    /// ([SmsBook::threads]).
    pub fn threads(
        &self,
        now_ms: u64,
        keep_days: u32,
        q: &str,
        key_of: &dyn Fn(&SmsMessage) -> String,
        name_of: &dyn Fn(&SmsMessage) -> String,
    ) -> (usize, Vec<Thread>) {
        let mut book = self.lock();
        if book.prune(now_ms, keep_days) {
            self.save(&book);
        }
        (book.len(), book.threads(q, key_of, name_of))
    }

    /// Every message of the conversation key, oldest first.
    pub fn thread(&self, now_ms: u64, keep_days: u32, key: &str, key_of: &dyn Fn(&SmsMessage) -> String) -> Vec<SmsMessage> {
        let mut book = self.lock();
        if book.prune(now_ms, keep_days) {
            self.save(&book);
        }
        book.thread(key, key_of)
    }

    /// [SmsBook::mark_read], saved when something changed.
    pub fn mark_read(&self, key: &str, up_to: Option<u64>, key_of: &dyn Fn(&SmsMessage) -> String) -> usize {
        let mut book = self.lock();
        let changed = book.mark_read(key, up_to, key_of);
        if changed > 0 {
            self.save(&book);
        }
        changed
    }

    /// Remove a conversation; how many messages that was.
    pub fn delete_thread(&self, key: &str, key_of: &dyn Fn(&SmsMessage) -> String) -> usize {
        let mut book = self.lock();
        let removed = book.delete_thread(key, key_of);
        if removed > 0 {
            self.save(&book);
        }
        removed
    }

    pub fn delete(&self, id: u64) -> bool {
        let mut book = self.lock();
        let found = book.delete(id);
        if found {
            self.save(&book);
        }
        found
    }

    pub fn clear(&self) -> usize {
        let mut book = self.lock();
        let removed = book.clear();
        if removed > 0 {
            self.save(&book);
        }
        // "Delete all" means all: also the copies of a file that could not be read.
        if let Some(dir) = self.path.parent() {
            drop_unreadable(dir, None);
        }
        removed
    }
}

/// The messages of a `messages.json` (a backup's): the first [MAX_MESSAGES] of them.
pub fn messages_from_json(bytes: &[u8]) -> serde_json::Result<Vec<SmsMessage>> {
    serde_json::from_slice::<SmsFile>(bytes).map(|f| f.messages)
}

/// The messages of the file. A file that cannot be read is moved aside (so the
/// next save does not overwrite it) and the list starts empty.
/// Files moved aside hold text messages too: they go once they are older than
/// the days messages are kept ([drop_old_unreadable]).
fn load_file(path: &Path) -> Vec<SmsMessage> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            tracing::warn!("sms store: read {} failed: {e}", path.display());
            return Vec::new();
        }
    };
    match serde_json::from_slice::<SmsFile>(&raw) {
        Ok(file) => file.messages,
        Err(e) => {
            let aside = path.with_file_name(format!("{FILE_NAME}.unreadable-{}", now_ms()));
            tracing::warn!("sms store: {} is not readable ({e}); moved to {}", path.display(), aside.display());
            let _ = std::fs::rename(path, &aside);
            Vec::new()
        }
    }
}

/// Remove the files [load_file] moved aside more than keep_days ago (their
/// name ends with the time they were moved, in Unix milliseconds).
fn drop_old_unreadable(dir: &Path, now_ms: u64, keep_days: u32) {
    let keep_ms = u64::from(keep_days.clamp(1, 365)) * DAY_MS;
    drop_unreadable(dir, Some((now_ms, keep_ms)));
}

/// Remove the files [load_file] moved aside: those older than `older_than`
/// (now, age in milliseconds), or all of them when it is None.
fn drop_unreadable(dir: &Path, older_than: Option<(u64, u64)>) {
    let prefix = format!("{FILE_NAME}.unreadable-");
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(moved_ms) = name.strip_prefix(&prefix).and_then(|t| t.parse::<u64>().ok()) else { continue };
        let old_enough = match older_than {
            Some((now_ms, keep_ms)) => now_ms.saturating_sub(moved_ms) > keep_ms,
            None => true,
        };
        if old_enough {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Write body to a new file next to path, then rename it over path: a crash
/// leaves the old file or the new one, never half of one.
fn write_atomic(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{FILE_NAME}.tmp"));
    crate::private_file::write_atomic(path, &tmp, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEEP: u32 = 15;
    const NOW: u64 = 1_800_000_000_000;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bageo-sms-{tag}-{}", uuid::Uuid::new_v4().simple()))
    }

    fn sms<'a>(from: &'a str, text: &'a str) -> NewSms<'a> {
        NewSms { from, text, ..Default::default() }
    }

    fn no_name(_: &str) -> String {
        String::new()
    }

    fn all(book: &SmsBook) -> Vec<SmsMessage> {
        book.page("", None, PAGE_MAX, &no_name).messages
    }

    fn key_tw(m: &SmsMessage) -> String {
        thread_key(m.peer(), Some("tw"))
    }

    fn out_to<'a>(to: &'a str, text: &'a str) -> NewOut<'a> {
        NewOut { to, text, from: "0912000111", serial: "TESTSERIAL01", device: "Pixel Test", sub_id: Some(1) }
    }

    #[test]
    fn received_messages_stay_unread_until_their_conversation_is_read() {
        let dir = temp_dir("unread");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let Pushed::Stored(first) = store.push(NOW, KEEP, sms("0912345678", "first")) else { panic!("stored") };
        store.push(NOW + 1, KEEP, sms("+16505550142", "someone else"));
        store.push_out(NOW + 2, KEEP, out_to("0912345678", "my reply"));
        let unread = |s: &SmsStore| {
            let (_, threads) = s.threads(NOW + 10, KEEP, "", &key_tw, &|_: &SmsMessage| String::new());
            let mut v: Vec<(String, usize)> = threads.into_iter().map(|t| (t.key, t.unread)).collect();
            v.sort();
            v
        };
        let both = |a: usize, b: usize| vec![("+16505550142".to_string(), a), ("+886912345678".to_string(), b)];
        assert_eq!(unread(&store), both(1, 1), "a sent one is not unread");
        // What came in after the owner looked stays unread.
        store.push(NOW + 3, KEEP, sms("+886912345678", "second"));
        assert_eq!(store.mark_read("+886912345678", Some(first), &key_tw), 1);
        assert_eq!(unread(&store), both(1, 1));
        assert_eq!(store.mark_read("+886912345678", None, &key_tw), 1);
        assert_eq!(store.mark_read("+886912345678", None, &key_tw), 0, "nothing left");
        assert_eq!(unread(&SmsStore::open(dir.clone(), NOW + 10, KEEP)), both(1, 0), "saved");
        // A file from before the mark existed: everything in it reads as read.
        let old: Vec<SmsMessage> = serde_json::from_str(r#"[{"id": 1, "at_ms": 1, "from": "0912345678", "text": "old"}]"#).unwrap();
        assert!(!old[0].unread);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_retention_purge_follows_the_setting() {
        let dir = temp_dir("retention");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        store.push_out(NOW - 10 * DAY_MS, KEEP, out_to("+15555550123", "sent ten days ago"));
        for (received_ms, text) in [(NOW - 10 * DAY_MS, "ten days old"), (NOW - DAY_MS / 2, "today")] {
            store.push(NOW, KEEP, NewSms { received_ms, from: "+15555550123", text, ..Default::default() });
        }
        assert_eq!(store.purge(NOW, 15), 0);
        assert_eq!(store.purge(NOW, 5), 2, "received and sent ones alike");
        let left = |s: &SmsStore| s.list(NOW, 365, "", None, PAGE_MAX, &no_name).messages.into_iter().map(|m| m.text).collect::<Vec<_>>();
        assert_eq!(left(&store), vec!["today".to_string()]);
        assert_eq!(left(&SmsStore::open(dir.clone(), NOW, 365)), vec!["today".to_string()], "saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_thread_key_puts_local_and_international_numbers_together() {
        let same = |region: &str, a: &str, b: &str| {
            assert_eq!(thread_key(a, Some(region)), thread_key(b, Some(region)), "{a} / {b} in {region}");
        };
        // Taiwan
        same("tw", "0912345678", "+886912345678");
        same("tw", "0912-345-678", "+886 0912 345 678");
        same("tw", "０９１２３４５６７８", "00886912345678");
        assert_eq!(thread_key("0912345678", Some("tw")), "+886912345678");
        // United States
        same("us", "(650) 555-0142", "+1 650 555 0142");
        assert_eq!(thread_key("650.555.0142", Some("us")), "+16505550142");
        // Japan
        same("jp", "090-1234-5678", "+81 90 1234 5678");
        // A number with its own country code reads the same on any SIM.
        assert_eq!(thread_key("+16505550142", Some("tw")), thread_key("+16505550142", Some("jp")));
        // The same local digits are another number in another country.
        assert_ne!(thread_key("0912345678", Some("tw")), thread_key("0912345678", Some("jp")));
        // Without a country: the digits.
        assert_eq!(thread_key("0912345678", None), "0912345678");
        assert_eq!(thread_key("+886 912 345 678", None), "+886912345678");
        // Sender names, short codes, nobody.
        assert_eq!(thread_key(" BankInfo ", Some("tw")), "bankinfo");
        assert_eq!(thread_key("bankinfo", None), "bankinfo");
        assert_eq!(thread_key("中華電信", Some("tw")), "中華電信");
        assert_eq!(thread_key("", Some("tw")), NO_SENDER_KEY);
        assert_eq!(thread_key("   ", None), NO_SENDER_KEY);
        assert_eq!(thread_key("55", Some("tw")), "55");
    }

    #[test]
    fn sms_sendable_number_takes_digits_only() {
        assert_eq!(sendable_number(" +886 912-345-678 ").as_deref(), Some("+886912345678"));
        assert_eq!(sendable_number("(650) 555.0142").as_deref(), Some("6505550142"));
        assert_eq!(sendable_number("１２３").as_deref(), Some("123"));
        for bad in ["", "BankInfo", "12", "#123", "++886912", "0912 345 678 ext 5", "1".repeat(21).as_str()] {
            assert_eq!(sendable_number(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn sms_check_send_number_blocks_emergency_short_and_premium_numbers() {
        for bad in ["110", "119", "911", "112", "113", "165", "1999", "+110", "１１９", "1234567"] {
            assert_eq!(check_send_number(bad, Some("tw")), Err("not_allowed"), "{bad}");
            assert_eq!(check_send_number(bad, None), Err("not_allowed"), "{bad}");
        }
        assert_eq!(check_send_number("0204-123-456", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("+886204123456", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("0196834567", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("+1 900-555-0100", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("900-555-0100", Some("us")), Err("not_allowed"));
        assert_eq!(check_send_number("+81-990-123-456", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("00886912345678", Some("tw")), Err("not_allowed"));
        assert_eq!(check_send_number("BankInfo", Some("tw")), Err("bad_number"));
        assert_eq!(check_send_number("912345678", Some("tw")), Err("bad_number"));
        // Normal local, toll-free, and international numbers remain allowed.
        assert_eq!(check_send_number("0912-345-678", Some("tw")).as_deref(), Ok("0912345678"));
        assert_eq!(check_send_number("0800-123-456", Some("tw")).as_deref(), Ok("0800123456"));
        assert_eq!(check_send_number("+1 (650) 555-0142", Some("tw")).as_deref(), Ok("+16505550142"));
        assert_eq!(check_send_number("+81 90-1234-5678", Some("tw")).as_deref(), Ok("+819012345678"));
    }

    #[test]
    fn sms_threads_group_sort_and_search_in_many_languages() {
        let mut book = SmsBook::default();
        let rows: [(u64, &str, &str); 8] = [
            (1, "0912345678", "您的包裹已送達"),
            (2, "+81312345678", "明日の予定を確認してください"),
            (3, "+821012345678", "내일 회의는 오후 3시입니다"),
            (4, "+966500000000", "موعدك غدا الساعة العاشرة"),
            (5, "+66812345678", "พรุ่งนี้เจอกันที่ร้านกาแฟ"),
            (6, "+34600000000", "¿Nos vemos mañana en la estación?"),
            (7, "+886912345678", "第二則：明天見"),
            (8, "BankInfo", "Your statement is ready"),
        ];
        for (t, from, text) in rows {
            book.push(NOW + t, KEEP, NewSms { from, text, sub_id: Some(1), ..Default::default() });
        }
        book.push_out(NOW + 9, KEEP, out_to("+81 3-1234-5678", "了解です"));
        let names = |m: &SmsMessage| if key_tw(m) == "+886912345678" { "王小明".to_string() } else { String::new() };
        let all = book.threads("", &key_tw, &names);
        assert_eq!(all.len(), 7, "0912… and +886912… are one conversation");
        assert_eq!(all[0].key, "+81312345678", "newest first");
        assert_eq!((all[0].count, all[0].last.dir.as_str(), all[0].last.status.as_str()), (2, "out", "sending"));
        assert_eq!(all[0].last_in_at, NOW + 2);
        assert_eq!(all[0].number, "+81 3-1234-5678", "the newest message's number as written");
        let tw = all.iter().find(|t| t.key == "+886912345678").unwrap();
        assert_eq!((tw.count, tw.number.as_str(), tw.last.text.as_str(), tw.last_in_at), (2, "+886912345678", "第二則：明天見", NOW + 7));
        let bank = all.iter().find(|t| t.key == "bankinfo").unwrap();
        assert_eq!(bank.number, "BankInfo");
        let found = |q: &str| book.threads(q, &key_tw, &names).into_iter().map(|t| t.key).collect::<Vec<_>>();
        for (q, key) in [
            ("包裹", "+886912345678"),
            ("王小明", "+886912345678"),
            ("予定", "+81312345678"),
            ("了解", "+81312345678"),
            ("회의는", "+821012345678"),
            ("الساعة", "+966500000000"),
            ("ร้านกาแฟ", "+66812345678"),
            ("MAÑANA", "+34600000000"),
            ("bankinfo", "bankinfo"),
            ("statement", "bankinfo"),
            ("0912345678", "+886912345678"),
            ("886912345678", "+886912345678"),
        ] {
            assert_eq!(found(q), vec![key.to_string()], "q {q:?}");
        }
        assert!(found("nothing like this").is_empty());
        // One conversation, oldest first.
        let jp = book.thread("+81312345678", &key_tw);
        assert_eq!(jp.iter().map(|m| m.dir.as_str()).collect::<Vec<_>>(), vec!["in", "out"]);
        // Deleting it leaves the others.
        assert_eq!(book.delete_thread("+886912345678", &key_tw), 2);
        assert_eq!(book.threads("", &key_tw, &names).len(), 6);
        assert_eq!(book.delete_thread("+886912345678", &key_tw), 0);
    }

    #[test]
    fn sms_sent_messages_keep_their_status() {
        let dir = temp_dir("out");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let m = store.push_out(NOW, KEEP, out_to("+886912345678", "  回覆內容 \n第二行 "));
        assert_eq!((m.dir.as_str(), m.status.as_str(), m.error.as_str()), ("out", "sending", ""));
        assert_eq!((m.from.as_str(), m.to.as_str(), m.peer()), ("0912000111", "+886912345678", "+886912345678"));
        assert_eq!((m.text.as_str(), m.sub_id, m.serial.as_str()), ("回覆內容 \n第二行", Some(1), "TESTSERIAL01"));
        let failed = store.set_status(m.id, STATUS_FAILED, "no_service").unwrap();
        assert_eq!((failed.status.as_str(), failed.error.as_str()), ("failed", "no_service"));
        // A received message has no send status.
        let Pushed::Stored(in_id) = store.push(NOW + 1, KEEP, sms("+886912345678", "收到")) else { panic!() };
        assert_eq!(store.set_status(in_id, STATUS_SENT, ""), None);
        assert_eq!(store.get(in_id).unwrap().status, "");
        assert_eq!(store.set_status(42, STATUS_SENT, ""), None);
        // Still "sending" when Bageo stops: after a restart nobody waits for it.
        let pending = store.push_out(NOW + 2, KEEP, out_to("+886912345678", "pending"));
        drop(store);
        let again = SmsStore::open(dir.clone(), NOW + 3, KEEP);
        assert_eq!(again.get(pending.id).unwrap().status, STATUS_TIMEOUT);
        assert_eq!(again.get(m.id).unwrap().error, "no_service");
        // Sent messages go after the retention like the others.
        assert_eq!(again.threads(NOW + 20 * DAY_MS, KEEP, "", &key_tw, &|_: &SmsMessage| String::new()).0, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_old_file_without_direction_reads_as_received() {
        let dir = temp_dir("oldfile");
        std::fs::create_dir_all(&dir).unwrap();
        let old = format!(
            r#"{{"messages":[{{"id":{id},"at_ms":{id},"from":"0912345678","to":"+886912000111","text":"舊格式","serial":"TESTSERIAL01","device":"Pixel Test","ref":"k-1"}}]}}"#,
            id = NOW
        );
        std::fs::write(dir.join("messages.json"), old).unwrap();
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let m = store.get(NOW).expect("read");
        assert_eq!((m.dir.as_str(), m.status.as_str(), m.error.as_str(), m.sub_id), ("in", "", "", None));
        assert_eq!((m.peer(), m.text.as_str(), m.reference.as_str()), ("0912345678", "舊格式", "k-1"));
        assert_eq!(store.push(NOW + 1, KEEP, NewSms { from: "x", text: "y", reference: "k-1", ..Default::default() }), Pushed::Duplicate);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_store_saves_and_reads_back_after_a_restart() {
        let dir = temp_dir("restart");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let first = store.push(NOW, KEEP, sms("+15555550123", "Your code is 123456"));
        let second = store.push(
            NOW + 5,
            KEEP,
            NewSms {
                received_ms: NOW - 2_000,
                from: "0912345678",
                to: "+15555550100",
                text: "第一行\n第二行",
                serial: "TESTSERIAL01",
                device: "Pixel Test",
                reference: "key-1",
                sub_id: Some(3),
                sent_ms: 0,
            },
        );
        let (Pushed::Stored(a), Pushed::Stored(b)) = (first, second) else { panic!("{first:?} {second:?}") };
        assert!(a < b);
        let before = store.list(NOW + 10, KEEP, "", None, PAGE_DEFAULT, &no_name);
        assert_eq!((before.total, before.has_more), (2, false));
        assert_eq!(before.messages[0].id, b, "newest first");
        assert_eq!(before.messages[0].at_ms, NOW - 2_000);
        assert_eq!(before.messages[0].text, "第一行\n第二行");
        assert_eq!((before.messages[0].serial.as_str(), before.messages[0].device.as_str()), ("TESTSERIAL01", "Pixel Test"));
        assert_eq!((before.messages[0].to.as_str(), before.messages[0].reference.as_str()), ("+15555550100", "key-1"));
        drop(store);

        assert!(dir.join("messages.json").is_file());
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["messages.json".to_string()], "no temporary file stays");

        let again = SmsStore::open(dir.clone(), NOW + 20, KEEP);
        let after = again.list(NOW + 20, KEEP, "", None, PAGE_DEFAULT, &no_name);
        assert_eq!(after.messages, before.messages);
        // Ids keep climbing after a restart, even when the clock stepped back.
        let Pushed::Stored(c) = again.push(NOW - 50_000, KEEP, sms("+15555550123", "later")) else { panic!() };
        assert!(c > b);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_store_starts_empty_when_the_file_is_not_readable() {
        let dir = temp_dir("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("messages.json"), b"{ not json").unwrap();
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        assert_eq!(store.list(NOW, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 0);
        // The broken file is kept under another name.
        let kept = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("unreadable")).count();
        assert_eq!(kept, 1);
        assert_eq!(store.push(NOW, KEEP, sms("+15555550123", "works again")), Pushed::Stored(NOW));
        assert_eq!(SmsStore::open(dir.clone(), NOW, KEEP).list(NOW, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_unreadable_copies_go_after_the_retention() {
        let dir = temp_dir("aside");
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join(format!("messages.json.unreadable-{}", NOW - 16 * DAY_MS));
        let recent = dir.join(format!("messages.json.unreadable-{}", NOW - 14 * DAY_MS));
        let other = dir.join("messages.json.unreadable-notatime");
        for f in [&old, &recent, &other] {
            std::fs::write(f, b"{ not json").unwrap();
        }
        let _ = SmsStore::open(dir.clone(), NOW, KEEP);
        assert!(!old.exists());
        assert!(recent.exists() && other.exists());
        // "Delete all" also removes the recent copy; a file that is not one of ours stays.
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        store.clear();
        assert!(!recent.exists() && other.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_ref_is_stored_only_once() {
        let dir = temp_dir("ref");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        fn with_ref(r: &str) -> NewSms<'_> {
            NewSms { from: "+15555550123", text: "same text", reference: r, ..Default::default() }
        }
        assert!(matches!(store.push(NOW, KEEP, with_ref("abc")), Pushed::Stored(_)));
        assert_eq!(store.push(NOW + 1, KEEP, with_ref("abc")), Pushed::Duplicate);
        assert_eq!(store.push(NOW + 2, KEEP, with_ref("  abc ")), Pushed::Duplicate);
        assert!(matches!(store.push(NOW + 3, KEEP, with_ref("abd")), Pushed::Stored(_)));
        // Without a ref every request is its own message.
        assert!(matches!(store.push(NOW + 4, KEEP, with_ref("")), Pushed::Stored(_)));
        assert!(matches!(store.push(NOW + 5, KEEP, with_ref(" ")), Pushed::Stored(_)));
        assert_eq!(store.list(NOW + 6, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 4);
        // Still known after a restart.
        let again = SmsStore::open(dir.clone(), NOW + 7, KEEP);
        assert_eq!(again.push(NOW + 8, KEEP, with_ref("abc")), Pushed::Duplicate);
        assert_eq!(again.list(NOW + 9, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_message_from_the_other_reader_is_taken_once() {
        // Sent three days ago; the hook took it then, the inbox gave it again at the unlock.
        let sent = NOW - 3 * DAY_MS;
        let dir = temp_dir("replay");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let msg = |from: &'static str, text: &'static str, serial: &'static str, sent_ms: u64, r: &'static str| NewSms {
            received_ms: sent_ms.max(1) + 2_000,
            from,
            text,
            serial,
            sent_ms,
            reference: r,
            ..Default::default()
        };
        assert!(matches!(store.push(NOW, KEEP, msg("+15555550123", "code 4242", "P1", sent, "hook:a")), Pushed::Stored(_)));
        // Anything that differs is another message: the time past 2 s, another number or
        // spelling of it, another letter, case or space, another phone, no phone, no sent
        // time, a ref of no known reader, the same reader.
        for (n, other) in [
            msg("+15555550123", "code 4242", "P1", sent + 3_000, "inbox:1"),
            msg("+15555550123", "code 4242", "P1", sent + DAY_MS, "inbox:2"),
            msg("+15555550124", "code 4242", "P1", sent, "inbox:3"),
            msg("+445555550123", "code 4242", "P1", sent, "inbox:4"),
            msg("5555550123", "code 4242", "P1", sent, "inbox:5"),
            msg("+15555550123", "code 4243", "P1", sent, "inbox:6"),
            msg("+15555550123", "Code 4242", "P1", sent, "inbox:7"),
            msg("+15555550123", "code  4242", "P1", sent, "inbox:8"),
            msg("+15555550123", "code 4242", "P2", sent, "inbox:9"),
            msg("+15555550123", "code 4242", "", sent, "inbox:10"),
            msg("+15555550123", "code 4242", "P1", 0, "inbox:11"),
            msg("+15555550123", "code 4242", "P1", 5, "inbox:12"),
            msg("+15555550123", "code 4242", "P1", sent, "other-13"),
            msg("+15555550123", "code 4242", "P1", sent, "hook:b"),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(matches!(store.push(NOW + 10 + n as u64, KEEP, other), Pushed::Stored(_)), "{n}");
        }
        // The copy: the number with marks, spaces around the text, the stamp 2 s off.
        let copy = msg("+1 555-555-0123", " code 4242 ", "P1", sent + 2_000, "inbox:c");
        assert_eq!(store.push(NOW + 30, KEEP, copy), Pushed::Replayed);
        assert_eq!(store.push(NOW + 31, KEEP, copy), Pushed::Replayed, "sent again: still the same copy");
        // hook:a stood for one copy; it is kept on disk. Another inbox row is another text
        // (hook:b, the same reader as hook:a, was the only other one and takes it).
        let again = SmsStore::open(dir.clone(), NOW + 40, KEEP);
        assert_eq!(again.push(NOW + 41, KEEP, msg("+15555550123", "code 4242", "P1", sent, "inbox:d")), Pushed::Replayed);
        assert!(matches!(again.push(NOW + 42, KEEP, msg("+15555550123", "code 4242", "P1", sent, "inbox:e")), Pushed::Stored(_)));
        assert_eq!(again.push(NOW + 43, KEEP, copy), Pushed::Replayed);
        let raw = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        assert_eq!(raw.matches("\"copy_ref\"").count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_texts_alike_to_the_second_stand_for_one_copy_each() {
        let sent = NOW - DAY_MS;
        let mut book = SmsBook::default();
        let msg = |r: &'static str, sent_ms: u64| NewSms {
            received_ms: sent + 1_000,
            from: "+15555550123",
            text: "您好，包裹明天送到。",
            serial: "P1",
            sent_ms,
            reference: r,
            ..Default::default()
        };
        // Two texts, the same words in the same second: two hook files, both kept.
        assert!(matches!(book.push(NOW, KEEP, msg("hook:a", sent)), Pushed::Stored(_)));
        assert!(matches!(book.push(NOW + 1, KEEP, msg("hook:b", sent)), Pushed::Stored(_)));
        // Their two inbox rows are their copies; a third row is a text of its own.
        assert_eq!(book.push(NOW + 2, KEEP, msg("inbox:1", sent)), Pushed::Replayed);
        assert_eq!(book.push(NOW + 3, KEEP, msg("inbox:2", sent)), Pushed::Replayed);
        assert!(matches!(book.push(NOW + 4, KEEP, msg("inbox:3", sent)), Pushed::Stored(_)));
        // Without a sent time nothing is a copy, not even the same words a second later.
        assert!(matches!(book.push(NOW + 5, KEEP, msg("hook:c", 0)), Pushed::Stored(_)));
        assert!(matches!(book.push(NOW + 6, KEEP, msg("inbox:4", 0)), Pushed::Stored(_)));
        // A message sent from here is no received one.
        let out = book.push_out(NOW + 7, KEEP, NewOut { to: "+15555550123", text: "您好，包裹明天送到。", serial: "P1", ..Default::default() });
        assert_eq!(book.get(out).unwrap().sent_ms, 0);
        assert!(matches!(book.push(NOW + 8, KEEP, msg("inbox:5", sent)), Pushed::Stored(_)));
    }

    #[test]
    fn copies_in_the_other_order_each_find_their_own_message() {
        // Three texts alike sent 2 s apart; their inbox copies come newest first.
        let t = NOW - DAY_MS;
        let mut book = SmsBook::default();
        let msg = |r: &'static str, sent_ms: u64| NewSms {
            received_ms: t + 10_000,
            from: "+15555550123",
            text: "code 4242",
            serial: "P1",
            sent_ms,
            reference: r,
            ..Default::default()
        };
        for (n, (r, s)) in [("hook:t", t), ("hook:t2", t + 2_000), ("hook:t4", t + 4_000)].into_iter().enumerate() {
            assert!(matches!(book.push(NOW + n as u64, KEEP, msg(r, s)), Pushed::Stored(_)));
        }
        for (n, (r, s)) in [("inbox:4", t + 4_000), ("inbox:2", t + 2_000), ("inbox:0", t)].into_iter().enumerate() {
            assert_eq!(book.push(NOW + 10 + n as u64, KEEP, msg(r, s)), Pushed::Replayed, "{r}");
        }
        let claimed: Vec<(&str, &str)> = book.messages().iter().map(|m| (m.reference.as_str(), m.copy_ref.as_str())).collect();
        assert_eq!(claimed, [("hook:t", "inbox:0"), ("hook:t2", "inbox:2"), ("hook:t4", "inbox:4")]);
        // Within 2 s but not the same time: the nearest one still free.
        assert!(matches!(book.push(NOW + 20, KEEP, msg("hook:t5", t + 5_000)), Pushed::Stored(_)));
        assert!(matches!(book.push(NOW + 21, KEEP, msg("hook:t7", t + 7_000)), Pushed::Stored(_)));
        assert_eq!(book.push(NOW + 22, KEEP, msg("inbox:6", t + 6_500)), Pushed::Replayed);
        assert_eq!(book.messages().iter().find(|m| m.reference == "hook:t7").unwrap().copy_ref, "inbox:6");
        assert!(matches!(book.push(NOW + 23, KEEP, msg("inbox:00", t)), Pushed::Stored(_)), "a fourth copy of three texts");
    }

    #[test]
    fn copies_are_compared_as_received_not_as_shown() {
        let sent = NOW - DAY_MS;
        let mut book = SmsBook::default();
        let push = |book: &mut SmsBook, from: &str, text: &str, r: &str| {
            book.push(NOW, KEEP, NewSms { received_ms: sent + 1_000, from, text, serial: "P1", sent_ms: sent, reference: r, ..Default::default() })
        };
        // Shown alike (line breaks made \n, spaces in a name joined, the text cut at
        // MAX_TEXT_CHARS), but not the same message.
        assert!(matches!(push(&mut book, "+15555550123", "A\r\nB", "hook:1"), Pushed::Stored(_)));
        assert!(matches!(push(&mut book, "+15555550123", "A\nB", "inbox:1"), Pushed::Stored(_)));
        assert!(matches!(push(&mut book, "BANK  X", "hello", "hook:2"), Pushed::Stored(_)));
        assert!(matches!(push(&mut book, "BANK X", "hello", "inbox:2"), Pushed::Stored(_)));
        let long_a = format!("{}A", "x".repeat(MAX_TEXT_CHARS));
        let long_b = format!("{}B", "x".repeat(MAX_TEXT_CHARS));
        assert!(matches!(push(&mut book, "+15555550123", &long_a, "hook:3"), Pushed::Stored(_)));
        assert!(matches!(push(&mut book, "+15555550123", &long_b, "inbox:3"), Pushed::Stored(_)));
        let shown: Vec<&str> = book.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!((shown[0], shown[1]), ("A\nB", "A\nB"), "shown cleaned up all the same");
        assert_eq!(book.messages()[4].text, book.messages()[5].text);
        // The very same message does match, the whole long text included.
        assert_eq!(push(&mut book, "+15555550123", &format!(" {long_a}\n"), "inbox:4"), Pushed::Replayed);
        assert_eq!(push(&mut book, "+1 555 555 0123", "A\r\nB", "inbox:5"), Pushed::Replayed);
        // Length in front of each part: a name and a text never run together.
        assert_ne!(message_key("BANK A", "B"), message_key("BANK", "A B"));
        assert_ne!(message_key("BANK\tA", "B"), message_key("BANK", "A\tB"));
        assert_eq!(message_key("+1 555-555-0123", " x "), message_key("+15555550123", "x"));
    }

    #[test]
    fn a_sender_is_its_whole_number() {
        assert_eq!(sender_id(" +886 912-345 678 "), "+886912345678");
        assert_eq!(sender_id("02 1234-5678"), "0212345678");
        assert_ne!(sender_id("+15555550123"), sender_id("5555550123"));
        assert_ne!(sender_id("+15555550123"), sender_id("+445555550123"));
        assert_eq!(sender_id("ExampleBank"), "ExampleBank");
        assert_ne!(sender_id("ExampleBank"), sender_id("examplebank"));
        assert_eq!(ref_source("hook:k-1"), Some("hook"));
        assert_eq!(ref_source("inbox:k-1@5"), Some("inbox"));
        assert_eq!(ref_source("k-19675"), None);
        assert_eq!(ref_source("other:k"), None);
    }

    #[test]
    fn sms_older_than_the_retention_are_removed() {
        let mut book = SmsBook::default();
        book.push(NOW - 20 * DAY_MS, KEEP, sms("+15555550123", "twenty days old"));
        book.push(NOW - 10 * DAY_MS, KEEP, sms("+15555550123", "ten days old"));
        book.push(NOW - 6 * DAY_MS, KEEP, sms("+15555550123", "six days old"));
        assert_eq!(book.len(), 3, "each was new enough when it came");
        assert!(book.prune(NOW, KEEP));
        assert_eq!(all(&book).iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["six days old", "ten days old"]);
        assert!(!book.prune(NOW, KEEP), "nothing more to drop");
        // A shorter retention drops more; a message exactly at the limit stays.
        assert!(!book.prune(NOW, 10));
        assert!(book.prune(NOW + 1, 10));
        assert_eq!(book.len(), 1);
        // A new message cleans up as well.
        book.push(NOW + 30 * DAY_MS, KEEP, sms("+15555550123", "much later"));
        assert_eq!(all(&book).iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["much later"]);
        // The received time counts, not the time of storing.
        let mut late = SmsBook::default();
        late.push(NOW, KEEP, NewSms { received_ms: NOW - 16 * DAY_MS, from: "+15555550123", text: "forwarded late", ..Default::default() });
        assert_eq!(late.len(), 0);

        // The store cleans up when it opens and when it lists.
        let dir = temp_dir("keep");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        store.push(NOW, KEEP, sms("+15555550123", "old"));
        store.push(NOW + 10 * DAY_MS, KEEP, sms("+15555550123", "newer"));
        assert_eq!(store.list(NOW + 14 * DAY_MS, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 2);
        assert_eq!(store.list(NOW + 16 * DAY_MS, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 1);
        assert_eq!(SmsStore::open(dir.clone(), NOW + 16 * DAY_MS, 365).list(NOW + 16 * DAY_MS, 365, "", None, PAGE_DEFAULT, &no_name).total, 1, "the file lost it too");
        drop(SmsStore::open(dir.clone(), NOW + 40 * DAY_MS, KEEP));
        assert_eq!(SmsStore::open(dir.clone(), NOW, 365).list(NOW, 365, "", None, PAGE_DEFAULT, &no_name).total, 0, "opening cleaned the file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sms_store_keeps_at_most_five_thousand() {
        let mut book = SmsBook::default();
        for i in 0..(MAX_MESSAGES as u64 + 5) {
            book.push(NOW + i, KEEP, sms("+15555550123", &format!("m{i}")));
        }
        assert_eq!(book.len(), MAX_MESSAGES);
        assert_eq!(book.messages().first().unwrap().text, "m5");
        assert_eq!(book.messages().last().unwrap().text, format!("m{}", MAX_MESSAGES + 4));
        assert_eq!(MAX_MESSAGES, 5000);
    }

    #[test]
    fn sms_text_is_cut_by_characters_and_keeps_line_breaks() {
        let samples = [
            "這是一則很長的簡訊內容，",
            "これは長いメッセージです。",
            "이것은 긴 문자 메시지입니다. ",
            "هذه رسالة نصية طويلة ",
            "นี่คือข้อความที่ยาวมาก ",
            "😀👍",
            "Это длинное сообщение. ",
        ];
        for sample in samples {
            let long = sample.repeat(MAX_TEXT_CHARS / sample.chars().count() + 2);
            let mut book = SmsBook::default();
            book.push(NOW, KEEP, sms(&long, &long));
            let m = &book.messages()[0];
            assert_eq!(m.text.chars().count(), MAX_TEXT_CHARS + 1, "{sample}");
            assert!(m.text.ends_with('…'));
            assert!(long.starts_with(m.text.trim_end_matches('…')), "{sample}");
            assert!(m.from.chars().count() <= MAX_LABEL_CHARS, "{sample}");
            assert!(long.starts_with(&m.from), "{sample}");
        }
        let mut book = SmsBook::default();
        // Exactly at the limit is left alone.
        let exact = "字".repeat(MAX_TEXT_CHARS);
        book.push(NOW, KEEP, sms("+15555550123", &exact));
        assert_eq!(book.messages()[0].text, exact);
        // Line breaks stay (as \n); the ends are trimmed.
        book.push(NOW, KEEP, sms("+15555550123", "\n  第一行\r\n二行目\n\n넷째 줄\rالسطر الأخير  \n"));
        assert_eq!(book.messages()[1].text, "第一行\n二行目\n\n넷째 줄\nالسطر الأخير");
        // Sender, receiving number, phone name and serial become one line.
        book.push(
            NOW,
            KEEP,
            NewSms { from: "  +1555 555\n0123 ", to: " +15555550100\t", serial: " TEST\nSERIAL ", device: "Pixel \n Test", text: "x", ..Default::default() },
        );
        let m = &book.messages()[2];
        assert_eq!((m.from.as_str(), m.to.as_str(), m.serial.as_str(), m.device.as_str()), ("+1555 555 0123", "+15555550100", "TEST SERIAL", "Pixel Test"));
        let wide = "機".repeat(MAX_LABEL_CHARS + 20);
        book.push(NOW, KEEP, NewSms { from: &wide, to: &wide, serial: &wide, device: &wide, text: "x", ..Default::default() });
        let m = &book.messages()[3];
        for label in [&m.from, &m.to, &m.serial, &m.device] {
            assert_eq!(label.chars().count(), MAX_LABEL_CHARS);
        }
    }

    #[test]
    fn sms_time_is_the_received_time_when_it_makes_sense() {
        let mut book = SmsBook::default();
        let at = |book: &mut SmsBook, received_ms: u64| {
            book.push(NOW, KEEP, NewSms { received_ms, from: "+15555550123", text: "x", ..Default::default() });
            book.messages().last().unwrap().at_ms
        };
        assert_eq!(at(&mut book, 0), NOW, "not given");
        assert_eq!(at(&mut book, NOW - 5_000), NOW - 5_000);
        assert_eq!(at(&mut book, NOW + 3_600_000), NOW + 3_600_000, "a phone clock an hour ahead");
        assert_eq!(at(&mut book, NOW + DAY_MS), NOW + DAY_MS);
        assert_eq!(at(&mut book, NOW + DAY_MS + 1), NOW, "too far ahead");
        assert_eq!(at(&mut book, u64::MAX), NOW);
    }

    #[test]
    fn sms_search_matches_sender_text_and_contact_name() {
        let mut book = SmsBook::default();
        let rows = [
            ("+15555550123", "Your code is 123456"),
            ("0912345678", "您的驗證碼是 654321"),
            ("+15555550125", "認証コードは 111222 です"),
            ("+15555550126", "인증번호는 333444 입니다"),
            ("+15555550127", "رمز التحقق هو 987666"),
            ("+15555550128", "รหัสยืนยันของคุณคือ 777888"),
            ("BANK", "Hello 😀 WORLD\nsecond line"),
        ];
        for (i, (from, text)) in rows.iter().enumerate() {
            book.push(NOW + i as u64, KEEP, sms(from, text));
        }
        let names = |from: &str| -> String {
            match from {
                "0912345678" => "王小明".into(),
                "+15555550123" => "Amy Lee".into(),
                _ => String::new(),
            }
        };
        let found = |q: &str| -> Vec<String> { book.page(q, None, PAGE_MAX, &names).messages.into_iter().map(|m| m.from).collect() };
        assert_eq!(found("").len(), rows.len());
        assert_eq!(found("   ").len(), rows.len());
        for (q, from) in [
            ("CODE", "+15555550123"),
            ("驗證碼", "0912345678"),
            ("認証コード", "+15555550125"),
            ("인증번호", "+15555550126"),
            ("التحقق", "+15555550127"),
            ("รหัสยืนยัน", "+15555550128"),
            ("😀", "BANK"),
            ("hello 😀 world second", "BANK"),
            ("bank", "BANK"),
            ("0912", "0912345678"),
            ("5550127", "+15555550127"),
            ("王小明", "0912345678"),
            ("amy", "+15555550123"),
            ("  Amy   LEE ", "+15555550123"),
        ] {
            assert_eq!(found(q), vec![from.to_string()], "q {q:?}");
        }
        assert_eq!(found("123456"), vec!["0912345678".to_string(), "+15555550123".to_string()], "a sender and a text");
        let none = book.page("nothing like this", None, PAGE_MAX, &names);
        assert!(none.messages.is_empty() && !none.has_more);
        assert_eq!(none.total, rows.len(), "the total does not follow the search");
    }

    #[test]
    fn sms_list_pages_newest_first_with_before_and_has_more() {
        let mut book = SmsBook::default();
        for i in 0..7u64 {
            book.push(NOW + i, KEEP, sms("+15555550123", if i % 2 == 0 { "even" } else { "odd" }));
        }
        let ids = |p: &Page| p.messages.iter().map(|m| m.id - NOW).collect::<Vec<_>>();
        let first = book.page("", None, 3, &no_name);
        assert_eq!((ids(&first), first.has_more, first.total), (vec![6, 5, 4], true, 7));
        let second = book.page("", first.messages.last().map(|m| m.id), 3, &no_name);
        assert_eq!((ids(&second), second.has_more), (vec![3, 2, 1], true));
        let third = book.page("", second.messages.last().map(|m| m.id), 3, &no_name);
        assert_eq!((ids(&third), third.has_more), (vec![0], false));
        let exact = book.page("", Some(NOW + 3), 3, &no_name);
        assert_eq!((ids(&exact), exact.has_more), (vec![2, 1, 0], false));
        // A search pages over its own matches.
        let even = book.page("even", None, 3, &no_name);
        assert_eq!((ids(&even), even.has_more), (vec![6, 4, 2], true));
        let even = book.page("even", Some(NOW + 2), 3, &no_name);
        assert_eq!((ids(&even), even.has_more), (vec![0], false));
        // The limit stays between 1 and PAGE_MAX.
        assert_eq!(book.page("", None, 0, &no_name).messages.len(), 1);
        assert_eq!(book.page("", None, 100_000, &no_name).messages.len(), 7);
        assert_eq!((PAGE_DEFAULT, PAGE_MAX), (50, 200));
    }

    #[test]
    fn sms_delete_and_clear() {
        let dir = temp_dir("delete");
        let store = SmsStore::open(dir.clone(), NOW, KEEP);
        let mut ids = Vec::new();
        for i in 0..3u64 {
            let Pushed::Stored(id) = store.push(NOW + i, KEEP, sms("+15555550123", &format!("m{i}"))) else { panic!() };
            ids.push(id);
        }
        assert!(store.delete(ids[1]));
        assert!(!store.delete(ids[1]), "already gone");
        assert!(!store.delete(42));
        let left = store.list(NOW + 5, KEEP, "", None, PAGE_DEFAULT, &no_name);
        assert_eq!(left.messages.iter().map(|m| m.id).collect::<Vec<_>>(), vec![ids[2], ids[0]]);
        assert_eq!(SmsStore::open(dir.clone(), NOW + 5, KEEP).list(NOW + 5, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 2);
        assert_eq!(store.clear(), 2);
        assert_eq!(store.clear(), 0);
        assert_eq!(store.list(NOW + 6, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 0);
        assert_eq!(SmsStore::open(dir.clone(), NOW + 6, KEEP).list(NOW + 6, KEEP, "", None, PAGE_DEFAULT, &no_name).total, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn backup_msg(id: u64, dir: &str, status: &str, text: &str) -> SmsMessage {
        SmsMessage {
            id,
            at_ms: NOW - 1000 + id % 1000,
            from: "+15555550123".into(),
            to: "0912000111".into(),
            text: text.into(),
            serial: String::new(),
            device: String::new(),
            reference: String::new(),
            dir: dir.into(),
            sub_id: None,
            status: status.into(),
            error: String::new(),
            unread: false,
            sent_ms: 0,
            copy_ref: String::new(),
            match_key: String::new(),
        }
    }

    #[test]
    fn merged_backup_messages_are_cleaned_like_pushed_ones() {
        let mut book = SmsBook::default();
        let long = "字".repeat(MAX_TEXT_CHARS + 500);
        let mut odd = backup_msg(1, DIR_IN, "", &format!("\r\n  {long}  "));
        odd.from = format!("+1 555\n555 0123{}", "9".repeat(200));
        odd.device = "Pixel\tTest\r\nTwo".into();
        odd.reference = format!("  {}", "r".repeat(500));
        odd.error = "e".repeat(300);
        odd.at_ms = u64::MAX;
        let mut huge_id = backup_msg(u64::MAX, DIR_IN, "", "id from the future");
        huge_id.unread = true;
        let mut out_unread = backup_msg(3, DIR_OUT, STATUS_SENT, "sent");
        out_unread.unread = true;
        let incoming = vec![
            odd,
            huge_id,
            out_unread,
            backup_msg(4, DIR_OUT, STATUS_SENDING, "was sending"),
            backup_msg(5, "sideways", "", "unknown direction"),
            backup_msg(6, DIR_IN, STATUS_SENT, "a received one with a send state"),
            backup_msg(7, DIR_OUT, "delivered?", "unknown state"),
            backup_msg(8, DIR_OUT, "", "sent one without a state"),
        ];
        assert_eq!(book.merge(NOW, incoming), 4);
        let got = book.messages();
        let first = got.iter().find(|m| m.id == 1).unwrap();
        assert_eq!(first.text.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(first.text.starts_with('字') && first.text.ends_with('…'));
        assert_eq!(first.from.chars().count(), MAX_LABEL_CHARS);
        assert!(first.from.starts_with("+1 555 555 0123"));
        assert_eq!(first.device, "Pixel Test Two");
        assert_eq!(first.reference.chars().count(), MAX_REF_CHARS);
        assert_eq!(first.error.chars().count(), MAX_LABEL_CHARS);
        assert_eq!(first.at_ms, NOW + DAY_MS, "no later than a day from now");
        assert!(got.iter().all(|m| m.id <= NOW + DAY_MS), "an id from the future is replaced");
        assert!(got.iter().any(|m| m.text == "id from the future" && m.unread));
        assert!(!got.iter().find(|m| m.text == "sent").unwrap().unread, "a sent one is never unread");
        assert_eq!(got.iter().find(|m| m.text == "was sending").unwrap().status, STATUS_TIMEOUT);
        assert!(got.iter().all(|m| !m.text.contains("unknown") && !m.text.contains("without") && !m.text.contains("send state")));
        // The same backup again adds nothing: cleaned copies match what is here.
        let again = vec![backup_msg(1, DIR_IN, "", &format!("\r\n  {long}  "))];
        let mut same = again[0].clone();
        same.from = format!("+1 555\n555 0123{}", "9".repeat(200));
        same.at_ms = u64::MAX;
        assert_eq!(book.merge(NOW, vec![same]), 0);
    }

    #[test]
    fn a_backup_never_pushes_out_the_messages_here() {
        let mut book = SmsBook::default();
        for i in 0..10u64 {
            book.merge(NOW, vec![backup_msg(NOW - 50_000 + i, DIR_IN, "", &format!("HERE {i}"))]);
        }
        assert_eq!(book.len(), 10);
        // A full backup of messages that would sort after every one here: later ids, later times.
        let flood: Vec<SmsMessage> = (0..MAX_MESSAGES as u64 + 300)
            .map(|i| {
                let mut m = backup_msg(NOW - 2_000 + i, DIR_IN, "", &format!("OTHER {i}"));
                m.at_ms = NOW - 1_000 + i;
                m
            })
            .collect();
        assert_eq!(book.merge(NOW, flood), MAX_MESSAGES - 10);
        assert_eq!(book.len(), MAX_MESSAGES);
        let here: Vec<&str> = book.messages().iter().map(|m| m.text.as_str()).filter(|t| t.starts_with("HERE")).collect();
        assert_eq!(here.len(), 10, "every message here stays");
        assert!(book.messages().iter().all(|m| m.id <= NOW + MAX_MESSAGES as u64), "no id from the future");
        let ids: std::collections::HashSet<u64> = book.messages().iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), book.len(), "ids stay one per message");
        // Only the first MAX_MESSAGES of a list are read; of those, the latest received are kept.
        let has = |t: String| book.messages().iter().any(|m| m.text == t);
        assert!(has(format!("OTHER {}", MAX_MESSAGES - 1)));
        assert!(!has("OTHER 0".into()) && !has(format!("OTHER {MAX_MESSAGES}")));
        // A pushed message still goes after all of them.
        let Pushed::Stored(id) = book.push(NOW + 1, 365, sms("+15555550123", "NEW")) else { panic!() };
        assert!(book.messages().iter().all(|m| m.id <= id));
    }

    #[test]
    fn a_backup_file_gives_at_most_the_kept_number_of_messages() {
        let one = |i: usize| format!(r#"{{"id": {i}, "at_ms": {i}, "from": "+15555550123", "text": "m{i}"}}"#);
        let body = format!(r#"{{"messages": [{}]}}"#, (0..MAX_MESSAGES + 50).map(one).collect::<Vec<_>>().join(","));
        let list = messages_from_json(body.as_bytes()).unwrap();
        assert_eq!(list.len(), MAX_MESSAGES);
        assert_eq!((list[0].text.as_str(), list[MAX_MESSAGES - 1].text.as_str()), ("m0", format!("m{}", MAX_MESSAGES - 1).as_str()));
        assert!(messages_from_json(br#"{"messages": [{"id": 1}]}"#).is_err(), "a message without at_ms is still refused");
        assert_eq!(messages_from_json(br#"{}"#).unwrap().len(), 0);
    }

    #[test]
    fn merged_backup_messages_keep_every_script_whole() {
        let texts = [
            "您好，包裹明天送到。",
            "荷物は明日届きます。",
            "택배가 내일 도착합니다.",
            "Your parcel arrives tomorrow.",
            "Ваша посылка придёт завтра.",
            "طردك يصل غدًا.",
            "החבילה שלך תגיע מחר.",
            "आपका पार्सल कल पहुँचेगा।",
            "พัสดุของคุณจะมาถึงพรุ่งนี้",
            "Το δέμα σας φτάνει αύριο. 📦",
        ];
        let mut book = SmsBook::default();
        let incoming: Vec<SmsMessage> = texts.iter().enumerate().map(|(i, t)| backup_msg(i as u64 + 1, DIR_IN, "", &format!(" {t}\r\n"))).collect();
        assert_eq!(book.merge(NOW, incoming), texts.len());
        let got: Vec<&str> = book.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(got, texts);
        // A sent text of 500 letters (each an emoji sequence) comes back whole.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".repeat(SEND_MAX_LETTERS);
        assert!(family.chars().count() > MAX_TEXT_CHARS);
        let mut sent = SmsBook::default();
        sent.merge(NOW, vec![backup_msg(1, DIR_OUT, STATUS_SENT, &family)]);
        assert_eq!(sent.messages()[0].text, family);
        // Cut to the limit, never inside a grapheme: a letter keeps its vowel signs and marks.
        use unicode_segmentation::UnicodeSegmentation;
        for word in ["नमस्ते ", "สวัสดี", "مَرْحَبًا ", "Привет ", "👨‍👩‍👧", "e\u{301}"] {
            let source = word.repeat(MAX_TEXT_CHARS);
            let mut b = SmsBook::default();
            b.merge(NOW, vec![backup_msg(1, DIR_IN, "", &source)]);
            let text = &b.messages()[0].text;
            let kept = text.strip_suffix('…').expect("cut");
            assert!(kept.chars().count() <= MAX_TEXT_CHARS && kept.chars().count() + 8 > MAX_TEXT_CHARS, "{word}");
            let whole: String = source.graphemes(true).take(kept.graphemes(true).count()).collect();
            assert_eq!(whole, kept, "{word}");
        }
    }
}
