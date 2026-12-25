// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What goes on in a call, pushed to the phone's app as it happens (the
//! built-in Bageo only): the ring, the words of both sides, what the AI makes
//! of the call, when it speaks, and the end. One JSON text message
//! (`"type":"live_event"`) each, on the phone's idle control connection
//! ([`ControlRegistry::send_control_json_to`]); the app keeps one state from
//! them for every screen (the call screen, the notification, the floating
//! window, the web page).
//!
//! The other way: what the owner types to tell the AI ("Tell the AI",
//! `owner_note`) waits here, per phone, until a pause in the call
//! ([`next_note`], [`note_sent`]), an errand's call too; one on voicemail
//! drops them ([`drop_notes`]).
//!
//! Every function called from a call is quick and never waits: it changes the
//! state under a short lock and wakes the one task that sends ([`bind`]). That
//! task merges the words of one line (one event per line at most every 250 ms)
//! and keeps to six events a second per call. On a computer (not the phone's
//! built-in Bageo) nothing is kept and nothing is sent: the control connection
//! may cross a network, and what is said on a call does not leave the phone.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, Notify};
use tracing::{info, warn};
use unicode_segmentation::UnicodeSegmentation;

use crate::callback::ControlRegistry;
use crate::calls::{CallRecord, CallStore, ScamJudgement};
use crate::locale::Lang;

/// The events' format (`v`). The app ignores an event of a format it does not know.
pub const FORMAT: u64 = 1;
/// Lines a snapshot carries at most (the last ones).
const KEPT_LINES: usize = 40;
/// One line's words go out at most this often while it grows.
const LINE_EVERY: Duration = Duration::from_millis(250);
/// Events of one call in any second, at most.
const PER_SECOND: usize = 6;
/// The largest event, serialized.
const MAX_EVENT_BYTES: usize = 4096;
/// A line's text: user-perceived characters, and bytes (scripts with
/// combining marks take many bytes a character).
const LINE_MAX_CHARS: usize = 600;
const LINE_MAX_BYTES: usize = 2400;
/// The last call's summary on the ring screen.
const LAST_MAX_CHARS: usize = 120;
const LAST_MAX_BYTES: usize = 600;
/// What the owner tells the AI.
const NOTE_MAX_CHARS: usize = 200;
const NOTE_MAX_BYTES: usize = 1200;
/// Notes of one call waiting for a pause, at most.
const NOTES_QUEUED: usize = 5;
/// Notes the owner may send in a minute.
const NOTES_PER_MINUTE: usize = 3;
/// A note not passed on by then is dropped.
const NOTE_WAIT: Duration = Duration::from_secs(90);
/// A line with no new words for this long is over.
const LINE_QUIET: Duration = Duration::from_secs(3);
/// The AI counts as still speaking this long after its audio would end.
const SPEAK_TAIL: Duration = Duration::from_millis(300);
/// The ring waits this long for the last call with the number, then goes without it.
const LAST_CALL_WAIT: Duration = Duration::from_millis(120);
/// The notes of a call wait this long for its record.
const RECORD_NOTES_KEPT: Duration = Duration::from_secs(30 * 60);
/// A note's id, from the app.
const NID_MAX: usize = 64;
/// Calls over and gone whose numbering is kept, for a late note.
const GONE_KEPT: usize = 16;
/// The last call with a ringing number is looked up at most this long.
const LAST_CALL_GIVE_UP: Duration = Duration::from_secs(2);
/// Calls with the ringing number's last digits looked at, the newest first.
const LAST_CALL_ROWS: usize = 200;

/// Labels of the ring screen ([`crate::locale::Words::live_labels`]).
const RING_UI: &[&str] = &[
    "btn_reject",
    "btn_ai",
    "btn_me",
    "ring_unknown",
    "kind_mobile",
    "kind_landline",
    "kind_toll_free",
    "kind_premium",
    "kind_hidden",
    "last_none",
    "locked_hint",
];
/// Labels of the call screen.
const OPEN_UI: &[&str] = &[
    "who_caller",
    "who_ai",
    "who_owner_note",
    "who_carrier",
    "btn_hangup",
    "btn_minimize",
    "btn_take_over",
    "btn_send",
    "btn_collapse",
    "translate",
    "note_hint",
    "ai_listening",
    "ai_speaking",
    "locked_hint",
    "note_send_failed",
    "note_dropped_other",
];

/// Why a ring ended before the AI answered, as the app may say it.
const RING_CANCEL_REASONS: &[&str] = &["caller_hangup", "rejected", "owner_answered", "error"];

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// `s` cut to at most `max_chars` user-perceived characters and `max_bytes`
/// bytes, never inside one (a base letter keeps its combining marks, an emoji
/// sequence stays whole).
pub(crate) fn clip(s: &str, max_chars: usize, max_bytes: usize) -> &str {
    let mut end = 0;
    for (n, (i, g)) in s.grapheme_indices(true).enumerate() {
        if n >= max_chars || i + g.len() > max_bytes {
            break;
        }
        end = i + g.len();
    }
    &s[..end]
}

fn too_long(s: &str) -> bool {
    s.len() > LINE_MAX_BYTES || s.graphemes(true).nth(LINE_MAX_CHARS).is_some()
}

/// What the owner typed, as it may go to the AI and back to the screens: one
/// line, no control characters, no direction embeddings, overrides or
/// isolates (U+202A–202E, U+2066–2069), at most 200 characters. The plain
/// direction marks (LRM, RLM, ALM) stay: they only place a digit or a
/// punctuation mark in mixed right-to-left text, as the app keeps them too.
pub(crate) fn clean_note(text: &str) -> String {
    let one: String = text
        .chars()
        .map(|c| if matches!(c, '\n' | '\r' | '\t' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}') { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let squeezed = one.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    clip(squeezed.trim(), NOTE_MAX_CHARS, NOTE_MAX_BYTES).trim().to_string()
}

/// The words of one speaker's run of transcript pieces, as the record will
/// read them ([`crate::gemini_live::merge_dialogue_fragments`]).
fn render(ai: bool, frags: &[String]) -> String {
    let label = if ai { "接聽" } else { "對方" };
    let raw = frags.iter().map(|f| format!("{label}：{f}")).collect::<Vec<_>>().join("\n");
    let merged = crate::locale::fix_names(&crate::gemini_live::merge_dialogue_fragments(raw.trim()));
    let mut out = String::new();
    for line in merged.lines() {
        let t = line.split_once('：').map_or(line, |(_, t)| t).trim();
        if t.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(t);
        } else {
            crate::gemini_live::join_fragment(&mut out, &format!(" {t}"));
        }
    }
    out.trim().to_string()
}

fn dir(lang: Lang) -> &'static str {
    if lang.rtl() {
        "rtl"
    } else {
        "ltr"
    }
}

/// The live screens' words of `lang`, by key without the `n_live_` prefix.
fn labels_of(lang: Lang) -> Vec<(&'static str, String)> {
    let w = crate::locale::words(lang);
    w.live_labels().into_iter().map(|(k, v)| (k, v.to_string())).collect()
}

fn label(lang: Lang, key: &str) -> String {
    labels_of(lang).into_iter().find(|(k, _)| *k == key).map(|(_, v)| v).unwrap_or_default()
}

fn ui_subset(lang: Lang, keys: &[&str]) -> Value {
    let all = labels_of(lang);
    Value::Object(
        all.into_iter()
            .filter(|(k, _)| keys.contains(k))
            .map(|(k, v)| (k.to_string(), Value::String(v)))
            .collect(),
    )
}

/// `{"type":"ui_labels",…}`: every word of the live screens in the owner's
/// language, for what the app shows outside a call (channel names, settings).
pub(crate) fn ui_labels(lang: Lang) -> Value {
    let labels: Map<String, Value> = labels_of(lang).into_iter().map(|(k, v)| (k.to_string(), Value::String(v))).collect();
    json!({"type": "ui_labels", "v": FORMAT, "lang": lang.code(), "dir": dir(lang), "labels": labels})
}

// ---------------------------------------------------------------------------
// What a call is
// ---------------------------------------------------------------------------

/// The caller's country, from the number and the SIM that took the call ("" when not known).
fn region_of(number: &str, sim: Option<&str>) -> String {
    crate::phone_region::normalize(number, sim).map(|n| n.country.to_string()).unwrap_or_default()
}

