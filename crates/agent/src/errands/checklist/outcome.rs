// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What came of an errand call on a checklist (plan §6.1): read from the
//! items' states, first rule that fits. The summary model only writes the
//! words; it never sets the result.
//!
//! - 1: a technical end (menu, carrier, voicemail, queue, no answer): not here.
//! - 2: they turned the request down and offered nothing else: not done.
//! - 2b: they take it only online or on a messaging app: not done, and where.
//! - 3: something waits on the owner (a choice, a detail they asked for, a
//!   refused detail they would not go on without, an offer the owner took
//!   that they did not answer, the AI agreeing outside the owner's range):
//!   the owner decides.
//! - 4: every accept group confirmed (or an `or_heard` item heard), every
//!   `heard` item heard, nothing of rule 3: done.
//! - 5: at least one item confirmed (or one answer heard): partly done.
//! - 6: nothing of theirs read at all: the owner decides, from the
//!   transcript; anything else: not done.
//!
//! A value given only for this errand shows masked ([MASK]).

use chrono::{NaiveDateTime, TimeZone as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::locale::{self, Lang};

use super::evidence::{Line, Side};
use super::parse::Val;
use super::state::{Checklist, ItemState, State, SCHEMA};
use super::{Need, Role, Share, ValueType};

/// What a value given only for this errand shows as.
pub const MASK: &str = "•••";

/// The other side's yes is kept on one of these; it has no value of its own.
const COMMITS: [&str; 3] = ["accepted", "cancel_ok", "held"];

/// Where an item stands for the owner (plan §7.2, the result table).
pub const CONFIRMED: &str = "confirmed";
/// They said it themselves (an answer, their number): nothing to confirm.
pub const HEARD: &str = "heard";
pub const UNCONFIRMED: &str = "unconfirmed";
/// They asked for a detail the owner has not given.
pub const MISSING: &str = "missing";
pub const DECIDE: &str = "decide";
pub const NOT_TALKED: &str = "not_talked";
pub const DECLINED: &str = "declined";
/// A detail the AI does not say (a card, a code, a document number).
pub const REFUSED: &str = "refused";

/// One line of the result table (`Outcome.checklist_lines`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckLine {
    /// The item code, or `card`, `code`, `id_number` for a refused detail.
    pub item: String,
    pub label: String,
    /// As the owner reads it; [MASK] for a value given only for this errand.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// One of [CONFIRMED], [HEARD], [UNCONFIRMED], [MISSING], [DECIDE],
    /// [NOT_TALKED], [DECLINED], [REFUSED].
    pub status: String,
    /// The item's own state ([State::name]); empty for a refused detail.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
}

/// The result the checklist reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computed {
    /// `done`, `partial`, `not_done` or `need_owner`.
    pub outcome: &'static str,
    /// Why, in the owner's words, when one rule names it.
    pub reason: Option<String>,
    pub lines: Vec<CheckLine>,
    /// `code:item` of each warning, no value in it.
    pub warnings: Vec<String>,
    /// "label value" of what they said but did not confirm.
    pub unconfirmed: Vec<String>,
    /// A calendar entry: its start (RFC 3339 with the place's offset) and title.
    pub event: Option<(String, String)>,
    /// More lines for the details ("remove the old calendar entry").
    pub notes: Vec<String>,
}

/// Where the call went and the owner's clock, for the times shown.
pub struct Where<'a> {
    /// The number called, read as `home` reads it.
    pub number: &'a str,
    pub home: &'a str,
    /// The owner's offset at a UTC moment.
    pub owner: &'a (dyn Fn(NaiveDateTime) -> chrono::FixedOffset + Sync),
    /// Who was called (the calendar title).
    pub who: &'a str,
}

/// The checklist can be read for a result: a schema this build knows, a spec
/// and items. Anything else goes the old way.
pub fn applies(c: &Checklist) -> bool {
    c.schema == SCHEMA && !c.spec.trim().is_empty() && !c.items.is_empty()
}

/// The result of `c` (plan §6.1), in `lang`, the call's words not at hand.
pub fn compute(c: &Checklist, lang: Lang, w: &Where<'_>) -> Computed {
    compute_with(c, lang, w, None)
}

