// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The "things people ask" book: the file, the text that goes into a call, and
//! (in [import]) reading, comparing and writing the text an outside AI produces.
//!
//! The book is not part of settings. Settings are sent to the page as one
//! object; this file stays on its own. A call reads the snapshot it started
//! with ([crate::call_snap::FaqSnap]): every write here publishes a new one.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::locale::Lang;

pub mod import;

pub use import::{
    apply, diff, export, finish_undo, guide, guide_changes, guide_with_current, parse, plan_undo, undo, ExportOpts, ImportSettings, LineError,
    NotApplied, Parsed, Preview, SettingChange, UndoPlan, UndoSnapshot,
};

/// `config/faq.json` under the data folder.
pub const FILE_NAME: &str = "faq.json";
/// One undo of the last import. Not under `config/`, so a settings backup skips it.
pub const UNDO_NAME: &str = "faq_undo.json";
/// Written before an import changes the book. Replaces [UNDO_NAME] only after
/// the import has finished, so a cut power does not undo the wrong generation.
pub const UNDO_PENDING: &str = "faq_undo.pending.json";
/// Format this program writes. A higher number is a newer program's file.
pub const FILE_VERSION: u32 = 1;
/// Spoken text, public and contacts-only together, in grapheme clusters.
pub const PROMPT_MAX: usize = 6_000;
/// Import text, in bytes.
pub const IMPORT_MAX_BYTES: usize = 512 * 1024;
pub const MAX_ITEMS: usize = 500;
pub const NAME_MAX: usize = 80;
pub const PRICE_LINES: usize = 8;
pub const ADDON_LINES: usize = 10;
pub const LINE_MAX: usize = 80;
pub const DETAIL_MAX: usize = 300;
pub const REFUSE_MAX: usize = 20;
pub const REFUSE_MAX_CHARS: usize = 60;
pub const REASON_MAX: usize = 40;
pub const SHORT_MAX: usize = 80;
pub const NOTE_MAX: usize = 300;
/// Cancel-ahead, in minutes. 0 means no limit. 30 days.
pub const CANCEL_MAX_MINUTES: u32 = 30 * 24 * 60;

/// One lock for save, import apply, and undo. A `const` mutex is a new lock on
/// every use, so two writes with the same `rev` could both land.
static WRITE: Mutex<()> = Mutex::new(());

