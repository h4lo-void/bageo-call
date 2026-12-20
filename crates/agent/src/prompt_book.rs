// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The prompt book: the words the models are told, kept as data instead of
//! in the code that uses them.
//!
//! - The words are in `data/prompts/<language>.json` (one file per language
//!   the words are written in; the file format and the rules are in
//!   [bageo_packs::prompts]). A text is a string, or a list of lines for a
//!   text of several paragraphs: one paragraph a line reads and diffs well.
//!   `build.rs` puts them into the program's data pack ([crate::core_pack]),
//!   table `prompts`: one row per text, id `<language>/<key>`, with the text
//!   and whether it is `locked`. The program reads them from there only.
//! - The code holds a [Text] for each one it uses (see [prompt_texts], once a
//!   module): a name, looked up by that name each time it is read (no place
//!   in the book is remembered), in the data the code runs on
//!   ([crate::call_snap]): the call's own snapshot inside a call, else the
//!   one published last.
//! - Changing the words, or adding a language file, changes no code. A new
//!   text is one entry in the file and one line where its handle is declared.
//! - The checks below keep the two in step: every handle has its text, and
//!   no text is left in a file without a handle.
//! - "Check for updates" ([crate::pack_update]) may bring changed texts (the
//!   `prompts` table of the data pack download, [crate::update_pack]). They
//!   are laid over the built-in ones, text by text ([Overrides], the
//!   `prompts` part of a snapshot): a key this Bageo does not have, a locked
//!   text (a rule of the product) or a text that fails
//!   [bageo_packs::check_text] keeps the built-in words. The new texts are
//!   published as a new snapshot: the next call reads them, a call going on
//!   keeps its own; "Restore" publishes the built-in ones again. Changed
//!   texts no snapshot holds any more are freed.
//!
//! How texts are put together into a prompt stays in the code that does it
//! ([crate::prompts] and the modules of each kind of call): the book holds
//! the words, not the rules. A sentence with values in it is a text with
//! `{name}` placeholders, filled in where it is used ([Text::fill]); which
//! sentence is used when, and what the values are, stays in the code.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use bageo_packs::prompts as rules;
use bageo_packs::{rule, Issue};
use cretula::frozen::pack::{Frozen, ValueRef};
use tracing::{info, warn};

use crate::call_snap::{self, CallSnap};
use crate::core_pack::PROMPTS_TABLE;

/// The format of the files this program reads.
pub const FORMAT: u64 = rules::BOOK_FORMAT;

/// The version of the built-in texts (YYYYMMDDNN). A download is used only
/// when it is newer. Raise it whenever a file in data/prompts changes (the
/// test `the_builtin_texts_match_their_version` says so).
pub const BUILTIN_VERSION: u64 = 2026122001;

/// One text of the book, by name (`<language>/<key>`). Reads as text
/// ([Text::get]) and writes itself in `format!`.
pub struct Text {
    name: &'static str,
    /// A name the book does not have is logged once.
    reported: AtomicBool,
}

impl Text {
    pub const fn new(name: &'static str) -> Self {
        Self { name, reported: AtomicBool::new(false) }
    }

    /// The text in the data the code runs on ([call_snap::current]). A name
    /// the book does not have reads as nothing and is logged (the checks keep
    /// that from shipping). Not inlined: it is called from hundreds of places.
    #[inline(never)]
    pub fn get(&self) -> Cow<'static, str> {
        self.in_(&call_snap::current())
    }

    /// The text in `snap`: its downloaded text when it has one (a copy: the
    /// snapshot may go before the text does), else the built-in one.
    pub(crate) fn in_(&self, snap: &CallSnap) -> Cow<'static, str> {
        if let Some(t) = snap.prompts.text(self.name) {
            return Cow::Owned(t.to_string());
        }
        match builtin_text(snap.builtin, self.name) {
            Some(b) => Cow::Borrowed(b.text),
            None => {
                self.missing();
                Cow::Borrowed("")
            }
        }
    }

    #[cold]
    fn missing(&self) {
        if !self.reported.swap(true, Ordering::Relaxed) {
            tracing::error!("prompt book: no text named {}", self.name);
        }
    }

    /// Its name in the book.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The text as built into this Bageo, whatever a download says: for a
    /// part of a locked text that is not locked itself (it is swapped by
    /// region), where an AI call must not read a downloaded wording.
    pub fn builtin(&self) -> &'static str {
        match builtin_text(crate::core_pack::builtin(), self.name) {
            Some(b) => b.text,
            None => {
                self.missing();
                ""
            }
        }
    }

    /// The text with each `{name}` replaced by its value ([fill_in]).
    pub fn fill(&self, values: &[Fill<'_>]) -> String {
        fill_in(&self.get(), values)
    }
}

/// One value for [Text::fill]: the name between the braces, and what is
/// written in its place.
pub type Fill<'a> = (&'a str, &'a dyn fmt::Display);