fn caller_of(number: &str, sim: Option<&str>) -> Value {
    let region = region_of(number, sim);
    let name = crate::contacts::lookup(number, sim).map(|c| c.name).unwrap_or_default();
    let kind = crate::phone_region::number_kind(number, Some(region.as_str()).filter(|r| !r.is_empty()).or(sim));
    json!({"number": number.trim(), "name": name, "region": region, "kind": kind})
}

/// The last call with `number` that is over, for the ring screen: when,
/// its summary (120 characters at most) and what it was judged
/// (`scam` / `sales` / `normal`). None: no such call, or a hidden number.
pub(crate) fn last_call(records: &[CallRecord], number: &str, sim: Option<&str>) -> Option<Value> {
    if crate::is_unknown_or_hidden_caller(number) {
        return None;
    }
    let r = records
        .iter()
        .filter(|r| r.ended_at.is_some())
        .filter(|r| crate::contacts::same_number(&r.caller_id, number, sim.or(r.sim_country.as_deref())))
        .max_by(|a, b| a.started_at.cmp(&b.started_at))?;
    let text = r
        .summary
        .as_deref()
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let judged = r
        .scam
        .as_ref()
        .filter(|j| j.stands() && matches!(j.kind.as_str(), "scam" | "sales"))
        .map(|j| j.kind.as_str());
    let flag = match r.scam_feedback.as_deref().and_then(crate::calls::parse_scam_verdict) {
        Some("safe") => "normal",
        Some(k) => k,
        None => judged.unwrap_or("normal"),
    };
    Some(json!({"at": r.started_at, "text": clip(&text, LAST_MAX_CHARS, LAST_MAX_BYTES), "flag": flag}))
}

/// `incoming`, `callback` or `errand`: a call the phone dialed for the AI is
/// an errand when the errand placed it.
pub fn mode_of(outbound: bool, serial: &str, number: &str) -> &'static str {
    if !outbound {
        "incoming"
    } else if crate::appointments::outgoing_call_on(serial, number).is_some_and(|c| c.errand) {
        "errand"
    } else {
        "callback"
    }
}

/// Why a call that the AI answered ended, for `end`: from who ended it
/// ([`crate::ended_by`]) and whether the owner took it over.
pub fn end_reason(ended_by: Option<&str>, events: &[String]) -> &'static str {
    let took_over = events.iter().any(|e| e == "owner_takeover");
    match ended_by {
        Some(crate::ended_by::REMOTE) => "caller_hangup",
        Some(crate::ended_by::BAGEO) => "ai_hangup",
        Some(crate::ended_by::OWNER) if took_over => "owner_takeover",
        Some(crate::ended_by::OWNER) => "owner_hangup",
        _ if took_over => "owner_takeover",
        _ => "error",
    }
}

/// A new call key (`lc_<ms>`), never the same twice.
fn new_call_key() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut prev = LAST.load(Ordering::Relaxed);
    loop {
        let next = now.max(prev + 1);
        match LAST.compare_exchange(prev, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return format!("lc_{next}"),
            Err(p) => prev = p,
        }
    }
}

// ---------------------------------------------------------------------------
// One call
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Caller,
    Ai,
    Carrier,
    Owner,
}

impl Who {
    fn as_str(self) -> &'static str {
        match self {
            Who::Caller => "caller",
            Who::Ai => "ai",
            Who::Carrier => "carrier",
            Who::Owner => "owner",
        }
    }
}

/// One run of one speaker's words: one `line` id.
struct Segment {
    id: String,
    who: Who,
    /// The transcript pieces (the owner's line: its text).
    frags: Vec<String>,
    /// How many of the pieces read as the carrier's recorded warning.
    carrier_frags: usize,
    text: String,
    done: bool,
    /// Changed since its last event.
    dirty: bool,
    last_sent: Option<Instant>,
    touched: Instant,
    nid: Option<String>,
}

impl Segment {
    fn new(id: String, who: Who, frag: &str, now: Instant) -> Self {
        Segment {
            id,
            who,
            frags: vec![frag.to_string()],
            carrier_frags: 0,
            text: String::new(),
            done: false,
            dirty: true,
            last_sent: None,
            touched: now,
            nid: None,
        }
    }

    fn line(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("who".into(), json!(self.who.as_str()));
        m.insert("text".into(), json!(self.text));
        m.insert("final".into(), json!(self.done));
        if let Some(nid) = &self.nid {
            m.insert("nid".into(), json!(nid));
        }
        m
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ringing,
    Open,
    TookOver,
    Ended,
}

struct QueuedNote {
    nid: String,
    text: String,
    at: Instant,
    /// Where it is in [`Feed::kept`].
    kept: usize,
}

/// What the owner told the AI on a call, kept with the call's record: the
/// owner's own words, never something the caller heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerNote {
    /// When the owner sent it (RFC 3339).
    pub at: String,
    pub text: String,
    /// It reached the AI.
    pub passed_on: bool,
}

struct Feed {
    call: String,
    phase: Phase,
    record_id: String,
    /// The ring event, once made; sent at `ring_due` without the last call
    /// when that has not come by then.
    ring: Option<Map<String, Value>>,
    ring_due: Option<Instant>,
    ring_sent: bool,
    open: Option<Map<String, Value>>,
    segs: VecDeque<Segment>,
    lines_made: u32,
    notes_made: u32,
    open_caller: Option<String>,
    open_ai: Option<String>,
    verdict: Option<Map<String, Value>>,
    /// The last look at what the call is about, for when a scam verdict is released.
    last_scenario: Option<Map<String, Value>>,
    speaking: bool,
    speak_until: Option<Instant>,
    outbox: VecDeque<Map<String, Value>>,
    sent: VecDeque<Instant>,
    seq: u64,
    notes: VecDeque<QueuedNote>,
    note_times: VecDeque<Instant>,
    kept: Vec<OwnerNote>,
}

impl Feed {
    fn new(call: String, phase: Phase) -> Self {
        Feed {
            call,
            phase,
            record_id: String::new(),
            ring: None,
            ring_due: None,
            ring_sent: false,
            open: None,
            segs: VecDeque::new(),
            lines_made: 0,
            notes_made: 0,
            open_caller: None,
            open_ai: None,
            verdict: None,
            last_scenario: None,
            speaking: false,
            speak_until: None,
            outbox: VecDeque::new(),
            sent: VecDeque::new(),
            seq: 0,
            notes: VecDeque::new(),
            note_times: VecDeque::new(),
            kept: Vec::new(),
        }
    }

    fn live(&self) -> bool {
        self.phase != Phase::Ended
    }

    fn event(&self, t: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("type".into(), json!("live_event"));
        m.insert("v".into(), json!(FORMAT));
        m.insert("call".into(), json!(self.call));
        m.insert("t".into(), json!(t));
        m
    }

    fn push(&mut self, t: &str, body: Map<String, Value>) {
        let mut e = self.event(t);
        e.extend(body);
        self.outbox.push_back(e);
    }

    /// The ring goes now (without the last call when that is still looked up).
    fn send_ring(&mut self) {
        if self.ring_sent {
            return;
        }
        if let Some(body) = self.ring.clone() {
            self.ring_sent = true;
            self.ring_due = None;
            self.push("ring", body);
        }
    }

    /// A line event for segment `i`, in place of one still waiting for it.
    fn queue_line(&mut self, i: usize, now: Instant) {
        let seg = &mut self.segs[i];
        seg.dirty = false;
        seg.last_sent = Some(now);
        let id = seg.id.clone();
        let mut e = self.event("line");
        e.extend(self.segs[i].line());
        let waiting = self
            .outbox
            .iter_mut()
            .find(|o| o.get("t").and_then(Value::as_str) == Some("line") && o.get("id").and_then(Value::as_str) == Some(id.as_str()));
        match waiting {
            Some(o) => *o = e,
            None => self.outbox.push_back(e),
        }
    }

    fn close_open_lines(&mut self, now: Instant) {
        let open: Vec<String> = [self.open_caller.take(), self.open_ai.take()].into_iter().flatten().collect();
        for s in self.segs.iter_mut().filter(|s| open.contains(&s.id) && !s.done) {
            s.done = true;
            s.dirty = true;
            s.touched = now;
        }
    }

    fn new_line_id(&mut self) -> String {
        self.lines_made += 1;
        format!("l{}", self.lines_made)
    }

