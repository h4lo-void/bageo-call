// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the call hears of the checklist (plan §5.1, §5.2, §5.7, §5.8): the
//! `[CHECKLIST]` part of the script in place of `[AUTHORIZED DETAILS]`, the
//! `note_item` declaration, the note after the connection switched and the
//! one when the AI closes with something still open. English, like the rest
//! of the script; the words in the call's language come from the model.
//!
//! The owner's values are written in so the AI can say them when asked. An
//! identity document number is not: the AI asks for it with `ask_owner`.
//! One the owner did not give for this errand is not asked for at all: they
//! are told the owner checks it with them directly later (plan §14.0).

use serde_json::{json, Value};

use super::build::spec_of;
use super::data::spec;
use super::state::{Checklist, ItemState, State};
use super::{Need, Role};

crate::prompt_book::prompt_texts! {
    /// The `[CHECKLIST]` part of the script ([prompt_block]).
    EN_CHECKLIST_HEAD = "en/errands_checklist_head";
    EN_CHECKLIST_AGREE = "en/errands_checklist_agree";
    EN_CHECKLIST_RANGE = "en/errands_checklist_range";
    EN_CHECKLIST_GIVE = "en/errands_checklist_give";
    EN_CHECKLIST_GIVE_OWNER = "en/errands_checklist_give_owner";
    EN_CHECKLIST_ON_ASK = "en/errands_checklist_on_ask";
    EN_CHECKLIST_ON_ASK_OWNER = "en/errands_checklist_on_ask_owner";
    EN_CHECKLIST_ID_LATER = "en/errands_checklist_id_later";
    EN_CHECKLIST_ID_LATER_OWNER = "en/errands_checklist_id_later_owner";
    EN_CHECKLIST_NOT_GIVEN = "en/errands_checklist_not_given";
    EN_CHECKLIST_NOT_GIVEN_OWNER = "en/errands_checklist_not_given_owner";
    EN_CHECKLIST_DECIDE = "en/errands_checklist_decide";
    EN_CHECKLIST_DECIDE_OWNER = "en/errands_checklist_decide_owner";
    EN_CHECKLIST_DECIDED = "en/errands_checklist_decided";
    EN_CHECKLIST_DECIDED_OWNER = "en/errands_checklist_decided_owner";
    EN_CHECKLIST_LEARN = "en/errands_checklist_learn";
    EN_CHECKLIST_WORTH = "en/errands_checklist_worth";
    /// Locked like every errand text (plan §5.1 left it open; the book locks all `errands_*`).
    EN_CHECKLIST_NOTE_RULE = "en/errands_checklist_note_rule";
    /// The `note_item` declaration ([note_item_declaration]) and `ask_owner`'s `item`.
    EN_CHECKLIST_TOOL_NOTE = "en/errands_checklist_tool_note";
    EN_CHECKLIST_TOOL_VALUE = "en/errands_checklist_tool_value";
    EN_CHECKLIST_TOOL_NORM = "en/errands_checklist_tool_norm";
    EN_CHECKLIST_TOOL_WORDS = "en/errands_checklist_tool_words";
    EN_CHECKLIST_TOOL_ITEM = "en/errands_checklist_tool_item";
    /// The notes during the call ([before_bye], [status_note]).
    EN_CHECKLIST_BEFORE_BYE = "en/errands_checklist_before_bye";
    EN_CHECKLIST_STATUS = "en/errands_checklist_status";
    EN_CHECKLIST_NONE = "en/errands_checklist_none";
    /// The owner's other answers for this call ([ScriptCtx::extra]).
    EN_CHECKLIST_EXTRA = "en/errands_checklist_extra";
    EN_CHECKLIST_EXTRA_OWNER = "en/errands_checklist_extra_owner";
    /// `ask_owner` answered at once ([super::ask]).
    pub(super) EN_CHECKLIST_GIVEN = "en/errands_checklist_given";
    pub(super) EN_CHECKLIST_GIVEN_OWNER = "en/errands_checklist_given_owner";
    pub(super) EN_CHECKLIST_ID_ONCE = "en/errands_checklist_id_once";
    pub(super) EN_CHECKLIST_ID_SAID = "en/errands_checklist_id_said";
    pub(super) EN_CHECKLIST_ID_SAID_OWNER = "en/errands_checklist_id_said_owner";
    pub(super) EN_CHECKLIST_ID_NONE = "en/errands_checklist_id_none";
    pub(super) EN_CHECKLIST_ID_NONE_OWNER = "en/errands_checklist_id_none_owner";
    pub(super) EN_CHECKLIST_REFUSED = "en/errands_checklist_refused";
    pub(super) EN_CHECKLIST_REFUSED_OWNER = "en/errands_checklist_refused_owner";
    pub(super) EN_CHECKLIST_TERMS_MOVED = "en/errands_checklist_terms_moved";
    pub(super) EN_CHECKLIST_TERMS_MOVED_OWNER = "en/errands_checklist_terms_moved_owner";
    pub(super) EN_CHECKLIST_TERMS_UNCLEAR = "en/errands_checklist_terms_unclear";
    pub(super) EN_CHECKLIST_TERMS_UNCLEAR_OWNER = "en/errands_checklist_terms_unclear_owner";
    pub(super) EN_CHECKLIST_QUEUED = "en/errands_checklist_queued";
    pub(super) EN_CHECKLIST_QUEUED_OWNER = "en/errands_checklist_queued_owner";
    pub(super) EN_CHECKLIST_SAME = "en/errands_checklist_same";
    pub(super) EN_CHECKLIST_SAME_OWNER = "en/errands_checklist_same_owner";
    /// The notes of a question the program asked itself.
    pub(super) EN_CHECKLIST_AUTO_ASKED = "en/errands_checklist_auto_asked";
    pub(super) EN_CHECKLIST_AUTO_ASKED_OWNER = "en/errands_checklist_auto_asked_owner";
    pub(super) EN_CHECKLIST_AUTO_UNREACHED = "en/errands_checklist_auto_unreached";
    pub(super) EN_CHECKLIST_AUTO_UNREACHED_OWNER = "en/errands_checklist_auto_unreached_owner";
    /// The notes after the AI's turn ([super::detect]).
    pub(super) EN_CHECKLIST_NUMBER_FIX = "en/errands_checklist_number_fix";
    pub(super) EN_CHECKLIST_NUMBER_FIX_OWNER = "en/errands_checklist_number_fix_owner";
    pub(super) EN_CHECKLIST_ROLE_SWAP = "en/errands_checklist_role_swap";
    pub(super) EN_CHECKLIST_ROLE_SWAP_OWNER = "en/errands_checklist_role_swap_owner";
    /// Pickup orders: do not place the same order twice.
    EN_CHECKLIST_SHOP_ORDER = "en/errands_checklist_shop_order";
}

