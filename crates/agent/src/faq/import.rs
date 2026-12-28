// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The text an outside AI writes: parse it, compare it with the book, export
//! the book in the same shape, and keep one undo of the last import.
//!
//! A field that is missing or empty does not clear what is already stored.
//! Only the booking fields named in the plan can change settings, and those
//! changes are returned for the caller to store. This module does not write
//! settings or the closures file.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};

use super::{
    clean_text, clip, clip_line, grapheme_len, label, now_stamp, prompt_block, rows, take_visible, write_atomic, ClosureNote,
    DayHours, Faq, HoursBook, Info, Item, Kind, Loaded, Rules, SaveError, SpokenSettings, Store, ADDON_LINES, CANCEL_MAX_MINUTES,
    DETAIL_MAX, FILE_VERSION, IMPORT_MAX_BYTES, LINE_MAX, MAX_ITEMS, NAME_MAX, NOTE_MAX, PRICE_LINES, PROMPT_MAX, REASON_MAX,
    REFUSE_MAX, REFUSE_MAX_CHARS, SHORT_MAX,
};
use crate::booking::Hours;
use crate::locale::Lang;
use crate::prompts::{clean_about_text, ABOUT_PARCEL_MAX};

const TEXT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineError {
    pub line: usize,
    pub kind: &'static str,
    pub text: String,
}