/// [compute] with the call's words (`dialogue`: their lines `對方：…`, the
/// AI's `接聽：…`), read when nothing of theirs was ([nothing_read]): they
/// said they are full, or said nothing at all.
pub fn compute_with(c: &Checklist, lang: Lang, w: &Where<'_>, dialogue: Option<&str>) -> Computed {
    let commit = c.commit_item();
    let state = |id: &str| c.item(id).map(|i| i.state);
    let committed = commit.is_some_and(|id| state(id) == Some(State::Confirmed));
    let lines = lines_of(c, lang, w);
    let mut warnings: Vec<String> = Vec::new();
    for x in &c.warnings {
        let code = format!("{}:{}", x.code, x.item);
        if !warnings.contains(&code) {
            warnings.push(code);
        }
    }
    let unconfirmed: Vec<String> =
        lines.iter().filter(|l| l.status == UNCONFIRMED && !COMMITS.contains(&l.item.as_str()) && !l.value.is_empty()).map(shown).collect();
    let mut k = Computed { outcome: "not_done", reason: None, lines, warnings, unconfirmed, event: None, notes: Vec::new() };

    // 2: turned down, nothing else offered.
    let refused = c.items.iter().any(|i| i.state == State::Declined && (i.role == Role::Request || Some(i.id.as_str()) == commit));
    let offered = matches!(state("alt_offer"), Some(State::Heard | State::Asked | State::Decided));
    if refused && !offered && !committed {
        // "Full" only when they said so on a booking; any other no (closed
        // for repairs, a cancel, a hold) is just turned down.
        let action = c.spec.rsplit('.').next().unwrap_or("");
        let full = matches!(action, "book" | "reschedule") && said_full(c, commit);
        k.reason = text(lang, if full { "ek_out_full" } else { "ek_out_refused" });
        return k;
    }
    // 2b: only through their website or app.
    if !committed {
        if let Some(ch) = c.item("channel").filter(|i| matches!(i.state, State::Heard | State::Confirmed)) {
            let name = ch.theirs.as_ref().map(|v| v.text.trim().to_string()).filter(|t| !t.is_empty());
            if let (Some(name), Some(t)) = (name, text(lang, "ek_out_channel")) {
                k.reason = Some(locale::fill(&t, &name));
                return k;
            }
        }
    }
    // 3: waits on the owner: a choice heard, or any question to the owner
    // still unanswered (a request item's included).
    let decide = k.lines.iter().any(|l| l.status == DECIDE);
    let missing = k.lines.iter().any(|l| l.status == MISSING);
    let blocked = !c.blocked.is_empty() && !committed;
    let offer_unanswered = state("alt_offer") == Some(State::Decided) && !committed;
    let out_of_range = c.warnings.iter().any(|x| x.code == super::state::AI_OUT_OF_RANGE);
    if decide || missing || blocked || offer_unanswered || out_of_range {
        k.outcome = "need_owner";
        if blocked {
            k.reason = c.blocked.iter().find_map(|b| text(lang, &format!("ek_out_{}", b.code)));
        }
        return k;
    }
    // 4: done.
    if done_holds(c, commit, committed) {
        k.outcome = "done";
        match event_of(c, lang, w) {
            Ok(event) => k.event = event,
            Err(NoMoment) => k.notes.extend(text(lang, "ek_out_no_event")),
        }
        if c.spec.ends_with(".reschedule") {
            k.notes.extend(text(lang, "ek_out_old_event"));
        }
        return k;
    }
    // 5: partly.
    let some_confirmed = c.items.iter().any(|i| i.state == State::Confirmed && i.role == Role::Request);
    let some_heard = c.done.heard.iter().chain(&c.done.or_heard).any(|id| matches!(state(id), Some(State::Heard | State::Confirmed)));
    if some_confirmed || some_heard {
        k.outcome = "partial";
        return k;
    }
    // 6: nothing of theirs was read at all (their words were not read, or
    // not in words the checklist knows): "not done" or "not talked about"
    // would be a guess; the owner reads the transcript. What was to be
    // agreed is shown as not confirmed by them. Their words say they are
    // full: not done, and why; no words of theirs at all: the owner is told
    // they said nothing, not sent to a transcript without them.
    if nothing_read(c) {
        let theirs: Option<Vec<&str>> = dialogue.map(|d| d.lines().filter_map(|l| l.strip_prefix("對方：")).filter(|t| !t.trim().is_empty()).collect());
        let action = c.spec.rsplit('.').next().unwrap_or("");
        if matches!(action, "book" | "reschedule") && theirs.as_ref().is_some_and(|t| t.iter().any(|l| super::evidence::says_full(l))) {
            k.reason = text(lang, "ek_out_full");
            return k;
        }
        k.outcome = "need_owner";
        k.reason = text(lang, if theirs.as_ref().is_some_and(Vec::is_empty) { "ek_out_silent" } else { "ek_out_unread" });
        for l in k.lines.iter_mut().filter(|l| l.status == NOT_TALKED) {
            l.status = UNCONFIRMED.to_string();
            if let Some(i) = c.item(&l.item).filter(|_| !COMMITS.contains(&l.item.as_str())) {
                l.value = value_of(c, i, lang, w);
            }
        }
        k.unconfirmed = k.lines.iter().filter(|l| l.status == UNCONFIRMED && !COMMITS.contains(&l.item.as_str()) && !l.value.is_empty()).map(shown).collect();
    }
    k
}

