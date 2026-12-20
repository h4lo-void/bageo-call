// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Puts a build id into the program (`BAGEO_BUILD`), so `/health` and the
//! console can tell which build is running when the version number is the same:
//! the short git commit (`-dirty` when the files differ from it); without git
//! (a Docker build, a source download) the `BAGEO_BUILD_ID` environment
//! variable; else `unknown`.
//!
//! Also builds the frozen data pack the program reads its word lists and
//! prompt texts and OpenCC dictionaries from (`bageo-core.vpk`, gzip-compressed
//! into `OUT_DIR`) out of `data/words/<module>.json`,
//! `data/prompts/<language>.json`, `data/opencc/*.txt` (and the region data
//! and call wording of `data/packs`, `bageo_packs::vpk::call_data`), the
//! scam database `data/packs/bageo-scams.json.gz`, and the errand checklist
//! tables `data/errands` (`bageo_packs::vpk::errands`), and
//! `OUT_DIR/words.rs`: one reader per list, named and typed like the constant
//! it replaces (`src/core_pack.rs`).

use std::path::Path;
use std::process::Command;

use serde_json::{Map, Value};

/// The longest id kept, so a stray value cannot grow the health answer.
const MAX_LEN: usize = 32;

const CONSOLE_META_REL: &str = "static/i18n/_meta.json";
const NOTIFY_META_REL: &str = "data/i18n/notify/_meta.json";
/// The folders the data pack is built from (nothing else is read for it).
const WORDS_REL: &str = "data/words";
const PROMPTS_REL: &str = "data/prompts";
const OPENCC_REL: &str = "data/opencc";
/// The scam database bundle (tables `scam_*`).
#[cfg(not(test))]
const SCAMS_REL: &str = "data/packs/bageo-scams.json.gz";

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let dir = Path::new(&dir);
    let id = resolve(git_build_id(dir), std::env::var("BAGEO_BUILD_ID").ok());
    println!("cargo:rustc-env=BAGEO_BUILD={id}");
    println!("cargo:rerun-if-env-changed=BAGEO_BUILD_ID");
    // Edits to the program's own files change the `-dirty` mark; a commit or a
    // staging change moves the git files.
    for p in ["build.rs", "Cargo.toml", "src", "static", "data", CONSOLE_META_REL, NOTIFY_META_REL] {
        println!("cargo:rerun-if-changed={p}");
    }
    for name in ["HEAD", "index"] {
        if let Some(path) = git(dir, &["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={}", dir.join(path).display());
        }
    }

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR must be set");
    let out_dir = Path::new(&out_dir);
    write_slim_meta(&dir.join(CONSOLE_META_REL), &out_dir.join("console_meta_slim.json"));
    write_slim_meta(&dir.join(NOTIFY_META_REL), &out_dir.join("notify_meta_slim.json"));
    // The chat replies' and errand text's notes, slimmed the same way (locales_store).
    for (rel, slim) in [("data/i18n/chat/_meta.json", "chat_meta_slim.json"), ("data/i18n/errand/_meta.json", "errand_meta_slim.json")] {
        println!("cargo:rerun-if-changed={rel}");
        write_slim_meta(&dir.join(rel), &out_dir.join(slim));
    }
    // (The agent's tests compile this file without the pack builder.)
    #[cfg(not(test))]
    core_pack(dir, out_dir);
}

fn write_slim_meta(src: &Path, dst: &Path) {
    let raw = std::fs::read_to_string(src)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", src.display()));
    let slim = slim_meta_json(&raw)
        .unwrap_or_else(|e| panic!("failed to slim {}: {e}", src.display()));
    write_if_changed(dst, slim.as_bytes());
}

fn write_if_changed(dst: &Path, bytes: &[u8]) {
    if std::fs::read(dst).ok().as_deref() != Some(bytes) {
        std::fs::write(dst, bytes).unwrap_or_else(|e| panic!("failed to write {}: {e}", dst.display()));
    }
}