/// What the text contained. Empty fields are `Some("")` and do not clear stored values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub too_large: bool,
    pub format_newer: bool,
    pub version: u32,
    pub incomplete: bool,
    pub errors: Vec<LineError>,
    pub unknown_fields: Vec<String>,
    pub rejected_settings: Vec<String>,
    pub hours: Option<ParsedHours>,
    pub closures: Vec<RawClosure>,
    pub rules: Option<ParsedRules>,
    pub info: Option<ParsedInfo>,
    pub items: Vec<Item>,
    pub refuse: Option<Vec<String>>,
    pub last_item: Option<String>,
    pub saw_prices: bool,
    pub saw_qa: bool,
    /// The text asked to change only some items. Delete-together stays off.
    pub changes_only: bool,
    /// Item names treated as contacts-only because the field was filled with
    /// something other than a clear yes or no. The preview lists these.
    pub assumed_contacts: Vec<String>,
    /// Item names not applied because the validity date did not read. They are
    /// not stored, and an existing item of that name is not deleted.
    pub held: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedHours {
    pub days: Vec<DayHours>,
    pub last_order: Option<String>,
    pub holiday: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawClosure {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedRules {
    pub days: Option<String>,
    pub slots: Option<Vec<(String, String)>>,
    pub length: Option<u32>,
    pub gap: Option<u32>,
    pub soonest: Option<u32>,
    pub horizon: Option<u32>,
    pub cancel: Option<u32>,
    pub late: Option<String>,
    pub other: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedInfo {
    pub address: Option<String>,
    pub parking: Option<String>,
    pub payment: Option<String>,
    pub returns: Option<String>,
    pub parcel: Option<String>,
}

/// Settings the comparison may change. Anything else in the text is listed and ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSettings {
    pub hours: Vec<Hours>,
    pub minutes: u32,
    pub buffer_minutes: u32,
    pub min_notice_minutes: u32,
    pub horizon_days: u32,
    pub parcel: String,
    pub cancel_notice_minutes: u32,
    /// Characters already in the notes box, for the "may answer slowly" flag.
    pub knowledge_chars: usize,
    pub booking_on: bool,
    /// Time off already on the phone. Import does not add a period that is already there.
    pub closures: Vec<ClosureNote>,
}

impl ImportSettings {
    pub fn empty() -> Self {
        Self {
            hours: Vec::new(),
            minutes: 0,
            buffer_minutes: 0,
            min_notice_minutes: 0,
            horizon_days: 0,
            parcel: String::new(),
            cancel_notice_minutes: 0,
            knowledge_chars: 0,
            booking_on: false,
            closures: Vec::new(),
        }
    }
}

impl Default for ImportSettings {
    fn default() -> Self {
        Self::empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "key", rename_all = "snake_case")]
pub enum SettingChange {
    AppointmentHours { old: Vec<Hours>, new: Vec<Hours> },
    AppointmentMinutes { old: u32, new: u32 },
    AppointmentBuffer { old: u32, new: u32 },
    AppointmentMinNotice { old: u32, new: u32 },
    AppointmentHorizon { old: u32, new: u32 },
    AboutParcel { old: String, new: String },
    CancelNoticeMinutes { old: u32, new: u32 },
}

impl SettingChange {
    pub fn key_name(&self) -> &'static str {
        match self {
            Self::AppointmentHours { .. } => "appointment_hours",
            Self::AppointmentMinutes { .. } => "appointment_minutes",
            Self::AppointmentBuffer { .. } => "appointment_buffer_minutes",
            Self::AppointmentMinNotice { .. } => "appointment_min_notice_minutes",
            Self::AppointmentHorizon { .. } => "appointment_horizon_days",
            Self::AboutParcel { .. } => "about_parcel",
            Self::CancelNoticeMinutes { .. } => "appointment_cancel_notice_minutes",
        }
    }

    /// The value the caller should store.
    pub fn new_minutes(&self) -> Option<u32> {
        match self {
            Self::AppointmentMinutes { new, .. }
            | Self::AppointmentBuffer { new, .. }
            | Self::AppointmentMinNotice { new, .. }
            | Self::AppointmentHorizon { new, .. }
            | Self::CancelNoticeMinutes { new, .. } => Some(*new),
            _ => None,
        }
    }
}

/// A value the import read and did not apply. `field` is a label key
/// (`rules.length`, `section.closures`). `reason` is `out_of_range`,
/// `too_far`, or `too_many`. The page names the field and explains the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotApplied {
    pub field: &'static str,
    pub reason: &'static str,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub added: Vec<Item>,
    pub modified: Vec<Item>,
    pub deleted: Vec<Item>,
    /// Item ids whose price lines changed. The page lists these first.
    pub price_changes: Vec<String>,
    pub setting_changes: Vec<SettingChange>,
    pub rejected_settings: Vec<String>,
    pub unknown_fields: Vec<String>,
    /// Read, then left unused: which field, and why it was not applied.
    pub not_applied: Vec<NotApplied>,
    pub errors: Vec<LineError>,
    pub closures_to_add: Vec<ClosureNote>,
    pub omitted: Vec<String>,
    pub slow: bool,
    pub incomplete: bool,
    pub too_large: bool,
    pub format_newer: bool,
    /// Existing bookable hours are more than one day-set and two periods, so import leaves them.
    pub hours_skipped: bool,
    pub can_delete: bool,
    pub last_item: Option<String>,
    pub next: Faq,
    /// New items over the item cap that fit once the missing ones are deleted.
    /// They are in `not_applied` as `too_many`, which holds when nothing is deleted.
    pub added_if_delete: Vec<Item>,
    pub delete_ids: Vec<String>,
    /// Item names marked contacts-only because the field was not a clear no.
    pub assumed_contacts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoPlan {
    pub faq: Faq,
    /// Changes whose stored value is still what the import wrote. `new` is the value to put back.
    pub settings: Vec<SettingChange>,
    pub closures_to_remove: Vec<ClosureNote>,
    pub kept_manual: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ExportOpts<'a> {
    pub lang: Lang,
    pub include_contacts: bool,
    pub settings: &'a ImportSettings,
    pub closures: &'a [ClosureNote],
}

/// Read `text`. Over 512 KB is refused whole. A missing version line is v1.
pub fn parse(text: &str) -> Parsed {
    if text.len() > IMPORT_MAX_BYTES {
        return Parsed {
            too_large: true,
            format_newer: false,
            version: TEXT_VERSION,
            incomplete: true,
            errors: vec![LineError { line: 0, kind: "too_large", text: String::new() }],
            unknown_fields: Vec::new(),
            rejected_settings: Vec::new(),
            hours: None,
            closures: Vec::new(),
            rules: None,
            info: None,
            items: Vec::new(),
            refuse: None,
            last_item: None,
            saw_prices: false,
            saw_qa: false,
            changes_only: false,
            assumed_contacts: Vec::new(),
            held: Vec::new(),
        };
    }
    let cat = Catalog::load();
    let (body, fence_open) = extract_fences(text);
    let body = strip_outer_quotes(body.trim()).trim_start_matches('\u{feff}').to_string();
    let mut out = Parsed {
        too_large: false,
        format_newer: false,
        version: TEXT_VERSION,
        incomplete: fence_open,
        errors: Vec::new(),
        unknown_fields: Vec::new(),
        rejected_settings: Vec::new(),
        hours: None,
        closures: Vec::new(),
        rules: None,
        info: None,
        items: Vec::new(),
        refuse: None,
        last_item: None,
        saw_prices: false,
        saw_qa: false,
        changes_only: false,
        assumed_contacts: Vec::new(),
        held: Vec::new(),
    };
    let mut section = Section::None;
    let mut saw_section = false;
    let mut saw_end = false;
    let mut after_blank = false;
    let mut current: Option<Item> = None;
    let mut seq = 0usize;
    let mut skip_item = false;
    for (idx, raw) in body.split('\n').enumerate() {
        let line_no = idx + 1;
        let raw = raw.trim_end_matches('\r');
        let line = decorate(raw);
        if line.is_empty() {
            after_blank = true;
            continue;
        }
        // A marker before the first section means "only these items". Later
        // lines are data, so a price that happens to contain the words does
        // not turn delete off. Any of the nine languages or English counts,
        // including a marker the model moved off the first line or wrapped
        // in punctuation. A file with no marker keeps the current rules.
        if !saw_section && cat.is_changes_line(&line) {
            out.changes_only = true;
        }
        if let Some(ver) = version_of(&line) {
            out.version = ver;
            if ver > TEXT_VERSION {
                out.format_newer = true;
            }
            after_blank = false;
            continue;
        }
        if cat.is_end(&line) {
            saw_end = true;
            finish_item(&mut current, &mut out, &mut seq, skip_item);
            break;
        }
        if let Some(sec) = cat.section(&line) {
            finish_item(&mut current, &mut out, &mut seq, skip_item);
            skip_item = false;
            section = sec;
            saw_section = true;
            ensure_section(&mut out, sec);
            after_blank = false;
            continue;
        }
        if !saw_section {
            after_blank = false;
            continue;
        }
        if section == Section::Closures {
            match closure_from_line(&cat, &line) {
                Ok(raw) => out.closures.push(raw),
                Err(()) => out.errors.push(LineError { line: line_no, kind: "bad_date", text: clip(&line, 80) }),
            }
            after_blank = false;
            continue;
        }
        if section == Section::Refuse {
            let entry = clip_line(line.trim_start_matches('-').trim(), REFUSE_MAX_CHARS);
            if !entry.is_empty() {
                out.refuse.get_or_insert_with(Vec::new).push(entry);
            }
            after_blank = false;
            continue;
        }
        if section == Section::Settings {
            let name = split_field(&line).map(|(k, _)| k).unwrap_or_else(|| line.clone());
            out.rejected_settings.push(clip(&name, 80));
            after_blank = false;
            continue;
        }
        let Some((label_raw, value)) = split_field(&line) else {
            if after_blank || !line.starts_with('-') {
                out.unknown_fields.push(clip(&line, 80));
            }
            after_blank = false;
            continue;
        };
        let _ = after_blank;
        after_blank = false;
        if cat.forbidden(&label_raw) {
            out.rejected_settings.push(clip(&label_raw, 80));
            continue;
        }
        apply_field(&cat, &mut out, &mut current, &mut seq, section, &label_raw, &value, line_no, &mut skip_item);
    }
    finish_item(&mut current, &mut out, &mut seq, skip_item);
    if !saw_end {
        out.incomplete = true;
    }
    if let Some(refuse) = out.refuse.as_mut() {
        let mut kept = Vec::new();
        for (i, item) in refuse.drain(..).enumerate() {
            if i >= REFUSE_MAX {
                out.errors.push(LineError { line: 0, kind: "too_many", text: item });
            } else if !item.is_empty() {
                kept.push(item);
            }
        }
        *refuse = kept;
    }
    if out.items.len() > MAX_ITEMS {
        let extra = out.items.split_off(MAX_ITEMS);
        for item in extra {
            out.errors.push(LineError { line: 0, kind: "too_many", text: item.name });
        }
    }
    out.last_item = out.items.last().map(|i| i.name.clone());
    out
}

fn ensure_section(out: &mut Parsed, sec: Section) {
    match sec {
        Section::Hours => {
            out.hours.get_or_insert_with(ParsedHours::default);
        }
        Section::Rules => {
            out.rules.get_or_insert_with(ParsedRules::default);
        }
        Section::Info => {
            out.info.get_or_insert_with(ParsedInfo::default);
        }
        Section::Refuse => {
            out.refuse.get_or_insert_with(Vec::new);
        }
        Section::Prices => out.saw_prices = true,
        Section::Qa => out.saw_qa = true,
        _ => {}
    }
}

fn closure_from_line(cat: &Catalog, line: &str) -> Result<RawClosure, ()> {
    let (date_src, reason) = match split_field(line) {
        Some((date, reason)) => (date, Some(reason)),
        None => (line.to_string(), None),
    };
    let (from, to) = parse_range(&date_src, cat)?;
    let reason = reason.map(|r| clip(&r, REASON_MAX)).filter(|r| !r.is_empty());
    Ok(RawClosure { from, to, reason })
}

fn finish_item(current: &mut Option<Item>, out: &mut Parsed, seq: &mut usize, skip: bool) {
    if let Some(item) = current.take() {
        if skip || item.name.is_empty() {
            return;
        }
        let mut item = item;
        if item.id.is_empty() {
            *seq += 1;
            item.id = format!("new{seq}");
        }
        out.items.push(item);
    }
}

fn apply_field(cat: &Catalog, out: &mut Parsed, current: &mut Option<Item>, seq: &mut usize, section: Section, label_raw: &str, value: &str, line_no: usize, skip: &mut bool) {
    let key = cat.field(label_raw).or_else(|| cat.qa_alias(label_raw));
    let day = cat.day(label_raw);
    if day.is_some() && section == Section::Hours {
        let day = day.unwrap();
        let hours = out.hours.get_or_insert_with(ParsedHours::default);
        let closed = value.trim().is_empty() || cat.is_closed(value);
        let periods = if closed { Vec::new() } else { parse_periods(value) };
        if !closed && periods.is_empty() && !value.trim().is_empty() {
            out.errors.push(LineError { line: line_no, kind: "bad_time", text: clip(value, 80) });
            return;
        }
        hours.days.retain(|d| d.day != day);
        hours.days.push(DayHours { day, closed, periods });
        return;
    }
    let Some(key) = key else {
        out.unknown_fields.push(clip(label_raw, 80));
        return;
    };
    let value_kept = clip_line(value, NOTE_MAX);
    match key {
        Field::LastOrder | Field::Holiday if section == Section::Hours || section == Section::None => {
            let hours = out.hours.get_or_insert_with(ParsedHours::default);
            let slot = if key == Field::LastOrder { &mut hours.last_order } else { &mut hours.holiday };
            *slot = Some(clip_line(value, SHORT_MAX));
        }
        // The hours note is exported under the same word as an item's note, one line each.
        Field::Detail if section == Section::Hours => {
            let slot = out.hours.get_or_insert_with(ParsedHours::default).note.get_or_insert_with(String::new);
            if !slot.is_empty() {
                slot.push('\n');
            }
            slot.push_str(&value_kept);
            *slot = clip(slot, NOTE_MAX);
        }
        Field::RulesDays => out.rules.get_or_insert_with(ParsedRules::default).days = Some(cat.day_set(value)),
        Field::RulesSlots => {
            let slots = parse_periods(value);
            if slots.is_empty() && !value.trim().is_empty() {
                out.errors.push(LineError { line: line_no, kind: "bad_time", text: clip(value, 80) });
            } else {
                out.rules.get_or_insert_with(ParsedRules::default).slots = Some(slots);
            }
        }
        Field::Length | Field::Gap | Field::Soonest | Field::Cancel => {
            match parse_minutes(value, cat) {
                Ok(n) => {
                    let rules = out.rules.get_or_insert_with(ParsedRules::default);
                    match key {
                        Field::Length => rules.length = Some(n),
                        Field::Gap => rules.gap = Some(n),
                        Field::Soonest => rules.soonest = Some(n),
                        _ => rules.cancel = Some(n),
                    }
                }
                Err(()) => out.errors.push(LineError { line: line_no, kind: "bad_number", text: clip(value, 80) }),
            }
        }
        Field::Horizon => match parse_days(value, cat) {
            Ok(n) => out.rules.get_or_insert_with(ParsedRules::default).horizon = Some(n),
            Err(()) => out.errors.push(LineError { line: line_no, kind: "bad_number", text: clip(value, 80) }),
        },
        Field::Late => out.rules.get_or_insert_with(ParsedRules::default).late = Some(clip_line(value, SHORT_MAX)),
        Field::Other => out.rules.get_or_insert_with(ParsedRules::default).other = Some(clip_line(value, NOTE_MAX)),
        Field::Address | Field::Parking | Field::Payment | Field::Returns | Field::Parcel => {
            let info = out.info.get_or_insert_with(ParsedInfo::default);
            let stored = Some(clip_line(value, NOTE_MAX));
            match key {
                Field::Address => info.address = stored,
                Field::Parking => info.parking = stored,
                Field::Payment => info.payment = stored,
                Field::Returns => info.returns = stored,
                _ => info.parcel = Some(clip_line(value, ABOUT_PARCEL_MAX)),
            }
        }
        Field::ItemName | Field::Question => {
            finish_item(current, out, seq, *skip);
            *skip = false;
            let kind = if key == Field::Question || section == Section::Qa { Kind::Qa } else { Kind::Price };
            *current = Some(blank_item(kind, clip_line(value, NAME_MAX)));
        }
        Field::Group | Field::Price | Field::Addon | Field::Detail | Field::Answer | Field::Valid | Field::Contacts => {
            if current.is_none() {
                out.errors.push(LineError { line: line_no, kind: "no_item", text: clip(label_raw, 80) });
                return;
            }
            let item = current.as_mut().unwrap();
            match key {
                Field::Group => item.group = clip_line(value, LINE_MAX),
                Field::Price => {
                    if item.prices.len() >= PRICE_LINES {
                        out.errors.push(LineError { line: line_no, kind: "too_many", text: clip(value, 80) });
                    } else {
                        item.prices.push(clip_line(value, LINE_MAX));
                    }
                }
                Field::Addon => {
                    if item.addons.len() >= ADDON_LINES {
                        out.errors.push(LineError { line: line_no, kind: "too_many", text: clip(value, 80) });
                    } else {
                        item.addons.push(clip_line(value, LINE_MAX));
                    }
                }
                Field::Detail | Field::Answer => item.detail = clip_line(value, DETAIL_MAX),
                Field::Contacts => {
                    // Blank stays public. A clear no stays public. Anything else
                    // filled in is contacts-only; a value that is not a clear yes
                    // is listed so the preview can mark the guess.
                    if !value.trim().is_empty() && !cat.is_no(value) {
                        item.contacts_only = true;
                        if !cat.is_yes(value) {
                            out.assumed_contacts.push(item.name.clone());
                        }
                    }
                }
                Field::Valid => match parse_valid(value, cat) {
                    Ok((from, until)) => {
                        item.from = from.map(|d| d.format("%Y-%m-%d").to_string());
                        item.until = until.map(|d| d.format("%Y-%m-%d").to_string());
                    }
                    Err(()) => {
                        out.errors.push(LineError { line: line_no, kind: "bad_date", text: clip(value, 80) });
                        out.held.push(item.name.clone());
                        *skip = true;
                    }
                },
                _ => {}
            }
        }
        _ => {
            let _ = value_kept;
            out.unknown_fields.push(clip(label_raw, 80));
        }
    }
    if section == Section::Closures {
        // A closure line is a date, not a field. Handled below if no field matched.
    }
}

fn blank_item(kind: Kind, name: String) -> Item {
    Item {
        id: String::new(),
        kind,
        group: String::new(),
        name,
        prices: Vec::new(),
        addons: Vec::new(),
        detail: String::new(),
        from: None,
        until: None,
        contacts_only: false,
        updated_at: String::new(),
    }
}

/// Compare `parsed` with the stored book. Does not write.
pub fn diff(cur: &Faq, settings: &ImportSettings, parsed: &Parsed, today: NaiveDate) -> Preview {
    let mut next = cur.clone();
    let mut setting_changes = Vec::new();
    let mut not_applied = Vec::new();
    let mut hours_skipped = false;
    if let Some(hours) = &parsed.hours {
        merge_hours(&mut next, hours);
    }
    if let Some(rules) = &parsed.rules {
        if let Some(v) = rules.late.as_deref().filter(|s| !s.is_empty()) {
            next.rules.late_hold = v.to_string();
        }
        if let Some(v) = rules.other.as_deref().filter(|s| !s.is_empty()) {
            next.rules.other = v.to_string();
        }
        push_booking(&mut setting_changes, settings, rules, &mut hours_skipped, &mut not_applied);
    }
    if let Some(info) = &parsed.info {
        merge_info(&mut next, info, settings, &mut setting_changes);
    }
    let (mut added, mut modified, deleted, delete_ids, mut price_changes) =
        merge_items(&mut next, &parsed.items, parsed.saw_prices, parsed.saw_qa, &parsed.held);
    if let Some(refuse) = &parsed.refuse {
        for item in refuse {
            if next.refuse.iter().any(|have| norm_match(have) == norm_match(item)) {
                continue;
            }
            if next.refuse.len() >= REFUSE_MAX {
                not_applied.push(NotApplied { field: "section.refuse", reason: "too_many", detail: item.clone() });
                continue;
            }
            next.refuse.push(item.clone());
        }
    }
    let can_delete = !parsed.incomplete && !parsed.too_large && !parsed.format_newer && !parsed.changes_only;
    let mut added_if_delete = Vec::new();
    if next.items.len() > MAX_ITEMS {
        let extra = next.items.split_off(MAX_ITEMS);
        if can_delete {
            added_if_delete = extra.iter().take(delete_ids.len()).cloned().collect();
        }
        let dropped: std::collections::HashSet<_> = extra.iter().map(|i| i.id.clone()).collect();
        added.retain(|i| !dropped.contains(&i.id));
        modified.retain(|i| !dropped.contains(&i.id));
        price_changes.retain(|id| !dropped.contains(id));
        for item in extra {
            not_applied.push(NotApplied {
                field: if item.kind == Kind::Qa { "section.qa" } else { "section.prices" },
                reason: "too_many",
                detail: item.name,
            });
        }
    }
    for name in &parsed.held {
        not_applied.push(NotApplied { field: "item.valid", reason: "bad_date", detail: name.clone() });
    }
    let mut closures_to_add = Vec::new();
    for raw in &parsed.closures {
        if raw.to < today {
            continue;
        }
        let from = if raw.from < today { today } else { raw.from };
        if from > raw.to {
            continue;
        }
        let end_ok = raw.to <= today + Duration::days(crate::closures::MAX_DAYS_AHEAD);
        if !end_ok {
            not_applied.push(NotApplied {
                field: "section.closures",
                reason: "too_far",
                detail: format!("{}..{}", raw.from, raw.to),
            });
            continue;
        }
        let reason = raw.reason.as_deref().and_then(crate::closures::clean_reason);
        if closure_already(&settings.closures, raw.from, raw.to, from, today) {
            continue;
        }
        closures_to_add.push(ClosureNote { from, to: raw.to, reason });
    }
    if closures_to_add.len() > crate::closures::MAX_PERIODS {
        for extra in closures_to_add.drain(crate::closures::MAX_PERIODS..) {
            not_applied.push(NotApplied {
                field: "section.closures",
                reason: "too_many",
                detail: format!("{}..{}", extra.from, extra.to),
            });
        }
    }
    let spoken = spoken_from(settings);
    let block = prompt_block(&next, &closures_to_add, &spoken, today, Lang::En, true);
    for key in block.skipped_fixed {
        not_applied.push(NotApplied { field: key, reason: "too_long", detail: String::new() });
    }
    let slow = grapheme_len(&block.text) + settings.knowledge_chars > PROMPT_MAX;
    Preview {
        added,
        modified,
        deleted,
        price_changes,
        setting_changes,
        rejected_settings: parsed.rejected_settings.clone(),
        unknown_fields: parsed.unknown_fields.clone(),
        not_applied,
        errors: parsed.errors.clone(),
        closures_to_add,
        omitted: block.omitted,
        slow,
        incomplete: parsed.incomplete,
        too_large: parsed.too_large,
        format_newer: parsed.format_newer,
        hours_skipped,
        can_delete,
        last_item: parsed.last_item.clone(),
        next,
        added_if_delete,
        delete_ids,
        assumed_contacts: parsed.assumed_contacts.clone(),
    }
}

fn merge_hours(next: &mut Faq, parsed: &ParsedHours) {
    for day in &parsed.days {
        if let Some(have) = next.hours.week.iter_mut().find(|d| d.day == day.day) {
            if day.closed || !day.periods.is_empty() {
                *have = day.clone();
            }
        } else if day.closed || !day.periods.is_empty() {
            next.hours.week.push(day.clone());
        }
    }
    if let Some(v) = parsed.last_order.as_deref().filter(|s| !s.is_empty()) {
        next.hours.last_order = v.to_string();
    }
    if let Some(v) = parsed.holiday.as_deref().filter(|s| !s.is_empty()) {
        next.hours.holiday = v.to_string();
    }
    if let Some(v) = parsed.note.as_deref().filter(|s| !s.is_empty()) {
        next.hours.note = v.to_string();
    }
}

fn merge_info(next: &mut Faq, info: &ParsedInfo, settings: &ImportSettings, changes: &mut Vec<SettingChange>) {
    let take = |old: &str, incoming: &Option<String>| -> String {
        match incoming.as_deref().filter(|s| !s.is_empty()) {
            Some(v) => v.to_string(),
            None => old.to_string(),
        }
    };
    next.info.address = take(&next.info.address, &info.address);
    next.info.parking = take(&next.info.parking, &info.parking);
    next.info.payment = take(&next.info.payment, &info.payment);
    next.info.returns = take(&next.info.returns, &info.returns);
    if let Some(v) = info.parcel.as_deref().filter(|s| !s.is_empty()) {
        let cleaned = clean_about_text(v, ABOUT_PARCEL_MAX);
        if cleaned != settings.parcel {
            changes.push(SettingChange::AboutParcel { old: settings.parcel.clone(), new: cleaned });
        }
    }
}

fn push_booking(
    changes: &mut Vec<SettingChange>,
    settings: &ImportSettings,
    rules: &ParsedRules,
    hours_skipped: &mut bool,
    skipped: &mut Vec<NotApplied>,
) {
    if rules.days.is_some() || rules.slots.is_some() {
        if hours_complex(&settings.hours) {
            *hours_skipped = true;
        } else if let Some(new_hours) = build_hours(rules, &settings.hours) {
            if !same_hours(&settings.hours, &new_hours) {
                changes.push(SettingChange::AppointmentHours { old: settings.hours.clone(), new: new_hours });
            }
        }
    }
    push_num(changes, rules.length, settings.minutes, 5, 480, NumKind::Length, "rules.length", skipped);
    push_num(changes, rules.gap, settings.buffer_minutes, 0, 120, NumKind::Gap, "rules.gap", skipped);
    push_num(changes, rules.soonest, settings.min_notice_minutes, 0, 10080, NumKind::Soonest, "rules.soonest", skipped);
    if let Some(days) = rules.horizon {
        if !(1..=180).contains(&days) {
            skipped.push(NotApplied { field: "rules.horizon", reason: "out_of_range", detail: days.to_string() });
        } else if days != settings.horizon_days {
            changes.push(SettingChange::AppointmentHorizon { old: settings.horizon_days, new: days });
        }
    }
    if let Some(mins) = rules.cancel {
        if mins > CANCEL_MAX_MINUTES {
            skipped.push(NotApplied { field: "rules.cancel", reason: "out_of_range", detail: mins.to_string() });
        } else if mins != settings.cancel_notice_minutes {
            changes.push(SettingChange::CancelNoticeMinutes { old: settings.cancel_notice_minutes, new: mins });
        }
    }
}

enum NumKind {
    Length,
    Gap,
    Soonest,
}

fn push_num(
    changes: &mut Vec<SettingChange>,
    incoming: Option<u32>,
    old: u32,
    lo: u32,
    hi: u32,
    kind: NumKind,
    field: &'static str,
    skipped: &mut Vec<NotApplied>,
) {
    let Some(n) = incoming else { return };
    if n < lo || n > hi {
        skipped.push(NotApplied { field, reason: "out_of_range", detail: n.to_string() });
        return;
    }
    if n == old {
        return;
    }
    changes.push(match kind {
        NumKind::Length => SettingChange::AppointmentMinutes { old, new: n },
        NumKind::Gap => SettingChange::AppointmentBuffer { old, new: n },
        NumKind::Soonest => SettingChange::AppointmentMinNotice { old, new: n },
    });
}

fn hours_complex(hours: &[Hours]) -> bool {
    if hours.len() > 2 {
        return true;
    }
    hours.len() == 2 && hours[0].days != hours[1].days
}

fn build_hours(rules: &ParsedRules, current: &[Hours]) -> Option<Vec<Hours>> {
    let days = rules.days.clone().filter(|s| !s.is_empty()).or_else(|| current.first().map(|h| h.days.clone()))?;
    let slots = rules.slots.clone().filter(|s| !s.is_empty()).or_else(|| {
        let have: Vec<_> = current.iter().map(|h| (h.from.clone(), h.to.clone())).collect();
        (!have.is_empty()).then_some(have)
    })?;
    if slots.len() > 2 || days.chars().any(|c| !('1'..='7').contains(&c)) {
        return None;
    }
    Some(slots.into_iter().map(|(from, to)| Hours { days: days.clone(), from, to }).collect())
}

fn same_hours(a: &[Hours], b: &[Hours]) -> bool {
    fn expand(rows: &[Hours]) -> BTreeSet<(char, String, String)> {
        let mut out = BTreeSet::new();
        for row in rows {
            for day in row.days.chars() {
                out.insert((day, row.from.clone(), row.to.clone()));
            }
        }
        out
    }
    expand(a) == expand(b)
}

fn merge_items(next: &mut Faq, incoming: &[Item], saw_prices: bool, saw_qa: bool, held: &[String]) -> (Vec<Item>, Vec<Item>, Vec<Item>, Vec<String>, Vec<String>) {
    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut used = vec![false; next.items.len()];
    let mut price_changes = Vec::new();
    let matched = match_items(&next.items, incoming);
    // A default export leaves contacts-only items out. Pasting it back must not
    // offer to delete them, even with a new contacts-only item added to it. Only
    // a file that lists one already here is a full export.
    let full_export = incoming.iter().zip(&matched).any(|(new, at)| new.contacts_only && at.is_some_and(|i| next.items[i].contacts_only));
    for (item, idx) in incoming.iter().zip(matched) {
        if let Some(i) = idx {
            used[i] = true;
            let have = &next.items[i];
            let mut merged = have.clone();
            let mut changed = false;
            if !item.group.is_empty() && norm_match(&item.group) != norm_match(&have.group) {
                merged.group = item.group.clone();
                changed = true;
            }
            if !item.prices.is_empty() && item.prices != have.prices {
                merged.prices = item.prices.clone();
                changed = true;
                price_changes.push(have.id.clone());
            }
            if !item.addons.is_empty() && item.addons != have.addons {
                merged.addons = item.addons.clone();
                changed = true;
            }
            if !item.detail.is_empty() && item.detail != have.detail {
                merged.detail = item.detail.clone();
                changed = true;
            }
            if item.from.is_some() && item.from != have.from {
                merged.from = item.from.clone();
                changed = true;
            }
            if item.until.is_some() && item.until != have.until {
                merged.until = item.until.clone();
                changed = true;
            }
            if item.contacts_only && !have.contacts_only {
                merged.contacts_only = true;
                changed = true;
            }
            if have.contacts_only {
                merged.contacts_only = true;
            }
            if changed {
                modified.push(merged.clone());
                next.items[i] = merged;
            }
        } else {
            let mut fresh = item.clone();
            fresh.id = take_id(next, &added);
            added.push(fresh.clone());
            next.items.push(fresh);
        }
    }
    let mut deleted = Vec::new();
    let mut delete_ids = Vec::new();

    let held_name = |name: &str| held.iter().any(|h| norm_match(h) == norm_match(name));
    for (i, item) in next.items.iter().enumerate() {
        if i < used.len() && !used[i] {
            let kind_seen = match item.kind {
                Kind::Price => saw_prices,
                Kind::Qa => saw_qa,
            };
            if !kind_seen || held_name(&item.name) {
                continue;
            }
            if item.contacts_only && !full_export {
                continue;
            }
            deleted.push(item.clone());
            delete_ids.push(item.id.clone());
        }
    }
    (added, modified, deleted, delete_ids, price_changes)
}

/// Category+name first, for every incoming item. Name-only after that, and only
/// when one side has no category or that name has one item left on each side.
/// A first-come name match must not take an item a later line matches exactly.
fn match_items(have: &[Item], incoming: &[Item]) -> Vec<Option<usize>> {
    let mut used = vec![false; have.len()];
    let mut matched = vec![None; incoming.len()];
    for (n, item) in incoming.iter().enumerate() {
        if norm_match(&item.group).is_empty() {
            continue;
        }
        if let Some(i) = find_full(have, &used, item) {
            used[i] = true;
            matched[n] = Some(i);
        }
    }
    for (n, item) in incoming.iter().enumerate() {
        if matched[n].is_some() {
            continue;
        }
        if let Some(i) = find_name(have, &used, incoming, &matched, item) {
            used[i] = true;
            matched[n] = Some(i);
        }
    }
    matched
}

fn find_full(have: &[Item], used: &[bool], item: &Item) -> Option<usize> {
    let group = norm_match(&item.group);
    let name = norm_match(&item.name);
    have.iter().enumerate().position(|(n, h)| {
        !used[n] && h.kind == item.kind && norm_match(&h.group) == group && norm_match(&h.name) == name
    })
}

fn find_name(have: &[Item], used: &[bool], incoming: &[Item], matched: &[Option<usize>], item: &Item) -> Option<usize> {
    let name = norm_match(&item.name);
    let candidates: Vec<usize> = have
        .iter()
        .enumerate()
        .filter(|(n, h)| !used[*n] && h.kind == item.kind && norm_match(&h.name) == name)
        .map(|(n, _)| n)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let incoming_left = incoming
        .iter()
        .enumerate()
        .filter(|(n, other)| matched[*n].is_none() && other.kind == item.kind && norm_match(&other.name) == name)
        .count();
    if candidates.len() == 1 && incoming_left == 1 {
        return Some(candidates[0]);
    }
    if norm_match(&item.group).is_empty() {
        return Some(candidates[0]);
    }
    candidates.into_iter().find(|i| norm_match(&have[*i].group).is_empty())
}

fn take_id(faq: &mut Faq, added: &[Item]) -> String {
    let mut max = faq.high_id();
    for item in added {
        if let Some(n) = item.id.strip_prefix('i').and_then(|s| s.parse().ok()) {
            max = max.max(n);
        }
    }
    let n = max.saturating_add(1);
    faq.id_seq = n;
    format!("i{n}")
}

/// An imported period that is already on the phone. An in-progress period, or
/// one whose start was moved up to today, still counts.
fn closure_already(have: &[ClosureNote], raw_from: NaiveDate, raw_to: NaiveDate, clamped: NaiveDate, today: NaiveDate) -> bool {
    have.iter().any(|c| {
        if c.to != raw_to {
            return false;
        }
        if c.from == raw_from || c.from == clamped {
            return true;
        }
        c.from <= today && raw_from <= c.from && clamped == today
    })
}

fn spoken_from(settings: &ImportSettings) -> SpokenSettings {
    SpokenSettings {
        booking_on: settings.booking_on,
        hours: settings.hours.clone(),
        minutes: settings.minutes,
        buffer_minutes: settings.buffer_minutes,
        min_notice_minutes: settings.min_notice_minutes,
        horizon_days: settings.horizon_days,
        cancel_notice_minutes: settings.cancel_notice_minutes,
        parcel: settings.parcel.clone(),
    }
}

/// Write the book from `preview`. `delete_missing` is ignored when the text looked cut off.
/// The undo file remembers the book and the setting values this import would change.
pub fn apply(store: &Store, preview: &Preview, delete_missing: bool, expected_rev: u64) -> Result<UndoSnapshot, SaveError> {
    if preview.too_large {
        return Err(SaveError::Rejected("too_large"));
    }
    if preview.format_newer {
        return Err(SaveError::Rejected("newer_text"));
    }
    let applied = super::with_write(|| apply_locked(store, preview, delete_missing, expected_rev));
    if applied.is_ok() {
        crate::call_snap::faq_changed(store.root());
    }
    applied
}

fn apply_locked(store: &Store, preview: &Preview, delete_missing: bool, expected_rev: u64) -> Result<UndoSnapshot, SaveError> {
    match store.load_locked() {
        Loaded::Newer { version } => return Err(SaveError::Newer { version }),
        Loaded::Ready(cur) if cur.rev != expected_rev => return Err(SaveError::Changed { current: cur.rev }),
        Loaded::Empty | Loaded::Unreadable if expected_rev != 0 => return Err(SaveError::Changed { current: 0 }),
        _ => {}
    }
    let before = match store.load_locked() {
        Loaded::Ready(faq) => faq,
        _ => Faq::empty(),
    };
    let mut after = preview.next.clone();
    if delete_missing && preview.can_delete {
        after.items.retain(|item| !preview.delete_ids.iter().any(|id| id == &item.id));
        after.items.extend(preview.added_if_delete.iter().cloned());
    }
    if after.items.len() > MAX_ITEMS || after.refuse.len() > REFUSE_MAX {
        return Err(SaveError::Rejected("too_many"));
    }
    settle_pending(store, before.rev);
    after.id_seq = after.high_id();
    after.version = FILE_VERSION;
    after.rev = expected_rev;
    let previous = std::fs::read(store.faq_path()).ok();
    let mut snap = UndoSnapshot {
        faq_before: before,
        faq_after: after.clone(),
        settings: preview.setting_changes.clone(),
        closures: preview.closures_to_add.clone(),
        state: "pending".into(),
    };
    // The before-state is on disk before the book changes. A cut here still has
    // the previous undo file, so a later undo does not roll back the wrong import.
    if let Err(e) = write_undo(&store.pending_undo_path(), &snap) {
        return Err(SaveError::Io(e));
    }
    let saved = {
        let mut writing = after.clone();
        writing.rev = expected_rev.saturating_add(1);
        writing.updated_at = now_stamp();
        let body = serde_json::to_vec_pretty(&writing).map_err(|e| SaveError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?;
        let mut body = body;
        body.push(b'\n');
        if let Err(e) = write_atomic(&store.faq_path(), &body) {
            let _ = std::fs::remove_file(store.pending_undo_path());
            return Err(SaveError::Io(e));
        }
        writing
    };
    snap.faq_after = saved.clone();
    snap.state = "ready".into();
    if let Err(e) = write_undo(&store.pending_undo_path(), &snap) {
        restore_bytes(&store.faq_path(), previous.as_deref());
        let _ = std::fs::remove_file(store.pending_undo_path());
        return Err(SaveError::Io(e));
    }
    // The previous undo stays until this file replaces it. If that replace fails,
    // the book goes back and the pending file is dropped.
    if let Err(e) = write_undo(&store.undo_path(), &snap) {
        restore_bytes(&store.faq_path(), previous.as_deref());
        let _ = std::fs::remove_file(store.pending_undo_path());
        return Err(SaveError::Io(e));
    }
    let _ = std::fs::remove_file(store.pending_undo_path());
    Ok(snap)
}

fn restore_bytes(path: &Path, previous: Option<&[u8]>) {
    match previous {
        Some(bytes) => {
            let _ = write_atomic(path, bytes);
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn write_undo(path: &Path, snap: &UndoSnapshot) -> io::Result<()> {
    let body = serde_json::to_vec_pretty(snap).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(path, &body)
}

/// The last import, if one is still on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoSnapshot {
    pub faq_before: Faq,
    pub faq_after: Faq,
    pub settings: Vec<SettingChange>,
    pub closures: Vec<ClosureNote>,
    /// `pending` while the book is being written, `ready` once the snapshot can be used.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
}

/// Fields still equal to what the import wrote go back. A field changed since then stays.
pub fn plan_undo(snap: &UndoSnapshot, current: &Faq, settings: &ImportSettings, closures: &[ClosureNote]) -> UndoPlan {
    let mut faq = current.clone();
    let mut kept = Vec::new();
    restore_hours(&mut faq, &snap.faq_before, &snap.faq_after, current, &mut kept);
    restore_rules(&mut faq, &snap.faq_before, &snap.faq_after, current, &mut kept);
    restore_info(&mut faq, &snap.faq_before, &snap.faq_after, current, &mut kept);
    restore_items(&mut faq, &snap.faq_before, &snap.faq_after, current, &mut kept);
    restore_refuse(&mut faq, &snap.faq_before, &snap.faq_after, current, &mut kept);
    let mut setting_back = Vec::new();
    for change in &snap.settings {
        if setting_still(change, settings) {
            setting_back.push(reverse(change));
        } else {
            kept.push(change.key_name().to_string());
        }
    }
    let mut closures_to_remove = Vec::new();
    for added in &snap.closures {
        if closures.iter().any(|c| c.from == added.from && c.to == added.to && c.reason == added.reason) {
            closures_to_remove.push(added.clone());
        } else if closures.iter().any(|c| c.from == added.from && c.to == added.to) {
            kept.push("closure".into());
        }
    }
    UndoPlan { faq, settings: setting_back, closures_to_remove, kept_manual: kept }
}

fn restore_hours(faq: &mut Faq, before: &Faq, after: &Faq, current: &Faq, kept: &mut Vec<String>) {
    if current.hours == after.hours {
        faq.hours = before.hours.clone();
    } else if current.hours != before.hours {
        kept.push("hours".into());
    }
}

fn restore_rules(faq: &mut Faq, before: &Faq, after: &Faq, current: &Faq, kept: &mut Vec<String>) {
    if current.rules == after.rules {
        faq.rules = before.rules.clone();
    } else if current.rules != before.rules {
        kept.push("rules".into());
    }
}

fn restore_info(faq: &mut Faq, before: &Faq, after: &Faq, current: &Faq, kept: &mut Vec<String>) {
    let fields = [
        ("address", &before.info.address, &after.info.address, &current.info.address),
        ("parking", &before.info.parking, &after.info.parking, &current.info.parking),
        ("payment", &before.info.payment, &after.info.payment, &current.info.payment),
        ("returns", &before.info.returns, &after.info.returns, &current.info.returns),
    ];
    for (name, old, imported, now) in fields {
        if now == imported {
            match name {
                "address" => faq.info.address = old.clone(),
                "parking" => faq.info.parking = old.clone(),
                "payment" => faq.info.payment = old.clone(),
                _ => faq.info.returns = old.clone(),
            }
        } else if now != old {
            kept.push(name.into());
        }
    }
}

fn restore_items(faq: &mut Faq, before: &Faq, after: &Faq, current: &Faq, kept: &mut Vec<String>) {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in &current.items {
        seen.insert(item.id.clone());
        let imported = after.item(&item.id);
        let old = before.item(&item.id);
        match (old, imported) {
            (Some(old), Some(imported)) if same_item(item, imported) => out.push(old.clone()),
            (None, Some(imported)) if same_item(item, imported) => {}
            (Some(_), Some(_)) => {
                kept.push(item.id.clone());
                out.push(item.clone());
            }
            _ => out.push(item.clone()),
        }
    }
    for old in &before.items {
        if !seen.contains(&old.id) && after.item(&old.id).is_none() {
            out.push(old.clone());
        }
    }
    faq.items = out;
}

fn restore_refuse(faq: &mut Faq, before: &Faq, after: &Faq, current: &Faq, kept: &mut Vec<String>) {
    if current.refuse == after.refuse {
        faq.refuse = before.refuse.clone();
    } else if current.refuse != before.refuse {
        kept.push("refuse".into());
    }
}

fn same_item(a: &Item, b: &Item) -> bool {
    a.kind == b.kind
        && a.group == b.group
        && a.name == b.name
        && a.prices == b.prices
        && a.addons == b.addons
        && a.detail == b.detail
        && a.from == b.from
        && a.until == b.until
        && a.contacts_only == b.contacts_only
}

fn setting_still(change: &SettingChange, settings: &ImportSettings) -> bool {
    match change {
        SettingChange::AppointmentHours { new, .. } => same_hours(&settings.hours, new),
        SettingChange::AppointmentMinutes { new, .. } => settings.minutes == *new,
        SettingChange::AppointmentBuffer { new, .. } => settings.buffer_minutes == *new,
        SettingChange::AppointmentMinNotice { new, .. } => settings.min_notice_minutes == *new,
        SettingChange::AppointmentHorizon { new, .. } => settings.horizon_days == *new,
        SettingChange::AboutParcel { new, .. } => settings.parcel == *new,
        SettingChange::CancelNoticeMinutes { new, .. } => settings.cancel_notice_minutes == *new,
    }
}

fn reverse(change: &SettingChange) -> SettingChange {
    match change.clone() {
        SettingChange::AppointmentHours { old, new } => SettingChange::AppointmentHours { old: new, new: old },
        SettingChange::AppointmentMinutes { old, new } => SettingChange::AppointmentMinutes { old: new, new: old },
        SettingChange::AppointmentBuffer { old, new } => SettingChange::AppointmentBuffer { old: new, new: old },
        SettingChange::AppointmentMinNotice { old, new } => SettingChange::AppointmentMinNotice { old: new, new: old },
        SettingChange::AppointmentHorizon { old, new } => SettingChange::AppointmentHorizon { old: new, new: old },
        SettingChange::AboutParcel { old, new } => SettingChange::AboutParcel { old: new, new: old },
        SettingChange::CancelNoticeMinutes { old, new } => SettingChange::CancelNoticeMinutes { old: new, new: old },
    }
}

/// Put the book back from the last import, without covering a later manual edit.
///
/// The whole read-plan-write holds the same lock as [Store::save] and [apply].
/// The plan is computed from the file re-read under that lock. `current` is
/// ignored: a caller can be holding a copy from before another write.
pub fn undo(store: &Store, _current: &Faq, settings: &ImportSettings, closures: &[ClosureNote], expected_rev: u64) -> Result<UndoPlan, SaveError> {
    let undone = super::with_write(|| undo_locked(store, settings, closures, expected_rev));
    if undone.is_ok() {
        crate::call_snap::faq_changed(store.root());
    }
    undone
}

/// The pending file, if its import did reach the book: the book is past the
/// `rev` the import started from.
fn pending_undo(store: &Store, current: u64) -> Option<UndoSnapshot> {
    let bytes = std::fs::read(store.pending_undo_path()).ok()?;
    let pending: UndoSnapshot = serde_json::from_slice(&bytes).ok()?;
    (current > pending.faq_before.rev).then_some(pending)
}

/// Call before every write of the book, with the `rev` it has now. A pending
/// file left by a cut import becomes the undo file when that import reached the
/// book, and goes when it did not. After the write the two look the same.
pub(super) fn settle_pending(store: &Store, current: u64) {
    let pending = store.pending_undo_path();
    if !pending.exists() {
        return;
    }
    if pending_undo(store, current).is_none() {
        let _ = std::fs::remove_file(&pending);
    } else if std::fs::rename(&pending, store.undo_path()).is_err() {
        // No undo is better than the one of an older import.
        let _ = std::fs::remove_file(&pending);
        let _ = std::fs::remove_file(store.undo_path());
    }
}

/// [undo] has an import to take back.
pub fn undo_ready(store: &Store) -> bool {
    super::with_write(|| read_undo(store).is_ok())
}

fn read_undo(store: &Store) -> Result<UndoSnapshot, SaveError> {
    let current = match store.load_locked() {
        Loaded::Ready(faq) => faq.rev,
        _ => 0,
    };
    // The book already moved: the pending file is the generation to undo. The
    // previous undo file is an older import and must not be used.
    if let Some(pending) = pending_undo(store, current) {
        return Ok(pending);
    }
    let bytes = std::fs::read(store.undo_path()).map_err(|_| SaveError::Rejected("nothing"))?;
    serde_json::from_slice(&bytes).map_err(|_| SaveError::Rejected("nothing"))
}

fn undo_locked(store: &Store, settings: &ImportSettings, closures: &[ClosureNote], expected_rev: u64) -> Result<UndoPlan, SaveError> {
    let snap = read_undo(store)?;
    let current = match store.load_locked() {
        Loaded::Ready(faq) => faq,
        Loaded::Newer { version } => return Err(SaveError::Newer { version }),
        _ => Faq::empty(),
    };
    let plan = plan_undo(&snap, &current, settings, closures);
    store.save_locked(&plan.faq, expected_rev)?;
    // The snapshot stays until settings and time off have been put back.
    // [finish_undo] deletes it. A failed write-back can retry.
    Ok(plan)
}

/// Drop the import snapshot. Call only after settings and time off were put back.
pub fn finish_undo(store: &Store) -> io::Result<()> {
    super::with_write(|| {
        let _ = std::fs::remove_file(store.undo_path());
        let _ = std::fs::remove_file(store.pending_undo_path());
        Ok(())
    })
}

/// The same text shape the parser reads. Contacts-only items are left out unless asked.
pub fn export(faq: &Faq, opts: &ExportOpts<'_>) -> String {
    let lang = opts.lang;
    let mut lines = vec![label(lang, "header").to_string(), String::new()];
    if !faq.hours.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.hours")));
        let mut week = faq.hours.week.clone();
        week.sort_by_key(|d| d.day);
        for day in week {
            if !(1..=7).contains(&day.day) {
                continue;
            }
            let name = label(lang, &format!("day.{}", day.day));
            if day.closed {
                lines.push(format!("{name}: {}", label(lang, "closed")));
            } else if !day.periods.is_empty() {
                let slots = day.periods.iter().map(|(a, b)| format!("{a}-{b}")).collect::<Vec<_>>().join(", ");
                lines.push(format!("{name}: {slots}"));
            }
        }
        push_field(&mut lines, lang, "hours.last_order", &faq.hours.last_order);
        push_field(&mut lines, lang, "hours.holiday", &faq.hours.holiday);
        for line in faq.hours.note.lines() {
            push_field(&mut lines, lang, "item.detail", line.trim());
        }
        lines.push(String::new());
    }
    if !opts.closures.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.closures")));
        let to = label(lang, "to");
        for c in opts.closures {
            let span = if c.from == c.to {
                c.from.format("%Y-%m-%d").to_string()
            } else {
                format!("{} {to} {}", c.from.format("%Y-%m-%d"), c.to.format("%Y-%m-%d"))
            };
            match &c.reason {
                Some(r) if !r.is_empty() => lines.push(format!("{span}: {r}")),
                _ => lines.push(span),
            }
        }
        lines.push(String::new());
    }
    let rules = rules_lines(faq, opts);
    if !rules.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.rules")));
        lines.extend(rules);
        lines.push(String::new());
    }
    let info = info_lines(faq, opts);
    if !info.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.info")));
        lines.extend(info);
        lines.push(String::new());
    }
    let prices: Vec<_> = faq.items.iter().filter(|i| i.kind == Kind::Price && (opts.include_contacts || !i.contacts_only)).collect();
    if !prices.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.prices")));
        for item in prices {
            lines.push(format!("{}: {}", label(lang, "item.name"), item.name));
            push_field(&mut lines, lang, "item.group", &item.group);
            for price in &item.prices {
                lines.push(format!("{}: {price}", label(lang, "item.price")));
            }
            for addon in &item.addons {
                lines.push(format!("{}: {addon}", label(lang, "item.addon")));
            }
            push_field(&mut lines, lang, "item.detail", &item.detail);
            push_valid(&mut lines, lang, item.from.as_deref(), item.until.as_deref());
            if item.contacts_only {
                lines.push(format!("{}: {}", label(lang, "item.contacts_only"), label(lang, "yes")));
            }
            lines.push(String::new());
        }
    }
    let qas: Vec<_> = faq.items.iter().filter(|i| i.kind == Kind::Qa && (opts.include_contacts || !i.contacts_only)).collect();
    if !qas.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.qa")));
        for item in qas {
            lines.push(format!("{}: {}", label(lang, "qa.q"), item.name));
            push_field(&mut lines, lang, "item.group", &item.group);
            lines.push(format!("{}: {}", label(lang, "qa.a"), item.detail));
            push_valid(&mut lines, lang, item.from.as_deref(), item.until.as_deref());
            if item.contacts_only {
                lines.push(format!("{}: {}", label(lang, "item.contacts_only"), label(lang, "yes")));
            }
            lines.push(String::new());
        }
    }
    if !faq.refuse.is_empty() {
        lines.push(format!("[{}]", label(lang, "section.refuse")));
        for item in &faq.refuse {
            lines.push(format!("- {item}"));
        }
        lines.push(String::new());
    }
    lines.push(format!("[{}]", label(lang, "end")));
    lines.join("\n")
}

