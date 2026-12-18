// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Check for updates" of the call data: the console's button downloads a
//! newer data pack (bageo-update.vpk, [crate::update_pack]) from the public
//! bageo-packs releases on GitHub, checks it and installs it for the next
//! call. When the console or the app opens, Bageo looks for updates at most
//! once an hour and downloads only the small indexes ([crate::updates]); never
//! in the background, never on a schedule, and nothing is installed until the
//! owner says so. Nothing is sent but the downloads.
//!
//! The rules, each with its test below:
//! - Only the release's own files: the index at [RELEASES]/latest/download/
//!   and the pack its `core_vpk` entry names (a plain file name) in the same
//!   release. The address is fixed in the program; nothing in the settings or
//!   environment changes it.
//! - Each [Source] is one repository: the data ([Source::official],
//!   bageo-packs) or Bageo itself ([Source::program], bageo-call, only the
//!   latest release's version). On github.com a download stays inside its
//!   own repository's releases, so neither can fetch the other's files, and
//!   the program's has no index key: only its SHA256SUMS.txt is checked,
//!   with the program's own keys ([PROGRAM_KEYS], [crate::update_program]).
//! - Every index is signed: right after it comes in, before it is read, its
//!   `<index>.sig2` from the same release (at most
//!   [signing::MAX_SIG2_BYTES], same hosts and redirects) must be an Ed25519
//!   signature of that index under its own file name, with its release
//!   number, signing time and expiry ([bageo_packs::signing::Stamp]), by a
//!   trusted key: one of [PUBLIC_KEYS], written into the program, or one a
//!   key list adds, less the ones [REVOKED_KEYS] or a key list revoke. No
//!   signature, a wrong one, or no key at all: the whole check fails, nothing
//!   else is downloaded, and what is in use stays. The plain `<index>.sig`
//!   older Bageo versions read is not used. This holds for the data pack's
//!   and the extra languages' indexes. Files already on
//!   disk are read at start-up as before, without a check over the network.
//! - An index past its expiry is not used ("stale": try again later or
//!   update Bageo). One whose release number is lower than the highest this
//!   Bageo has used for that index, or later than tomorrow, is refused. The
//!   highest numbers are kept outside backups ([crate::update_trust]).
//! - With the two backup keys in the program ([BACKUP_KEYS]), every check
//!   first asks the same release for the key list ([signing::KEYS_FILE] and
//!   its `.sig`): signed with both backup keys, it revokes index or backup
//!   keys and names replacement index keys. None in the release: the kept
//!   one stays in force; a newer one replaces it, revocations adding up; one
//!   that does not check out fails the check. What is kept cannot be read or
//!   does not read: no update is used.
//! - Redirects are followed by hand, at most [MAX_HOPS]: every address must be
//!   https on the default port, without a user name, on one of [HOSTS]; on
//!   github.com only under the source's own repository's releases ([hop_allowed]).
//! - The index may be [MAX_INDEX_BYTES], the pack what the index says and at
//!   most [crate::update_pack::MAX_BYTES], counted as it comes in; 10 s to
//!   connect, 60 s for the whole check. The pack's size and SHA-256 must
//!   match the index.
//! - An index without a `core_vpk` entry (or with a broken one) has nothing
//!   for this Bageo: up to date. The files it lists for Bageo 2.4 are not
//!   downloaded.
//! - A format newer than this Bageo reads, or a newer min_bageo: "update Bageo
//!   first". Versions with no part newer than the one in use: nothing is
//!   downloaded. Otherwise the newer parts are taken and the older or equal
//!   ones skipped (the data in use stays for them).
//! - The pack is written to the packs folder's temporary file, checked in full
//!   ([crate::update_pack::install]), renamed into place, read back and only
//!   then used. A failure, a cut connection or a stop leaves no file behind
//!   and the data in use as it was; start-up clears one left by a crash.
//! - One check at a time, in a task of its own; a call already going keeps
//!   its data, the next call uses the new one.
//! - "Restore the built-in version" deletes the download (and the files Bageo
//!   2.4 downloaded); it fails when the download cannot be deleted.
//!
//! The extra languages ([crate::extras]) come from the same releases through
//! the same pieces: [Source], [open], [fetch_index], [download_checked] and
//! [Staged].

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bageo_packs::signing::{self, KeyStatement, PublicKey, SigError, SIG2_SUFFIX, SIG_SUFFIX};
use bageo_packs::{parse_index, Issue, FORMAT};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::calls_http::{api_error, token_ok_parts, unauthorized, CallsState, TokenQuery};
use crate::update_pack::{self, Refused, Versions};
use crate::{locales_store, packs_store};

/// The public data repository on github.com.
const REPO_PATH: &str = "/h4lo-void/bageo-packs";
/// Its releases; the index is in the latest one.
const RELEASES: &str = "https://github.com/h4lo-void/bageo-packs/releases";
/// Bageo's own repository on github.com.
const PROGRAM_REPO_PATH: &str = "/h4lo-void/bageo-call";
/// Its releases: the latest one says which Bageo is the newest.
pub(crate) const PROGRAM_RELEASES: &str = "https://github.com/h4lo-void/bageo-call/releases";
const INDEX_NAME: &str = "bageo-pack-index.json";
/// The Ed25519 keys a release index may be signed with
/// ([bageo_packs::signing::public_key], 64 hex characters each): at most two,
/// so a new key can come in before the old one goes. Empty: every update is
/// refused. Settings and the environment cannot change them.
const PUBLIC_KEYS: &[PublicKey] = &[signing::public_key("86f842aca217cc49da26ce0aac8d08c54ff9ed03b66cda87002c529503504adc")];
const _: () = assert!(PUBLIC_KEYS.len() <= 2, "at most two update keys");
/// Keys never trusted again, even when listed above or in a key list: a key
/// known to have leaked moves here from [PUBLIC_KEYS] or [BACKUP_KEYS] in the
/// next Bageo. Every key a key list revokes must be added here in the next
/// Bageo too: a new install, or one that never saw the list, knows only this.
const REVOKED_KEYS: &[PublicKey] = &[];
/// The two offline backup keys: both together sign the key list that revokes
/// a leaked key and names its replacement ([signing::KEY_LIST_SIGNERS]),
/// never an index. Each is kept on its own hardware token, held apart. Without
/// them no key list is asked for or used, and a release build stops
/// ([RELEASE_BUILD]).
const BACKUP_KEYS: &[PublicKey] = &[
    signing::public_key("60a64b76c9751e4e844da10338427d391e6b5429f6151ca5b5f83a483a7dff7d"),
    signing::public_key("60af6a683b44195b2b4387ca4c0954174a897c1ea17bd8534884335258e02dab"),
];
const _: () = assert!(BACKUP_KEYS.len() <= 2, "at most two backup keys");
/// A build to publish: `BAGEO_RELEASE_BUILD=1` at build time, as the release
/// workflow sets on a tag and the Docker workflow when it pushes an image.
/// Such a build needs both backup keys, so no published Bageo ships without
/// a way to revoke a leaked key. Other builds (CI, tests, by hand) do not.
const RELEASE_BUILD: bool = is_one(option_env!("BAGEO_RELEASE_BUILD"));
const _: () = assert!(
    !RELEASE_BUILD || BACKUP_KEYS.len() == signing::KEY_LIST_SIGNERS,
    "a release build needs the two backup public keys in BACKUP_KEYS (crates/agent/src/pack_update.rs)"
);
// Two different backup keys, neither an update key nor a revoked one: the
// same key pasted twice would leave no key list that can ever be accepted,
// and an update key among them would leak with it.
const _: () = assert!(backup_keys_apart(), "the backup keys must differ from each other and from the update and revoked keys");