/// `bageo-core.vpk.gz` and `words.rs` from `data/words` (only `<module>.json`
/// files directly in it are read) and `data/prompts` (only `<language>.json`
/// files directly in it), and the test pack `words_fixture.vpk.gz` with its
/// readers `words_fixture.rs` from [FIXTURE] (and the fixture itself,
/// `words_fixture.json`, for the exporter's test).
#[cfg(not(test))]
fn core_pack(dir: &Path, out_dir: &Path) {
    use bageo_packs::vpk;
    let words_dir = dir.join(WORDS_REL);
    println!("cargo:rerun-if-changed={WORDS_REL}");
    println!("cargo:rerun-if-changed={PROMPTS_REL}");
    println!("cargo:rerun-if-changed={OPENCC_REL}");
    let lists = vpk::load_words(&words_dir).unwrap_or_else(|e| panic!("{WORDS_REL}: {e}"));
    let decls: Vec<WordDecl<'_>> = lists.iter().map(|w| WordDecl { module: &w.module, name: &w.name, ty: &w.ty, value: &w.value }).collect();
    let code = words_rs(&decls, BUILTIN_WORD).unwrap_or_else(|e| panic!("{WORDS_REL}: {e}"));
    let prompts = vpk::load_prompts(&dir.join(PROMPTS_REL)).unwrap_or_else(|e| panic!("{PROMPTS_REL}: {e}"));
    let opencc = vpk::load_opencc(&dir.join(OPENCC_REL)).unwrap_or_else(|e| panic!("{OPENCC_REL}: {e}"));
    let mut input = vpk::core_input(&lists, &prompts, &opencc).unwrap_or_else(|e| panic!("{}: {e}", vpk::CORE_FILE));
    // The region data and the other languages' call wording (data/packs).
    vpk::call_data::add_tables(&mut input, &dir.join("data")).unwrap_or_else(|e| panic!("data: {e}"));

    // Errand checklist tables (data/errands). Not in the download pack.
    vpk::errands::add_tables(&mut input, &dir.join("data/errands")).unwrap_or_else(|e| panic!("data/errands: {e}"));

    println!("cargo:rerun-if-changed={SCAMS_REL}");
    let scams = vpk::scams::load(&dir.join(SCAMS_REL)).unwrap_or_else(|e| panic!("{SCAMS_REL}: {e}"));
    vpk::scams::add_tables(&mut input, &scams).unwrap_or_else(|e| panic!("{SCAMS_REL}: {e}"));
    let pack = vpk::build(&input).unwrap_or_else(|e| panic!("{}: {e}", vpk::CORE_FILE));
    write_if_changed(&out_dir.join(format!("{}.gz", vpk::CORE_FILE)), &vpk::gzip(&pack));
    write_if_changed(&out_dir.join("words.rs"), code.as_bytes());

    let fixture = vpk::parse_words_file("fixture", FIXTURE.as_bytes()).unwrap_or_else(|e| panic!("words fixture: {e}"));
    let decls: Vec<WordDecl<'_>> = fixture.iter().map(|w| WordDecl { module: &w.module, name: &w.name, ty: &w.ty, value: &w.value }).collect();
    let code = words_rs(&decls, FIXTURE_WORD).unwrap_or_else(|e| panic!("words fixture: {e}"));
    let pack = vpk::build_words(&fixture).unwrap_or_else(|e| panic!("words fixture: {e}"));
    write_if_changed(&out_dir.join("words_fixture.vpk.gz"), &vpk::gzip(&pack));
    write_if_changed(&out_dir.join("words_fixture.rs"), code.as_bytes());
    write_if_changed(&out_dir.join("words_fixture.json"), FIXTURE.as_bytes());
}

/// How a generated reader gets its list's value from the built-in pack.
const BUILTIN_WORD: &str = "crate::core_pack::read::word(K)";
/// ... and from the test pack.
const FIXTURE_WORD: &str = "crate::core_pack::tests::fixture_word(K)";

/// One list of every shape the readers support, for the agent's tests
/// (`core_pack::tests`): each must read back equal to its constant there.
const FIXTURE: &str = r#"{
  "ARRAY": {"type": "[&str; 3]", "value": [" a ", "", "b"]},
  "CHARS": {"type": "&[char]", "value": ["掰", "é", "ไ"]},
  "NESTED": {"type": "&[&[&str]]", "value": [["x", "x"], [], ["שלום"]]},
  "NUMBERS": {"type": "&[(i32, u8, f32, f64, bool)]", "value": [[-7, 255, 0.5, 1e-3, true], [0, 0, -2.25, 12, false]]},
  "PAIRS": {"type": "&[(&str, &[&str])]", "value": [["zh", ["掰掰", "拜拜"]], ["id", []]]},
  "TRIPLES": {"type": "&[(&str, &str, usize)]", "value": [["a", "b", 3]]},
  "TUPLE": {"type": "(&str, u16)", "value": ["one", 1]},
  "WORDS": {"type": "&[&str]", "value": ["sampai jumpa", " x", "x ", "x"]},
  "CUES": {"type": "&[bageo_agent::core_pack::tests::shapes::Cue]", "value": [
    {"langs": ["zh-TW", "zh-CN"], "note": null, "side": "caller", "weight": 3, "word": "掰掰"},
    {"langs": [], "note": "only after thanks", "side": "ai", "weight": 0, "word": " bye "}
  ]},
  "ONE_CUE": {"type": "&bageo_agent::core_pack::tests::shapes::Cue", "value":
    {"langs": ["he"], "note": null, "side": "caller", "weight": 1, "word": "להתראות"}
  },
  "SIDES": {"type": "&[(bageo_agent::core_pack::tests::shapes::Side, &str)]", "value": [["ai", "x"], ["caller", "y"]]},
  "MAYBE": {"type": "&[core::option::Option<&str>]", "value": ["a", null]},
  "LANGS": {"type": "&[(bageo_agent::locale::Lang, &[&str])]", "value": [["zh-TW", ["掰掰"]], ["it", ["ciao"]], ["fil", []]]}
}
"#;