fn push_field(lines: &mut Vec<String>, lang: Lang, key: &str, value: &str) {
    if !value.is_empty() {
        lines.push(format!("{}: {value}", label(lang, key)));
    }
}

/// One side, both sides, or neither. A single day (both equal) still uses the range form.
fn push_valid(lines: &mut Vec<String>, lang: Lang, from: Option<&str>, until: Option<&str>) {
    let to = label(lang, "to");
    let key = label(lang, "item.valid");
    match (from.filter(|s| !s.is_empty()), until.filter(|s| !s.is_empty())) {
        (Some(from), Some(until)) => lines.push(format!("{key}: {from} {to} {until}")),
        (Some(from), None) => lines.push(format!("{key}: {from} {to}")),
        (None, Some(until)) => lines.push(format!("{key}: {to} {until}")),
        (None, None) => {}
    }
}

fn rules_lines(faq: &Faq, opts: &ExportOpts<'_>) -> Vec<String> {
    let lang = opts.lang;
    let mut lines = Vec::new();
    let s = opts.settings;
    if s.booking_on && !s.hours.is_empty() {
        let days = s
            .hours
            .iter()
            .flat_map(|h| h.days.chars())
            .filter(|c| ('1'..='7').contains(c))
            .collect::<BTreeSet<_>>();
        if !days.is_empty() {
            let names = days.into_iter().map(|d| label(lang, &format!("day.{}", d))).collect::<Vec<_>>().join(", ");
            lines.push(format!("{}: {names}", label(lang, "rules.days")));
        }
        let mut slots = Vec::new();
        for row in &s.hours {
            let slot = format!("{}-{}", row.from, row.to);
            if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        if !slots.is_empty() {
            lines.push(format!("{}: {}", label(lang, "rules.slots"), slots.join(", ")));
        }
    }
    if s.booking_on && s.minutes > 0 {
        lines.push(format!("{}: {}", label(lang, "rules.length"), super::minutes_text(s.minutes, lang)));
    }
    if s.booking_on && s.buffer_minutes > 0 {
        lines.push(format!("{}: {}", label(lang, "rules.gap"), super::minutes_text(s.buffer_minutes, lang)));
    }
    if s.booking_on && s.min_notice_minutes > 0 {
        lines.push(format!("{}: {}", label(lang, "rules.soonest"), super::minutes_text(s.min_notice_minutes, lang)));
    }
    if s.booking_on && s.horizon_days > 0 {
        let unit = if s.horizon_days == 1 { label(lang, "unit.day") } else { label(lang, "unit.days") };
        lines.push(format!("{}: {} {unit}", label(lang, "rules.horizon"), s.horizon_days));
    }
    if s.booking_on && s.cancel_notice_minutes > 0 {
        lines.push(format!("{}: {}", label(lang, "rules.cancel"), super::minutes_text(s.cancel_notice_minutes, lang)));
    }
    push_field(&mut lines, lang, "rules.late", &faq.rules.late_hold);
    push_field(&mut lines, lang, "rules.other", &faq.rules.other);
    lines
}

fn info_lines(faq: &Faq, opts: &ExportOpts<'_>) -> Vec<String> {
    let lang = opts.lang;
    let mut lines = Vec::new();
    push_field(&mut lines, lang, "info.address", &faq.info.address);
    push_field(&mut lines, lang, "info.parking", &faq.info.parking);
    push_field(&mut lines, lang, "info.payment", &faq.info.payment);
    push_field(&mut lines, lang, "info.returns", &faq.info.returns);
    push_field(&mut lines, lang, "info.parcel", &opts.settings.parcel);
    lines
}

/// Instructions for an outside AI. Section and field names are filled from the field-name table.
/// Languages outside the nine use the English text.
pub fn guide(lang: Lang, today: NaiveDate) -> String {
    let lang = if lang.is_core() { lang } else { Lang::En };
    let (prose, _) = guide_parts(lang);
    let mut out = fill_guide(&prose, lang, today);
    out = out.replace("{addon}", label(lang, "item.addon"));
    out = out.replace("{note}", label(lang, "item.detail"));
    out = out.replace("{add}", label(lang, "addon_add"));
    out.push_str("\n\n");
    out.push_str(&example(lang));
    out
}

/// Short instructions for changing a few items. The model is told to output
/// only changed or new items. That reply carries a marker, so import will not
/// offer delete-together. Languages outside the nine use the English text.
pub fn guide_changes(lang: Lang, today: NaiveDate, current: &str) -> String {
    let lang = if lang.is_core() { lang } else { Lang::En };
    let mut out = fill_guide(&short_prose(lang), lang, today);
    out = out.replace("{marker}", label(lang, "changes"));
    out.push_str("\n\n");
    out.push_str(&example_changes(lang));
    out.push_str("\n\n");
    out.push_str(current);
    out
}

fn fill_guide(prose: &str, lang: Lang, today: NaiveDate) -> String {
    prose.replace("{today}", &today.format("%Y-%m-%d").to_string()).replace("{price}", label(lang, "item.price"))
}

/// The guide plus the current export, for "include what I have now".
pub fn guide_with_current(lang: Lang, today: NaiveDate, current: &str) -> String {
    let lang = if lang.is_core() { lang } else { Lang::En };
    let mut out = guide(lang, today);
    let follow = guide_parts(lang).1;
    out.push_str("\n\n");
    out.push_str(&follow);
    out.push_str("\n\n");
    out.push_str(current);
    out
}

fn guide_file(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhTw => include_str!("../../data/faq/zh-TW.txt"),
        Lang::ZhCn => include_str!("../../data/faq/zh-CN.txt"),
        Lang::Ja => include_str!("../../data/faq/ja.txt"),
        Lang::Ko => include_str!("../../data/faq/ko.txt"),
        Lang::Es => include_str!("../../data/faq/es.txt"),
        Lang::Fr => include_str!("../../data/faq/fr.txt"),
        Lang::De => include_str!("../../data/faq/de.txt"),
        Lang::Pt => include_str!("../../data/faq/pt.txt"),
        _ => include_str!("../../data/faq/en.txt"),
    }
}

