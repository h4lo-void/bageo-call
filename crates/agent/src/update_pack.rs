// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The data pack download (bageo-update.vpk, cretula's frozen format): full
//! copies of the tables Bageo takes without a new program — the region data,
//! the call wording of the other languages, the scam database and the
//! changed prompt texts — built by bageo-packs with the same builder as the
//! built-in pack (`packs build-update-vpk`). Word lists and OpenCC tables are
//! never in it.
//!
//! - [read] checks a download in this order: [Frozen::open] with every record
//!   checked, [Frozen::selftest], the tables and rows it must have (and none
//!   of the built-in pack's own: `words`, `opencc`), the data versions of its
//!   table `versions` and the same versions inside its parts, then every part
//!   read the way Bageo uses it (the region and translation checks, the scam
//!   database's own reading, each prompt text against the built-in one). A
//!   part whose version is not newer than the built-in one is checked but not
//!   kept: the built-in data stays in use for it.
//! - [install] (after "Check for updates" downloaded and hashed it, see
//!   [crate::pack_update]) judges the download part by part ([compare]): a
//!   part newer than the one in use is taken, an older or the same part is
//!   skipped (the data in use stays for it), and a download with no newer
//!   part is up to date. It then renames the file into the packs folder,
//!   reads it back and compares its SHA-256 with the index's, and only then
//!   publishes the result ([crate::call_snap::publish]): the next call reads
//!   it, a call going on keeps its own. Any failure leaves the file and the
//!   data in use as they were. A bad signature or checksum, versions that
//!   are not the index's, or a file that does not read still refuse the
//!   whole download.
//! - A part the new download skips may come from the file installed before
//!   (newer than the built-in data). That file is then kept next to the new
//!   one as `bageo-update-kept-<sha>.vpk`, for as long as any part of it is
//!   the newest; a later install or "Restore" deletes the ones no longer
//!   needed.
//! - At start-up ([load_at_start]) every installed file (the new one and the
//!   kept ones) is read and checked once more; for each part the newest one
//!   newer than the built-in data is used, so a restart uses what was in use
//!   before it.
//! - The files 2.4 downloaded ([LEGACY_FILES]) are never read; "Restore"
//!   ([restore]) deletes them with the download. The language packs
//!   (extras/) stay.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bageo_packs::{rule, Issue};
use cretula::frozen::pack::{Frozen, OpenCheck, ValueRef};
use sha2::{Digest, Sha256};

use crate::call_snap::{self, CallSnap};
use crate::locales_store::LocaleBase;
use crate::packs_store::{self, Table};
use crate::prompt_book::Overrides;
use crate::scam_db::InstalledScams;

/// The data versions of the four kinds of data.
pub(crate) use bageo_packs::VpkVersions as Versions;

/// The installed download's file name, in {CALLS_DATA_DIR}/packs/.
pub(crate) const FILE_NAME: &str = bageo_packs::UPDATE_VPK_FILE;
/// The files Bageo 2.4 downloaded into the packs folder. Never read; deleted
/// by "Restore".
pub(crate) const LEGACY_FILES: [&str; 4] = ["bageo-pack.json", "bageo-locales.json.gz", "bageo-scams.json.gz", "bageo-prompts.json.gz"];
/// A download may not be larger than this.
pub(crate) const MAX_BYTES: u64 = bageo_packs::MAX_UPDATE_VPK_BYTES;

/// Unfinished downloads (this one's, and 2.4's: `.incoming-…`), cleared at start-up.
const INCOMING_PREFIX: &str = ".incoming-";
const VPK_INCOMING_PREFIX: &str = ".incoming-vpk-";
const VPK_INCOMING_SUFFIX: &str = ".vpk";
/// The installed file while a new one is put in its place.
const PREVIOUS_PREFIX: &str = ".previous-";
/// An older installed file kept while a part of it is still the newest one
/// (`bageo-update-kept-<sha>.vpk`).
const KEPT_PREFIX: &str = "bageo-update-kept-";
const KEPT_SUFFIX: &str = ".vpk";
/// A download set aside by "Restore" until the built-in data is in use
/// (`.restore-<name>`); start-up clears the ones a crash left.
const RESTORE_PREFIX: &str = ".restore-";