/// One word list, as build.rs turns it into a reader.
struct WordDecl<'a> {
    module: &'a str,
    name: &'a str,
    ty: &'a str,
    value: &'a Value,
}

/// The Rust types a word list may have (what `std::any::type_name` writes
/// for the constants: `&[&str]`, `&[(&str, &[&str])]`, `[&str; 4]`,
/// `&[bageo_agent::closing::Cue]`, ...).
#[derive(Debug, Clone, PartialEq)]
enum Ty {
    Str,
    Char,
    Bool,
    Int(&'static str),
    Float(&'static str),
    Slice(Box<Ty>),
    Array(Box<Ty>, usize),
    Tuple(Vec<Ty>),
    Option(Box<Ty>),
    /// `&'static T` of a type of the agent.
    Ref(Box<Ty>),
    /// A struct or enum of the agent, by path (`crate::closing::Cue`): its
    /// module reads it (`impl crate::core_pack::FromWord`).
    Custom(String),
}

/// The crate's own name as `type_name` writes it, and how the code names it.
const CRATE_NAME: &str = "bageo_agent";

const INTS: [&str; 12] = ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize"];

fn parse_ty(s: &str) -> Result<Ty, String> {
    let mut p = TyParser { rest: s };
    let t = p.ty()?;
    if !p.rest.trim().is_empty() {
        return Err(format!("type {s:?}: unexpected {:?}", p.rest.trim()));
    }
    Ok(t)
}

struct TyParser<'a> {
    rest: &'a str,
}

impl TyParser<'_> {
    fn eat(&mut self, tok: &str) -> bool {
        match self.rest.trim_start().strip_prefix(tok) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, tok: &str) -> Result<(), String> {
        if self.eat(tok) {
            Ok(())
        } else {
            Err(format!("expected {tok:?} at {:?}", self.rest.trim_start()))
        }
    }

    fn word(&mut self) -> &str {
        let r = self.rest.trim_start();
        let n = r.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
        let (w, rest) = r.split_at(n);
        self.rest = rest;
        w
    }

    /// A path: `a::b::C`, or one word.
    fn path(&mut self) -> String {
        let mut p = self.word().to_string();
        while !p.is_empty() && self.rest.starts_with("::") {
            self.rest = &self.rest[2..];
            p.push_str("::");
            p.push_str(self.word());
        }
        p
    }

    fn ty(&mut self) -> Result<Ty, String> {
        if self.eat("&") {
            self.eat("'static");
            if self.eat("[") {
                let t = self.ty()?;
                self.expect("]")?;
                return Ok(Ty::Slice(Box::new(t)));
            }
            let p = self.path();
            if p == "str" {
                return Ok(Ty::Str);
            }
            return match custom(&p) {
                Ok(t) => Ok(Ty::Ref(Box::new(t))),
                Err(e) => Err(format!("unsupported type &{p}: {e}")),
            };
        }
        if self.eat("[") {
            let t = self.ty()?;
            self.expect(";")?;
            let n = self.word().parse::<usize>().map_err(|_| "array length is not a number".to_string())?;
            self.expect("]")?;
            return Ok(Ty::Array(Box::new(t), n));
        }
        if self.eat("(") {
            let mut items = Vec::new();
            while !self.eat(")") {
                items.push(self.ty()?);
                if !self.eat(",") {
                    self.expect(")")?;
                    break;
                }
            }
            if items.is_empty() {
                return Err("the empty tuple holds no words".into());
            }
            return Ok(Ty::Tuple(items));
        }
        let w = self.path();
        if let Some(i) = INTS.iter().find(|i| **i == w) {
            return Ok(Ty::Int(i));
        }
        match w.as_str() {
            "char" => Ok(Ty::Char),
            "bool" => Ok(Ty::Bool),
            "f32" => Ok(Ty::Float("f32")),
            "f64" => Ok(Ty::Float("f64")),
            "" => Err(format!("expected a type at {:?}", self.rest.trim_start())),
            "Option" | "core::option::Option" | "std::option::Option" => {
                self.expect("<")?;
                let t = self.ty()?;
                self.expect(">")?;
                Ok(Ty::Option(Box::new(t)))
            }
            p => custom(p),
        }
    }
}

