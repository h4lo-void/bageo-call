// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Translations for the languages outside the nine core ones: one file
//! (bageo-locales.json.gz) built by bageo-packs from the public language
//! folders. Bageo ships one: it is built into the program's data pack from
//! data/packs/bageo-locales.json.gz ([crate::pack_docs]) and read back from
//! there. A newer one comes with the data pack download
//! ([crate::update_pack], table `call_locale`) and is used once it reads
//! back. The downloaded language packs (extras/lang-<code>.json.gz) are laid
//! over it when a table is made.
//!
//! The file is read leniently ([bageo_packs::locales::sanitize_locales]): a
//! key that breaks a rule is dropped on its own (that line reads English), a
//! language whose names are broken is left out. How far each language goes is
//! worked out here, never taken from the file ([Stage]):
//! - Call: its names and every required line of its call speech passed, and
//!   it has a hello. The AI answers and talks in it.
//! - Notify: Call, and at least [READY_PERCENT] % of Bageo's notification
//!   keys passed. Notifications, summaries and chat replies use it; a missing
//!   key reads English.
//! - Console: Notify, and the file has console text. The console can be shown
//!   in it. A missing key reads English. Right-to-left languages stay at
//!   Notify while [RTL_CONSOLE] is off.
//!
//! The chat replies and the errand text ([texts]) come from a language pack
//! only, and only for a language at Notify: each key that passed the checks
//! (placeholders, a chat reply's /commands and typed choices) reads
//! translated, every other key English. They count toward no stage, so a
//! pack without them (an older bageo-packs) changes nothing else.
//!
//! The table in use is part of the call data snapshot ([crate::call_snap]):
//! a download, installing or removing a language pack, a restore and the
//! start-up all publish one, the next call reads it and a call going on keeps
//! its own. A table no snapshot holds any more is freed with its languages.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, OnceLock};

use bageo_packs::extras::{lang_file_name, parse_lang_file, ExtraLang, MAX_EXTRA_LANG_BYTES};
use bageo_packs::locales::{
    lrule, parse_locales_json_at, sanitize_locales, Closing, EnSource, EnText, English, Kind, LocFile, LocaleLang, Locales, Meta, Names,
    Speech, MAX_LOCALES_BYTES, READY_PERCENT,
};
use bageo_packs::Issue;
use serde_json::{json, Value};

use crate::closing::ExtraWords;
use crate::locale::{Ext, Held, Lang, Phrases, Words};

/// Bageo's English notification text and its build-time slimmed validation
/// metadata (notes stripped in build.rs).
const NOTIFY_EN: &str = include_str!("../data/i18n/notify/en.json");
const NOTIFY_META: &str = include_str!(concat!(env!("OUT_DIR"), "/notify_meta_slim.json"));
/// The console's English, the same file the page ships, plus its build-time
/// slimmed validation metadata.
const CONSOLE_EN: &str = include_str!("../static/i18n/en.json");
const CONSOLE_META: &str = include_str!(concat!(env!("OUT_DIR"), "/console_meta_slim.json"));
/// The desktop widget's English, shipped with the agent so downloaded extra
/// language packs can be validated and served to the local desktop app.
const DESKTOP_EN: &str = include_str!("../../../desktop/ui/i18n.json");
/// The chat replies and errand text of the nine core languages, English
/// first, and the slimmed notes of their English (build.rs).
const CHAT_FILES: [(Lang, &str); 9] = [
    (Lang::En, include_str!("../data/i18n/chat/en.json")),
    (Lang::ZhTw, include_str!("../data/i18n/chat/zh-TW.json")),
    (Lang::ZhCn, include_str!("../data/i18n/chat/zh-CN.json")),
    (Lang::Ja, include_str!("../data/i18n/chat/ja.json")),
    (Lang::Ko, include_str!("../data/i18n/chat/ko.json")),
    (Lang::Es, include_str!("../data/i18n/chat/es.json")),
    (Lang::Fr, include_str!("../data/i18n/chat/fr.json")),
    (Lang::De, include_str!("../data/i18n/chat/de.json")),
    (Lang::Pt, include_str!("../data/i18n/chat/pt.json")),
];
const CHAT_META: &str = include_str!(concat!(env!("OUT_DIR"), "/chat_meta_slim.json"));
const ERRAND_FILES: [(Lang, &str); 9] = [
    (Lang::En, include_str!("../data/i18n/errand/en.json")),
    (Lang::ZhTw, include_str!("../data/i18n/errand/zh-TW.json")),
    (Lang::ZhCn, include_str!("../data/i18n/errand/zh-CN.json")),
    (Lang::Ja, include_str!("../data/i18n/errand/ja.json")),
    (Lang::Ko, include_str!("../data/i18n/errand/ko.json")),
    (Lang::Es, include_str!("../data/i18n/errand/es.json")),
    (Lang::Fr, include_str!("../data/i18n/errand/fr.json")),
    (Lang::De, include_str!("../data/i18n/errand/de.json")),
    (Lang::Pt, include_str!("../data/i18n/errand/pt.json")),
];
const ERRAND_META: &str = include_str!(concat!(env!("OUT_DIR"), "/errand_meta_slim.json"));

/// Writing direction is compiled in (never taken from a download).
const RTL: &[&str] = &["ar", "he", "fa", "ur", "ps", "sd"];
/// On once the page follows writing direction (L6): right-to-left languages
/// with console text reach [Stage::Console] and appear in the console menu.
pub const RTL_CONSOLE: bool = true;

pub(crate) fn writing_rtl(code: &str) -> bool {
    RTL.contains(&code)
}

/// A right-to-left language is offered in the console only after L6.
fn console_offered(code: &str) -> bool {
    RTL_CONSOLE || !writing_rtl(code)
}

/// Public translations repository, the same path as [crate::pack_update]'s REPO_PATH.
pub(crate) fn help_url(code: &str) -> String {
    format!("https://github.com/h4lo-void/bageo-packs/tree/main/languages/{code}")
}

/// The file Bageo 2.4 downloaded the translations into, in
/// {CALLS_DATA_DIR}/packs/ (never read; "Restore" deletes it,
/// [crate::update_pack::LEGACY_FILES]); the name of the built-in copy.
pub const FILE_NAME: &str = "bageo-locales.json.gz";

const ISSUE_FILE: &str = "bageo-locales.json.gz";
const EXTRAS_SUBDIR: &str = "extras";
const EXTRA_INCOMING_PREFIX: &str = ".incoming-extra-lang-";
const EXTRA_INCOMING_SUFFIX: &str = ".json.gz";

/// The review state that drops "not yet checked by a native speaker".
pub const REVIEWED: &str = "local_reviewed";

/// How far a language goes, worked out when the file is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    None,
    /// The AI answers and talks in it.
    Call,
    /// Call, and what the owner reads is in it too.
    Notify,
    /// Notify, and the console can be shown in it.
    Console,
}

impl Stage {
    pub fn code(self) -> &'static str {
        match self {
            Stage::None => "none",
            Stage::Call => "call",
            Stage::Notify => "notify",
            Stage::Console => "console",
        }
    }
}

/// One language of a table.
pub struct ExtLocale {
    pub names: Names,
    /// The lowest review state of what was packed.
    pub status: String,
    pub stage: Stage,
    /// Keys and lines the checks dropped (they read English).
    pub dropped: usize,
    /// Whether this language's full text pack (`lang-<code>.json.gz`) is installed on disk.
    pub downloaded: bool,
    /// Version of the installed `lang-<code>.json.gz` file, or 0 if not downloaded.
    pub extra_version: u64,
    zh_tw: String,
    zh_cn: String,
    phrases: Option<Arc<Phrases>>,
    words: Option<Arc<Words>>,
    /// Console texts that passed. Missing keys read English on the page.
    console: Option<BTreeMap<String, String>>,
    /// Desktop widget texts that passed. Missing keys read English.
    desktop: Option<BTreeMap<String, String>>,
    /// Its pack's chat replies and errand text laid over English, at Notify
    /// only ([texts]).
    chat: Option<Arc<Texts>>,
    errand: Option<Arc<Texts>>,
    /// The region drawings its downloaded pack carries that passed, as JSON
    /// text by region (served at /calls/extras/art/).
    art: BTreeMap<String, String>,
    /// The farewells of its closing that passed, for the AI's own goodbye.
    ai_farewells: Option<Vec<String>>,
    /// Its closing, when a native speaker checked it and it is verified.
    verified: Option<Closing>,
}

impl ExtLocale {
    /// A native speaker checked it.
    pub fn reviewed(&self) -> bool {
        self.status == REVIEWED
    }
}

/// A translations file in use, with the language packs installed laid over it.
pub struct LocaleTable {
    /// YYYYMMDDNN; 0 for the empty table used when the built-in one is broken.
    pub version: u64,
    langs: BTreeMap<Ext, Arc<ExtLocale>>,
    /// Closing words that passed every check, for [crate::closing].
    closing: ExtraWords,
    /// Each language's farewells that passed their examples, for telling the
    /// AI's own goodbye ([crate::closing::ai_says_translated_farewell]).
    ai_farewells: Vec<(&'static str, Vec<String>)>,
}

impl LocaleTable {
    pub fn stage(&self, e: Ext) -> Stage {
        self.langs.get(&e).map_or(Stage::None, |l| l.stage)
    }

    pub fn get(&self, e: Ext) -> Option<&ExtLocale> {
        self.langs.get(&e).map(|l| &**l)
    }

    pub fn langs(&self) -> impl Iterator<Item = (Ext, &ExtLocale)> {
        self.langs.iter().map(|(e, l)| (*e, &**l))
    }

    /// The call phrases of a language at Call or further.
    pub fn phrases(&self, e: Ext) -> Option<Arc<Phrases>> {
        self.get(e)?.phrases.clone()
    }

    /// The words the owner reads, for a language at Notify.
    pub fn words(&self, e: Ext) -> Option<Arc<Words>> {
        self.get(e)?.words.clone()
    }

    /// The chat replies or errand text of a language at Notify whose pack
    /// carries them ([texts]).
    pub fn texts(&self, file: TextFile, e: Ext) -> Option<Arc<Texts>> {
        let l = self.get(e)?;
        match file {
            TextFile::Chat => l.chat.clone(),
            TextFile::Errand => l.errand.clone(),
        }
    }

    /// The language's name in Chinese instructions.
    pub fn zh_name(&self, e: Ext, simplified: bool) -> Option<&str> {
        let l = self.get(e)?;
        Some(if simplified { &l.zh_cn } else { &l.zh_tw })
    }

    pub(crate) fn closing_words(&self) -> &ExtraWords {
        &self.closing
    }