/// The function the model reports what it heard with.
pub const NOTE_ITEM: &str = "note_item";

/// What a `note_item` call reports.
pub const NOTE_EVENTS: [&str; 6] = ["they_agreed", "they_declined", "they_said", "they_offered", "they_asked", "i_gave"];

/// Characters of the `[CHECKLIST]` part, its fixed rules about details and
/// their side left out (the script had those before the checklist too).
pub const BLOCK_MAX: usize = 1200;

/// Characters of one value of the owner's in the script.
const VALUE_MAX: usize = 80;

/// What the script says of the call's sides, as the rest of the script says it.
pub struct ScriptCtx<'a> {
    /// The owner as the script names them.
    pub owner: &'a str,
    /// The AI speaks as the owner.
    pub as_owner: bool,
    /// What the AI says when the owner cannot be asked now.
    pub get_back: &'a str,
    /// The owner's own words added to the errand that fill no item (its
    /// `note` answer): given with their details, as the old list gave it.
    pub note: &'a str,
    /// The owner's other answers for this errand that are no item of the
    /// spec, as (label, value) ([extra_answers]): on a line of their own.
    pub extra: &'a [(String, String)],
}

/// The owner's answers the script carries on the "also from the owner" line:
/// every one that is no item of `c`, not the note (on the details line) and
/// not one given for this errand only (an address, a birth date, an ID
/// number: those are items, or not said at all). In the order of the
/// details' labels, then the rest; labelled like the old details list.
pub fn extra_answers(c: &Checklist, answers: &[(String, String)]) -> Vec<(String, String)> {
    let private = super::each_time_ids();
    let skip = |k: &str| k == "note" || k == ID_NUMBER || c.item(k).is_some() || c.private_item(k) || private.iter().any(|p| p == k);
    let label = |k: &str| crate::preflight::detail_labels().find(|(key, _)| *key == k).map_or_else(|| k.replace('_', " "), |(_, l)| l.to_string());
    let mut keys: Vec<&str> = crate::preflight::detail_labels().map(|(k, _)| k).collect();
    keys.extend(answers.iter().map(|(k, _)| k.as_str()).filter(|k| !crate::preflight::detail_labels().any(|(d, _)| d == *k)));
    let mut out = Vec::new();
    for k in keys {
        if skip(k) || out.iter().any(|(key, _): &(String, String)| key == k) {
            continue;
        }
        if let Some((_, v)) = answers.iter().find(|(key, v)| key == k && !v.trim().is_empty()) {
            out.push((k.to_string(), v.clone()));
        }
    }
    out.into_iter().map(|(k, v)| (label(&k), v)).collect()
}

/// What the script calls item `id` of `c`: the spec's words for the model.
pub fn item_words(c: &Checklist, id: &str) -> String {
    Labels::of(c).get(id)
}

/// The item names each function takes on this call ([tool_items]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolItems {
    /// `note_item`'s `item`: every item, then `other`.
    pub note: Vec<String>,
    /// `ask_owner`'s `item`: what the owner gives or decides, then `other`.
    pub ask: Vec<String>,
}

/// The names `note_item` and `ask_owner` take for `c`. An identity document
/// number the owner did not give is not asked for ([id_later]).
pub fn tool_items(c: &Checklist) -> ToolItems {
    let other = || std::iter::once("other".to_string());
    let note = c.items.iter().map(|i| i.id.clone()).chain(other()).collect();
    let ask = c.items.iter().filter(|i| matches!(i.role, Role::Give | Role::Decide) && !id_later(i)).map(|i| i.id.clone()).chain(other()).collect();
    ToolItems { note, ask }
}

const ID_NUMBER: &str = "id_number";

/// An identity document number the owner did not give for this errand: not
/// asked for; when they ask, the owner checks it with them later (plan §14.0).
fn id_later(item: &ItemState) -> bool {
    item.id == ID_NUMBER && item.owner.as_ref().is_none_or(|v| v.text.trim().is_empty())
}

/// The script for a model that refused `NON_BLOCKING`: without the line
/// that has the AI call `note_item`, which is not declared then.
pub fn without_note_item(script: &str) -> String {
    script.replace(&format!("\n{}", &*EN_CHECKLIST_NOTE_RULE.get()), "")
}

/// The `note_item` declaration: `NON_BLOCKING`, answered `SILENT`
/// ([note_item_response]).
pub fn note_item_declaration(items: &ToolItems) -> Value {
    json!({
        "name": NOTE_ITEM,
        "behavior": "NON_BLOCKING",
        "description": EN_CHECKLIST_TOOL_NOTE.get(),
        "parameters": {
            "type": "OBJECT",
            "properties": {
                "item": { "type": "STRING", "enum": items.note },
                "event": { "type": "STRING", "enum": NOTE_EVENTS },
                "value": { "type": "STRING", "description": EN_CHECKLIST_TOOL_VALUE.get() },
                "norm": { "type": "STRING", "description": EN_CHECKLIST_TOOL_NORM.get() },
                "their_words": { "type": "STRING", "description": EN_CHECKLIST_TOOL_WORDS.get() }
            },
            "required": ["item", "event"]
        }
    })
}