const fn same_key(a: &PublicKey, b: &PublicKey) -> bool {
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn in_keys(k: &PublicKey, keys: &[PublicKey]) -> bool {
    let mut i = 0;
    while i < keys.len() {
        if same_key(k, &keys[i]) {
            return true;
        }
        i += 1;
    }
    false
}

const fn backup_keys_apart() -> bool {
    let mut i = 0;
    while i < BACKUP_KEYS.len() {
        let k = &BACKUP_KEYS[i];
        if in_keys(k, PUBLIC_KEYS) || in_keys(k, REVOKED_KEYS) {
            return false;
        }
        let mut j = i + 1;
        while j < BACKUP_KEYS.len() {
            if same_key(k, &BACKUP_KEYS[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// The Ed25519 keys Bageo's own release may sign its SHA256SUMS.txt with
/// ([bageo_packs::signing::sign_program_file]; `packs new-signing-key` prints
/// one, 64 hex characters, written in with [signing::public_key]): at most
/// two, never one of the data's or the backup keys. Empty (none made yet):
/// Bageo never updates itself, it only links to the release
/// ([crate::update_program]). A key list's revocations hold for them too.
pub(crate) const PROGRAM_KEYS: &[PublicKey] = &[signing::public_key("62ccb4b50dac32b81965d4cbd93b967d0054a04a7106151d6f8187a33ac5881d")];
const _: () = assert!(PROGRAM_KEYS.len() <= 2, "at most two program keys");
const _: () = assert!(program_keys_apart(), "a program key must not be a data, backup or revoked key");

const fn program_keys_apart() -> bool {
    let mut i = 0;
    while i < PROGRAM_KEYS.len() {
        let k = &PROGRAM_KEYS[i];
        if in_keys(k, PUBLIC_KEYS) || in_keys(k, BACKUP_KEYS) || in_keys(k, REVOKED_KEYS) {
            return false;
        }
        i += 1;
    }
    true
}

/// A build for trying the program update end to end on a test computer:
/// `BAGEO_UPDATE_TESTSERVER=http://<host>:<port>` and
/// `BAGEO_UPDATE_TESTSERVER_KEY=<public key>` at build time make
/// [Source::program] read that server's releases (plain http allowed), signed
/// with that key alone. A release build with either stops ([RELEASE_BUILD]).
const TEST_SERVER: Option<&str> = option_env!("BAGEO_UPDATE_TESTSERVER");
const TEST_SERVER_KEY: Option<PublicKey> = match option_env!("BAGEO_UPDATE_TESTSERVER_KEY") {
    Some(hex) => Some(signing::public_key(hex)),
    None => None,
};
const _: () = assert!(
    !RELEASE_BUILD || (TEST_SERVER.is_none() && TEST_SERVER_KEY.is_none()),
    "BAGEO_UPDATE_TESTSERVER is for test builds only; a release build cannot have it"
);
const _: () = assert!(TEST_SERVER.is_none() == TEST_SERVER_KEY.is_none(), "set BAGEO_UPDATE_TESTSERVER and BAGEO_UPDATE_TESTSERVER_KEY together");

/// The value is exactly "1".
const fn is_one(v: Option<&str>) -> bool {
    match v {
        Some(s) => {
            let b = s.as_bytes();
            b.len() == 1 && b[0] == b'1'
        }
        None => false,
    }
}
/// The only hosts a download may go through: GitHub and its release downloads.
const HOSTS: [&str; 3] = ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// Redirects followed for one file.
const MAX_HOPS: usize = 5;
const MAX_INDEX_BYTES: u64 = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);
const BAGEO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How a check ended; [Outcome::code] is what the console shows (pk_r_<code>).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    UpToDate,
    /// Installed; the next call uses it. The region data's version.
    Updated(u64),
    /// No connection, a time-out, or GitHub did not answer: try again later.
    Offline,
    /// The download was refused (address, size, checksum or content).
    BadPack,
    /// The pack needs a newer Bageo.
    UpdateBageo,
    /// The latest index is past its expiry: try again later or update Bageo.
    Stale,
    /// The pack could not be saved on this computer.
    Io,
    /// Another check or a restore is running.
    Busy,
}

impl Outcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Outcome::UpToDate => "up_to_date",
            Outcome::Updated(_) => "updated",
            Outcome::Offline => "offline",
            Outcome::BadPack => "bad_pack",
            Outcome::UpdateBageo => "update_bageo",
            Outcome::Stale => "stale",
            Outcome::Io => "io",
            Outcome::Busy => "busy",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Fail {
    UpToDate,
    Offline(String),
    Bad(String),
    UpdateBageo(String),
    /// The index is past its expiry.
    Stale(String),
    Io(String),
}

impl Fail {
    fn outcome(&self) -> Outcome {
        match self {
            Fail::UpToDate => Outcome::UpToDate,
            Fail::Offline(_) => Outcome::Offline,
            Fail::Bad(_) => Outcome::BadPack,
            Fail::UpdateBageo(_) => Outcome::UpdateBageo,
            Fail::Stale(_) => Outcome::Stale,
            Fail::Io(_) => Outcome::Io,
        }
    }

    pub(crate) fn detail(&self) -> &str {
        match self {
            Fail::UpToDate => "up to date",
            Fail::Offline(s) | Fail::Bad(s) | Fail::UpdateBageo(s) | Fail::Stale(s) | Fail::Io(s) => s,
        }
    }
}

pub(crate) fn bad(s: impl Into<String>) -> Fail {
    Fail::Bad(s.into())
}

pub(crate) fn offline(e: reqwest::Error) -> Fail {
    Fail::Offline(e.to_string())
}

fn first_issue(issues: &[Issue]) -> String {
    issues.first().map(|i| i.to_string()).unwrap_or_default()
}


/// An address a download may go to: https on the default port, no user name,
/// a host of [HOSTS] exactly as written (the parser has already lower-cased
/// it and turned other scripts into xn--), and on github.com only the
/// releases of the repository at `repo` (`/owner/name`).
fn hop_allowed(u: &Url, repo: &str) -> bool {
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() || u.port().is_some() {
        return false;
    }
    let Some(Host::Domain(host)) = u.host() else { return false };
    if !HOSTS.contains(&host) {
        return false;
    }
    host != "github.com" || u.path().starts_with(&format!("{repo}/releases/"))
}

/// The repository a [Source] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Repo {
    /// bageo-packs: the data and the extra languages.
    Packs,
    /// bageo-call: Bageo itself.
    Program,
}

impl Repo {
    fn path(self) -> &'static str {
        match self {
            Repo::Packs => REPO_PATH,
            Repo::Program => PROGRAM_REPO_PATH,
        }
    }
}

/// Where the index and the bundle come from.
pub(crate) struct Source {
    repo: Repo,
    releases: String,
    /// A test build's own server for Bageo's releases ([TEST_SERVER]): its
    /// scheme, host and port.
    test_server: Option<Url>,
    /// Tests: the keys the local server's program files are signed with.
    #[cfg(test)]
    test_program_keys: Vec<PublicKey>,
    /// Tests: the local server that plays GitHub (plain http on 127.0.0.1).
    #[cfg(test)]
    test_port: Option<u16>,
    /// Tests: the keys the local server's indexes are signed with.
    #[cfg(test)]
    test_keys: Vec<PublicKey>,
    /// Tests: the backup keys and the revoked keys in place of the program's.
    #[cfg(test)]
    test_backup_keys: Vec<PublicKey>,
    #[cfg(test)]
    test_revoked: Vec<PublicKey>,
    /// Tests: where the highest release numbers are kept.
    #[cfg(test)]
    test_trust: Option<PathBuf>,
}

impl Source {
    /// The data's releases (bageo-packs).
    pub(crate) fn official() -> Self {
        Self::of(Repo::Packs, RELEASES)
    }

    /// Bageo's own releases (bageo-call): which version is the latest, and
    /// its SHA256SUMS.txt signed with a program key ([PROGRAM_KEYS]). No
    /// index key: no index from here is ever used. A test build reads its
    /// own server instead ([TEST_SERVER]).
    pub(crate) fn program() -> Self {
        if let Some(server) = TEST_SERVER.and_then(|s| Url::parse(s).ok()) {
            let releases = format!("{}{PROGRAM_REPO_PATH}/releases", server.origin().ascii_serialization());
            return Source { test_server: Some(server), ..Self::of(Repo::Program, &releases) };
        }
        Self::of(Repo::Program, PROGRAM_RELEASES)
    }

    fn of(repo: Repo, releases: &str) -> Self {
        Source {
            repo,
            releases: releases.to_string(),
            test_server: None,
            #[cfg(test)]
            test_program_keys: Vec::new(),
            #[cfg(test)]
            test_port: None,
            #[cfg(test)]
            test_keys: Vec::new(),
            #[cfg(test)]
            test_backup_keys: Vec::new(),
            #[cfg(test)]
            test_revoked: Vec::new(),
            #[cfg(test)]
            test_trust: None,
        }
    }

    /// The local server, its indexes signed with the tests' own key.
    #[cfg(test)]
    pub(crate) fn local(port: u16) -> Self {
        Source {
            repo: Repo::Packs,
            releases: format!("http://127.0.0.1:{port}{REPO_PATH}/releases"),
            test_server: None,
            test_program_keys: Vec::new(),
            test_port: Some(port),
            test_keys: vec![tests::test_key().public],
            test_backup_keys: Vec::new(),
            test_revoked: Vec::new(),
            test_trust: None,
        }
    }

    /// The local server as Bageo's own releases.
    #[cfg(test)]
    pub(crate) fn local_program(port: u16) -> Self {
        Source {
            repo: Repo::Program,
            releases: format!("http://127.0.0.1:{port}{PROGRAM_REPO_PATH}/releases"),
            ..Self::local(port)
        }
    }

    /// The local server, trusting these keys instead.
    #[cfg(test)]
    pub(crate) fn with_keys(mut self, keys: Vec<PublicKey>) -> Self {
        self.test_keys = keys;
        self
    }

    /// The local server, its program files signed with these keys.
    #[cfg(test)]
    pub(crate) fn with_program_keys(mut self, keys: Vec<PublicKey>) -> Self {
        self.test_program_keys = keys;
        self
    }

    /// The keys a program file's signature may be made with: [PROGRAM_KEYS]
    /// (a test build's: its server's key alone), less the ones the program or
    /// the kept key list revoke. None for the data's releases. A key list
    /// never adds a program key.
    pub(crate) fn program_keys(&self, statement: Option<&KeyStatement>) -> Vec<PublicKey> {
        if self.repo != Repo::Program {
            return Vec::new();
        }
        #[cfg(test)]
        let built_in: Vec<PublicKey> = if self.test_port.is_some() { self.test_program_keys.clone() } else { PROGRAM_KEYS.to_vec() };
        #[cfg(not(test))]
        let built_in: Vec<PublicKey> = match (&self.test_server, TEST_SERVER_KEY) {
            (Some(_), Some(k)) => vec![k],
            _ => PROGRAM_KEYS.to_vec(),
        };
        let revoked_by_list = statement.map(|s| s.revoked.as_slice()).unwrap_or_default();
        built_in.into_iter().filter(|k| !self.revoked().contains(k) && !revoked_by_list.contains(k)).collect()
    }

    /// The data's releases ([Source::official]), where the key list lives; a
    /// test's local server plays them, keeping the same keys and trust file.
    fn key_list_source(&self) -> Source {
        #[cfg(test)]
        {
            if let Some(port) = self.test_port {
                return Source { test_backup_keys: self.test_backup_keys.clone(), test_revoked: self.test_revoked.clone(), test_trust: self.test_trust.clone(), ..Source::local(port) };
            }
        }
        Source::official()
    }

    /// The program's [Source::trust_path].
    pub(crate) fn trust_file(&self) -> PathBuf {
        self.trust_path()
    }

    /// Bageo's own releases.
    pub(crate) fn is_program(&self) -> bool {
        self.repo == Repo::Program
    }

    /// The local server, with these backup keys and revoked keys.
    #[cfg(test)]
    pub(crate) fn with_backup(mut self, backup: Vec<PublicKey>, revoked: Vec<PublicKey>) -> Self {
        self.test_backup_keys = backup;
        self.test_revoked = revoked;
        self
    }

    /// The local server, keeping release numbers and key lists in `path`.
    #[cfg(test)]
    pub(crate) fn with_trust(mut self, path: PathBuf) -> Self {
        self.test_trust = Some(path);
        self
    }

    /// The keys an index's signature may be made with, as built in. None for
    /// Bageo's own releases: the data's keys never vouch for a program file.
    fn keys(&self) -> &[PublicKey] {
        if self.repo == Repo::Program {
            return &[];
        }
        #[cfg(test)]
        {
            if self.test_port.is_some() {
                return &self.test_keys;
            }
        }
        PUBLIC_KEYS
    }

    /// The keys never trusted.
    fn revoked(&self) -> &[PublicKey] {
        #[cfg(test)]
        {
            if self.test_port.is_some() {
                return &self.test_revoked;
            }
        }
        REVOKED_KEYS
    }

    /// The backup keys a key list may be signed with, less the ones the
    /// program or the kept key list revoke.
    fn backup_keys(&self, statement: Option<&KeyStatement>) -> Vec<PublicKey> {
        if self.repo == Repo::Program {
            return Vec::new();
        }
        #[cfg(test)]
        let all: &[PublicKey] = if self.test_port.is_some() { &self.test_backup_keys } else { BACKUP_KEYS };
        #[cfg(not(test))]
        let all = BACKUP_KEYS;
        signing::usable_backup_keys(all, statement, self.revoked())
    }

    /// The keys an index's signature may be made with, given the key list kept.
    fn trusted(&self, statement: Option<&KeyStatement>) -> Vec<PublicKey> {
        signing::trusted_keys(self.keys(), statement, self.revoked())
    }

    /// Where the highest release numbers and the key list are kept.
    fn trust_path(&self) -> PathBuf {
        #[cfg(test)]
        {
            if let Some(p) = &self.test_trust {
                return p.clone();
            }
        }
        crate::packs_store::data_dir().join(crate::update_trust::FILE)
    }

    fn index_url(&self) -> String {
        self.index_url_named(INDEX_NAME)
    }

    /// The index file `name` in the latest release.
    pub(crate) fn index_url_named(&self, name: &str) -> String {
        format!("{}/latest/download/{name}", self.releases)
    }

    fn may_visit(&self, u: &Url) -> bool {
        #[cfg(test)]
        {
            if let Some(port) = self.test_port {
                if u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() == Some(port) && u.username().is_empty() && u.password().is_none() {
                    return true;
                }
            }
        }
        if let Some(server) = &self.test_server {
            let path_ok = u.path().starts_with(&format!("{}/releases/", self.repo.path()));
            return u.origin() == server.origin() && u.username().is_empty() && u.password().is_none() && path_ok;
        }
        hop_allowed(u, self.repo.path())
    }

    /// The address of `file` in the release the index `index_name` came from
    /// (the tag its latest/ link led to), else in the latest one. None when
    /// `file` is not a plain file name.
    pub(crate) fn release_file_url(&self, hops: &[Url], index_name: &str, file: &str) -> Option<Url> {
        if !plain_file_name(file) {
            return None;
        }
        let prefix = format!("{}/download/", self.releases);
        let suffix = format!("/{index_name}");
        let base = hops
            .iter()
            .rev()
            .find_map(|u| {
                if u.query().is_some() || u.fragment().is_some() {
                    return None;
                }
                let tag = u.as_str().strip_prefix(&prefix)?.strip_suffix(&suffix)?;
                (!tag.is_empty() && !tag.contains('/')).then(|| format!("{prefix}{tag}/"))
            })
            .unwrap_or_else(|| format!("{}/latest/download/", self.releases));
        Url::parse(&format!("{base}{file}")).ok()
    }
}

/// A file name in the release, never a path or an address.
fn plain_file_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The x.y.z of a version; what follows a '-' or '+' (-beta, -rc.1, +build)
/// is left out.
fn version_parts(s: &str) -> Option<(u32, u32, u32)> {
    let core = s.trim().split(['-', '+']).next().unwrap_or("");
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    let v = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(v)
}

/// Version have is at least need, by their x.y.z numbers.
pub(crate) fn version_at_least(have: &str, need: &str) -> bool {
    matches!((version_parts(have), version_parts(need)), (Some(have), Some(need)) if have >= need)
}

/// This Bageo is at least min (x.y.z).
pub(crate) fn bageo_at_least(min: &str) -> bool {
    version_at_least(BAGEO_VERSION, min)
}

fn client() -> reqwest::Result<reqwest::Client> {
    client_with(TOTAL_TIMEOUT)
}

/// The HTTP client of a download: redirects by hand, https only (outside
/// tests), `total` for the whole of one request.
pub(crate) fn client_with(total: Duration) -> reqwest::Result<reqwest::Client> {
    let b = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(total)
        .user_agent(concat!("Bageo/", env!("CARGO_PKG_VERSION")))
        .https_only(!cfg!(test) && TEST_SERVER.is_none());
    #[cfg(test)]
    let b = b.no_proxy();
    b.build()
}

/// Asks for url, following redirects by hand; every address is checked before
/// it is asked. Returns the answer and the addresses asked.
pub(crate) async fn open(client: &reqwest::Client, src: &Source, start: Url) -> Result<(reqwest::Response, Vec<Url>), Fail> {
    let mut url = start;
    let mut hops = Vec::new();
    for followed in 0..=MAX_HOPS {
        if !src.may_visit(&url) {
            return Err(bad(format!("refused the address on {}", url.host_str().unwrap_or("?"))));
        }
        let resp = client.get(url.clone()).send().await.map_err(offline)?;
        hops.push(url.clone());
        let status = resp.status();
        if status.is_redirection() {
            if followed == MAX_HOPS {
                return Err(bad(format!("more than {MAX_HOPS} redirects")));
            }
            let to = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(|| bad("a redirect without an address"))?;
            url = url.join(to).map_err(|e| bad(format!("a redirect to a bad address: {e}")))?;
            continue;
        }
        if status != reqwest::StatusCode::OK {
            return Err(Fail::Offline(format!("HTTP {status}")));
        }
        return Ok((resp, hops));
    }
    Err(bad(format!("more than {MAX_HOPS} redirects")))
}

/// Reads a body, at most cap bytes (a longer one is cut off and refused).
pub(crate) async fn read_capped(resp: &mut reqwest::Response, cap: u64, mut each: impl FnMut(&[u8]) -> Result<(), Fail>) -> Result<u64, Fail> {
    if resp.content_length().is_some_and(|n| n > cap) {
        return Err(bad(format!("larger than {cap} bytes")));
    }
    let mut n: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(offline)? {
        n += chunk.len() as u64;
        if n > cap {
            return Err(bad(format!("larger than {cap} bytes")));
        }
        each(&chunk)?;
    }
    Ok(n)
}

/// The index file `name` of the latest release, at most `cap` bytes, as text;
/// and the addresses asked on the way (they tell which release it is in).
/// Refused unless its stamped signature checks out with a trusted key
/// ([Source::trusted]), it has not expired and its release number is not
/// lower than the highest one used for it, which it then becomes. With no
/// key at all nothing is asked.
pub(crate) async fn fetch_index(client: &reqwest::Client, src: &Source, name: &str, cap: u64) -> Result<(String, Vec<Url>), Fail> {
    let trust_path = src.trust_path();
    let kept = crate::update_trust::load(&trust_path).map_err(trust_fail)?;
    let backup = src.backup_keys(kept.statement());
    let lists = backup.len() >= signing::KEY_LIST_SIGNERS;
    if src.trusted(kept.statement()).is_empty() && !lists {
        return Err(bad(format!("{name}: {}", SigError::NoKey)));
    }
    let url = Url::parse(&src.index_url_named(name)).map_err(|e| bad(e.to_string()))?;
    let (mut resp, hops) = open(client, src, url).await?;
    let mut raw = Vec::new();
    read_capped(&mut resp, cap, |c| {
        raw.extend_from_slice(c);
        Ok(())
    })
    .await?;
    let statement = if lists { fetch_key_statement(client, src, &hops, name, &backup).await? } else { None };
    let sig = fetch_release_file(client, src, &hops, name, &format!("{name}{SIG2_SUFFIX}"), signing::MAX_SIG2_BYTES)
        .await?
        .ok_or_else(|| bad(format!("{name}: the release has no signature")))?;
    let now = bageo_packs::util::now_secs();
    let checked = crate::update_trust::update(&trust_path, |t| -> Result<(), Fail> {
        if let Some(st) = statement {
            if t.accept(st) {
                tracing::warn!("update check: a new key list from the backup key is in force");
            }
        }
        let stamp = signing::verify_index_v2(name, &raw, &sig, &src.trusted(t.statement())).map_err(|e| bad(format!("{name}: {e}")))?;
        signing::check_stamp(&stamp, now, t.seen(name)).map_err(|e| match e {
            SigError::Expired => Fail::Stale(format!("{name}: {e} (release {})", stamp.seq)),
            e => bad(format!("{name}: {e} (release {}, highest used {})", stamp.seq, t.seen(name))),
        })?;
        t.see(name, stamp.seq);
        Ok(())
    });
    checked.map_err(trust_fail)??;
    let text = String::from_utf8(raw).map_err(|_| bad("the index is not UTF-8 text"))?;
    Ok((text, hops))
}

/// What is remembered cannot be read (an I/O failure) or does not read (a
/// refusal): no update is used either way.
fn trust_fail(e: crate::update_trust::TrustError) -> Fail {
    match e {
        crate::update_trust::TrustError::Io(_) => Fail::Io(e.to_string()),
        crate::update_trust::TrustError::Unreadable => bad(e.to_string()),
    }
}

/// The file `file` of the release the index `index_name` came from (`hops`),
/// at most `cap` bytes; None when the release has no such file.
pub(crate) async fn fetch_release_file(client: &reqwest::Client, src: &Source, hops: &[Url], index_name: &str, file: &str, cap: u64) -> Result<Option<Vec<u8>>, Fail> {
    let url = src.release_file_url(hops, index_name, file).ok_or_else(|| bad(format!("{file}: not a file name")))?;
    let not_found = format!("HTTP {}", reqwest::StatusCode::NOT_FOUND);
    let mut resp = match open(client, src, url).await {
        Ok((resp, _)) => resp,
        Err(Fail::Offline(s)) if s == not_found => return Ok(None),
        Err(f) => return Err(f),
    };
    let mut body = Vec::new();
    read_capped(&mut resp, cap, |c| {
        body.extend_from_slice(c);
        Ok(())
    })
    .await
    .map_err(|f| match f {
        Fail::Bad(s) => bad(format!("{file} is {s}")),
        f => f,
    })?;
    Ok(Some(body))
}

/// The key list of the release the index `index_name` came from, checked
/// with the backup keys: None when the release has none.
async fn fetch_key_statement(client: &reqwest::Client, src: &Source, hops: &[Url], index_name: &str, backup: &[PublicKey]) -> Result<Option<KeyStatement>, Fail> {
    let Some(body) = fetch_release_file(client, src, hops, index_name, signing::KEYS_FILE, signing::MAX_KEYS_BYTES).await? else {
        return Ok(None);
    };
    let sig_name = format!("{}{SIG_SUFFIX}", signing::KEYS_FILE);
    let sig = fetch_release_file(client, src, hops, index_name, &sig_name, signing::MAX_KEYS_SIG_BYTES)
        .await?
        .ok_or_else(|| bad(format!("{}: the release has no signature for it", signing::KEYS_FILE)))?;
    let st = signing::verify_key_statement(&body, &sig, backup).map_err(|e| bad(format!("{}: {e}", signing::KEYS_FILE)))?;
    bageo_packs::util::data_version(st.seq, bageo_packs::util::now_days()).map_err(|e| bad(format!("{}: {e}", signing::KEYS_FILE)))?;
    Ok(Some(st))
}

/// Before a program update: the data's latest key list, checked with the
/// backup keys and taken into the trust file as an index check does, so a
/// program key it revokes is refused now, not only after the next data check.
/// No list in the release (404) changes nothing; a list that does not verify
/// or cannot be fetched is a failure. Without both backup keys no list exists.
pub(crate) async fn refresh_key_list(client: &reqwest::Client, program: &Source) -> Result<(), Fail> {
    let packs = program.key_list_source();
    let trust_path = packs.trust_path();
    let kept = crate::update_trust::load(&trust_path).map_err(trust_fail)?;
    let backup = packs.backup_keys(kept.statement());
    if backup.len() < signing::KEY_LIST_SIGNERS {
        return Ok(());
    }
    let Some(st) = fetch_key_statement(client, &packs, &[], INDEX_NAME, &backup).await? else {
        return Ok(());
    };
    crate::update_trust::update(&trust_path, |t| {
        if t.accept(st) {
            tracing::warn!("update check: a new key list from the backup key is in force");
        }
    })
    .map_err(trust_fail)
}

/// Downloads `url` into `staged`: it must be exactly `bytes` long with the
/// SHA-256 `sha256` (lowercase hex), counted and hashed as it comes in.
pub(crate) async fn download_checked(client: &reqwest::Client, src: &Source, url: Url, bytes: u64, sha256: &str, staged: &mut Staged) -> Result<(), Fail> {
    let (mut resp, _) = open(client, src, url).await?;
    if resp.content_length().is_some_and(|n| n != bytes) {
        return Err(bad("the size is not the one in the index"));
    }
    let mut hasher = Sha256::new();
    let n = read_capped(&mut resp, bytes, |c| {
        hasher.update(c);
        staged.write(c)
    })
    .await?;
    if n != bytes {
        return Err(bad("the size is not the one in the index"));
    }
    if format!("{:x}", hasher.finalize()) != sha256 {
        return Err(bad("the checksum is not the one in the index"));
    }
    staged.finish()
}

/// The download being written; removed when dropped (a failure, a time-out, a
/// stopped task) unless it was installed (renamed away) first.
pub(crate) struct Staged {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Staged {
    pub(crate) fn create(path: PathBuf) -> Result<Self, Fail> {
        // A new file only: never a file or a link that is already there.
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| Fail::Io(format!("cannot write the pack: {e}")))?;
        Ok(Staged { path, file: Some(file) })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), Fail> {
        let file = self.file.as_mut().ok_or_else(|| Fail::Io("the pack file is closed".into()))?;
        file.write_all(bytes).map_err(|e| Fail::Io(format!("cannot write the pack: {e}")))
    }

    pub(crate) fn finish(&mut self) -> Result<(), Fail> {
        if let Some(file) = self.file.take() {
            file.sync_all().map_err(|e| Fail::Io(format!("cannot write the pack: {e}")))?;
        }
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Logs how a check ended.
fn report(in_use: Versions, result: Result<Versions, Fail>) -> Outcome {
    match result {
        Ok(v) => {
            tracing::info!(
                "data pack updated: regions {} locales {} scams {} prompts {}; calls from now on use it",
                v.packs,
                v.locales,
                v.scams,
                v.prompts
            );
            Outcome::Updated(v.packs)
        }
        Err(f) => {
            let outcome = f.outcome();
            if outcome == Outcome::UpToDate {
                tracing::info!("data pack: regions {} locales {} scams {} prompts {} are the latest", in_use.packs, in_use.locales, in_use.scams, in_use.prompts);
            } else {
                tracing::warn!("data pack update: {} ({})", outcome.code(), f.detail());
            }
            outcome
        }
    }
}

/// The release index as it came: its text, its JSON and the addresses asked.
struct Fetched {
    text: String,
    value: Value,
    hops: Vec<Url>,
}

async fn fetch_pack_index(client: &reqwest::Client, src: &Source) -> Result<Fetched, Fail> {
    let (text, hops) = fetch_index(client, src, INDEX_NAME, MAX_INDEX_BYTES).await?;
    let value: Value = serde_json::from_str(&text).map_err(|e| bad(format!("the index: {e}")))?;
    Ok(Fetched { text, value, hops })
}

/// What the latest data release offers, from its signed index alone (checked
/// as for a download; no pack is asked for and nothing is written but the
/// release number seen): the data pack's versions and the oldest Bageo that
/// takes it. None when it lists none this Bageo reads (no entry, a broken
/// one, a newer format).
pub(crate) async fn latest_data(client: &reqwest::Client, src: &Source) -> Result<Option<(Versions, String)>, Fail> {
    let f = fetch_pack_index(client, src).await?;
    if f.value.get("format").and_then(Value::as_u64).is_some_and(|n| n > u64::from(FORMAT)) {
        return Ok(None);
    }
    let ix = parse_index(&f.text).map_err(|i| bad(first_issue(&i)))?;
    Ok(ix.core_vpk.map(|r| (r.versions, r.min_bageo)))
}

/// One check: the index, then (when it names a newer data pack) the pack into
/// `packs`, checked and installed ([update_pack::install]); its versions.
async fn check_once(client: &reqwest::Client, src: &Source, packs: &Path, in_use: Versions) -> Result<Versions, Fail> {
    let work = async {
        let f = fetch_pack_index(client, src).await?;
        vpk_step(client, src, &f, packs, in_use).await
    };
    match tokio::time::timeout(TOTAL_TIMEOUT, work).await {
        Ok(r) => r,
        Err(_) => Err(Fail::Offline(format!("no answer within {} s", TOTAL_TIMEOUT.as_secs()))),
    }
}

/// The data pack the index's core_vpk entry names, when it is newer than the
/// data in use. No entry (or a broken one): nothing to do.
async fn vpk_step(client: &reqwest::Client, src: &Source, f: &Fetched, packs: &Path, in_use: Versions) -> Result<Versions, Fail> {
    if let Some(n) = f.value.get("format").and_then(Value::as_u64) {
        if n > u64::from(FORMAT) {
            return Err(Fail::UpdateBageo(format!("format {n} is newer than this Bageo reads ({FORMAT})")));
        }
    }
    let ix = parse_index(&f.text).map_err(|i| bad(first_issue(&i)))?;
    let Some(r) = ix.core_vpk else { return Err(Fail::UpToDate) };
    match update_pack::compare(r.versions, in_use) {
        Ok(_) => {}
        Err(Refused::NotNewer) => return Err(Fail::UpToDate),
        Err(Refused::Bad(s)) => return Err(bad(s)),
        Err(Refused::Io(s)) => return Err(Fail::Io(s)),
    }
    if !bageo_at_least(&r.min_bageo) {
        return Err(Fail::UpdateBageo(format!("needs Bageo {} or newer", r.min_bageo)));
    }
    let url = src.release_file_url(&f.hops, INDEX_NAME, &r.file).ok_or_else(|| bad("the index names a path, not a file"))?;
    let staged = download(client, src, url, r.bytes, &r.sha256, packs, update_pack::incoming_path(packs)).await?;
    update_pack::install(packs, staged.path(), r.versions, &r.sha256).map_err(|e| match e {
        Refused::NotNewer => Fail::UpToDate,
        Refused::Bad(s) => bad(s),
        Refused::Io(s) => Fail::Io(s),
    })
}

/// Downloads url into a new temporary file: exactly bytes long with this
/// SHA-256, counted and hashed as it comes in.
async fn download(client: &reqwest::Client, src: &Source, url: Url, bytes: u64, sha256: &str, packs: &Path, path: PathBuf) -> Result<Staged, Fail> {
    std::fs::create_dir_all(packs).map_err(|e| Fail::Io(format!("cannot make the packs folder: {e}")))?;
    let mut staged = Staged::create(path)?;
    download_checked(client, src, url, bytes, sha256, &mut staged).await?;
    Ok(staged)
}

#[cfg(not(test))]
static RUNNING: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Value>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    /// Tests have the one place of their own thread: tests running side by
    /// side do not take each other's.
    static RUNNING: AtomicBool = const { AtomicBool::new(false) };
}

/// `f` of the flag that holds the one place.
fn running<R>(f: impl FnOnce(&AtomicBool) -> R) -> R {
    #[cfg(test)]
    {
        RUNNING.with(f)
    }
    #[cfg(not(test))]
    {
        f(&RUNNING)
    }
}

/// Holds the one place for a check or a restore.
struct Running;

impl Running {
    fn take() -> Option<Self> {
        // Built only when the place was free: dropping one frees it.
        (!running(|r| r.swap(true, Ordering::SeqCst))).then(|| Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        running(|r| r.store(false, Ordering::SeqCst));
    }
}

/// One kind of data's result of a check: updated when its version went up,
/// up to date when the pack was installed without it changing, else the
/// check's own result.
fn part_code(outcome: Outcome, before: u64, after: u64) -> &'static str {
    match outcome {
        Outcome::Updated(_) if after > before => "updated",
        Outcome::Updated(_) => Outcome::UpToDate.code(),
        other => other.code(),
    }
}

/// Checks for a newer data pack now and installs it. Runs in a task of its
/// own, so it finishes even when the console stops waiting.
pub(crate) async fn check_now() -> Outcome {
    check_now_from(Source::official(), update_pack::packs_dir()).await
}

async fn check_now_from(src: Source, packs: PathBuf) -> Outcome {
    let Some(running) = Running::take() else { return Outcome::Busy };
    let task = tokio::spawn(async move {
        let _running = running;
        let before = update_pack::versions_in_use();
        let result = match client() {
            Ok(c) => check_once(&c, &src, &packs, before).await,
            Err(e) => Err(Fail::Offline(format!("no HTTP client ({e})"))),
        };
        let outcome = report(before, result);
        let after = update_pack::versions_in_use();
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
            "at": chrono::Utc::now().to_rfc3339(),
            "result": outcome.code(),
            "version": after.packs,
            "pack_result": part_code(outcome, before.packs, after.packs),
            "locales_result": part_code(outcome, before.locales, after.locales),
            "locales_version": after.locales,
            "scams_result": part_code(outcome, before.scams, after.scams),
            "scams_version": after.scams,
            "prompts_result": part_code(outcome, before.prompts, after.prompts),
            "prompts_version": after.prompts,
        }));
        outcome
    });
    task.await.unwrap_or(Outcome::Offline)
}