// The tables `bageo_packs::vpk::update` writes (the program does not compile it).
const VERSIONS_TABLE: &str = "versions";
const HEADS_TABLE: &str = "heads";
const PROMPTS_TABLE: &str = "prompts";
const SCAM_INFO_TABLE: &str = "scam_info";
/// Tables a download must have, with the rows each must have.
const REQUIRED: [(&str, &[&str]); 7] = [
    (VERSIONS_TABLE, &["packs", "locales", "scams", "prompts"]),
    (HEADS_TABLE, &[crate::pack_docs::REGION_PACK, crate::pack_docs::LOCALES]),
    ("regions", &[]),
    ("call_locale", &[]),
    (SCAM_INFO_TABLE, &["bundle", "db"]),
    ("scam_typologies", &[]),
    ("scam_keywords", &[]),
];
/// Tables of the built-in pack only: they change with the code that reads them.
const BUILTIN_ONLY: [&str; 2] = ["words", "opencc"];

const ISSUE_FILE: &str = FILE_NAME;

fn issue(rule: &'static str, detail: impl Into<String>) -> Vec<Issue> {
    vec![Issue::new(ISSUE_FILE, "", rule, detail)]
}

/// A download read and checked: its versions, and each part newer than the
/// built-in data (None: the built-in part stays in use).
pub(crate) struct Update {
    pub(crate) versions: Versions,
    pub(crate) sha256: String,
    pub(crate) regions: Option<Arc<Table>>,
    pub(crate) locales: Option<Arc<LocaleBase>>,
    pub(crate) scams: Option<Arc<InstalledScams>>,
    pub(crate) prompts: Option<Arc<Overrides>>,
}

/// The versions of the data built into the program.
pub(crate) fn builtin_versions() -> Versions {
    Versions {
        packs: packs_store::builtin().version,
        locales: crate::locales_store::builtin_version(),
        scams: crate::scam_db::builtin_scams().version,
        prompts: crate::prompt_book::BUILTIN_VERSION,
    }
}

/// The versions of the data `snap` reads.
pub(crate) fn versions_of(snap: &CallSnap) -> Versions {
    let b = builtin_versions();
    let u = snap.update.as_deref();
    Versions {
        packs: snap.regions.version,
        locales: u.and_then(|u| u.locales.as_ref()).map_or(b.locales, |l| l.version),
        scams: snap.scams.version(),
        prompts: snap.prompts.version().unwrap_or(b.prompts),
    }
}

/// The versions of the data the next call reads.
pub(crate) fn versions_in_use() -> Versions {
    versions_of(&call_snap::for_this_call())
}

/// An integer field of a row.
fn int(pack: &Frozen, table: &str, id: &str, field: &str) -> Result<u64, String> {
    match pack.get(table, id) {
        Ok(Some(row)) => match row.field(field) {
            Ok(Some(ValueRef::Int(i))) if i > 0 => Ok(i as u64),
            _ => Err(format!("{table}/{id}: no {field}")),
        },
        Ok(None) => Err(format!("{table}: no row {id}")),
        Err(e) => Err(format!("{table}/{id}: {e}")),
    }
}

/// The tables and rows a download must have, and none of the built-in pack's own.
fn required_keys(pack: &Frozen) -> Result<(), String> {
    for t in BUILTIN_ONLY {
        if pack.table(t).is_some() {
            return Err(format!("table {t} is only in the built-in pack"));
        }
    }
    for (table, rows) in REQUIRED {
        let t = pack.table(table).ok_or_else(|| format!("no table {table}"))?;
        if t.is_empty() {
            return Err(format!("table {table} is empty"));
        }
        for id in rows {
            if !matches!(pack.get(table, id), Ok(Some(_))) {
                return Err(format!("table {table}: no row {id}"));
            }
        }
    }
    Ok(())
}

/// The versions of table `versions`, each a data version no later than
/// tomorrow ([bageo_packs::util::data_version]): one past that would make
/// every later release look older.
fn versions_in(pack: &Frozen) -> Result<Versions, String> {
    let v = Versions {
        packs: int(pack, VERSIONS_TABLE, "packs", "version")?,
        locales: int(pack, VERSIONS_TABLE, "locales", "version")?,
        scams: int(pack, VERSIONS_TABLE, "scams", "version")?,
        prompts: int(pack, VERSIONS_TABLE, "prompts", "version")?,
    };
    let now = bageo_packs::util::now_days();
    for (name, n) in v.named() {
        bageo_packs::util::data_version(n, now).map_err(|e| format!("{VERSIONS_TABLE}/{name}: {e}"))?;
    }
    Ok(v)
}