/// `ask_owner`'s `item` parameter.
pub fn ask_item_property(items: &ToolItems) -> Value {
    json!({ "type": "STRING", "enum": items.ask, "description": EN_CHECKLIST_TOOL_ITEM.get() })
}

/// The answer to one `note_item` call: silent, the model says nothing for it.
pub fn note_item_response(id: &str, response: Value) -> Value {
    crate::gemini_live::tools::function_response(id, NOTE_ITEM, response, Some("SILENT"))
}

/// What the script names an item by: the spec's words for the model, else
/// its id. `short`: by its id only, when the block does not fit otherwise.
struct Labels(Vec<(String, String)>, bool);

impl Labels {
    fn of(c: &Checklist) -> Self {
        let words = spec_of(&c.spec).and_then(spec).map(|r| r.items.into_iter().map(|i| (i.id, i.model)).collect()).unwrap_or_default();
        Labels(words, false)
    }

    fn get(&self, id: &str) -> String {
        match self.0.iter().find(|(i, m)| i == id && !m.trim().is_empty()).filter(|_| !self.1) {
            Some((_, m)) => crate::errands::prompt_safe(m, VALUE_MAX),
            None => id.replace('_', " "),
        }
    }

    /// The label with the item's name `ask_owner` takes.
    fn named(&self, id: &str) -> String {
        if self.1 {
            return format!("({id})");
        }
        format!("{} ({id})", self.get(id))
    }
}

/// The owner's value of `item` as the script writes it: their words, with the
/// day and time read from them when those are not in the words.
fn value_of(item: &ItemState, max: usize) -> Option<String> {
    let owner = item.owner.as_ref()?;
    let mut text = crate::errands::prompt_safe(&owner.text, max);
    if text.is_empty() {
        return None;
    }
    let read = owner.norm.get("local").and_then(Value::as_str).map(|l| l.replace('T', " "));
    if let Some(read) = read.filter(|r| !text.contains(r.as_str())) {
        text = format!("{text} ({read})");
    }
    if let Some(both) = owner.norm.get("candidates").and_then(Value::as_array) {
        let both: Vec<&str> = both.iter().filter_map(Value::as_str).collect();
        if !both.is_empty() {
            text = format!("{text} ({})", both.join(" / "));
        }
    }
    if let Some(range) = item.range.as_ref().map(|r| crate::errands::prompt_safe(&r.text, max)).filter(|r| !r.is_empty()) {
        text = EN_CHECKLIST_RANGE.fill(&[("value", &text), ("range", &range)]);
    }
    Some(text)
}

fn is_commit(id: &str) -> bool {
    matches!(id, "accepted" | "cancel_ok" | "held")
}

/// The lines of the block, each kept apart so the long ones can go first.
struct Parts {
    agree: Vec<String>,
    give: Vec<String>,
    /// Given details asked only when they ask: cut before what must stay.
    give_if_asked: Vec<String>,
    on_ask: Vec<String>,
    /// Not given and not asked for ([id_later]).
    id_later: Vec<String>,
    not_given: Vec<String>,
    decide: Vec<String>,
    decided: Vec<String>,
    learn: Vec<String>,
    worth: Vec<String>,
    /// The owner's other answers ([ScriptCtx::extra]).
    extra: Vec<String>,
}

fn parts(c: &Checklist, labels: &Labels, max: usize, note: &str, extra: &[(String, String)]) -> Parts {
    let mut p = Parts {
        agree: Vec::new(),
        give: Vec::new(),
        give_if_asked: Vec::new(),
        on_ask: Vec::new(),
        id_later: Vec::new(),
        not_given: Vec::new(),
        decide: Vec::new(),
        decided: Vec::new(),
        learn: Vec::new(),
        worth: Vec::new(),
        extra: Vec::new(),
    };
    for item in &c.items {
        let label = labels.get(&item.id);
        match item.role {
            Role::Request => match value_of(item, max) {
                Some(v) => p.agree.push(format!("{label}: {v}")),
                None if matches!(item.need, Need::BeforeDial | Need::Required) => p.agree.push(label),
                None => {}
            },
            Role::Give if id_later(item) => p.id_later.push(labels.get(&item.id)),
            Role::Give if item.id == ID_NUMBER => p.on_ask.push(labels.named(&item.id)),
            Role::Give => match value_of(item, max) {
                Some(v) if matches!(item.need, Need::IfAsked | Need::Optional) => p.give_if_asked.push(format!("{label}: {v}")),
                Some(v) => p.give.push(format!("{label}: {v}")),
                None => p.not_given.push(labels.named(&item.id)),
            },
            Role::Decide => match value_of(item, max) {
                Some(v) => p.decided.push(format!("{label}: {v}")),
                None => p.decide.push(labels.named(&item.id)),
            },
            Role::Get if is_commit(&item.id) => {}
            Role::Get if item.need == Need::Optional => p.worth.push(label),
            Role::Get => p.learn.push(label),
        }
    }
    // As long as the old list let a note be (120 at [VALUE_MAX]), shortened with the values.
    let note = crate::errands::prompt_safe(note, max.saturating_mul(3) / 2);
    if !note.is_empty() {
        let label = crate::preflight::detail_labels().find(|(k, _)| *k == "note").map_or("note", |(_, l)| l);
        p.give.push(format!("{label}: {note}"));
    }
    for (label, value) in extra {
        let value = crate::errands::prompt_safe(value, max);
        if !value.is_empty() {
            p.extra.push(format!("{}: {value}", crate::errands::prompt_safe(label, max)));
        }
    }
    if p.agree.is_empty() {
        if let Some(commit) = c.commit_item() {
            p.agree.push(labels.get(commit));
        }
    }
    p
}