/// Goes back to the built-in data: "restored", "busy" while a check runs, or
/// "io" when a downloaded file cannot be deleted (that one stays in use).
pub(crate) fn restore() -> &'static str {
    let Some(_running) = Running::take() else { return Outcome::Busy.code() };
    restore_all(&update_pack::packs_dir())
}

/// The built-in data (the data pack download and the files Bageo 2.4
/// downloaded deleted, the language packs kept), and the extras list Bageo
/// came with.
pub(crate) fn restore_all(packs: &Path) -> &'static str {
    if let Err(e) = update_pack::restore(packs) {
        tracing::warn!("data pack: cannot delete a downloaded file ({e})");
        return Outcome::Io.code();
    }
    if let Err(e) = crate::extras::restore_builtin_index(&crate::extras::extras_root()) {
        tracing::warn!("extras list: cannot delete the downloaded one ({e}); still in use");
        return Outcome::Io.code();
    }
    tracing::info!("data pack and extras list: back to the built-in ones");
    "restored"
}

/// YYYYMMDDNN as YYYY-MM-DD ("" for the empty table).
fn version_date(v: u64) -> String {
    let d = v / 100;
    if d < 10_000_000 {
        return String::new();
    }
    format!("{:04}-{:02}-{:02}", d / 10_000, d / 100 % 100, d % 100)
}

fn status_json() -> Value {
    let snap = crate::call_snap::for_this_call();
    let v = update_pack::versions_of(&snap);
    let (regions, locales) = (&snap.regions, &snap.locales);
    json!({
        "ok": true,
        "bageo_version": BAGEO_VERSION,
        "version": v.packs,
        "date": version_date(v.packs),
        "builtin": packs_store::builtin_in_use(),
        "regions": regions.regions.len(),
        "locales": {
            "version": v.locales,
            "date": version_date(v.locales),
            "builtin": locales_store::builtin_in_use(),
            "languages": locales.langs().filter(|(_, x)| x.stage >= locales_store::Stage::Call).count(),
        },
        "scams": {
            "version": v.scams,
            "date": version_date(v.scams),
            "builtin": crate::scam_db::builtin_in_use(),
            "countries": crate::scam_db::db().countries.len(),
        },
        "prompts": {
            "version": v.prompts,
            "date": version_date(v.prompts),
            "builtin": crate::prompt_book::builtin_in_use(),
            "texts": crate::prompt_book::changed_texts(),
        },
        "extras_index_kept": crate::extras::kept_index(&crate::extras::extras_root()),
        "running": running(|r| r.load(Ordering::SeqCst)),
        "last_check": LAST.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    })
}


/// Changes take JSON only (a form or a no-cors fetch from another page cannot send it).
pub(crate) fn json_request(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
}