pub(crate) fn with_write<T>(f: impl FnOnce() -> T) -> T {
    let binding = &WRITE;
    let _write = binding.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

fn is_false(v: &bool) -> bool {
    !v
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// What a caller sees: one grapheme cluster, never cut between a base and its
/// marks, a joiner, or the parts of an emoji.
pub fn grapheme_len(s: &str) -> usize {
    s.graphemes(true).count()
}

/// The first `max` grapheme clusters of `s`.
pub fn take_visible(s: &str, max: usize) -> String {
    s.graphemes(true).take(max).collect()
}

/// Control characters out, the way notes are cleaned. Direction marks and
/// joiners stay: they are not controls, and the text is kept as written.
pub fn clean_text(s: &str) -> String {
    s.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect()
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    take_visible(clean_text(s).trim(), max)
}

pub(crate) fn clip_line(s: &str, max: usize) -> String {
    let one: String = clean_text(s).split_whitespace().collect::<Vec<_>>().join(" ");
    take_visible(one.trim(), max)
}

/// A line the caller should not hear: two question marks in a row, half-width,
/// full-width, or one of each. One question mark is a question, not this.
/// Computed when reading, not stored.
pub fn line_unsure(line: &str) -> bool {
    let mut prev = false;
    for c in line.chars() {
        let q = c == '?' || c == '？';
        if q && prev {
            return true;
        }
        prev = q;
    }
    false
}

/// A price line the caller should not hear. Computed when reading, not stored.
pub fn price_unsure(line: &str) -> bool {
    line_unsure(line)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Price,
    Qa,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayHours {
    /// Monday is 1, Sunday is 7.
    pub day: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub closed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub periods: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HoursBook {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub week: Vec<DayHours>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_order: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub holiday: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rules {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub late_hold: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub other: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Info {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parking: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub payment: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub returns: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addons: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub contacts_only: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
}

impl Item {
    /// Any price line the caller should not hear. Not stored.
    pub fn unsure(&self) -> bool {
        self.prices.iter().any(|p| price_unsure(p))
    }

    pub fn speakable_prices(&self) -> impl Iterator<Item = &str> {
        self.prices.iter().filter(|p| !price_unsure(p)).map(String::as_str)
    }

    /// Nothing but a name: not sent to the model.
    pub fn name_only(&self) -> bool {
        self.group.is_empty()
            && self.speakable_prices().next().is_none()
            && self.addons.is_empty()
            && self.detail.trim().is_empty()
            && self.from.is_none()
            && self.until.is_none()
    }

    /// `today` is inside `from`..=`until` when those are set. A date that does
    /// not read counts as open, so a bad date does not hide the item.
    pub fn on_sale(&self, today: NaiveDate) -> bool {
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
        if self.from.as_deref().and_then(day).is_some_and(|d| today < d) {
            return false;
        }
        if self.until.as_deref().and_then(day).is_some_and(|d| today > d) {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faq {
    pub version: u32,
    pub rev: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "HoursBook::is_empty")]
    pub hours: HoursBook,
    #[serde(default, skip_serializing_if = "Rules::is_empty")]
    pub rules: Rules,
    #[serde(default, skip_serializing_if = "Info::is_empty")]
    pub info: Info,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refuse: Vec<String>,
    /// Highest item number ever given (`iN`). Never goes down, so a deleted id
    /// is not handed out again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id_seq: u64,
}

impl HoursBook {
    fn is_empty(&self) -> bool {
        self.week.is_empty() && self.last_order.is_empty() && self.holiday.is_empty() && self.note.is_empty()
    }
}

impl Rules {
    fn is_empty(&self) -> bool {
        self.late_hold.is_empty() && self.other.is_empty()
    }
}

impl Info {
    fn is_empty(&self) -> bool {
        self.address.is_empty() && self.parking.is_empty() && self.payment.is_empty() && self.returns.is_empty()
    }
}

impl Default for Faq {
    fn default() -> Self {
        Self::empty()
    }
}

impl Faq {
    pub fn empty() -> Self {
        Self {
            version: FILE_VERSION,
            rev: 0,
            updated_at: String::new(),
            hours: HoursBook::default(),
            rules: Rules::default(),
            info: Info::default(),
            items: Vec::new(),
            refuse: Vec::new(),
            id_seq: 0,
        }
    }

    /// The highest `iN` already used, including ones no longer in the list.
    pub fn high_id(&self) -> u64 {
        let mut max = self.id_seq;
        for item in &self.items {
            if let Some(n) = item.id.strip_prefix('i').and_then(|s| s.parse().ok()) {
                max = max.max(n);
            }
        }
        max
    }

    /// The next item id. It is never one that was used before.
    pub fn alloc_id(&mut self) -> String {
        let n = self.high_id().saturating_add(1);
        self.id_seq = n;
        format!("i{n}")
    }

    pub fn is_empty(&self) -> bool {
        self.hours.is_empty() && self.rules.is_empty() && self.info.is_empty() && self.items.is_empty() && self.refuse.is_empty()
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
}

/// Why a write did not land.
#[derive(Debug)]
pub enum SaveError {
    /// `rev` is not the one this write was based on. The page says the book was just changed.
    Changed { current: u64 },
    /// The file is from a newer program. The page can show it; nothing here writes.
    Newer { version: u32 },
    /// The text was too big, or from a newer text format, or there is nothing to undo.
    Rejected(&'static str),
    Io(io::Error),
}

impl SaveError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Changed { .. } => "just_changed",
            Self::Newer { .. } => "newer",
            Self::Rejected(reason) => reason,
            Self::Io(_) => "io",
        }
    }

    pub fn just_changed(&self) -> bool {
        matches!(self, Self::Changed { .. })
    }
}

/// What [Store::load] found. A call uses [Loaded::for_call]: a missing, newer
/// or unreadable file is an empty book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    Empty,
    Ready(Faq),
    Newer { version: u32 },
    Unreadable,
}

impl Loaded {
    pub fn for_call(&self) -> Faq {
        match self {
            Self::Ready(faq) => faq.clone(),
            _ => Faq::empty(),
        }
    }

    pub fn writable(&self) -> bool {
        !matches!(self, Self::Newer { .. })
    }

    pub fn faq(&self) -> Option<&Faq> {
        match self {
            Self::Ready(faq) => Some(faq),
            _ => None,
        }
    }
}

/// `root` is the data folder (`config/` lives under it).
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn faq_path(&self) -> PathBuf {
        self.root.join("config").join(FILE_NAME)
    }

    pub fn undo_path(&self) -> PathBuf {
        self.root.join(UNDO_NAME)
    }

    pub fn pending_undo_path(&self) -> PathBuf {
        self.root.join(UNDO_PENDING)
    }

    pub fn load(&self) -> Loaded {
        with_write(|| self.load_locked())
    }

    fn load_locked(&self) -> Loaded {
        let path = self.faq_path();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Empty,
            Err(_) => return Loaded::Unreadable,
        };
        match peek(&bytes) {
            Peek::Newer(version) => Loaded::Newer { version },
            Peek::Ok => match serde_json::from_slice::<Faq>(&bytes) {
                Ok(mut faq) if faq.version <= FILE_VERSION => {
                    faq.id_seq = faq.high_id();
                    Loaded::Ready(faq)
                }
                Ok(faq) => Loaded::Newer { version: faq.version },
                Err(_) => {
                    quarantine(&path);
                    Loaded::Unreadable
                }
            },
            Peek::Broken => {
                quarantine(&path);
                Loaded::Unreadable
            }
        }
    }

    /// Write `faq` if `expected_rev` is still the file's `rev`. The saved book
    /// has `rev` one higher. A missing file expects 0.
    pub fn save(&self, faq: &Faq, expected_rev: u64) -> Result<Faq, SaveError> {
        let saved = with_write(|| self.save_locked(faq, expected_rev));
        if saved.is_ok() {
            crate::call_snap::faq_changed(&self.root);
        }
        saved
    }

    fn save_locked(&self, faq: &Faq, expected_rev: u64) -> Result<Faq, SaveError> {
        match self.load_locked() {
            Loaded::Newer { version } => return Err(SaveError::Newer { version }),
            Loaded::Ready(cur) if cur.rev != expected_rev => return Err(SaveError::Changed { current: cur.rev }),
            Loaded::Empty | Loaded::Unreadable if expected_rev != 0 => {
                return Err(SaveError::Changed { current: 0 });
            }
            _ => {}
        }
        import::settle_pending(self, expected_rev);
        let mut next = faq.clone();
        next.version = FILE_VERSION;
        next.id_seq = next.high_id();
        next.rev = expected_rev.saturating_add(1);
        next.updated_at = now_stamp();
        next.hours.week.retain(|d| (1..=7).contains(&d.day));
        write_faq(&self.faq_path(), &next)?;
        Ok(next)
    }

    /// A backup just replaced `config/faq.json` with `staged`. The saved `rev`
    /// becomes one past both the book that was here and the one in the backup,
    /// under the same lock as [Self::save]. The import undo is dropped: it
    /// belongs to the book from before the restore.
    pub fn restore_replaced(&self, staged: &Path) -> io::Result<()> {
        let bytes = std::fs::read(staged)?;
        with_write(|| {
            let previous = match self.load_locked() {
                Loaded::Ready(faq) => faq.rev,
                _ => 0,
            };
            // One that does not read goes in as it is, and the next read sets it
            // aside. It does not stop the rest of the restore.
            let mut body = bytes;
            if let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&body) {
                let restored = value.get("rev").and_then(serde_json::Value::as_u64).unwrap_or(0);
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("rev".into(), serde_json::json!(restored.max(previous).saturating_add(1)));
                }
                body = serde_json::to_vec_pretty(&value).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            }
            if !body.ends_with(b"\n") {
                body.push(b'\n');
            }
            // Before the write: a cut after it must not leave an undo that looks current.
            let _ = std::fs::remove_file(self.undo_path());
            let _ = std::fs::remove_file(self.pending_undo_path());
            write_atomic(&self.faq_path(), &body)
        })
    }
}

enum Peek {
    Ok,
    Newer(u32),
    Broken,
}

fn peek(bytes: &[u8]) -> Peek {
    let value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(_) => return Peek::Broken,
    };
    let Some(obj) = value.as_object() else {
        return Peek::Broken;
    };
    match obj.get("version") {
        None => Peek::Ok,
        Some(serde_json::Value::Number(n)) => match n.as_u64() {
            Some(v) if v > u64::from(FILE_VERSION) => Peek::Newer(v as u32),
            Some(_) => Peek::Ok,
            None => Peek::Broken,
        },
        Some(_) => Peek::Broken,
    }
}