/// How much of the block is cut to fit [BLOCK_MAX].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    Nothing,
    Worth,
    WorthAndIfAsked,
    /// Only what always stays: what they must agree to, what the owner did
    /// not give or gives only once asked, and what only the owner decides.
    OnlyMust,
}

/// Characters of the owner's name in the block, when it does not fit with
/// all of it (a name of hundreds of letters, written in every line).
const OWNER_SHORT: [usize; 2] = [40, 16];

fn render(p: &Parts, s: &ScriptCtx<'_>, cut: Cut, owner_max: usize) -> String {
    let owner: String = s.owner.chars().take(owner_max).collect::<String>().trim_end().to_string();
    let mut out = EN_CHECKLIST_HEAD.get().to_string();
    let mut line = |text: &crate::prompt_book::Text, items: &[String]| {
        if !items.is_empty() {
            out.push('\n');
            out.push_str(&text.fill(&[("owner", &owner), ("items", &items.join("; "))]));
        }
    };
    let must = cut == Cut::OnlyMust;
    line(&EN_CHECKLIST_AGREE, &p.agree);
    let mut give = if must { Vec::new() } else { p.give.clone() };
    if cut == Cut::Nothing || cut == Cut::Worth {
        give.extend(p.give_if_asked.iter().cloned());
    }
    line(if s.as_owner { &EN_CHECKLIST_GIVE_OWNER } else { &EN_CHECKLIST_GIVE }, &give);
    if !must {
        line(if s.as_owner { &EN_CHECKLIST_EXTRA_OWNER } else { &EN_CHECKLIST_EXTRA }, &p.extra);
    }
    line(if s.as_owner { &EN_CHECKLIST_ON_ASK_OWNER } else { &EN_CHECKLIST_ON_ASK }, &p.on_ask);
    line(if s.as_owner { &EN_CHECKLIST_ID_LATER_OWNER } else { &EN_CHECKLIST_ID_LATER }, &p.id_later);
    line(if s.as_owner { &EN_CHECKLIST_NOT_GIVEN_OWNER } else { &EN_CHECKLIST_NOT_GIVEN }, &p.not_given);
    line(if s.as_owner { &EN_CHECKLIST_DECIDE_OWNER } else { &EN_CHECKLIST_DECIDE }, &p.decide);
    if !must {
        line(if s.as_owner { &EN_CHECKLIST_DECIDED_OWNER } else { &EN_CHECKLIST_DECIDED }, &p.decided);
        line(&EN_CHECKLIST_LEARN, &p.learn);
    }
    if cut == Cut::Nothing {
        line(&EN_CHECKLIST_WORTH, &p.worth);
    }
    out.push('\n');
    out.push_str(&EN_CHECKLIST_NOTE_RULE.get());
    out
}

/// A block still over [BLOCK_MAX] with only what always stays: every line
/// after the head cut to an equal share of the room, so each one is still
/// there and begins as it does; the head and the rule stay whole.
fn fit_lines(block: &str) -> String {
    let rule = EN_CHECKLIST_NOTE_RULE.get();
    let body = block.strip_suffix(&*rule).unwrap_or(block).trim_end();
    let mut lines = body.lines();
    let head = lines.next().unwrap_or("");
    let rest: Vec<&str> = lines.collect();
    let fixed = head.chars().count() + rest.len() + 1 + rule.chars().count();
    let share = BLOCK_MAX.saturating_sub(fixed) / rest.len().max(1);
    let mut out = head.to_string();
    for l in rest {
        out.push('\n');
        out.push_str(l.chars().take(share).collect::<String>().trim_end());
    }
    out.push('\n');
    out.push_str(&rule);
    out
}

/// The `[CHECKLIST]` part, at most [BLOCK_MAX] characters before its fixed
/// rules: what they may offer goes first, then the details the owner gave
/// that are said only when asked, then long values are shortened, then the
/// items are named by their ids, then the owner's name is shortened, then
/// the rest of what is not needed goes (details to give, choices made, what
/// to find out). What they must agree to, what the owner did not give and
/// what only the owner decides always stay: a block still too long has each
/// of its lines shortened, never one left out ([fit_lines]).
pub fn prompt_block(c: &Checklist, s: &ScriptCtx<'_>) -> String {
    let mut labels = Labels::of(c);
    let mut block = String::new();
    let all = usize::MAX;
    let steps = [
        (false, VALUE_MAX, Cut::Nothing, all),
        (false, VALUE_MAX, Cut::Worth, all),
        (false, VALUE_MAX, Cut::WorthAndIfAsked, all),
        (false, VALUE_MAX / 2, Cut::WorthAndIfAsked, all),
        (false, VALUE_MAX / 4, Cut::WorthAndIfAsked, all),
        (false, VALUE_MAX / 8, Cut::WorthAndIfAsked, all),
        (true, VALUE_MAX / 8, Cut::WorthAndIfAsked, all),
        (true, VALUE_MAX / 8, Cut::WorthAndIfAsked, OWNER_SHORT[0]),
        (true, VALUE_MAX / 8, Cut::WorthAndIfAsked, OWNER_SHORT[1]),
        (true, VALUE_MAX / 8, Cut::OnlyMust, OWNER_SHORT[1]),
    ];
    for (short, max, cut, owner_max) in steps {
        labels.1 = short;
        block = render(&parts(c, &labels, max, s.note, s.extra), s, cut, owner_max);
        if block.chars().count() <= BLOCK_MAX {
            break;
        }
    }
    if block.chars().count() > BLOCK_MAX {
        block = fit_lines(&block);
    }
    let owner = s.owner;
    let get_back = s.get_back;
    block.push('\n');
    block.push_str(&crate::errands::EN_ERRANDS_DETAILS_RULE.fill(&[("owner", &owner), ("get_back", &get_back)]));
    if c.spec == "shop_order.order" {
        block.push('\n');
        block.push_str(&EN_CHECKLIST_SHOP_ORDER.get());
    }
    block.push('\n');
    block.push_str(&crate::errands::EN_ERRANDS_THEIR_SIDE.get());
    block
}