/// No item holds anything they said (heard, confirmed, turned down, their
/// value), and nothing was refused.
fn nothing_read(c: &Checklist) -> bool {
    c.blocked.is_empty() && c.items.iter().all(|i| !matches!(i.state, State::Heard | State::Confirmed | State::Declined) && i.theirs.is_none() && i.quote.trim().is_empty())
}

/// Rule 2 of [compute]: their no on the request or their yes was that they
/// are full, in their words as kept with it.
fn said_full(c: &Checklist, commit: Option<&str>) -> bool {
    c.items
        .iter()
        .filter(|i| i.state == State::Declined && (i.role == Role::Request || Some(i.id.as_str()) == commit))
        .any(|i| super::evidence::says_full(&i.quote) || i.theirs.as_ref().is_some_and(|v| super::evidence::says_full(&v.text)))
}

/// A value with something in it.
fn usable(v: Option<&Val>) -> bool {
    v.is_some_and(|v| !v.text.trim().is_empty() || v.norm.as_str().map_or(!v.norm.is_null(), |s| !s.trim().is_empty()))
}

/// Rule 4 of [compute]: the spec's `done` holds. Every accept group holds,
/// one of its items being enough (`[["reference_no", "orig_time"]]`): a
/// request they confirmed, or a detail that names the booking (a value the
/// owner gave, one they said, or their words on it). An item the checklist
/// does not have holds nothing, nor does one left without a value: their
/// "cancelled" without the booking it cancels is not done.
fn done_holds(c: &Checklist, commit: Option<&str>, committed: bool) -> bool {
    let d = &c.done;
    if d.accept.is_empty() && d.heard.is_empty() {
        return false;
    }
    let state = |id: &str| c.item(id).map(|i| i.state);
    let said = |id: &str| matches!(state(id), Some(State::Heard | State::Confirmed));
    let holds = |id: &String| {
        c.item(id).is_some_and(|i| match i.role {
            Role::Request => i.state == State::Confirmed,
            _ => usable(i.owner.as_ref()) || usable(i.theirs.as_ref()) || (matches!(i.state, State::Heard | State::Confirmed) && !i.quote.trim().is_empty()),
        })
    };
    let accept = d.accept.is_empty()
        || d.or_heard.iter().any(|id| said(id))
        || ((commit.is_none() || committed) && d.accept.iter().all(|group| group.iter().any(holds)));
    // An answer counts when there was a question for it.
    let asked: Vec<&String> = d.heard.iter().filter(|id| c.item(id).is_some_and(|i| i.owner.is_some() || i.state != State::Open)).collect();
    let heard = d.heard.is_empty() || (!asked.is_empty() && asked.iter().all(|id| said(id)));
    accept && heard
}