/// A type of the agent by its path (`bageo_agent::m::T` as `type_name`
/// writes it, or `crate::m::T`), as the generated code names it.
fn custom(path: &str) -> Result<Ty, String> {
    let rest = path
        .strip_prefix(CRATE_NAME)
        .or_else(|| path.strip_prefix("crate"))
        .and_then(|r| r.strip_prefix("::"))
        .ok_or_else(|| format!("unsupported type {path} (a type of the agent is written with its path: crate::<module>::<Type>)"))?;
    let segs: Vec<&str> = rest.split("::").collect();
    let ok = segs.iter().all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        && segs.last().is_some_and(|s| s.as_bytes()[0].is_ascii_uppercase());
    if !ok {
        return Err(format!("unsupported type {path}"));
    }
    Ok(Ty::Custom(format!("crate::{rest}")))
}

fn rust_ty(t: &Ty) -> String {
    match t {
        Ty::Str => "&'static str".into(),
        Ty::Char => "char".into(),
        Ty::Bool => "bool".into(),
        Ty::Int(n) | Ty::Float(n) => (*n).into(),
        Ty::Slice(t) => format!("&'static [{}]", rust_ty(t)),
        Ty::Array(t, n) => format!("[{}; {n}]", rust_ty(t)),
        Ty::Tuple(ts) if ts.len() == 1 => format!("({},)", rust_ty(&ts[0])),
        Ty::Tuple(ts) => format!("({})", ts.iter().map(rust_ty).collect::<Vec<_>>().join(", ")),
        Ty::Option(t) => format!("Option<{}>", rust_ty(t)),
        Ty::Ref(t) => format!("&'static {}", rust_ty(t)),
        Ty::Custom(p) => p.clone(),
    }
}

/// The lowest and highest value of an integer type a word list can hold
/// (cretula keeps integers as i64).
fn int_range(n: &str) -> (i128, i128) {
    match n {
        "u8" => (0, u8::MAX.into()),
        "u16" => (0, u16::MAX.into()),
        "u32" => (0, u32::MAX.into()),
        "i8" => (i8::MIN.into(), i8::MAX.into()),
        "i16" => (i16::MIN.into(), i16::MAX.into()),
        "i32" => (i32::MIN.into(), i32::MAX.into()),
        "u64" | "u128" | "usize" => (0, i64::MAX.into()),
        _ => (i64::MIN.into(), i64::MAX.into()),
    }
}

/// `v` has the shape of `t`. `at` names the place for the message.
fn check_value(v: &Value, t: &Ty, at: &str) -> Result<(), String> {
    let bad = |what: &str| Err(format!("{at}: {what}"));
    match t {
        Ty::Str if v.is_string() => Ok(()),
        Ty::Str => bad("not text"),
        Ty::Char if v.as_str().is_some_and(|s| s.chars().count() == 1) => Ok(()),
        Ty::Char => bad("not one character"),
        Ty::Bool if v.is_boolean() => Ok(()),
        Ty::Bool => bad("not true or false"),
        Ty::Int(n) => {
            let (lo, hi) = int_range(n);
            match v.as_i64() {
                Some(i) if (lo..=hi).contains(&i128::from(i)) => Ok(()),
                _ => bad(&format!("not an {n}")),
            }
        }
        Ty::Float(_) if v.is_number() => Ok(()),
        Ty::Float(n) => bad(&format!("not an {n}")),
        Ty::Slice(t) => match v.as_array() {
            Some(items) => items.iter().enumerate().try_for_each(|(i, x)| check_value(x, t, &format!("{at}[{i}]"))),
            None => bad("not a list"),
        },
        Ty::Array(t, n) => match v.as_array() {
            Some(items) if items.len() == *n => items.iter().enumerate().try_for_each(|(i, x)| check_value(x, t, &format!("{at}[{i}]"))),
            _ => bad(&format!("not a list of {n}")),
        },
        Ty::Tuple(ts) => match v.as_array() {
            Some(items) if items.len() == ts.len() => items.iter().zip(ts).enumerate().try_for_each(|(i, (x, t))| check_value(x, t, &format!("{at}.{i}"))),
            _ => bad(&format!("not a list of {}", ts.len())),
        },
        Ty::Option(_) if v.is_null() => Ok(()),
        Ty::Option(t) | Ty::Ref(t) => check_value(v, t, at),
        // The type's own reader checks the rest when the tests read every list.
        Ty::Custom(_) if v.is_object() || v.is_array() || v.is_string() => Ok(()),
        Ty::Custom(p) => bad(&format!("not a {p} (an object, a list or a name)")),
    }
}

fn is_ident(s: &str, upper: bool) -> bool {
    let first_ok = |b: u8| if upper { b.is_ascii_uppercase() } else { b.is_ascii_lowercase() };
    s.bytes().next().is_some_and(first_ok)
        && s.bytes().all(|b| b.is_ascii_digit() || b == b'_' || if upper { b.is_ascii_uppercase() } else { b.is_ascii_lowercase() })
}