/// Settled: confirmed, or (for what they only need to say) heard.
fn settled(item: &ItemState, heard_is_enough: bool) -> bool {
    matches!(item.state, State::Confirmed | State::Declined) || (heard_is_enough && item.state == State::Heard)
}

/// What the spec still needs from them, by label: the requests of a plan
/// they have not settled (or its yes, with no request), and what they only
/// need to say and have not said.
fn unsettled(c: &Checklist, labels: &Labels) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let or_heard = c.done.or_heard.iter().any(|id| c.item(id).is_some_and(|i| settled(i, true)));
    let commit_open = c.commit_item().and_then(|id| c.item(id)).is_some_and(|i| !settled(i, false));
    if !c.done.accept.is_empty() && commit_open && !or_heard {
        let mut ids: Vec<&str> = Vec::new();
        for id in c.done.accept.iter().flatten() {
            if c.item(id).is_some_and(|i| i.role == Role::Request && !settled(i, false)) && !ids.contains(&id.as_str()) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            ids.extend(c.commit_item());
        }
        out.extend(ids.into_iter().map(|id| labels.get(id)));
    }
    for id in &c.done.heard {
        if c.item(id).is_some_and(|i| !settled(i, true)) {
            let label = labels.get(id);
            if !out.contains(&label) {
                out.push(label);
            }
        }
    }
    out
}

/// The note when the AI starts to close with something still open (plan
/// §5.7), or None when nothing is.
pub fn before_bye(c: &Checklist) -> Option<String> {
    let open = unsettled(c, &Labels::of(c));
    if open.is_empty() {
        return None;
    }
    Some(EN_CHECKLIST_BEFORE_BYE.fill(&[("items", &open.join("; ")), ("call_language", &crate::errands::CALL_LANGUAGE)]))
}