/// The result table: every item the owner should read about, then each
/// refused detail.
fn lines_of(c: &Checklist, lang: Lang, w: &Where<'_>) -> Vec<CheckLine> {
    let commit = c.commit_item();
    let they_asked = |id: &str| c.notes.iter().any(|n| n.attempt == c.attempt && n.item == id && n.event == "they_asked");
    let mut out = Vec::new();
    for i in &c.items {
        let is_commit = Some(i.id.as_str()) == commit;
        let status = match (i.state, i.role) {
            (State::Confirmed, _) => CONFIRMED,
            (State::Declined, _) => DECLINED,
            (State::Heard, Role::Decide) | (State::Asked, Role::Decide) => DECIDE,
            (State::Heard, Role::Request) => UNCONFIRMED,
            (State::Heard, _) if is_commit => UNCONFIRMED,
            (State::Heard, _) => HEARD,
            (State::Asked, Role::Give) => MISSING,
            (State::Asked, _) => DECIDE,
            (State::Open, Role::Give) if i.owner.is_none() && they_asked(&i.id) => MISSING,
            (State::Open, Role::Request) if matches!(i.need, Need::BeforeDial | Need::Required) => NOT_TALKED,
            (State::Open, _) if is_commit => NOT_TALKED,
            _ => continue,
        };
        let value = match status {
            _ if is_commit => String::new(),
            CONFIRMED | UNCONFIRMED | HEARD | DECIDE | DECLINED => value_of(c, i, lang, w),
            _ => String::new(),
        };
        out.push(CheckLine { item: i.id.clone(), label: item_label(lang, &i.id), value, status: status.to_string(), state: i.state.name().to_string() });
    }
    // With their yes all the same, a refused detail held nothing up: nothing is missing.
    if commit.is_some_and(|id| c.item(id).is_some_and(|i| i.state == State::Confirmed)) {
        return out;
    }
    for b in &c.blocked {
        let item = match b.code.as_str() {
            "blocked_card" => "card",
            "blocked_code" => "code",
            "blocked_id" => "id_number",
            _ => continue,
        };
        if !out.iter().any(|l| l.item == item && l.status == REFUSED) {
            out.push(CheckLine { item: item.to_string(), label: item_label(lang, item), value: String::new(), status: REFUSED.to_string(), state: String::new() });
        }
    }
    out
}

/// What the owner reads for `i`: theirs when they said one, else the owner's;
/// a time on the place's clock (and the owner's when it differs).
fn value_of(c: &Checklist, i: &ItemState, lang: Lang, w: &Where<'_>) -> String {
    let val = i.theirs.as_ref().filter(|v| !v.text.trim().is_empty() || !v.norm.is_null()).or(i.owner.as_ref());
    let Some(val) = val else { return String::new() };
    if c.private_item(&i.id) || i.share == Share::EachTime {
        return MASK.to_string();
    }
    if matches!(i.ty, ValueType::Datetime | ValueType::Time) {
        if let Some(t) = when_text(val, lang, w) {
            return t;
        }
    }
    crate::errands::take_graphemes(val.text.trim(), super::state::QUOTE_MAX)
}

/// The wall time a value names, and its zone's offset at that time.
fn wall_time(v: &Val, w: &Where<'_>) -> Option<(NaiveDateTime, Option<chrono::FixedOffset>)> {
    let local = v.norm.as_str().or_else(|| v.norm.get("local").and_then(Value::as_str))?;
    let at = NaiveDateTime::parse_from_str(local.trim(), "%Y-%m-%dT%H:%M").ok()?;
    let off = v.norm.get("tz").and_then(Value::as_str).and_then(|tz| local_offset(&at, |t| crate::errands::zone_offset(tz, w.number, w.home, t)));
    Some((at, off))
}

/// The offset of a zone (`at_utc`: its offset at a UTC second) at the wall
/// time `at`. The wall time read as UTC is off by the offset itself, which
/// lands on the other side of a clock change for a few hours around one: the
/// offset there is looked up again at the moment it gives, and kept when
/// the wall time read with it gives that same offset.
fn local_offset(at: &NaiveDateTime, at_utc: impl Fn(i64) -> Option<chrono::FixedOffset>) -> Option<chrono::FixedOffset> {
    let wall = chrono::Utc.from_utc_datetime(at).timestamp();
    let first = at_utc(wall)?;
    let second = at_utc(wall - i64::from(first.local_minus_utc()))?;
    if second == first {
        return Some(first);
    }
    Some(if at_utc(wall - i64::from(second.local_minus_utc())) == Some(second) { second } else { first })
}