/// The `version` field of document `name`'s head.
fn doc_version(doc: &serde_json::Value, name: &str) -> Result<u64, String> {
    doc.get("version").and_then(serde_json::Value::as_u64).ok_or_else(|| format!("{name}: no version"))
}

/// Reads and checks a download ([module docs](self)).
pub(crate) fn read(bytes: Vec<u8>) -> Result<Update, Vec<Issue>> {
    let bad = |e: String| issue(rule::FORMAT, e);
    if bytes.len() as u64 > MAX_BYTES {
        return Err(issue(rule::LENGTH, format!("{} bytes, the limit is {MAX_BYTES}", bytes.len())));
    }
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).map_err(|e| bad(format!("does not open: {e}")))?;
    pack.selftest().map_err(|e| bad(format!("self-test: {e}")))?;
    required_keys(&pack).map_err(bad)?;
    let versions = versions_in(&pack).map_err(bad)?;
    let builtin = builtin_versions();

    let region_doc = crate::pack_docs::doc(&pack, crate::pack_docs::REGION_PACK, bageo_packs::MAX_BUNDLE_BYTES).map_err(bad)?;
    if doc_version(&region_doc, "regions").map_err(bad)? != versions.packs {
        return Err(bad("the region data's version is not the one in table versions".into()));
    }
    let regions = packs_store::table_from_doc(region_doc)?;

    let locales_doc = crate::pack_docs::doc(&pack, crate::pack_docs::LOCALES, bageo_packs::locales::MAX_LOCALES_BYTES).map_err(bad)?;
    if doc_version(&locales_doc, "call wording").map_err(bad)? != versions.locales {
        return Err(bad("the call wording's version is not the one in table versions".into()));
    }
    let locales = crate::locales_store::base_from_doc(&locales_doc)?;

    let scams = crate::scam_db::scams_from_pack(&pack)?;
    if scams.version != versions.scams {
        return Err(bad("the scam database's version is not the one in table versions".into()));
    }

    let prompts = crate::prompt_book::overrides_from_pack(&pack, PROMPTS_TABLE, versions.prompts)?;

    Ok(Update {
        versions,
        sha256,
        regions: (versions.packs > builtin.packs).then(|| Arc::new(regions)),
        locales: (versions.locales > builtin.locales).then(|| Arc::new(locales)),
        scams: (versions.scams > builtin.scams).then(|| Arc::new(scams)),
        prompts: (versions.prompts > builtin.prompts).then(|| Arc::new(prompts)),
    })
}

/// The packs folder ({CALLS_DATA_DIR}/packs).
pub(crate) fn packs_dir() -> PathBuf {
    packs_store::installed_dir()
}

/// A new name for a download in the packs folder; start-up clears the ones
/// Bageo did not finish.
pub(crate) fn incoming_path(packs: &Path) -> PathBuf {
    packs.join(format!("{VPK_INCOMING_PREFIX}{}-{}{VPK_INCOMING_SUFFIX}", std::process::id(), uuid::Uuid::new_v4().simple()))
}

/// A download is still in the packs folder (tests).
#[cfg(test)]
pub(crate) fn has_incoming(packs: &Path) -> bool {
    std::fs::read_dir(packs).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with(INCOMING_PREFIX)))
}

/// The parts of a snapshot for a download (None: the built-in data), made
/// before they are published.
pub(crate) struct Parts {
    update: Option<Arc<Update>>,
    regions: Arc<Table>,
    locales: Arc<crate::locales_store::LocaleTable>,
    scams: Arc<InstalledScams>,
    prompts: Arc<Overrides>,
}

impl Parts {
    /// Each part from the download when it has a newer one, else the
    /// built-in one; the translations with the language packs installed laid
    /// over them.
    pub(crate) fn of(update: Option<Arc<Update>>) -> Self {
        let u = update.as_deref();
        Parts {
            regions: u.and_then(|u| u.regions.clone()).unwrap_or_else(packs_store::builtin),
            locales: crate::locales_store::table_for(u.and_then(|u| u.locales.as_deref())),
            scams: u.and_then(|u| u.scams.clone()).unwrap_or_else(crate::scam_db::builtin_scams),
            prompts: u.and_then(|u| u.prompts.clone()).unwrap_or_default(),
            update,
        }
    }