    fn add_piece(&mut self, ai: bool, text: &str, now: Instant) {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.trim().is_empty() {
            return;
        }
        let open = if ai { self.open_ai.clone() } else { self.open_caller.clone() };
        if let Some(seg) = open.and_then(|id| self.segs.iter_mut().find(|s| s.id == id && !s.done)) {
            seg.frags.push(text.to_string());
            seg.dirty = true;
            seg.touched = now;
            return;
        }
        let id = self.new_line_id();
        self.segs.push_back(Segment::new(id.clone(), if ai { Who::Ai } else { Who::Caller }, text, now));
        if ai {
            self.open_ai = Some(id);
        } else {
            self.open_caller = Some(id);
        }
        self.trim_segments();
    }

    fn trim_segments(&mut self) {
        while self.segs.len() > KEPT_LINES {
            if let Some(old) = self.segs.pop_front() {
                if self.open_ai.as_deref() == Some(old.id.as_str()) {
                    self.open_ai = None;
                }
                if self.open_caller.as_deref() == Some(old.id.as_str()) {
                    self.open_caller = None;
                }
            }
        }
    }

    /// Segment `i`'s text from its pieces; a run that grew past one line's
    /// length, or a caller who spoke after the carrier's warning, goes on in
    /// a new segment right after it.
    fn render_segment(&mut self, i: usize, now: Instant) {
        if self.segs[i].who == Who::Owner {
            return;
        }
        let ai = self.segs[i].who == Who::Ai;
        let text = render(ai, &self.segs[i].frags);
        if !ai {
            let seg = &mut self.segs[i];
            if crate::gemini_live::looks_like_carrier_intl_prompt(&text) {
                seg.who = Who::Carrier;
                seg.carrier_frags = seg.frags.len();
            } else if seg.who == Who::Carrier && seg.carrier_frags > 0 && seg.carrier_frags < seg.frags.len() {
                let rest = seg.frags.split_off(seg.carrier_frags);
                seg.text = clip(&render(false, &seg.frags), LINE_MAX_CHARS, LINE_MAX_BYTES).to_string();
                seg.done = true;
                self.split_after(i, rest, now);
                return;
            } else {
                seg.who = Who::Caller;
            }
        }
        if too_long(&text) && self.segs[i].frags.len() > 1 {
            let seg = &mut self.segs[i];
            let last = seg.frags.split_off(seg.frags.len() - 1);
            seg.text = clip(&render(ai, &seg.frags), LINE_MAX_CHARS, LINE_MAX_BYTES).to_string();
            seg.done = true;
            self.split_after(i, last, now);
            return;
        }
        self.segs[i].text = clip(&text, LINE_MAX_CHARS, LINE_MAX_BYTES).to_string();
    }

    fn split_after(&mut self, i: usize, frags: Vec<String>, now: Instant) {
        let who = if self.segs[i].who == Who::Ai { Who::Ai } else { Who::Caller };
        let old = self.segs[i].id.clone();
        let id = self.new_line_id();
        let mut seg = Segment::new(id.clone(), who, "", now);
        seg.frags = frags;
        let still_open = self.open_ai.as_deref() == Some(old.as_str()) || self.open_caller.as_deref() == Some(old.as_str());
        if still_open {
            if who == Who::Ai {
                self.open_ai = Some(id);
            } else {
                self.open_caller = Some(id);
            }
        } else {
            seg.done = true;
        }
        self.segs.insert(i + 1, seg);
    }

    /// Lines with new words go out (each at most every [`LINE_EVERY`], an
    /// ended one at once); `force`: all of them now. Returns when the next is due.
    fn flush_lines(&mut self, now: Instant, force: bool) -> Option<Instant> {
        if !matches!(self.phase, Phase::Open | Phase::TookOver | Phase::Ended) {
            return None;
        }
        let mut due: Option<Instant> = None;
        let mut i = 0;
        while i < self.segs.len() {
            if !self.segs[i].done && now.duration_since(self.segs[i].touched) >= LINE_QUIET {
                self.segs[i].done = true;
                self.segs[i].dirty = true;
            }
            if self.segs[i].dirty {
                self.render_segment(i, now);
                let seg = &self.segs[i];
                if seg.text.is_empty() {
                    // Nothing to show yet (a placeholder, a stage direction).
                    if seg.done {
                        self.segs[i].dirty = false;
                    }
                } else {
                    let ready = force || seg.done || seg.last_sent.is_none_or(|t| now.duration_since(t) >= LINE_EVERY);
                    if ready {
                        self.queue_line(i, now);
                    } else if let Some(t) = seg.last_sent {
                        let at = t + LINE_EVERY;
                        due = Some(due.map_or(at, |d| d.min(at)));
                    }
                }
            }
            if !self.segs[i].done {
                let at = self.segs[i].touched + LINE_QUIET;
                due = Some(due.map_or(at, |d| d.min(at)));
            }
            i += 1;
        }
        self.trim_segments();
        due
    }

    fn ack(&mut self, nid: &str, status: &str, why: Option<&str>) {
        let mut m = Map::new();
        m.insert("nid".into(), json!(nid));
        m.insert("status".into(), json!(status));
        m.insert("why".into(), why.map_or(Value::Null, |w| json!(w)));
        self.push("owner_note_ack", m);
    }

    /// The notes still waiting are dropped (`why`).
    fn drop_notes(&mut self, why: &str) {
        while let Some(n) = self.notes.pop_front() {
            self.ack(&n.nid, "dropped", Some(why));
        }
    }

    fn expire_notes(&mut self, now: Instant) -> Option<Instant> {
        while self.notes.front().is_some_and(|n| now.duration_since(n.at) >= NOTE_WAIT) {
            if let Some(n) = self.notes.pop_front() {
                self.ack(&n.nid, "dropped", Some("expired"));
            }
        }
        self.notes.front().map(|n| n.at + NOTE_WAIT)
    }

    fn snapshot(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("open".into(), self.open.clone().map_or(Value::Null, Value::Object));
        m.insert("verdict".into(), self.verdict.clone().map_or(Value::Null, Value::Object));
        m.insert("speaking".into(), json!(self.speaking));
        m.insert("lines".into(), json!([]));
        let base = {
            let mut e = self.event("snapshot");
            e.extend(m.clone());
            e.insert("seq".into(), json!(u64::MAX));
            serde_json::to_string(&e).map_or(0, |s| s.len())
        };
        // The newest lines that fit in one event.
        let mut room = MAX_EVENT_BYTES.saturating_sub(base);
        let mut lines: Vec<Value> = Vec::new();
        for seg in self.segs.iter().rev().filter(|s| !s.text.is_empty()) {
            let line = Value::Object(seg.line());
            let len = line.to_string().len() + 1;
            if len > room {
                break;
            }
            room -= len;
            lines.push(line);
        }
        lines.reverse();
        m.insert("lines".into(), Value::Array(lines));
        m
    }

    /// Events allowed now go out, numbered.
    fn drain(&mut self, now: Instant, out: &mut Vec<Value>) -> Option<Instant> {
        while self.sent.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1)) {
            self.sent.pop_front();
        }
        while !self.outbox.is_empty() && self.sent.len() < PER_SECOND {
            let Some(mut e) = self.outbox.pop_front() else { break };
            self.seq += 1;
            e.insert("seq".into(), json!(self.seq));
            let e = fit(e);
            self.sent.push_back(now);
            out.push(Value::Object(e));
        }
        if self.outbox.is_empty() {
            None
        } else {
            self.sent.front().map(|t| *t + Duration::from_secs(1))
        }
    }

    fn poll(&mut self, now: Instant, out: &mut Vec<Value>) -> Option<Instant> {
        let mut due: Option<Instant> = None;
        let mut sooner = |at: Option<Instant>| {
            if let Some(at) = at {
                due = Some(due.map_or(at, |d: Instant| d.min(at)));
            }
        };
        if self.phase == Phase::Ringing && !self.ring_sent {
            match self.ring_due {
                Some(at) if at <= now => self.send_ring(),
                at => sooner(at),
            }
        }
        sooner(self.flush_lines(now, false));
        if self.speaking && self.speak_until.is_some_and(|t| t + SPEAK_TAIL <= now) {
            self.speaking = false;
            self.speak_until = None;
            self.push("speak", speak_body(false));
        }
        if self.speaking {
            sooner(self.speak_until.map(|t| t + SPEAK_TAIL));
        }
        if self.phase == Phase::Open {
            sooner(self.expire_notes(now));
        }
        sooner(self.drain(now, out));
        due
    }
}