/// "12月16日 19:00", with "（你的時間 18:00）" when the owner's clock shows another time.
fn when_text(v: &Val, lang: Lang, w: &Where<'_>) -> Option<String> {
    let (at, off) = wall_time(v, w)?;
    let mut s = locale::date_time(lang, &at);
    if let Some(theirs) = off {
        let utc = at - chrono::Duration::seconds(i64::from(theirs.local_minus_utc()));
        let mine = (w.owner)(utc);
        if mine != theirs {
            let own = utc + chrono::Duration::seconds(i64::from(mine.local_minus_utc()));
            let shown = if own.date() == at.date() { own.format("%H:%M").to_string() } else { locale::date_time(lang, &own) };
            if let Some(t) = text(lang, "ek_out_your_time") {
                s.push_str(&locale::fill(&t, &shown));
            }
        }
    }
    Some(s)
}

/// The confirmed time names no one moment on the place's clock: a clock
/// change skips it or goes through it twice.
#[derive(Debug, PartialEq, Eq)]
struct NoMoment;

/// A calendar entry: only for a spec that keeps one, with its time confirmed
/// and placed on a known clock at one moment only. Never the model's time.
fn event_of(c: &Checklist, lang: Lang, w: &Where<'_>) -> Result<Option<(String, String)>, NoMoment> {
    if !c.done.calendar {
        return Ok(None);
    }
    let Some(item) = c.items.iter().find(|i| i.role == Role::Request && i.state == State::Confirmed && matches!(i.ty, ValueType::Datetime)) else { return Ok(None) };
    let Some(val) = item.theirs.as_ref().filter(|v| !v.norm.is_null()).or(item.owner.as_ref()) else { return Ok(None) };
    let Some(local) = val.norm.as_str().or_else(|| val.norm.get("local").and_then(Value::as_str)) else { return Ok(None) };
    let Ok(at) = NaiveDateTime::parse_from_str(local.trim(), "%Y-%m-%dT%H:%M") else { return Ok(None) };
    let Some(tz) = val.norm.get("tz").and_then(Value::as_str) else { return Ok(None) };
    let off = one_offset(&at, |t| crate::errands::zone_offset(tz, w.number, w.home, t))?;
    let Some(off) = off else { return Ok(None) };
    let start = off.from_local_datetime(&at).single().ok_or(NoMoment)?.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let kind = spec_label(c, lang);
    let title = [kind.as_str(), w.who.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    Ok(Some((start, title)))
}

/// The one offset of a zone (`at_utc`: its offset at a UTC second) at which
/// the wall time `at` happens, read back: the moment it gives shows `at` on
/// that clock. None: the zone is not known. [NoMoment]: no offset reads
/// back (a skipped hour) or two do (an hour gone through twice).
fn one_offset(at: &NaiveDateTime, at_utc: impl Fn(i64) -> Option<chrono::FixedOffset>) -> Result<Option<chrono::FixedOffset>, NoMoment> {
    let wall = chrono::Utc.from_utc_datetime(at).timestamp();
    // The offsets in force within a day of it: both sides of any clock change near it.
    let mut seen: Vec<chrono::FixedOffset> = Vec::new();
    for probe in [wall - 86_400, wall - 43_200, wall, wall + 43_200, wall + 86_400] {
        match at_utc(probe) {
            Some(o) if !seen.contains(&o) => seen.push(o),
            Some(_) => {}
            None => return Ok(None),
        }
    }
    let fits: Vec<chrono::FixedOffset> = seen.into_iter().filter(|o| at_utc(wall - i64::from(o.local_minus_utc())) == Some(*o)).collect();
    match fits.as_slice() {
        [one] => Ok(Some(*one)),
        _ => Err(NoMoment),
    }
}

/// The action's name ("訂位", "Table") of the checklist's spec.
fn spec_label(c: &Checklist, lang: Lang) -> String {
    let (place, action) = c.spec.split_once('.').unwrap_or(("", c.spec.as_str()));
    text(lang, &format!("ek_act_{place}_{action}")).or_else(|| text(lang, &format!("ek_act_{action}"))).unwrap_or_default()
}

/// The owner's name for an item: its card name, else its result name.
pub fn item_label(lang: Lang, id: &str) -> String {
    text(lang, &format!("ek_item_{id}")).or_else(|| text(lang, &format!("ek_res_item_{id}"))).unwrap_or_else(|| id.to_string())
}

fn text(lang: Lang, key: &str) -> Option<String> {
    let t = crate::locales_store::texts(crate::locales_store::TextFile::Errand, lang);
    let line = t.get(key)?;
    if line.is_empty() || line == key {
        None
    } else {
        Some(line.to_string())
    }
}

/// "label value", or the label alone.
fn shown(l: &CheckLine) -> String {
    if l.value.is_empty() {
        l.label.clone()
    } else {
        format!("{} {}", l.label, l.value)
    }
}

/// The owner's words for a warning `code:item`; None for a code this build
/// has no words for.
fn alert(lang: Lang, code: &str) -> Option<String> {
    let (code, item) = code.split_once(':').unwrap_or((code, ""));
    let t = text(lang, &format!("ek_alert_{code}"))?;
    Some(if t.contains("{}") { locale::fill(&t, &item_label(lang, item)) } else { t })
}

/// The labels the notice uses that are not the checklist's own.
pub struct NoticeLabels<'a> {
    pub sep: &'a str,
    pub not_confirmed: &'a str,
    pub decide: &'a str,
}