fn write_faq(path: &Path, faq: &Faq) -> Result<(), SaveError> {
    let body = serde_json::to_vec_pretty(faq).map_err(|e| SaveError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    let mut body = body;
    if !body.ends_with(b"\n") {
        body.push(b'\n');
    }
    write_atomic(path, &body).map_err(SaveError::Io)
}

pub(crate) fn write_atomic(path: &Path, body: &[u8]) -> io::Result<()> {
    let tmp = tmp_for(path);
    crate::private_file::write_atomic(path, &tmp, body)
}

fn tmp_for(path: &Path) -> PathBuf {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("faq.json");
    path.with_file_name(format!(".{name}.tmp"))
}

/// Rename a file that does not read. Never overwrites one already set aside.
fn quarantine(path: &Path) {
    let base = path.with_file_name("faq.json.unreadable");
    let dest = if !base.exists() {
        base
    } else {
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ");
        let mut n = 0u32;
        loop {
            let name = if n == 0 {
                format!("faq.json.unreadable.{stamp}")
            } else {
                format!("faq.json.unreadable.{stamp}-{n}")
            };
            let cand = path.with_file_name(name);
            if !cand.exists() {
                break cand;
            }
            n += 1;
        }
    };
    if std::fs::rename(path, &dest).is_err() {
        tracing::warn!("faq file did not read and could not be renamed aside");
    } else {
        tracing::warn!("faq file did not read; renamed aside");
    }
}

/// The book or the time off under `root` holds something about the owner: a
/// backup of it is personal data. Reads the files as they are and moves none.
pub(crate) fn holds_personal(root: &Path) -> bool {
    let book = std::fs::read(Store::new(root).faq_path()).is_ok_and(|bytes| {
        // One that does not read, or is a newer program's, may hold anything.
        match peek(&bytes) {
            Peek::Ok => serde_json::from_slice::<Faq>(&bytes).map_or(true, |f| !f.is_empty()),
            _ => true,
        }
    });
    book || crate::closures::has_reason(&root.join("config").join(crate::closures::FILE_NAME))
}

/// A day off, with the optional reason the later change stores on the closures file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureNote {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub reason: Option<String>,
}