fn speak_body(on: bool) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("who".into(), json!("ai"));
    m.insert("on".into(), json!(on));
    m
}

/// An event over [`MAX_EVENT_BYTES`]: its text cut until it fits.
fn fit(mut e: Map<String, Value>) -> Map<String, Value> {
    for _ in 0..8 {
        let len = serde_json::to_string(&e).map_or(0, |s| s.len());
        if len <= MAX_EVENT_BYTES {
            break;
        }
        let Some(Value::String(t)) = e.get("text") else {
            warn!("live event over {MAX_EVENT_BYTES} bytes t={:?} bytes={len}", e.get("t"));
            break;
        };
        let keep = t.len().saturating_sub(len - MAX_EVENT_BYTES + 16);
        let cut = clip(t, usize::MAX, keep).to_string();
        e.insert("text".into(), Value::String(cut));
    }
    e
}

// ---------------------------------------------------------------------------
// Every phone's calls
// ---------------------------------------------------------------------------

/// Where a message goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Phone(String),
    All,
}

#[derive(Default)]
struct Inner {
    /// Per phone: its calls, the current one last (ended ones until all their events went).
    feeds: HashMap<String, Vec<Feed>>,
    /// The transcript a phone's AI session writes into.
    words: Vec<(Weak<Mutex<String>>, String)>,
    /// The owner's notes of calls over, by record id, until the record takes them.
    archive: HashMap<String, (Instant, Vec<OwnerNote>)>,
    /// The phone's AI session that passes notes on at once (an errand).
    sessions: HashMap<String, mpsc::UnboundedSender<()>>,
    /// Messages that are no call's event (`ui_labels`, `local_notice`).
    direct: VecDeque<(Target, Value)>,
    /// The language of the `ui_labels` each phone got last.
    labels_sent: HashMap<String, String>,
    /// Calls over and gone (phone, call key, last `seq`), the newest last:
    /// a late note for one is still answered, in the call's own numbering.
    gone: VecDeque<(String, String, u64)>,
}

impl Inner {
    fn current(&mut self, serial: &str) -> Option<&mut Feed> {
        self.feeds.get_mut(serial)?.last_mut().filter(|f| f.live())
    }

    fn by_call(&mut self, serial: &str, call: &str) -> Option<&mut Feed> {
        self.feeds.get_mut(serial)?.iter_mut().rev().find(|f| f.call == call)
    }

    fn serial_of(&mut self, words: &Arc<Mutex<String>>) -> Option<String> {
        self.words.retain(|(w, _)| w.strong_count() > 0);
        let p = Arc::as_ptr(words);
        self.words.iter().find(|(w, _)| w.as_ptr() == p).map(|(_, s)| s.clone())
    }

    /// Note `nid` for call `call`, which is over and gone (or was never known
    /// here): `dropped` (`ended`), numbered after the call's last event.
    fn ack_gone(&mut self, serial: &str, call: &str, nid: &str) {
        let seq = match self.gone.iter_mut().rev().find(|(s, c, _)| s == serial && c == call) {
            Some((_, _, last)) => {
                *last += 1;
                *last
            }
            None => 1,
        };
        let mut e = Feed::new(call.to_string(), Phase::Ended).event("owner_note_ack");
        e.insert("seq".into(), json!(seq));
        e.insert("nid".into(), json!(nid));
        e.insert("status".into(), json!("dropped"));
        e.insert("why".into(), json!("ended"));
        self.direct.push_back((Target::Phone(serial.to_string()), Value::Object(e)));
    }

    fn wake_session(&mut self, serial: &str) {
        if let Some(tx) = self.sessions.get(serial) {
            if tx.send(()).is_err() {
                self.sessions.remove(serial);
            }
        }
    }

    /// The current call of `serial` (if any) ends: a ring is cancelled, an
    /// answered call ended (`reason`), before another one starts.
    fn close_current(&mut self, serial: &str, reason: &str, now: Instant) {
        let Some(f) = self.current(serial) else { return };
        match f.phase {
            Phase::Ringing => {
                f.send_ring();
                let mut m = Map::new();
                m.insert("reason".into(), json!(reason));
                f.push("ring_cancel", m);
            }
            Phase::Open | Phase::TookOver => {
                f.close_open_lines(now);
                f.flush_lines(now, true);
                f.drop_notes("ended");
                let mut m = Map::new();
                m.insert("record_id".into(), json!(f.record_id));
                m.insert("reason".into(), json!(reason));
                m.insert("duration_ms".into(), json!(0));
                f.push("end", m);
            }
            Phase::Ended => return,
        }
        f.phase = Phase::Ended;
    }
}

/// The live events of every phone (one in the program, [`hub`]; tests make their own).
pub(crate) struct Hub {
    inner: Mutex<Inner>,
    wake: Notify,
}