    /// Into `s`; the scam database with the owner's words of `s` read against it.
    pub(crate) fn put(self, s: &mut CallSnap) {
        s.update = self.update;
        s.regions = self.regions;
        s.locales = self.locales;
        s.scams = Arc::new(s.scams.with_official(self.scams));
        s.prompts = self.prompts;
    }
}

/// Puts `update` into `s` ([Parts::of]).
pub(crate) fn put(s: &mut CallSnap, update: Option<Arc<Update>>) {
    Parts::of(update).put(s);
}

/// Clears unfinished downloads and the ones an unfinished "Restore" set
/// aside, and puts back an installed file a crash left set aside.
fn tidy(packs: &Path) {
    let Ok(entries) = std::fs::read_dir(packs) else { return };
    let mut previous = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(INCOMING_PREFIX) || name.starts_with(RESTORE_PREFIX) {
            let _ = std::fs::remove_file(e.path());
        } else if name.starts_with(PREVIOUS_PREFIX) {
            previous.push(e.path());
        }
    }
    let file = packs.join(FILE_NAME);
    for p in previous {
        if !file.exists() {
            let _ = std::fs::rename(&p, &file);
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// The installed download in `packs` when it reads and checks out, else None
/// (the built-in data). Unfinished downloads are cleared first.
pub(crate) fn load_from(packs: &Path) -> Option<Arc<Update>> {
    tidy(packs);
    let disk = on_disk(packs);
    if disk.is_empty() {
        return None;
    }
    let list: Vec<&Update> = disk.iter().map(|o| &o.update).collect();
    let (merged, _) = merge(&list);
    let v = merged.versions;
    tracing::info!(
        "data pack download in use at start-up: regions {} locales {} scams {} prompts {} (newer than built-in: {} {} {} {}; {} file(s))",
        v.packs,
        v.locales,
        v.scams,
        v.prompts,
        merged.regions.is_some(),
        merged.locales.is_some(),
        merged.scams.is_some(),
        merged.prompts.is_some(),
        disk.len()
    );
    Some(Arc::new(merged))
}

/// The download the program starts with ([load_from] of the packs folder).
/// Unit tests start with the built-in data.
pub(crate) fn load_at_start() -> Option<Arc<Update>> {
    if cfg!(test) {
        return None;
    }
    load_from(&packs_dir())
}

/// Why an install did not happen.
#[derive(Debug)]
pub(crate) enum Refused {
    /// Nothing in it is newer than the data in use.
    NotNewer,
    /// It does not read or does not check out.
    Bad(String),
    /// It could not be put on this computer's disk.
    Io(String),
}

/// The parts of a download that are newer than the data in use: only these
/// are taken, the others stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Newer {
    pub(crate) packs: bool,
    pub(crate) locales: bool,
    pub(crate) scams: bool,
    pub(crate) prompts: bool,
}

impl Newer {
    fn flags(self) -> [bool; 4] {
        [self.packs, self.locales, self.scams, self.prompts]
    }

    /// The newest version among the newer parts of `new`.
    pub(crate) fn top(self, new: Versions) -> u64 {
        new.named().into_iter().zip(self.flags()).filter(|(_, f)| *f).map(|((_, n), _)| n).max().unwrap_or(0)
    }

    /// "packs 2026121601, scams 2026121601": the parts of `v` that are newer
    /// (`want`) or are not.
    fn list(self, v: Versions, want: bool) -> String {
        let list: Vec<String> = v.named().into_iter().zip(self.flags()).filter(|(_, f)| *f == want).map(|((name, n), _)| format!("{name} {n}")).collect();
        if list.is_empty() {
            "none".into()
        } else {
            list.join(", ")
        }
    }
}

/// What a download's versions (the index's entry) say, against the versions in
/// use, part by part: the parts newer than the one in use are to be taken, an
/// older or the same part is skipped (the data in use stays for it). Nothing
/// newer at all is up to date.
pub(crate) fn compare(new: Versions, in_use: Versions) -> Result<Newer, Refused> {
    let f: Vec<bool> = new.named().into_iter().zip(in_use.named()).map(|((_, n), (_, u))| n > u).collect();
    let newer = Newer { packs: f[0], locales: f[1], scams: f[2], prompts: f[3] };
    if newer.flags().iter().any(|n| *n) {
        Ok(newer)
    } else {
        Err(Refused::NotNewer)
    }
}

/// A download on disk: the installed file, or an older one kept for the
/// parts only it still has.
struct OnDisk {
    path: PathBuf,
    update: Update,
}

/// The installed file first, then the kept ones in name order; the ones that
/// read and check out.
fn on_disk(packs: &Path) -> Vec<OnDisk> {
    let mut paths = vec![packs.join(FILE_NAME)];
    let mut kept: Vec<PathBuf> = std::fs::read_dir(packs)
        .map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(KEPT_PREFIX)).map(|e| e.path()).collect())
        .unwrap_or_default();
    kept.sort();
    paths.extend(kept);
    let mut out = Vec::new();
    for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.len() > MAX_BYTES {
            tracing::warn!("data pack {} too large ({} bytes); not used", path.display(), meta.len());
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("data pack {} unreadable ({e}); not used", path.display());
                continue;
            }
        };
        match read(bytes) {
            Ok(update) => out.push(OnDisk { path, update }),
            Err(issues) => tracing::warn!("data pack {} rejected ({}); not used", path.display(), issues.first().map(|i| i.to_string()).unwrap_or_default()),
        }
    }
    out
}