    pub(crate) fn ai_farewells(&self) -> &[(&'static str, Vec<String>)] {
        &self.ai_farewells
    }

    /// The table of a translations file read and checked, with language packs laid over it.
    fn of(base: &LocaleBase, extras: BTreeMap<Ext, (ExtraLang, usize)>) -> Self {
        Self::of_in(english(), base, extras)
    }

    /// Same, against the given English.
    fn of_in(en: &English, base: &LocaleBase, mut extras: BTreeMap<Ext, (ExtraLang, usize)>) -> Self {
        let mut langs = BTreeMap::new();
        let mut verified = Vec::new();
        let mut ai_farewells = Vec::new();
        for (code, lang) in &base.loc.langs {
            let Some(e) = Ext::from_code(code) else { continue };
            let at = format!("langs.{code}");
            // One per field, however many rules it broke.
            let dropped = base
                .issues
                .iter()
                .filter(|i| i.field == at || i.field.starts_with(&format!("{at}.")))
                .map(|i| i.field.as_str())
                .collect::<BTreeSet<_>>()
                .len();
            let l = ext_locale(en, e, lang.clone(), extras.remove(&e), dropped);
            if let Some(words) = &l.ai_farewells {
                ai_farewells.push((e.code(), words.clone()));
            }
            if let Some(c) = &l.verified {
                verified.push((e.code(), c.clone()));
            }
            langs.insert(e, Arc::new(l));
        }
        LocaleTable { version: base.version, langs, closing: ExtraWords::from_verified(&verified), ai_farewells }
    }

    fn empty() -> Self {
        LocaleTable { version: 0, langs: BTreeMap::new(), closing: ExtraWords::default(), ai_farewells: Vec::new() }
    }
}

/// A translations file read and checked: the built-in one, or a download's
/// ([crate::update_pack]). Tables are made of it with the language packs
/// installed at the time ([table_for]).
pub(crate) struct LocaleBase {
    pub(crate) version: u64,
    loc: Locales,
    /// What the checks dropped.
    issues: Vec<Issue>,
}

/// One language of a table (its file entry, its downloaded pack if any),
/// against Bageo's English en.
fn ext_locale(en: &English, e: Ext, lang: LocaleLang, extra: Option<(ExtraLang, usize)>, dropped: usize) -> ExtLocale {
    let LocaleLang { mut names, mut status, speech, mut notify, mut console, .. } = lang;
    let mut dropped = dropped;
    let mut downloaded = false;
    let mut extra_version = 0;
    let mut desktop_file: Option<LocFile> = None;
    let (mut chat_file, mut errand_file): (Option<LocFile>, Option<LocFile>) = (None, None);
    let mut art = BTreeMap::new();
    if let Some((ex, ex_dropped)) = extra {
        names = ex.names;
        status = ex.status;
        notify = ex.notify;
        console = ex.console;
        desktop_file = ex.desktop;
        chat_file = ex.chat;
        errand_file = ex.errand;
        art = ex.art.into_iter().map(|(region, v)| (region, v.to_string())).collect::<BTreeMap<String, String>>();
        dropped += ex_dropped;
        downloaded = true;
        extra_version = ex.version;
    }
    let extract_strings = |opt: Option<&LocFile>| -> Option<BTreeMap<String, String>> {
        opt.and_then(|f| {
            let m: BTreeMap<String, String> =
                f.strings.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect();
            if m.is_empty() { None } else { Some(m) }
        })
    };
    let en_keys = en.files.get(&Kind::Notify).map_or(0, |s| s.text.keys().count());
    let phrases = speech.as_ref().and_then(|s| call_phrases(e, s));
    let words = match notify.as_ref() {
        Some(f) if phrases.is_some() && en_keys > 0 && f.keys().count() * 100 >= en_keys * READY_PERCENT => {
            Some(Arc::new(crate::locale::words_over_english(&serde_json::to_string(f).unwrap_or_default())))
        }
        _ => None,
    };
    let console_text = extract_strings(console.as_ref());
    let desktop_text = extract_strings(desktop_file.as_ref());
    let mut stage = match (&phrases, &words) {
        (Some(_), Some(_)) => Stage::Notify,
        (Some(_), None) => Stage::Call,
        _ => Stage::None,
    };
    if stage >= Stage::Notify && console_text.is_some() && console_offered(e.code()) {
        stage = Stage::Console;
    }
    // Read only once the owner's notifications are in the language, so a
    // message never pairs translated replies with English labels.
    let own_texts = |kind: Kind, f: Option<LocFile>| -> Option<Arc<Texts>> {
        let f = f.filter(|_| stage >= Stage::Notify)?;
        Some(Arc::new(Texts::over_english(&en.files.get(&kind)?.text, Some(&f))))
    };
    let (chat, errand) = (own_texts(Kind::Chat, chat_file), own_texts(Kind::Errand, errand_file));
    let closing = speech.as_ref().and_then(|s| s.closing.as_ref());
    let ai_farewells = match (&phrases, closing) {
        (Some(_), Some(c)) => ExtraWords::ai_farewells(e.code(), c),
        _ => None,
    };
    let verified = if stage >= Stage::Call && status == REVIEWED { closing.filter(|c| c.verified).cloned() } else { None };
    let zh_tw = names.zh.clone();
    let zh_cn = crate::zh_convert::to_cn(&names.zh);
    ExtLocale {
        names,
        status,
        stage,
        dropped,
        downloaded,
        extra_version,
        zh_tw,
        zh_cn,
        phrases: phrases.map(Arc::new),
        words,
        console: console_text,
        desktop: desktop_text,
        chat,
        errand,
        art,
        ai_farewells,
        verified,
    }
}

/// The call phrases of a language whose speech passed: its hello is required
/// (the opening line), its other lines fill the places English's do. Its
/// closing words are the translations' ([LocaleTable::ai_farewells],
/// [crate::closing]): the farewells and wrap-ups here are only the core
/// languages'.
fn call_phrases(e: Ext, s: &Speech) -> Option<Phrases> {
    let hello = s.hello.as_deref().map(str::trim).filter(|h| !h.is_empty())?;
    if s.preview.len() != 3 {
        return None;
    }
    let en = crate::locale::phrases(Lang::En);
    let again = s.hello_again.as_deref().map(str::trim).filter(|h| !h.is_empty()).unwrap_or(hello);
    let own = |s: &str| std::borrow::Cow::Owned(s.to_string());
    Some(Phrases {
        name_en: Lang::Ext(e).name_en(),
        stt: e.official(),
        hello: own(hello),
        hello_again: own(again),
        im_here: own(&s.im_here),
        still_there: own(&s.still_there),
        bye: own(&s.bye),
        go_ahead: own(&s.go_ahead),
        no_thanks: own(&s.no_thanks),
        think_about_it: own(&s.think_about_it),
        wait_one_more: own(&s.wait_one_more),
        no_wait: own(&s.no_wait),
        owner_fallback: en.owner_fallback.clone(),
        unavailable: own(&s.unavailable),
        preview: [own(&s.preview[0]), own(&s.preview[1]), own(&s.preview[2])],
        farewells: &[],
        wrapups: &[],
    })
}

/// Bageo's English for notifications, console, desktop widget, chat and
/// errand validation.
fn english() -> &'static English {
    static E: OnceLock<English> = OnceLock::new();
    E.get_or_init(|| {
        let mut files = BTreeMap::new();
        files.insert(Kind::Notify, en_source(NOTIFY_EN, NOTIFY_META, false));
        files.insert(Kind::Console, en_source(CONSOLE_EN, CONSOLE_META, true));
        files.insert(Kind::Desktop, desktop_en());
        files.insert(Kind::Chat, en_source(CHAT_FILES[0].1, CHAT_META, false));
        files.insert(Kind::Errand, en_source(ERRAND_FILES[0].1, ERRAND_META, false));
        English { files }
    })
}

/// Text Bageo writes itself that is read key by key ([texts]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFile {
    /// The replies in chat apps (Telegram and the like).
    Chat,
    /// What the owner reads about an AI errand.
    Errand,
}

impl TextFile {
    fn kind(self) -> Kind {
        match self {
            TextFile::Chat => Kind::Chat,
            TextFile::Errand => Kind::Errand,
        }
    }

    fn builtin_files(self) -> &'static [(Lang, &'static str); 9] {
        match self {
            TextFile::Chat => &CHAT_FILES,
            TextFile::Errand => &ERRAND_FILES,
        }
    }
}

/// One language's chat replies or errand text: every key English has, each
/// translated where the translation passed and English where it is missing
/// or did not pass.
#[derive(Debug, Default, PartialEq)]
pub struct Texts(BTreeMap<String, Value>);

impl Texts {
    /// English with the keys of a translation laid over it: keys English does
    /// not have are left out, a value of another shape stays English.
    fn over_english(en: &EnText, tr: Option<&LocFile>) -> Texts {
        let mut m: BTreeMap<String, Value> = BTreeMap::new();
        for (k, v) in en.strings.iter().chain(&en.formats) {
            m.insert(k.clone(), Value::from(v.as_str()));
        }
        for (k, v) in &en.lists {
            m.insert(k.clone(), json!(v));
        }
        let Some(tr) = tr else { return Texts(m) };
        for (k, v) in &tr.strings {
            if v.is_string() && en.strings.contains_key(k) {
                m.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in &tr.formats {
            if v.is_string() && en.formats.contains_key(k) {
                m.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in &tr.lists {
            let fits = |e: &Vec<String>| v.as_array().is_some_and(|a| a.len() == e.len() && a.iter().all(Value::is_string));
            if en.lists.get(k).is_some_and(fits) {
                m.insert(k.clone(), v.clone());
            }
        }
        Texts(m)
    }

    /// A text (or a format); None for a key English does not have.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key)?.as_str()
    }

    /// A list of texts; None for a key English does not have as a list.
    pub fn list(&self, key: &str) -> Option<Vec<&str>> {
        self.0.get(key)?.as_array()?.iter().map(Value::as_str).collect()
    }

    /// The keys, sorted.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

/// The chat replies or errand text of a language: a core language's built-in
/// file; another language's from its language pack when the table in use has
/// it at Notify; else English.
pub fn texts(file: TextFile, l: Lang) -> Held<Texts> {
    if let Lang::Ext(e) = l {
        if let Some(t) = current().texts(file, e) {
            return Held::Snap(t);
        }
    }
    static CHAT: [OnceLock<Texts>; 9] = [const { OnceLock::new() }; 9];
    static ERRAND: [OnceLock<Texts>; 9] = [const { OnceLock::new() }; 9];
    let cache = match file {
        TextFile::Chat => &CHAT,
        TextFile::Errand => &ERRAND,
    };
    let files = file.builtin_files();
    let i = files.iter().position(|(c, _)| *c == l).unwrap_or(0);
    Held::Builtin(cache[i].get_or_init(|| {
        let tr: Option<LocFile> = serde_json::from_str(files[i].1).ok();
        english().files.get(&file.kind()).map_or_else(Texts::default, |en| Texts::over_english(&en.text, tr.as_ref()))
    }))
}

fn desktop_en() -> EnSource {
    let v: Value = serde_json::from_str(DESKTOP_EN).unwrap_or_default();
    let mut strings = BTreeMap::new();
    if let Some(obj) = v.get("en").and_then(Value::as_object) {
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                strings.insert(k.clone(), s.to_string());
            }
        }
    }
    EnSource { text: EnText { schema: 1, strings, ..EnText::default() }, meta: BTreeMap::new() }
}

/// English text plus its notes. drop_lang removes the console file's lang field.
fn en_source(text: &str, meta: &str, drop_lang: bool) -> EnSource {
    let mut text: Value = serde_json::from_str(text).unwrap_or_default();
    if drop_lang {
        if let Some(obj) = text.as_object_mut() {
            obj.remove("lang");
        }
    }
    let text: EnText = serde_json::from_value(text).unwrap_or_default();
    let meta: BTreeMap<String, Meta> = serde_json::from_str(meta).unwrap_or_default();
    EnSource { text, meta }
}

/// Where a translations file comes from. The built-in one ships with the
/// program, so the "not later than tomorrow" limit on its version does not
/// apply to it: a computer whose clock is behind still gets its languages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Builtin,
    Downloaded,
}

/// "Today" for a file with no upper limit on its date.
const NO_DATE_LIMIT: i64 = i64::MAX / 2;

/// Reads a packed translations file the way 2.4 read a download (tests).
#[cfg(test)]
pub fn parse(gz: &[u8]) -> Result<(Locales, Vec<Issue>), Vec<Issue>> {
    parse_from(gz, Origin::Downloaded, bageo_packs::util::now_days())
}

/// Same, with the file's origin and today (days since 1970-01-01).
#[cfg(test)]
fn parse_from(gz: &[u8], origin: Origin, today: i64) -> Result<(Locales, Vec<Issue>), Vec<Issue>> {
    let today = if origin == Origin::Builtin { NO_DATE_LIMIT } else { today };
    sanitized(bageo_packs::locales::parse_locales_at(gz, MAX_LOCALES_BYTES, today)?)
}

/// Reads a translations file's JSON already unpacked (as a data pack holds
/// it): size, format number and header, then every language leniently.
/// Returns the translations and what was dropped.
fn parse_json(json: &[u8], origin: Origin, today: i64) -> Result<(Locales, Vec<Issue>), Vec<Issue>> {
    let today = if origin == Origin::Builtin { NO_DATE_LIMIT } else { today };
    sanitized(parse_locales_json_at(json, MAX_LOCALES_BYTES, today)?)
}

/// Every language read leniently; what was dropped.
fn sanitized(mut loc: Locales) -> Result<(Locales, Vec<Issue>), Vec<Issue>> {
    let judge = |code: &str, c: &Closing, said: &str| crate::closing::judge(code, c, said);
    let dropped = sanitize_locales(&mut loc, english(), Some(&judge));
    Ok((loc, dropped))
}

/// The built-in file's JSON, read back from the program's data pack once.
fn builtin_json() -> Result<&'static [u8], Vec<Issue>> {
    static J: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    J.get_or_init(|| {
        crate::pack_docs::doc(crate::core_pack::builtin(), crate::pack_docs::LOCALES, MAX_LOCALES_BYTES)
            .and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string()))
    })
    .as_deref()
    .map_err(|e| issue(lrule::FORMAT, format!("built-in data pack: {e}")))
}