/// The fixed lines of the notice (plan §6.2), each only when it has
/// something: the warnings, what they confirmed, what they said, what they
/// did not confirm, what is missing, what to decide (with `options`), and
/// what was not talked about.
pub fn notice_lines(lang: Lang, lines: &[CheckLine], warnings: &[String], options: &[String], l: &NoticeLabels<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let mut alerts: Vec<String> = Vec::new();
    for a in warnings.iter().filter_map(|w| alert(lang, w)) {
        if !alerts.contains(&a) {
            alerts.push(a);
        }
    }
    if !alerts.is_empty() {
        out.push(alerts.join(" "));
    }
    let of = |status: &str, with_value: bool| -> Vec<String> {
        lines
            .iter()
            .filter(|x| x.status == status && !COMMITS.contains(&x.item.as_str()))
            .map(|x| if with_value { shown(x) } else { x.label.clone() })
            .collect()
    };
    let mut push = |label: Option<String>, items: Vec<String>| {
        if let (Some(label), false) = (label, items.is_empty()) {
            out.push(format!("{label}{}{}", l.sep, items.join(" / ")));
        }
    };
    push(text(lang, "ek_line_confirmed"), of(CONFIRMED, true));
    push(text(lang, "ek_line_heard"), of(HEARD, true));
    push(Some(l.not_confirmed.to_string()), of(UNCONFIRMED, true));
    let mut missing = of(MISSING, false);
    missing.extend(of(REFUSED, false));
    push(text(lang, "ek_line_missing"), missing);
    let mut decide = of(DECIDE, true);
    decide.extend(options.iter().filter(|o| !o.trim().is_empty()).cloned());
    push(Some(l.decide.to_string()), decide);
    push(text(lang, "ek_line_not_talked"), of(NOT_TALKED, false));
    out
}

/// The "to do" of the call's summary for a result on a checklist: nothing
/// for `done`; else what the owner has to do, by item names only (no value:
/// the summary is kept with the call record). None: nothing more specific
/// than the result itself.
pub fn todo_text(lang: Lang, outcome: &str, lines: &[CheckLine], follow_up: &str, l: &NoticeLabels<'_>) -> Option<String> {
    if outcome == "done" {
        return None;
    }
    if let Some(first) = follow_up.lines().map(str::trim).find(|s| !s.is_empty()) {
        return Some(first.to_string());
    }
    let labels = |statuses: &[&str]| -> Vec<String> {
        lines.iter().filter(|x| statuses.contains(&x.status.as_str()) && !COMMITS.contains(&x.item.as_str())).map(|x| x.label.clone()).collect()
    };
    for (label, statuses) in [
        (Some(l.decide.to_string()), &[DECIDE][..]),
        (text(lang, "ek_line_missing"), &[MISSING, REFUSED][..]),
        (Some(l.not_confirmed.to_string()), &[UNCONFIRMED][..]),
        (text(lang, "ek_line_not_talked"), &[NOT_TALKED][..]),
    ] {
        let items = labels(statuses);
        if let (Some(label), false) = (label, items.is_empty()) {
            return Some(format!("{label}{}{}", l.sep, items.join(" / ")));
        }
    }
    None
}