/// The newest of each part among `list` (the first one on a tie), and which
/// of `list` it took a part from. A part none has newer than the built-in
/// data is the built-in one.
fn merge(list: &[&Update]) -> (Update, Vec<usize>) {
    let best = |has: fn(&Update) -> bool, ver: fn(&Update) -> u64| -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, u) in list.iter().enumerate() {
            if !has(u) {
                continue;
            }
            match best {
                Some(b) if ver(u) <= ver(list[b]) => {}
                _ => best = Some(i),
            }
        }
        best
    };
    let r = best(|u| u.regions.is_some(), |u| u.versions.packs);
    let l = best(|u| u.locales.is_some(), |u| u.versions.locales);
    let s = best(|u| u.scams.is_some(), |u| u.versions.scams);
    let p = best(|u| u.prompts.is_some(), |u| u.versions.prompts);
    let b = builtin_versions();
    let merged = Update {
        versions: Versions {
            packs: r.map_or(b.packs, |i| list[i].versions.packs),
            locales: l.map_or(b.locales, |i| list[i].versions.locales),
            scams: s.map_or(b.scams, |i| list[i].versions.scams),
            prompts: p.map_or(b.prompts, |i| list[i].versions.prompts),
        },
        sha256: list.first().map(|u| u.sha256.clone()).unwrap_or_default(),
        regions: r.and_then(|i| list[i].regions.clone()),
        locales: l.and_then(|i| list[i].locales.clone()),
        scams: s.and_then(|i| list[i].scams.clone()),
        prompts: p.and_then(|i| list[i].prompts.clone()),
    };
    let mut used: Vec<usize> = [r, l, s, p].into_iter().flatten().collect();
    used.sort_unstable();
    used.dedup();
    (merged, used)
}

/// Installs a download already written to `staged` in `packs` ([incoming_path]),
/// as the index named it (`versions`, `sha256`): checked in full, renamed into
/// place, read back, published ([module docs](self)). The staged file never
/// stays behind; on any failure the installed file and the data in use stay.
pub(crate) fn install(packs: &Path, staged: &Path, versions: Versions, sha256: &str) -> Result<Versions, Refused> {
    let _held = call_snap::data_lock();
    let res = install_held(packs, staged, versions, sha256);
    let _ = std::fs::remove_file(staged);
    res
}