impl Hub {
    pub(crate) fn new() -> Self {
        Hub { inner: Mutex::new(Inner::default()), wake: Notify::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn kick(&self) {
        self.wake.notify_one();
    }

    /// The phone gets the live screens' words in `lang` (when it did not already).
    pub(crate) fn labels_for(&self, serial: &str, lang: Lang, force: bool) {
        let mut g = self.lock();
        if !force && g.labels_sent.get(serial).map(String::as_str) == Some(lang.code()) {
            return;
        }
        g.labels_sent.insert(serial.to_string(), lang.code().to_string());
        g.direct.push_back((Target::Phone(serial.to_string()), ui_labels(lang)));
        drop(g);
        self.kick();
    }

    /// A call rings for the AI on `serial`: a new call, whose `ring` (`body`)
    /// waits up to [`LAST_CALL_WAIT`] for [`Self::ring_last`]. Returns its key.
    pub(crate) fn ring(&self, serial: &str, body: Map<String, Value>, now: Instant) -> String {
        let mut g = self.lock();
        g.close_current(serial, "error", now);
        let mut f = Feed::new(new_call_key(), Phase::Ringing);
        f.ring = Some(body);
        f.ring_due = Some(now + LAST_CALL_WAIT);
        let call = f.call.clone();
        g.feeds.entry(serial.to_string()).or_default().push(f);
        drop(g);
        self.kick();
        call
    }

    /// The last call with the ringing number (None: there is none): in the
    /// ring when it has not gone yet, else in a `ring_update`.
    pub(crate) fn ring_last(&self, serial: &str, call: &str, last: Option<Value>, _now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.by_call(serial, call) else { return };
        if f.ring_sent {
            if let (Some(last), true) = (last.clone(), f.live()) {
                if let Some(r) = f.ring.as_mut() {
                    r.insert("last".into(), last.clone());
                }
                let mut m = Map::new();
                m.insert("last".into(), last);
                f.push("ring_update", m);
            }
        } else {
            if let Some(r) = f.ring.as_mut() {
                r.insert("last".into(), last.unwrap_or(Value::Null));
            }
            if f.phase == Phase::Ringing {
                f.send_ring();
            }
        }
        drop(g);
        self.kick();
    }

    /// The call stopped ringing before the AI answered.
    pub(crate) fn ring_cancel(&self, serial: &str, reason: &str, now: Instant) {
        let mut g = self.lock();
        if g.current(serial).is_some_and(|f| f.phase == Phase::Ringing) {
            g.close_current(serial, reason, now);
        }
        drop(g);
        self.kick();
    }

    /// The AI answered (`body`: the `open` event's fields): the ringing call,
    /// or a new one (a call the phone dialed).
    pub(crate) fn open(&self, serial: &str, record_id: &str, body: Map<String, Value>, now: Instant) {
        let mut g = self.lock();
        let ringing = g.current(serial).is_some_and(|f| f.phase == Phase::Ringing);
        let same = g.current(serial).is_some_and(|f| matches!(f.phase, Phase::Open | Phase::TookOver) && f.record_id == record_id);
        if same {
            return;
        }
        if !ringing {
            g.close_current(serial, "error", now);
            g.feeds.entry(serial.to_string()).or_default().push(Feed::new(new_call_key(), Phase::Open));
        }
        let Some(f) = g.current(serial) else { return };
        f.send_ring();
        f.phase = Phase::Open;
        f.record_id = record_id.to_string();
        f.open = Some(body.clone());
        f.push("open", body);
        drop(g);
        self.kick();
    }

    /// The transcript `words` is the one `serial`'s call writes into.
    pub(crate) fn bind_words(&self, serial: &str, words: &Arc<Mutex<String>>) {
        let mut g = self.lock();
        g.words.retain(|(w, s)| w.strong_count() > 0 && s != serial);
        g.words.push((Arc::downgrade(words), serial.to_string()));
    }

    /// A piece of transcript came in (the caller's, or the AI's).
    pub(crate) fn piece(&self, words: &Arc<Mutex<String>>, caller: bool, text: &str, now: Instant) {
        let mut g = self.lock();
        let Some(serial) = g.serial_of(words) else { return };
        let Some(f) = g.current(&serial) else { return };
        if !matches!(f.phase, Phase::Ringing | Phase::Open) {
            return;
        }
        f.add_piece(!caller, text, now);
        let open = f.phase == Phase::Open;
        drop(g);
        if open {
            self.kick();
        }
    }

    /// The AI's turn is over: its line and the caller's are done.
    pub(crate) fn turn_done(&self, serial: &str, now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        f.close_open_lines(now);
        drop(g);
        self.kick();
    }

    /// What the call looks like changed (`body`: the `verdict` fields). Sent
    /// only when it differs from the last one; a call judged a scam or sales
    /// call keeps that until it is released.
    pub(crate) fn verdict(&self, serial: &str, body: Map<String, Value>, _now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        let kind = body.get("kind").and_then(Value::as_str).unwrap_or("");
        let judged = f.verdict.as_ref().is_some_and(|v| {
            matches!(v.get("kind").and_then(Value::as_str), Some("scam" | "sales")) && v.get("released") != Some(&json!(true))
        });
        if kind == "scenario" {
            f.last_scenario = Some(body.clone());
        }
        if judged && kind == "scenario" && body.get("released") != Some(&json!(true)) {
            return;
        }
        if f.verdict.as_ref() == Some(&body) {
            return;
        }
        f.verdict = Some(body.clone());
        if matches!(f.phase, Phase::Open | Phase::TookOver) {
            f.push("verdict", body);
        }
        drop(g);
        self.kick();
    }

    /// A call judged a scam or sales call was found ordinary after all.
    pub(crate) fn released(&self, serial: &str, now: Instant) {
        let body = {
            let mut g = self.lock();
            let Some(f) = g.current(serial) else { return };
            let judged = f.verdict.as_ref().is_some_and(|v| matches!(v.get("kind").and_then(Value::as_str), Some("scam" | "sales")));
            if !judged {
                return;
            }
            // What the call looked like before, else nothing to say about it.
            let mut v = f.last_scenario.clone().unwrap_or_else(|| verdict_body("normal", "", "", "", String::new(), String::new()));
            v.insert("released".into(), json!(true));
            v
        };
        self.verdict(serial, body, now);
    }

    /// The AI's audio for `ms` went to the phone: it speaks until then.
    pub(crate) fn ai_audio(&self, serial: &str, ms: u64, now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        if f.phase != Phase::Open {
            return;
        }
        let from = f.speak_until.filter(|t| *t > now).unwrap_or(now);
        f.speak_until = Some(from + Duration::from_millis(ms));
        if f.speaking {
            return;
        }
        f.speaking = true;
        f.push("speak", speak_body(true));
        drop(g);
        self.kick();
    }

    /// The caller cut in and the AI's audio still queued was dropped: it stops
    /// speaking now, not when that audio would have ended.
    pub(crate) fn ai_cut(&self, serial: &str, _now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        f.speak_until = None;
        if !f.speaking {
            return;
        }
        f.speaking = false;
        f.push("speak", speak_body(false));
        drop(g);
        self.kick();
    }

    /// The owner took the call over from the AI.
    pub(crate) fn took_over(&self, serial: &str, now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        if f.phase != Phase::Open {
            return;
        }
        f.close_open_lines(now);
        f.flush_lines(now, true);
        f.drop_notes("not_live");
        if f.speaking {
            f.speaking = false;
            f.speak_until = None;
            f.push("speak", speak_body(false));
        }
        f.phase = Phase::TookOver;
        let mut m = Map::new();
        m.insert("state".into(), json!("owner_took_over"));
        f.push("state", m);
        drop(g);
        self.kick();
    }

    /// The call is over (`record_id`, `reason`, how long it lasted). A ring
    /// still going is cancelled instead.
    pub(crate) fn end(&self, serial: &str, record_id: &str, reason: &str, duration_ms: u64, now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        match f.phase {
            Phase::Ringing => {
                let why = if reason == "caller_hangup" { "caller_hangup" } else { "error" };
                g.close_current(serial, why, now);
            }
            Phase::Open | Phase::TookOver => {
                if !record_id.is_empty() {
                    f.record_id = record_id.to_string();
                }
                f.close_open_lines(now);
                f.flush_lines(now, true);
                f.drop_notes("ended");
                if f.speaking {
                    f.speaking = false;
                    f.speak_until = None;
                }
                let mut m = Map::new();
                m.insert("record_id".into(), json!(f.record_id));
                m.insert("reason".into(), json!(reason));
                m.insert("duration_ms".into(), json!(duration_ms));
                f.push("end", m);
                f.phase = Phase::Ended;
            }
            Phase::Ended => {}
        }
        drop(g);
        self.kick();
    }

    /// The phone's control connection is (back) up: where its call stands now.
    pub(crate) fn connected(&self, serial: &str, now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        match f.phase {
            Phase::Ringing if f.ring_sent => {
                if let Some(body) = f.ring.clone() {
                    f.push("ring", body);
                }
            }
            Phase::Open | Phase::TookOver => {
                f.flush_lines(now, true);
                f.outbox.retain(|e| !matches!(e.get("t").and_then(Value::as_str), Some("line" | "speak" | "verdict" | "snapshot")));
                let mut e = f.event("snapshot");
                e.extend(f.snapshot());
                f.outbox.push_front(e);
            }
            _ => {}
        }
        drop(g);
        self.kick();
    }

    /// The owner told the AI something (`owner_note` from the app): queued
    /// for the next pause, or dropped with the reason. The app hears back at
    /// once, and the note shows as the owner's line.
    pub(crate) fn owner_note(&self, serial: &str, msg: &Value, now: Instant) {
        if msg.get("v").and_then(Value::as_u64) != Some(FORMAT) {
            info!("owner_note serial={serial} ignored: unknown format");
            return;
        }
        let Some(nid) = msg
            .get("nid")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty() && n.len() <= NID_MAX && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        else {
            info!("owner_note serial={serial} ignored: no usable nid");
            return;
        };
        let call = msg.get("call").and_then(Value::as_str).unwrap_or("");
        let text = clean_note(msg.get("text").and_then(Value::as_str).unwrap_or(""));
        let mut g = self.lock();
        if g.by_call(serial, call).is_none() {
            // A call over and gone (or never known here): the app still hears why.
            g.ack_gone(serial, call, nid);
            info!("owner_note serial={serial} for a call not known here: dropped why=ended");
            drop(g);
            self.kick();
            return;
        }
        let Some(f) = g.by_call(serial, call) else { return };
        let why = if f.phase == Phase::Ended {
            Some("ended")
        } else if f.phase != Phase::Open {
            Some("not_live")
        } else if text.is_empty() {
            Some("empty")
        } else {
            while f.note_times.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60)) {
                f.note_times.pop_front();
            }
            (f.notes.len() >= NOTES_QUEUED || f.note_times.len() >= NOTES_PER_MINUTE).then_some("rate")
        };
        if let Some(why) = why {
            f.ack(nid, "dropped", Some(why));
            info!("owner_note serial={serial} dropped why={why}");
            drop(g);
            self.kick();
            return;
        }
        f.note_times.push_back(now);
        f.kept.push(OwnerNote {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            text: text.clone(),
            passed_on: false,
        });
        let kept = f.kept.len() - 1;
        f.notes.push_back(QueuedNote { nid: nid.to_string(), text: text.clone(), at: now, kept });
        f.ack(nid, "queued", None);
        f.notes_made += 1;
        let mut seg = Segment::new(format!("n{}", f.notes_made), Who::Owner, &text, now);
        seg.text = text.clone();
        seg.done = true;
        seg.nid = Some(nid.to_string());
        f.segs.push_back(seg);
        let i = f.segs.len() - 1;
        f.queue_line(i, now);
        f.trim_segments();
        info!("owner_note serial={serial} queued chars={} waiting={}", text.chars().count(), f.notes.len());
        g.wake_session(serial);
        drop(g);
        self.kick();
    }