fn issue(rule: &'static str, detail: impl Into<String>) -> Vec<Issue> {
    vec![Issue::new(ISSUE_FILE, "", rule, detail)]
}

/// The built-in translations read and checked, for the life of the program;
/// None when they do not read (a build mistake, caught by the tests).
static BUILTIN_BASE: LazyLock<Option<LocaleBase>> = LazyLock::new(|| match builtin_json().and_then(|j| parse_json(j, Origin::Builtin, 0)) {
    Ok((loc, issues)) => Some(LocaleBase { version: loc.version, loc, issues }),
    Err(issues) => {
        tracing::error!("built-in translations rejected: {}", issues.first().map(|i| i.to_string()).unwrap_or_default());
        None
    }
});

/// The built-in translations ([BUILTIN_BASE]).
pub(crate) fn builtin_base() -> Option<&'static LocaleBase> {
    BUILTIN_BASE.as_ref()
}

/// The version of the built-in translations (0 when they do not read).
pub(crate) fn builtin_version() -> u64 {
    builtin_base().map_or(0, |b| b.version)
}

/// The translations of a download ([crate::update_pack]): the document read
/// back from its tables, checked as a download is.
pub(crate) fn base_from_doc(doc: &Value) -> Result<LocaleBase, Vec<Issue>> {
    let json = serde_json::to_vec(doc).map_err(|e| issue(lrule::FORMAT, e.to_string()))?;
    let (loc, issues) = parse_json(&json, Origin::Downloaded, bageo_packs::util::now_days())?;
    Ok(LocaleBase { version: loc.version, loc, issues })
}

/// The built-in table, without language packs. One that does not read leaves
/// an empty table: only the core languages are offered.
static BUILTIN: LazyLock<Arc<LocaleTable>> =
    LazyLock::new(|| Arc::new(builtin_base().map_or_else(LocaleTable::empty, |b| LocaleTable::of(b, BTreeMap::new()))));

pub fn builtin() -> Arc<LocaleTable> {
    BUILTIN.clone()
}

/// The table of `base` (None: the built-in translations) with the language
/// packs installed laid over it; the built-in table itself when that is
/// all there is.
pub(crate) fn table_for(base: Option<&LocaleBase>) -> Arc<LocaleTable> {
    table_in(&installed_dir(), base)
}

/// The translations the next call's table is made of: a download's, or None
/// for the built-in ones.
fn published_base() -> Option<Arc<LocaleBase>> {
    crate::call_snap::for_this_call().update.as_ref().and_then(|u| u.locales.clone())
}

/// The folder the language packs are kept in (the local data pack's folder).
pub(crate) fn installed_dir() -> PathBuf {
    crate::packs_store::installed_dir()
}

/// The folder holding downloaded per-language and per-region extra packs:
/// `{CALLS_DATA_DIR}/packs/extras/`.
pub(crate) fn extras_dir(packs: &Path) -> PathBuf {
    packs.join(EXTRAS_SUBDIR)
}

/// Default extras folder under `installed_dir()`.
pub(crate) fn extras_root() -> PathBuf {
    extras_dir(&installed_dir())
}

/// A new staged path inside `extras` for an incoming `lang-<code>.json.gz`.
pub(crate) fn extra_incoming_path(extras: &Path) -> PathBuf {
    extras.join(format!("{EXTRA_INCOMING_PREFIX}{}-{}{EXTRA_INCOMING_SUFFIX}", std::process::id(), uuid::Uuid::new_v4().simple()))
}

pub(crate) fn is_extra_incoming(name: &str) -> bool {
    name.starts_with(EXTRA_INCOMING_PREFIX) && name.ends_with(EXTRA_INCOMING_SUFFIX)
}

/// Calls use the built-in translations: no download's, no language pack.
pub(crate) fn builtin_in_use() -> bool {
    Arc::ptr_eq(&current(), &BUILTIN)
}

/// Publishes `t` for the next call ([crate::call_snap::publish]).
fn set_current(t: Arc<LocaleTable>) {
    crate::call_snap::publish(|s| s.locales = t);
}

/// The table to read now: the call's own inside a call, else the one the
/// next call takes ([crate::call_snap::current]).
pub fn current() -> Arc<LocaleTable> {
    crate::call_snap::current().locales.clone()
}

/// How far a language goes now; the core languages go all the way.
pub fn stage(l: Lang) -> Stage {
    match l {
        Lang::Ext(e) => current().stage(e),
        _ => Stage::Notify,
    }
}

/// The language a settings code stands for when the given stage is needed: a
/// core language as [Lang::parse] reads it; another official language only
/// when it goes that far now, else English (the stored code is left as it is).
pub fn lang_at(code: &str, need: Stage) -> Lang {
    match Lang::parse_any(code) {
        Some(Lang::Ext(e)) if current().stage(e) >= need => Lang::Ext(e),
        Some(Lang::Ext(_)) => Lang::En,
        _ => Lang::parse(code),
    }
}

