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
//! - 6: anything else: not done.
//!
//! A value given only for this errand shows masked ([MASK]).

use chrono::{NaiveDateTime, TimeZone as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::locale::{self, Lang};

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

/// The result of `c` (plan §6.1), in `lang`.
pub fn compute(c: &Checklist, lang: Lang, w: &Where<'_>) -> Computed {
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
        k.reason = text(lang, "ek_out_full");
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
    // 3: waits on the owner.
    let decide = c.items.iter().any(|i| i.role == Role::Decide && matches!(i.state, State::Asked | State::Heard));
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
        k.event = event_of(c, lang, w);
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
    }
    k
}

/// Rule 4 of [compute]: the spec's `done` holds.
fn done_holds(c: &Checklist, commit: Option<&str>, committed: bool) -> bool {
    let d = &c.done;
    if d.accept.is_empty() && d.heard.is_empty() {
        return false;
    }
    let state = |id: &str| c.item(id).map(|i| i.state);
    let said = |id: &str| matches!(state(id), Some(State::Heard | State::Confirmed));
    let accept = d.accept.is_empty()
        || d.or_heard.iter().any(|id| said(id))
        || ((commit.is_none() || committed)
            && d.accept.iter().flatten().all(|id| c.item(id).is_none_or(|i| i.role != Role::Request || i.state == State::Confirmed)));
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
    let t = chrono::Utc.from_utc_datetime(&at).timestamp();
    let off = match v.norm.get("tz").and_then(Value::as_str) {
        Some(tz) => crate::errands::zone_offset(tz, w.number, w.home, t),
        None => None,
    };
    Some((at, off))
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

/// A calendar entry: only for a spec that keeps one, with its time confirmed
/// and placed on a known clock. Never the model's time.
fn event_of(c: &Checklist, lang: Lang, w: &Where<'_>) -> Option<(String, String)> {
    if !c.done.calendar {
        return None;
    }
    let item = c.items.iter().find(|i| i.role == Role::Request && i.state == State::Confirmed && matches!(i.ty, ValueType::Datetime))?;
    let val = item.theirs.as_ref().filter(|v| !v.norm.is_null()).or(item.owner.as_ref())?;
    let (at, off) = wall_time(val, w)?;
    let start = off?.from_local_datetime(&at).single()?.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let kind = spec_label(c, lang);
    let title = [kind.as_str(), w.who.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    Some((start, title))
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
/// added when it has none. False when it already said so.
pub fn set_todo_line(summary: &mut String, label: &str, sep: &str, todo: &str) -> bool {
    let head = format!("{label}{sep}");
    let line = format!("{head}{todo}");
    let mut found = false;
    let mut out: Vec<String> = Vec::new();
    for l in summary.lines() {
        if !found && l.trim_start().starts_with(&head) {
            found = true;
            out.push(line.clone());
        } else {
            out.push(l.to_string());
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