/// The readers of `decls`: a module per source module, a `LazyLock` per list
/// with the list's name and type, reading `word` (an expression of the key
/// `K`). Tests get `KEYS` and `read_all`.
fn words_rs(decls: &[WordDecl<'_>], word: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    let mut sorted: Vec<&WordDecl<'_>> = decls.iter().collect();
    sorted.sort_by(|a, b| (a.module, a.name).cmp(&(b.module, b.name)));
    let mut out = String::from("// Generated by build.rs from data/words/*.json. Do not edit.\n");
    let mut keys = Vec::new();
    let mut open: Option<&str> = None;
    for d in &sorted {
        if !is_ident(d.module, false) || !is_ident(d.name, true) {
            return Err(format!("{}/{}: not a module and constant name", d.module, d.name));
        }
        let key = format!("{}/{}", d.module, d.name);
        if keys.contains(&key) {
            return Err(format!("{key}: listed twice"));
        }
        let t = parse_ty(d.ty).map_err(|e| format!("{key}: {e}"))?;
        check_value(d.value, &t, &key)?;
        if open != Some(d.module) {
            if open.is_some() {
                out.push_str("}\n");
            }
            let _ = writeln!(out, "pub(crate) mod {} {{", d.module);
            open = Some(d.module);
        }
        let _ = writeln!(out, "    /// `{key}` of the data pack (data/words/{}.json).", d.module);
        let _ = writeln!(out, "    #[allow(clippy::type_complexity)]");
        let _ = writeln!(out, "    pub(crate) static {}: ::std::sync::LazyLock<{}> = ::std::sync::LazyLock::new(|| {{", d.name, rust_ty(&t));
        let _ = writeln!(out, "        const K: &str = \"{key}\";");
        let _ = writeln!(out, "        <{} as crate::core_pack::FromWord>::from_word({word}, K)", rust_ty(&t));
        let _ = writeln!(out, "    }});");
        keys.push(key);
    }
    if open.is_some() {
        out.push_str("}\n");
    }
    out.push_str("/// Every word list of the pack.\n#[cfg(test)]\npub(crate) const KEYS: &[&str] = &[");
    out.push_str(&keys.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", "));
    out.push_str("];\n/// Reads every word list once (one that does not read panics).\n#[cfg(test)]\npub(crate) fn read_all() {\n");
    for k in &keys {
        let _ = writeln!(out, "    ::std::sync::LazyLock::force(&{});", k.replace('/', "::"));
    }
    out.push_str("}\n");
    Ok(out)
}

/// Strip translator-only fields (`where`, `who`) from a `_meta.json` file,
/// keeping only runtime validation fields (`placeholders`, `max`, `same_ok`)
/// in compact JSON. Empty `placeholders`, null `max`, and `same_ok: false`
/// are omitted since `bageo_packs::locales::Meta` defaults them on read.
fn slim_meta_json(raw: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    let obj = root.as_object().ok_or_else(|| "meta root must be a JSON object".to_string())?;
    let mut out = Map::with_capacity(obj.len());
    for (key, entry) in obj {
        let entry_obj = entry
            .as_object()
            .ok_or_else(|| format!("entry '{key}' must be a JSON object"))?;
        let mut slim = Map::new();
        if let Some(ph) = entry_obj.get("placeholders") {
            let arr = ph
                .as_array()
                .ok_or_else(|| format!("entry '{key}' placeholders must be an array"))?;
            if !arr.is_empty() {
                slim.insert("placeholders".to_string(), Value::Array(arr.clone()));
            }
        }
        if let Some(max) = entry_obj.get("max").filter(|v| !v.is_null()) {
            slim.insert("max".to_string(), max.clone());
        }
        if entry_obj.get("same_ok").and_then(Value::as_bool) == Some(true) {
            slim.insert("same_ok".to_string(), Value::Bool(true));
        }
        out.insert(key.clone(), Value::Object(slim));
    }
    serde_json::to_string(&Value::Object(out)).map_err(|e| format!("failed to serialize slim meta: {e}"))
}

/// The id to use: git's when there is one, else the environment variable's.
fn resolve(from_git: Option<String>, from_env: Option<String>) -> String {
    from_git
        .or_else(|| from_env.as_deref().and_then(clean_env_id))
        .unwrap_or_else(|| "unknown".to_string())
}

/// A value given by hand or by a workflow: only letters, digits, `.`, `_` and
/// `-`; a full 40-character commit hash is shortened to 7 like git's own.
fn clean_env_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(raw[..7].to_ascii_lowercase());
    }
    let id: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(MAX_LEN)
        .collect();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// The short commit of the repository this program's source sits in, with