/// Where the checklist stands, for the note after the connection switched
/// (plan §5.8). None when there is nothing to say.
pub fn status_note(c: &Checklist) -> Option<String> {
    let labels = Labels::of(c);
    let done: Vec<String> = c.items.iter().filter(|i| i.state == State::Confirmed && !is_commit(&i.id)).map(|i| labels.get(&i.id)).collect();
    let open = unsettled(c, &labels);
    if done.is_empty() && open.is_empty() {
        return None;
    }
    let none = EN_CHECKLIST_NONE.get();
    let list = |v: &[String]| if v.is_empty() { none.to_string() } else { v.join("; ") };
    Some(EN_CHECKLIST_STATUS.fill(&[("settled", &list(&done)), ("open", &list(&open))]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errands::checklist::{build, OwnerFacts, SpecId, Val};
    use crate::locale::Lang;
    use std::collections::BTreeMap;

    fn ctx(as_owner: bool) -> ScriptCtx<'static> {
        ScriptCtx { owner: "Wang", as_owner, get_back: "that Wang will get back to them", note: "", extra: &[] }
    }

    fn val(text: &str, norm: Value) -> Val {
        Val { text: text.into(), norm }
    }

    fn book() -> Checklist {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
        c.item_mut("time").unwrap().set_owner(val("明天 19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
        c.item_mut("time").unwrap().range = Some(val("19:00-20:00", json!({"from": "19:00", "to": "20:00"})));
        c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
        c.item_mut("name").unwrap().set_owner(val("Wang", json!({"text": "Wang"})), "task");
        c.item_mut("phone").unwrap().set_owner(val("0912345678", json!("+886912345678")), "answers");
        c
    }

    fn head(block: &str) -> &str {
        let rule = crate::errands::EN_ERRANDS_DETAILS_RULE.get();
        let cut = rule.split('{').next().unwrap_or("").to_string();
        block[..block.find(&cut).unwrap_or(block.len())].trim_end()
    }

    #[test]
    fn checklist_prompt_block_names_every_part() {
        let block = prompt_block(&book(), &ctx(false));
        assert!(block.starts_with("[CHECKLIST]"), "{block}");
        assert!(block.contains("明天 19:00 (2026-12-16 19:00)"), "{block}");
        assert!(block.contains("19:00-20:00"), "{block}");
        assert!(block.contains("0912345678"), "the owner's number is there to say: {block}");
        assert!(block.contains("(allergy)"), "{block}");
        assert!(block.contains("(deposit)"), "{block}");
        assert!(block.contains("note_item"), "{block}");
        assert!(block.contains("[THEIR SIDE]"), "{block}");
        assert!(!block.contains("{owner}") && !block.contains("{items}"), "{block}");
        assert!(head(&block).chars().count() <= BLOCK_MAX);
        let mine = prompt_block(&book(), &ctx(true));
        assert!(mine.contains("Your details"), "{mine}");
        assert_ne!(mine, block);
    }

    /// Every spec the pack has, both identities, with long values, ranges
    /// and a long name for the owner: within the length, and what must stay
    /// stays (by its words, or by its name when the words do not fit).
    #[test]
    fn checklist_prompt_block_fits_and_keeps_what_must_stay() {
        let long = "x".repeat(300);
        let owner = "Wang Xiaoming of the Wang family, 12F".repeat(2);
        let mut checked = 0;
        let mut longest = (String::new(), 0);
        for (place, action) in bageo_packs::errand_spec::spec_ids() {
            let Some(r) = spec(SpecId { place, action }) else { continue };
            for fill in [0, 1, 2] {
                let mut c = Checklist::from_spec(&r);
                for item in c.items.iter_mut().filter(|i| i.role != Role::Get) {
                    if fill == 2 || (fill == 1 && item.id.len() % 2 == 0) {
                        item.set_owner(val(&long, Value::Null), "answers");
                        if item.role == Role::Request {
                            item.range = Some(val(&long, Value::Null));
                        }
                    }
                }
                for as_owner in [false, true] {
                    for name in ["Wang", owner.as_str()] {
                        let s = ScriptCtx { owner: name, as_owner, get_back: "that they will get back to them", note: "", extra: &[] };
                        let block = prompt_block(&c, &s);
                        let top = head(&block);
                        let n = top.chars().count();
                        assert!(n <= BLOCK_MAX, "{place}.{action}: {n}");
                        if n > longest.1 {
                            longest = (format!("{place}.{action} fill={fill} owner={as_owner} name={}", name.len()), n);
                        }
                        let labels = Labels::of(&c);
                        for item in &c.items {
                            let must = match item.role {
                                Role::Request => item.owner.is_some() || matches!(item.need, Need::BeforeDial | Need::Required),
                                Role::Give | Role::Decide => item.owner.is_none(),
                                Role::Get => false,
                            };
                            if must {
                                let named = top.contains(&labels.get(&item.id)) || top.contains(&item.id.replace('_', " ")) || top.contains(&format!("({})", item.id));
                                assert!(named, "{place}.{action} {}: {top}", item.id);
                            }
                        }
                        assert!(top.ends_with(&*EN_CHECKLIST_NOTE_RULE.get()), "{top}");
                        checked += 1;
                    }
                }
            }
        }
        eprintln!("CHECKLIST_PROMPT longest {} = {}", longest.0, longest.1);
        assert!(checked >= 8, "{checked}");
        // A name of hundreds of letters: cut at the length, its rule kept.
        let c = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book"));
        let huge = "W".repeat(2000);
        let top = prompt_block(&c, &ScriptCtx { owner: &huge, as_owner: false, get_back: "later", note: "", extra: &[] });
        let top = head(&top);
        assert!(top.chars().count() <= BLOCK_MAX && top.ends_with(&*EN_CHECKLIST_NOTE_RULE.get()), "{}", top.chars().count());
    }

    /// What always stays is there whole however long the owner's name and
    /// values are (review rv_e15b_p2: a 150-letter name cut the "only the
    /// owner decides" line off): each kept line begins and ends as written.
    #[test]
    fn checklist_prompt_block_long_owner_keeps_every_must_line() {
        let long = "x".repeat(300);
        for (place, action) in bageo_packs::errand_spec::spec_ids() {
            let Some(r) = spec(SpecId { place, action }) else { continue };
            for fill in [0, 1, 2] {
                let mut c = Checklist::from_spec(&r);
                for item in c.items.iter_mut().filter(|i| i.role != Role::Get) {
                    if fill == 2 || (fill == 1 && item.id.len() % 2 == 0) {
                        item.set_owner(val(&long, Value::Null), "answers");
                        if item.role == Role::Request {
                            item.range = Some(val(&long, Value::Null));
                        }
                    }
                }
                for as_owner in [false, true] {
                    for n in [74, 120, 150, 400, 2000] {
                        let name = "W".repeat(n);
                        let block = prompt_block(&c, &ScriptCtx { owner: &name, as_owner, get_back: "later", note: "", extra: &[] });
                        let top = head(&block);
                        assert!(top.chars().count() <= BLOCK_MAX, "{place}.{action} fill={fill} name={n}: {}", top.chars().count());
                        let p = parts(&c, &Labels::of(&c), VALUE_MAX, "", &[]);
                        let musts = [
                            (!p.agree.is_empty(), EN_CHECKLIST_AGREE.get()),
                            (!p.not_given.is_empty(), if as_owner { EN_CHECKLIST_NOT_GIVEN_OWNER.get() } else { EN_CHECKLIST_NOT_GIVEN.get() }),
                            (!p.decide.is_empty(), if as_owner { EN_CHECKLIST_DECIDE_OWNER.get() } else { EN_CHECKLIST_DECIDE.get() }),
                            (!p.id_later.is_empty(), if as_owner { EN_CHECKLIST_ID_LATER_OWNER.get() } else { EN_CHECKLIST_ID_LATER.get() }),
                        ];
                        for (_, text) in musts.iter().filter(|(present, _)| *present) {
                            let lead = text.split('{').next().unwrap_or("");
                            let tail = text.rsplit('}').next().unwrap_or("");
                            let whole = top.lines().any(|l| l.starts_with(lead) && l.ends_with(tail));
                            assert!(whole, "{place}.{action} fill={fill} name={n} owner={as_owner}: no whole {lead:?} line in {top}");
                        }
                        assert!(top.ends_with(&*EN_CHECKLIST_NOTE_RULE.get()), "{top}");
                    }
                }
            }
        }
        // The reviewer's case: clinic.book, long values, a 150-letter name.
        let r = spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book");
        let mut c = Checklist::from_spec(&r);
        for item in c.items.iter_mut().filter(|i| i.role == Role::Request) {
            item.set_owner(val(&long, Value::Null), "answers");
        }
        let name = "N".repeat(150);
        let top = prompt_block(&c, &ScriptCtx { owner: &name, as_owner: false, get_back: "later", note: "", extra: &[] });
        let top = head(&top);
        let decide = EN_CHECKLIST_DECIDE.get();
        let has_decide = top.lines().any(|l| l.starts_with(decide.split('{').next().unwrap_or("")));
        eprintln!("CHECKLIST_PROMPT rv_e15b_p2 name_len=150 top_chars={} has_decide={has_decide}", top.chars().count());
        assert!(has_decide, "{top}");
    }

    /// The owner's answers that are no item of the spec (an allergy for a
    /// clinic, other times for a table) go on a line of their own; an item's
    /// answer, the note, and a detail given for this errand only never do.
    #[test]
    fn checklist_prompt_extra_answers_line() {
        let a = |pairs: &[(&str, &str)]| -> Vec<(String, String)> { pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        let answers = a(&[
            ("backup", "20:00 也可以"),
            ("note", "靠窗"),
            ("allergy", "花生"),
            ("birth_date", "1990-01-02"),
            ("address", "台北市信義路"),
            ("id_number", "SYNTH-ID-9K2"),
            ("budget", "  "),
            ("custom_x", "請帶健保卡"),
        ]);
        let clinic = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book"));
        let extra = extra_answers(&clinic, &answers);
        let keys: Vec<&str> = extra.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["backup", "allergies", "custom x"], "{extra:?}");
        for as_owner in [false, true] {
            let s = ScriptCtx { owner: "Wang", as_owner, get_back: "later", note: "靠窗", extra: &extra };
            let block = prompt_block(&clinic, &s);
            let lead = if as_owner { EN_CHECKLIST_EXTRA_OWNER.get() } else { EN_CHECKLIST_EXTRA.get() };
            let lead = lead.split('{').next().unwrap_or("").to_string();
            let line = block.lines().find(|l| l.starts_with(&lead)).unwrap_or_else(|| panic!("{block}"));
            assert!(line.contains("allergies: 花生") && line.contains("backup: 20:00 也可以") && line.contains("請帶健保卡"), "{line}");
            assert!(!block.contains("台北市") && !block.contains("SYNTH-ID-9K2") && !block.contains("1990-01-02"), "{block}");
            assert_eq!(block.matches("靠窗").count(), 1, "the note once, on the details line: {block}");
            assert!(head(&block).chars().count() <= BLOCK_MAX);
        }
        // restaurant.book has an allergy item: its answer is that item's, not on the line.
        let extra = extra_answers(&book(), &answers);
        assert!(!extra.iter().any(|(k, _)| k == "allergies"), "{extra:?}");
        assert!(extra.iter().any(|(k, _)| k == "backup"), "{extra:?}");
        // Nothing else to say: no line.
        let block = prompt_block(&book(), &ctx(false));
        assert!(!block.contains(EN_CHECKLIST_EXTRA.get().split('{').next().unwrap_or("")), "{block}");
    }

    /// The last resort keeps every line and both ends of the block.
    #[test]
    fn checklist_prompt_fit_lines_keeps_every_line() {
        let rule = EN_CHECKLIST_NOTE_RULE.get();
        let lines: Vec<String> = (0..6).map(|i| format!("- Part {i}: {}", "y".repeat(400))).collect();
        let block = format!("{}\n{}\n{rule}", EN_CHECKLIST_HEAD.get(), lines.join("\n"));
        let fit = fit_lines(&block);
        assert!(fit.chars().count() <= BLOCK_MAX, "{}", fit.chars().count());
        assert!(fit.starts_with(&*EN_CHECKLIST_HEAD.get()) && fit.ends_with(&*rule), "{fit}");
        for i in 0..6 {
            assert!(fit.contains(&format!("- Part {i}: y")), "{fit}");
        }
    }

    /// An ID number given as blanks only is not given (review rv_e15b_p2).
    #[test]
    fn checklist_prompt_id_number_of_blanks_is_not_given() {
        let r = spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book");
        let mut c = Checklist::from_spec(&r);
        c.item_mut("id_number").unwrap().owner = Some(val("   ", json!("   ")));
        assert!(!tool_items(&c).ask.iter().any(|i| i == "id_number"));
        let block = prompt_block(&c, &ctx(false));
        assert!(!block.contains("(id_number)"), "{block}");
        let lead = EN_CHECKLIST_ID_LATER.get().split('{').next().unwrap_or("").to_string();
        assert!(block.contains(&lead), "{block}");
        eprintln!("CHECKLIST_PROMPT rv_e15b_p2_id_whitespace ask_has_id=false prompt_has_ask_id=false");
    }

    /// An identity document number the owner did not give: never asked for,
    /// they are told the owner goes over it with them later (plan §14.0).
    /// Given, it is said once asked, through ask_owner.
    #[test]
    fn checklist_prompt_id_number_not_given_is_not_asked_for() {
        let r = spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book");
        let c = Checklist::from_spec(&r);
        for as_owner in [false, true] {
            let block = prompt_block(&c, &ctx(as_owner));
            assert!(!block.contains("(id_number)"), "{block}");
            let later = if as_owner { EN_CHECKLIST_ID_LATER_OWNER.get() } else { EN_CHECKLIST_ID_LATER.get() };
            let lead = later.split('{').next().unwrap_or("").to_string();
            assert!(!lead.is_empty() && block.contains(&lead), "{block}");
            assert!(block.contains(&Labels::of(&c).get("id_number")), "{block}");
        }
        assert!(!tool_items(&c).ask.iter().any(|i| i == "id_number"));
        let mut given = c.clone();
        given.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
        assert!(tool_items(&given).ask.iter().any(|i| i == "id_number"));
        let block = prompt_block(&given, &ctx(false));
        assert!(block.contains("(id_number)") && !block.contains("SYNTH-ID-9K2"), "{block}");
    }

    /// Speaking as the owner, every line says "you", never the owner's name:
    /// a detail said once asked, and a choice already made, too.
    #[test]
    fn checklist_prompt_as_owner_says_you() {
        let r = spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book");
        let mut clinic = Checklist::from_spec(&r);
        clinic.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
        let mut table = book();
        table.item_mut("deposit").unwrap().set_owner(val("up to 500", json!({"amount": "500"})), "answers");
        let as_ = |as_owner: bool| ScriptCtx { owner: "OWNERLABEL", as_owner, get_back: "later", note: "", extra: &[] };
        for (c, lead) in [(&clinic, EN_CHECKLIST_ON_ASK_OWNER.get()), (&table, EN_CHECKLIST_DECIDED_OWNER.get())] {
            let mine = prompt_block(c, &as_(true));
            let top = head(&mine);
            assert!(!top.contains("OWNERLABEL"), "{top}");
            assert!(top.contains(lead.split('{').next().unwrap_or("")), "{top}");
            let theirs = prompt_block(c, &as_(false));
            assert!(head(&theirs).contains("OWNERLABEL"), "{theirs}");
        }
    }

    /// The whole script: [LOCAL WAYS] stays, the old details list goes, six
    /// languages and both identities.
    #[test]
    fn checklist_prompt_script_keeps_local_ways() {
        let c = book();
        for lang in [Lang::ZhTw, Lang::En, Lang::Ja, Lang::Es, Lang::Ko, Lang::De] {
            for identity in ["assistant", "owner"] {
                let script = crate::errands::script_with_checklist_for_test(lang, identity, &c);
                assert!(script.contains("[CHECKLIST]"), "{lang:?} {identity}");
                assert!(script.contains("[LOCAL WAYS]"), "{lang:?} {identity}");
                assert!(!script.contains("[AUTHORIZED DETAILS]"), "{lang:?} {identity}");
                assert_eq!(script.matches("[THEIR SIDE]").count(), 1, "{lang:?} {identity}");
            }
        }
    }

    /// An identity document number goes in only by name: the AI asks for it.
    #[test]
    fn checklist_prompt_keeps_the_id_number_out() {
        let r = spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book");
        let mut c = Checklist::from_spec(&r);
        c.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
        c.item_mut("birth_date").unwrap().set_owner(val("1990-01-02", json!("1990-01-02")), "answers");
        let block = prompt_block(&c, &ctx(false));
        assert!(!block.contains("SYNTH-ID-9K2"), "{block}");
        assert!(block.contains("(id_number)"), "{block}");
        assert!(block.contains("1990-01-02"), "a birth date given for this errand is said when asked: {block}");
    }

    #[test]
    fn checklist_prompt_tool_items_and_declaration() {
        let c = book();
        let items = tool_items(&c);
        assert_eq!(items.note.last().map(String::as_str), Some("other"));
        assert!(items.note.iter().any(|i| i == "accepted") && items.note.iter().any(|i| i == "time"));
        assert!(items.ask.iter().any(|i| i == "allergy") && items.ask.iter().any(|i| i == "deposit"));
        assert!(!items.ask.iter().any(|i| i == "time" || i == "accepted"));
        let d = note_item_declaration(&items);
        assert_eq!(d["name"], NOTE_ITEM);
        assert_eq!(d["behavior"], "NON_BLOCKING");
        assert_eq!(d["parameters"]["required"], json!(["item", "event"]));
        assert_eq!(d["parameters"]["properties"]["item"]["enum"], json!(items.note));
        assert!(!d["description"].as_str().unwrap_or("").is_empty());
        let r = note_item_response("n1", json!({"ok": true}));
        assert_eq!(r["toolResponse"]["functionResponses"][0]["scheduling"], "SILENT");
        assert_eq!(r["toolResponse"]["functionResponses"][0]["name"], NOTE_ITEM);
    }

    #[test]
    fn checklist_prompt_status_and_before_bye() {
        let mut c = book();
        let bye = before_bye(&c).expect("nothing settled");
        assert!(bye.contains("the day and time") && bye.contains("how many people"), "{bye}");
        assert!(bye.starts_with("[System note"), "{bye}");
        let status = status_note(&c).unwrap();
        assert!(status.contains("the day and time"), "{status}");
        for id in ["time", "party"] {
            c.item_mut(id).unwrap().state = State::Confirmed;
        }
        c.item_mut("accepted").unwrap().state = State::Confirmed;
        assert_eq!(before_bye(&c), None);
        let status = status_note(&c).unwrap();
        assert!(status.contains("the day and time"), "{status}");
        assert!(status.contains(&EN_CHECKLIST_NONE.get().to_string()), "{status}");
        // They said no: settled too.
        let mut no = book();
        no.item_mut("accepted").unwrap().state = State::Declined;
        assert_eq!(before_bye(&no), None);
    }

    /// The snapshot made before the dial reads the same way.
    #[test]
    fn checklist_prompt_from_a_built_snapshot() {
        let clock = crate::errands::CallClock::for_number("+886223456789", "tw");
        let answers: BTreeMap<String, String> = [("phone".to_string(), "0912345678".to_string())].into();
        let c = build(
            SpecId { place: "restaurant", action: "book" },
            None,
            "明天晚上七點兩位",
            &answers,
            &BTreeMap::new(),
            &OwnerFacts { name: "Wang" },
            &clock,
            "+886223456789",
            "tw",
            Lang::ZhTw,
            None,
        )
        .expect("restaurant.book");
        let block = prompt_block(&c, &ctx(false));
        assert!(block.contains("0912345678"), "{block}");
        assert!(head(&block).chars().count() <= BLOCK_MAX);
    }

    /// A shop pickup order tells the model not to place the same order twice.
    /// Other specs do not get that line.
    #[test]
    fn checklist_prompt_shop_order_says_not_to_order_twice() {
        let c = Checklist::from_spec(&spec(SpecId { place: "shop_order", action: "order" }).expect("shop_order.order"));
        let rule = EN_CHECKLIST_SHOP_ORDER.get();
        assert!(rule.contains("do not place it again"), "{rule}");
        assert!(rule.contains("waiting to be paid"), "{rule}");
        for as_owner in [false, true] {
            let block = prompt_block(&c, &ctx(as_owner));
            assert!(block.contains(rule.trim()), "{block}");
            assert!(head(&block).chars().count() <= BLOCK_MAX);
        }
        let other = prompt_block(&book(), &ctx(false));
        assert!(!other.contains("do not place it again"), "{other}");
        let hold = Checklist::from_spec(&spec(SpecId { place: "shop_order", action: "hold" }).expect("shop_order.hold"));
        assert!(!prompt_block(&hold, &ctx(false)).contains("do not place it again"));
    }
}