fn install_held(packs: &Path, staged: &Path, versions: Versions, sha256: &str) -> Result<Versions, Refused> {
    let first = |i: Vec<Issue>| Refused::Bad(i.first().map(|i| i.to_string()).unwrap_or_default());
    let bytes = std::fs::read(staged).map_err(|e| Refused::Io(format!("cannot read the download: {e}")))?;
    if format!("{:x}", Sha256::digest(&bytes)) != sha256 {
        return Err(Refused::Bad("the checksum is not the one in the index".into()));
    }
    let update = read(bytes).map_err(first)?;
    if update.versions != versions {
        return Err(Refused::Bad("its versions are not the ones in the index".into()));
    }
    let newer = compare(update.versions, versions_in_use())?;

    // The parts the new download skips stay the ones on disk that have them:
    // the files still giving a part are kept, so a restart reads the same.
    let old = on_disk(packs);
    let mut list: Vec<&Update> = vec![&update];
    list.extend(old.iter().map(|o| &o.update));
    let (merged, used) = merge(&list);
    let keep_main = old.first().filter(|o| o.path.file_name().is_some_and(|n| n == FILE_NAME)).filter(|_| used.contains(&1));
    let mut kept_copy = None;
    if let Some(o) = keep_main {
        let to = packs.join(format!("{KEPT_PREFIX}{}{KEPT_SUFFIX}", &o.update.sha256[..16]));
        std::fs::copy(&o.path, &to).map_err(|e| Refused::Io(format!("cannot keep the installed pack: {e}")))?;
        kept_copy = Some(to);
    }
    if let Err(e) = put_on_disk(packs, staged, sha256) {
        if let Some(to) = kept_copy {
            let _ = std::fs::remove_file(to);
        }
        return Err(e);
    }
    for (i, o) in old.iter().enumerate() {
        if o.path.file_name().is_some_and(|n| n != FILE_NAME) && !used.contains(&(i + 1)) && kept_copy.as_ref() != Some(&o.path) {
            let _ = std::fs::remove_file(&o.path);
        }
    }
    let parts = Parts::of(Some(Arc::new(merged)));
    call_snap::publish(|s| parts.put(s));
    tracing::info!("data pack installed: newer than in use {}; not newer (kept as in use) {}", newer.list(versions, true), newer.list(versions, false));
    Ok(versions)
}

/// Renames `staged` over the installed file, reads it back and checks its
/// SHA-256; on any failure the file installed before is put back.
fn put_on_disk(packs: &Path, staged: &Path, sha256: &str) -> Result<(), Refused> {
    let file = packs.join(FILE_NAME);
    let previous = packs.join(format!("{PREVIOUS_PREFIX}{}-{}.vpk", std::process::id(), uuid::Uuid::new_v4().simple()));
    let had = match std::fs::rename(&file, &previous) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(Refused::Io(format!("cannot set the installed pack aside: {e}"))),
    };
    let put_back = |why: String| {
        let _ = std::fs::remove_file(&file);
        if had {
            let _ = std::fs::rename(&previous, &file);
        }
        Refused::Io(why)
    };
    if let Err(e) = std::fs::rename(staged, &file) {
        return Err(put_back(format!("cannot install the pack: {e}")));
    }
    match std::fs::read(&file) {
        Ok(b) if format!("{:x}", Sha256::digest(&b)) == sha256 => {}
        Ok(_) => return Err(put_back("the pack read back from the disk is not the one downloaded".into())),
        Err(e) => return Err(put_back(format!("cannot read the pack back: {e}"))),
    }
    if had {
        let _ = std::fs::remove_file(&previous);
    }
    Ok(())
}

/// Goes back to the built-in data: the download and the files 2.4 downloaded
/// are deleted, the language packs stay. The downloads (the installed file and
/// the kept ones) are first set aside; when one cannot be, the others are put
/// back and nothing changes, on disk or in use; the error is returned (also
/// when only a 2.4 file could not be deleted: the built-in data is in use then
/// all the same).
pub(crate) fn restore(packs: &Path) -> std::io::Result<()> {
    let _held = call_snap::data_lock();
    let gone = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    let mut names = vec![FILE_NAME.to_string()];
    if let Ok(d) = std::fs::read_dir(packs) {
        let mut kept: Vec<String> = d
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(KEPT_PREFIX))
            .collect();
        kept.sort();
        names.extend(kept);
    }
    let mut aside: Vec<(PathBuf, PathBuf)> = Vec::new();
    for name in names {
        let from = packs.join(&name);
        let to = packs.join(format!("{RESTORE_PREFIX}{name}"));
        // A folder in a download's place could be moved but never deleted.
        let moved = match std::fs::symlink_metadata(&from) {
            Ok(m) if m.is_dir() => Err(std::io::Error::new(std::io::ErrorKind::IsADirectory, format!("{name} is a folder"))),
            _ => std::fs::rename(&from, &to),
        };
        match moved {
            Ok(()) => aside.push((from, to)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                for (from, to) in aside.iter().rev() {
                    if let Err(back) = std::fs::rename(to, from) {
                        tracing::warn!("data pack restore: {} not put back ({back})", from.display());
                    }
                }
                return Err(e);
            }
        }
    }
    let mut legacy = Ok(());
    for f in LEGACY_FILES {
        if let Err(e) = gone(std::fs::remove_file(packs.join(f))) {
            legacy = Err(e);
        }
    }
    let parts = Parts::of(None);
    call_snap::publish(|s| parts.put(s));
    for (_, to) in &aside {
        // Left behind: start-up clears it ([tidy]).
        let _ = std::fs::remove_file(to);
    }
    legacy
}