impl Serialize for ClosureNote {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("ClosureNote", 3)?;
        st.serialize_field("from", &self.from.format("%Y-%m-%d").to_string())?;
        st.serialize_field("to", &self.to.format("%Y-%m-%d").to_string())?;
        st.serialize_field("reason", &self.reason)?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for ClosureNote {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            from: String,
            to: String,
            #[serde(default)]
            reason: Option<String>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(serde::de::Error::custom);
        Ok(Self { from: day(&raw.from)?, to: day(&raw.to)?, reason: raw.reason.filter(|r| !r.is_empty()) })
    }
}

/// Booking fields that live in settings, spoken in the same block when the caller has them.
/// Empty means "do not add those lines".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenSettings {
    pub booking_on: bool,
    pub hours: Vec<crate::booking::Hours>,
    pub minutes: u32,
    pub buffer_minutes: u32,
    pub min_notice_minutes: u32,
    pub horizon_days: u32,
    /// 0 is "no limit" and is not spoken: it is also the unset value.
    pub cancel_notice_minutes: u32,
    pub parcel: String,
}

impl SpokenSettings {
    pub fn empty() -> Self {
        Self {
            booking_on: false,
            hours: Vec::new(),
            minutes: 0,
            buffer_minutes: 0,
            min_notice_minutes: 0,
            horizon_days: 0,
            cancel_notice_minutes: 0,
            parcel: String::new(),
        }
    }
}