/// Clears unfinished language-pack downloads left in `extras`.
pub(crate) fn clear_unfinished_extras(extras: &Path) {
    if let Ok(entries) = std::fs::read_dir(extras) {
        for e in entries.flatten() {
            if is_extra_incoming(&e.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Reads all valid installed `lang-<code>.json.gz` files from `extras`.
fn load_extra_langs(extras: &Path) -> BTreeMap<Ext, (ExtraLang, usize)> {
    clear_unfinished_extras(extras);
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(extras) else { return out };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(code) = name.strip_prefix("lang-").and_then(|s| s.strip_suffix(".json.gz")) else {
            continue;
        };
        let Some(e) = Ext::from_code(code).filter(|ext| lang_file_name(ext.code()) == *name) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() || meta.len() > MAX_EXTRA_LANG_BYTES as u64 {
            continue;
        }
        let Ok(gz) = std::fs::read(&path) else { continue };
        match parse_lang_file(&gz, e.code(), english()) {
            Ok((lang, issues)) => {
                out.insert(e, (lang, issues.len()));
            }
            Err(issues) => {
                tracing::warn!(
                    "installed language pack {} refused ({} issue(s), first: {})",
                    name,
                    issues.len(),
                    issues.first().map(|i| i.to_string()).unwrap_or_default()
                );
            }
        }
    }
    out
}

pub(crate) fn single_extra_version(extras: &Path, e: Ext) -> u64 {
    let path = extras.join(lang_file_name(e.code()));
    let Ok(meta) = std::fs::metadata(&path) else { return 0 };
    if !meta.is_file() || meta.len() > MAX_EXTRA_LANG_BYTES as u64 {
        return 0;
    }
    let Ok(gz) = std::fs::read(&path) else { return 0 };
    parse_lang_file(&gz, e.code(), english()).map_or(0, |(l, _)| l.version)
}

/// The table of `base` (None: the built-in translations) with the language
/// packs in `packs`'s extras folder laid over it.
fn table_in(packs: &Path, base: Option<&LocaleBase>) -> Arc<LocaleTable> {
    let extras = load_extra_langs(&extras_dir(packs));
    match base {
        None if extras.is_empty() => builtin(),
        None => Arc::new(builtin_base().map_or_else(LocaleTable::empty, |b| LocaleTable::of(b, extras))),
        Some(b) => Arc::new(LocaleTable::of(b, extras)),
    }
}

/// Checks and installs one downloaded extra language pack (`lang-<code>.json.gz`)
/// and publishes the table with it for the next call.
pub(crate) fn install_extra_lang(staged: &Path, e: Ext, want: Option<u64>) -> Result<u64, Vec<Issue>> {
    let _held = crate::call_snap::data_lock();
    let base = published_base();
    let t = install_extra_lang_in(&installed_dir(), staged, e, want, base.as_deref())?;
    let ver = t.get(e).map_or(0, |l| l.extra_version);
    set_current(t);
    Ok(ver)
}

/// Checks a language pack staged in `packs`'s extras folder and renames it
/// into place; returns the table of `base` with it. The staged file never
/// stays behind.
pub(crate) fn install_extra_lang_in(packs: &Path, staged: &Path, e: Ext, want: Option<u64>, base: Option<&LocaleBase>) -> Result<Arc<LocaleTable>, Vec<Issue>> {
    let extras = extras_dir(packs);
    let res = (|| -> Result<Arc<LocaleTable>, Vec<Issue>> {
        let io = |err: std::io::Error| issue(lrule::FORMAT, format!("cannot read the language pack: {err}"));
        let len = std::fs::metadata(staged).map_err(io)?.len();
        if len > MAX_EXTRA_LANG_BYTES as u64 {
            return Err(issue(lrule::SIZE, format!("{len} bytes, the limit is {MAX_EXTRA_LANG_BYTES}")));
        }
        let gz = std::fs::read(staged).map_err(io)?;
        let (extra, _dropped) = parse_lang_file(&gz, e.code(), english())?;
        if want.is_some_and(|w| w != extra.version) {
            return Err(issue(lrule::FORMAT, format!("version {} is not the one the index names", extra.version)));
        }
        let cur_ver = single_extra_version(&extras, e);
        if cur_ver > 0 && extra.version <= cur_ver {
            return Err(issue(lrule::FORMAT, format!("version {} is not newer than the installed one ({cur_ver})", extra.version)));
        }
        std::fs::create_dir_all(&extras).map_err(|err| issue(lrule::FORMAT, format!("cannot create extras folder: {err}")))?;
        let target = extras.join(lang_file_name(e.code()));
        std::fs::rename(staged, &target).map_err(|err| issue(lrule::FORMAT, format!("cannot install the language pack: {err}")))?;
        Ok(table_in(packs, base))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(staged);
    }
    res
}

/// Removes an installed `lang-<code>.json.gz` pack and publishes the table
/// without it for the next call.
pub(crate) fn remove_extra_lang(e: Ext) -> Result<bool, std::io::Error> {
    let _held = crate::call_snap::data_lock();
    let base = published_base();
    let (tbl, removed) = remove_extra_lang_in(&installed_dir(), e, base.as_deref())?;
    if removed {
        set_current(tbl);
    }
    Ok(removed)
}

/// Deletes the language pack of `e` in `packs`'s extras folder; returns the
/// table of `base` without it and whether there was one.
pub(crate) fn remove_extra_lang_in(packs: &Path, e: Ext, base: Option<&LocaleBase>) -> Result<(Arc<LocaleTable>, bool), std::io::Error> {
    let target = extras_dir(packs).join(lang_file_name(e.code()));
    if !target.exists() {
        return Ok((current(), false));
    }
    match std::fs::remove_file(&target) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok((current(), false)),
        Err(err) => Err(err),
        Ok(()) => Ok((table_in(packs, base), true)),
    }
}

/// The core languages' names for the menus: (language, own name, English, Chinese).
const CORE_NAMES: [(Lang, &str, &str, &str); 9] = [
    (Lang::En, "English", "English", "英文"),
    (Lang::ZhTw, "繁體中文", "Traditional Chinese", "繁體中文"),
    (Lang::ZhCn, "简体中文", "Simplified Chinese", "簡體中文"),
    (Lang::Ja, "日本語", "Japanese", "日文"),
    (Lang::Ko, "한국어", "Korean", "韓文"),
    (Lang::Es, "Español", "Spanish", "西班牙文"),
    (Lang::Fr, "Français", "French", "法文"),
    (Lang::De, "Deutsch", "German", "德文"),
    (Lang::Pt, "Português", "Portuguese", "葡萄牙文"),
];

/// Core languages plus downloaded extra languages.
pub fn menu() -> Vec<Value> {
    menu_for(&[])
}

/// The languages the console offers (settings API "languages"): the 9 core
/// languages, plus downloaded extra languages, plus any built-in extra language
/// already referenced in settings (`used`), each with `downloaded`.
pub fn menu_for(used: &[&str]) -> Vec<Value> {
    let mut out: Vec<Value> = CORE_NAMES
        .iter()
        .map(|(l, native, en, zh)| {
            json!({
                "code": l.code(), "native": native, "en": en, "zh": zh,
                "dir": "ltr", "stage": "console", "reviewed": true, "downloaded": true
            })
        })
        .collect();
    let used_ext: BTreeSet<Ext> = used.iter().filter_map(|c| Ext::from_code(c)).collect();
    for (e, l) in current().langs() {
        if l.stage < Stage::Call {
            continue;
        }
        if !l.downloaded && !used_ext.contains(&e) {
            continue;
        }
        out.push(json!({
            "code": e.code(),
            "native": l.names.native,
            "en": l.names.en,
            "zh": l.names.zh,
            "dir": if writing_rtl(e.code()) { "rtl" } else { "ltr" },
            "stage": l.stage.code(),
            "reviewed": l.reviewed(),
            "downloaded": l.downloaded,
            "help": help_url(e.code()),
        }));
    }
    out
}

/// One language's console file from the pack in use, same shape as a core
/// language file. None when that language has no console text or is not
/// offered in the console (right to left, while RTL_CONSOLE is off).
pub fn console_file(code: &str) -> Option<String> {
    let e = Ext::from_code(code)?;
    let t = current();
    let l = t.get(e)?;
    if l.stage < Stage::Console {
        return None;
    }
    let strings = l.console.as_ref()?;
    if strings.is_empty() {
        return None;
    }
    Some(json!({ "schema": 1, "lang": e.code(), "strings": strings }).to_string())
}

/// One language's desktop widget translations (`lang-<code>.json.gz`), falling
/// back per missing key to English. None when not installed or empty.
pub fn desktop_file(code: &str) -> Option<String> {
    let e = Ext::from_code(code)?;
    let t = current();
    let l = t.get(e)?;
    let tr = l.desktop.as_ref()?;
    if tr.is_empty() {
        return None;
    }
    let en = &english().files.get(&Kind::Desktop)?.text.strings;
    let mut strings = BTreeMap::new();
    for (k, ev) in en {
        strings.insert(k.clone(), tr.get(k).unwrap_or(ev).clone());
    }
    Some(json!({ "schema": 1, "lang": e.code(), "strings": strings }).to_string())
}

/// A region's drawing from the downloaded language packs of table (JSON text,
/// already checked when the pack was read). None when no downloaded pack
/// carries it; deleting a pack takes its drawings with it.
pub(crate) fn region_art_in(table: &LocaleTable, region: &str) -> Option<String> {
    table.langs().filter(|(_, l)| l.downloaded).find_map(|(_, l)| l.art.get(region).cloned())
}

/// Test translations (it, th, ar, fa, ru), only ever built in tests: the
/// names and call speech of crates/packs/tests/fixtures/locales, and made-up
/// notification text for it and ar so they reach Notify.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    const FIX: [(&str, &str, &str); 4] = [
        (
            "it",
            include_str!("../../packs/tests/fixtures/locales/languages/it/names.json"),
            include_str!("../../packs/tests/fixtures/locales/languages/it/call.json"),
        ),
        (
            "th",
            include_str!("../../packs/tests/fixtures/locales/languages/th/names.json"),
            include_str!("../../packs/tests/fixtures/locales/languages/th/call.json"),
        ),
        (
            "ar",
            include_str!("../../packs/tests/fixtures/locales/languages/ar/names.json"),
            include_str!("../../packs/tests/fixtures/locales/languages/ar/call.json"),
        ),
        (
            "fa",
            include_str!("../../packs/tests/fixtures/locales/languages/fa/names.json"),
            include_str!("../../packs/tests/fixtures/locales/languages/fa/call.json"),
        ),
    ];

    /// Keys left out of the Italian notifications: they read English.
    pub(crate) const IT_MISSING: [&str; 2] = ["n_test_body", "s_nothing"];

    fn placeholders(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            let Some(j) = rest[i..].find('}') else { break };
            out.push(&rest[i..i + j + 1]);
            rest = &rest[i + j + 1..];
        }
        out
    }

    /// A made-up translation of English text: a word of the language and the
    /// English placeholders; text without letters stays as it is.
    fn made_up(word: &str, en: &str) -> String {
        let ph = placeholders(en);
        let mut outside = en.to_string();
        for p in &ph {
            outside = outside.replace(p, "");
        }
        if ph.is_empty() && !outside.chars().any(char::is_alphabetic) {
            return en.to_string();
        }
        std::iter::once(word).chain(ph.iter().copied()).collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn notify(word: &str, skip: &[&str]) -> Value {
        let en: Value = serde_json::from_str(NOTIFY_EN).unwrap();
        let mut strings = serde_json::Map::new();
        for (k, v) in en["strings"].as_object().unwrap() {
            if !skip.contains(&k.as_str()) {
                strings.insert(k.clone(), json!(made_up(word, v.as_str().unwrap())));
            }
        }
        let mut lists = serde_json::Map::new();
        for (k, v) in en["lists"].as_object().unwrap() {
            let items: Vec<String> = v.as_array().unwrap().iter().map(|i| made_up(word, i.as_str().unwrap())).collect();
            lists.insert(k.clone(), json!(items));
        }
        json!({"strings": strings, "lists": lists, "formats": en["formats"].clone()})
    }

    /// Made-up console text for a language: every English key, one word of it.
    pub(crate) fn console(word: &str) -> Value {
        let en: Value = serde_json::from_str(CONSOLE_EN).unwrap();
        let mut strings = serde_json::Map::new();
        for (k, v) in en["strings"].as_object().unwrap() {
            strings.insert(k.clone(), json!(made_up(word, v.as_str().unwrap())));
        }
        json!({ "strings": strings })
    }

    /// The test translations as JSON (edit before packing).
    pub(crate) fn value(version: u64) -> Value {
        let mut langs = serde_json::Map::new();
        for (code, names, call) in FIX {
            let mut n: Value = serde_json::from_str(names).unwrap();
            let n = n.as_object_mut().unwrap();
            n.remove("schema");
            let status = n.remove("status").unwrap();
            let call: Value = serde_json::from_str(call).unwrap();
            let mut speech = call["speech"].clone();
            speech["hello"] = call["hello"]["hello"].clone();
            speech["hello_again"] = call["hello"]["hello_again"].clone();
            let mut lang = json!({"names": n, "status": status, "speech": speech});
            match code {
                "it" => lang["notify"] = notify("Avviso", &IT_MISSING),
                "ar" => lang["notify"] = notify("إشعار", &[]),
                _ => {}
            }
            langs.insert(code.to_string(), lang);
        }
        // Names only: no call speech, so it goes nowhere.
        langs.insert(
            "ru".into(),
            json!({"names": {"code": "ru", "official": "ru-RU", "native": "Русский", "en": "Russian", "zh": "俄文"}, "status": "ai_draft"}),
        );
        json!({
            "format": 1, "version": version, "built_at": "2026-11-21T00:00:00Z", "source_commit": "test",
            "checker": "bageo-packs test", "english_source": "", "langs": langs,
        })
    }

    pub(crate) fn pack(v: &Value) -> Vec<u8> {
        let loc: Locales = serde_json::from_value(v.clone()).unwrap();
        bageo_packs::locales::pack_locales(&loc).unwrap()
    }

    /// The built-in translations, read back from the data pack and packed as
    /// a download is.
    pub(crate) fn builtin_gz() -> Vec<u8> {
        pack(&serde_json::from_slice(builtin_json().unwrap()).unwrap())
    }

    /// The same at another version.
    pub(crate) fn builtin_gz_at(version: u64) -> Vec<u8> {
        let mut v: Value = serde_json::from_slice(builtin_json().unwrap()).unwrap();
        v["version"] = version.into();
        pack(&v)
    }

    /// The test translations, packed, at version (edit changes them first).
    pub(crate) fn gz(version: u64, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut v = value(version);
        edit(&mut v);
        pack(&v)
    }

    /// A packed file read as a download, without language packs.
    pub(crate) fn base(gz: &[u8]) -> LocaleBase {
        let (loc, issues) = parse(gz).unwrap();
        LocaleBase { version: loc.version, loc, issues }
    }

    /// The table of a packed file, without language packs.
    pub(crate) fn table(gz: &[u8]) -> Arc<LocaleTable> {
        Arc::new(LocaleTable::of(&base(gz), BTreeMap::new()))
    }

    /// Makes the test translations the table this test's calls read.
    pub(crate) fn use_table() -> Arc<LocaleTable> {
        use_gz(&gz(builtin().version + 1, |_| {}))
    }

    /// Makes a given packed file the table in use (no install).
    pub(crate) fn use_gz(gz: &[u8]) -> Arc<LocaleTable> {
        let t = table(gz);
        set_current(t.clone());
        t
    }

    /// Back to the built-in table (no file touched).
    pub(crate) fn use_builtin() {
        set_current(builtin());
    }

    /// A table without languages, at the built-in version: what tests read
    /// unless they choose another (the core languages only, as before any
    /// translation).
    pub(crate) fn empty() -> Arc<LocaleTable> {
        static T: LazyLock<Arc<LocaleTable>> = LazyLock::new(|| Arc::new(LocaleTable { version: builtin().version, ..LocaleTable::empty() }));
        T.clone()
    }

    /// Makes the table without languages the one in use.
    pub(crate) fn use_empty() {
        set_current(empty());
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{gz, use_empty, use_gz, use_table, IT_MISSING};
    use super::*;

    fn ext(code: &str) -> Ext {
        Ext::from_code(code).unwrap()
    }

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bageo-locales-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The shipped file's version: a release of bageo-packs (YYYYMMDDNN), no
    /// older than the one Bageo 2.2.0 shipped.
    fn shipped_version_ok(v: u64) -> bool {
        let (month, day) = (v / 10_000 % 100, v / 100 % 100);
        (2026112702..10_000_000_000).contains(&v) && (1..=12).contains(&month) && (1..=31).contains(&day)
    }

    #[test]
    fn builtin_translations_read_with_their_languages_and_desktop_english() {
        let t = builtin();
        assert!(shipped_version_ok(t.version), "{}", t.version);
        assert_eq!(t.langs().count(), 63);
        assert!(t.get(ext("fa")).is_some());
        let en = &english().files[&Kind::Notify];
        assert!(en.text.keys().count() >= 140);
        assert_eq!(en.meta.len(), en.text.keys().count(), "notes read");
        assert!(english().files[&Kind::Desktop].text.strings.contains_key("h_ok"));
        assert!(builtin_in_use(), "tests read the shipped file unless they choose a table");
        use_empty();
        assert!(!builtin_in_use() && current().langs().count() == 0);
    }

    #[test]
    fn the_shipped_translations_carry_seventy_call_only_languages() {
        let (loc, dropped) = parse_from(&testing::builtin_gz(), Origin::Builtin, 0).unwrap_or_else(|i| panic!("{}", i[0]));
        assert!(shipped_version_ok(loc.version), "{}", loc.version);
        assert_eq!(loc.version, builtin().version);
        // Built from the same bageo-packs release as the built-in data pack: not an older translations file left behind.
        assert_eq!(loc.version, crate::packs_store::builtin().version, "the built-in translations and data pack come from different releases");
        assert!(dropped.is_empty(), "{:?}", dropped.iter().map(|i| i.to_string()).collect::<Vec<_>>());
        let t = builtin();
        assert_eq!(t.langs().count(), 63);
        for (e, l) in t.langs() {
            assert_eq!(l.stage, Stage::Call, "{e:?}");
            assert!(!l.downloaded, "{e:?}");
            assert_eq!(l.dropped, 0, "{e:?}");
            assert!(!l.reviewed(), "{e:?}: AI drafts until a native speaker checks them");
            assert_eq!(l.names.code, e.code());
            assert!(t.words(e).is_none() && l.console.is_none() && l.desktop.is_none(), "{e:?}: call-only");
            let p = t.phrases(e).unwrap();
            assert!(!p.hello.is_empty() && p.stt == e.official(), "{e:?}");
        }
        // Every shipped language's farewells pass their closing examples.
        let left_out: Vec<&str> = t.langs().filter(|(_, l)| l.ai_farewells.is_none()).map(|(e, _)| e.code()).collect();
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(t.ai_farewells().len(), t.langs().count());
        testing::use_builtin();
        assert_eq!(menu().len(), 9, "undownloaded extra languages stay out of the menu");
        let with_used = menu_for(&["it", "ar"]);
        assert_eq!(with_used.len(), 11);
        assert!(with_used[9..].iter().all(|x| x["downloaded"] == false && x["stage"] == "call"));
    }

    #[test]
    fn console_text_puts_a_language_in_the_console_menu_except_right_to_left_ones() {
        let packed = gz(builtin().version + 1, |v| {
            for (code, word) in [("it", "Consola"), ("ar", "لوحة"), ("th", "แผง")] {
                v["langs"][code]["console"] = testing::console(word);
            }
        });
        let t = use_gz(&packed);
        let menu = menu_for(&["it", "th", "ar", "fa"]);
        let stage = |code: &str| menu.iter().find(|x| x["code"] == code).unwrap()["stage"].clone();
        assert_eq!(stage("it"), "console");
        // Thai has console text but no notifications in this test table: the console needs Notify first.
        assert_eq!(stage("th"), "call");
        // Arabic has both notifications and console text, and RTL console support is enabled.
        assert_eq!(stage("ar"), "console");
        assert_eq!(t.get(ext("ar")).unwrap().stage, Stage::Console);
        // fa has no console text: still Call.
        assert_eq!(stage("fa"), "call");
        let it = menu.iter().find(|x| x["code"] == "it").unwrap();
        assert_eq!(it["help"], "https://github.com/h4lo-void/bageo-packs/tree/main/languages/it");
        // The file is served in the same shape as a core language file.
        let file: Value = serde_json::from_str(&console_file("it").unwrap()).unwrap();
        assert_eq!((file["schema"].as_u64(), file["lang"].as_str()), (Some(1), Some("it")));
        assert!(file["strings"].as_object().unwrap().len() >= 1250);
        assert!(console_file("ar").is_some());
        assert!(console_file("zz").is_none() && console_file("fa").is_none());
        testing::use_builtin();
    }

    #[test]
    fn a_clock_that_is_behind_keeps_the_builtin_translations_and_refuses_later_downloads() {
        // Today is 1970-01-01: the built-in file is still read...
        let shipped = testing::builtin_gz();
        assert!(parse_from(&shipped, Origin::Builtin, 0).is_ok());
        assert!(parse_json(builtin_json().unwrap(), Origin::Builtin, 0).is_ok());
        assert_eq!(builtin().langs().count(), 63);
        // ...and the same bytes as a download are refused for their date.
        let e = parse_from(&shipped, Origin::Downloaded, 0).unwrap_err();
        assert!(e.iter().any(|i| i.detail.contains("later than tomorrow")), "{}", e[0]);
        // With the real clock a download dated in the future is refused too.
        let future = gz(2999010101, |_| {});
        let e = parse(&future).unwrap_err();
        assert!(e.iter().any(|i| i.detail.contains("later than tomorrow")), "{}", e[0]);
        assert!(parse_from(&future, Origin::Builtin, 0).is_ok());
        // A data pack download's translations dated in the future are refused too.
        let mut doc: Value = serde_json::from_slice(builtin_json().unwrap()).unwrap();
        doc["version"] = 2999010101u64.into();
        let e = base_from_doc(&doc).err().unwrap();
        assert!(e.iter().any(|i| i.detail.contains("later than tomorrow")), "{}", e[0]);
        doc["version"] = (builtin().version + 1).into();
        assert_eq!(base_from_doc(&doc).unwrap().version, builtin().version + 1);
    }

    #[test]
    fn stages_are_worked_out_from_what_passed() {
        let t = use_table();
        assert_eq!(t.stage(ext("it")), Stage::Notify);
        assert_eq!(t.stage(ext("ar")), Stage::Notify);
        assert_eq!(t.stage(ext("th")), Stage::Call);
        assert_eq!(t.stage(ext("fa")), Stage::Call);
        assert_eq!(t.stage(ext("ru")), Stage::None, "names only");
        assert_eq!(t.stage(ext("tr")), Stage::None, "not in the file");
        assert_eq!(stage(Lang::Ja), Stage::Notify, "core languages go all the way");
        // A language without a hello does not reach Call; one under the notify
        // share stays at Call.
        let t = use_gz(&gz(builtin().version + 1, |v| {
            v["langs"]["th"]["speech"].as_object_mut().unwrap().remove("hello");
            let s = v["langs"]["it"]["notify"]["strings"].as_object_mut().unwrap();
            let keys: Vec<String> = s.keys().take(10).cloned().collect();
            for k in keys {
                s.remove(&k);
            }
        }));
        assert_eq!(t.stage(ext("th")), Stage::None);
        assert_eq!(t.stage(ext("it")), Stage::Call);
        assert_eq!(t.stage(ext("ar")), Stage::Notify);
        // The status the file carries says nothing about the stage.
        let t = use_gz(&gz(builtin().version + 1, |v| v["langs"]["ru"]["status"] = "local_reviewed".into()));
        assert_eq!(t.stage(ext("ru")), Stage::None);
        assert!(t.get(ext("ru")).unwrap().reviewed());
    }

    #[test]
    fn the_menu_lists_core_languages_and_ready_ones_only() {
        use_table();
        let m = menu_for(&["it", "th", "ar", "fa", "ru"]);
        let codes: Vec<&str> = m.iter().map(|x| x["code"].as_str().unwrap()).collect();
        assert_eq!(&codes[..9], ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"]);
        for c in ["it", "th", "ar", "fa"] {
            assert!(codes.contains(&c), "{c}");
        }
        assert!(!codes.contains(&"ru"), "a language at no stage is not offered");
        let ar = m.iter().find(|x| x["code"] == "ar").unwrap();
        assert_eq!((ar["dir"].as_str(), ar["stage"].as_str(), ar["reviewed"].as_bool()), (Some("rtl"), Some("notify"), Some(false)));
        let th = m.iter().find(|x| x["code"] == "th").unwrap();
        assert_eq!(th["stage"].as_str(), Some("call"));
        assert!(m[0]["reviewed"].as_bool().unwrap() && m[0]["stage"] == "console");
        // Without used or downloaded extras, only core 9 appear.
        assert_eq!(menu().len(), 9);
        // A table without languages: the core languages only.
        use_empty();
        assert_eq!(menu().len(), 9);
        assert_eq!(menu_for(&["it", "ar"]).len(), 9);
    }

    #[test]
    fn extra_lang_files_install_remove_enforce_600k_and_version() {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write as _;

        let pack_extra = |version: u64, desktop_ok: bool| -> Vec<u8> {
            let v = testing::value(version);
            let mut it = v["langs"]["it"].clone();
            it.as_object_mut().unwrap().remove("speech");
            it["console"] = testing::console("Console");
            let desk = if desktop_ok {
                json!({ "strings": { "h_ok": "Tutto ok" } })
            } else {
                Value::Null
            };
            let mut obj = json!({
                "format": bageo_packs::extras::EXTRAS_FORMAT,
                "code": "it",
                "version": version,
                "built_at": "2026-11-21T08:00:00Z",
                "source_commit": "test",
                "names": it["names"],
                "status": "ai_checked",
                "notify": it["notify"],
                "console": it["console"],
            });
            if !desk.is_null() {
                obj["desktop"] = desk;
            }
            let bytes = serde_json::to_vec(&obj).unwrap();
            let mut enc = GzEncoder::new(Vec::new(), Compression::best());
            enc.write_all(&bytes).unwrap();
            enc.finish().unwrap()
        };

        let dir = tmp();
        let extras = extras_dir(&dir);
        std::fs::create_dir_all(&extras).unwrap();

        // Install v2 for Italian: overlays notify, console & desktop onto call-only builtin.
        let staged = extra_incoming_path(&extras);
        std::fs::write(&staged, pack_extra(2026112102, true)).unwrap();
        let t = install_extra_lang_in(&dir, &staged, ext("it"), Some(2026112102), None).unwrap();
        set_current(t.clone());
        let it_loc = t.get(ext("it")).unwrap();
        assert_eq!(it_loc.stage, Stage::Console);
        assert!(it_loc.downloaded && it_loc.extra_version == 2026112102);
        assert!(t.phrases(ext("it")).is_some(), "builtin call phrases stay");
        let df: Value = serde_json::from_str(&desktop_file("it").unwrap()).unwrap();
        assert_eq!(df["lang"], "it");
        assert_eq!(df["strings"]["h_ok"], "Tutto ok");
        assert_eq!(df["strings"]["quit"], "Quit", "missing keys fall back to English");
        let m = menu_for(&["th"]);
        assert_eq!(m.len(), 11);
        assert!(m.iter().any(|x| x["code"] == "it" && x["downloaded"] == true));
        assert!(m.iter().any(|x| x["code"] == "th" && x["downloaded"] == false && x["stage"] == "call"));

        // Downgrade or same version is refused.
        let staged_old = extra_incoming_path(&extras);
        std::fs::write(&staged_old, pack_extra(2026112101, true)).unwrap();
        assert!(install_extra_lang_in(&dir, &staged_old, ext("it"), Some(2026112101), None).is_err());
        assert!(!staged_old.exists());

        // Zip bomb (> 600 KiB unpacked) is refused.
        let mut bomb_json = b"{\"format\":1,\"code\":\"it\",\"version\":2026112109,\"built_at\":\"2026-11-21T08:00:00Z\",\"source_commit\":\"test\",\"names\":{\"code\":\"it\",\"official\":\"it\",\"native\":\"Italiano\",\"en\":\"Italian\",\"zh\":\"x\"}".to_vec();
        bomb_json.resize(MAX_EXTRA_LANG_BYTES + 2048, b' ');
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&bomb_json).unwrap();
        let bomb_gz = enc.finish().unwrap();
        let staged_bomb = extra_incoming_path(&extras);
        std::fs::write(&staged_bomb, bomb_gz).unwrap();
        assert!(install_extra_lang_in(&dir, &staged_bomb, ext("it"), None, None).is_err());

        // Removing the only pack goes back to the built-in table and drops
        // Italian back to Stage::Call.
        let (t2, removed) = remove_extra_lang_in(&dir, ext("it"), None).unwrap();
        assert!(removed);
        assert!(Arc::ptr_eq(&t2, &builtin()));
        set_current(t2.clone());
        assert_eq!(t2.stage(ext("it")), Stage::Call);
        assert!(!t2.get(ext("it")).unwrap().downloaded);
        assert!(desktop_file("it").is_none());

        testing::use_builtin();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_codes_fall_back_to_english_below_their_stage() {
        use_table();
        assert_eq!(lang_at("it", Stage::Notify), Lang::Ext(ext("it")));
        assert_eq!(lang_at("th", Stage::Call), Lang::Ext(ext("th")));
        assert_eq!(lang_at("th", Stage::Notify), Lang::En);
        assert_eq!(lang_at("ru", Stage::Call), Lang::En);
        assert_eq!(lang_at("ja", Stage::Notify), Lang::Ja);
        assert_eq!(lang_at("zh_tw", Stage::Call), Lang::ZhTw);
        assert_eq!(lang_at("klingon", Stage::Call), Lang::En);
        use_empty();
        assert_eq!(lang_at("it", Stage::Call), Lang::En);
        assert_eq!(Lang::parse("it"), Lang::En, "parse never gives another language");
    }

    #[test]
    fn notifications_read_the_translation_and_english_where_a_key_is_missing() {
        use_table();
        let en = crate::locale::words(Lang::En);
        let it = crate::locale::words(Lang::Ext(ext("it")));
        assert_eq!(it.n_incoming, "Avviso");
        assert_eq!(it.n_repeat_body, "Avviso {number} {count}");
        let all_en = serde_json::to_value(&*en).unwrap();
        let all_it = serde_json::to_value(&*it).unwrap();
        for k in IT_MISSING {
            assert_eq!(all_it[k], all_en[k], "{k} reads English");
        }
        assert_eq!(it.quote, en.quote);
        let ar = crate::locale::words(Lang::Ext(ext("ar")));
        assert_eq!(ar.n_summary, "إشعار");
        assert_eq!(crate::locale::fill_in(Lang::Ext(ext("ar")), &ar.n_repeat_body, &[("number", "0912"), ("count", "3")]), "إشعار 0912 3");
        // A language at Call only reads English, as before.
        assert!(std::ptr::eq(&*crate::locale::words(Lang::Ext(ext("th"))), &*en));
        assert!(std::ptr::eq(&*crate::locale::words(Lang::Ext(ext("fa"))), &*en));
    }

    #[test]
    fn a_broken_key_is_dropped_alone() {
        let t = use_gz(&gz(builtin().version + 1, |v| {
            v["langs"]["it"]["notify"]["strings"]["n_incoming"] = "Chiama <b>subito</b> https://x.example".into();
            v["langs"]["it"]["notify"]["strings"]["no_such_key"] = "Sconosciuto".into();
        }));
        let it = t.get(ext("it")).unwrap();
        assert_eq!(it.stage, Stage::Notify);
        assert_eq!(it.dropped, 1, "the broken key; an unknown key is ignored quietly");
        assert_eq!(crate::locale::words(Lang::Ext(ext("it"))).n_incoming, crate::locale::words(Lang::En).n_incoming);
        assert_eq!(crate::locale::words(Lang::Ext(ext("it"))).n_outgoing, "Avviso");
        // A broken speech line costs that language its call stage only.
        let t = use_gz(&gz(builtin().version + 1, |v| v["langs"]["th"]["speech"]["bye"] = "\u{202E}สวัสดี".into()));
        assert_eq!(t.stage(ext("th")), Stage::None);
        assert_eq!(t.stage(ext("it")), Stage::Notify);
        // A language not on the official list is left out alone.
        let t = use_gz(&gz(builtin().version + 1, |v| {
            let fa = v["langs"]["fa"].clone();
            v["langs"]["tlh"] = fa;
        }));
        assert_eq!(t.stage(ext("fa")), Stage::Call);
        assert_eq!(t.langs().count(), 5);
    }

    #[test]
    fn calls_get_the_language_name_hello_and_lines() {
        use_table();
        for (code, name, hello) in [("it", "Italian", "Pronto?"), ("th", "Thai", "ฮัลโหล"), ("ar", "Arabic", "ألو؟"), ("fa", "Persian", "الو؟")] {
            let l = Lang::Ext(ext(code));
            let p = crate::locale::phrases(l);
            assert_eq!((p.name_en, &*p.hello), (name, hello), "{code}");
            assert_eq!(p.stt, ext(code).official(), "{code}");
            let pack = crate::prompts::pack(l);
            assert!(pack.persona_default.contains(&format!("Speak {name}")), "{code}: {}", pack.persona_default);
            assert!(!pack.persona_default.contains("Speak English"), "{code}");
            assert!(pack.kick_open_persona.contains(hello), "{code}: {}", pack.kick_open_persona);
            assert!(pack.hello_loop_note.contains(&*p.im_here), "{code}: {}", pack.hello_loop_note);
            assert!(!pack.hello_loop_note.contains("I'm here, I can hear you"), "{code}");
            assert!(pack.legacy_persona_default.contains(&*p.no_wait), "{code}");
            assert!(!pack.legacy_persona_default.contains("台灣"), "{code}");
            assert!(Arc::ptr_eq(&pack, &crate::prompts::pack(l)), "built once per snapshot");
        }
        // A language at no stage, or one not in the file: English, no panic.
        for code in ["ru", "tr", "sw"] {
            let l = Lang::Ext(ext(code));
            assert!(Arc::ptr_eq(&crate::prompts::pack(l), &crate::prompts::pack(Lang::En)), "{code}");
            assert_eq!(crate::locale::phrases(l).hello, "Hello?");
        }
    }

    #[test]
    fn an_update_is_used_from_the_next_call() {
        let v0 = builtin().version;
        use_table();
        let it = Lang::Ext(ext("it"));
        let call = crate::call_snap::for_this_call();
        let before = crate::prompts::pack(it);
        assert!(before.kick_open_persona.contains("Pronto?"));
        use_gz(&gz(v0 + 2, |v| v["langs"]["it"]["speech"]["hello"] = "Pronto, chi parla?".into()));
        let after = crate::prompts::pack(it);
        assert!(after.kick_open_persona.contains("Pronto, chi parla?"), "{}", after.kick_open_persona);
        assert!(!before.kick_open_persona.contains("chi parla"), "a call going keeps its prompts");
        crate::call_snap::sync_scope(call, || assert!(Arc::ptr_eq(&crate::prompts::pack(it), &before), "the call's own prompts"));
        assert_eq!(crate::locale::phrases(it).hello, "Pronto, chi parla?");
    }

    /// A language pack (lang-<code>.json.gz) at version: every notification
    /// key one word of the language, the desktop's "h_ok" too (no console
    /// text, to keep the many installs below quick).
    fn lang_pack(code: &str, version: u64, word: &str) -> Vec<u8> {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write as _;
        let names = serde_json::to_value(&builtin().get(ext(code)).unwrap().names).unwrap();
        let obj = json!({
            "format": bageo_packs::extras::EXTRAS_FORMAT,
            "code": code,
            "version": version,
            "built_at": "2026-11-21T08:00:00Z",
            "source_commit": "test",
            "names": names,
            "status": "ai_checked",
            "notify": testing::notify(word, &[]),
            "desktop": { "strings": { "h_ok": word } },
        });
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&serde_json::to_vec(&obj).unwrap()).unwrap();
        enc.finish().unwrap()
    }

    /// More packs than the old cap of 8 per run install and remove one after
    /// another, twice, with no restart; each table replaced is freed once
    /// nothing holds it, so nothing piles up.
    #[test]
    fn a_dozen_language_packs_install_and_remove_in_one_run_and_old_tables_are_freed() {
        const LANGS: [(&str, &str); 12] = [
            ("it", "Tutto bene"),
            ("th", "เรียบร้อยดี"),
            ("vi", "Ổn cả rồi"),
            ("ar", "كل شيء بخير"),
            ("hi", "सब ठीक है"),
            ("ru", "Всё в порядке"),
            ("tr", "Tamam"),
            ("pl", "Dobrze"),
            ("id", "Beres"),
            ("he", "הכל בסדר"),
            ("fa", "خوب است"),
            ("uk", "Усе гаразд"),
        ];
        let dir = tmp();
        let extras = extras_dir(&dir);
        std::fs::create_dir_all(&extras).unwrap();
        let mut replaced: Vec<std::sync::Weak<LocaleTable>> = Vec::new();
        let mut run = || {
            for (i, (code, word)) in LANGS.iter().enumerate() {
                let e = ext(code);
                let staged = extra_incoming_path(&extras);
                std::fs::write(&staged, lang_pack(code, 2026112201, word)).unwrap();
                replaced.push(Arc::downgrade(&current()));
                let t = install_extra_lang_in(&dir, &staged, e, Some(2026112201), None).unwrap();
                set_current(t.clone());
                let l = t.get(e).unwrap();
                assert!(l.downloaded && l.extra_version == 2026112201, "{code}");
                assert!(t.stage(e) >= Stage::Notify, "{code}: {:?}", t.stage(e));
                assert_eq!(t.phrases(e).map(|p| p.hello.clone()), builtin().phrases(e).map(|p| p.hello.clone()), "{code}: built-in call speech stays");
                let df: Value = serde_json::from_str(&desktop_file(code).unwrap()).unwrap();
                assert_eq!(df["strings"]["h_ok"], *word);
                assert_eq!(df["strings"]["quit"], "Quit", "{code}: missing keys read English");
                assert!(LANGS[..i].iter().all(|(c, _)| t.get(ext(c)).unwrap().downloaded), "{code}: the ones before stay");
            }
            for (code, _) in LANGS {
                let e = ext(code);
                replaced.push(Arc::downgrade(&current()));
                let (t, removed) = remove_extra_lang_in(&dir, e, None).unwrap();
                assert!(removed, "{code}");
                set_current(t.clone());
                assert!(!t.get(e).unwrap().downloaded, "{code}");
                assert_eq!(t.stage(e), builtin().stage(e), "{code}");
                assert!(t.words(e).is_none(), "{code}: notifications read English again");
                assert!(desktop_file(code).is_none(), "{code}");
            }
            assert!(builtin_in_use(), "all removed: the built-in table itself");
        };
        run();
        run();
        assert_eq!(replaced.len(), 4 * LANGS.len());
        let alive: Vec<usize> = replaced.iter().enumerate().filter(|(_, w)| w.upgrade().is_some_and(|t| !Arc::ptr_eq(&t, &builtin()))).map(|(i, _)| i).collect();
        assert!(alive.is_empty(), "replaced tables still held: {alive:?}");
        testing::use_builtin();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The language packs are laid over a download's translations and stay
    /// when it goes; the built-in translations come back with them.
    #[test]
    fn language_packs_stay_over_a_download_and_after_it() {
        let v0 = builtin().version;
        let dir = tmp();
        let extras = extras_dir(&dir);
        std::fs::create_dir_all(&extras).unwrap();
        let download = testing::base(&testing::builtin_gz_at(v0 + 1));
        for (code, word) in [("it", "Va bene così"), ("th", "ตกลงครับ"), ("ar", "حسناً")] {
            let staged = extra_incoming_path(&extras);
            std::fs::write(&staged, lang_pack(code, 2026112202, word)).unwrap();
            set_current(install_extra_lang_in(&dir, &staged, ext(code), None, Some(&download)).unwrap());
        }
        assert_eq!(current().version, v0 + 1);
        // The download goes: the built-in translations with the packs.
        set_current(table_in(&dir, None));
        let back = current();
        assert_eq!(back.version, v0);
        for (code, word) in [("it", "Va bene così"), ("th", "ตกลงครับ"), ("ar", "حسناً")] {
            let e = ext(code);
            assert!(back.get(e).unwrap().downloaded, "{code}: the pack stays");
            assert_eq!(back.phrases(e).map(|p| p.hello.clone()), builtin().phrases(e).map(|p| p.hello.clone()), "{code}: built-in call speech");
            let df: Value = serde_json::from_str(&desktop_file(code).unwrap()).unwrap();
            assert_eq!(df["strings"]["h_ok"], word);
        }
        for code in ["it", "th", "ar"] {
            set_current(remove_extra_lang_in(&dir, ext(code), None).unwrap().0);
        }
        assert!(builtin_in_use());
        testing::use_builtin();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_itself_is_checked_before_any_language() {
        let v0 = builtin().version;
        // Bytes after the gzip data.
        let mut tail = gz(v0 + 1, |_| {});
        tail.extend_from_slice(b"extra");
        assert!(parse(&tail).is_err());
        // A newer format.
        let e = parse(&gz(v0 + 1, |v| v["format"] = 2.into())).err().unwrap();
        assert!(e[0].detail.contains("update Bageo"), "{}", e[0]);
        // More than the limit once unpacked: stopped while reading.
        let mut big = b"{\"format\":1,\"langs\":{}".to_vec();
        big.resize(MAX_LOCALES_BYTES + 1024, b' ');
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, &big).unwrap();
        let bomb = enc.finish().unwrap();
        assert!(bomb.len() < 1024 * 1024);
        let e = parse(&bomb).err().unwrap();
        assert!(e[0].detail.contains("stopped reading"), "{}", e[0]);
        // One language over 600 KB is left out alone.
        let loc = parse(&gz(v0 + 1, |v| v["langs"]["it"]["names"]["aliases"] = json!(vec!["x".repeat(700 * 1024)]))).unwrap().0;
        assert!(!loc.langs.contains_key("it") && loc.langs.contains_key("th"));
    }

    #[test]
    fn embedded_slim_meta_matches_full_disk_meta_and_is_compact() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let notify_raw = std::fs::read_to_string(dir.join("data/i18n/notify/_meta.json")).unwrap();
        let console_raw = std::fs::read_to_string(dir.join("static/i18n/_meta.json")).unwrap();

        // 48,000 since the booking features added their texts.
        assert!(CONSOLE_META.len() < 48_000, "CONSOLE_META too large: {} bytes", CONSOLE_META.len());
        assert!(CONSOLE_META.len() * 4 < console_raw.len(), "CONSOLE_META {} vs {}", CONSOLE_META.len(), console_raw.len());
        assert!(NOTIFY_META.len() * 4 < notify_raw.len(), "NOTIFY_META {} vs {}", NOTIFY_META.len(), notify_raw.len());

        for (label, text, slim_str, full_str, drop_lang) in [
            ("notify", NOTIFY_EN, NOTIFY_META, notify_raw.as_str(), false),
            ("console", CONSOLE_EN, CONSOLE_META, console_raw.as_str(), true),
        ] {
            let slim_src = en_source(text, slim_str, drop_lang);
            let full_meta: BTreeMap<String, Meta> = serde_json::from_str(full_str).unwrap();
            assert_eq!(slim_src.meta.len(), full_meta.len(), "{label}: key count");
            for (k, full_m) in &full_meta {
                let slim_m = slim_src.meta.get(k).unwrap_or_else(|| panic!("{label}: missing key {k}"));
                assert_eq!(slim_m.placeholders, full_m.placeholders, "{label}: placeholders for {k}");
                assert_eq!(slim_m.max, full_m.max, "{label}: max for {k}");
                assert_eq!(slim_m.same_ok, full_m.same_ok, "{label}: same_ok for {k}");
                assert!(slim_m.place.is_empty() && slim_m.who.is_empty(), "{label}: translator notes leaked for {k}");
            }
        }
    }

    /// A language pack (`lang-<code>.json.gz`) of `e` with made-up
    /// notifications and console text in the language's own name.
    fn pack_of_lang(e: Ext, names: &Names, status: &str, version: u64, with_console: bool) -> Vec<u8> {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write as _;
        let word = names.native.as_str();
        let mut obj = json!({
            "format": bageo_packs::extras::EXTRAS_FORMAT, "code": e.code(), "version": version,
            "built_at": "2026-12-03T08:00:00Z", "source_commit": "test",
            "names": names, "status": status, "notify": testing::notify(word, &[]),
        });
        if with_console {
            obj["console"] = testing::console(word);
        }
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&serde_json::to_vec(&obj).unwrap()).unwrap();
        enc.finish().unwrap()
    }

    /// What a language of a table comes to: its stage, review, the keys that
    /// fell back to English, its call wording and its closing.
    fn view(l: &ExtLocale) -> Value {
        use crate::core_pack::export::ToWord as _;
        json!({
            "names": l.names, "status": l.status, "stage": l.stage.code(), "reviewed": l.reviewed(),
            "dropped": l.dropped, "downloaded": l.downloaded, "extra_version": l.extra_version,
            "zh": [l.zh_tw, l.zh_cn], "phrases": l.phrases.as_ref().map(|p| p.to_word()), "words": l.words.is_some(),
            "console": l.console, "desktop": l.desktop, "art": l.art,
            "ai_farewells": l.ai_farewells, "verified": l.verified,
        })
    }

    /// The built-in translations read back from the data pack are the shipped
    /// file read the way 2.4 read it, and merge with language packs into the
    /// same 63 languages: stage, review, English fallbacks, call wording and
    /// closing words, language by language.
    #[test]
    fn the_translations_of_the_data_pack_merge_with_language_packs_as_the_file_did() {
        let file = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("data/packs").join(FILE_NAME)).unwrap();
        let (old_loc, old_dropped) = parse_from(&file, Origin::Builtin, 0).unwrap_or_else(|i| panic!("{}", i[0]));
        let new_base = builtin_base().expect("the built-in translations read");
        assert_eq!(old_loc, new_base.loc);
        let shown = |d: &[Issue]| d.iter().map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(shown(&old_dropped), shown(&new_base.issues));
        let old_base = LocaleBase { version: old_loc.version, loc: old_loc, issues: old_dropped };
        // Half the languages get a language pack (a quarter of all of them
        // reviewed by a native speaker); the rest stay call-only.
        let dir = tmp();
        let extras = extras_dir(&dir);
        std::fs::create_dir_all(&extras).unwrap();
        let mut packed = 0;
        for (i, (e, l)) in builtin().langs().enumerate() {
            if i % 2 == 0 {
                let status = if i % 4 == 0 { REVIEWED } else { "ai_checked" };
                std::fs::write(extras.join(lang_file_name(e.code())), pack_of_lang(e, &l.names, status, 2026120301, i % 8 == 0)).unwrap();
                packed += 1;
            }
        }
        let read = load_extra_langs(&extras);
        let old = LocaleTable::of(&old_base, read.clone());
        let new = LocaleTable::of(new_base, read);
        assert_eq!(new.langs().count(), 63);
        assert_eq!(new.langs().filter(|(_, l)| l.downloaded).count(), packed);
        assert!(new.langs().any(|(_, l)| l.stage == Stage::Console) && new.langs().any(|(_, l)| l.stage == Stage::Call));
        assert!(new.langs().any(|(_, l)| l.reviewed()));
        assert_eq!(old.langs().count(), new.langs().count());
        for ((e, a), (f, b)) in old.langs().zip(new.langs()) {
            assert_eq!(e, f);
            assert_eq!(view(a), view(b), "{}", e.code());
            assert_eq!(a.words.is_some(), b.words.is_some(), "{}", e.code());
        }
        assert_eq!(old.version, new.version);
        assert_eq!(old.ai_farewells, new.ai_farewells);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Installing, removing and restoring change what the next call reads; a
    /// call going on keeps its own. A restore keeps the language packs.
    #[test]
    fn language_packs_change_the_next_call_only() {
        let it = ext("it");
        let extras = extras_root();
        std::fs::create_dir_all(&extras).unwrap();
        let names = builtin().get(it).unwrap().names.clone();
        let call = crate::call_snap::for_this_call();
        assert_eq!(call.locales.stage(it), Stage::Call);
        let staged = extra_incoming_path(&extras);
        std::fs::write(&staged, pack_of_lang(it, &names, "ai_checked", 2026120301, true)).unwrap();
        assert_eq!(install_extra_lang(&staged, it, Some(2026120301)).unwrap(), 2026120301);
        crate::call_snap::sync_scope(call.clone(), || assert_eq!(current().stage(it), Stage::Call, "the call keeps its wording"));
        assert_eq!(current().stage(it), Stage::Console, "the next call has the language pack");
        let installed = crate::call_snap::for_this_call();
        assert!(installed.generation > call.generation);

        crate::update_pack::restore(&installed_dir()).unwrap();
        assert_eq!(current().stage(it), Stage::Console, "a restore keeps the language packs");
        assert!(!builtin_in_use());

        assert!(remove_extra_lang(it).unwrap());
        crate::call_snap::sync_scope(installed, || assert_eq!(current().stage(it), Stage::Console, "the call keeps its wording"));
        assert_eq!(current().stage(it), Stage::Call);
        assert!(builtin_in_use());
        let _ = std::fs::remove_dir_all(crate::packs_store::data_dir());
    }

    // ---- chat replies and errand text ---------------------------------------------------------

    /// Invented English chat and errand lines: the built-in files hold none
    /// until the text moves in.
    const CHAT_EN_SAMPLE: [(&str, &str); 4] = [
        ("hint", "I didn't get that. Send /help for the commands."),
        ("usage", "Use: {1}"),
        ("cmd_mode", "Switch answering mode"),
        ("cmd_mode_args", "<phone> ai|normal"),
    ];
    const ERRAND_EN_SAMPLE: [(&str, &str); 2] = [("er_label_unconfirmed", "Confirmed {n} of {m}"), ("er_outcome_done", "Confirmed")];

    /// Bageo's English with the samples as its chat and errand text.
    fn english_with_samples() -> English {
        let src = |pairs: &[(&str, &str)]| EnSource {
            text: EnText { schema: 1, strings: pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..EnText::default() },
            meta: BTreeMap::new(),
        };
        let mut en = english().clone();
        en.files.insert(Kind::Chat, src(&CHAT_EN_SAMPLE));
        en.files.insert(Kind::Errand, src(&ERRAND_EN_SAMPLE));
        en
    }

    /// A language pack of code: made-up notifications (all but notify_skip)
    /// and the given fields laid on top (chat, errand, anything else).
    fn text_pack(code: &str, notify_skip: &[&str], fields: Value) -> Vec<u8> {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write as _;
        let names = serde_json::to_value(&builtin().get(ext(code)).unwrap().names).unwrap();
        let mut obj = json!({
            "format": bageo_packs::extras::EXTRAS_FORMAT, "code": code, "version": 2026122001,
            "built_at": "2026-12-20T08:00:00Z", "source_commit": "test",
            "names": names, "status": "ai_checked", "notify": testing::notify(&builtin().get(ext(code)).unwrap().names.native, notify_skip),
        });
        for (k, v) in fields.as_object().unwrap() {
            obj[k] = v.clone();
        }
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&serde_json::to_vec(&obj).unwrap()).unwrap();
        enc.finish().unwrap()
    }

    /// The built-in translations with the given packs laid over them, read
    /// against en, made the table in use.
    fn use_packs(en: &English, packs: &[(&str, Vec<u8>)]) -> Arc<LocaleTable> {
        let mut extras = BTreeMap::new();
        for (code, gz) in packs {
            let (lang, issues) = parse_lang_file(gz, code, en).unwrap_or_else(|i| panic!("{code}: {}", i[0]));
            extras.insert(ext(code), (lang, issues.len()));
        }
        let t = Arc::new(LocaleTable::of_in(en, builtin_base().unwrap(), extras));
        set_current(t.clone());
        t
    }

    fn strings(pairs: &[(&str, &str)]) -> Value {
        json!({ "strings": pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>() })
    }

    /// No bidirectional control characters (LRM, RLM, ALM, embeddings, isolates).
    fn no_direction_marks(s: &str) -> bool {
        !s.chars().any(|c| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
    }

    #[test]
    fn chat_words_core_files_hold_the_english_keys_with_their_placeholders() {
        for file in [TextFile::Chat, TextFile::Errand] {
            let en = &english().files[&file.kind()];
            assert_eq!(en.text.schema, 1, "{file:?}");
            assert_eq!(en.meta.keys().collect::<Vec<_>>(), en.text.keys().collect::<Vec<_>>(), "{file:?}: every key has its notes");
            for (l, text) in file.builtin_files() {
                let v: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{file:?} {l:?}: {e}"));
                assert_eq!(v["schema"], 1, "{file:?} {l:?}");
                let tr: LocFile = serde_json::from_value(v).unwrap();
                assert_eq!(tr.keys().collect::<BTreeSet<_>>(), en.text.keys().collect::<BTreeSet<_>>(), "{file:?} {l:?}: exactly the English keys");
                for (k, t) in &tr.strings {
                    let t = t.as_str().unwrap_or_else(|| panic!("{file:?} {l:?} {k}"));
                    assert_eq!(bageo_packs::locales::typed_words(t).0, bageo_packs::locales::typed_words(&en.text.strings[k]).0, "{file:?} {l:?} {k}");
                    assert!(no_direction_marks(t), "{file:?} {l:?} {k}");
                }
                let got = texts(file, *l);
                assert_eq!(got.keys().collect::<Vec<_>>(), en.text.keys().map(String::as_str).collect::<Vec<_>>(), "{file:?} {l:?}");
            }
        }
        // The notes of the build are the files' own.
        for (dir, slim) in [("chat", CHAT_META), ("errand", ERRAND_META)] {
            let raw = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("data/i18n/{dir}/_meta.json"))).unwrap();
            let full: BTreeMap<String, Meta> = serde_json::from_str(&raw).unwrap();
            let slim: BTreeMap<String, Meta> = serde_json::from_str(slim).unwrap();
            assert_eq!(full.keys().collect::<Vec<_>>(), slim.keys().collect::<Vec<_>>(), "{dir}");
        }
    }

    #[test]
    fn chat_words_extra_language_reads_its_pack_key_by_key() {
        let en = english_with_samples();
        let ar_chat = [("hint", "لم أفهم ذلك. أرسل /help لعرض الأوامر."), ("cmd_mode", "تبديل وضع الرد"), ("cmd_mode_args", "<الهاتف> ai|normal")];
        let he_chat = [("cmd_mode", "החלפת מצב מענה"), ("usage", "שימוש: {1}")];
        let hi_chat = [("hint", "समझ नहीं आया। आदेशों के लिए /help भेजें।"), ("cmd_mode", "उत्तर देने का तरीका बदलें")];
        let t = use_packs(
            &en,
            &[
                ("ar", text_pack("ar", &[], json!({ "chat": strings(&ar_chat), "errand": strings(&[("er_label_unconfirmed", "تم تأكيد {n} من {m}")]) }))),
                ("he", text_pack("he", &[], json!({ "chat": strings(&he_chat) }))),
                ("hi", text_pack("hi", &[], json!({ "chat": strings(&hi_chat) }))),
            ],
        );
        let chat = texts(TextFile::Chat, Lang::Ext(ext("hi")));
        assert_eq!((chat.get("hint"), chat.get("cmd_mode")), (Some(hi_chat[0].1), Some(hi_chat[1].1)));
        let (ar, he) = (Lang::Ext(ext("ar")), Lang::Ext(ext("he")));
        assert!(t.stage(ext("ar")) >= Stage::Notify && t.stage(ext("he")) >= Stage::Notify);
        let chat = texts(TextFile::Chat, ar);
        for (k, v) in ar_chat {
            assert_eq!(chat.get(k), Some(v), "{k}: translated, exactly as written");
            assert!(no_direction_marks(chat.get(k).unwrap()), "{k}");
        }
        // A key the pack leaves out reads English.
        assert_eq!(chat.get("usage"), Some("Use: {1}"));
        assert_eq!(chat.get("no_such_key"), None);
        let errand = texts(TextFile::Errand, ar);
        assert_eq!(errand.get("er_label_unconfirmed"), Some("تم تأكيد {n} من {m}"));
        assert_eq!(errand.get("er_outcome_done"), Some("Confirmed"));
        // Hebrew: its own lines, the rest English; no errand text in its pack.
        let chat = texts(TextFile::Chat, he);
        assert_eq!((chat.get("cmd_mode"), chat.get("usage"), chat.get("hint")), (Some("החלפת מצב מענה"), Some("שימוש: {1}"), Some(CHAT_EN_SAMPLE[0].1)));
        assert!(t.texts(TextFile::Errand, ext("he")).is_none());
        assert!(std::ptr::eq(&*texts(TextFile::Errand, he), &*texts(TextFile::Errand, Lang::En)), "reads English");
        testing::use_builtin();
    }

    #[test]
    fn chat_words_a_line_with_other_placeholders_commands_or_marks_reads_english_alone() {
        let en = english_with_samples();
        let bad = [
            ("usage", "الاستخدام: {2}"),
            ("hint", "لم أفهم ذلك. أرسل /مساعدة لعرض الأوامر."),
            ("cmd_mode_args", "<الهاتف> ذكاء|عادي"),
            ("cmd_mode", "\u{200F}تبديل وضع الرد"),
        ];
        let plain = use_packs(&en, &[("ar", text_pack("ar", &[], json!({})))]).get(ext("ar")).unwrap().dropped;
        let t = use_packs(&en, &[("ar", text_pack("ar", &[], json!({ "chat": strings(&bad), "errand": strings(&[("er_label_unconfirmed", "تم تأكيد {n}"), ("er_outcome_done", "تم التأكيد")]) })))]);
        let l = t.get(ext("ar")).unwrap();
        assert!(l.stage >= Stage::Notify, "the language stays");
        assert_eq!(l.dropped - plain, 5, "each broken line counted once");
        assert!(t.texts(TextFile::Chat, ext("ar")).is_none(), "nothing passed");
        let chat = texts(TextFile::Chat, Lang::Ext(ext("ar")));
        assert!(std::ptr::eq(&*chat, &*texts(TextFile::Chat, Lang::En)));
        let errand = texts(TextFile::Errand, Lang::Ext(ext("ar")));
        assert_eq!((errand.get("er_label_unconfirmed"), errand.get("er_outcome_done")), (Some("Confirmed {n} of {m}"), Some("تم التأكيد")));
        // The notifications are untouched by it.
        assert_eq!(crate::locale::words(Lang::Ext(ext("ar"))).n_incoming, builtin().get(ext("ar")).unwrap().names.native);
        testing::use_builtin();
    }

    #[test]
    fn errand_words_need_the_notify_stage_and_a_pack() {
        let en = english_with_samples();
        let it_fields = json!({ "chat": strings(&[("cmd_mode", "Cambia modalità")]), "errand": strings(&[("er_outcome_done", "Confermato")]) });
        let th_fields = json!({ "chat": strings(&[("cmd_mode", "เปลี่ยนโหมดการรับสาย")]), "errand": strings(&[("er_outcome_done", "ยืนยันแล้ว")]) });
        // Below the notify share: the language stays at Call and both read English.
        let notify_en: Value = serde_json::from_str(NOTIFY_EN).unwrap();
        let few: Vec<&str> = notify_en["strings"].as_object().unwrap().keys().take(20).map(String::as_str).collect();
        let t = use_packs(&en, &[("it", text_pack("it", &few, it_fields)), ("th", text_pack("th", &[], th_fields))]);
        assert_eq!(t.stage(ext("it")), Stage::Call);
        assert!(t.texts(TextFile::Errand, ext("it")).is_none() && t.texts(TextFile::Chat, ext("it")).is_none());
        assert!(std::ptr::eq(&*texts(TextFile::Errand, Lang::Ext(ext("it"))), &*texts(TextFile::Errand, Lang::En)));
        // At Notify: read.
        assert!(t.stage(ext("th")) >= Stage::Notify);
        assert_eq!(texts(TextFile::Errand, Lang::Ext(ext("th"))).get("er_outcome_done"), Some("ยืนยันแล้ว"));
        assert_eq!(texts(TextFile::Chat, Lang::Ext(ext("th"))).get("cmd_mode"), Some("เปลี่ยนโหมดการรับสาย"));
        // No pack at all (built-in translations only): English.
        set_current(Arc::new(LocaleTable::of_in(&en, builtin_base().unwrap(), BTreeMap::new())));
        for code in ["it", "th", "ar", "he", "hi", "my"] {
            assert!(current().stage(ext(code)) <= Stage::Call, "{code}");
            for file in [TextFile::Chat, TextFile::Errand] {
                assert!(std::ptr::eq(&*texts(file, Lang::Ext(ext(code))), &*texts(file, Lang::En)), "{code} {file:?}");
            }
        }
        testing::use_builtin();
    }

    #[test]
    fn errand_words_old_and_new_packs_read_side_by_side() {
        let en = english_with_samples();
        let old = text_pack("ar", &[], json!({}));
        let new = text_pack("ar", &[], json!({ "chat": strings(&[("cmd_mode", "تبديل وضع الرد")]), "errand": strings(&[("er_outcome_done", "تم التأكيد")]), "later": { "strings": { "x": "y" } } }));
        // An old pack (no chat, no errand) reaches the same stage with the same notifications as a new one.
        let t_old = use_packs(&en, &[("ar", old)]);
        let (old_stage, old_words) = (t_old.stage(ext("ar")), serde_json::to_value(&*crate::locale::words(Lang::Ext(ext("ar")))).unwrap());
        assert!(t_old.texts(TextFile::Errand, ext("ar")).is_none() && t_old.texts(TextFile::Chat, ext("ar")).is_none());
        let old_dropped = t_old.get(ext("ar")).unwrap().dropped;
        let t_new = use_packs(&en, &[("ar", new)]);
        assert_eq!(t_new.stage(ext("ar")), old_stage);
        assert_eq!(serde_json::to_value(&*crate::locale::words(Lang::Ext(ext("ar")))).unwrap(), old_words);
        assert_eq!(t_new.get(ext("ar")).unwrap().dropped, old_dropped, "an unknown field is no issue");
        assert_eq!(texts(TextFile::Errand, Lang::Ext(ext("ar"))).get("er_outcome_done"), Some("تم التأكيد"));
        // Installed the real way, against the English this build ships: the
        // old pack, then the new one (a newer version), both install; keys
        // this build has no English for are left out quietly.
        let dir = tmp();
        let extras = extras_dir(&dir);
        std::fs::create_dir_all(&extras).unwrap();
        for (version, fields) in [(2026122001u64, json!({})), (2026122002, json!({ "chat": strings(&[("cmd_mode", "تبديل وضع الرد")]), "later": {} }))] {
            use flate2::{write::GzEncoder, Compression};
            use std::io::Write as _;
            let mut v: Value = serde_json::from_slice(&bageo_packs::locales::unpack_locales(&text_pack("ar", &[], fields), MAX_EXTRA_LANG_BYTES).unwrap()).unwrap();
            v["version"] = json!(version);
            let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(&serde_json::to_vec(&v).unwrap()).unwrap();
            let staged = extra_incoming_path(&extras);
            std::fs::write(&staged, enc.finish().unwrap()).unwrap();
            let t = install_extra_lang_in(&dir, &staged, ext("ar"), Some(version), None).unwrap_or_else(|i| panic!("{version}: {}", i[0]));
            let l = t.get(ext("ar")).unwrap();
            assert!(l.stage >= Stage::Notify && l.downloaded && l.extra_version == version, "{version}");
            let known = version == 2026122002 && english().files[&Kind::Chat].text.strings.contains_key("cmd_mode");
            assert_eq!(t.texts(TextFile::Chat, ext("ar")).is_some(), known, "{version}");
        }
        testing::use_builtin();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

