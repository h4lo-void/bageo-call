// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What Bageo remembers about update signatures ([crate::pack_update]): the
//! highest release number it has used for each index and for Bageo's own
//! signed release files ([PROGRAM]), and the newest key list
//! signed with an offline backup key ([bageo_packs::signing::KeyStatement]).
//!
//! Kept in [FILE] at the top of the data folder: never in a backup
//! ([crate::backup::item_of] leaves it out), so restoring one cannot lower a
//! number or bring a revoked key back, and "Restore the built-in version"
//! does not touch it either. Numbers only go up; a key list is replaced only
//! by a newer one, its revocations adding up. One change at a time.
//!
//! Only a missing file means nothing is remembered yet. A file that cannot
//! be read, or does not read as this file, stops every update check
//! ([TrustError]) and is left as it is: what it revoked cannot be known, so
//! nothing is trusted on a guess.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;

use bageo_packs::signing::{self, KeyStatement};
use serde::{Deserialize, Serialize};

/// The file, at the top of the data folder.
pub(crate) const FILE: &str = "update-trust.json";
/// The name Bageo's own signed SHA256SUMS.txt is counted under: its release
/// number is the version ([bageo_packs::signing::program_seq]), never mixed
/// with an index's.
pub(crate) const PROGRAM: &str = "bageo-program";
/// A larger file is not read.
const MAX_BYTES: u64 = 64 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

/// Why what is remembered cannot be used.
#[derive(Debug)]
pub(crate) enum TrustError {
    /// The file is there but cannot be read, or the change cannot be saved.
    Io(std::io::Error),
    /// The file does not read as this file (or is larger than it can be).
    Unreadable,
}

impl std::fmt::Display for TrustError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrustError::Io(e) => write!(f, "{FILE}: {e}"),
            TrustError::Unreadable => write!(f, "{FILE} does not read; no update is used until it does"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// Index file name: the highest release number used.
    #[serde(default)]
    seen: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keys: Option<SavedKeys>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedKeys {
    seq: u64,
    keys: Vec<String>,
    revoked: Vec<String>,
}

/// What is remembered, as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Trust {
    seen: BTreeMap<String, u64>,
    statement: Option<KeyStatement>,
}

impl Trust {
    /// The highest release number used for the index `name` (0: none yet).
    pub(crate) fn seen(&self, name: &str) -> u64 {
        self.seen.get(name).copied().unwrap_or(0)
    }

    /// Remembers release `seq` of the index `name`; a lower number changes nothing.
    pub(crate) fn see(&mut self, name: &str, seq: u64) {
        let v = self.seen.entry(name.to_string()).or_insert(0);
        *v = (*v).max(seq);
    }

    /// The key list kept.
    pub(crate) fn statement(&self) -> Option<&KeyStatement> {
        self.statement.as_ref()
    }

    /// Takes in a key list when it is newer than the one kept; true when it was.
    pub(crate) fn accept(&mut self, new: KeyStatement) -> bool {
        match signing::merge_statements(self.statement.as_ref(), new) {
            Some(merged) => {
                self.statement = Some(merged);
                true
            }
            None => false,
        }
    }

    /// None when a key in it is not a key.
    fn from_saved(s: Saved) -> Option<Trust> {
        let keys = |l: &[String]| l.iter().map(|k| signing::parse_public_key(k)).collect::<Option<Vec<_>>>();
        let statement = match s.keys {
            Some(k) => Some(KeyStatement { seq: k.seq, keys: keys(&k.keys)?, revoked: keys(&k.revoked)? }),
            None => None,
        };
        Some(Trust { seen: s.seen, statement })
    }

    fn to_saved(&self) -> Saved {
        let hex = |l: &[signing::PublicKey]| l.iter().map(|k| signing::to_hex(k)).collect::<Vec<_>>();
        let keys = self.statement.as_ref().map(|s| SavedKeys { seq: s.seq, keys: hex(&s.keys), revoked: hex(&s.revoked) });
        Saved { seen: self.seen.clone(), keys }
    }
}

/// What is remembered in `path`: nothing yet when there is no file; an
/// error when it is there but cannot be read or does not read (the file is
/// left as it is).
pub(crate) fn load(path: &Path) -> Result<Trust, TrustError> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read(path)
}

fn read(path: &Path) -> Result<Trust, TrustError> {
    use std::io::Read as _;
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Trust::default()),
        Err(e) => return Err(TrustError::Io(e)),
    };
    let mut bytes = Vec::new();
    std::io::Read::take(&mut file, MAX_BYTES + 1).read_to_end(&mut bytes).map_err(TrustError::Io)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(TrustError::Unreadable);
    }
    serde_json::from_slice::<Saved>(&bytes).ok().and_then(Trust::from_saved).ok_or(TrustError::Unreadable)
}