impl Default for SpokenSettings {
    fn default() -> Self {
        Self::empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptBlock {
    pub text: String,
    /// Item ids that did not fit, whole item left out.
    pub omitted: Vec<String>,
    /// Fixed sections (hours, closures, rules, info, refuse) that did not fit.
    /// Label keys, so the caller can say which were left out.
    pub skipped_fixed: Vec<&'static str>,
}

/// The data section only. The locked rules around it are added by the call prompt.
/// No book, no closures and no spoken settings: an empty string.
pub fn prompt_block(
    faq: &Faq,
    closures: &[ClosureNote],
    spoken: &SpokenSettings,
    today: NaiveDate,
    lang: Lang,
    contact: bool,
) -> PromptBlock {
    let mut fixed: Vec<(&'static str, String)> = Vec::new();
    push_fixed(&mut fixed, "section.hours", hours_text(faq, lang));
    push_fixed(&mut fixed, "section.closures", closures_text(closures, lang));
    push_fixed(&mut fixed, "section.rules", rules_text(faq, spoken, lang));
    push_fixed(&mut fixed, "section.info", info_text(faq, spoken, lang));
    push_fixed(&mut fixed, "section.refuse", refuse_text(faq, lang));

    let mut items: Vec<(String, String, u8)> = Vec::new();
    for item in &faq.items {
        if item.contacts_only && !contact {
            continue;
        }
        if !item.on_sale(today) || item.name_only() {
            continue;
        }
        let Some(text) = item_text(item, lang) else { continue };
        let ord = if item.kind == Kind::Qa { 0 } else { 1 };
        items.push((item.id.clone(), text, ord));
    }
    items.sort_by_key(|(_, _, ord)| *ord);

    let mut used = 0usize;
    let mut kept = Vec::new();
    let mut skipped_fixed = Vec::new();
    for (key, block) in fixed {
        let add = grapheme_len(&block) + if kept.is_empty() { 0 } else { 2 };
        if used + add <= PROMPT_MAX {
            used += add;
            kept.push(block);
        } else {
            skipped_fixed.push(key);
        }
    }
    let mut omitted = Vec::new();
    for (id, text, _) in items {
        let add = grapheme_len(&text) + if kept.is_empty() { 0 } else { 2 };
        if used + add <= PROMPT_MAX {
            used += add;
            kept.push(text);
        } else {
            omitted.push(id);
        }
    }
    PromptBlock { text: kept.join("\n\n"), omitted, skipped_fixed }
}

fn push_fixed(out: &mut Vec<(&'static str, String)>, key: &'static str, block: Option<String>) {
    if let Some(b) = block {
        if !b.trim().is_empty() {
            out.push((key, b));
        }
    }
}

fn hours_text(faq: &Faq, lang: Lang) -> Option<String> {
    if faq.hours.is_empty() {
        return None;
    }
    let mut lines = vec![format!("[{}]", label(lang, "section.hours"))];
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
    if let Some(v) = speakable(&faq.hours.last_order) {
        lines.push(format!("{}: {v}", label(lang, "hours.last_order")));
    }
    if let Some(v) = speakable(&faq.hours.holiday) {
        lines.push(format!("{}: {v}", label(lang, "hours.holiday")));
    }
    if let Some(v) = speakable(&faq.hours.note) {
        lines.push(v.to_string());
    }
    (lines.len() > 1).then(|| crate::spoken_clock::with_times_said(&lines.join("\n"), lang))
}

fn closures_text(closures: &[ClosureNote], lang: Lang) -> Option<String> {
    if closures.is_empty() {
        return None;
    }
    let to = label(lang, "to");
    let mut lines = vec![format!("[{}]", label(lang, "section.closures"))];
    for c in closures {
        let span = if c.from == c.to {
            c.from.format("%Y-%m-%d").to_string()
        } else {
            format!("{} {to} {}", c.from.format("%Y-%m-%d"), c.to.format("%Y-%m-%d"))
        };
        match c.reason.as_deref().and_then(speakable) {
            Some(r) => lines.push(format!("{span}: {r}")),
            None => lines.push(span),
        }
    }
    Some(lines.join("\n"))
}

fn rules_text(faq: &Faq, spoken: &SpokenSettings, lang: Lang) -> Option<String> {
    let mut lines = vec![format!("[{}]", label(lang, "section.rules"))];
    if spoken.booking_on {
        if !spoken.hours.is_empty() {
            let days = spoken_days(&spoken.hours, lang);
            if !days.is_empty() {
                lines.push(format!("{}: {days}", label(lang, "rules.days")));
            }
            let slots = spoken_slots(&spoken.hours);
            if !slots.is_empty() {
                lines.push(crate::spoken_clock::with_times_said(&format!("{}: {slots}", label(lang, "rules.slots")), lang));
            }
        }
        if spoken.minutes > 0 {
            lines.push(format!("{}: {}", label(lang, "rules.length"), minutes_text(spoken.minutes, lang)));
        }
        if spoken.buffer_minutes > 0 {
            lines.push(format!("{}: {}", label(lang, "rules.gap"), minutes_text(spoken.buffer_minutes, lang)));
        }
        if spoken.min_notice_minutes > 0 {
            lines.push(format!("{}: {}", label(lang, "rules.soonest"), minutes_text(spoken.min_notice_minutes, lang)));
        }
        if spoken.horizon_days > 0 {
            lines.push(format!("{}: {}", label(lang, "rules.horizon"), days_text(spoken.horizon_days, lang)));
        }
        if spoken.cancel_notice_minutes > 0 {
            lines.push(format!("{}: {}", label(lang, "rules.cancel"), minutes_text(spoken.cancel_notice_minutes, lang)));
        }
    }
    if let Some(v) = speakable(&faq.rules.late_hold) {
        lines.push(format!("{}: {v}", label(lang, "rules.late")));
    }
    if let Some(v) = speakable(&faq.rules.other) {
        lines.push(format!("{}: {v}", label(lang, "rules.other")));
    }
    (lines.len() > 1).then(|| lines.join("\n"))
}

fn info_text(faq: &Faq, spoken: &SpokenSettings, lang: Lang) -> Option<String> {
    let mut lines = vec![format!("[{}]", label(lang, "section.info"))];
    let add = |lines: &mut Vec<String>, key: &str, value: &str| {
        if let Some(v) = speakable(value) {
            lines.push(format!("{}: {v}", label(lang, key)));
        }
    };
    add(&mut lines, "info.address", &faq.info.address);
    add(&mut lines, "info.parking", &faq.info.parking);
    add(&mut lines, "info.payment", &faq.info.payment);
    add(&mut lines, "info.returns", &faq.info.returns);
    add(&mut lines, "info.parcel", &spoken.parcel);
    (lines.len() > 1).then(|| lines.join("\n"))
}

fn refuse_text(faq: &Faq, lang: Lang) -> Option<String> {
    // A doubtful "??" line stays here: leaving it out would let the AI answer it.
    let rows: Vec<_> = faq.refuse.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    if rows.is_empty() {
        return None;
    }
    let mut lines = vec![format!("[{}]", label(lang, "section.refuse"))];
    for r in rows {
        lines.push(format!("- {r}"));
    }
    Some(lines.join("\n"))
}

/// The name a line is spoken under. A category stays on the line, so one item
/// picked on its own is still "熱飲 紅茶", not a bare "紅茶". No category: the
/// name alone, as before.
fn titled(item: &Item) -> String {
    if item.group.is_empty() {
        item.name.clone()
    } else {
        format!("{} {}", item.group, item.name)
    }
}

fn item_text(item: &Item, lang: Lang) -> Option<String> {
    let mut lines = Vec::new();
    let title = titled(item);
    match item.kind {
        Kind::Qa => {
            if speakable(&item.detail).is_none() {
                return None;
            }
            lines.push(title);
            if let Some(d) = speakable(&item.detail) {
                lines.push(if item.group.is_empty() { d.to_string() } else { format!("{} {d}", item.group) });
            }
        }
        Kind::Price => {
            for p in item.speakable_prices() {
                lines.push(format!("{title} {p}"));
            }
            // An add-on is extra money on the item, not another item at that price.
            // The words come from the same label table as the other field names.
            let extra = label(lang, "item.addon_extra");
            for a in item.addons.iter().filter_map(|a| speakable(a)) {
                lines.push(format!("{title} | {extra}: {a}"));
            }
            if let Some(d) = speakable(&item.detail) {
                lines.push(format!("{title}: {d}"));
            }
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// Free text the caller may hear. Empty, or a line marked unsure, is left out.
fn speakable(value: &str) -> Option<&str> {
    let v = value.trim();
    if v.is_empty() || line_unsure(v) {
        None
    } else {
        Some(v)
    }
}

fn spoken_days(hours: &[crate::booking::Hours], lang: Lang) -> String {
    let mut days = Vec::new();
    for row in hours {
        for ch in row.days.chars() {
            if ('1'..='7').contains(&ch) && !days.contains(&ch) {
                days.push(ch);
            }
        }
    }
    days.sort();
    days.into_iter().map(|d| label(lang, &format!("day.{}", d))).collect::<Vec<_>>().join(", ")
}

fn spoken_slots(hours: &[crate::booking::Hours]) -> String {
    let mut slots = Vec::new();
    for row in hours {
        let slot = format!("{}-{}", row.from, row.to);
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    slots.join(", ")
}

pub(crate) fn minutes_text(mins: u32, lang: Lang) -> String {
    if mins > 0 && mins % (24 * 60) == 0 {
        return days_text(mins / (24 * 60), lang);
    }
    if mins > 0 && mins % 60 == 0 {
        let n = mins / 60;
        let unit = if n == 1 { label(lang, "unit.hour") } else { label(lang, "unit.hours") };
        return format!("{n} {unit}");
    }
    let unit = if mins == 1 { label(lang, "unit.minute") } else { label(lang, "unit.minutes") };
    format!("{mins} {unit}")
}

fn days_text(days: u32, lang: Lang) -> String {
    let unit = if days == 1 { label(lang, "unit.day") } else { label(lang, "unit.days") };
    format!("{days} {unit}")
}

/// Field and section names from `data/words/faq_format.json`. Other languages use English.
pub fn label(lang: Lang, key: &str) -> &'static str {
    lookup(lang, key).or_else(|| lookup(Lang::En, key)).unwrap_or("")
}

fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    let code = match lang {
        Lang::Ext(_) => "en",
        other => other.code(),
    };
    rows().iter().find(|(l, k, _)| *l == code && *k == key).map(|(_, _, v)| *v)
}

pub(crate) fn rows() -> &'static [(&'static str, &'static str, &'static str)] {
    *crate::core_pack::words::faq_format::ROWS
}

/// Every language code that has its own field names. English is the fallback.
pub fn label_langs() -> Vec<&'static str> {
    let mut out = Vec::new();
    for (lang, _, _) in rows() {
        if !out.contains(lang) {
            out.push(*lang);
        }
    }
    out
}

pub(crate) fn now_stamp() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod call_tests;
#[cfg(test)]
mod tests;
