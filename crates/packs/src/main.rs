// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! packs check <source folder>
//! packs build <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-pack.json>
//!             [--index <bageo-pack-index.json>] [--min-bageo <x.y.z>] [--builtin]
//!             (--builtin: the bundle bageo-call ships in the app: only the selected built-in multilang pairs)
//! packs build-locales <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-locales.json.gz>
//!             [--index <bageo-pack-index.json>] [--built-at <time>] [--min-bageo <x.y.z>] [--check]
//!             [--call-only]
//! packs build-extras <source folder> --version <YYYYMMDDNN> --commit <text> --out <folder>
//!             [--built-at <time>] [--min-bageo <x.y.z>]
//! packs build-art <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-art.json.gz>
//!             [--built-at <time>]
//! packs build-prompts <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-prompts.json.gz>
//!             [--index <bageo-pack-index.json>] [--built-at <time>] [--min-bageo <x.y.z>]
//! packs build-vpk --words <crates/agent/data/words> --prompts <crates/agent/data/prompts> [--opencc <crates/agent/data/opencc>]
//!             --data <crates/agent/data> [--scams <crates/agent/data/packs/bageo-scams.json.gz>] --out <bageo-core.vpk[.gz]>
//!             (needs the vpk feature: the same build as the agent's built-in pack; of --data only
//!             packs/bageo-pack.json.gz and packs/bageo-locales.json.gz are read)
//! packs build-update-vpk --data <folder> --scams <bageo-scams.json.gz> --prompts <bageo-prompts.json.gz>
//!             --out <bageo-update.vpk> [--index <bageo-pack-index.json>] [--min-bageo <x.y.z>]
//!             (needs the vpk feature: the data pack download, same build; no word lists or OpenCC)
//! packs sync-source --bageo-call <checkout> --out <packs folder> [--commit <text>]
//! packs export-app --packs <packs folder> --android <res folder> --desktop <i18n.ext.json> [--commit <text>] [--check]
//! packs new-signing-key --out <signing key file>
//!             (on Windows the file is not limited to you: save it where only you can read it,
//!             and delete it once the GitHub secret is set)
//! packs sign-index <index file> --seq <YYYYMMDDNN> [--valid-days <days>] [--prev-seq <previous release>] [--out <index file>.sig]
//!             (signing key in BAGEO_PACKS_SIGNING_KEY; writes the .sig and the stamped .sig2 next to it)
//! packs sign-keys <bageo-keys.json> --key-file <backup key file> [--out <bageo-keys.json>.sig]
//!             (adds this backup key's signature to the key list's .sig; run once with each of the two keys)
//! packs sign-file <file> --version <x.y.z> --key-env <variable> [--valid-days <days>] [--out <file>.sig2]
//!             (a file of Bageo's own release, e.g. SHA256SUMS.txt: its stamped .sig2, signed with the
//!             program key in the environment variable named; release number from --version; valid
//!             366 days unless told otherwise)

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use bageo_packs::export::{apply_android_export, apply_app_export, export_app};
use bageo_packs::extras::EXTRAS_INDEX_FILE;
use bageo_packs::signing::{self, SIGNING_KEY_ENV, SIG_SUFFIX};
use bageo_packs::sync::{keep_same_ok, sync_source};
use bageo_packs::util::{now_rfc3339, valid_rfc3339_utc};
use bageo_packs::{
    build, build_art_bundle, build_builtin_at, build_extras, build_locales_at, build_locales_call_at, build_prompts_at, build_scams_at, check_art_sources,
    check_index, check_locales, check_locales_ref, check_prompts_ref, check_scams_ref, check_sources, load_art, load_locales,
    load_prompt_changes, load_region_countries, load_region_langs, load_sources,
    pack_bundle, pack_locales, pack_prompts, pack_scams, parse_bundle_bytes, parse_index, parse_locales, parse_prompts, parse_scams,
    region_art_only, sanitize_locales, scam_counts, sha256_hex, sound_core_vpk, sound_locales, sound_prompts, sound_scams, unpack_locales, Index, Issue, LocalesRef,
    FORMAT, LOCALES_FORMAT, MAX_LOCALES_BYTES, PROMPTS_FORMAT, SCAMS_FORMAT,
};