/// `-dirty` after it when tracked files have uncommitted changes. `None` when
/// git is missing, this is no checkout, or the checkout belongs to a folder
/// above (a source download unpacked inside some other repository).
fn git_build_id(dir: &Path) -> Option<String> {
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let here = dir.canonicalize().ok()?;
    if Path::new(&top).join("crates").join("agent").canonicalize().ok()? != here {
        return None;
    }
    let sha = git(dir, &["rev-parse", "--short=7", "HEAD"])?;
    if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let dirty = git(dir, &["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    Some(if dirty { format!("{sha}-dirty") } else { sha })
}

/// Run git in `dir`; its trimmed output when it succeeds.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(dir).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

// The agent's own tests compile this file too (see `main.rs`), so the rules
// above are tested with `cargo test -p agent`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_wins_over_the_variable() {
        assert_eq!(resolve(Some("a1b2c3d".into()), Some("from-env".into())), "a1b2c3d");
        assert_eq!(resolve(Some("a1b2c3d-dirty".into()), None), "a1b2c3d-dirty");
    }

    #[test]
    fn without_git_the_variable_is_used() {
        assert_eq!(resolve(None, Some("release-2026.11_a".into())), "release-2026.11_a");
        assert_eq!(resolve(None, Some("  a1b2c3d \n".into())), "a1b2c3d");
        // A workflow hands over the whole commit hash; it is shortened like git does.
        let full = "0123456789ABCDEF0123456789abcdef01234567";
        assert_eq!(resolve(None, Some(full.into())), "0123456");
    }

    #[test]
    fn the_variable_cannot_smuggle_odd_text_or_length() {
        assert_eq!(resolve(None, Some("v1 \"x\"/<b>".into())), "v1xb");
        assert_eq!(resolve(None, Some("a".repeat(100))).len(), MAX_LEN);
    }

    #[test]
    fn nothing_known_is_unknown() {
        assert_eq!(resolve(None, None), "unknown");
        assert_eq!(resolve(None, Some("".into())), "unknown");
        assert_eq!(resolve(None, Some("  /// ".into())), "unknown");
    }

    #[test]
    fn a_folder_outside_any_checkout_has_no_git_id() {
        let dir = std::env::temp_dir().join(format!("bageo-build-id-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(git_build_id(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_checkout_id_is_a_short_commit_with_an_optional_dirty_mark() {
        // Not a checkout (a source download): nothing to check.
        let Some(id) = git_build_id(Path::new(env!("CARGO_MANIFEST_DIR"))) else { return };
        let sha = id.strip_suffix("-dirty").unwrap_or(&id);
        assert_eq!(sha.len(), 7, "{id}");
        assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    }

    #[test]
    fn slim_meta_strips_translator_notes_and_keeps_validation_fields() {
        let sample = r#"{
            "a_plain": {"where": "long description here", "who": "the owner", "placeholders": []},
            "b_ph": {"where": "with ph", "who": "the caller", "placeholders": ["{number}", "{count}"]},
            "c_max": {"where": "button", "who": "the owner", "placeholders": [], "max": 18},
            "d_same": {"where": "code", "who": "the owner", "placeholders": ["{x}"], "same_ok": true}
        }"#;
        let slim = slim_meta_json(sample).unwrap();
        assert!(!slim.contains("long description here"));
        assert!(!slim.contains("the owner"));
        assert!(!slim.contains("the caller"));
        assert!(!slim.contains("\"where\""));
        assert!(!slim.contains("\"who\""));
        let parsed: Value = serde_json::from_str(&slim).unwrap();
        assert_eq!(parsed["a_plain"], serde_json::json!({}));
        assert_eq!(parsed["b_ph"], serde_json::json!({"placeholders": ["{number}", "{count}"]}));
        assert_eq!(parsed["c_max"], serde_json::json!({"max": 18}));
        assert_eq!(parsed["d_same"], serde_json::json!({"placeholders": ["{x}"], "same_ok": true}));
    }

    #[test]
    fn slim_meta_on_repo_files_preserves_all_keys_and_shrinks_dramatically() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        for rel in [CONSOLE_META_REL, NOTIFY_META_REL] {
            let raw = std::fs::read_to_string(dir.join(rel)).unwrap();
            let slim = slim_meta_json(&raw).unwrap();
            assert!(slim.len() * 4 < raw.len(), "{rel}: {} vs {}", slim.len(), raw.len());
            let full_val: Value = serde_json::from_str(&raw).unwrap();
            let slim_val: Value = serde_json::from_str(&slim).unwrap();
            let full_obj = full_val.as_object().unwrap();
            let slim_obj = slim_val.as_object().unwrap();
            assert_eq!(slim_obj.len(), full_obj.len(), "{rel}: key count");
            for (k, full_entry) in full_obj {
                let slim_entry = slim_obj.get(k).unwrap_or_else(|| panic!("{rel}: missing key {k}"));
                let full_ph = full_entry.get("placeholders").and_then(Value::as_array).cloned().unwrap_or_default();
                let slim_ph = slim_entry.get("placeholders").and_then(Value::as_array).cloned().unwrap_or_default();
                assert_eq!(slim_ph, full_ph, "{rel}: placeholders mismatch on {k}");
                assert_eq!(slim_entry.get("max"), full_entry.get("max"), "{rel}: max mismatch on {k}");
                let full_same = full_entry.get("same_ok").and_then(Value::as_bool).unwrap_or(false);
                let slim_same = slim_entry.get("same_ok").and_then(Value::as_bool).unwrap_or(false);
                assert_eq!(slim_same, full_same, "{rel}: same_ok mismatch on {k}");
                assert!(slim_entry.get("where").is_none() && slim_entry.get("who").is_none(), "{rel}: notes leaked on {k}");
            }
        }
    }

    #[test]
    fn slim_meta_rejects_invalid_inputs() {
        assert!(slim_meta_json("not json").is_err());
        assert!(slim_meta_json("[]").is_err());
        assert!(slim_meta_json(r#"{"k": 123}"#).is_err());
        assert!(slim_meta_json(r#"{"k": {"placeholders": "bad"}}"#).is_err());
    }

    /// `(module, name, type, value)` of each list in a words file.
    fn lists_of(module: &str, json: &str) -> Vec<(String, String, String, Value)> {
        let root: Value = serde_json::from_str(json).unwrap();
        root.as_object()
            .unwrap()
            .iter()
            .map(|(name, e)| (module.to_string(), name.clone(), e["type"].as_str().unwrap().to_string(), e["value"].clone()))
            .collect()
    }

    fn decls(lists: &[(String, String, String, Value)]) -> Vec<WordDecl<'_>> {
        lists.iter().map(|(m, n, t, v)| WordDecl { module: m, name: n, ty: t, value: v }).collect()
    }

    #[test]
    fn the_types_the_exporter_writes_are_read() {
        use Ty::*;
        let slice = |t: Ty| Slice(Box::new(t));
        assert_eq!(parse_ty(std::any::type_name::<&[&str]>()).unwrap(), slice(Str));
        assert_eq!(parse_ty(std::any::type_name::<&[(&str, &[&str])]>()).unwrap(), slice(Tuple(vec![Str, slice(Str)])));
        assert_eq!(parse_ty(std::any::type_name::<[&str; 4]>()).unwrap(), Array(Box::new(Str), 4));
        assert_eq!(parse_ty(std::any::type_name::<&[(char, u8, f32, bool)]>()).unwrap(), slice(Tuple(vec![Char, Int("u8"), Float("f32"), Bool])));
        assert_eq!(parse_ty("&'static [&'static str]").unwrap(), slice(Str));
        assert_eq!(parse_ty("(&str,)").unwrap(), Tuple(vec![Str]));
        for bad in ["&[Cue]", "Vec<&str>", "()", "&[&str", "&[&str]]", "[&str; n]", "&String", ""] {
            assert!(parse_ty(bad).is_err(), "{bad}");
        }
        assert_eq!(rust_ty(&parse_ty("&[(&str, &[&str])]").unwrap()), "&'static [(&'static str, &'static [&'static str])]");
        assert_eq!(rust_ty(&parse_ty("(&str,)").unwrap()), "(&'static str,)");
        assert_eq!(rust_ty(&parse_ty("[u8; 2]").unwrap()), "[u8; 2]");
    }

    #[test]
    fn types_of_the_agent_are_read_by_their_path() {
        use Ty::*;
        let custom = |p: &str| Custom(p.to_string());
        assert_eq!(parse_ty("&[bageo_agent::closing::Cue]").unwrap(), Slice(Box::new(custom("crate::closing::Cue"))));
        assert_eq!(parse_ty("&[crate::closing::Cue]").unwrap(), Slice(Box::new(custom("crate::closing::Cue"))));
        assert_eq!(parse_ty("&bageo_agent::urgency::Cues").unwrap(), Ref(Box::new(custom("crate::urgency::Cues"))));
        assert_eq!(
            parse_ty("&[(bageo_agent::locale::Lang, &[&str])]").unwrap(),
            Slice(Box::new(Tuple(vec![custom("crate::locale::Lang"), Slice(Box::new(Str))])))
        );
        assert_eq!(parse_ty("&[core::option::Option<&str>]").unwrap(), Slice(Box::new(Option(Box::new(Str)))));
        assert_eq!(rust_ty(&parse_ty("&[(bageo_agent::locale::Lang, Option<u8>)]").unwrap()), "&'static [(crate::locale::Lang, Option<u8>)]");
        assert_eq!(rust_ty(&parse_ty("&bageo_agent::urgency::Cues").unwrap()), "&'static crate::urgency::Cues");
        for bad in ["&[Cue]", "&[other::m::Cue]", "&[crate::m::cue]", "&[crate::]", "Option<&str", "&[crate::m::Cue<u8>]"] {
            assert!(parse_ty(bad).is_err(), "{bad}");
        }
        let check = |ty: &str, v: Value| check_value(&v, &parse_ty(ty).unwrap(), "m/A");
        assert!(check("&[crate::m::Cue]", serde_json::json!([{"word": "x"}, ["a", 1], "Caller"])).is_ok());
        assert!(check("&[crate::m::Cue]", serde_json::json!([3])).unwrap_err().contains("m/A[0]"));
        assert!(check("&[Option<u8>]", serde_json::json!([null, 3])).is_ok());
        assert!(check("&[Option<u8>]", serde_json::json!(["x"])).is_err());
    }

    #[test]
    fn a_value_of_the_wrong_shape_stops_the_build() {
        let check = |ty: &str, v: Value| check_value(&v, &parse_ty(ty).unwrap(), "m/A");
        assert!(check("&[&str]", serde_json::json!(["a", "b"])).is_ok());
        assert!(check("&[&str]", serde_json::json!(["a", 1])).unwrap_err().contains("m/A[1]"));
        assert!(check("&[&str]", serde_json::json!("a")).is_err());
        assert!(check("[&str; 2]", serde_json::json!(["a"])).is_err());
        assert!(check("&[(&str, u8)]", serde_json::json!([["a", 300]])).unwrap_err().contains("m/A[0].1"));
        assert!(check("&[(&str, u8)]", serde_json::json!([["a", 3, 4]])).is_err());
        assert!(check("&[char]", serde_json::json!(["ab"])).is_err());
        assert!(check("&[u64]", serde_json::json!([u64::MAX])).is_err());
        assert!(check("&[f32]", serde_json::json!([1, 2.5])).is_ok());
    }

    #[test]
    fn readers_are_named_and_typed_like_the_constants() {
        let lists = lists_of("fixture", FIXTURE);
        let code = words_rs(&decls(&lists), FIXTURE_WORD).unwrap();
        assert!(code.contains("pub(crate) mod fixture {"), "{code}");
        assert!(code.contains(
            "pub(crate) static PAIRS: ::std::sync::LazyLock<&'static [(&'static str, &'static [&'static str])]> = ::std::sync::LazyLock::new(|| {"
        ));
        assert!(code.contains("const K: &str = \"fixture/PAIRS\";"));
        assert!(code.contains("pub(crate) static ARRAY: ::std::sync::LazyLock<[&'static str; 3]>"));
        assert!(code.contains("::std::sync::LazyLock::force(&fixture::WORDS);"));
        assert!(code.contains(
            "<&'static [crate::core_pack::tests::shapes::Cue] as crate::core_pack::FromWord>::from_word(crate::core_pack::tests::fixture_word(K), K)"
        ));
        // The same lists in another order make the same code.
        let mut rev = lists.clone();
        rev.reverse();
        assert_eq!(words_rs(&decls(&rev), FIXTURE_WORD).unwrap(), code);
        let mut twice = lists.clone();
        twice.push(lists[0].clone());
        assert!(words_rs(&decls(&twice), FIXTURE_WORD).unwrap_err().contains("twice"));
        let mut bad = lists_of("Fixture", r#"{"A": {"type": "&[&str]", "value": []}}"#);
        assert!(words_rs(&decls(&bad), FIXTURE_WORD).is_err());
        bad[0].0 = "fixture".into();
        bad[0].2 = "&[Cue]".into();
        assert!(words_rs(&decls(&bad), FIXTURE_WORD).unwrap_err().contains("fixture/A"));
    }

    #[test]
    fn every_words_file_of_the_agent_makes_readers() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(WORDS_REL);
        let mut lists = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let Some(module) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else { continue };
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!text.starts_with('\u{feff}') && !text.contains('\r'), "{module}: UTF-8 without BOM, LF");
            lists.extend(lists_of(module, &text));
        }
        assert!(!lists.is_empty());
        let code = words_rs(&decls(&lists), BUILTIN_WORD).unwrap();
        assert!(code.contains("crate::core_pack::read::word(K)"));
    }

    #[test]
    fn every_prompt_file_of_the_agent_reads() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(PROMPTS_REL);
        let mut langs = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let Some(lang) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else { continue };
            let text = std::fs::read_to_string(&path).unwrap();
            let file = bageo_packs::prompts::parse_book_file(lang, &text).unwrap_or_else(|e| panic!("{lang}: {e}"));
            assert!(!file.texts.is_empty(), "{lang}");
            langs.push(lang.to_string());
        }
        langs.sort();
        assert_eq!(langs, ["de", "en", "es", "fr", "ja", "ko", "pt", "zh-TW"]);
    }
}