    /// The note to pass on next on `serial`'s call (`nid`, text), once its
    /// AI may take one; ones waited too long are dropped first.
    pub(crate) fn next_note(&self, serial: &str, now: Instant) -> Option<(String, String)> {
        let mut g = self.lock();
        let f = g.current(serial)?;
        if f.phase != Phase::Open {
            return None;
        }
        let before = f.outbox.len();
        f.expire_notes(now);
        let expired = f.outbox.len() != before;
        let next = f.notes.front().map(|n| (n.nid.clone(), n.text.clone()));
        drop(g);
        if expired {
            self.kick();
        }
        next
    }

    /// Note `nid` reached the AI.
    pub(crate) fn note_sent(&self, serial: &str, nid: &str, _now: Instant) {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return };
        if f.notes.front().is_none_or(|n| n.nid != nid) {
            return;
        }
        if let Some(n) = f.notes.pop_front() {
            if let Some(k) = f.kept.get_mut(n.kept) {
                k.passed_on = true;
            }
            f.ack(&n.nid, "sent", None);
        }
        drop(g);
        self.kick();
    }

    /// The notes still waiting on `serial`'s call are dropped (`why`): the call
    /// can no longer take them (an errand reached voicemail). How many.
    pub(crate) fn drop_notes(&self, serial: &str, why: &str) -> usize {
        let mut g = self.lock();
        let Some(f) = g.current(serial) else { return 0 };
        let n = f.notes.len();
        if n == 0 {
            return 0;
        }
        f.drop_notes(why);
        drop(g);
        info!("owner_note serial={serial} dropped n={n} why={why}");
        self.kick();
        n
    }

    /// `serial`'s AI session hears of each note at once (an errand's loop wakes for it).
    pub(crate) fn attach(&self, serial: &str) -> mpsc::UnboundedReceiver<()> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut g = self.lock();
        if g.current(serial).is_some_and(|f| !f.notes.is_empty()) {
            let _ = tx.send(());
        }
        g.sessions.insert(serial.to_string(), tx);
        rx
    }

    /// What the owner told the AI on the call of record `record_id`.
    pub(crate) fn owner_notes_of(&self, record_id: &str, now: Instant) -> Vec<OwnerNote> {
        if record_id.is_empty() {
            return Vec::new();
        }
        let mut g = self.lock();
        g.archive.retain(|_, (at, _)| now.duration_since(*at) < RECORD_NOTES_KEPT);
        if let Some((_, notes)) = g.archive.remove(record_id) {
            return notes;
        }
        g.feeds
            .values()
            .flatten()
            .find(|f| f.record_id == record_id)
            .map(|f| f.kept.clone())
            .unwrap_or_default()
    }

    /// A message for every phone's app (`local_notice`).
    pub(crate) fn to_all(&self, v: Value) {
        self.lock().direct.push_back((Target::All, v));
        self.kick();
    }

    /// What is due now goes out; returns it and when to look again.
    pub(crate) fn poll(&self, now: Instant) -> (Vec<(Target, Value)>, Option<Instant>) {
        let mut g = self.lock();
        let mut out: Vec<(Target, Value)> = g.direct.drain(..).collect();
        let mut due: Option<Instant> = None;
        let mut archived: Vec<(String, Vec<OwnerNote>)> = Vec::new();
        let mut retired: Vec<(String, String, u64)> = Vec::new();
        for (serial, feeds) in g.feeds.iter_mut() {
            for f in feeds.iter_mut() {
                let mut events = Vec::new();
                if let Some(at) = f.poll(now, &mut events) {
                    due = Some(due.map_or(at, |d| d.min(at)));
                }
                out.extend(events.into_iter().map(|e| (Target::Phone(serial.clone()), e)));
            }
            feeds.retain(|f| {
                let gone = f.phase == Phase::Ended && f.outbox.is_empty();
                if gone && !f.kept.is_empty() && !f.record_id.is_empty() {
                    archived.push((f.record_id.clone(), f.kept.clone()));
                }
                if gone {
                    // Its key and numbering, for a late note.
                    retired.push((serial.clone(), f.call.clone(), f.seq));
                }
                !gone
            });
        }
        g.feeds.retain(|_, v| !v.is_empty());
        for (id, notes) in archived {
            g.archive.insert(id, (now, notes));
        }
        g.gone.extend(retired);
        while g.gone.len() > GONE_KEPT {
            g.gone.pop_front();
        }
        (out, due)
    }
}

// ---------------------------------------------------------------------------
// The program's one hub
// ---------------------------------------------------------------------------

/// The hub, on the phone's built-in Bageo only.
fn hub() -> Option<&'static Hub> {
    static HUB: OnceLock<Hub> = OnceLock::new();
    crate::config::is_embedded().then(|| HUB.get_or_init(Hub::new))
}

/// The phones' control connections are `control`: the task that sends starts (once).
pub fn bind(control: Arc<ControlRegistry>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    let Some(hub) = hub() else { return };
    if STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async move {
        loop {
            let (out, due) = hub.poll(Instant::now());
            let busy = !out.is_empty();
            for (to, v) in out {
                match to {
                    Target::Phone(serial) => {
                        if !control.send_control_json_to(&serial, &v).await {
                            let t = v.get("t").or_else(|| v.get("type")).and_then(Value::as_str).unwrap_or("?");
                            info!("live event not delivered serial={serial} t={t}");
                        }
                    }
                    Target::All => {
                        control.broadcast_control_json(&v).await;
                    }
                }
            }
            if busy {
                continue;
            }
            match due {
                Some(at) => {
                    tokio::select! {
                        _ = hub.wake.notified() => {}
                        _ = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => {}
                    }
                }
                None => hub.wake.notified().await,
            }
        }
    });
}

/// The phone's control connection is up: the screens' words, and where its call stands.
pub fn connected(serial: &str) {
    let Some(hub) = hub() else { return };
    hub.labels_for(serial, crate::locale::notify_lang(), true);
    hub.connected(serial, Instant::now());
}

/// A call rings for the AI on `serial`: `ai_after_ms` until the AI answers.
/// The last call with the number is looked up meanwhile (in `calls`).
pub fn ring(serial: &str, number: &str, sim: Option<&str>, ai_after_ms: u64, calls: Arc<CallStore>) {
    let Some(hub) = hub() else { return };
    let lang = crate::locale::notify_lang();
    hub.labels_for(serial, lang, false);
    let mut body = Map::new();
    body.insert("caller".into(), caller_of(number, sim));
    body.insert("last".into(), Value::Null);
    body.insert("ai_after_ms".into(), json!(ai_after_ms));
    body.insert("lang".into(), json!(lang.code()));
    body.insert("dir".into(), json!(dir(lang)));
    body.insert("ui".into(), ui_subset(lang, RING_UI));
    let call = hub.ring(serial, body, Instant::now());
    let Some(filter) = last_call_filter(number) else {
        // A hidden number: there is no last call to show.
        hub.ring_last(serial, &call, None, Instant::now());
        return;
    };
    let (serial, number, sim) = (serial.to_string(), number.to_string(), sim.map(str::to_string));
    tokio::spawn(async move {
        let last = match tokio::time::timeout(LAST_CALL_GIVE_UP, calls.list_filtered(&filter, None)).await {
            Ok(page) => last_call(&page.calls, &number, sim.as_deref()),
            Err(_) => {
                info!("live ring serial={serial}: the last call took too long to look up, left out");
                None
            }
        };
        hub.ring_last(&serial, &call, last, Instant::now());
    });
}

/// The calls that may be the last one with `number`: those whose number
/// holds its last two digits (every way of writing a number keeps those
/// together, `06 12 34 56 78` too), the newest first; [`last_call`] picks the
/// same number among them. None: no number to look up.
fn last_call_filter(number: &str) -> Option<crate::calls::CallListFilter> {
    if crate::is_unknown_or_hidden_caller(number) {
        return None;
    }
    let digits: Vec<char> = number.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let tail: String = digits[digits.len().saturating_sub(2)..].iter().collect();
    Some(crate::calls::CallListFilter {
        caller: Some(tail),
        limit: Some(LAST_CALL_ROWS),
        ..Default::default()
    })
}

/// The ring on `serial` ended before the AI answered (`reason` as the app
/// said it; anything else reads as the caller hanging up).
pub fn ring_cancel(serial: &str, reason: Option<&str>) {
    let Some(hub) = hub() else { return };
    let reason = reason.filter(|r| RING_CANCEL_REASONS.contains(r)).unwrap_or("caller_hangup");
    hub.ring_cancel(serial, reason, Instant::now());
}