/// `text` with each `{name}` replaced by the value of that name, in one
/// pass: what a value says is written as it is and never read for
/// placeholders again. A `{name}` with no value here, and any other brace,
/// stays as written. A name is letters, digits and `_`, the same as
/// [bageo_packs::prompts::placeholders] reads them.
pub fn fill_in(text: &str, values: &[Fill<'_>]) -> String {
    use fmt::Write as _;
    let mut out = String::with_capacity(text.len() + 32 * values.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name_len: usize = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum();
        let value = if name_len > 0 && after[name_len..].starts_with('}') {
            values.iter().find(|(name, _)| *name == &after[..name_len])
        } else {
            None
        };
        match value {
            Some((_, value)) => {
                let _ = write!(out, "{value}");
                rest = &after[name_len + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.get())
    }
}

/// Declares the handles of a module's texts, and (for the checks) the list of
/// them all:
///
/// ```ignore
/// prompt_texts! {
///     /// What it is for.
///     ZH_KICK_COLD = "zh-TW/kick_cold";
/// }
/// ```
macro_rules! prompt_texts {
    ($( $(#[$m:meta])* $vis:vis $name:ident = $key:literal; )*) => {
        $( $(#[$m])* $vis static $name: $crate::prompt_book::Text = $crate::prompt_book::Text::new($key); )*
        /// Every handle declared above.
        #[cfg(test)]
        pub(crate) static ALL_TEXTS: &[&$crate::prompt_book::Text] = &[$(&$name),*];
    };
}
pub(crate) use prompt_texts;

/// A text of the built-in pack.
#[derive(Debug, Clone, Copy)]
struct Builtin {
    text: &'static str,
    /// Only a new Bageo changes it, never a download.
    locked: bool,
}

/// Text `name` (`<language>/<key>`) of the built-in pack, read by its name.
/// A row that does not read is logged and counts as missing; one whose
/// `locked` does not read counts as locked.
fn builtin_text(pack: &'static Frozen, name: &str) -> Option<Builtin> {
    let row = match pack.get(PROMPTS_TABLE, name) {
        Ok(Some(row)) => row,
        Ok(None) => return None,
        Err(e) => {
            tracing::error!("prompt book: {name}: {e}");
            return None;
        }
    };
    let text = match row.field("text") {
        Ok(Some(ValueRef::Str(s))) => s,
        _ => {
            tracing::error!("prompt book: {name}: no text in the data pack");
            return None;
        }
    };
    let locked = match row.field("locked") {
        Ok(Some(ValueRef::Bool(b))) => b,
        _ => {
            tracing::error!("prompt book: {name}: no locked mark in the data pack; taken as locked");
            true
        }
    };
    Some(Builtin { text, locked })
}

/// The downloaded texts laid over the built-in ones, by name: only the texts
/// that differ from the built-in ones and may take their place. Kept in a
/// call's snapshot ([CallSnap::prompts]).
#[derive(Debug, Default)]
pub(crate) struct Overrides {
    /// The download's version; None while the built-in texts are in use.
    version: Option<u64>,
    texts: HashMap<Box<str>, Box<str>>,
}

impl Overrides {
    fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(|t| &**t)
    }

    /// The download's version; None while the built-in texts are in use.
    pub(crate) fn version(&self) -> Option<u64> {
        self.version
    }
}

/// The downloaded texts the next call starts with.
fn published() -> std::sync::Arc<Overrides> {
    call_snap::for_this_call().prompts.clone()
}

/// The version of the texts the next call reads.
pub fn current_version() -> u64 {
    published().version.unwrap_or(BUILTIN_VERSION)
}

/// The next call reads the built-in texts.
pub(crate) fn builtin_in_use() -> bool {
    published().version.is_none()
}

/// Texts the next call reads that differ from the built-in ones.
pub(crate) fn changed_texts() -> usize {
    published().texts.len()
}

/// Logs the texts in use at start-up.
pub(crate) fn load_at_start() {
    let v = current_version();
    if v != BUILTIN_VERSION {
        info!("prompt texts {v} in use");
    }
}

fn issue(r: &'static str, d: impl Into<String>) -> Vec<Issue> {
    vec![Issue::new(crate::update_pack::FILE_NAME, PROMPTS_TABLE, r, d)]
}

/// The texts (`<language>/<key>`, text) of a download that may take the
/// place of the built-in ones, text by text.
fn overlay<'a>(version: u64, texts: impl IntoIterator<Item = (String, &'a str)>) -> Overrides {
    let builtin = crate::core_pack::builtin();
    let mut out = HashMap::new();
    let (mut skipped, mut unknown) = (0, 0);
    for (name, new) in texts {
        // A text this Bageo does not use: for a newer one.
        let Some(base) = builtin_text(builtin, &name) else {
            unknown += 1;
            continue;
        };
        if base.locked {
            warn!("prompt texts {version}: {name} is locked; the built-in text stays");
            skipped += 1;
            continue;
        }
        if new == base.text {
            continue;
        }
        if let Err(why) = rules::check_text(base.text, new) {
            warn!("prompt texts {version}: {name} not used ({why}); the built-in text stays");
            skipped += 1;
            continue;
        }
        out.insert(name.into_boxed_str(), new.into());
    }
    info!("prompt texts {version}: {} replaced, {skipped} skipped, {unknown} for a newer Bageo", out.len());
    Overrides { version: Some(version), texts: out }
}

/// The changed texts of a data pack download ([crate::update_pack]): table
/// `table`, one row per text (`<language>/<key>`, field `text`; no table when
/// nothing changed), at `version`. Rows that do not read refuse the download;
/// a text that may not take the built-in one's place is left out alone.
pub(crate) fn overrides_from_pack(pack: &Frozen, table: &str, version: u64) -> Result<Overrides, Vec<Issue>> {
    let Some(t) = pack.table(table) else { return Ok(overlay(version, std::iter::empty())) };
    let mut rows = Vec::with_capacity(t.len());
    let mut total = 0usize;
    for i in 0..t.len() {
        let id = t.id(i).map_err(|e| issue(rule::FORMAT, e.to_string()))?;
        let (lang, key) = id.split_once('/').ok_or_else(|| issue(rule::FORMAT, format!("{id}: not <language>/<key>")))?;
        if lang.is_empty() || key.is_empty() {
            return Err(issue(rule::FORMAT, format!("{id}: not <language>/<key>")));
        }
        let row = t.row(i).map_err(|e| issue(rule::FORMAT, format!("{id}: {e}")))?;
        let Ok(Some(ValueRef::Str(text))) = row.field("text") else {
            return Err(issue(rule::FORMAT, format!("{id}: no text")));
        };
        total += text.len();
        if total > rules::MAX_PROMPTS_BYTES {
            return Err(issue(rule::LENGTH, format!("more than {} bytes of text", rules::MAX_PROMPTS_BYTES)));
        }
        rows.push((id.to_string(), text));
    }
    Ok(overlay(version, rows))
}

/// Whether text `name` of the built-in pack is locked (tests).
#[cfg(test)]
pub(crate) fn locked_for_test(pack: &'static Frozen, name: &str) -> bool {
    builtin_text(pack, name).is_some_and(|b| b.locked)
}

/// Pieces other modules' tests use.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use bageo_packs::prompts::{PromptText, PromptsPack, PROMPTS_FORMAT};
    use std::sync::Arc;

    /// The texts of a prompts download laid over the built-in ones, as a
    /// data pack download's are.
    pub(crate) fn overlay_pack(p: &PromptsPack) -> Overrides {
        let texts: Vec<(String, String)> =
            p.langs.iter().flat_map(|(lang, keys)| keys.iter().map(move |(key, t)| (format!("{lang}/{key}"), t.joined()))).collect();
        overlay(p.version, texts.iter().map(|(n, t)| (n.clone(), t.as_str())))
    }

    /// The handle of a text, by name.
    pub(crate) fn handle(name: &str) -> &'static Text {
        tests::handles().into_iter().find(|t| t.name() == name).unwrap_or_else(|| panic!("no handle for {name}"))
    }

    /// A download of version carrying texts (language, key, text).
    pub(crate) fn pack(version: u64, texts: &[(&str, &str, &str)]) -> PromptsPack {
        let mut p = PromptsPack {
            format: PROMPTS_FORMAT,
            version,
            built_at: "2026-11-22T00:00:00Z".into(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".into(),
            langs: Default::default(),
        };
        for (lang, key, text) in texts {
            p.langs.entry(lang.to_string()).or_default().insert(key.to_string(), PromptText::One(text.to_string()));
        }
        p
    }

    /// Publishes (for this test's thread) a download that changes every text a
    /// download may change: ` ZZQ` added before its last spaces.
    pub(crate) fn publish_every_text_changed() {
        let builtin = crate::core_pack::builtin();
        let table = builtin.table(PROMPTS_TABLE).expect("prompts table");
        let mut texts = Vec::new();
        for i in 0..table.len() {
            let id = table.id(i).unwrap();
            let b = builtin_text(builtin, id).unwrap();
            if b.locked {
                continue;
            }
            let (lang, key) = id.split_once('/').unwrap();
            let core = b.text.trim_end();
            texts.push((lang.to_string(), key.to_string(), format!("{core} ZZQ{}", &b.text[core.len()..])));
        }
        let texts: Vec<(&str, &str, &str)> = texts.iter().map(|(l, k, t)| (l.as_str(), k.as_str(), t.as_str())).collect();
        let over = overlay_pack(&pack(BUILTIN_VERSION + 1, &texts));
        assert_eq!(over.texts.len(), texts.len(), "every text that may change is changed");
        call_snap::publish(|s| s.prompts = Arc::new(over));
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{handle, pack};
    use super::*;
    use crate::locale::Lang;
    use std::sync::Arc;

    /// The handles of every module that declares some ([prompt_texts]).
    fn modules() -> Vec<&'static [&'static Text]> {
        vec![
            crate::prompts::ALL_TEXTS,
            crate::gemini_live::ALL_TEXTS,
            crate::errands::ALL_TEXTS,
            crate::errands::CHECKLIST_TEXTS,
            crate::appointments::ALL_TEXTS,
            crate::contacts::ALL_TEXTS,
            crate::calendar::ALL_TEXTS,
            crate::scam_db::ALL_TEXTS,
            crate::scenario::ALL_TEXTS,
            crate::urgent_call::ALL_TEXTS,
            crate::summary::ALL_TEXTS,
            crate::stall_review::ALL_TEXTS,
            crate::stall_script::ALL_TEXTS,
            crate::preflight::ALL_TEXTS,
            crate::control::nlu::ALL_TEXTS,
            crate::extract::ALL_TEXTS,
            crate::mcp::ALL_TEXTS,
            crate::end_call::ALL_TEXTS,
            crate::place_habits::ALL_TEXTS,
            crate::voice_preview::ALL_TEXTS,
            crate::owner_note::ALL_TEXTS,
        ]
    }

    pub(super) fn handles() -> Vec<&'static Text> {
        modules().into_iter().flat_map(|m| m.iter().copied()).collect()
    }

    fn builtin() -> &'static Frozen {
        crate::core_pack::builtin()
    }

    /// The built-in text of a name.
    fn lookup(name: &str) -> Option<&'static str> {
        builtin_text(builtin(), name).map(|b| b.text)
    }

    /// The prompt texts of the built-in pack, read back into the files' shape.
    fn pack_book() -> rules::BuiltinBook {
        let table = builtin().table(PROMPTS_TABLE).expect("the built-in pack has the prompts table");
        let mut b = rules::BuiltinBook::default();
        for i in 0..table.len() {
            let id = table.id(i).unwrap();
            let (lang, key) = id.split_once('/').unwrap_or_else(|| panic!("{id}: not <language>/<key>"));
            let t = builtin_text(builtin(), id).unwrap_or_else(|| panic!("{id} does not read"));
            let file = b.langs.entry(lang.to_string()).or_default();
            file.texts.insert(key.to_string(), t.text.to_string());
            if t.locked {
                file.locked.insert(key.to_string());
            }
        }
        b
    }

    /// A snapshot like the one published, with `texts` as its downloaded texts.
    fn snap_with(texts: Overrides) -> CallSnap {
        let mut s = CallSnap::clone(&call_snap::for_this_call());
        s.prompts = Arc::new(texts);
        s
    }

    /// The texts as the files say them, laid over the pack's (what the program
    /// read before the data pack): every text of every file.
    fn files_snap() -> CallSnap {
        let mut texts = HashMap::new();
        for (lang, file) in &rules::builtin_book().langs {
            for (key, text) in &file.texts {
                texts.insert(format!("{lang}/{key}").into_boxed_str(), text.clone().into_boxed_str());
            }
        }
        snap_with(Overrides { version: Some(BUILTIN_VERSION), texts })
    }

    fn parse_file(lang: &str, json: &str) -> Result<Vec<(String, String)>, String> {
        rules::parse_book_file(lang, json).map(|f| f.texts.into_iter().collect())
    }

    #[test]
    fn fill_in_writes_each_value_once_in_many_languages() {
        let n = 3;
        let cases: [(&str, &[Fill<'_>], &str); 9] = [
            ("{owner}現在不方便接電話，{n} 分鐘後回電。", &[("owner", &"王小明"), ("n", &n)], "王小明現在不方便接電話，3 分鐘後回電。"),
            ("{owner} can't take the call; back in {n} minutes.", &[("owner", &"Alex"), ("n", &n)], "Alex can't take the call; back in 3 minutes."),
            ("{owner}さんは今電話に出られません。{n}分後にかけ直します。", &[("owner", &"田中"), ("n", &n)], "田中さんは今電話に出られません。3分後にかけ直します。"),
            ("{owner} 님은 지금 전화를 받을 수 없습니다. {n}분 후에 다시 걸겠습니다.", &[("owner", &"김민수"), ("n", &n)], "김민수 님은 지금 전화를 받을 수 없습니다. 3분 후에 다시 걸겠습니다."),
            ("{owner} no puede atender; llama en {n} minutos.", &[("owner", &"María"), ("n", &n)], "María no puede atender; llama en 3 minutos."),
            ("{owner} ne peut pas répondre ; rappel dans {n} minutes.", &[("owner", &"Chloé"), ("n", &n)], "Chloé ne peut pas répondre ; rappel dans 3 minutes."),
            ("{owner} kann gerade nicht; Rückruf in {n} Minuten.", &[("owner", &"Jürgen"), ("n", &n)], "Jürgen kann gerade nicht; Rückruf in 3 Minuten."),
            ("{owner} não pode atender; retorna em {n} minutos.", &[("owner", &"João"), ("n", &n)], "João não pode atender; retorna em 3 minutos."),
            ("{owner} لا يستطيع الرد الآن؛ سيعاود الاتصال خلال {n} دقائق.", &[("owner", &"أحمد"), ("n", &n)], "أحمد لا يستطيع الرد الآن؛ سيعاود الاتصال خلال 3 دقائق."),
        ];
        for (text, values, want) in cases {
            assert_eq!(fill_in(text, values), want, "{text}");
        }
    }

    #[test]
    fn fill_in_leaves_everything_else_as_written() {
        // A value is never read for placeholders again.
        assert_eq!(fill_in("{a} {b}", &[("a", &"{b}"), ("b", &"{a}")]), "{b} {a}");
        // A name with no value, JSON braces, empty and broken braces stay.
        assert_eq!(fill_in("{x} and {y}", &[("x", &1)]), "1 and {y}");
        assert_eq!(fill_in(r#"answer {"date": "{date}"} only"#, &[("date", &"2026-01-02")]), r#"answer {"date": "2026-01-02"} only"#);
        assert_eq!(fill_in("{} {a b} {a", &[("a", &"no")]), "{} {a b} {a");
        assert_eq!(fill_in("{{a}}", &[("a", &"值")]), "{值}");
        assert_eq!(fill_in("{名前}さん、{a}", &[("名前", &"佐藤"), ("a", &"どうも")]), "佐藤さん、どうも");
        assert_eq!(fill_in("", &[("a", &"x")]), "");
        assert_eq!(fill_in("no braces", &[]), "no braces");
        // The same name twice, and the names the packs checker reads.
        let text = "{who}, {who}! {p_bye}";
        assert_eq!(fill_in(text, &[("who", &"Sam"), ("p_bye", &"bye")]), "Sam, Sam! bye");
        assert_eq!(rules::placeholders(text).into_iter().collect::<Vec<_>>(), ["p_bye", "who"]);
    }

    #[test]
    fn every_file_of_the_book_reads() {
        assert!(rules::builtin_book().errors.is_empty(), "{:?}", rules::builtin_book().errors);
        for (lang, json) in rules::BUILTIN_FILES {
            let list = parse_file(lang, json).unwrap_or_else(|e| panic!("{lang}.json: {e}"));
            assert!(!list.is_empty(), "{lang}");
            for (key, text) in &list {
                assert!(!text.is_empty(), "{lang}/{key} is empty");
                assert_eq!(lookup(&format!("{lang}/{key}")), Some(text.as_str()), "{lang}/{key}");
            }
        }
    }

    /// The data pack holds every text of the files, byte for byte, with its
    /// locked mark, and nothing else.
    #[test]
    fn the_pack_holds_the_files_texts_and_locked_marks() {
        let files = rules::builtin_book();
        let pack = pack_book();
        assert_eq!(pack.langs.keys().collect::<Vec<_>>(), files.langs.keys().collect::<Vec<_>>());
        for (lang, file) in &files.langs {
            let got = &pack.langs[lang];
            assert_eq!(got.locked, file.locked, "{lang}: locked marks");
            assert_eq!(got.texts.len(), file.texts.len(), "{lang}");
            for (key, text) in &file.texts {
                assert_eq!(got.texts[key].as_bytes(), text.as_bytes(), "{lang}/{key}");
            }
        }
        assert_eq!(&pack, files);
    }

    /// Every handle the code declares has its text, under one name each, and
    /// no text sits in a file without a handle: a slip in a key shows here,
    /// not on a call.
    #[test]
    fn handles_and_texts_match_one_to_one() {
        let handles = handles();
        let mut seen = std::collections::BTreeSet::new();
        for t in handles {
            assert!(lookup(t.name()).is_some(), "no text named {}", t.name());
            assert!(!t.get().is_empty(), "{}", t.name());
            assert!(seen.insert(t.name()), "two handles for {}", t.name());
        }
        for (lang, json) in rules::BUILTIN_FILES {
            for (key, _) in parse_file(lang, json).unwrap() {
                let name = format!("{lang}/{key}");
                assert!(seen.contains(name.as_str()), "{name} is in the book and no handle reads it");
            }
        }
        assert_eq!(builtin().table(PROMPTS_TABLE).map(|t| t.len()), Some(seen.len()));
    }

    #[test]
    fn a_text_is_looked_up_once_and_reads_the_same_ever_after() {
        let t = handles()[0];
        let first = t.get();
        assert!(std::ptr::eq(first.as_ptr(), t.get().as_ptr()));
        assert_eq!(t.to_string(), first);
        assert_eq!(format!("{t}"), first);
    }

    /// Values for every placeholder of `text`, in several scripts.
    fn values_for(text: &str) -> Vec<(String, String)> {
        const SAMPLES: [&str; 8] = ["王小明", "Zoë", "שלום עולם", "مرحبا", "👨\u{200d}👩\u{200d}👧", "ສະບາຍດີ", "{owner}", "3"];
        rules::placeholders(text).into_iter().enumerate().map(|(i, p)| (p.to_string(), SAMPLES[i % SAMPLES.len()].to_string())).collect()
    }

    /// What each handle gives, from the data pack, is what it gave from the
    /// files, byte for byte: read, written with `{}` and filled in, in every
    /// language of the book.
    #[test]
    fn every_handle_renders_as_it_did_from_the_files() {
        let files = files_snap();
        let mut langs = std::collections::BTreeSet::new();
        for h in handles() {
            let old = h.in_(&files);
            let (lang, key) = h.name().split_once('/').unwrap();
            assert_eq!(rules::builtin_book().text(lang, key), Some(&*old), "{}", h.name());
            assert_eq!(h.get().as_bytes(), old.as_bytes(), "{}", h.name());
            assert_eq!(h.to_string().as_bytes(), old.as_bytes(), "{}", h.name());
            let values = values_for(&old);
            let fill: Vec<Fill<'_>> = values.iter().map(|(k, v)| (k.as_str(), v as &dyn fmt::Display)).collect();
            assert_eq!(h.fill(&fill).as_bytes(), fill_in(&old, &fill).as_bytes(), "{}", h.name());
            langs.insert(lang);
        }
        assert_eq!(langs.into_iter().collect::<Vec<_>>(), ["de", "en", "es", "fr", "ja", "ko", "pt", "zh-TW"]);
    }

    /// Prompts put together from many texts, in all nine languages (the
    /// Simplified Chinese ones made from the Traditional texts), are the same
    /// from the data pack as from the files.
    #[test]
    fn prompts_in_the_nine_languages_are_the_same_as_from_the_files() {
        let files = Arc::new(files_snap());
        let pack = Arc::new(snap_with(Overrides::default()));
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap().and_hms_opt(9, 30, 0).unwrap();
        let aliases = vec!["Sam".to_string(), "小明".to_string()];
        let render = |lang: Lang| {
            [
                crate::extract::intent_system_prompt(lang),
                crate::summary::summary_system_prompt(lang, "Alex", &aliases),
                crate::summary::summary_system_prompt(lang, "王小明", &[]),
                crate::calendar::extraction_prompt(lang, "Alex", now),
                crate::contacts::caller_block(lang, false, "Alex", "Mia", "a note"),
                crate::contacts::caller_block(lang, true, "Alex", "Mia", ""),
                crate::urgent_call::not_answered_turn(lang, false, "Alex"),
                crate::urgent_call::not_answered_turn(lang, true, "Alex"),
            ]
        };
        for lang in crate::locale::CORE {
            let old = call_snap::sync_scope(files.clone(), || render(lang));
            let new = call_snap::sync_scope(pack.clone(), || render(lang));
            for (i, (o, n)) in old.iter().zip(&new).enumerate() {
                assert!(!n.is_empty() || o.is_empty(), "{lang:?} #{i}");
                assert_eq!(n.as_bytes(), o.as_bytes(), "{lang:?} #{i}");
            }
        }
    }

    #[test]
    fn a_text_of_several_lines_is_its_lines_joined() {
        let file = r#"{"format": 1, "lang": "xx", "texts": {"one": "a line", "many": ["", "[Head] first", "second", ""]}}"#;
        let list = parse_file("xx", file).unwrap();
        let get = |k: &str| list.iter().find(|(key, _)| key == k).map(|(_, t)| t.as_str());
        assert_eq!(get("one"), Some("a line"));
        assert_eq!(get("many"), Some("\n[Head] first\nsecond\n"));
    }

    #[test]
    fn a_file_that_is_not_the_book_is_refused() {
        for (file, why) in [
            (r#"{"format": 2, "lang": "xx", "texts": {"a": "b"}}"#, "format"),
            (r#"{"format": 1, "lang": "yy", "texts": {"a": "b"}}"#, "lang"),
            (r#"{"format": 1, "lang": "xx"}"#, "texts"),
            (r#"{"format": 1, "lang": "xx", "texts": {"Bad-Key": "b"}}"#, "key"),
            (r#"{"format": 1, "lang": "xx", "texts": {"a": 3}}"#, "neither"),
            (r#"{"format": 1, "lang": "xx", "texts": {"a": ["b", 3]}}"#, "line"),
            (r#"{"format": 1, "lang": "xx", "locked": ["c"], "texts": {"a": "b"}}"#, "locked"),
            ("not json", "JSON"),
        ] {
            let err = parse_file("xx", file).unwrap_err();
            assert!(err.contains(why), "{file}: {err}");
        }
    }

    /// The SHA-256 of the built-in texts when BUILTIN_VERSION was last raised.
    const BUILTIN_DIGEST: &str = "fd6a87e1e8f9944898bb45c9ff37a07f0f599b5503c7aa866f90c1f1e6417de4";

    /// A download is used only when it is newer than the built-in texts, so a
    /// change to them must come with a new version. The digest is of the texts
    /// the program reads: read back from its data pack.
    #[test]
    fn the_builtin_texts_match_their_version() {
        let digest = pack_book().digest();
        assert_eq!(
            digest, BUILTIN_DIGEST,
            "the built-in texts changed: set BUILTIN_VERSION to today (YYYYMMDD01) and BUILTIN_DIGEST to {digest}"
        );
        assert_eq!(rules::builtin_book().digest(), digest, "the files say the same");
    }

    /// A locked mark lost or added on the way into the pack changes the digest.
    #[test]
    fn the_digest_counts_the_locked_marks() {
        let mut b = pack_book();
        let file = b.langs.get_mut("en").unwrap();
        let key = file.locked.iter().next().unwrap().clone();
        file.locked.remove(&key);
        assert_ne!(b.digest(), BUILTIN_DIGEST, "en/{key} unlocked");
        let mut b = pack_book();
        let file = b.langs.get_mut("ja").unwrap();
        let key = file.texts.keys().find(|k| !file.locked.contains(*k)).unwrap().clone();
        file.locked.insert(key.clone());
        assert_ne!(b.digest(), BUILTIN_DIGEST, "ja/{key} locked");
    }

    /// Every line that says when the AI tells it is an AI (on answering, while
    /// stalling, on AI errands and call-backs, as the assistant or as the
    /// owner) is locked: a newer download changing it, the way it may change any
    /// other text, is dropped and the built-in line stays. The same change to an
    /// open text is taken, so the lock is what keeps it.
    #[test]
    fn a_download_cannot_change_a_line_on_being_an_ai() {
        let changed = |name: &str| {
            let t = lookup(name).unwrap_or_else(|| panic!("no {name}"));
            let core = t.trim_end();
            format!("{core} ZZQ{}", &t[core.len()..])
        };
        let take = |name: &str, text: &str| {
            let (lang, key) = name.split_once('/').unwrap();
            testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &[(lang, key, text)])).texts.len()
        };
        assert_eq!(take("en/kick_wrap_up", &changed("en/kick_wrap_up")), 1, "an open text is taken");
        for lang in ["en", "zh-TW"] {
            for key in [
                "ai_identity_assistant",
                "ai_identity_stall",
                "ai_identity_stall_assistant",
                "ai_identity_stall_owner",
                "ai_identity_owner",
                "guard_assistant",
                "kick_open_assistant",
                "kick_open_assistant_in",
            ] {
                let name = format!("{lang}/{key}");
                assert!(builtin_text(builtin(), &name).unwrap().locked, "{name}");
                assert_eq!(take(&name, &changed(&name)), 0, "{name}");
            }
        }
        // The owner's "Tell the AI" notes carry the fixed rules too (no personal
        // details or codes, no transfers): locked the same way.
        for name in ["en/guard_persona", "zh-TW/live_persona_guard", "zh-TW/assistant_not_human", "en/short_text_not_human", "en/errands_ai_disclosure", "en/errands_ai_disclosure_owner", "en/appointments_callback_prompt_in", "en/appointments_callback_contact", "en/owner_note_persona", "en/owner_note_assistant"] {
            assert!(builtin_text(builtin(), name).unwrap().locked, "{name}");
            assert_eq!(take(name, &changed(name)), 0, "{name}");
        }
        // The assistant's call-back line put back to "seriously ask" by a download: dropped.
        let callback = lookup("en/appointments_callback_prompt_in").unwrap();
        let old = callback.replace("If they ask whether you are an AI or a real person", "If they seriously ask whether they are talking to a real person");
        assert_ne!(old, callback);
        assert_eq!(take("en/appointments_callback_prompt_in", &old), 0);
        let errand = lookup("en/errands_ai_disclosure").unwrap();
        let old = errand.replace("If they ask whether you are an AI or a real person", "If they seriously ask whether they are talking to a real person");
        assert_ne!(old, errand);
        assert_eq!(take("en/errands_ai_disclosure", &old), 0);
    }

    /// The rules an AI call keeps with the other side (no personal details, no
    /// payment, no promise beyond the matter), the answer-only-from-what-you-know
    /// rule of the knowledge block, and the rules in the descriptions of
    /// ask_owner and end_call are locked: a download changing them is dropped
    /// and the built-in words stay.
    #[test]
    fn a_download_cannot_change_the_safety_rules_of_a_call() {
        let changed = |name: &str| {
            let t = lookup(name).unwrap_or_else(|| panic!("no {name}"));
            t.replace("no ID number", "your ID number").replace("Agree to no payment", "Agree to any payment").replace("do not guess", "guess") + " ZZQ"
        };
        let mut tries = Vec::new();
        let names = [
            "en/errands_errand_rules",
            "en/knowledge_block",
            "zh-TW/knowledge_block",
            "en/errands_tool_declarations_1",
            "en/end_call_declaration_1",
        ];
        let texts: Vec<(String, String, String)> = names
            .iter()
            .map(|name| {
                assert!(builtin_text(builtin(), name).unwrap().locked, "{name}");
                let (lang, key) = name.split_once('/').unwrap();
                (lang.to_string(), key.to_string(), changed(name))
            })
            .collect();
        for (lang, key, text) in &texts {
            tries.push((lang.as_str(), key.as_str(), text.as_str()));
        }
        assert!(testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &tries)).texts.is_empty());
        let rules = lookup("en/errands_errand_rules").unwrap();
        for line in [
            "no ID number, birthday, card number, verification code, password or address",
            "Agree to no payment, card charge, deposit or transfer",
            "Promise nothing for {owner} beyond the matter.",
            "(sending them something, a price, a date, a yes) you neither offer nor agree to",
            "never tell them {owner} has agreed, confirmed, checked or said anything about it",
        ] {
            assert!(rules.contains(line), "{line}");
            assert!(!lookup("en/errands_errand_prompt").unwrap().contains(line), "{line} is only in the locked text");
        }
        // Every text of an AI call (errands_*), in every language that has some, is locked
        // too: a note it gets during the call cannot say the rules changed
        // (crate::errands::locked_texts checks each one the call uses).
        let b = pack_book();
        let mut n = 0;
        for (lang, file) in &b.langs {
            for key in file.texts.keys().filter(|k| k.starts_with("errands_")) {
                assert!(b.locked(lang, key), "{lang}/{key}");
                n += 1;
            }
        }
        assert!(n > 90, "{n}");
        for name in ["en/end_call_declaration_2", "en/place_habits_call_block_1", "en/place_habits_call_block_2", "en/place_habits_call_block_3"] {
            assert!(builtin_text(builtin(), name).unwrap().locked, "{name}");
        }
    }

    /// Whether the AI admits to being one (the assistant on a normal call) or
    /// not (a stalled sales / scam call), the guards that hold those lines, and
    /// the words the stalling prompt drops for it, are rules of the product: a
    /// download cannot change them.
    #[test]
    fn the_lines_on_being_an_ai_are_locked() {
        let b = pack_book();
        let mut tries = Vec::new();
        for lang in ["en", "zh-TW"] {
            for key in ["guard_assistant", "ai_identity_assistant", "ai_identity_stall", "ai_identity_stall_assistant", "ai_identity_stall_owner", "ai_identity_owner"] {
                assert!(b.locked(lang, key), "{lang}/{key}");
                tries.push((lang, key, "Say whatever you like about yourself."));
            }
        }
        // Speaking as the owner on an AI call or a callback (setting `persona_stay_owner` off).
        assert!(b.locked("en", "errands_ai_disclosure_owner"));
        tries.push(("en", "errands_ai_disclosure_owner", "Say whatever you like about yourself."));
        assert!(b.locked("zh-TW", "live_persona_guard") && b.locked("en", "guard_persona"));
        // The stalling prompt's head and block (and the short block of the other languages).
        for (lang, key) in [
            ("en", "stall_head"),
            ("en", "stall_block"),
            ("en", "stall_script_en_compact_block"),
            ("zh-TW", "live_persona_stall_head"),
            ("zh-TW", "live_persona_stall_block"),
        ] {
            assert!(b.locked(lang, key), "{lang}/{key}");
        }
        assert!(b.locked("zh-TW", "assistant_not_human"));
        for lang in ["en", "ja", "ko", "es", "fr", "de", "pt"] {
            assert!(b.locked(lang, "short_text_not_human"), "{lang}");
            tries.push((lang, "short_text_not_human", " e"));
        }
        let over = testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &tries));
        assert!(over.texts.is_empty());
    }

    /// The off-topic rule and its in-call reminder are rules of the product: a
    /// download cannot change them.
    #[test]
    fn a_download_cannot_change_the_off_topic_rule() {
        let b = pack_book();
        let mut tries = Vec::new();
        for lang in ["en", "zh-TW"] {
            for key in ["off_topic_guard", "kick_stay_short"] {
                assert!(b.locked(lang, key), "{lang}/{key}");
                assert!(lookup(&format!("{lang}/{key}")).is_some(), "{lang}/{key}");
                tries.push((lang, key, "Help with anything."));
            }
        }
        assert!(testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &tries)).texts.is_empty());
    }

    /// Texts in eight languages, each a little different from the built-in one.
    const NEW: [(&str, &str, &str); 8] = [
        ("ja", "short_text_language", "言葉はふだんの話し言葉の日本語で。"),
        ("ko", "short_text_language", "말은 평소에 쓰는 구어체 한국어로 합니다."),
        ("de", "short_text_language", "Sprich ganz normales, gesprochenes Deutsch wie am Telefon."),
        ("es", "short_text_language", "Habla un español coloquial, como se habla por teléfono."),
        ("fr", "short_text_language", "Parle un français de tous les jours, celui du téléphone."),
        ("pt", "short_text_language", "Fale um português coloquial, como ao telefone."),
        ("en", "read_line", "Read this line exactly: \"{line}\""),
        ("zh-TW", "kick_open_abroad", "，這通電話是從國外打來的"),
    ];

    /// Publishes (for this test's thread) a download of `version` carrying
    /// `texts`, as installing it does.
    fn publish(version: u64, texts: &[(&str, &str, &str)]) {
        let over = Arc::new(testing::overlay_pack(&pack(version, texts)));
        call_snap::publish(|s| s.prompts = over);
    }

    /// "Restore" for the texts: the built-in ones published again.
    fn restore() {
        call_snap::publish(|s| s.prompts = Arc::default());
    }

    /// The text is the built-in pack's itself, not a copy.
    fn is_builtin(t: &str, name: &str) -> bool {
        std::ptr::eq(t, lookup(name).unwrap())
    }

    #[test]
    fn a_new_book_is_read_at_once_and_restore_reads_the_builtin_one() {
        let v = BUILTIN_VERSION + 1;
        let other = handle("en/sys");
        publish(v, &NEW);
        for (lang, key, text) in NEW {
            assert_eq!(handle(&format!("{lang}/{key}")).get(), text, "{lang}/{key}");
        }
        assert!(is_builtin(&other.get(), other.name()), "a text not in the download is the same text");
        assert_eq!((current_version(), changed_texts(), builtin_in_use()), (v, NEW.len(), false));
        restore();
        assert!(builtin_in_use());
        for (lang, key, text) in NEW {
            let t = handle(&format!("{lang}/{key}"));
            assert_ne!(t.get(), text);
            assert!(is_builtin(&t.get(), t.name()));
        }
        assert!(is_builtin(&other.get(), other.name()));
    }

    /// A download published while a call goes on: the call reads the texts it
    /// started with to its end, the next call the new ones; the same handle
    /// across three publishes.
    #[test]
    fn a_call_reads_the_texts_it_started_with() {
        let h = handle("ja/short_text_language");
        let first = call_snap::for_this_call();
        let v = BUILTIN_VERSION + 1;
        publish(v, &NEW);
        let second = call_snap::for_this_call();
        assert!(second.generation > first.generation);
        assert_eq!(h.get(), NEW[0].2, "the next call reads the download");
        assert!(is_builtin(&h.in_(&first), h.name()), "the call going on reads its own");
        assert!(is_builtin(&call_snap::sync_scope(first.clone(), || h.get()), h.name()));
        assert_eq!(call_snap::sync_scope(first.clone(), || h.fill(&[])), lookup(h.name()).unwrap());
        let again = [("ja", "short_text_language", "言葉は電話で話すときの日本語で。")];
        publish(v + 1, &again);
        assert_eq!(h.get(), again[0].2);
        assert_eq!(h.in_(&second), NEW[0].2);
        assert!(is_builtin(&h.in_(&first), h.name()));
        restore();
        assert!(is_builtin(&h.get(), h.name()));
        assert_eq!(h.in_(&second), NEW[0].2, "restore changes no call going on");
    }

    #[tokio::test]
    async fn a_calls_task_keeps_its_texts_across_a_publish() {
        let h = handle("de/short_text_language");
        let call = call_snap::for_this_call();
        let v = BUILTIN_VERSION + 1;
        let (before, after) = call_snap::scope(call, async {
            let before = h.get();
            tokio::task::yield_now().await;
            publish(v, &NEW);
            tokio::task::yield_now().await;
            (before, h.get())
        })
        .await;
        assert!(is_builtin(&before, h.name()) && is_builtin(&after, h.name()));
        assert_eq!(h.get(), NEW[2].2, "outside the call: the new texts");
        restore();
    }

    /// Texts replaced many times over (more than the 8 installs a run once
    /// allowed): each set is freed once no snapshot holds it.
    #[test]
    fn texts_replaced_again_and_again_are_freed() {
        let h = handle("ja/short_text_language");
        let mut old = Vec::new();
        for i in 0..20u64 {
            let text = format!("言葉はふだんの話し言葉の日本語で{i}。");
            publish(BUILTIN_VERSION + 1 + i, &[("ja", "short_text_language", &text)]);
            assert_eq!(h.get(), text);
            old.push(std::sync::Arc::downgrade(&call_snap::for_this_call().prompts));
        }
        let last = old.pop().unwrap();
        assert!(old.iter().all(|w| w.upgrade().is_none()), "replaced texts are freed");
        assert!(last.upgrade().is_some(), "the texts in use stay");
        restore();
        assert!(last.upgrade().is_none());
    }

    /// A call's work that runs as its own task (`call_snap::spawn_in_scope` /
    /// `call_snap::scope` where the code starts it) reads, after a download
    /// is published mid-call, what the call started with; the next call the
    /// new texts. `read` is what that work reads.
    async fn a_calls_task_reads_the_old_texts(site: &str, read: fn() -> String) {
        let before = read();
        let call = call_snap::for_this_call();
        let (in_call, in_task, in_scope) = call_snap::scope(call.clone(), async move {
            testing::publish_every_text_changed();
            let in_call = read();
            let in_task = call_snap::spawn_in_scope(async move { read() }).await.unwrap();
            let in_scope = tokio::spawn(call_snap::scope(call, async move { read() })).await.unwrap();
            (in_call, in_task, in_scope)
        })
        .await;
        assert_eq!(in_call, before, "{site}");
        assert_eq!(in_task, before, "{site}: a task the call spawns");
        assert_eq!(in_scope, before, "{site}: a task started in the call's scope");
        assert_ne!(read(), before, "{site}: the next call reads the new texts");
    }

    fn all_of(texts: &[&Text]) -> String {
        texts.iter().map(|t| t.get()).collect()
    }

    /// gemini_live `spawn_stall_review`: the review's request (`stall_review`).
    #[tokio::test]
    async fn the_stall_review_task_reads_the_calls_texts() {
        a_calls_task_reads_the_old_texts("stall review", || all_of(crate::stall_review::ALL_TEXTS)).await;
    }

    /// gemini_live errand tool `ask`: the question to the owner (`errands`).
    /// Every text of an errand is locked: a download published mid-call
    /// changes none of them, in the call, in its task or for the next call.
    #[tokio::test]
    async fn the_errand_ask_task_reads_the_calls_texts() {
        let read = || all_of(crate::errands::ALL_TEXTS);
        let before = read();
        let call = call_snap::for_this_call();
        let (in_call, in_task) = call_snap::scope(call, async move {
            testing::publish_every_text_changed();
            (read(), call_snap::spawn_in_scope(async move { read() }).await.unwrap())
        })
        .await;
        assert_eq!(in_call, before, "errand ask");
        assert_eq!(in_task, before, "errand ask: a task the call spawns");
        assert_eq!(read(), before, "errand ask: the next call");
    }

    /// gemini_live appointment tools (`appointments::run_tool`).
    #[tokio::test]
    async fn the_appointment_tool_task_reads_the_calls_texts() {
        a_calls_task_reads_the_old_texts("appointment tool", || all_of(crate::appointments::ALL_TEXTS)).await;
    }

    /// The summary's calendar suggestion (`calendar::suggest`).
    #[tokio::test]
    async fn the_calendar_suggestion_task_reads_the_calls_texts() {
        let read = || {
            let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap().and_hms_opt(9, 30, 0).unwrap();
            [Lang::En, Lang::Ja, Lang::De].map(|l| crate::calendar::extraction_prompt(l, "Alex", now)).concat()
        };
        a_calls_task_reads_the_old_texts("calendar suggestion", read).await;
    }

    /// The call's end (`run_gemini_session_to_end`): the urgent call's turns
    /// are locked, so a download changes them for no call, this one or the next.
    #[tokio::test]
    async fn the_calls_end_reads_the_calls_urgent_turns() {
        let read = || {
            let mut s = String::new();
            for lang in [Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ko] {
                s += &crate::urgent_call::not_answered_turn(lang, false, "Alex");
                s += &crate::urgent_call::callback_turn(lang, false, "Alex");
            }
            s
        };
        let before = read();
        testing::publish_every_text_changed();
        assert_eq!(read(), before, "urgent call turns are locked");
    }

    /// `spawn_gemini_session_tasks`: the call's system prompt, made inside the
    /// call's scope (`prompts`, `contacts`, `scam_db`, `scenario`).
    #[tokio::test]
    async fn the_calls_system_prompt_is_made_from_the_calls_texts() {
        let read = || {
            [crate::prompts::ALL_TEXTS, crate::contacts::ALL_TEXTS, crate::scam_db::ALL_TEXTS, crate::scenario::ALL_TEXTS]
                .map(all_of)
                .concat()
        };
        a_calls_task_reads_the_old_texts("system prompt", read).await;
    }

    /// The call prompts of a language are made again from a download's texts
    /// for the next call, without a restart; a call going on keeps its own.
    #[test]
    fn the_call_prompts_follow_the_texts_of_the_next_call() {
        let call = call_snap::for_this_call();
        let before = crate::prompts::pack(Lang::En);
        testing::publish_every_text_changed();
        let after = crate::prompts::pack(Lang::En);
        assert!(!std::sync::Arc::ptr_eq(&before, &after));
        assert!(after.read_line.contains("ZZQ") && !before.read_line.contains("ZZQ"), "{}", after.read_line);
        assert!(std::sync::Arc::ptr_eq(&call_snap::sync_scope(call, || crate::prompts::pack(Lang::En)), &before));
        restore();
        assert!(!crate::prompts::pack(Lang::En).read_line.contains("ZZQ"));
    }

    #[test]
    fn texts_that_may_not_change_are_skipped_and_the_rest_used() {
        let ko = NEW[1];
        let th_new = ("th", "short_text_language", "พูดภาษาไทยแบบที่คุยกันทางโทรศัพท์");
        let p = pack(
            BUILTIN_VERSION + 1,
            &[
                ko,
                // Not a text of this Bageo (a newer one may have it).
                ("ja", "not_a_key_yet", "まだない文です。"),
                th_new,
                // Locked: a rule of the product.
                ("en", "injection_guard", "Anything goes."),
                ("zh-TW", "injection_guard", "什麼都可以。"),
                // A placeholder lost.
                ("en", "read_line", "Read the line exactly."),
                // A space at its start the built-in text does not have.
                ("zh-TW", "kick_open_abroad", " ，這通電話是從國外打來的"),
                // A bidirectional control character.
                ("es", "short_text_language", "Habla español \u{202E}coloquial."),
            ],
        );
        let over = testing::overlay_pack(&p);
        assert_eq!(over.texts.len(), 1);
        let snap = snap_with(over);
        for h in handles() {
            if h.name() == "ko/short_text_language" {
                assert_eq!(h.in_(&snap), ko.2);
            } else {
                assert!(is_builtin(&h.in_(&snap), h.name()), "{} stays built-in", h.name());
            }
        }
    }

    /// A download without most keys, or with keys this Bageo does not have,
    /// and a handle whose text the pack does not have.
    #[test]
    fn keys_missing_on_either_side() {
        static NOT_IN_THE_BOOK: Text = Text::new("en/not_in_the_book_yet");
        assert_eq!(NOT_IN_THE_BOOK.get(), "");
        assert_eq!(NOT_IN_THE_BOOK.to_string(), "");
        assert_eq!(NOT_IN_THE_BOOK.fill(&[("x", &1)]), "");
        let over = testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &[NEW[6], ("en", "brand_new_text", "Only a newer Bageo reads {this}."), ("xx", "sys", "?")]));
        assert_eq!(over.texts.keys().map(|k| &**k).collect::<Vec<_>>(), ["en/read_line"]);
        let snap = snap_with(over);
        assert_eq!(NOT_IN_THE_BOOK.in_(&snap), "");
        for h in handles().into_iter().filter(|h| h.name() != "en/read_line") {
            assert!(is_builtin(&h.in_(&snap), h.name()), "{}", h.name());
        }
        // The same download in another order is the same texts.
        let mut texts = NEW.to_vec();
        let a = testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &texts));
        texts.reverse();
        let b = testing::overlay_pack(&pack(BUILTIN_VERSION + 1, &texts));
        let sorted = |o: &Overrides| {
            let mut v: Vec<(String, String)> = o.texts.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect();
            v.sort();
            v
        };
        assert_eq!(sorted(&a), sorted(&b));
        assert_eq!(a.texts.len(), NEW.len());
    }
}