const USAGE: &str = "usage:
  packs check <source folder>
  packs build <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-pack.json[.gz]> [--index <bageo-pack-index.json>] [--min-bageo <x.y.z>] [--builtin]
  packs build-locales <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-locales.json.gz> [--index <bageo-pack-index.json>] [--built-at <YYYY-MM-DDTHH:MM:SSZ>] [--min-bageo <x.y.z>] [--check] [--call-only]
  packs build-scams <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-scams.json.gz> [--index <bageo-pack-index.json>] [--built-at <YYYY-MM-DDTHH:MM:SSZ>] [--min-bageo <x.y.z>]
  packs build-extras <source folder> --version <YYYYMMDDNN> --commit <text> --out <folder> [--built-at <YYYY-MM-DDTHH:MM:SSZ>] [--min-bageo <x.y.z>]
  packs build-art <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-art.json.gz> [--built-at <YYYY-MM-DDTHH:MM:SSZ>]
  packs build-prompts <source folder> --version <YYYYMMDDNN> --commit <text> --out <bageo-prompts.json.gz> [--index <bageo-pack-index.json>] [--built-at <YYYY-MM-DDTHH:MM:SSZ>] [--min-bageo <x.y.z>]
  packs build-vpk --words <crates/agent/data/words> --prompts <crates/agent/data/prompts> [--opencc <crates/agent/data/opencc>] --data <crates/agent/data> [--scams <crates/agent/data/packs/bageo-scams.json.gz>] --out <bageo-core.vpk[.gz]>   (built with --features vpk)
  packs build-update-vpk --data <folder with packs/bageo-pack.json.gz, packs/bageo-locales.json.gz> --scams <bageo-scams.json.gz> --prompts <bageo-prompts.json.gz> --out <bageo-update.vpk> [--index <bageo-pack-index.json>] [--min-bageo <x.y.z>]   (built with --features vpk)
  packs sync-source --bageo-call <checkout> --out <packs folder> [--commit <text>]
  packs export-app --packs <packs folder> --android <res folder> --desktop <i18n.ext.json> [--commit <text>] [--check]
  packs new-signing-key --out <signing key file>
      (on Windows the file is not limited to you: save it where only you can read it, and delete it once the GitHub secret is set)
  packs sign-index <index file> --seq <YYYYMMDDNN> [--valid-days <days>] [--prev-seq <previous release>] [--out <index file>.sig]
      (signing key in BAGEO_PACKS_SIGNING_KEY; writes the .sig and the stamped .sig2 next to it)
  packs sign-keys <bageo-keys.json> --key-file <backup key file> [--out <bageo-keys.json>.sig]
      (adds this backup key's signature; run once with each of the two keys)
  packs sign-file <file> --version <x.y.z> --key-env <variable> [--valid-days <days>] [--out <file>.sig2]
      (Bageo's own release file, e.g. SHA256SUMS.txt; the program key in the variable named)";

/// Plain `x.y.z` from `CARGO_PKG_VERSION` (stripping `-beta`, `-rc.1`, `+build`).
fn default_min_bageo() -> String {
    env!("CARGO_PKG_VERSION")
        .split(['-', '+'])
        .next()
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_string()
}

fn report(issues: &[Issue]) {
    for i in issues {
        println!("{i}");
    }
    println!("{} issue(s)", issues.len());
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => cmd_check(&args[1..]),
        Some("build") => cmd_build(&args[1..]),
        Some("build-locales") => cmd_build_locales(&args[1..]),
        Some("build-scams") => cmd_build_scams(&args[1..]),
        Some("build-extras") => cmd_build_extras(&args[1..]),
        Some("build-art") => cmd_build_art(&args[1..]),
        Some("build-prompts") => cmd_build_prompts(&args[1..]),
        Some("build-vpk") => cmd_build_vpk(&args[1..]),
        Some("build-update-vpk") => cmd_build_update_vpk(&args[1..]),
        Some("sync-source") => cmd_sync_source(&args[1..]),
        Some("export-app") => cmd_export_app(&args[1..]),
        Some("new-signing-key") => cmd_new_signing_key(&args[1..]),
        Some("sign-index") => cmd_sign_index(&args[1..]),
        Some("sign-keys") => cmd_sign_keys(&args[1..]),
        Some("sign-file") => cmd_sign_file(&args[1..]),
        _ => usage(),
    }
}

#[derive(Default)]
struct Args {
    pos: Vec<String>,
    opts: BTreeMap<String, String>,
    flags: BTreeSet<String>,
}

fn parse_args(args: &[String], opts: &[&str], flags: &[&str]) -> Option<Args> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if opts.contains(&x.as_str()) {
            let v = it.next()?;
            if a.opts.insert(x.clone(), v.clone()).is_some() {
                return None;
            }
        } else if flags.contains(&x.as_str()) {
            a.flags.insert(x.clone());
        } else if x.starts_with("--") {
            return None;
        } else {
            a.pos.push(x.clone());
        }
    }
    Some(a)
}

/// A commit as written into files and XML comments.
fn valid_commit_arg(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.contains("--") && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn cmd_check(args: &[String]) -> ExitCode {
    let [dir] = args else { return usage() };
    let sources = match load_sources(Path::new(dir)) {
        Ok(s) => s,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let mut issues = check_sources(&sources);
    let locales = match load_locales(Path::new(dir)) {
        Ok(l) => l,
        Err(more) => {
            issues.extend(more);
            report(&issues);
            return ExitCode::from(1);
        }
    };
    if !locales.is_empty() {
        issues.extend(check_locales(&locales, None));
    }
    let (drawings, art_issues) = check_art_sources(Path::new(dir), &locales);
    issues.extend(art_issues);
    issues.extend(signing::check_key_files(Path::new(dir)));
    let mut scams_info = None;
    if Path::new(dir).join("scams/base.json").is_file() {
        match build_scams_at(Path::new(dir), bageo_packs::util::today_version(), "0000000000000000000000000000000000000000", &now_rfc3339()) {
            Ok(sb) => scams_info = Some(scam_counts(&sb)),
            Err(more) => issues.extend(more),
        }
    }
    let mut prompts_info = None;
    match load_prompt_changes(Path::new(dir)) {
        Ok(Some(changes)) => prompts_info = Some((changes.values().map(BTreeMap::len).sum::<usize>(), changes.len())),
        Ok(None) => {}
        Err(more) => issues.extend(more),
    }
    if issues.is_empty() {
        println!("ok: {} region(s), {} language layer(s)", sources.regions.len(), sources.layers.len());
        if !sources.multilang.is_empty() || !sources.bubbles.is_empty() || !sources.place_habits.is_empty() {
            println!(
                "ok: {} multilang override(s), {} bubble region(s), {} place-habit region(s)",
                sources.multilang.len(),
                sources.bubbles.len(),
                sources.place_habits.len()
            );
        }
        if !locales.is_empty() {
            println!("ok: {} translated language(s)", locales.langs.len());
        }
        if drawings > 0 {
            println!("ok: {drawings} drawing(s) of regions and countries");
        }
        if let Some((typ, kw, cc)) = scams_info {
            println!("ok: {typ} scam typologies, {kw} keyword group(s), {cc} country scam file(s)");
        }
        if let Some((texts, langs)) = prompts_info {
            println!("ok: {texts} changed prompt text(s) in {langs} language(s)");
        }
        ExitCode::SUCCESS
    } else {
        report(&issues);
        ExitCode::from(1)
    }
}

fn cmd_build(args: &[String]) -> ExitCode {
    let mut dir = None;
    let (mut version, mut commit, mut out, mut index) = (None, None, None, None);
    let mut min_bageo = default_min_bageo();
    let mut builtin = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--version" => &mut version,
            "--commit" => &mut commit,
            "--out" => &mut out,
            "--index" => &mut index,
            "--builtin" => {
                builtin = true;
                continue;
            }
            "--min-bageo" => {
                let Some(v) = it.next() else { return usage() };
                min_bageo = v.clone();
                continue;
            }
            s if s.starts_with("--") => return usage(),
            _ => {
                if dir.replace(a.clone()).is_some() {
                    return usage();
                }
                continue;
            }
        };
        let Some(v) = it.next() else { return usage() };
        *slot = Some(v.clone());
    }
    let (Some(dir), Some(version), Some(commit), Some(out)) = (dir, version, commit, out) else { return usage() };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    if builtin && index.is_some() {
        return fail("--builtin makes the app's own bundle; it cannot write the download index (--index)");
    }

    let sources = match load_sources(Path::new(&dir)) {
        Ok(s) => s,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let built = if builtin {
        build_builtin_at(&sources, version, &commit, &now_rfc3339())
    } else {
        build(&sources, version, &commit)
    };
    let bundle = match built {
        Ok(b) => b,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let json = match serde_json::to_string(&bundle) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("cannot write the bundle: {e}");
            return ExitCode::from(1);
        }
    };
    let out_bytes = if out.ends_with(".gz") {
        match pack_bundle(&bundle) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("cannot pack the bundle: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        json.as_bytes().to_vec()
    };
    // What was built has to read back through the same door Bageo uses.
    if let Err(issues) = parse_bundle_bytes(&out_bytes) {
        report(&issues);
        return ExitCode::from(1);
    }
    if let Err(e) = fs::write(&out, &out_bytes) {
        eprintln!("cannot write {out}: {e}");
        return ExitCode::from(1);
    }
    let sha256 = sha256_hex(&out_bytes);
    println!(
        "built {out}: {} region(s), version {version}, {} bytes, sha256 {}",
        bundle.regions.len(),
        out_bytes.len(),
        &sha256[..8]
    );

    if let Some(path) = index {
        let file = Path::new(&out).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let prev = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Index>(&t).ok());
        let locales = prev.as_ref().and_then(|ix| {
            let (kept, note) = sound_locales(ix);
            if let Some(n) = note {
                println!("note: {n}");
            }
            kept
        });
        let scams = prev.as_ref().and_then(|ix| {
            let (kept, note) = sound_scams(ix);
            if let Some(n) = note {
                println!("note: {n}");
            }
            kept
        });
        let prompts = prev.as_ref().and_then(|ix| {
            let (kept, note) = sound_prompts(ix);
            if let Some(n) = note {
                println!("note: {n}");
            }
            kept
        });
        let core_vpk = prev.as_ref().and_then(|ix| {
            let (kept, note) = sound_core_vpk(ix);
            if let Some(n) = note {
                println!("note: {n}");
            }
            kept
        });
        let ix = Index { format: FORMAT, version, file, bytes: out_bytes.len() as u64, sha256, min_bageo, locales, scams, prompts, core_vpk };
        let issues = check_index(&ix);
        if !issues.is_empty() {
            report(&issues);
            return ExitCode::from(1);
        }
        let body = match serde_json::to_string(&ix) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot write the index: {e}");
                return ExitCode::from(1);
            }
        };
        if let Err(e) = fs::write(&path, body.as_bytes()) {
            eprintln!("cannot write {path}: {e}");
            return ExitCode::from(1);
        }
        println!("wrote {path}");
    }
    ExitCode::SUCCESS
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(1)
}