/// The AI answered the call of record `record_id` (started at `started_at`).
pub fn open(serial: &str, record_id: &str, started_at: &str, mode: &str, number: &str, sim: Option<&str>) {
    let Some(hub) = hub() else { return };
    let lang = crate::locale::notify_lang();
    hub.labels_for(serial, lang, false);
    let mut body = Map::new();
    body.insert("record_id".into(), json!(record_id));
    body.insert("started_at".into(), json!(started_at));
    body.insert("mode".into(), json!(mode));
    body.insert("caller".into(), caller_of(number, sim));
    body.insert("lang".into(), json!(lang.code()));
    body.insert("dir".into(), json!(dir(lang)));
    body.insert("ui".into(), ui_subset(lang, OPEN_UI));
    hub.open(serial, record_id, body, Instant::now());
}

/// The transcript `words` is the one `serial`'s AI session writes into.
pub fn bind_words(serial: &str, words: &Option<Arc<Mutex<String>>>) {
    if let (Some(hub), Some(words)) = (hub(), words.as_ref()) {
        hub.bind_words(serial, words);
    }
}

/// A piece of transcript came in: the caller's (`caller`) or the AI's.
pub fn piece(words: &Arc<Mutex<String>>, caller: bool, text: &str) {
    if let Some(hub) = hub() {
        hub.piece(words, caller, text, Instant::now());
    }
}

/// The AI's turn is over.
pub fn turn_done(serial: &str) {
    if let Some(hub) = hub() {
        hub.turn_done(serial, Instant::now());
    }
}

/// What an ordinary call is about, when the look is sure enough (not `low`).
pub fn scenario(serial: &str, scenario: crate::scenario::Scenario, confidence: crate::stall_review::Confidence) {
    let Some(hub) = hub() else { return };
    let Some(body) = scenario_verdict(crate::locale::notify_lang(), scenario, confidence) else { return };
    hub.verdict(serial, body, Instant::now());
}

/// The call was judged a scam or sales call; shown only when the look that
/// judged it was at least fairly sure.
pub fn judged(serial: &str, judgement: Option<&ScamJudgement>) {
    let Some(hub) = hub() else { return };
    let Some(body) = judgement.and_then(|j| scam_verdict(crate::locale::notify_lang(), j)) else { return };
    hub.verdict(serial, body, Instant::now());
}

/// The call judged a scam or sales call was released (found ordinary).
pub fn released(serial: &str) {
    if let Some(hub) = hub() {
        hub.released(serial, Instant::now());
    }
}

/// The AI's audio (`bytes` of 16-bit mono at `sample_rate`) went to the phone.
pub fn ai_audio(serial: &str, bytes: usize, sample_rate: u32) {
    if let Some(hub) = hub() {
        let ms = bytes as u64 * 1000 / (u64::from(sample_rate.max(8_000)) * 2);
        hub.ai_audio(serial, ms, Instant::now());
    }
}

/// The caller cut in: the AI's audio still queued was dropped.
pub fn ai_cut(serial: &str) {
    if let Some(hub) = hub() {
        hub.ai_cut(serial, Instant::now());
    }
}

/// The owner took the call over.
pub fn took_over(serial: &str) {
    if let Some(hub) = hub() {
        hub.took_over(serial, Instant::now());
    }
}

/// The call on `serial` ended ([`end_reason`]).
pub fn end(serial: &str, record_id: &str, reason: &str, duration_ms: u64) {
    forget(record_id);
    if let Some(hub) = hub() {
        hub.end(serial, record_id, reason, duration_ms, Instant::now());
    }
}

/// `owner_note` from the phone's app (its control connection only).
pub fn owner_note(serial: &str, msg: &Value) {
    if let Some(hub) = hub() {
        hub.owner_note(serial, msg, Instant::now());
    }
}

/// The note to pass on next (`nid`, text), if any.
pub fn next_note(serial: &str) -> Option<(String, String)> {
    hub()?.next_note(serial, Instant::now())
}

/// Note `nid` reached the AI.
pub fn note_sent(serial: &str, nid: &str) {
    if let Some(hub) = hub() {
        hub.note_sent(serial, nid, Instant::now());
    }
}

/// The notes still waiting on `serial`'s call are dropped (`why`).
pub fn drop_notes(serial: &str, why: &str) {
    if let Some(hub) = hub() {
        hub.drop_notes(serial, why);
    }
}

/// `serial`'s AI session hears of each note at once (None off the phone).
pub fn attach(serial: &str) -> Option<mpsc::UnboundedReceiver<()>> {
    Some(hub()?.attach(serial))
}

/// What the owner told the AI on the call of record `record_id`, for its record.
pub fn take_owner_notes(record_id: &str) -> Vec<OwnerNote> {
    hub().map(|h| h.owner_notes_of(record_id, Instant::now())).unwrap_or_default()
}

/// A `local_notice` for the phone's app (an errand's result, a question for the owner).
pub fn local_notice(kind: &str, number: &str, title: &str, body: &str) {
    local_task_notice(kind, "", "", number, title, body, default_tab(kind));
}

fn default_tab(kind: &str) -> &'static str {
    match kind {
        "errand_result" | "ai_question" => "errands",
        _ => "",
    }
}

/// A `local_notice` that names its call and task and the tab a tap opens
/// (`open_tab` empty: the app picks).
pub fn local_task_notice(kind: &str, call_id: &str, task_id: &str, number: &str, title: &str, body: &str, open_tab: &str) {
    local_task_notice_marked(kind, call_id, task_id, number, title, body, open_tab, "", "");
}

/// A question notice: `notice_id` is the errand and the question, so a tap
/// and the phone's report name that one question. Empty ids leave the fields out.
pub fn local_question_notice(errand_id: &str, question_id: &str, notice_id: &str, title: &str, body: &str) {
    local_task_notice_marked("ai_question", "", errand_id, "", title, body, "errands", notice_id, question_id);
}

fn local_task_notice_marked(
    kind: &str,
    call_id: &str,
    task_id: &str,
    number: &str,
    title: &str,
    body: &str,
    open_tab: &str,
    notice_id: &str,
    question_id: &str,
) {
    let Some(hub) = hub() else { return };
    if body.trim().is_empty() {
        return;
    }
    hub.to_all(marked_notice(kind, call_id, task_id, number, title, body, open_tab, notice_id, question_id));
}

fn marked_notice(
    kind: &str,
    call_id: &str,
    task_id: &str,
    number: &str,
    title: &str,
    body: &str,
    open_tab: &str,
    notice_id: &str,
    question_id: &str,
) -> Value {
    let mut v = notice_json(kind, call_id, task_id, number, title, body, open_tab);
    if !notice_id.is_empty() {
        v["notice_id"] = json!(notice_id);
    }
    if !question_id.is_empty() {
        v["question_id"] = json!(question_id);
    }
    v
}

fn notice_json(kind: &str, call_id: &str, task_id: &str, number: &str, title: &str, body: &str, open_tab: &str) -> Value {
    let mut v = json!({
        "type": "local_notice",
        "kind": kind,
        "call_id": call_id,
        "task_id": task_id,
        "caller_id": number.trim(),
        "caller_name": "",
        "title": title,
        "body": body,
        "scam": false,
    });
    if !open_tab.is_empty() {
        v["open_tab"] = json!(open_tab);
    }
    v
}

#[cfg(test)]
mod notice_tests {
    use super::*;

    #[test]
    fn task_notice_carries_ids_number_and_tab() {
        let v = notice_json("reminder", "call-1", "task-1", " 0912345678 ", "T", "B", "calls");
        assert_eq!(v["type"], "local_notice");
        assert_eq!(v["kind"], "reminder");
        assert_eq!(v["call_id"], "call-1");
        assert_eq!(v["task_id"], "task-1");
        assert_eq!(v["caller_id"], "0912345678");
        assert_eq!(v["open_tab"], "calls");
        assert_eq!(v["title"], "T");
        assert_eq!(v["body"], "B");
    }

    #[test]
    fn errand_kinds_open_the_errands_tab() {
        assert_eq!(default_tab("errand_result"), "errands");
        assert_eq!(default_tab("ai_question"), "errands");
        assert_eq!(default_tab("summary"), "");
    }