/// `summary` with its "to do" line (`label` then `sep`) set to `todo`; one is
/// added when it has none. A line the model wrote with other spacing, an
/// ASCII or full-width colon, or in bold counts as that line; a second one
/// goes. False when it already said so.
pub fn set_todo_line(summary: &mut String, label: &str, sep: &str, todo: &str) -> bool {
    let line = format!("{label}{sep}{todo}");
    let mut found = false;
    let mut out: Vec<String> = Vec::new();
    for l in summary.lines() {
        if todo_after(l, label).is_none() {
            out.push(l.to_string());
        } else if !found {
            found = true;
            out.push(line.clone());
        }
    }
    if !found {
        out.push(line);
    }
    let new = out.join("\n");
    if new == *summary {
        return false;
    }
    *summary = new;
    true
}

/// What `summary`'s "to do" line says, read as [set_todo_line] reads it.
pub fn todo_of(summary: &str, label: &str) -> Option<String> {
    summary.lines().find_map(|l| todo_after(l, label)).map(str::to_string)
}

/// A summary written again (`new`) after the result set its "to do" line
/// in `old`: the result's line stays (plan §6.2). False when `old` has none.
pub fn keep_todo_line(old: &str, new: &mut String, label: &str, sep: &str) -> bool {
    match todo_of(old, label) {
        Some(todo) => {
            set_todo_line(new, label, sep, &todo);
            true
        }
        None => false,
    }
}

/// The text after `label` and its colon when `line` is a "to do" line:
/// a list mark before it ("- ", "• ", "1. "), spaces and bold marks around
/// the label, its case and an ASCII or full-width colon do not matter.
fn todo_after<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let marks = |c: char| c.is_whitespace() || c == '*' || c == '_';
    let label = label.trim();
    if label.is_empty() {
        return None;
    }
    let s = line.trim_start();
    let s = s.strip_prefix(|c: char| matches!(c, '-' | '+' | '•' | '・' | '‧' | '·' | '–')).unwrap_or(s);
    let numbered = s.find(|c: char| !c.is_ascii_digit()).filter(|n| *n > 0).and_then(|n| s[n..].strip_prefix(|c: char| c == '.' || c == ')'));
    let s = numbered.unwrap_or(s).trim_start_matches(marks);
    let n = label.chars().count();
    let end = s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
    if s.chars().count() < n || s[..end].to_lowercase() != label.to_lowercase() {
        return None;
    }
    let rest = s[end..].trim_start_matches(marks);
    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('：'))?;
    Some(rest.trim_start_matches(marks).trim_end())
}

/// Reports of the summary model after the call kept, at most.
const MODEL_ITEMS_MAX: usize = 12;

/// What the summary model is asked for on a checklist besides its result
/// (plan §6.1): what the other side said on each detail they give that the
/// checklist has not heard yet (an answer with its question). Empty when
/// there is none.
pub fn model_items_ask(c: &Checklist) -> String {
    let open: Vec<String> = c
        .items
        .iter()
        .filter(|i| i.role == Role::Get && i.state == State::Open && !COMMITS.contains(&i.id.as_str()) && !c.private_item(&i.id))
        .map(|i| match i.owner.as_ref().map(|v| v.text.trim()).filter(|t| !t.is_empty()) {
            Some(q) => format!("- {} (the answer to: {q})", i.id),
            None => format!("- {}", i.id),
        })
        .collect();
    if open.is_empty() {
        return String::new();
    }
    format!(
        "\nAlso put \"items\" in the JSON: one {{\"item\": its code, \"value\": what the other side said, in their words, \"their_words\": their exact words in the transcript}} for each of these the other side said, none for one they did not say:\n{}\n",
        open.join("\n")
    )
}