pub(crate) fn json_required() -> Response {
    api_error(axum::http::StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json")
}

/// GET /api/packs/update: the pack in use and the last check.
async fn status(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    Json(status_json()).into_response()
}

/// POST /api/packs/update: check now, install a newer pack.
async fn update(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !json_request(&headers) {
        return json_required();
    }
    let outcome = check_now().await;
    state.settings_store.snapshot().apply_globals();
    let mut body = status_json();
    body["result"] = json!(outcome.code());
    Json(body).into_response()
}

/// POST /api/packs/restore: back to the built-in pack.
async fn restore_route(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !json_request(&headers) {
        return json_required();
    }
    let result = restore();
    state.settings_store.snapshot().apply_globals();
    let mut body = status_json();
    body["result"] = json!(result);
    Json(body).into_response()
}

pub(crate) const BAGEO_LATEST_URL: &str = "https://github.com/h4lo-void/bageo-call/releases/latest";

/// The version (x.y.z, a leading `v` left out) of the release tag a
/// `releases/latest` redirect of `releases` leads to.
fn release_tag_version(releases: &str, loc: &str) -> Option<String> {
    let base = Url::parse(&format!("{releases}/latest")).ok()?;
    let target = base.join(loc).ok()?;
    let tag = target.as_str().strip_prefix(&format!("{releases}/tag/"))?;
    let ver = tag.trim_start_matches(['v', 'V']);
    (!ver.contains('/') && !ver.contains('?') && !ver.contains('#') && version_parts(ver).is_some())
        .then(|| ver.to_string())
}

/// The version of Bageo's latest release (`src` is [Source::program]): only
/// the address `releases/latest` redirects to is read, nothing is downloaded.
/// GitHub answering anything but a redirect (429, 403, an error) or not at
/// all is [Fail::Offline].
pub(crate) async fn latest_bageo(client: &reqwest::Client, src: &Source) -> Result<String, Fail> {
    let url = Url::parse(&format!("{}/latest", src.releases)).map_err(|e| bad(e.to_string()))?;
    if src.repo != Repo::Program || !src.may_visit(&url) {
        return Err(bad("not Bageo's own releases"));
    }
    let resp = client.get(url).send().await.map_err(offline)?;
    let status = resp.status();
    if !status.is_redirection() {
        return Err(Fail::Offline(format!("HTTP {status}")));
    }
    let loc = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(|| bad("a redirect without an address"))?;
    release_tag_version(&src.releases, loc).ok_or_else(|| bad("the latest release has no version tag"))
}

/// POST /api/packs/bageo-check: manual check of the latest Bageo release on GitHub.
/// Only when the user clicks "Check for updates".
async fn bageo_check(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !json_request(&headers) {
        return json_required();
    }
    let latest = match client_with(CONNECT_TIMEOUT) {
        Ok(c) => latest_bageo(&c, &Source::program()).await.ok(),
        Err(_) => None,
    };
    match latest {
        Some(ver) if !bageo_at_least(&ver) => Json(json!({
            "ok": true,
            "result": "update_available",
            "current": BAGEO_VERSION,
            "latest": ver,
            "url": BAGEO_LATEST_URL,
        }))
        .into_response(),
        Some(ver) => Json(json!({
            "ok": true,
            "result": "up_to_date",
            "current": BAGEO_VERSION,
            "latest": ver,
            "url": BAGEO_LATEST_URL,
        }))
        .into_response(),
        None => Json(json!({ "ok": true, "result": "offline", "current": BAGEO_VERSION, "url": BAGEO_LATEST_URL })).into_response(),
    }
}

pub fn router() -> Router<CallsState> {
    Router::new()
        .route("/api/packs/update", get(status).post(update))
        .route("/api/packs/restore", post(restore_route))
        .route("/api/packs/bageo-check", post(bageo_check))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::{Arc, OnceLock};

    use bageo_packs::signing::{add_key_signature, key_statement_json, new_seed, public_key_of, sign_index, sign_index_v2, Seed, Stamp};

    /// The voice list the releases still carry for older versions.
    pub(crate) const OLD_VOICE_INDEX: &str = "bageo-voices-index.json";

    /// A signing key the tests make for themselves.
    pub(crate) struct TestKey {
        seed: Seed,
        pub(crate) public: PublicKey,
    }

    impl TestKey {
        pub(crate) fn fresh() -> Self {
            let seed = new_seed().unwrap();
            TestKey { seed, public: public_key_of(&seed).unwrap() }
        }

        /// The `.sig2` file of the index `name` holding `body`: today's first
        /// release, signed a minute ago, valid for 90 days.
        pub(crate) fn sign(&self, name: &str, body: &[u8]) -> Vec<u8> {
            self.sign_stamped(name, body, &good_stamp())
        }

        /// The `.sig2` file of the index `name` holding `body`, stamped so.
        pub(crate) fn sign_stamped(&self, name: &str, body: &[u8], stamp: &Stamp) -> Vec<u8> {
            sign_index_v2(&self.seed, name, body, stamp).unwrap().into_bytes()
        }

        /// The plain `.sig` file older Bageo versions read.
        fn sign_plain(&self, name: &str, body: &[u8]) -> Vec<u8> {
            sign_index(&self.seed, name, body).unwrap().into_bytes()
        }

    }

    /// A key list and its `.sig`, signed with each of these keys as backup keys.
    pub(crate) fn sign_keys_by(signers: &[&TestKey], st: &KeyStatement) -> (Vec<u8>, Vec<u8>) {
        let body = key_statement_json(st);
        let mut sig: Option<String> = None;
        for k in signers {
            sig = Some(add_key_signature(sig.as_deref().map(str::as_bytes), &k.seed, body.as_bytes()).unwrap());
        }
        (body.into_bytes(), sig.unwrap_or_default().into_bytes())
    }

    /// Release `seq`, signed a minute ago, valid for `days`.
    fn stamp_of(seq: u64, days: u32) -> Stamp {
        Stamp::new(seq, bageo_packs::util::now_secs() - 60, days).unwrap()
    }

    /// Today's first release, signed a minute ago, valid for 90 days.
    fn good_stamp() -> Stamp {
        stamp_of(bageo_packs::util::today_version(), 90)
    }

    /// The key [Server::start] signs with and [Source::local] trusts.
    pub(crate) fn test_key() -> &'static TestKey {
        static KEY: OnceLock<TestKey> = OnceLock::new();
        KEY.get_or_init(TestKey::fresh)
    }

    fn url_allowed(raw: &str) -> bool {
        Url::parse(raw).is_ok_and(|u| hop_allowed(&u, REPO_PATH))
    }

    /// The data's source and Bageo's own each stay inside their repository's
    /// releases on github.com; GitHub's download hosts serve both. The
    /// program's source has no key for any index.
    #[tokio::test]
    async fn the_data_and_the_program_each_stay_in_their_own_repository() {
        let (packs, program) = (Source::official(), Source::program());
        let visits = |s: &Source, raw: &str| Url::parse(raw).is_ok_and(|u| s.may_visit(&u));
        for (raw, data_ok, program_ok) in [
            ("https://github.com/h4lo-void/bageo-packs/releases/latest/download/bageo-pack-index.json", true, false),
            ("https://github.com/h4lo-void/bageo-packs/releases/download/v1/bageo-update.vpk", true, false),
            ("https://github.com/h4lo-void/bageo-call/releases/latest", false, true),
            ("https://github.com/h4lo-void/bageo-call/releases/download/v2.7.0/bageo-phone-module-2.7.0.zip", false, true),
            ("https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.0", false, true),
            ("https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r", true, true),
            ("https://objects.githubusercontent.com/github-production-release-asset-2e65be/1", true, true),
            ("https://github.com/h4lo-void/other/releases/download/v1/x.zip", false, false),
            ("https://github.com/h4lo-void/bageo-call-evil/releases/download/v1/x.zip", false, false),
            ("https://github.com/h4lo-void/bageo-callx/releases/latest", false, false),
            ("https://github.com/h4lo-void/bageo-call/archive/main.zip", false, false),
            ("https://github.com/h4lo-void/bageo-call/releases/../../bageo-packs/releases/x", true, false),
            ("https://github.com/h4lo-void/bageo-packs/releases/../../bageo-call/releases/latest", false, true),
            ("http://github.com/h4lo-void/bageo-call/releases/latest", false, false),
            ("https://github.com:8443/h4lo-void/bageo-call/releases/latest", false, false),
            ("https://raw.githubusercontent.com/h4lo-void/bageo-call/main/x", false, false),
        ] {
            assert_eq!(visits(&packs, raw), data_ok, "data: {raw}");
            assert_eq!(visits(&program, raw), program_ok, "program: {raw}");
        }
        assert!(program.keys().is_empty() && program.backup_keys(None).is_empty() && program.trusted(None).is_empty());
        assert!(!packs.keys().is_empty());
        // The program's source fetches no index, though the release has one signed.
        let index = serde_json::to_vec(&index_with(None)).unwrap();
        let s = Server::start(move |path| if path.ends_with(&format!("/{INDEX_NAME}")) { Reply::Body(index.clone()) } else { Reply::NotFound });
        let d = tmp();
        let src = Source::local_program(s.port).with_trust(d.0.join(crate::update_trust::FILE));
        assert!(matches!(fetch_pack_index(&client().unwrap(), &src).await, Err(Fail::Bad(_))));
        assert!(s.hits.lock().unwrap().is_empty(), "nothing was asked");
        // The data's source reads no Bageo version.
        assert!(matches!(latest_bageo(&client().unwrap(), &s.source()).await, Err(Fail::Bad(_))));
    }

    #[test]
    fn the_latest_bageo_is_read_from_its_release_tag() {
        for (loc, want) in [
            ("https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.0", Some("2.7.0")),
            ("/h4lo-void/bageo-call/releases/tag/v10.0.12", Some("10.0.12")),
            ("tag/2.7.1", Some("2.7.1")),
            ("https://github.com/h4lo-void/bageo-packs/releases/tag/v2.7.0", None),
            ("https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.0/x", None),
            ("https://github.com/h4lo-void/bageo-call/releases/tag/latest", None),
            ("https://evil.example/h4lo-void/bageo-call/releases/tag/v2.7.0", None),
            ("https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.0?x=1", None),
        ] {
            assert_eq!(release_tag_version(PROGRAM_RELEASES, loc).as_deref(), want, "{loc}");
        }
    }

    pub(crate) enum Reply {
        Body(Vec<u8>),
        Redirect(String),
        /// Declares this many bytes, sends the rest, then hangs up.
        Cut(usize, Vec<u8>),
        /// No length; 8 MiB, then hangs up.
        Endless,
        NotFound,
    }

    /// A tiny HTTP server playing GitHub, one connection at a time.
    pub(crate) struct Server {
        pub(crate) port: u16,
        pub(crate) hits: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        /// Signs every file it serves with [test_key]: `<file>.sig2` answers
        /// the stamped signature of what `<file>` answers, as a release has it.
        pub(crate) fn start(route: impl Fn(&str) -> Reply + Send + 'static) -> Self {
            Self::start_raw(move |path| {
                if let Some(of) = path.strip_suffix(SIG2_SUFFIX) {
                    if let Reply::Body(b) = route(of) {
                        return Reply::Body(test_key().sign(of.rsplit('/').next().unwrap_or_default(), &b));
                    }
                }
                route(path)
            })
        }

        /// Answers only what `route` says, signature files included.
        pub(crate) fn start_raw(route: impl Fn(&str) -> Reply + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let hits = Arc::new(Mutex::new(Vec::new()));
            let seen = hits.clone();
            std::thread::spawn(move || {
                for s in listener.incoming() {
                    let Ok(s) = s else { continue };
                    let Some(path) = request_path(&s) else { continue };
                    seen.lock().unwrap().push(path.clone());
                    answer(s, route(&path));
                }
            });
            Server { port, hits }
        }

        pub(crate) fn source(&self) -> Source {
            Source::local(self.port)
        }

        pub(crate) fn asked(&self, end: &str) -> usize {
            self.hits.lock().unwrap().iter().filter(|p| p.ends_with(end)).count()
        }
    }

    fn request_path(s: &TcpStream) -> Option<String> {
        let mut r = BufReader::new(s);
        let mut first = String::new();
        r.read_line(&mut first).ok()?;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).ok()? == 0 || line == "\r\n" {
                break;
            }
        }
        first.split_whitespace().nth(1).map(str::to_string)
    }

    fn answer(mut s: TcpStream, reply: Reply) {
        let head = |status: &str, extra: String| format!("HTTP/1.1 {status}\r\n{extra}Connection: close\r\n\r\n");
        let _ = match reply {
            Reply::Body(b) => s.write_all(head("200 OK", format!("Content-Length: {}\r\n", b.len())).as_bytes()).and_then(|_| s.write_all(&b)),
            Reply::Redirect(to) => s.write_all(head("302 Found", format!("Location: {to}\r\nContent-Length: 0\r\n")).as_bytes()),
            Reply::Cut(declared, b) => s.write_all(head("200 OK", format!("Content-Length: {declared}\r\n")).as_bytes()).and_then(|_| s.write_all(&b)),
            Reply::Endless => s.write_all(head("200 OK", String::new()).as_bytes()).and_then(|_| {
                let block = vec![b' '; 64 * 1024];
                (0..128).try_for_each(|_| s.write_all(&block))
            }),
            Reply::NotFound => s.write_all(head("404 Not Found", "Content-Length: 0\r\n".into()).as_bytes()),
        };
        let _ = s.flush();
        let _ = s.shutdown(Shutdown::Both);
    }

    pub(crate) struct Dir(pub(crate) PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn tmp() -> Dir {
        let d = std::env::temp_dir().join(format!("bageo-pack-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    const LATEST: &str = "/h4lo-void/bageo-packs/releases/latest/download/bageo-pack-index.json";
    const TAGGED: &str = "/h4lo-void/bageo-packs/releases/download/v9/";
    const VPK: &str = "bageo-update.vpk";

    /// Versions one newer than the built-in data in every part.
    fn nv() -> Versions {
        update_pack::testing::next_versions()
    }

    fn v0() -> Versions {
        update_pack::builtin_versions()
    }

    /// The pack of [nv], built once.
    fn next_pack() -> Vec<u8> {
        static P: OnceLock<Vec<u8>> = OnceLock::new();
        P.get_or_init(update_pack::testing::next).clone()
    }

    fn entry(body: &[u8], v: Versions) -> Value {
        json!({"file": VPK, "bytes": body.len(), "sha256": format!("{:x}", Sha256::digest(body)), "versions": v, "min_bageo": "1.0.0"})
    }

    /// An index as a release has it: the files for Bageo 2.4, and the data
    /// pack's entry when there is one.
    fn index_with(core_vpk: Option<Value>) -> Value {
        let mut ix = json!({
            "format": FORMAT, "version": v0().packs, "file": "bageo-pack.json", "bytes": 10,
            "sha256": format!("{:x}", Sha256::digest(b"2.4")), "min_bageo": "1.0.0",
        });
        if let Some(e) = core_vpk {
            ix["core_vpk"] = e;
        }
        ix
    }

    /// A release: the latest index leads to the tagged one, which names the pack.
    fn release(index: Value, pack: Vec<u8>) -> Server {
        let index = serde_json::to_vec(&index).unwrap();
        Server::start(move |path| {
            if path == LATEST {
                Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(index.clone())
            } else if path == format!("{TAGGED}{VPK}") {
                Reply::Body(pack.clone())
            } else {
                Reply::NotFound
            }
        })
    }

    /// A release of `body` listed as `versions`.
    fn release_of(body: Vec<u8>, versions: Versions) -> Server {
        release(index_with(Some(entry(&body, versions))), body)
    }

    /// One check into a folder of its own (this test's snapshot is the one
    /// that changes).
    async fn run(src: &Source, data: &Path) -> Outcome {
        let in_use = update_pack::versions_in_use();
        report(in_use, check_once(&client().unwrap(), src, &data.join("packs"), in_use).await)
    }

    /// The packs folder holds nothing (no install, no download left).
    fn empty(data: &Path) -> bool {
        std::fs::read_dir(data.join("packs")).map(|d| d.count() == 0).unwrap_or(true)
    }

    /// The index straight from latest/, and for the pack whatever `pack` answers.
    fn pack_step(index: Value, pack: impl Fn() -> Reply + Send + 'static) -> Server {
        let index = serde_json::to_vec(&index).unwrap();
        Server::start(move |path| if path == LATEST { Reply::Body(index.clone()) } else if path.ends_with(&format!("/{VPK}")) { pack() } else { Reply::NotFound })
    }

    #[tokio::test]
    async fn an_update_is_installed_and_the_next_call_uses_it() {
        let d = tmp();
        let body = next_pack();
        let s = release_of(body.clone(), nv());
        assert!(packs_store::builtin_in_use() && locales_store::builtin_in_use());
        let call = crate::call_snap::for_this_call();
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(update_pack::versions_in_use(), nv(), "the next call reads the new pack");
        assert_eq!(update_pack::versions_of(&call), v0(), "the call going on keeps its data");
        assert!(!packs_store::builtin_in_use() && !locales_store::builtin_in_use());
        assert!(!crate::scam_db::builtin_in_use() && !crate::prompt_book::builtin_in_use());
        let st = status_json();
        assert_eq!((st["version"].as_u64(), st["builtin"].as_bool()), (Some(nv().packs), Some(false)));
        assert_eq!(st["regions"].as_u64(), Some(packs_store::builtin().regions.len() as u64));
        assert_eq!(st["locales"]["version"].as_u64(), Some(nv().locales));
        assert_eq!(st["scams"]["version"].as_u64(), Some(nv().scams));
        assert_eq!(st["prompts"]["version"].as_u64(), Some(nv().prompts));
        assert_eq!(st["locales"]["languages"].as_u64(), Some(63));
        assert_eq!(s.asked(&format!("{TAGGED}{VPK}")), 1, "the pack comes from the index's release");
        let packs = d.0.join("packs");
        assert_eq!(std::fs::read(packs.join(VPK)).unwrap(), body);
        assert!(!update_pack::has_incoming(&packs));
        // The same release again: nothing to download.
        assert_eq!(run(&s.source(), &d.0).await, Outcome::UpToDate);
        assert_eq!(s.asked(&format!("{TAGGED}{VPK}")), 1);
        // Back to the built-in data.
        assert_eq!(restore_all(&packs), "restored");
        assert_eq!(update_pack::versions_in_use(), v0());
        assert!(packs_store::builtin_in_use() && locales_store::builtin_in_use() && crate::scam_db::builtin_in_use());
        assert!(!packs.join(VPK).exists());
    }

    #[tokio::test]
    async fn a_changed_byte_or_a_size_unlike_the_index_is_refused() {
        let body = next_pack();
        let mut changed = body.clone();
        let mid = changed.len() / 2;
        changed[mid] ^= 0x01;
        let d = tmp();
        let s = release(index_with(Some(entry(&body, nv()))), changed);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert!(empty(&d.0));
        for delta in [-1i64, 1] {
            let d = tmp();
            let mut e = entry(&body, nv());
            e["bytes"] = json!(body.len() as i64 + delta);
            let s = release(index_with(Some(e)), body.clone());
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack, "{delta}");
            assert!(empty(&d.0));
        }
        assert_eq!(update_pack::versions_in_use(), v0());
    }

    /// Bytes that are no pack, a pack cut short, each listed with its own
    /// size and checksum: downloaded, refused, nothing left.
    #[tokio::test]
    async fn a_broken_or_cut_pack_is_refused() {
        let body = next_pack();
        for (what, bad) in [("not a pack", b"bageo".repeat(1000)), ("cut short", body[..body.len() / 2].to_vec()), ("one bit", {
            let mut b = body.clone();
            let at = b.len() / 3;
            b[at] ^= 0x10;
            b
        })] {
            let d = tmp();
            let s = release_of(bad, nv());
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack, "{what}");
            assert_eq!(s.asked(VPK), 1, "{what}: downloaded, then refused");
            assert!(empty(&d.0), "{what}");
            assert_eq!(update_pack::versions_in_use(), v0(), "{what}");
        }
    }

    /// A pack without a table it must have, with one of the built-in pack's
    /// own, or whose versions are not the ones inside it.
    #[tokio::test]
    async fn a_pack_missing_a_table_or_with_built_in_tables_is_refused() {
        use bageo_packs::vpk::Row;
        let parts = update_pack::testing::Parts::builtin_at(nv());
        let no_locale = update_pack::testing::edited(&parts, |t| t.retain(|(n, _)| n != "call_locale"));
        let no_bundle = update_pack::testing::edited(&parts, |t| {
            for (n, rows) in t.iter_mut() {
                if n == "scam_info" {
                    rows.retain(|r| r.id != "bundle");
                }
            }
        });
        let with_words = update_pack::testing::edited(&parts, |t| {
            t.push(("words".into(), vec![Row { id: "closing/X".into(), fields: vec![("type".into(), json!("&[&str]")), ("value".into(), json!([]))] }]))
        });
        let wrong_version = update_pack::testing::edited(&parts, |t| {
            for (n, rows) in t.iter_mut() {
                if n == "versions" {
                    for r in rows.iter_mut().filter(|r| r.id == "scams") {
                        r.fields = vec![("version".into(), json!(nv().scams + 1))];
                    }
                }
            }
        });
        for (what, body, listed) in [
            ("no call_locale", no_locale, nv()),
            ("no scam_info/bundle", no_bundle, nv()),
            ("words", with_words, nv()),
            ("versions table unlike the scam data", wrong_version, Versions { scams: nv().scams + 1, ..nv() }),
        ] {
            let d = tmp();
            let s = release_of(body, listed);
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack, "{what}");
            assert!(empty(&d.0), "{what}");
        }
        // A pack listed with versions it does not have.
        let d = tmp();
        let s = release_of(next_pack(), Versions { prompts: nv().prompts + 1, ..nv() });
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert!(empty(&d.0));
        assert_eq!(update_pack::versions_in_use(), v0());
    }

    /// Versions `k` ahead of the built-in data in every part.
    fn ahead(k: u64) -> Versions {
        let b = v0();
        Versions { packs: b.packs + k, locales: b.locales + k, scams: b.scams + k, prompts: b.prompts + k }
    }

    /// A release whose pack is made at `v`.
    fn release_at(v: Versions) -> Server {
        release_of(update_pack::testing::Parts::builtin_at(v).build(), v)
    }

    /// A version well before the built-in data, still a date.
    const OLD: u64 = 2026010101;

    /// A download is judged part by part: the newer parts are taken, an older
    /// or the same part is skipped (the built-in data stays for it).
    #[tokio::test]
    async fn only_the_newer_parts_are_taken() {
        for stale in [OLD, 0] {
            for part in 0..4 {
                let d = tmp();
                let packs = d.0.join("packs");
                let mut v = nv();
                // The built-in version itself, or one before it: a part not newer than the data in use.
                let old = |built_in: u64| if stale == 0 { built_in } else { stale };
                match part {
                    0 => v.packs = old(v0().packs),
                    1 => v.locales = old(v0().locales),
                    2 => v.scams = old(v0().scams),
                    _ => v.prompts = old(v0().prompts),
                }
                let s = release_at(v);
                assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(v.packs), "{part} {stale}");
                assert_eq!(s.asked(VPK), 1);
                let expected = Versions {
                    packs: if part == 0 { v0().packs } else { v.packs },
                    locales: if part == 1 { v0().locales } else { v.locales },
                    scams: if part == 2 { v0().scams } else { v.scams },
                    prompts: if part == 3 { v0().prompts } else { v.prompts },
                };
                assert_eq!(update_pack::versions_in_use(), expected, "{part} {stale}");
                assert_eq!(
                    [packs_store::builtin_in_use(), locales_store::builtin_in_use(), crate::scam_db::builtin_in_use(), crate::prompt_book::builtin_in_use()],
                    [part == 0, part == 1, part == 2, part == 3],
                    "{part} {stale}: only the old part is still the built-in one"
                );
                // After a restart the same parts are used: the file on disk is the whole download.
                let u = update_pack::load_from(&packs).expect("read at start-up");
                assert_eq!([u.regions.is_some(), u.locales.is_some(), u.scams.is_some(), u.prompts.is_some()], [part != 0, part != 1, part != 2, part != 3]);
                let mut snap = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
                update_pack::put(&mut snap, Some(u));
                assert_eq!(update_pack::versions_of(&snap), expected, "{part} {stale}: at start-up");
                // Back to the built-in data for the next round.
                assert_eq!(restore_all(&packs), "restored");
                assert_eq!(update_pack::versions_in_use(), v0());
            }
        }
    }

    /// A part older than the download in use is skipped too, and keeps the
    /// very data in use; the parts newer than it are taken.
    #[tokio::test]
    async fn a_part_older_than_the_download_in_use_is_skipped() {
        let d = tmp();
        let packs = d.0.join("packs");
        assert_eq!(run(&release_at(ahead(2)).source(), &d.0).await, Outcome::Updated(ahead(2).packs));
        let before = crate::call_snap::for_this_call();
        let offered = Versions { packs: ahead(1).packs, locales: ahead(3).locales, scams: ahead(2).scams, prompts: ahead(1).prompts };
        let s = release_at(offered);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(offered.packs));
        assert_eq!(s.asked(VPK), 1);
        assert_eq!(update_pack::versions_in_use(), Versions { packs: ahead(2).packs, locales: ahead(3).locales, scams: ahead(2).scams, prompts: ahead(2).prompts });
        let after = crate::call_snap::for_this_call();
        assert_eq!((before.regions.version, before.prompts.version()), (after.regions.version, after.prompts.version()), "the regions and prompt texts in use are kept, not the older ones");
        assert_eq!(std::fs::read(packs.join(VPK)).unwrap(), update_pack::testing::Parts::builtin_at(offered).build(), "the file is the download");
        assert!(!update_pack::has_incoming(&packs));
    }

    /// A part skipped by a second download keeps coming from the first one
    /// on disk, so a restart does not take it back; "Restore" clears the lot.
    #[tokio::test]
    async fn a_restart_does_not_take_a_skipped_part_back() {
        let d = tmp();
        let packs = d.0.join("packs");
        let b = v0();
        let a = Versions { packs: b.packs + 1, locales: b.locales + 1, scams: b.scams + 10, prompts: b.prompts + 1 };
        let second = Versions { packs: b.packs + 1, locales: b.locales + 12, scams: b.scams + 8, prompts: b.prompts + 1 };
        let in_use = Versions { packs: a.packs, locales: second.locales, scams: a.scams, prompts: a.prompts };
        let at_start = |what: &str| {
            let u = update_pack::load_from(&packs).expect("read at start-up");
            let mut snap = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
            update_pack::put(&mut snap, Some(u));
            assert_eq!(update_pack::versions_of(&snap), in_use, "{what}");
        };
        let kept = || std::fs::read_dir(&packs).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("bageo-update-kept-")).count();

        assert_eq!(run(&release_at(a).source(), &d.0).await, Outcome::Updated(a.packs));
        assert_eq!(kept(), 0);
        assert_eq!(run(&release_at(second).source(), &d.0).await, Outcome::Updated(second.packs));
        assert_eq!(update_pack::versions_in_use(), in_use, "scams stay at the first download's");
        assert_eq!(kept(), 1, "the first download is kept for its scams");
        assert_eq!(std::fs::read(packs.join(VPK)).unwrap(), update_pack::testing::Parts::builtin_at(second).build());
        at_start("after a restart");

        // A third download newer than all of them in every part: nothing is needed from the kept file.
        let third = Versions { packs: b.packs + 20, locales: b.locales + 20, scams: b.scams + 20, prompts: b.prompts + 20 };
        assert_eq!(run(&release_at(third).source(), &d.0).await, Outcome::Updated(third.packs));
        assert_eq!(kept(), 0, "no longer needed: removed");
        assert_eq!(update_pack::versions_in_use(), third);
        assert_eq!(update_pack::load_from(&packs).unwrap().versions, third);

        // Back to the two downloads, then Restore.
        assert_eq!(restore_all(&packs), "restored");
        assert_eq!(run(&release_at(a).source(), &d.0).await, Outcome::Updated(a.packs));
        assert_eq!(run(&release_at(second).source(), &d.0).await, Outcome::Updated(second.packs));
        assert_eq!(kept(), 1);
        assert_eq!(restore_all(&packs), "restored");
        assert_eq!(kept(), 0);
        assert!(!packs.join(VPK).exists());
        assert!(update_pack::load_from(&packs).is_none());
        assert_eq!(update_pack::versions_in_use(), v0());
    }

    /// Nothing newer in any part (the same versions, all older, or a mix of
    /// the two): up to date, nothing is downloaded; the install itself says
    /// the same and leaves the installed file.
    #[tokio::test]
    async fn a_pack_with_no_newer_part_is_up_to_date() {
        let d = tmp();
        assert_eq!(run(&release_of(next_pack(), nv()).source(), &d.0).await, Outcome::Updated(nv().packs));
        let mixed = Versions { packs: nv().packs, locales: v0().locales, scams: nv().scams, prompts: OLD };
        for (what, v) in [("the same", nv()), ("built-in", v0()), ("older", Versions { packs: OLD, locales: OLD, scams: OLD, prompts: OLD }), ("older or the same", mixed)] {
            let s = release_of(update_pack::testing::Parts::builtin_at(v).build(), v);
            assert_eq!(run(&s.source(), &d.0).await, Outcome::UpToDate, "{what}");
            assert_eq!(s.asked(VPK), 0, "{what}: not downloaded");
        }
        assert_eq!(update_pack::versions_in_use(), nv());
        let packs = d.0.join("packs");
        let staged = update_pack::incoming_path(&packs);
        let old = update_pack::testing::Parts::builtin_at(mixed).build();
        std::fs::write(&staged, &old).unwrap();
        let sha = format!("{:x}", Sha256::digest(&old));
        assert!(matches!(update_pack::install(&packs, &staged, mixed, &sha), Err(Refused::NotNewer)));
        assert!(!staged.exists());
        assert_eq!(std::fs::read(packs.join(VPK)).unwrap(), next_pack(), "the installed pack stays");
        assert_eq!(update_pack::versions_in_use(), nv());
    }

    /// A pack with old parts on disk is read at start-up for its newer parts;
    /// one with no newer part is read, and changes nothing.
    #[test]
    fn a_pack_on_disk_with_old_parts_is_still_used_for_the_newer_ones() {
        let d = tmp();
        let packs = d.0.join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        let v = Versions { packs: OLD, locales: nv().locales, scams: v0().scams, prompts: nv().prompts };
        std::fs::write(packs.join(VPK), update_pack::testing::Parts::builtin_at(v).build()).unwrap();
        let u = update_pack::load_from(&packs).expect("a pack with old parts is not refused");
        assert_eq!((u.regions.is_some(), u.locales.is_some(), u.scams.is_some(), u.prompts.is_some()), (false, true, false, true));
        let mut snap = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
        update_pack::put(&mut snap, Some(u));
        assert_eq!(update_pack::versions_of(&snap), Versions { packs: v0().packs, locales: nv().locales, scams: v0().scams, prompts: nv().prompts });
        let all_old = Versions { packs: OLD, locales: OLD, scams: OLD, prompts: OLD };
        std::fs::write(packs.join(VPK), update_pack::testing::Parts::builtin_at(all_old).build()).unwrap();
        let u = update_pack::load_from(&packs).expect("read");
        assert!(u.regions.is_none() && u.locales.is_none() && u.scams.is_none() && u.prompts.is_none());
        assert_eq!(update_pack::versions_in_use(), v0());
    }

    /// Part by part does not loosen the other checks: a changed byte or a
    /// wrong checksum still refuses the whole download, newer parts included.
    #[tokio::test]
    async fn a_partly_newer_pack_is_still_refused_whole_when_it_does_not_check_out() {
        let v = Versions { packs: OLD, ..nv() };
        let body = update_pack::testing::Parts::builtin_at(v).build();
        let d = tmp();
        let mut changed = body.clone();
        let mid = changed.len() / 2;
        changed[mid] ^= 0x01;
        let s = release(index_with(Some(entry(&body, v))), changed);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        let mut wrong = entry(&body, v);
        wrong["sha256"] = json!(format!("{:x}", Sha256::digest(b"other")));
        let s = release(index_with(Some(wrong)), body.clone());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        // The pack's own versions unlike the index's.
        let s = release(index_with(Some(entry(&body, nv()))), body.clone());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert!(empty(&d.0));
        assert_eq!(update_pack::versions_in_use(), v0());
        // And the install itself, with a checksum that is not the file's.
        let packs = d.0.join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        let staged = update_pack::incoming_path(&packs);
        std::fs::write(&staged, &body).unwrap();
        assert!(matches!(update_pack::install(&packs, &staged, v, &format!("{:x}", Sha256::digest(b"other"))), Err(Refused::Bad(_))));
        assert!(!staged.exists() && !packs.join(VPK).exists());
        assert_eq!(update_pack::versions_in_use(), v0());
    }

    /// The first version of the day `days` from today.
    fn dated(days: i64) -> u64 {
        let (y, m, d) = bageo_packs::util::civil_from_days(bageo_packs::util::now_days() + days);
        y as u64 * 1_000_000 + u64::from(m) * 10_000 + u64::from(d) * 100 + 1
    }

    /// A version later than tomorrow, past any date or not a date at all is
    /// refused in the index, in the pack and on disk at start-up: one taken
    /// in would make every later release look older. A normal update still
    /// installs afterwards.
    #[tokio::test]
    async fn versions_later_than_tomorrow_or_not_dates_are_refused() {
        let d = tmp();
        let packs = d.0.join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        for bad in [dated(2), 9_999_123_199, i64::MAX as u64, 2026023001] {
            // Listed so in the index: the entry is left out, nothing is downloaded.
            for (part, v) in [
                ("packs", Versions { packs: bad, ..nv() }),
                ("locales", Versions { locales: bad, ..nv() }),
                ("scams", Versions { scams: bad, ..nv() }),
                ("prompts", Versions { prompts: bad, ..nv() }),
            ] {
                let s = release_of(next_pack(), v);
                assert_eq!(run(&s.source(), &d.0).await, Outcome::UpToDate, "{bad} {part}");
                assert_eq!(s.asked(VPK), 0, "{bad} {part}");
            }
            // In the pack itself: every part, or only the prompt texts (whose
            // version is read from table versions alone). Refused when
            // installed and when read at start-up.
            for v in [Versions { packs: bad, locales: bad, scams: bad, prompts: bad }, Versions { prompts: bad, ..nv() }] {
                let body = update_pack::testing::Parts::builtin_at(v).build();
                let staged = update_pack::incoming_path(&packs);
                std::fs::write(&staged, &body).unwrap();
                let sha = format!("{:x}", Sha256::digest(&body));
                assert!(matches!(update_pack::install(&packs, &staged, v, &sha), Err(Refused::Bad(_))), "{bad} {v:?}");
                assert!(!staged.exists() && !packs.join(VPK).exists(), "{bad} {v:?}");
                std::fs::write(packs.join(VPK), &body).unwrap();
                assert!(update_pack::load_from(&packs).is_none(), "{bad} {v:?}: not used at start-up");
                std::fs::remove_file(packs.join(VPK)).unwrap();
            }
        }
        assert_eq!(update_pack::versions_in_use(), v0());
        // Tomorrow's version is fine, and a normal update installs.
        let tomorrow = Versions { prompts: dated(1).max(nv().prompts), ..nv() };
        let s = release_of(update_pack::testing::Parts::builtin_at(tomorrow).build(), tomorrow);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(tomorrow.packs));
        assert_eq!(update_pack::versions_in_use(), tomorrow);
    }

    /// An index with no data pack entry, or a broken one, is up to date: the
    /// files it lists for Bageo 2.4 are not downloaded.
    #[tokio::test]
    async fn an_index_without_a_sound_entry_is_up_to_date() {
        let body = next_pack();
        let mut cases = vec![("no entry", index_with(None))];
        for (field, bad) in [
            ("file", json!("../bageo-update.vpk")),
            ("file", json!("https://evil.example/bageo-update.vpk")),
            ("file", json!("bageo-pack.json")),
            ("bytes", json!(update_pack::MAX_BYTES + 1)),
            ("sha256", json!("ABC")),
            ("versions", json!({"packs": nv().packs})),
        ] {
            let mut e = entry(&body, nv());
            e[field] = bad;
            cases.push((field, index_with(Some(e))));
        }
        for (what, ix) in cases {
            let d = tmp();
            let s = release(ix, body.clone());
            assert_eq!(run(&s.source(), &d.0).await, Outcome::UpToDate, "{what}");
            assert_eq!(s.hits.lock().unwrap().len(), 3, "{what}: only the index and its signature");
            assert!(empty(&d.0), "{what}");
        }
    }

    #[tokio::test]
    async fn a_newer_format_or_bageo_asks_to_update_bageo() {
        let body = next_pack();
        let mut ix = index_with(Some(entry(&body, nv())));
        ix["format"] = json!(FORMAT + 1);
        let s = release(ix, body.clone());
        assert_eq!(run(&s.source(), &tmp().0).await, Outcome::UpdateBageo);
        let mut e = entry(&body, nv());
        e["min_bageo"] = json!("99.0.0");
        let s = release(index_with(Some(e)), body);
        assert_eq!(run(&s.source(), &tmp().0).await, Outcome::UpdateBageo);
        assert_eq!(s.asked(VPK), 0);
        assert!(bageo_at_least(BAGEO_VERSION) && bageo_at_least("1.0.0") && !bageo_at_least("1.6") && !bageo_at_least("x"));
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(version_at_least("1.10.0", "1.9.0") && !version_at_least("1.9.0", "1.10.0"));
        assert!(version_at_least("1.7.0-rc.1", "1.6.9") && version_at_least("1.7.0-beta", "1.7.0"));
        assert!(version_at_least("1.6.9+abc", "1.6.9") && !version_at_least("1.6.9+abc", "1.7.0"));
        assert!(!version_at_least("1.6.8-rc.1", "1.6.9"));
        assert_eq!(version_parts("1.7.0-rc.1+build.5"), Some((1, 7, 0)));
        assert!(version_parts("-1.2.3").is_none() && version_parts("1.2").is_none() && version_parts("1.2.3.4").is_none());
    }

    /// Right size and checksum, but data the checks refuse: a phone number
    /// and a handle in a region's habits.
    #[tokio::test]
    async fn a_pack_whose_data_fails_the_checks_is_refused_and_nothing_changes() {
        let d = tmp();
        let s = release_of(next_pack(), nv());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        let installed = std::fs::read(d.0.join("packs").join(VPK)).unwrap();
        let in_use = crate::call_snap::for_this_call();
        let later = Versions { packs: nv().packs + 1, ..nv() };
        let mut parts = update_pack::testing::Parts::builtin_at(later);
        parts.regions["regions"]["us"]["habits"]["en"] = "Call me at 0912345678 or @someone".into();
        let s = release_of(parts.build(), later);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert_eq!(s.asked(VPK), 1, "it was downloaded, then refused");
        assert!(std::sync::Arc::ptr_eq(&crate::call_snap::for_this_call().regions, &in_use.regions), "calls keep the data in use");
        assert_eq!(std::fs::read(d.0.join("packs").join(VPK)).unwrap(), installed, "the installed pack stays");
        assert!(!update_pack::has_incoming(&d.0.join("packs")));
    }

    #[tokio::test]
    async fn a_download_cut_halfway_leaves_nothing() {
        let d = tmp();
        let body = next_pack();
        let half = body[..body.len() / 2].to_vec();
        let len = body.len();
        let s = pack_step(index_with(Some(entry(&body, nv()))), move || Reply::Cut(len, half.clone()));
        let out = run(&s.source(), &d.0).await;
        assert!(matches!(out, Outcome::Offline | Outcome::BadPack), "{out:?}");
        assert_eq!(s.asked(VPK), 1);
        assert!(empty(&d.0));
        // A pack that keeps coming past its size: cut off.
        let d = tmp();
        let s = pack_step(index_with(Some(entry(&body, nv()))), || Reply::Endless);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert!(empty(&d.0));
    }

    #[tokio::test]
    async fn no_connection_is_a_retry_and_calls_go_on() {
        let d = tmp();
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        assert_eq!(run(&Source::local(port), &d.0).await, Outcome::Offline);
        assert!(empty(&d.0));
        // Calls still get their regional part.
        assert!(packs_store::current().region("tw").is_some());
        // GitHub answering with an error is a retry too.
        let s = Server::start(|_| Reply::NotFound);
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Offline);
    }

    #[tokio::test]
    async fn one_check_at_a_time() {
        let held = Running::take().expect("free");
        assert_eq!(check_now().await, Outcome::Busy);
        assert_eq!(restore(), "busy", "no restore during a check");
        drop(held);
        assert!(Running::take().is_some());
    }

    /// Two checks started together: one runs, the other is told so; the pack
    /// is installed once.
    #[tokio::test]
    async fn two_checks_at_once_install_once() {
        let d = tmp();
        let body = next_pack();
        let index = serde_json::to_vec(&index_with(Some(entry(&body, nv())))).unwrap();
        let s = Server::start(move |path| {
            if path == LATEST {
                std::thread::sleep(Duration::from_millis(300));
                Reply::Body(index.clone())
            } else if path.ends_with(&format!("/{VPK}")) {
                Reply::Body(body.clone())
            } else {
                Reply::NotFound
            }
        });
        let packs = d.0.join("packs");
        let (a, b) = tokio::join!(check_now_from(s.source(), packs.clone()), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            check_now_from(s.source(), packs.clone()).await
        });
        let mut got = [a, b];
        got.sort_by_key(|o| o.code());
        assert_eq!(got, [Outcome::Busy, Outcome::Updated(nv().packs)]);
        assert_eq!(s.asked(VPK), 1);
        assert_eq!(update_pack::versions_in_use(), nv());
        // The same pack installed again by hand: nothing newer.
        let staged = update_pack::incoming_path(&packs);
        std::fs::write(&staged, next_pack()).unwrap();
        let sha = format!("{:x}", Sha256::digest(next_pack()));
        assert!(matches!(update_pack::install(&packs, &staged, nv(), &sha), Err(Refused::NotNewer)));
        assert!(!staged.exists());
        let last = LAST.lock().unwrap().clone().unwrap();
        assert_eq!((last["pack_result"].as_str(), last["scams_result"].as_str()), (Some("updated"), Some("updated")));
    }

    /// A pack installed while a call goes on: the call reads what it started
    /// with to its end (regions, call wording, scam data, prompt texts and its
    /// prompts), the next call reads the pack.
    #[tokio::test]
    async fn an_update_during_a_call_changes_the_next_call_only() {
        use crate::locale::{Ext, Lang};
        let d = tmp();
        let it = Ext::from_code("it").unwrap();
        let parts = update_pack::testing::Parts::builtin_at(nv()).text("ja", "short_text_language", "言葉はふだんの話し言葉の日本語で。");
        let mut parts = parts;
        parts.locales["langs"]["it"]["speech"]["hello"] = "Pronto, chi parla?".into();
        let s = release_of(parts.build(), nv());
        let call = crate::call_snap::for_this_call();
        let ja = crate::prompt_book::testing::handle("ja/short_text_language");
        let (before, during) = crate::call_snap::scope(call.clone(), async {
            let before = (crate::locale::phrases(Lang::Ext(it)).hello.to_string(), ja.get().to_string(), crate::prompts::pack(Lang::Ext(it)));
            assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
            let during = (crate::locale::phrases(Lang::Ext(it)).hello.to_string(), ja.get().to_string(), crate::prompts::pack(Lang::Ext(it)));
            (before, during)
        })
        .await;
        assert_eq!((&before.0, &before.1), (&during.0, &during.1), "the call keeps its wording and texts");
        assert!(std::sync::Arc::ptr_eq(&before.2, &during.2), "and its prompts");
        assert_eq!(crate::locale::phrases(Lang::Ext(it)).hello, "Pronto, chi parla?", "the next call");
        assert_eq!(ja.get(), "言葉はふだんの話し言葉の日本語で。");
        assert!(crate::prompts::pack(Lang::Ext(it)).kick_open_persona.contains("Pronto, chi parla?"));
        assert!(!before.2.kick_open_persona.contains("chi parla"));
        assert_eq!(update_pack::versions_of(&call), v0());
    }

    /// After a restart the pack on disk is read again and used; one that no
    /// longer checks out is not.
    #[tokio::test]
    async fn after_a_restart_the_downloaded_pack_is_used() {
        let d = tmp();
        let s = release_of(next_pack(), nv());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        let packs = d.0.join("packs");
        // What a crash left: an unfinished download and the old pack set aside.
        std::fs::write(packs.join(".incoming-vpk-1-2.vpk"), b"half").unwrap();
        let u = update_pack::load_from(&packs).expect("the pack is read again");
        assert_eq!(u.versions, nv());
        assert!(u.regions.is_some() && u.locales.is_some() && u.scams.is_some() && u.prompts.is_some(), "every part is newer than built-in");
        assert!(!update_pack::has_incoming(&packs));
        let mut snap = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
        update_pack::put(&mut snap, Some(u));
        assert_eq!(update_pack::versions_of(&snap), nv());
        // Broken on disk: the built-in data.
        let mut b = std::fs::read(packs.join(VPK)).unwrap();
        b.truncate(b.len() - 10);
        std::fs::write(packs.join(VPK), b).unwrap();
        assert!(update_pack::load_from(&packs).is_none());
    }

    /// "Restore" deletes the pack and the files 2.4 downloaded; the language
    /// packs stay. A pack that cannot be deleted keeps everything as it is.
    #[tokio::test]
    async fn a_restore_deletes_the_downloads_and_keeps_the_language_packs() {
        let d = tmp();
        let packs = d.0.join("packs");
        let s = release_of(next_pack(), nv());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        for f in update_pack::LEGACY_FILES {
            std::fs::write(packs.join(f), b"2.4").unwrap();
        }
        let extras = locales_store::extras_dir(&packs);
        std::fs::create_dir_all(&extras).unwrap();
        std::fs::write(extras.join("lang-it.json.gz"), b"kept").unwrap();
        // The pack cannot be deleted (a folder is in its place).
        std::fs::remove_file(packs.join(VPK)).unwrap();
        std::fs::create_dir(packs.join(VPK)).unwrap();
        assert_eq!(restore_all(&packs), "io");
        assert_eq!(update_pack::versions_in_use(), nv(), "still the pack");
        std::fs::remove_dir(packs.join(VPK)).unwrap();
        assert_eq!(restore_all(&packs), "restored");
        assert_eq!(update_pack::versions_in_use(), v0());
        let left: Vec<String> = std::fs::read_dir(&packs).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["extras"], "only the language packs stay");
        assert!(extras.join("lang-it.json.gz").exists());
        assert_eq!(restore_all(&packs), "restored", "nothing to delete is fine");
    }

    /// An upgrade from 2.4 with its downloads on disk (newer than this
    /// Bageo's built-in data): never read; the built-in data until a pack is
    /// downloaded, which works as on a new install.
    #[tokio::test]
    async fn an_upgrade_from_2_4_does_not_read_its_downloads() {
        let d = tmp();
        let packs = d.0.join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        let mut bundle: Value = serde_json::from_str(packs_store::builtin_json()).unwrap();
        bundle["version"] = (v0().packs + 5).into();
        std::fs::write(packs.join("bageo-pack.json"), serde_json::to_vec(&bundle).unwrap()).unwrap();
        std::fs::write(packs.join("bageo-locales.json.gz"), locales_store::testing::builtin_gz_at(v0().locales + 5)).unwrap();
        std::fs::write(packs.join("bageo-scams.json.gz"), bageo_packs::pack_scams(&crate::scam_db::builtin_bundle_for_test()).unwrap()).unwrap();
        std::fs::write(packs.join("bageo-prompts.json.gz"), b"2.4 prompts").unwrap();
        std::fs::write(packs.join(".incoming-locales-1-2.json.gz"), b"half").unwrap();
        assert!(update_pack::load_from(&packs).is_none(), "nothing of 2.4's is read");
        assert!(!packs.join(".incoming-locales-1-2.json.gz").exists(), "2.4's unfinished downloads are cleared");
        assert_eq!(update_pack::versions_in_use(), v0());
        let s = release_of(next_pack(), nv());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(update_pack::load_from(&packs).map(|u| u.versions), Some(nv()));
        assert_eq!(restore_all(&packs), "restored");
        assert!(update_pack::LEGACY_FILES.iter().all(|f| !packs.join(f).exists()));
    }

    /// What a download carries reaches the next call in many languages, most
    /// of them not Chinese: the call wording of nine other languages, a
    /// region's habits in English and Chinese, prompt texts in six languages.
    #[tokio::test]
    async fn a_downloads_data_reads_back_in_many_languages() {
        use crate::locale::{Ext, Lang};
        let d = tmp();
        let hellos = [
            ("it", "Pronto, chi parla?"),
            ("ru", "Алло, слушаю вас."),
            ("el", "Εμπρός, ποιος είναι;"),
            ("id", "Halo, dengan siapa?"),
            ("vi", "A lô, ai đấy ạ?"),
            ("hi", "हैलो, कौन बोल रहे हैं?"),
            ("ar", "ألو، من المتكلم؟"),
            ("he", "הלו, מי מדבר?"),
            ("th", "ฮัลโหล ใครพูดครับ"),
        ];
        let texts = [
            ("ja", "short_text_language", "言葉はふだんの話し言葉の日本語で。"),
            ("ko", "short_text_language", "말은 평소에 쓰는 구어체 한국어로 합니다."),
            ("de", "short_text_language", "Sprich ganz normales, gesprochenes Deutsch wie am Telefon."),
            ("fr", "short_text_language", "Parle un français de tous les jours, celui du téléphone."),
            ("en", "read_line", "Read this line exactly, word for word: \"{line}\""),
            ("zh-TW", "kick_open_abroad", "，這通電話是從國外打來的"),
        ];
        let mut parts = update_pack::testing::Parts::builtin_at(nv());
        for (lang, key, text) in texts {
            parts = parts.text(lang, key, text);
        }
        for (code, hello) in hellos {
            parts.locales["langs"][code]["speech"]["hello"] = hello.into();
        }
        parts.regions["regions"]["jp"]["habits"]["en"] = "Say the year first, then month and day.".into();
        parts.regions["regions"]["tw"]["habits"]["zh"] = "日期照年月日的順序說。".into();
        let s = release_of(parts.build(), nv());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        let mut read = Vec::new();
        for (code, hello) in hellos {
            let got = crate::locale::phrases(Lang::Ext(Ext::from_code(code).unwrap())).hello.to_string();
            assert_eq!(got, hello, "{code}");
            read.push(code);
        }
        for (lang, key, text) in texts {
            assert_eq!(crate::prompt_book::testing::handle(&format!("{lang}/{key}")).get(), text, "{lang}/{key}");
            read.push(lang);
        }
        let t = packs_store::current();
        assert_eq!(t.region("jp").unwrap().habits.en, "Say the year first, then month and day.");
        assert_eq!(t.region("tw").unwrap().habits.zh, "日期照年月日的順序說。");
        read.extend(["en", "zh-TW"]);
        assert!(read.iter().filter(|l| !l.starts_with("zh")).count() * 2 > read.len(), "{read:?}");
    }

    /// More downloads than the 8 a run once allowed, with no restart: each
    /// replaced pack is freed once no call holds it; one a call holds stays
    /// until the call ends.
    #[tokio::test]
    async fn packs_replaced_again_and_again_are_freed() {
        let d = tmp();
        let packs = d.0.join("packs");
        std::fs::create_dir_all(&packs).unwrap();
        let mut old = Vec::new();
        let mut held_by_a_call = None;
        for i in 1..=10u64 {
            let b = v0();
            let v = Versions { packs: b.packs + i, locales: b.locales + i, scams: b.scams + i, prompts: b.prompts + i };
            let body = update_pack::testing::Parts::builtin_at(v).text("ja", "short_text_language", &format!("言葉はふだんの日本語で{i}。")).build();
            let staged = update_pack::incoming_path(&packs);
            std::fs::write(&staged, &body).unwrap();
            assert_eq!(update_pack::install(&packs, &staged, v, &format!("{:x}", Sha256::digest(&body))).unwrap(), v);
            let snap = crate::call_snap::for_this_call();
            let u = snap.update.clone().unwrap();
            old.push((
                std::sync::Arc::downgrade(&u),
                std::sync::Arc::downgrade(&snap.regions),
                std::sync::Arc::downgrade(&snap.locales),
                std::sync::Arc::downgrade(&snap.prompts),
            ));
            if i == 3 {
                held_by_a_call = Some(snap);
            }
        }
        let alive = |w: &(std::sync::Weak<update_pack::Update>, std::sync::Weak<packs_store::Table>, std::sync::Weak<locales_store::LocaleTable>, std::sync::Weak<crate::prompt_book::Overrides>)| {
            w.0.upgrade().is_some() || w.1.upgrade().is_some() || w.2.upgrade().is_some() || w.3.upgrade().is_some()
        };
        let still: Vec<usize> = old.iter().enumerate().filter(|(_, w)| alive(w)).map(|(i, _)| i + 1).collect();
        assert_eq!(still, [3, 10], "only the pack a call holds and the one in use");
        drop(held_by_a_call);
        assert!(!alive(&old[2]), "freed when the call ends");
    }

    #[test]
    fn only_github_release_addresses_are_allowed() {
        for ok in [
            "https://github.com/h4lo-void/bageo-packs/releases/latest/download/bageo-pack-index.json",
            "https://GitHub.COM/h4lo-void/bageo-packs/releases/download/v1/bageo-pack.json",
            "https://github.com:443/h4lo-void/bageo-packs/releases/download/v1/bageo-pack.json",
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/1?X-Amz-Signature=x",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r",
        ] {
            assert!(url_allowed(ok), "{ok}");
        }
        for no in [
            "http://github.com/h4lo-void/bageo-packs/releases/download/v1/x.json",
            "https://github.com./h4lo-void/bageo-packs/releases/download/v1/x.json",
            "https://objects.githubusercontent.com./x",
            "https://user@github.com/h4lo-void/bageo-packs/releases/download/v1/x.json",
            "https://user:pw@objects.githubusercontent.com/x",
            "https://github.com@evil.example/h4lo-void/bageo-packs/releases/download/v1/x.json",
            "https://github.com\\@evil.example/x",
            "https://github.com:8443/h4lo-void/bageo-packs/releases/download/v1/x.json",
            "https://objects.githubusercontent.com:444/x",
            "https://evil.github.com.attacker.example/h4lo-void/bageo-packs/releases/x",
            "https://github.com.attacker.example/h4lo-void/bageo-packs/releases/x",
            "https://evil.github.com/h4lo-void/bageo-packs/releases/x",
            "https://evil.objects.githubusercontent.com/x",
            "https://raw.githubusercontent.com/h4lo-void/bageo-packs/main/x.json",
            "https://gіthub.com/h4lo-void/bageo-packs/releases/x",
            "https://githսb.com/h4lo-void/bageo-packs/releases/x",
            "https://xn--github-8ya.com/h4lo-void/bageo-packs/releases/x",
            "https://140.82.112.3/h4lo-void/bageo-packs/releases/x",
            "https://[::1]/h4lo-void/bageo-packs/releases/x",
            "https://github.com/someone/else/releases/download/v1/x.json",
            "https://github.com/h4lo-void/bageo-packs-evil/releases/download/v1/x.json",
            "https://github.com/h4lo-void/bageo-packs/releases/../../../evil/x.json",
            "https://github.com/h4lo-void/bageo-packs/archive/main.zip",
            "file:///etc/passwd",
            "github.com/h4lo-void/bageo-packs/releases/x",
            "",
        ] {
            assert!(!url_allowed(no), "{no}");
        }
    }

    #[test]
    fn the_pack_comes_from_the_release_of_its_index() {
        let src = Source::official();
        let tagged = Url::parse(&format!("{RELEASES}/download/v2026112101/{INDEX_NAME}")).unwrap();
        let latest = Url::parse(&src.index_url()).unwrap();
        assert_eq!(src.release_file_url(&[latest.clone(), tagged], INDEX_NAME, VPK).unwrap().as_str(), format!("{RELEASES}/download/v2026112101/{VPK}"));
        assert_eq!(src.release_file_url(&[latest.clone()], INDEX_NAME, VPK).unwrap().as_str(), format!("{RELEASES}/latest/download/{VPK}"));
        assert!(src.release_file_url(&[latest], INDEX_NAME, "../x.vpk").is_none());
        assert_eq!(version_date(2026112001), "2026-11-20");
        assert_eq!(version_date(0), "");
    }

    fn redirecting(to: String) -> Server {
        Server::start(move |path| if path == LATEST { Reply::Redirect(to.clone()) } else { Reply::NotFound })
    }

    #[tokio::test]
    async fn a_redirect_to_another_site_is_refused() {
        for to in [
            "https://evil.example/bageo-pack-index.json",
            "https://github.com.attacker.example/h4lo-void/bageo-packs/releases/download/v9/bageo-pack-index.json",
            "https://raw.githubusercontent.com/h4lo-void/bageo-packs/main/bageo-pack-index.json",
            "https://github.com/someone/else/releases/download/v9/bageo-pack-index.json",
        ] {
            let d = tmp();
            let s = redirecting(to.to_string());
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack, "{to}");
            assert_eq!(s.hits.lock().unwrap().len(), 1, "{to}");
        }
        // Another name for the same test server is another site too.
        let d = tmp();
        let s = Server::start(|path| if path == LATEST { Reply::Redirect("http://localhost:1/x".into()) } else { Reply::NotFound });
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
    }

    #[tokio::test]
    async fn a_redirect_of_the_pack_to_another_site_or_plain_http_is_refused() {
        let body = next_pack();
        for to in [
            "https://evil.example/bageo-update.vpk",
            "https://objects.githubusercontent.com.attacker.example/bageo-update.vpk",
            "https://raw.githubusercontent.com/h4lo-void/bageo-packs/main/bageo-update.vpk",
            "http://objects.githubusercontent.com/bageo-update.vpk",
            "http://github.com/h4lo-void/bageo-packs/releases/download/v9/bageo-update.vpk",
        ] {
            let d = tmp();
            let s = pack_step(index_with(Some(entry(&body, nv()))), move || Reply::Redirect(to.to_string()));
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack, "{to}");
            assert_eq!(s.asked(VPK), 1, "{to}");
            assert!(empty(&d.0), "{to}");
        }
    }

    #[tokio::test]
    async fn a_redirect_to_plain_http_is_refused() {
        let d = tmp();
        let s = redirecting("http://github.com/h4lo-void/bageo-packs/releases/download/v9/bageo-pack-index.json".into());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        let s = redirecting("http://objects.githubusercontent.com/x".into());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert!(empty(&d.0));
    }

    /// The index after this many redirects.
    fn hops(redirects: usize, index: Value, body: Vec<u8>) -> Server {
        let index = serde_json::to_vec(&index).unwrap();
        let hop = |i: usize, n: usize| if i < n { format!("/h4lo-void/bageo-packs/releases/hop/{i}") } else { format!("{TAGGED}{INDEX_NAME}") };
        Server::start(move |path| {
            if path == LATEST {
                Reply::Redirect(hop(1, redirects))
            } else if let Some(i) = path.strip_prefix("/h4lo-void/bageo-packs/releases/hop/").and_then(|i| i.parse::<usize>().ok()) {
                Reply::Redirect(hop(i + 1, redirects))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(index.clone())
            } else if path == format!("{TAGGED}{VPK}") {
                Reply::Body(body.clone())
            } else {
                Reply::NotFound
            }
        })
    }

    #[tokio::test]
    async fn more_than_five_redirects_are_refused() {
        let body = next_pack();
        let d = tmp();
        let s = hops(5, index_with(Some(entry(&body, nv()))), body.clone());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs), "five are fine");
        let d = tmp();
        let s = hops(6, index_with(Some(entry(&body, nv()))), body.clone());
        assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
        assert_eq!(s.asked(INDEX_NAME), 1, "only the latest/ link: the index itself was never asked");
        assert!(empty(&d.0));
    }

    #[tokio::test]
    async fn an_index_over_its_limit_is_refused() {
        let body = next_pack();
        // An index over 16 KiB, with or without a length.
        let mut big = serde_json::to_vec(&index_with(Some(entry(&body, nv())))).unwrap();
        big.extend(vec![b' '; 17 * 1024]);
        for reply in [0, 1] {
            let d = tmp();
            let big = big.clone();
            let s = Server::start(move |path| match (path == LATEST, reply) {
                (true, 0) => Reply::Body(big.clone()),
                (true, _) => Reply::Endless,
                _ => Reply::NotFound,
            });
            assert_eq!(run(&s.source(), &d.0).await, Outcome::BadPack);
            assert!(empty(&d.0));
        }
    }

    // ---- the index's signature ----

    const SIG: &str = "bageo-pack-index.json.sig2";

    /// A release whose index is served as `served` and whose signature file
    /// answers whatever `sig` says.
    fn release_with_sig(served: Vec<u8>, pack: Vec<u8>, sig: impl Fn() -> Reply + Send + 'static) -> Server {
        Server::start_raw(move |path| {
            if path == LATEST {
                Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(served.clone())
            } else if path == format!("{TAGGED}{SIG}") {
                sig()
            } else if path == format!("{TAGGED}{VPK}") {
                Reply::Body(pack.clone())
            } else {
                Reply::NotFound
            }
        })
    }

    /// An update whose index is fine but for its signature.
    fn good_update() -> (Vec<u8>, Vec<u8>) {
        let body = next_pack();
        let index = serde_json::to_vec(&index_with(Some(entry(&body, nv())))).unwrap();
        (index, body)
    }

    /// Refused as a bad file: nothing past the signature asked, nothing left.
    async fn refused(src: &Source, s: &Server, what: &str) {
        let d = tmp();
        assert_eq!(run(src, &d.0).await, Outcome::BadPack, "{what}");
        assert_eq!(s.asked(VPK), 0, "{what}: the pack was never asked");
        assert!(empty(&d.0), "{what}: nothing left behind");
    }

    #[tokio::test]
    async fn a_signed_index_is_used_and_its_signature_comes_from_its_release() {
        let (index, body) = good_update();
        let sig = test_key().sign(INDEX_NAME, &index);
        let s = release_with_sig(index, body, move || Reply::Body(sig.clone()));
        let d = tmp();
        assert_eq!(run(&s.source(), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(s.asked(&format!("{TAGGED}{SIG}")), 1, "the signature of the index's own release");
        assert_eq!(s.asked(&format!("{TAGGED}{VPK}")), 1);
    }

    #[tokio::test]
    async fn an_index_without_a_signature_is_refused() {
        let (index, body) = good_update();
        let s = release_with_sig(index.clone(), body.clone(), || Reply::NotFound);
        refused(&s.source(), &s, "no signature").await;
        assert_eq!(s.asked(SIG), 1);
        // A signature elsewhere is no signature either.
        for to in ["https://evil.example/bageo-pack-index.json.sig2", "https://raw.githubusercontent.com/h4lo-void/bageo-packs/main/bageo-pack-index.json.sig2"] {
            let s = release_with_sig(index.clone(), body.clone(), move || Reply::Redirect(to.to_string()));
            refused(&s.source(), &s, to).await;
        }
    }

    #[tokio::test]
    async fn an_empty_oversized_or_garbled_signature_is_refused() {
        let (index, body) = good_update();
        let good = test_key().sign(INDEX_NAME, &index);
        let mut padded = good.clone();
        padded.resize(signing::MAX_SIG2_BYTES as usize + 1, b'\n');
        fn answer(f: impl Fn() -> Reply + Send + 'static) -> Box<dyn Fn() -> Reply + Send> {
            Box::new(f)
        }
        let whole = index.clone();
        let cases = [
            ("empty", answer(|| Reply::Body(Vec::new()))),
            ("over its limit", answer(move || Reply::Body(padded.clone()))),
            ("endless", answer(|| Reply::Endless)),
            ("cut short", answer(move || Reply::Cut(good.len(), good[..good.len() / 2].to_vec()))),
            ("not hex", answer(|| Reply::Body(vec![b'z'; 128]))),
            ("the index itself", answer(move || Reply::Body(whole.clone()))),
        ];
        for (what, sig) in cases {
            let s = release_with_sig(index.clone(), body.clone(), sig);
            let d = tmp();
            let out = run(&s.source(), &d.0).await;
            let want = if what == "cut short" { matches!(out, Outcome::BadPack | Outcome::Offline) } else { out == Outcome::BadPack };
            assert!(want, "{what}: {out:?}");
            assert_eq!(s.asked(VPK), 0, "{what}");
            assert!(empty(&d.0), "{what}");
        }
    }

    #[tokio::test]
    async fn an_index_signed_with_another_key_is_refused() {
        let (index, body) = good_update();
        let sig = TestKey::fresh().sign(INDEX_NAME, &index);
        let s = release_with_sig(index, body, move || Reply::Body(sig.clone()));
        refused(&s.source(), &s, "another key").await;
    }

    #[tokio::test]
    async fn an_index_changed_after_signing_is_refused() {
        let (index, body) = good_update();
        let sig = test_key().sign(INDEX_NAME, &index);
        // One bit anywhere.
        for at in [0, index.len() / 2, index.len() - 1] {
            let mut flipped = index.clone();
            flipped[at] ^= 0x01;
            let sig = sig.clone();
            let s = release_with_sig(flipped, body.clone(), move || Reply::Body(sig.clone()));
            refused(&s.source(), &s, &format!("bit at {at}")).await;
        }
        // The data pack's entry pointing elsewhere, signed for the old index.
        let mut v: Value = serde_json::from_slice(&index).unwrap();
        v["core_vpk"]["sha256"] = json!(format!("{:x}", Sha256::digest(b"other")));
        let changed = serde_json::to_vec(&v).unwrap();
        let s = release_with_sig(changed.clone(), body.clone(), {
            let sig = sig.clone();
            move || Reply::Body(sig.clone())
        });
        refused(&s.source(), &s, "changed entry").await;
    }

    #[tokio::test]
    async fn the_signature_of_another_index_is_refused() {
        let (index, body) = good_update();
        // The same bytes signed as another index of the releases (the voice
        // list older versions read, the extras index).
        for other in [OLD_VOICE_INDEX, crate::extras::INDEX_NAME] {
            let sig = test_key().sign(other, &index);
            let s = release_with_sig(index.clone(), body.clone(), move || Reply::Body(sig.clone()));
            refused(&s.source(), &s, other).await;
        }
    }

    #[tokio::test]
    async fn no_key_in_the_program_refuses_every_update() {
        let (index, body) = good_update();
        let sig = test_key().sign(INDEX_NAME, &index);
        let s = release_with_sig(index, body, move || Reply::Body(sig.clone()));
        refused(&s.source().with_keys(Vec::new()), &s, "no key").await;
        assert!(s.hits.lock().unwrap().is_empty(), "nothing is even asked");
        assert_eq!(update_pack::versions_in_use(), v0());
        assert!(Source::official().keys().len() <= 2);
    }

    #[tokio::test]
    async fn either_of_two_keys_is_accepted() {
        let (old, new) = (TestKey::fresh(), TestKey::fresh());
        let trusted = vec![old.public, new.public];
        for (which, signer) in [("old", &old), ("new", &new)] {
            let (index, body) = good_update();
            let sig = signer.sign(INDEX_NAME, &index);
            let s = release_with_sig(index, body, move || Reply::Body(sig.clone()));
            let other = if which == "old" { new.public } else { old.public };
            refused(&s.source().with_keys(vec![other]), &s, &format!("{which} key not trusted")).await;
            let d = tmp();
            crate::call_snap::publish(|s| update_pack::put(s, None));
            assert_eq!(run(&s.source().with_keys(trusted.clone()), &d.0).await, Outcome::Updated(nv().packs), "{which}");
        }
    }

    // ---- release numbers, expiry and the key list ----

    /// A release serving `index` with the stamped signature `sig2`, the pack,
    /// and the key list (its body and `.sig`) when there is one.
    fn release_full(index: Vec<u8>, pack: Vec<u8>, sig2: Vec<u8>, keys: Option<(Vec<u8>, Option<Vec<u8>>)>) -> Server {
        Server::start_raw(move |path| {
            if path == LATEST {
                return Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"));
            }
            match path.strip_prefix(TAGGED) {
                Some(INDEX_NAME) => Reply::Body(index.clone()),
                Some(SIG) => Reply::Body(sig2.clone()),
                Some(VPK) => Reply::Body(pack.clone()),
                Some(signing::KEYS_FILE) => keys.as_ref().map_or(Reply::NotFound, |k| Reply::Body(k.0.clone())),
                Some("bageo-keys.json.sig") => keys.as_ref().and_then(|k| k.1.clone()).map_or(Reply::NotFound, Reply::Body),
                _ => Reply::NotFound,
            }
        })
    }

    /// The first release number of the day `days` from today.
    fn seq_on(days: i64) -> u64 {
        dated(days)
    }

    #[tokio::test]
    async fn only_the_stamped_signature_counts() {
        let (index, body) = good_update();
        let plain = test_key().sign_plain(INDEX_NAME, &index);
        let s = release_with_sig(index.clone(), body.clone(), || Reply::NotFound);
        let s2 = Server::start_raw(move |path| {
            if path == LATEST {
                Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(index.clone())
            } else if path == format!("{TAGGED}{INDEX_NAME}.sig") {
                Reply::Body(plain.clone())
            } else if path == format!("{TAGGED}{VPK}") {
                Reply::Body(body.clone())
            } else {
                Reply::NotFound
            }
        });
        refused(&s.source(), &s, "no stamped signature").await;
        refused(&s2.source(), &s2, "only the plain signature").await;
        assert_eq!(s2.asked(SIG), 1, "the stamped one is asked");
        assert_eq!(s2.asked(&format!("{INDEX_NAME}.sig")), 0, "the plain one is not");
    }

    /// An index past its expiry is stale: nothing is downloaded, nothing
    /// changes, and the console says so; one still valid installs.
    #[tokio::test]
    async fn an_expired_index_is_stale_and_changes_nothing() {
        let (index, body) = good_update();
        let now = bageo_packs::util::now_secs();
        for (what, issued_days_ago, days) in [("expired ten days ago", 100, 90), ("expired a second ago", 1, 1)] {
            let stamp = Stamp { seq: bageo_packs::util::today_version(), issued: now - issued_days_ago * 86_400 - 1, expires: now - (issued_days_ago - i64::from(days)) * 86_400 - 1 };
            assert!(stamp.sound(), "{what}");
            let s = release_full(index.clone(), body.clone(), test_key().sign_stamped(INDEX_NAME, &index, &stamp), None);
            let d = tmp();
            assert_eq!(run(&s.source(), &d.0).await, Outcome::Stale, "{what}");
            assert_eq!(Outcome::Stale.code(), "stale");
            assert_eq!(s.asked(VPK), 0, "{what}");
            assert!(empty(&d.0), "{what}");
            assert_eq!(update_pack::versions_in_use(), v0(), "{what}");
        }
        let s = release_full(index.clone(), body.clone(), test_key().sign_stamped(INDEX_NAME, &index, &stamp_of(seq_on(0), 1)), None);
        assert_eq!(run(&s.source(), &tmp().0).await, Outcome::Updated(nv().packs), "valid one more day");
    }

    /// The highest release number used is kept outside the packs folder:
    /// a lower one is refused before anything is downloaded, also after
    /// "Restore the built-in version"; a number later than tomorrow is never
    /// taken in.
    #[tokio::test]
    async fn a_release_number_lower_than_one_used_is_refused() {
        let d = tmp();
        let trust = d.0.join(crate::update_trust::FILE);
        let src = |s: &Server| s.source().with_trust(trust.clone());
        let (index, body) = good_update();
        let at = |seq: u64| test_key().sign_stamped(INDEX_NAME, &index, &stamp_of(seq, 90));
        let s = release_full(index.clone(), body.clone(), at(seq_on(0)), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(crate::update_trust::load(&trust).unwrap().seen(INDEX_NAME), seq_on(0));
        // Back to the built-in data: the number stays.
        assert_eq!(restore_all(&d.0.join("packs")), "restored");
        assert_eq!(crate::update_trust::load(&trust).unwrap().seen(INDEX_NAME), seq_on(0));
        // Yesterday's release played back now: refused, though signed and valid.
        let s = release_full(index.clone(), body.clone(), at(seq_on(-1)), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        assert_eq!(s.asked(VPK), 0);
        assert_eq!(update_pack::versions_in_use(), v0());
        // A number past tomorrow: refused, and not remembered.
        let s = release_full(index.clone(), body.clone(), at(seq_on(3)), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        assert_eq!(crate::update_trust::load(&trust).unwrap().seen(INDEX_NAME), seq_on(0));
        // Today's again, and tomorrow's: used; the number goes up.
        let s = release_full(index.clone(), body.clone(), at(seq_on(0)), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::Updated(nv().packs));
        let s = release_full(index.clone(), body.clone(), at(seq_on(1)), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::UpToDate);
        assert_eq!(crate::update_trust::load(&trust).unwrap().seen(INDEX_NAME), seq_on(1));
        // Other indexes keep numbers of their own.
        assert_eq!(crate::update_trust::load(&trust).unwrap().seen(OLD_VOICE_INDEX), 0);
    }

    /// The emergency: the index key leaked. A key list signed with both
    /// backup keys revokes it and trusts its replacement; from then on the
    /// leaked key is refused, also by releases without the list. One backup
    /// key alone, or one with the leaked key, signs nothing that counts.
    #[tokio::test]
    async fn a_key_list_from_both_backup_keys_revokes_a_leaked_key() {
        let d = tmp();
        let trust = d.0.join(crate::update_trust::FILE);
        let (leaked, new, b1, b2) = (TestKey::fresh(), TestKey::fresh(), TestKey::fresh(), TestKey::fresh());
        let src = |s: &Server| s.source().with_keys(vec![leaked.public]).with_backup(vec![b1.public, b2.public], Vec::new()).with_trust(trust.clone());
        let (index, body) = good_update();
        let list = KeyStatement { seq: seq_on(0), keys: vec![new.public], revoked: vec![leaked.public] };
        let by = |k: &TestKey| k.sign(INDEX_NAME, &index);
        // No list yet: the built-in key; the list is asked for.
        let s = release_full(index.clone(), body.clone(), by(&leaked), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(s.asked(signing::KEYS_FILE), 1);
        // One backup key, one backup key with the leaked index key, the same
        // backup key twice over, no signature: the check fails, nothing kept.
        let (lb, one) = sign_keys_by(&[&b1], &list);
        let (_, with_leaked) = sign_keys_by(&[&b1, &leaked], &list);
        let (_, twice) = sign_keys_by(&[&b2, &b2], &list);
        for (what, sig) in [("one backup key", Some(one)), ("with the index key", Some(with_leaked)), ("the same key twice", Some(twice)), ("no signature", None)] {
            let s = release_full(index.clone(), body.clone(), by(&new), Some((lb.clone(), sig)));
            assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack, "{what}");
        }
        assert!(crate::update_trust::load(&trust).unwrap().statement().is_none());
        // Both backup keys: the leaked key is refused at once.
        let (lb, ls) = sign_keys_by(&[&b1, &b2], &list);
        let s = release_full(index.clone(), body.clone(), by(&leaked), Some((lb.clone(), Some(ls.clone()))));
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        assert_eq!(crate::update_trust::load(&trust).unwrap().statement(), Some(&list), "kept");
        // A release without the list: the kept one is in force.
        let s = release_full(index.clone(), body.clone(), by(&leaked), None);
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        // The replacement key works, with or without the list in the release.
        for keys in [None, Some((lb.clone(), Some(ls.clone())))] {
            let s = release_full(index.clone(), body.clone(), by(&new), keys);
            assert_eq!(run(&src(&s), &d.0).await, Outcome::UpToDate);
        }
        // An older list cannot bring the leaked key back.
        let old_list = KeyStatement { seq: seq_on(-1), keys: vec![leaked.public], revoked: vec![] };
        let (ob, os) = sign_keys_by(&[&b1, &b2], &old_list);
        let s = release_full(index.clone(), body.clone(), by(&leaked), Some((ob, Some(os))));
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        assert_eq!(crate::update_trust::load(&trust).unwrap().statement(), Some(&list));
    }

    /// A backup key a list revokes is not used again: with one backup key
    /// left no later list counts, whoever signed it.
    #[tokio::test]
    async fn a_backup_key_a_list_revokes_is_not_used_again() {
        let d = tmp();
        let trust = d.0.join(crate::update_trust::FILE);
        let (b1, b2, x) = (TestKey::fresh(), TestKey::fresh(), TestKey::fresh());
        let src = |s: &Server| s.source().with_backup(vec![b1.public, b2.public], Vec::new()).with_trust(trust.clone());
        let (index, body) = good_update();
        let revoke_b1 = KeyStatement { seq: seq_on(-1), keys: vec![], revoked: vec![b1.public] };
        let (rb, rs) = sign_keys_by(&[&b1, &b2], &revoke_b1);
        let s = release_full(index.clone(), body.clone(), test_key().sign(INDEX_NAME, &index), Some((rb, Some(rs))));
        assert_eq!(run(&src(&s), &d.0).await, Outcome::Updated(nv().packs));
        assert_eq!(src(&s).backup_keys(crate::update_trust::load(&trust).unwrap().statement()), vec![b2.public]);
        // A later list trusting another key, signed by both: not even asked for.
        let add_x = KeyStatement { seq: seq_on(0), keys: vec![x.public], revoked: vec![] };
        let (ab, asig) = sign_keys_by(&[&b1, &b2], &add_x);
        let s = release_full(index.clone(), body.clone(), x.sign(INDEX_NAME, &index), Some((ab, Some(asig))));
        assert_eq!(run(&src(&s), &d.0).await, Outcome::BadPack);
        assert_eq!(s.asked(signing::KEYS_FILE), 0);
        assert_eq!(crate::update_trust::load(&trust).unwrap().statement().map(|s| s.seq), Some(seq_on(-1)));
    }

    /// What is kept cannot be read, or does not read: every check stops
    /// before anything is asked, and the file is left as it was.
    #[tokio::test]
    async fn a_trust_file_that_cannot_be_read_stops_every_check() {
        let (index, body) = good_update();
        let s = release_full(index.clone(), body, test_key().sign(INDEX_NAME, &index), None);
        let d = tmp();
        let trust = d.0.join(crate::update_trust::FILE);
        std::fs::write(&trust, b"{not json").unwrap();
        assert_eq!(run(&s.source().with_trust(trust.clone()), &d.0).await, Outcome::BadPack);
        assert_eq!(std::fs::read(&trust).unwrap(), b"{not json");
        std::fs::remove_file(&trust).unwrap();
        std::fs::create_dir(&trust).unwrap();
        assert_eq!(run(&s.source().with_trust(trust.clone()), &d.0).await, Outcome::Io);
        assert!(trust.is_dir());
        assert!(s.hits.lock().unwrap().is_empty(), "nothing was asked");
        assert!(empty(&d.0));
    }

    /// A release build needs both backup keys; the variable must be exactly 1.
    #[test]
    fn a_release_build_is_told_by_the_variable() {
        assert!(is_one(Some("1")));
        assert!(!is_one(None) && !is_one(Some("")) && !is_one(Some("0")) && !is_one(Some("11")) && !is_one(Some("true")));
    }

    /// No backup key in the program: no key list is asked for, and one in the
    /// release changes nothing. A key the program revokes is never used.
    #[tokio::test]
    async fn without_a_backup_key_no_key_list_is_used_and_revoked_keys_are_refused() {
        let (index, body) = good_update();
        let (other, other2) = (TestKey::fresh(), TestKey::fresh());
        let list = KeyStatement { seq: seq_on(0), keys: vec![], revoked: vec![test_key().public] };
        let (lb, ls) = sign_keys_by(&[&other, &other2], &list);
        let s = release_full(index.clone(), body.clone(), test_key().sign(INDEX_NAME, &index), Some((lb.clone(), Some(ls.clone()))));
        assert_eq!(run(&s.source(), &tmp().0).await, Outcome::Updated(nv().packs));
        assert_eq!(s.asked(signing::KEYS_FILE), 0);
        assert!(Source::official().backup_keys(None).len() <= 2);
        // One backup key in the program is not enough to use any list.
        let s = release_full(index.clone(), body.clone(), test_key().sign(INDEX_NAME, &index), Some((lb, Some(ls))));
        assert_eq!(run(&s.source().with_backup(vec![other.public], Vec::new()), &tmp().0).await, Outcome::UpToDate);
        assert_eq!(s.asked(signing::KEYS_FILE), 0);
        // Revoked in the program: refused, nothing asked when no key is left.
        let s = release_full(index.clone(), body.clone(), test_key().sign(INDEX_NAME, &index), None);
        refused(&s.source().with_backup(Vec::new(), vec![test_key().public]), &s, "revoked").await;
        assert!(s.hits.lock().unwrap().is_empty());
        let s = release_full(index.clone(), body, test_key().sign(INDEX_NAME, &index), None);
        let both = s.source().with_keys(vec![test_key().public, other.public]).with_backup(Vec::new(), vec![test_key().public]);
        refused(&both, &s, "revoked, another key left").await;
        assert_eq!(s.asked(SIG), 1);
    }

    #[test]
    fn each_kind_of_data_reports_its_own_result() {
        assert_eq!(part_code(Outcome::Updated(1), 1, 2), "updated");
        assert_eq!(part_code(Outcome::Updated(1), 2, 2), "up_to_date");
        assert_eq!(part_code(Outcome::BadPack, 2, 2), "bad_pack");
        assert_eq!(part_code(Outcome::UpToDate, 2, 2), "up_to_date");
    }
}