fn short_file(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhTw => include_str!("../../data/faq/zh-TW.short.txt"),
        Lang::ZhCn => include_str!("../../data/faq/zh-CN.short.txt"),
        Lang::Ja => include_str!("../../data/faq/ja.short.txt"),
        Lang::Ko => include_str!("../../data/faq/ko.short.txt"),
        Lang::Es => include_str!("../../data/faq/es.short.txt"),
        Lang::Fr => include_str!("../../data/faq/fr.short.txt"),
        Lang::De => include_str!("../../data/faq/de.short.txt"),
        Lang::Pt => include_str!("../../data/faq/pt.short.txt"),
        _ => include_str!("../../data/faq/en.short.txt"),
    }
}

/// The shipped guide files use CRLF. Split on LF after folding those.
fn normalize_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

fn guide_parts(lang: Lang) -> (String, String) {
    let raw = normalize_newlines(guide_file(lang));
    let (prose, follow) = raw.split_once("\n---\n").unwrap_or((raw.as_str(), ""));
    (prose.to_string(), follow.trim().to_string())
}

fn short_prose(lang: Lang) -> String {
    normalize_newlines(short_file(lang)).trim().to_string()
}

fn example(lang: Lang) -> String {
    let item = match lang {
        Lang::ZhTw | Lang::ZhCn => "紅茶",
        Lang::Ja => "紅茶",
        Lang::Ko => "홍차",
        Lang::Es => "té",
        Lang::Fr => "thé",
        Lang::De => "Tee",
        Lang::Pt => "chá",
        _ => "black tea",
    };
    let large = match lang {
        Lang::ZhTw | Lang::ZhCn => "大杯 40",
        Lang::Ja => "大 40",
        Lang::Ko => "라지 40",
        _ => "large 40",
    };
    let mid = match lang {
        Lang::ZhTw | Lang::ZhCn => "中杯 30",
        Lang::Ja => "中 30",
        Lang::Ko => "미디엄 30",
        _ => "medium 30",
    };
    let faq = Faq {
        version: FILE_VERSION,
        rev: 0,
        updated_at: String::new(),
        hours: HoursBook {
            week: vec![
                DayHours { day: 1, closed: true, periods: vec![] },
                DayHours { day: 2, closed: false, periods: vec![("11:00".into(), "21:00".into())] },
            ],
            last_order: "30".into(),
            holiday: "open".into(),
            note: String::new(),
        },
        rules: Rules { late_hold: "10".into(), other: "8 or more, deposit 1000".into() },
        info: Info {
            address: "1 Example Road".into(),
            parking: String::new(),
            payment: "cash".into(),
            returns: String::new(),
        },
        items: vec![Item {
            id: "i1".into(),
            kind: Kind::Price,
            group: String::new(),
            name: item.into(),
            prices: vec![large.into(), mid.into()],
            addons: vec![format!("pearls {} 10", label(lang, "addon_add"))],
            detail: String::new(),
            from: None,
            until: None,
            contacts_only: false,
            updated_at: String::new(),
        }],
        refuse: vec!["wholesale cost".into()],
        id_seq: 0,
    };
    let settings = ImportSettings::empty();
    let opts = ExportOpts { lang, include_contacts: false, settings: &settings, closures: &[] };
    let _ = (item, large, mid);
    export(&faq, &opts)
}