/// Runs `f` on what is remembered in `path` and saves it when it changed
/// (also when `f` reports a failure: a key list taken in stays). Err when
/// the file cannot be read or does not read (`f` is not run), or the change
/// cannot be saved.
pub(crate) fn update<R>(path: &Path, f: impl FnOnce(&mut Trust) -> R) -> Result<R, TrustError> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = read(path)?;
    let mut t = before.clone();
    let r = f(&mut t);
    if t != before {
        save(path, &t).map_err(TrustError::Io)?;
    }
    Ok(r)
}

/// Written to a temporary file and renamed into place in one step.
fn save(path: &Path, t: &Trust) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_vec_pretty(&t.to_saved()).map_err(std::io::Error::other)?;
    let tmp = path.with_file_name(format!(".{FILE}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&text)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::tmp;

    #[test]
    fn numbers_only_go_up_and_survive_a_reload() {
        let d = tmp();
        let path = d.0.join(FILE);
        assert_eq!(load(&path).unwrap(), Trust::default());
        update(&path, |t| t.see("bageo-pack-index.json", 2026120502)).unwrap();
        update(&path, |t| t.see("bageo-pack-index.json", 2026120401)).unwrap();
        update(&path, |t| t.see("bageo-voices-index.json", 2026120301)).unwrap();
        let t = load(&path).unwrap();
        assert_eq!(t.seen("bageo-pack-index.json"), 2026120502);
        assert_eq!(t.seen("bageo-voices-index.json"), 2026120301);
        assert_eq!(t.seen("bageo-extras-index.json"), 0);
        assert_eq!(t.seen(PROGRAM), 0);
        update(&path, |t| t.see(PROGRAM, 2_007_000)).unwrap();
        update(&path, |t| t.see(PROGRAM, 2_006_002)).unwrap();
        let t = load(&path).unwrap();
        assert_eq!(t.seen(PROGRAM), 2_007_000, "Bageo's own number only goes up too");
        assert_eq!(t.seen("bageo-pack-index.json"), 2026120502, "and stays apart from the indexes'");
        assert!(std::fs::read_dir(&d.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[test]
    fn a_key_list_is_kept_and_replaced_only_by_a_newer_one() {
        let d = tmp();
        let path = d.0.join(FILE);
        let k = |b: u8| [b; 32];
        let first = KeyStatement { seq: 2026120501, keys: vec![k(2)], revoked: vec![k(1)] };
        assert!(update(&path, |t| t.accept(first.clone())).unwrap());
        assert_eq!(load(&path).unwrap().statement(), Some(&first));
        assert!(!update(&path, |t| t.accept(KeyStatement { seq: 2026120401, keys: vec![k(1)], revoked: vec![] })).unwrap());
        assert!(update(&path, |t| t.accept(KeyStatement { seq: 2026120601, keys: vec![k(3)], revoked: vec![k(2)] })).unwrap());
        let kept = load(&path).unwrap();
        assert_eq!(kept.statement().unwrap().revoked, vec![k(1), k(2)]);
        assert_eq!(kept.statement().unwrap().keys, vec![k(3)]);
    }

    /// A file that does not read, a key in it that is not a key, one larger
    /// than it can be: an error, the file left exactly as it was, nothing run.
    #[test]
    fn a_file_that_does_not_read_stops_and_is_left_alone() {
        let d = tmp();
        let path = d.0.join(FILE);
        let not_a_key = br#"{"seen":{},"keys":{"seq":2026120501,"keys":[],"revoked":["zz"]}}"#.to_vec();
        for (what, body) in [("not JSON", b"{not json".to_vec()), ("not a key", not_a_key), ("too large", vec![b' '; MAX_BYTES as usize + 1])] {
            std::fs::write(&path, &body).unwrap();
            assert!(matches!(load(&path), Err(TrustError::Unreadable)), "{what}");
            let mut ran = false;
            assert!(matches!(update(&path, |t| { ran = true; t.see("bageo-pack-index.json", 2026120501) }), Err(TrustError::Unreadable)), "{what}");
            assert!(!ran, "{what}");
            assert_eq!(std::fs::read(&path).unwrap(), body, "{what}: left as it was");
            assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1, "{what}: nothing set aside or written");
        }
    }

    /// Something there that cannot be read (here a folder in its place): an
    /// I/O error, nothing renamed or written over.
    #[test]
    fn a_file_that_cannot_be_read_stops_and_is_left_alone() {
        let d = tmp();
        let path = d.0.join(FILE);
        std::fs::create_dir(&path).unwrap();
        assert!(matches!(load(&path), Err(TrustError::Io(_))));
        assert!(matches!(update(&path, |t| t.see("bageo-pack-index.json", 2026120501)), Err(TrustError::Io(_))));
        assert!(path.is_dir());
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
    }

    #[test]
    fn never_in_a_backup() {
        assert_eq!(crate::backup::item_of(FILE), None);
        assert_eq!(crate::backup::item_of(&format!("config/{FILE}")), Some("settings"), "which is why it is not kept in config/");
    }
}