#[cfg(test)]
pub(crate) mod testing {
    //! Downloads for the tests, built by bageo-packs' builder from the
    //! built-in data with changes.
    use super::*;
    use bageo_packs::prompts::{PromptText, PromptsPack};
    use bageo_packs::vpk;
    use serde_json::Value;

    /// What a test download is made of: the built-in data's files as JSON.
    pub(crate) struct Parts {
        pub(crate) regions: Value,
        pub(crate) locales: Value,
        pub(crate) scams: bageo_packs::ScamBundle,
        pub(crate) prompts: PromptsPack,
    }

    impl Parts {
        /// The built-in data, each part at `versions`.
        pub(crate) fn builtin_at(v: Versions) -> Self {
            let pack = crate::core_pack::builtin();
            let mut regions = crate::pack_docs::doc(pack, crate::pack_docs::REGION_PACK, bageo_packs::MAX_BUNDLE_BYTES).unwrap();
            regions["version"] = v.packs.into();
            let mut locales = crate::pack_docs::doc(pack, crate::pack_docs::LOCALES, bageo_packs::locales::MAX_LOCALES_BYTES).unwrap();
            locales["version"] = v.locales.into();
            let mut scams = crate::scam_db::builtin_bundle_for_test();
            scams.version = v.scams;
            scams.db["version"] = v.scams.into();
            let prompts = PromptsPack {
                format: bageo_packs::PROMPTS_FORMAT,
                version: v.prompts,
                built_at: "2026-12-04T00:00:00Z".into(),
                source_commit: "0123456789abcdef0123456789abcdef01234567".into(),
                langs: Default::default(),
            };
            Parts { regions, locales, scams, prompts }
        }

        /// A changed prompt text.
        pub(crate) fn text(mut self, lang: &str, key: &str, text: &str) -> Self {
            self.prompts.langs.entry(lang.to_string()).or_default().insert(key.to_string(), PromptText::One(text.to_string()));
            self
        }