/// The summary model's `items` after the call (plan §6.1): each `{item,
/// value, their_words}` on a detail the other side gives (not their yes) is
/// read by the evidence rules of a report made during the call
/// ([super::evidence::note]) against `dialogue`, on a copy, and takes only
/// that item from open to heard; nothing else in `c` changes. A value it
/// gives against one the checklist already has is returned as "label
/// value", for the owner to check: the checklist's stands.
/// `call`: the call's language, as the rules read it; `lang`: the owner's.
pub fn merge_model_items(c: &mut Checklist, items: &[Value], dialogue: &str, call: Lang, lang: Lang) -> Vec<String> {
    let said: Vec<(Side, &str)> = dialogue
        .lines()
        .filter_map(|l| l.strip_prefix("對方：").map(|t| (Side::Them, t)).or_else(|| l.strip_prefix("接聽：").map(|t| (Side::Ai, t))))
        .collect();
    let lines: Vec<Line<'_>> = said.iter().zip(1u64..).map(|((who, text), seq)| Line { seq, who: *who, text }).collect();
    let mut disputed = Vec::new();
    for m in items.iter().take(MODEL_ITEMS_MAX) {
        let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let (id, value) = (s("item"), s("value"));
        let Some(item) = c.item(&id) else { continue };
        if item.role != Role::Get || COMMITS.contains(&id.as_str()) || c.private_item(&id) || value.is_empty() {
            continue;
        }
        match item.state {
            State::Open => {
                // A time or a number is checked against their words by the
                // evidence rules; words alone must stand in them as said.
                if !super::evidence::fold(&value).chars().any(|ch| ch.is_ascii_digit()) && !in_their_turn(&lines, &value, &s("their_words")) {
                    continue;
                }
                let mut trial = c.clone();
                let args = serde_json::json!({"item": id, "event": "they_said", "value": value, "their_words": s("their_words")});
                let attempt = trial.attempt;
                super::evidence::note(&mut trial, attempt, &args, &lines, call);
                if let Some(after) = trial.item(&id).filter(|i| i.state == State::Heard).cloned() {
                    if let Some(i) = c.item_mut(&id) {
                        *i = after;
                    }
                }
            }
            State::Heard | State::Confirmed => {
                let theirs = super::evidence::fold(item.theirs.as_ref().map_or("", |v| v.text.as_str()));
                let model = super::evidence::fold(&value);
                if !theirs.is_empty() && !model.is_empty() && !theirs.contains(&model) && !model.contains(&theirs) {
                    let shown = c.redact_for_model(&crate::errands::take_graphemes(&value, super::state::QUOTE_MAX));
                    disputed.push(format!("{} {shown}", item_label(lang, &id)));
                }
            }
            _ => {}
        }
    }
    disputed
}

/// `value` stands, folded, in one turn of theirs (their lines with no line
/// of the AI's between them) that also holds `their_words`.
fn in_their_turn(lines: &[Line<'_>], value: &str, their_words: &str) -> bool {
    use super::evidence::fold;
    let value = fold(value);
    let quote: Vec<String> = their_words.split(['…', '⋯']).flat_map(|p| p.split("...")).map(fold).filter(|p| !p.is_empty()).collect();
    if value.is_empty() {
        return false;
    }
    let mut turns: Vec<String> = Vec::new();
    let mut theirs = false;
    for l in lines {
        match (l.who, theirs) {
            (Side::Them, true) => turns.last_mut().into_iter().for_each(|t| t.push_str(&fold(l.text))),
            (Side::Them, false) => turns.push(fold(l.text)),
            _ => {}
        }
        theirs = l.who == Side::Them;
    }
    turns.iter().any(|t| t.contains(&value) && quote.iter().all(|q| t.contains(q.as_str())))
}

/// The owner's words of a result-only key (`ek_out_*`, `ek_rv_*`).
pub fn words(lang: Lang, key: &str) -> Option<String> {
    text(lang, key)
}

/// The MCP form of the result table: item codes and where each stands, no
/// value (plan §6.2).
pub fn brief(lines: &[CheckLine]) -> Value {
    Value::Array(lines.iter().map(|l| serde_json::json!({"item": l.item, "status": l.status})).collect())
}

#[cfg(test)]
mod tests;