    #[test]
    fn no_tab_leaves_the_field_out() {
        let v = notice_json("x", "", "", "", "T", "B", "");
        assert!(v.get("open_tab").is_none());
    }

    #[test]
    fn a_question_notice_names_the_errand_and_the_question() {
        let v = marked_notice("ai_question", "", "errand-9", "", "T", "Which table?", "errands", "errand-9/q1", "q1");
        assert_eq!(v["type"], "local_notice");
        assert_eq!(v["kind"], "ai_question");
        assert_eq!(v["notice_id"], "errand-9/q1");
        assert_eq!(v["question_id"], "q1");
        assert_eq!(v["task_id"], "errand-9");
        assert_eq!(v["open_tab"], "errands");
        assert!(marked_notice("ai_question", "", "errand-9", "", "T", "B", "errands", "", "").get("notice_id").is_none());
    }

    #[test]
    fn notice_reaches_every_phone_through_the_hub() {
        let hub = Hub::new();
        hub.to_all(notice_json("ai_question", "", "errand-9", "", "T", "B", "errands"));
        let (out, _) = hub.poll(Instant::now());
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0].0, Target::All));
        assert_eq!(out[0].1["open_tab"], "errands");
        assert_eq!(out[0].1["task_id"], "errand-9");
    }
}

// ---------------------------------------------------------------------------
// What the AI makes of the call
// ---------------------------------------------------------------------------

fn verdict_body(kind: &str, scenario: &str, typology: &str, confidence: &str, headline: String, advice: String) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("kind".into(), json!(kind));
    m.insert("scenario".into(), json!(scenario));
    m.insert("typology".into(), json!(typology));
    m.insert("confidence".into(), json!(confidence));
    m.insert("urgent".into(), json!(false));
    m.insert("released".into(), json!(false));
    m.insert("headline".into(), json!(headline));
    m.insert("advice".into(), json!(advice));
    m
}

/// The `verdict` of a look at what an ordinary call is about (None: no
/// scenario, or not sure enough).
pub(crate) fn scenario_verdict(
    lang: Lang,
    scenario: crate::scenario::Scenario,
    confidence: crate::stall_review::Confidence,
) -> Option<Map<String, Value>> {
    use crate::scenario::Scenario as S;
    if scenario == S::None || confidence == crate::stall_review::Confidence::Low {
        return None;
    }
    let advice = match scenario {
        S::BankVerify | S::ImportantNotice => "advice_careful",
        _ => "advice_calm",
    };
    Some(verdict_body(
        "scenario",
        scenario.as_str(),
        "",
        confidence.as_str(),
        label(lang, &format!("verdict_{}", scenario.as_str())),
        label(lang, advice),
    ))
}

/// The `verdict` of a call judged a scam or sales call (None: the look was
/// not at least fairly sure, or it was judged by other means).
pub(crate) fn scam_verdict(lang: Lang, j: &ScamJudgement) -> Option<Map<String, Value>> {
    if !matches!(j.confidence.as_str(), "medium" | "high") || !matches!(j.kind.as_str(), "scam" | "sales") {
        return None;
    }
    let mut headline = label(lang, if j.kind == "scam" { "verdict_scam" } else { "verdict_sales" });
    if let Some(name) = crate::scam_db::typology(&j.typology).and_then(|t| {
        t.names.get(lang.code()).or_else(|| t.names.get(lang.base().code())).or_else(|| t.names.get("en")).cloned()
    }) {
        headline = format!("{headline} · {name}");
    }
    Some(verdict_body(&j.kind, "", &j.typology, &j.confidence, headline, label(lang, "advice_careful")))
}

// ---------------------------------------------------------------------------
// The short label on a call that is still going on
// ---------------------------------------------------------------------------

const TAG_SCAM: &str = "scam";
const TAG_SALES: &str = "sales";
const TAG_STALL: &str = "stall_list";

/// The latest judgement of each call still going on, by record id. The web
/// consoles and the phone read one label from it (`scam`, `sales`,
/// `stall_list`): `/api/live`, `/api/call/{id}` and `/api/call/{id}/live` carry
/// it, and the phone gets `{"type":"call_verdict"}` on the control channel
/// (an older app ignores that type).
fn remembered() -> &'static Mutex<HashMap<String, ScamJudgement>> {
    static MAP: OnceLock<Mutex<HashMap<String, ScamJudgement>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The label for a judgement that still stands. Scam wins over the Stall list.
/// None: let go again, or not one of these.
pub fn tag(j: &ScamJudgement) -> Option<&'static str> {
    if !j.stands() {
        return None;
    }
    if j.kind == TAG_SCAM {
        return Some(TAG_SCAM);
    }
    if j.source == TAG_STALL || j.typology == "contact_stall_list" {
        return Some(TAG_STALL);
    }
    if j.kind == TAG_SALES {
        return Some(TAG_SALES);
    }
    None
}

/// Remember the latest judgement for a call still going on.
pub fn remember(id: &str, j: &ScamJudgement) {
    if id.is_empty() {
        return;
    }
    if let Ok(mut m) = remembered().lock() {
        m.insert(id.to_string(), j.clone());
    }
}

/// The call is over: its label is not needed any more.
pub(crate) fn forget(id: &str) {
    if let Ok(mut m) = remembered().lock() {
        m.remove(id);
    }
    if let Ok(mut c) = closed().lock() {
        c.remove(id);
    }
}

/// Closed tag of each call still going on. A softer label stays closed; scam
/// shows once more. Forgotten with the call.
fn closed() -> &'static Mutex<HashMap<String, String>> {
    static MAP: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True when [tag] should still be on screen after [dismissed] was closed.
/// Same rule as the phone's `VerdictBanner.showAfterDismiss`.
pub fn show_after_dismiss(dismissed: Option<&str>, tag: &str) -> bool {
    if tag.is_empty() {
        return false;
    }
    match dismissed {
        None | Some("") => true,
        Some(TAG_SCAM) => false,
        Some(_) => tag == TAG_SCAM,
    }
}

/// Close [tag] for this call only. False when this call has no label, or [tag]
/// is not one of the three.
pub fn dismiss(id: &str, closed_tag: &str) -> bool {
    if id.is_empty() || !matches!(closed_tag, TAG_SCAM | TAG_SALES | TAG_STALL) {
        return false;
    }
    let Ok(mem) = remembered().lock() else {
        return false;
    };
    if !mem.contains_key(id) {
        return false;
    }
    drop(mem);
    let Ok(mut c) = closed().lock() else {
        return false;
    };
    c.insert(id.to_string(), closed_tag.to_string());
    true
}

/// The short label to show for [j] on call [id], after a close. Empty when
/// there is none, or it stays closed. This is the code (`scam` / `sales` /
/// `stall_list`), not the long headline: every screen maps it to `vb_*`.
pub fn label_of(id: &str, j: &ScamJudgement) -> &'static str {
    let Some(code) = tag(j) else {
        return "";
    };
    let hid = closed().lock().ok().and_then(|c| c.get(id).cloned());
    if show_after_dismiss(hid.as_deref(), code) {
        code
    } else {
        ""
    }
}

/// The label to show for `id`, or empty when there is none or it was closed.
pub fn shown_tag(id: &str) -> &'static str {
    let Ok(mem) = remembered().lock() else {
        return "";
    };
    let Some(j) = mem.get(id).cloned() else {
        return "";
    };
    drop(mem);
    label_of(id, &j)
}

/// The label to show for `id`, or empty when there is none.
pub fn tag_code(id: &str) -> &'static str {
    let Ok(m) = remembered().lock() else {
        return "";
    };
    m.get(id).and_then(tag).unwrap_or("")
}

/// The judgement to put on a live record, when this call has one.
pub fn judgement(id: &str) -> Option<ScamJudgement> {
    remembered().lock().ok()?.get(id).cloned()
}

/// Control-channel notice. `tag` is the judgement (empty when let go again).
/// `label` is what to show now: empty when that tag was closed, `scam` again
/// after a softer close. Older apps ignore `label`.
pub fn notice(id: &str, j: &ScamJudgement) -> Value {
    json!({
        "type": "call_verdict",
        "call_id": id,
        "tag": tag(j).unwrap_or(""),
        "label": label_of(id, j),
        "kind": j.kind,
        "source": j.source,
        "typology": j.typology,
        "released": j.released,
    })
}

#[cfg(test)]
#[path = "live_feed/tests.rs"]
mod tests;