        /// The pack's bytes, built as `packs build-update-vpk` builds them.
        pub(crate) fn build(&self) -> Vec<u8> {
            let dir = std::env::temp_dir().join(format!("bageo-update-parts-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("packs")).unwrap();
            for (file, v) in [("bageo-pack.json.gz", &self.regions), ("bageo-locales.json.gz", &self.locales)] {
                std::fs::write(dir.join("packs").join(file), vpk::gzip(&serde_json::to_vec(v).unwrap())).unwrap();
            }
            let book = crate::core_pack::builtin();
            let locked = |lang: &str, key: &str| crate::prompt_book::locked_for_test(book, &format!("{lang}/{key}"));
            let (input, _) = vpk::update::update_input(&dir, &self.scams, &self.prompts, &locked).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            vpk::build(&input).unwrap()
        }
    }

    /// Versions one newer than the built-in data in every part.
    pub(crate) fn next_versions() -> Versions {
        let b = builtin_versions();
        Versions { packs: b.packs + 1, locales: b.locales + 1, scams: b.scams + 1, prompts: b.prompts + 1 }
    }

    /// A pack with every part one newer than the built-in data.
    pub(crate) fn next() -> Vec<u8> {
        Parts::builtin_at(next_versions()).build()
    }

    /// A pack's input with `edit` applied to its tables before it is built.
    pub(crate) fn edited(parts: &Parts, edit: impl FnOnce(&mut Vec<(String, Vec<vpk::Row>)>)) -> Vec<u8> {
        let dir = std::env::temp_dir().join(format!("bageo-update-parts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("packs")).unwrap();
        for (file, v) in [("bageo-pack.json.gz", &parts.regions), ("bageo-locales.json.gz", &parts.locales)] {
            std::fs::write(dir.join("packs").join(file), vpk::gzip(&serde_json::to_vec(v).unwrap())).unwrap();
        }
        let (input, _) = vpk::update::update_input(&dir, &parts.scams, &parts.prompts, &|_: &str, _: &str| false).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let mut tables: Vec<(String, Vec<vpk::Row>)> = input.tables().map(|(n, r)| (n.to_string(), r.to_vec())).collect();
        edit(&mut tables);
        let mut out = vpk::PackInput::new();
        for (n, r) in tables {
            out.add_table(&n, r).unwrap();
        }
        vpk::build(&out).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_vpk_with_checklist_data_still_loads() {
        use bageo_packs::vpk;
        let versions = testing::next_versions();
        let mut parts = testing::Parts::builtin_at(versions);
        let places = parts.regions["place_habits"].as_array_mut().unwrap();
        let place = places.iter_mut().find_map(|region| region["types"]["restaurant"].as_object_mut()).unwrap();
        place.insert("checklist".into(), serde_json::json!({"schema": 1, "deposit": "sometimes"}));
        let bytes = testing::edited(&parts, |tables| {
            tables.push(("errand_items".into(), vec![vpk::Row {
                id: "party".into(),
                fields: vec![("value".into(), serde_json::json!({"role": "request"}))],
            }]));
        });
        let update = read(bytes).unwrap_or_else(|issues| panic!("{issues:?}"));
        assert_eq!(update.versions, versions);
        assert!(update.regions.is_some());
    }

    fn packs_tmp() -> PathBuf {
        let packs = std::env::temp_dir().join(format!("bageo-update-pack-{}", uuid::Uuid::new_v4())).join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        packs
    }

    fn names_in(packs: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(packs).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// "Restore" that cannot set one download aside puts back the ones it
    /// moved: the disk and the data in use stay as they were. Once it can,
    /// every download goes and the built-in data is in use.
    #[test]
    fn a_restore_that_cannot_set_a_download_aside_changes_nothing() {
        let packs = packs_tmp();
        let bytes = testing::next();
        let sha = format!("{:x}", Sha256::digest(&bytes));
        let staged = incoming_path(&packs);
        std::fs::write(&staged, &bytes).unwrap();
        assert_eq!(install(&packs, &staged, testing::next_versions(), &sha).unwrap(), testing::next_versions());
        let kept_name = format!("{KEPT_PREFIX}0123456789abcdef{KEPT_SUFFIX}");
        std::fs::copy(packs.join(FILE_NAME), packs.join(&kept_name)).unwrap();
        // The kept file's place aside is taken by a folder with something in it.
        let blocked = packs.join(format!("{RESTORE_PREFIX}{kept_name}"));
        std::fs::create_dir_all(blocked.join("in-the-way")).unwrap();
        let before = names_in(&packs);

        assert!(restore(&packs).is_err());
        assert_eq!(versions_in_use(), testing::next_versions(), "still the download");
        assert_eq!(names_in(&packs), before, "the installed file is put back");
        assert_eq!(std::fs::read(packs.join(FILE_NAME)).unwrap(), bytes);
        assert_eq!(load_from(&packs).map(|u| u.versions), Some(testing::next_versions()), "a restart reads the same");

        std::fs::remove_dir_all(&blocked).unwrap();
        restore(&packs).unwrap();
        assert_eq!(versions_in_use(), builtin_versions());
        assert!(names_in(&packs).is_empty(), "{:?}", names_in(&packs));
        let _ = std::fs::remove_dir_all(packs.parent().unwrap());
    }

    /// What a restore that never finished set aside is cleared at start-up, and
    /// the built-in data is used.
    #[test]
    fn start_up_clears_what_an_unfinished_restore_set_aside() {
        let packs = packs_tmp();
        let bytes = testing::next();
        std::fs::write(packs.join(format!("{RESTORE_PREFIX}{FILE_NAME}")), &bytes).unwrap();
        std::fs::write(packs.join(format!("{RESTORE_PREFIX}{KEPT_PREFIX}0123456789abcdef{KEPT_SUFFIX}")), &bytes).unwrap();
        assert!(load_from(&packs).is_none());
        assert!(names_in(&packs).is_empty(), "{:?}", names_in(&packs));
        let _ = std::fs::remove_dir_all(packs.parent().unwrap());
    }
}