fn cmd_build_locales(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--version", "--commit", "--out", "--index", "--built-at", "--min-bageo"], &["--check", "--call-only"]) else {
        return usage();
    };
    let ([dir], Some(version), Some(commit), Some(out)) =
        (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--commit"), a.opts.get("--out"))
    else {
        return usage();
    };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    let built_at = a.opts.get("--built-at").cloned().unwrap_or_else(now_rfc3339);
    if !valid_rfc3339_utc(&built_at) {
        return usage();
    }
    let min_bageo = a.opts.get("--min-bageo").cloned().unwrap_or_else(default_min_bageo);

    let sources = match load_locales(Path::new(dir)) {
        Ok(s) => s,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let call_only = a.flags.contains("--call-only");
    let built = if call_only {
        build_locales_call_at(&sources, version, commit, &built_at, None)
    } else {
        build_locales_at(&sources, version, commit, &built_at, None)
    };
    let built = match built {
        Ok(b) => b,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let gz = match pack_locales(&built) {
        Ok(g) => g,
        Err(e) => return fail(format!("cannot pack the translations: {e}")),
    };
    // What was built has to read back through Bageo's door without losing a key.
    match parse_locales(&gz) {
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
        Ok(mut back) => {
            let issues = sanitize_locales(&mut back, &sources.english, None);
            if !issues.is_empty() || back != built {
                report(&issues);
                return fail("the built file does not read back the same");
            }
        }
    }

    if a.flags.contains("--check") {
        let existing = match fs::read(out) {
            Ok(b) => b,
            Err(e) => return fail(format!("cannot read {out}: {e}")),
        };
        // Byte for byte: the same sources and time always pack the same way,
        // and anything appended to the file would otherwise go unseen.
        if existing != gz {
            if let Err(issues) = unpack_locales(&existing, MAX_LOCALES_BYTES) {
                report(&issues);
            }
            return fail(format!("{out} differs from a fresh build of {dir}"));
        }
        if let Some(path) = a.opts.get("--index") {
            let ix = fs::read_to_string(path).ok().and_then(|t| parse_index(&t).ok());
            let ok = ix.and_then(|ix| ix.locales).is_some_and(|l| {
                l.sha256 == sha256_hex(&existing) && l.bytes == existing.len() as u64 && l.version == version
            });
            if !ok {
                return fail(format!("{path} does not list {out} as it is"));
            }
        }
        println!("ok: {out} matches a fresh build ({} language(s))", built.langs.len());
        return ExitCode::SUCCESS;
    }

    let sha256 = sha256_hex(&gz);
    // Everything is checked, the index entry included, before any file is written.
    let index = match a.opts.get("--index") {
        None => None,
        Some(path) => {
            let file = Path::new(out).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let r = LocalesRef { file, bytes: gz.len() as u64, sha256: sha256.clone(), format: LOCALES_FORMAT, version, min_bageo };
            let issues = check_locales_ref(&r);
            if !issues.is_empty() {
                report(&issues);
                return ExitCode::from(1);
            }
            match locales_index_body(path, &r) {
                Ok(body) => Some((path, body)),
                Err(e) => return fail(e),
            }
        }
    };
    if let Err(e) = fs::write(out, &gz) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!("built {out}: {} language(s), version {version}, {} bytes, sha256 {}", built.langs.len(), gz.len(), &sha256[..8]);
    if let Some((path, body)) = index {
        if let Err(e) = fs::write(path, body.as_bytes()) {
            return fail(format!("cannot write {path}: {e}"));
        }
        println!("wrote {path}");
    }
    ExitCode::SUCCESS
}

/// build-extras: the language files, the art files and their index, written into one folder.
fn cmd_build_extras(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--version", "--commit", "--out", "--built-at", "--min-bageo"], &[]) else { return usage() };
    let ([dir], Some(version), Some(commit), Some(out)) = (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--commit"), a.opts.get("--out"))
    else {
        return usage();
    };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    let built_at = a.opts.get("--built-at").cloned().unwrap_or_else(now_rfc3339);
    if !valid_rfc3339_utc(&built_at) || !valid_commit_arg(commit) {
        return usage();
    }
    let min_bageo = a.opts.get("--min-bageo").cloned().unwrap_or_else(default_min_bageo);

    let sources = match load_locales(Path::new(dir)) {
        Ok(s) => s,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let art = match load_art(Path::new(dir)) {
        Ok(a) => a,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let (region_langs, issues) = load_region_langs(Path::new(dir));
    if !issues.is_empty() {
        report(&issues);
        return ExitCode::from(1);
    }
    // A country's own drawing is built into Bageo only (build-art), never into these files.
    let art = region_art_only(&art, &region_langs, &load_region_countries(Path::new(dir)));
    // Everything is built and checked in memory before any file is written.
    let built = match build_extras(&sources, &art, &region_langs, version, commit, &built_at, &min_bageo) {
        Ok(b) => b,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    if let Err(e) = fs::create_dir_all(out) {
        return fail(format!("cannot create {out}: {e}"));
    }
    for (name, body) in &built.files {
        if let Err(e) = fs::write(Path::new(out).join(name), body) {
            return fail(format!("cannot write {name}: {e}"));
        }
        println!("wrote {name}: {} bytes, sha256 {}", body.len(), &sha256_hex(body)[..8]);
    }
    if let Err(e) = fs::write(Path::new(out).join(EXTRAS_INDEX_FILE), built.index_json.as_bytes()) {
        return fail(format!("cannot write {EXTRAS_INDEX_FILE}: {e}"));
    }
    println!("wrote {EXTRAS_INDEX_FILE}: {} bytes", built.index_json.len());
    println!("built {} language file(s) and {} art file(s), version {version}", built.index.langs.len(), built.index.art.len());
    ExitCode::SUCCESS
}

/// build-art: the drawings of every region and country in art/, built into Bageo, one file.
fn cmd_build_art(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--version", "--commit", "--out", "--built-at"], &[]) else { return usage() };
    let ([dir], Some(version), Some(commit), Some(out)) = (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--commit"), a.opts.get("--out"))
    else {
        return usage();
    };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    let built_at = a.opts.get("--built-at").cloned().unwrap_or_else(now_rfc3339);
    if !valid_rfc3339_utc(&built_at) || !valid_commit_arg(commit) {
        return usage();
    }
    let art = match load_art(Path::new(dir)) {
        Ok(a) => a,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let (region_langs, issues) = load_region_langs(Path::new(dir));
    if !issues.is_empty() {
        report(&issues);
        return ExitCode::from(1);
    }
    let countries = load_region_countries(Path::new(dir));
    let (gz, regions) = match build_art_bundle(&art, &region_langs, &countries, version, commit, &built_at) {
        Ok(b) => b,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    if let Err(e) = fs::write(out, &gz) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!("wrote {out}: {} bytes, sha256 {}, {} drawing(s): {}", gz.len(), &sha256_hex(&gz)[..8], regions.len(), regions.join(" "));
    ExitCode::SUCCESS
}

/// build-vpk: the frozen data pack of the word lists and the prompt texts in
/// two folders, the region data and call wording of the agent's data folder,
/// the OpenCC dictionaries and the scam database bundle: with all of them, the
/// same bytes the agent's build script builds into the program.
#[cfg(feature = "vpk")]
fn cmd_build_vpk(args: &[String]) -> ExitCode {
    use bageo_packs::vpk;
    let Some(a) = parse_args(args, &["--words", "--prompts", "--opencc", "--data", "--scams", "--out"], &[]) else { return usage() };
    let ([], Some(words), Some(prompts), Some(data), Some(out)) =
        (a.pos.as_slice(), a.opts.get("--words"), a.opts.get("--prompts"), a.opts.get("--data"), a.opts.get("--out"))
    else {
        return usage();
    };
    let dict = match a.opts.get("--opencc") {
        Some(dir) => match vpk::load_opencc(Path::new(dir)) {
            Ok(d) => d,
            Err(e) => return fail(e),
        },
        None => Vec::new(),
    };
    let lists = match vpk::load_words(Path::new(words)) {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    let texts = match vpk::load_prompts(Path::new(prompts)) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let pack = match a.opts.get("--scams").map(|f| vpk::scams::load(Path::new(f))).transpose().and_then(|scams| {
        let mut input = vpk::core_input(&lists, &texts, &dict)?;
        vpk::call_data::add_tables(&mut input, Path::new(data))?;
        vpk::errands::add_tables(&mut input, &Path::new(data).join("errands"))?;
        if let Some(s) = &scams {
            vpk::scams::add_tables(&mut input, s)?;
        }
        vpk::build(&input)
    }) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let bytes = if out.ends_with(".gz") { vpk::gzip(&pack) } else { pack.clone() };
    if let Err(e) = fs::write(out, &bytes) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!(
        "wrote {out}: {} bytes, sha256 {}; pack {} bytes, sha256 {}, {} word list(s), {} prompt text(s), {} OpenCC file(s)",
        bytes.len(),
        sha256_hex(&bytes),
        pack.len(),
        sha256_hex(&pack),
        lists.len(),
        texts.len(),
        dict.len()
    );
    ExitCode::SUCCESS
}

#[cfg(not(feature = "vpk"))]
fn cmd_build_vpk(_args: &[String]) -> ExitCode {
    fail("this packs was built without the vpk feature: cargo build -p bageo-packs --features vpk".to_string())
}

/// build-update-vpk: the data pack download (bageo-update.vpk) of a release:
/// the region data and call wording of a data folder, the scam database
/// bundle and the prompts download (texts the built-in book locks left out),
/// built like the built-in pack. With --index, the index gets its core_vpk
/// entry (the rest of it kept).
#[cfg(feature = "vpk")]
fn cmd_build_update_vpk(args: &[String]) -> ExitCode {
    use bageo_packs::vpk;
    let Some(a) = parse_args(args, &["--data", "--scams", "--prompts", "--out", "--index", "--min-bageo"], &[]) else { return usage() };
    let ([], Some(data), Some(scams), Some(prompts), Some(out)) =
        (a.pos.as_slice(), a.opts.get("--data"), a.opts.get("--scams"), a.opts.get("--prompts"), a.opts.get("--out"))
    else {
        return usage();
    };
    let min_bageo = a.opts.get("--min-bageo").cloned().unwrap_or_else(default_min_bageo);
    let scams = match vpk::scams::load(Path::new(scams)) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let prompts = match fs::read(prompts).map_err(|e| vec![Issue::new(prompts, "", bageo_packs::rule::FORMAT, e.to_string())]).and_then(|gz| parse_prompts(&gz)) {
        Ok(p) => p,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let book = bageo_packs::builtin_book();
    let locked = |lang: &str, key: &str| book.locked(lang, key);
    let (pack, versions) = match vpk::update::update_input(Path::new(data), &scams, &prompts, &locked).and_then(|(input, v)| Ok((vpk::build(&input)?, v))) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    if pack.len() as u64 > bageo_packs::MAX_UPDATE_VPK_BYTES {
        return fail(format!("{} bytes, the limit is {}", pack.len(), bageo_packs::MAX_UPDATE_VPK_BYTES));
    }
    if let Err(e) = fs::write(out, &pack) {
        return fail(format!("cannot write {out}: {e}"));
    }
    let sha256 = sha256_hex(&pack);
    println!(
        "wrote {out}: {} bytes, sha256 {sha256}; versions packs {} locales {} scams {} prompts {}",
        pack.len(),
        versions.packs,
        versions.locales,
        versions.scams,
        versions.prompts
    );
    if let Some(path) = a.opts.get("--index") {
        let file = Path::new(out).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let r = bageo_packs::CoreVpkRef { file, bytes: pack.len() as u64, sha256, versions, min_bageo };
        let issues = bageo_packs::check_core_vpk_ref(&r);
        if !issues.is_empty() {
            report(&issues);
            return ExitCode::from(1);
        }
        let body = match core_vpk_index_body(path, &r) {
            Ok(b) => b,
            Err(e) => return fail(e),
        };
        if let Err(e) = fs::write(path, body.as_bytes()) {
            return fail(format!("cannot write {path}: {e}"));
        }
        println!("wrote {path}: core_vpk entry");
    }
    ExitCode::SUCCESS
}

#[cfg(not(feature = "vpk"))]
fn cmd_build_update_vpk(_args: &[String]) -> ExitCode {
    fail("this packs was built without the vpk feature: cargo build -p bageo-packs --features vpk".to_string())
}

/// An existing index with its core_vpk entry added or replaced, the rest kept.
#[cfg(feature = "vpk")]
fn core_vpk_index_body(path: &str, r: &bageo_packs::CoreVpkRef) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let mut v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    let obj = v.as_object_mut().ok_or_else(|| format!("{path}: not a JSON object"))?;
    obj.insert("core_vpk".to_string(), serde_json::to_value(r).map_err(|e| e.to_string())?);
    let body = serde_json::to_string(&v).map_err(|e| e.to_string())?;
    match parse_index(&body) {
        Ok(ix) if ix.core_vpk.as_ref() == Some(r) => Ok(body),
        Ok(_) => Err(format!("{path}: the core_vpk entry does not read back")),
        Err(issues) => Err(issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("\n")),
    }
}

/// An existing index with its locales entry added or replaced, the rest kept.
fn locales_index_body(path: &str, r: &LocalesRef) -> Result<String, String> {
    sub_index_body(path, "locales", r)
}

fn sub_index_body(path: &str, key: &str, r: &LocalesRef) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let mut v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    let obj = v.as_object_mut().ok_or_else(|| format!("{path}: not a JSON object"))?;
    obj.insert(key.to_string(), serde_json::to_value(r).map_err(|e| e.to_string())?);
    let body = serde_json::to_string(&v).map_err(|e| e.to_string())?;
    match parse_index(&body) {
        Ok(ix)
            if (key == "locales" && ix.locales.as_ref() == Some(r))
                || (key == "scams" && ix.scams.as_ref() == Some(r))
                || (key == "prompts" && ix.prompts.as_ref() == Some(r)) => {}
        Ok(_) => return Err(format!("{path}: the {key} entry does not read back")),
        Err(issues) => return Err(issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("\n")),
    }
    Ok(body)
}

fn cmd_build_scams(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--version", "--commit", "--out", "--index", "--built-at", "--min-bageo"], &[]) else {
        return usage();
    };
    let ([dir], Some(version), Some(commit), Some(out)) =
        (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--commit"), a.opts.get("--out"))
    else {
        return usage();
    };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    let built_at = a.opts.get("--built-at").cloned().unwrap_or_else(now_rfc3339);
    if !valid_rfc3339_utc(&built_at) {
        return usage();
    }
    let min_bageo = a.opts.get("--min-bageo").cloned().unwrap_or_else(default_min_bageo);

    let built = match build_scams_at(Path::new(dir), version, commit, &built_at) {
        Ok(b) => b,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let gz = match pack_scams(&built) {
        Ok(g) => g,
        Err(e) => return fail(format!("cannot pack scams: {e}")),
    };
    match parse_scams(&gz) {
        Ok(back) if back == built => {}
        Ok(_) => return fail("the built scams file does not read back the same"),
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    }
    let sha256 = sha256_hex(&gz);
    let index = match a.opts.get("--index") {
        None => None,
        Some(path) => {
            let file = Path::new(out).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let r = LocalesRef { file, bytes: gz.len() as u64, sha256: sha256.clone(), format: SCAMS_FORMAT, version, min_bageo };
            let issues = check_scams_ref(&r);
            if !issues.is_empty() {
                report(&issues);
                return ExitCode::from(1);
            }
            match sub_index_body(path, "scams", &r) {
                Ok(body) => Some((path, body)),
                Err(e) => return fail(e),
            }
        }
    };
    if let Err(e) = fs::write(out, &gz) {
        return fail(format!("cannot write {out}: {e}"));
    }
    let (typ, kw, cc) = scam_counts(&built);
    println!("built {out}: {typ} typologies, {kw} langs, {cc} countries, version {version}, {} bytes, sha256 {}", gz.len(), &sha256[..8]);
    if let Some((path, body)) = index {
        if let Err(e) = fs::write(path, body.as_bytes()) {
            return fail(format!("cannot write {path}: {e}"));
        }
        println!("wrote {path}");
    }
    ExitCode::SUCCESS
}

/// The changed prompt texts of prompts/<language>.json as bageo-prompts.json.gz.
/// No prompts folder: nothing is written, the index is left alone.
fn cmd_build_prompts(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--version", "--commit", "--out", "--index", "--built-at", "--min-bageo"], &[]) else {
        return usage();
    };
    let ([dir], Some(version), Some(commit), Some(out)) =
        (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--commit"), a.opts.get("--out"))
    else {
        return usage();
    };
    let Ok(version) = version.parse::<u64>() else { return usage() };
    let built_at = a.opts.get("--built-at").cloned().unwrap_or_else(now_rfc3339);
    if !valid_rfc3339_utc(&built_at) {
        return usage();
    }
    let min_bageo = a.opts.get("--min-bageo").cloned().unwrap_or_else(default_min_bageo);

    let built = match build_prompts_at(Path::new(dir), version, commit, &built_at) {
        Ok(Some(b)) => b,
        Ok(None) => {
            println!("no prompts folder in {dir}; nothing built");
            return ExitCode::SUCCESS;
        }
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let gz = match pack_prompts(&built) {
        Ok(g) => g,
        Err(e) => return fail(format!("cannot pack the prompt texts: {e}")),
    };
    match parse_prompts(&gz) {
        Ok(back) if back == built => {}
        Ok(_) => return fail("the built prompts file does not read back the same"),
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    }
    let sha256 = sha256_hex(&gz);
    let index = match a.opts.get("--index") {
        None => None,
        Some(path) => {
            let file = Path::new(out).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let r = LocalesRef { file, bytes: gz.len() as u64, sha256: sha256.clone(), format: PROMPTS_FORMAT, version, min_bageo };
            let issues = check_prompts_ref(&r);
            if !issues.is_empty() {
                report(&issues);
                return ExitCode::from(1);
            }
            match sub_index_body(path, "prompts", &r) {
                Ok(body) => Some((path, body)),
                Err(e) => return fail(e),
            }
        }
    };
    if let Err(e) = fs::write(out, &gz) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!(
        "built {out}: {} changed text(s) in {} language(s), version {version}, {} bytes, sha256 {}",
        built.count(),
        built.langs.len(),
        gz.len(),
        &sha256[..8]
    );
    if let Some((path, body)) = index {
        if let Err(e) = fs::write(path, body.as_bytes()) {
            return fail(format!("cannot write {path}: {e}"));
        }
        println!("wrote {path}");
    }
    ExitCode::SUCCESS
}

fn cmd_sync_source(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--bageo-call", "--out", "--commit"], &[]) else { return usage() };
    let (true, Some(root), Some(out)) = (a.pos.is_empty(), a.opts.get("--bageo-call"), a.opts.get("--out")) else { return usage() };
    let commit = a.opts.get("--commit").map(String::as_str);
    if commit.is_some_and(|c| !valid_commit_arg(c)) {
        return usage();
    }
    let mut synced = match sync_source(Path::new(root), commit) {
        Ok(s) => s,
        Err(errs) => {
            for e in &errs {
                println!("{e}");
            }
            return fail(format!("{} problem(s); nothing written", errs.len()));
        }
    };
    // "same_ok" set by hand in the packs folder survives the export.
    for k in keep_same_ok(&mut synced, Path::new(out)) {
        println!("kept same_ok: {k}");
    }
    for (rel, body) in &synced.files {
        let p = Path::new(out).join(rel);
        if let Some(d) = p.parent() {
            if let Err(e) = fs::create_dir_all(d) {
                return fail(format!("cannot create {}: {e}", d.display()));
            }
        }
        if let Err(e) = fs::write(&p, body.as_bytes()) {
            return fail(format!("cannot write {}: {e}", p.display()));
        }
        println!("wrote {rel}");
    }
    for n in &synced.notes {
        println!("note: {n}");
    }
    ExitCode::SUCCESS
}

fn cmd_export_app(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--packs", "--android", "--desktop", "--commit"], &["--check"]) else { return usage() };
    let (true, Some(packs), Some(res)) =
        (a.pos.is_empty(), a.opts.get("--packs"), a.opts.get("--android"))
    else {
        return usage();
    };
    let desktop = a.opts.get("--desktop");
    let commit = a.opts.get("--commit").map(String::as_str);
    if commit.is_some_and(|c| !valid_commit_arg(c)) {
        return usage();
    }
    let sources = match load_locales(Path::new(packs)) {
        Ok(s) => s,
        Err(issues) => {
            report(&issues);
            return ExitCode::from(1);
        }
    };
    let e = export_app(&sources, commit);
    for i in &e.issues {
        println!("left out: {i}");
    }
    let check = a.flags.contains("--check");
    let changed = match desktop {
        Some(d) => apply_app_export(&e, Path::new(res), Path::new(d), check),
        None => apply_android_export(&e, Path::new(res), check),
    };
    let changed = match changed {
        Ok(c) => c,
        Err(err) => return fail(format!("cannot write the app files: {err}")),
    };
    if check {
        if changed.is_empty() {
            println!("ok: app and desktop files match ({} language(s))", e.langs.len());
            return ExitCode::SUCCESS;
        }
        for c in &changed {
            println!("differs: {c}");
        }
        return fail(format!("{} file(s) differ; run packs export-app without --check", changed.len()));
    }
    for c in &changed {
        println!("wrote {c}");
    }
    println!("exported {} language(s)", e.langs.len());
    ExitCode::SUCCESS
}

/// new-signing-key: a new signing key, written only into --out (a new file
/// its owner alone may read); only the public key is printed.
fn cmd_new_signing_key(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--out"], &[]) else { return usage() };
    let (true, Some(out)) = (a.pos.is_empty(), a.opts.get("--out")) else { return usage() };
    let seed = match signing::new_seed() {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let public = match signing::public_key_of(&seed) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    if let Err(e) = write_private(Path::new(out), &signing::to_hex(&seed)) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!("wrote the signing key to {out}; keep it secret and never print or commit it");
    if cfg!(windows) {
        println!("on Windows this file is not limited to you: keep it where only you can read it, and delete it once the GitHub secret is set");
    }
    println!("public key: {}", signing::to_hex(&public));
    ExitCode::SUCCESS
}

/// Writes a new file (never one already there) that only its owner may read
/// or write; a failed write leaves no file.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    let done = f.set_permissions(<fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600));
    #[cfg(not(unix))]
    let done: std::io::Result<()> = Ok(());
    let done = done.and_then(|_| f.write_all(text.as_bytes())).and_then(|_| f.write_all(b"\n")).and_then(|_| f.sync_all());
    if done.is_err() {
        drop(f);
        let _ = fs::remove_file(path);
    }
    done
}

/// sign-index: the .sig file of one index and its stamped .sig2 (`<out>2`):
/// release number --seq, signed now, valid for --valid-days. Made with the
/// signing key in BAGEO_PACKS_SIGNING_KEY, which is never printed.
fn cmd_sign_index(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--out", "--seq", "--valid-days", "--prev-seq"], &[]) else { return usage() };
    let ([index], Some(seq)) = (a.pos.as_slice(), a.opts.get("--seq")) else { return usage() };
    let out = a.opts.get("--out").cloned().unwrap_or_else(|| format!("{index}{SIG_SUFFIX}"));
    let out2 = format!("{out}2");
    let Some(name) = Path::new(index).file_name().and_then(|n| n.to_str()) else { return usage() };
    let seq = match seq.parse::<u64>().ok().filter(|v| bageo_packs::util::data_version(*v, bageo_packs::util::now_days()).is_ok()) {
        Some(v) => v,
        None => return fail(format!("--seq {seq} is not a release number YYYYMMDDNN up to tomorrow; nothing signed")),
    };
    // The release before this one: a lower number would be refused by every
    // Bageo that used it.
    if let Some(prev) = a.opts.get("--prev-seq") {
        match prev.parse::<u64>() {
            Ok(p) if seq >= p => {}
            Ok(p) => return fail(format!("--seq {seq} is lower than the previous release {p}; nothing signed")),
            Err(_) => return fail(format!("--prev-seq {prev} is not a release number; nothing signed")),
        }
    }
    let days = match a.opts.get("--valid-days").map(|d| d.parse::<u32>().ok().filter(|d| (1..=signing::MAX_VALID_DAYS).contains(d))) {
        None => signing::DEFAULT_VALID_DAYS,
        Some(Some(d)) => d,
        Some(None) => return fail(format!("--valid-days is 1 to {}; nothing signed", signing::MAX_VALID_DAYS)),
    };
    let Ok(stamp) = signing::Stamp::new(seq, bageo_packs::util::now_secs(), days) else {
        return fail("this computer's clock cannot be used to sign; nothing signed");
    };
    let seed = match env::var(SIGNING_KEY_ENV) {
        Ok(v) if !v.trim().is_empty() => match signing::parse_seed(&v) {
            Some(s) => s,
            None => return fail(format!("{SIGNING_KEY_ENV} is not a signing key (64 hex characters); nothing signed")),
        },
        _ => return fail(format!("{SIGNING_KEY_ENV} is not set; nothing signed")),
    };
    let body = match fs::read(index) {
        Ok(b) => b,
        Err(e) => return fail(format!("cannot read {index}: {e}")),
    };
    let (sig, sig2, public) = match (signing::sign_index(&seed, name, &body), signing::sign_index_v2(&seed, name, &body, &stamp), signing::public_key_of(&seed)) {
        (Ok(s), Ok(s2), Ok(p)) => (s, s2, p),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return fail(format!("cannot sign {name}: {e}")),
    };
    // What is written has to check out the way Bageo checks it.
    let checked = signing::verify_index(name, &body, sig.as_bytes(), &[public])
        .and_then(|_| signing::verify_index_v2(name, &body, sig2.as_bytes(), &[public]))
        .and_then(|s| signing::check_stamp(&s, bageo_packs::util::now_secs(), s.seq));
    if let Err(e) = checked {
        return fail(format!("cannot sign {name}: {e}"));
    }
    for (path, text) in [(&out, &sig), (&out2, &sig2)] {
        if let Err(e) = fs::write(path, text.as_bytes()) {
            let _ = fs::remove_file(&out);
            return fail(format!("cannot write {path}: {e}"));
        }
    }
    println!(
        "signed {name} into {out} and {out2} (release {seq}, valid for {days} days, public key {})",
        signing::to_hex(&public)
    );
    ExitCode::SUCCESS
}

/// sign-keys: adds the signature of the backup key in --key-file (written by
/// new-signing-key) to the key list's .sig, keeping the other backup key's
/// signature already there; run once with each key. The key is never
/// printed; the list is checked first and its keys are printed for a last look.
fn cmd_sign_keys(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--out", "--key-file"], &[]) else { return usage() };
    let ([list], Some(key_file)) = (a.pos.as_slice(), a.opts.get("--key-file")) else { return usage() };
    let out = a.opts.get("--out").cloned().unwrap_or_else(|| format!("{list}{SIG_SUFFIX}"));
    let body = match fs::read(list) {
        Ok(b) => b,
        Err(e) => return fail(format!("cannot read {list}: {e}")),
    };
    let statement = match signing::parse_key_statement(&body) {
        Ok(s) => s,
        Err(e) => return fail(format!("{list}: {e}; nothing signed")),
    };
    let seed = match fs::read_to_string(key_file).ok().and_then(|t| signing::parse_seed(&t)) {
        Some(s) => s,
        None => return fail(format!("{key_file} is not a signing key (64 hex characters); nothing signed")),
    };
    let existing = match fs::read(&out) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return fail(format!("cannot read {out}: {e}")),
    };
    let (sig, public) = match (signing::add_key_signature(existing.as_deref(), &seed, &body), signing::public_key_of(&seed)) {
        (Ok(s), Ok(p)) => (s, p),
        (Err(signing::SigError::Mismatch | signing::SigError::Malformed), _) => {
            return fail(format!("{out} holds signatures of another key list or is not a signature file; delete it and sign again with both keys"))
        }
        (Err(e), _) | (_, Err(e)) => return fail(format!("cannot sign {list}: {e}")),
    };
    let signers = signing::parse_key_signatures(sig.as_bytes()).map(|s| s.len()).unwrap_or(0);
    if let Err(e) = fs::write(&out, sig.as_bytes()) {
        return fail(format!("cannot write {out}: {e}"));
    }
    println!("signed {list} into {out} (backup public key {})", signing::to_hex(&public));
    println!("signatures: {signers} of the {} needed", signing::KEY_LIST_SIGNERS);
    println!("release number: {}", statement.seq);
    for k in &statement.revoked {
        println!("revoked: {}", signing::to_hex(k));
    }
    for k in &statement.keys {
        println!("trusted: {}", signing::to_hex(k));
    }
    ExitCode::SUCCESS
}

/// An environment variable's name as `--key-env` takes it.
fn env_name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.starts_with(|c: char| c.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// sign-file: the stamped .sig2 of one file of Bageo's own release (its
/// SHA256SUMS.txt): release number from --version (x.y.z), signed now, valid
/// for --valid-days (366 unless told otherwise). Made with the program key in
/// the environment variable --key-env names, never the data's key, and never
/// printed. What is written is checked the way Bageo checks it.
fn cmd_sign_file(args: &[String]) -> ExitCode {
    let Some(a) = parse_args(args, &["--out", "--version", "--key-env", "--valid-days"], &[]) else { return usage() };
    let ([file], Some(version), Some(key_env)) = (a.pos.as_slice(), a.opts.get("--version"), a.opts.get("--key-env")) else { return usage() };
    let out = a.opts.get("--out").cloned().unwrap_or_else(|| format!("{file}{}", signing::SIG2_SUFFIX));
    let Some(name) = Path::new(file).file_name().and_then(|n| n.to_str()) else { return usage() };
    if !env_name_ok(key_env) {
        return fail(format!("--key-env {key_env} is not a variable name (A-Z, 0-9, _); nothing signed"));
    }
    if key_env == SIGNING_KEY_ENV {
        return fail(format!("{SIGNING_KEY_ENV} holds the data's key; Bageo's own files take the program key; nothing signed"));
    }
    let days = match a.opts.get("--valid-days").map(|d| d.parse::<u32>().ok().filter(|d| (1..=signing::MAX_VALID_DAYS).contains(d))) {
        None => signing::MAX_VALID_DAYS,
        Some(Some(d)) => d,
        Some(None) => return fail(format!("--valid-days is 1 to {}; nothing signed", signing::MAX_VALID_DAYS)),
    };
    let now = bageo_packs::util::now_secs();
    let stamp = match signing::program_stamp(version, now, days) {
        Ok(s) => s,
        Err(_) => return fail(format!("--version {version} is not x.y.z (each 0 to 999), or this computer's clock cannot be used; nothing signed")),
    };
    let seed = match env::var(key_env) {
        Ok(v) if !v.trim().is_empty() => match signing::parse_seed(&v) {
            Some(s) => s,
            None => return fail(format!("{key_env} is not a signing key (64 hex characters); nothing signed")),
        },
        _ => return fail(format!("{key_env} is not set; nothing signed")),
    };
    let body = match fs::read(file) {
        Ok(b) => b,
        Err(e) => return fail(format!("cannot read {file}: {e}")),
    };
    let (sig2, public) = match (signing::sign_program_file(&seed, name, &body, &stamp), signing::public_key_of(&seed)) {
        (Ok(s), Ok(p)) => (s, p),
        (Err(e), _) | (_, Err(e)) => return fail(format!("cannot sign {name}: {e}")),
    };
    let checked = signing::verify_program_file(name, &body, sig2.as_bytes(), &[public]).and_then(|s| signing::check_program_stamp(&s, now, s.seq));
    if let Err(e) = checked {
        return fail(format!("cannot sign {name}: {e}"));
    }
    if let Err(e) = fs::write(&out, sig2.as_bytes()) {
        let _ = fs::remove_file(&out);
        return fail(format!("cannot write {out}: {e}"));
    }
    println!(
        "signed {name} into {out} (Bageo {version}, release number {}, valid for {days} days, public key {})",
        stamp.seq,
        signing::to_hex(&public)
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// sign-file signs with the key in the variable named, only a program
    /// stamp, and nothing at all without a usable key, version or variable.
    #[test]
    fn sign_file_signs_bageo_files_with_the_program_key() {
        let d = Dir(std::env::temp_dir().join(format!("bageo-sign-file-{}", std::process::id())));
        fs::create_dir_all(&d.0).unwrap();
        let sums = d.0.join("SHA256SUMS.txt");
        let body = b"0123  bageo-call-2.7.0-windows-x64-setup.exe\n";
        fs::write(&sums, body).unwrap();
        let file = sums.to_string_lossy().into_owned();
        let sig = d.0.join("SHA256SUMS.txt.sig2");
        let var = format!("BAGEO_TEST_PROGRAM_KEY_{}", std::process::id());
        let seed = signing::new_seed().unwrap();
        let public = signing::public_key_of(&seed).unwrap();
        // No key in the variable, a variable name that is not one, the data's
        // variable, a version that is not x.y.z: nothing written.
        for bad in [
            args(&[&file, "--version", "2.7.0", "--key-env", &var]),
            args(&[&file, "--version", "2.7.0", "--key-env", "lower"]),
            args(&[&file, "--version", "2.7.0", "--key-env", SIGNING_KEY_ENV]),
        ] {
            assert_ne!(cmd_sign_file(&bad), ExitCode::SUCCESS, "{bad:?}");
            assert!(!sig.exists(), "{bad:?}");
        }
        std::env::set_var(&var, format!("{}\n", signing::to_hex(&seed)));
        for v in ["2.7", "2.7.0-beta", "v2.7.0", "02.7.0", "0.0.0", "1000.0.0"] {
            assert_ne!(cmd_sign_file(&args(&[&file, "--version", v, "--key-env", &var])), ExitCode::SUCCESS, "{v}");
            assert!(!sig.exists(), "{v}");
        }
        assert_eq!(cmd_sign_file(&args(&[&file, "--version", "2.7.0", "--key-env", &var])), ExitCode::SUCCESS);
        std::env::remove_var(&var);
        let written = fs::read(&sig).unwrap();
        let stamp = signing::verify_program_file("SHA256SUMS.txt", body, &written, &[public]).unwrap();
        assert_eq!(stamp.seq, 2_007_000);
        assert_eq!(stamp.expires - stamp.issued, i64::from(signing::MAX_VALID_DAYS) * 86_400);
        assert_eq!(signing::check_program_stamp(&stamp, bageo_packs::util::now_secs(), 2_007_000), Ok(()));
        // A program signature is not an index signature, under any name.
        assert!(signing::verify_index_v2("SHA256SUMS.txt", body, &written, &[public]).is_err());
        assert_eq!(signing::verify_program_file("SHA256SUMS2.txt", body, &written, &[public]), Err(signing::SigError::Mismatch));
    }
}