fn example_changes(lang: Lang) -> String {
    let item = match lang {
        Lang::ZhTw | Lang::ZhCn => "紅茶",
        Lang::Ja => "紅茶",
        Lang::Ko => "홍차",
        Lang::Es => "té",
        Lang::Fr => "thé",
        Lang::De => "Tee",
        Lang::Pt => "chá",
        _ => "black tea",
    };
    let large = match lang {
        Lang::ZhTw | Lang::ZhCn => "大杯 40",
        Lang::Ja => "大 40",
        Lang::Ko => "라지 40",
        _ => "large 40",
    };
    [
        format!("{} {}", label(lang, "header"), label(lang, "changes")),
        String::new(),
        format!("[{}]", label(lang, "section.prices")),
        format!("{}: {item}", label(lang, "item.name")),
        format!("{}: {large}", label(lang, "item.price")),
        String::new(),
        format!("[{}]", label(lang, "end")),
    ]
    .join("\n")
}

// --- text helpers ----------------------------------------------------------

fn extract_fences(text: &str) -> (String, bool) {
    if !text.contains("```") {
        return (text.to_string(), false);
    }
    let mut parts = Vec::new();
    let mut rest = text;
    let mut open = false;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(nl) = after.find('\n') else {
            parts.push(after.to_string());
            open = true;
            break;
        };
        let content = &after[nl + 1..];
        if let Some(end) = content.find("```") {
            parts.push(content[..end].trim_end_matches('\n').to_string());
            rest = &content[end + 3..];
        } else {
            parts.push(content.to_string());
            open = true;
            break;
        }
    }
    (parts.join("\n"), open)
}

fn strip_outer_quotes(s: &str) -> &str {
    let t = s.trim();
    let pairs = [('"', '"'), ('\'', '\''), ('「', '」'), ('“', '”'), ('『', '』')];
    for (a, b) in pairs {
        if t.starts_with(a) && t.ends_with(b) && t.chars().count() >= 2 {
            return t[a.len_utf8()..t.len() - b.len_utf8()].trim();
        }
    }
    t
}

fn decorate(raw: &str) -> String {
    let mut s = raw.trim();
    while s.starts_with('>') {
        s = s[1..].trim_start();
    }
    s = s.trim();
    if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
        // Keep the dash for refuse detection; callers strip it again. A field
        // line loses the list marker here so the label matches.
        if rest.contains(':') || rest.contains('：') {
            s = rest.trim();
        }
    }
    s.to_string()
}

fn version_of(line: &str) -> Option<u32> {
    let lower = line.to_lowercase();
    if !lower.contains("bageo") {
        return None;
    }
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'v' && bytes[i + 1].is_ascii_digit() {
            let mut n = 0u32;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                n = n.saturating_mul(10).saturating_add(u32::from(bytes[j] - b'0'));
                j += 1;
            }
            return Some(n);
        }
        i += 1;
    }
    None
}

fn split_field(line: &str) -> Option<(String, String)> {
    let mut byte = 0;
    for c in line.chars() {
        if c == ':' || c == '：' {
            let label = line[..byte].trim().trim_matches('*').trim().to_string();
            let value = strip_outer_quotes(line[byte + c.len_utf8()..].trim()).to_string();
            if label.is_empty() {
                return None;
            }
            return Some((label, clean_text(&value)));
        }
        byte += c.len_utf8();
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Hours,
    Closures,
    Rules,
    Info,
    Prices,
    Qa,
    Refuse,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    LastOrder,
    Holiday,
    RulesDays,
    RulesSlots,
    Length,
    Gap,
    Soonest,
    Horizon,
    Cancel,
    Late,
    Other,
    Address,
    Parking,
    Payment,
    Returns,
    Parcel,
    ItemName,
    Group,
    Price,
    Addon,
    Detail,
    Valid,
    Contacts,
    Question,
    Answer,
}

struct Catalog {
    sections: HashMap<String, Section>,
    fields: HashMap<String, Field>,
    days: HashMap<String, u8>,
    closed: HashSet<String>,
    yes: HashSet<String>,
    no: HashSet<String>,
    ends: HashSet<String>,
    changes: Vec<String>,
    tos: Vec<String>,
    units: Vec<(String, Unit)>,
    unlimited: HashSet<String>,
    forbidden: HashSet<String>,
}

#[derive(Clone, Copy)]
enum Unit {
    Minute,
    Hour,
    Day,
}

impl Catalog {
    fn load() -> Self {
        let mut cat = Self {
            sections: HashMap::new(),
            fields: HashMap::new(),
            days: HashMap::new(),
            closed: HashSet::new(),
            yes: HashSet::new(),
            no: HashSet::new(),
            ends: HashSet::new(),
            changes: Vec::new(),
            tos: Vec::new(),
            units: Vec::new(),
            unlimited: HashSet::new(),
            forbidden: forbidden_names(),
        };
        for (lang, key, value) in rows() {
            let _ = lang;
            let n = norm_label(value);
            if n.is_empty() {
                continue;
            }
            if let Some(day) = key.strip_prefix("day.").and_then(|rest| rest.chars().next()).and_then(|c| c.to_digit(10)) {
                if (1..=7).contains(&day) {
                    cat.days.insert(n.clone(), day as u8);
                }
            }
            match *key {
                "end" => {
                    cat.ends.insert(n);
                }
                "changes" => {
                    let packed = compact_marker(value);
                    if !packed.is_empty() && !cat.changes.contains(&packed) {
                        cat.changes.push(packed);
                    }
                }
                "closed" => {
                    cat.closed.insert(n);
                }
                "yes" => {
                    cat.yes.insert(n);
                }
                "no" | "no.alt" => {
                    cat.no.insert(n);
                }
                "to" => cat.tos.push(value.to_string()),
                "unlimited" => {
                    cat.unlimited.insert(n);
                }
                "section.hours" => {
                    cat.sections.insert(n, Section::Hours);
                }
                "section.closures" => {
                    cat.sections.insert(n, Section::Closures);
                }
                "section.rules" => {
                    cat.sections.insert(n, Section::Rules);
                }
                "section.info" => {
                    cat.sections.insert(n, Section::Info);
                }
                "section.prices" => {
                    cat.sections.insert(n, Section::Prices);
                }
                "section.qa" => {
                    cat.sections.insert(n, Section::Qa);
                }
                "section.refuse" => {
                    cat.sections.insert(n, Section::Refuse);
                }
                "hours.last_order" => {
                    cat.fields.insert(n, Field::LastOrder);
                }
                "hours.holiday" => {
                    cat.fields.insert(n, Field::Holiday);
                }
                "rules.days" => {
                    cat.fields.insert(n, Field::RulesDays);
                }
                "rules.slots" => {
                    cat.fields.insert(n, Field::RulesSlots);
                }
                "rules.length" => {
                    cat.fields.insert(n, Field::Length);
                }
                "rules.gap" => {
                    cat.fields.insert(n, Field::Gap);
                }
                "rules.soonest" => {
                    cat.fields.insert(n, Field::Soonest);
                }
                "rules.horizon" => {
                    cat.fields.insert(n, Field::Horizon);
                }
                "rules.cancel" => {
                    cat.fields.insert(n, Field::Cancel);
                }
                "rules.late" => {
                    cat.fields.insert(n, Field::Late);
                }
                "rules.other" => {
                    cat.fields.insert(n, Field::Other);
                }
                "info.address" => {
                    cat.fields.insert(n, Field::Address);
                }
                "info.parking" => {
                    cat.fields.insert(n, Field::Parking);
                }
                "info.payment" => {
                    cat.fields.insert(n, Field::Payment);
                }
                "info.returns" => {
                    cat.fields.insert(n, Field::Returns);
                }
                "info.parcel" => {
                    cat.fields.insert(n, Field::Parcel);
                }
                "item.name" => {
                    cat.fields.insert(n, Field::ItemName);
                }
                "item.group" => {
                    cat.fields.insert(n, Field::Group);
                }
                "item.price" => {
                    cat.fields.insert(n, Field::Price);
                }
                "item.addon" => {
                    cat.fields.insert(n, Field::Addon);
                }
                "item.detail" => {
                    cat.fields.insert(n, Field::Detail);
                }
                "item.valid" => {
                    cat.fields.insert(n, Field::Valid);
                }
                "item.contacts_only" => {
                    cat.fields.insert(n, Field::Contacts);
                }
                "qa.q" => {
                    cat.fields.insert(n, Field::Question);
                }
                "qa.a" => {
                    cat.fields.insert(n, Field::Answer);
                }
                k if k.starts_with("unit.minute") => cat.units.push((n, Unit::Minute)),
                k if k.starts_with("unit.hour") => cat.units.push((n, Unit::Hour)),
                k if k.starts_with("unit.day") => cat.units.push((n, Unit::Day)),
                _ => {}
            }
        }
        for (name, sec) in [("settings", Section::Settings), ("設定", Section::Settings), ("设置", Section::Settings)] {
            cat.sections.insert(norm_label(name), sec);
        }
        cat.fields.insert("q".into(), Field::Question);
        cat.fields.insert("a".into(), Field::Answer);
        cat.tos.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
        cat.units.sort_by_key(|(s, _)| std::cmp::Reverse(s.chars().count()));
        cat
    }

    fn section(&self, line: &str) -> Option<Section> {
        let inner = bracket_inner(line)?;
        self.sections.get(&norm_label(inner)).copied()
    }

    fn is_end(&self, line: &str) -> bool {
        bracket_inner(line).is_some_and(|inner| self.ends.contains(&norm_label(inner)))
    }

    fn is_changes_line(&self, line: &str) -> bool {
        let packed = compact_marker(line);
        self.changes.iter().any(|m| !m.is_empty() && packed.contains(m.as_str()))
    }

    fn field(&self, label: &str) -> Option<Field> {
        self.fields.get(&norm_label(label)).copied()
    }

    fn qa_alias(&self, label: &str) -> Option<Field> {
        match norm_label(label).as_str() {
            "q" => Some(Field::Question),
            "a" => Some(Field::Answer),
            _ => None,
        }
    }

    fn day(&self, label: &str) -> Option<u8> {
        self.days.get(&norm_label(label)).copied()
    }

    fn is_closed(&self, value: &str) -> bool {
        self.closed.contains(&norm_label(value))
    }

    fn is_yes(&self, value: &str) -> bool {
        let n = norm_label(value);
        self.yes.contains(&n) || n == "true"
    }

    /// A clear no, including a trailing period the word list does not have
    /// (`否。`, `no.`). Anything else filled in is not this.
    fn is_no(&self, value: &str) -> bool {
        let n = norm_label(value);
        if self.no.contains(&n) || n == "false" {
            return true;
        }
        let trimmed = n.trim_end_matches(|c: char| c.is_ascii_punctuation() || matches!(c, '。' | '！' | '？' | '、' | '，' | '；' | '：' | '…'));
        !trimmed.is_empty() && (self.no.contains(trimmed) || trimmed == "false")
    }

    fn forbidden(&self, label: &str) -> bool {
        self.forbidden.contains(&norm_label(label))
    }

    fn day_set(&self, value: &str) -> String {
        let mut days = BTreeSet::new();
        for part in split_list(value) {
            if let Some(d) = self.day(&part) {
                days.insert(d);
            }
        }
        days.into_iter().map(|d| char::from(b'0' + d)).collect()
    }
}

fn forbidden_names() -> HashSet<String> {
    [
        "appointment_mode",
        "appointment_accept",
        "appointment_reply",
        "appointment_calendar",
        "appointment_ui",
        "appointment_ask",
        "appointment_ask_custom",
        "appointment_caller_changes",
        "appointment_remind_sms",
        "appointment_hold_minutes",
        "appointment_event_reminder_minutes",
        "knowledge_notes",
        "contact_knowledge_notes",
        "shop_mode",
        "persona_mode",
        "about_work",
        "sms",
        "password",
        "token",
        "api_key",
        "開啟預約",
        "打开预约",
        "關閉預約",
        "关闭预约",
        "簡訊",
        "短信",
        "直接預約",
        "直接帮客人约",
        "settings",
    ]
    .into_iter()
    .map(norm_label)
    .collect()
}

fn bracket_inner(line: &str) -> Option<&str> {
    let s = line.trim().trim_start_matches('#').trim();
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return Some(inner.trim());
    }
    if let Some(inner) = s.strip_prefix('【').and_then(|r| r.strip_suffix('】')) {
        return Some(inner.trim());
    }
    if line.trim().starts_with('#') {
        let name = line.trim().trim_start_matches('#').trim();
        if !name.is_empty() && !name.to_lowercase().contains("bageo") {
            return Some(name);
        }
    }
    None
}

fn norm_label(s: &str) -> String {
    let folded = fold_width(&strip_marks(s.trim().trim_matches('*')));
    folded.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Marker match: drop spaces and punctuation so "changes-only", "（只改）" and
/// "Changes Only" still hit the table. Compared as a packed substring.
fn compact_marker(s: &str) -> String {
    norm_label(s).chars().filter(|c| !c.is_whitespace() && !is_marker_punct(*c)).collect()
}

fn is_marker_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '「' | '」' | '『' | '』' | '“' | '”' | '‘' | '’' | '（' | '）' | '【' | '】' | '《' | '》' | '：' | '，' | '。' | '、' | '！' | '？'
        )
}

fn norm_match(s: &str) -> String {
    norm_label(s)
}

fn strip_marks(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{200B}'
                    | '\u{200C}'
                    | '\u{200D}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{202A}'
                    | '\u{202B}'
                    | '\u{202C}'
                    | '\u{202D}'
                    | '\u{202E}'
                    | '\u{2060}'
                    | '\u{2066}'
                    | '\u{2067}'
                    | '\u{2068}'
                    | '\u{2069}'
                    | '\u{061C}'
                    | '\u{FEFF}'
            )
        })
        .collect()
}

fn fold_width(s: &str) -> String {
    s.chars()
        .map(|c| {
            let v = c as u32;
            if (0xFF01..=0xFF5E).contains(&v) {
                char::from_u32(v - 0xFF01 + 0x21).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn fold_digits(s: &str) -> String {
    fold_width(s)
        .chars()
        .map(|c| {
            let bases = ['\u{0660}', '\u{06F0}', '\u{0966}', '\u{0E50}'];
            for base in bases {
                let v = c as u32;
                let base_u = base as u32;
                if (base_u..base_u + 10).contains(&v) {
                    return char::from(b'0' + (v - base_u) as u8);
                }
            }
            c
        })
        .collect()
}

fn split_list(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if matches!(c, ',' | '，' | '、' | '،' | '；' | ';' | '؛' | '|') {
            let t = cur.trim().to_string();
            if !t.is_empty() {
                out.push(t);
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() {
        out.push(t);
    }
    if out.is_empty() {
        let t = s.trim().to_string();
        if !t.is_empty() {
            out.push(t);
        }
    }
    out
}

fn parse_periods(value: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in split_list(value) {
        if let Some(span) = parse_span(&part) {
            out.push(span);
        }
    }
    out
}

fn parse_span(value: &str) -> Option<(String, String)> {
    let folded = fold_digits(&strip_marks(value));
    let seps = ['-', '〜', '～', '~', '–', '—', '−'];
    let mut at = None;
    for (i, c) in folded.char_indices() {
        if seps.contains(&c) && i > 0 {
            at = Some(i);
            break;
        }
    }
    let i = at?;
    let left = parse_clock(&folded[..i])?;
    let right = parse_clock(&folded[i + folded[i..].chars().next()?.len_utf8()..])?;
    Some((left, right))
}

fn parse_clock(raw: &str) -> Option<String> {
    let mut s = fold_digits(&strip_marks(raw)).to_lowercase();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut shift = 0i32;
    let pm = s.contains("下午") || s.contains("晚上") || s.contains("pm") || s.contains("p.m");
    let am = s.contains("上午") || s.contains("早上") || s.contains("am") || s.contains("a.m");
    if pm {
        shift = 12;
    }
    for mark in ["下午", "晚上", "上午", "早上", "p.m.", "p.m", "a.m.", "a.m", "pm", "am"] {
        s = s.replace(mark, " ");
    }
    s = s.replace('時', ":").replace('时', ":").replace('點', ":").replace('点', ":").replace('시', ":");
    s = s.replace('分', "").replace("분", "").replace('時', "");
    s = s.replace(" h", "").replace('h', "");
    s = s.split_whitespace().collect::<Vec<_>>().join("");
    s = s.trim_matches(':').to_string();
    let (h, m) = if let Some((a, b)) = s.split_once(':') {
        (a.parse::<u32>().ok()?, b.parse::<u32>().ok().unwrap_or(0))
    } else {
        (s.parse::<u32>().ok()?, 0)
    };
    if m > 59 || h > 23 {
        return None;
    }
    let mut hour = h as i32;
    if shift == 12 && hour < 12 {
        hour += 12;
    }
    if am && hour == 12 {
        hour = 0;
    }
    if !(0..24).contains(&hour) {
        return None;
    }
    Some(format!("{hour:02}:{m:02}"))
}

fn parse_date(raw: &str) -> Result<NaiveDate, ()> {
    let s = fold_digits(&strip_marks(raw));
    let s = s.trim();
    if s.is_empty() {
        return Err(());
    }
    if let Some(rest) = s.strip_prefix("民國") {
        return ymd_parts(rest, true);
    }
    if s.contains('年') {
        return ymd_parts(s, false);
    }
    let parts: Vec<&str> = s.split(|c: char| c == '-' || c == '/' || c == '.').filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 {
        return Err(());
    }
    let nums: Vec<u32> = parts.iter().map(|p| p.parse().map_err(|_| ())).collect::<Result<_, _>>()?;
    if nums[0] >= 1000 {
        return date(nums[0], nums[1], nums[2]);
    }
    // 116/9/30 is a ROC year. Two digits are not: 31.12.27 is a day first in much of Europe.
    if (100..=199).contains(&nums[0]) && nums[2] < 1000 {
        let year = nums[0].checked_add(1911).ok_or(())?;
        return date(year, nums[1], nums[2]);
    }
    if nums[2] >= 1000 {
        if nums[0] <= 12 && nums[1] <= 12 {
            return Err(());
        }
        if nums[0] > 12 && nums[1] <= 12 {
            return date(nums[2], nums[1], nums[0]);
        }
        if nums[0] <= 12 && nums[1] > 12 {
            return date(nums[2], nums[0], nums[1]);
        }
    }
    Err(())
}

fn ymd_parts(s: &str, roc: bool) -> Result<NaiveDate, ()> {
    let nums = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u32>().map_err(|_| ()))
        .collect::<Result<Vec<_>, _>>()?;
    if nums.len() < 3 {
        return Err(());
    }
    let year = if roc { nums[0].checked_add(1911).ok_or(())? } else { nums[0] };
    date(year, nums[1], nums[2])
}

fn date(y: u32, m: u32, d: u32) -> Result<NaiveDate, ()> {
    NaiveDate::from_ymd_opt(y as i32, m, d).ok_or(())
}

/// Both sides, one side, or a single day (no separator: from and until are that day).
fn parse_valid(value: &str, cat: &Catalog) -> Result<(Option<NaiveDate>, Option<NaiveDate>), ()> {
    let folded = fold_digits(&strip_marks(value));
    let trimmed = folded.trim();
    let lower = trimmed.to_lowercase();
    for word in &cat.tos {
        let w = word.to_lowercase();
        if lower == w {
            return Err(());
        }
        if lower.starts_with(&w) && trimmed[w.len()..].starts_with(char::is_whitespace) {
            let rest = trimmed[w.len()..].trim();
            if !rest.is_empty() && !rest.to_lowercase().contains(&format!(" {w} ")) && split_range(rest, cat).1.is_none() {
                return Ok((None, Some(parse_date(rest)?)));
            }
        }
        let tail = format!(" {w}");
        if lower.ends_with(&tail) {
            let end = trimmed.len() - w.len();
            let left = trimmed[..end].trim();
            if !left.is_empty() && split_range(left, cat).1.is_none() {
                return Ok((Some(parse_date(left)?), None));
            }
        }
    }
    let (from, to) = parse_range(value, cat)?;
    Ok((Some(from), Some(to)))
}

fn parse_range(value: &str, cat: &Catalog) -> Result<(NaiveDate, NaiveDate), ()> {
    let (left, right) = split_range(value, cat);
    let from = parse_date(&left)?;
    let to = match right {
        Some(r) => parse_date(&r)?,
        None => from,
    };
    if to < from {
        return Err(());
    }
    Ok((from, to))
}

fn split_range(value: &str, cat: &Catalog) -> (String, Option<String>) {
    let folded = fold_digits(&strip_marks(value));
    let lower = folded.to_lowercase();
    for word in &cat.tos {
        let w = word.to_lowercase();
        let padded = format!(" {w} ");
        if let Some(i) = lower.find(&padded) {
            let left = folded[..i].trim().to_string();
            let right = folded[i + padded.len()..].trim().to_string();
            if !left.is_empty() && !right.is_empty() {
                return (left, Some(right));
            }
        }
        if word.chars().any(|c| !c.is_ascii()) {
            if let Some(i) = folded.find(word.as_str()) {
                let left = folded[..i].trim().to_string();
                let right = folded[i + word.len()..].trim().to_string();
                if !left.is_empty() && !right.is_empty() && left.chars().any(|c| c.is_ascii_digit()) {
                    return (left, Some(right));
                }
            }
        }
    }
    for (i, c) in folded.char_indices() {
        if matches!(c, '~' | '～' | '〜' | '至') {
            let left = folded[..i].trim().to_string();
            let right = folded[i + c.len_utf8()..].trim().to_string();
            if !left.is_empty() && !right.is_empty() && left.chars().any(|ch| ch.is_ascii_digit()) {
                return (left, Some(right));
            }
        }
    }
    (folded.trim().to_string(), None)
}

fn parse_minutes(value: &str, cat: &Catalog) -> Result<u32, ()> {
    let n = norm_label(value);
    if cat.unlimited.contains(&n) || n == "0" {
        return Ok(0);
    }
    let folded = fold_digits(&strip_marks(value)).to_lowercase();
    let folded = folded.split_whitespace().collect::<Vec<_>>().join(" ");
    let digits: String = folded.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Err(());
    }
    let num: u32 = digits.parse().map_err(|_| ())?;
    let rest = folded[digits.len()..].trim();
    let rest_n = norm_label(rest);
    for (word, unit) in &cat.units {
        if rest_n == *word || rest_n.starts_with(word) {
            return Ok(match unit {
                Unit::Minute => num,
                Unit::Hour => num.saturating_mul(60),
                Unit::Day => num.saturating_mul(24 * 60),
            });
        }
    }
    Err(())
}

fn parse_days(value: &str, cat: &Catalog) -> Result<u32, ()> {
    let mins = parse_minutes(value, cat)?;
    if mins == 0 {
        return Err(());
    }
    if mins % (24 * 60) == 0 {
        return Ok(mins / (24 * 60));
    }
    Err(())
}


