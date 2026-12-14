// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Signed release indexes. The bageo-packs release workflow signs every index
//! it publishes (bageo-pack-index.json, bageo-extras-index.json,
//! bageo-voices-index.json) with an Ed25519 key kept as a repository secret,
//! and uploads the signature next to it as `<index>.sig`. Bageo uses an index
//! only when its signature checks out with one of the keys written into the
//! program ([verify_index]).
//!
//! - What is signed is [signed_message]: a fixed label, the index's file name
//!   and its bytes as published. A signature therefore fits only that one
//!   index file: it cannot be moved to another index or another content.
//! - A `.sig` file is the 64-byte signature as 128 lowercase hex characters,
//!   optionally followed by one newline; at most [MAX_SIG_BYTES] are read.
//! - A signing key is its 32-byte Ed25519 seed as 64 lowercase hex
//!   characters; a public key is 64 lowercase hex characters too.
//!
//! Stamped signatures (`<index>.sig2`, [verify_index_v2]) also sign a
//! [Stamp]: the release number (the tag's YYYYMMDDNN), when the index was
//! signed and when it expires. Bageo uses an index only with a stamped
//! signature, before it expires ([check_stamp]) and when its number is not
//! lower than the highest one it has seen for that index. The plain `.sig` is
//! still published for Bageo versions that read only it.
//!
//! A release may also carry a key list ([KEYS_FILE]) signed with both
//! offline backup keys ([KEY_LIST_SIGNERS]), never with an index key: it
//! names keys that are no longer trusted (index or backup keys) and the index
//! keys that replace them ([KeyStatement], [trusted_keys],
//! [usable_backup_keys]). Its signature has its own label, so an index signature
//! can never pass for one, nor the other way round.
//!
//! Bageo's own release signs its SHA256SUMS.txt the same way
//! ([sign_program_file], [verify_program_file]) with a key of its own (never
//! the data's), under a label of its own; its release number is the version
//! ([program_seq]: x.y.z as x*1_000_000 + y*1_000 + z).

use std::fmt::{self, Write as _};
use std::path::Path;

use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};

use crate::{rule, Issue};

/// Appended to an index's file name to name its signature file.
pub const SIG_SUFFIX: &str = ".sig";
/// The environment variable `packs sign-index` reads the signing key from.
pub const SIGNING_KEY_ENV: &str = "BAGEO_PACKS_SIGNING_KEY";
/// A signature file larger than this is refused unread.
pub const MAX_SIG_BYTES: u64 = 256;
/// The first line of every signed message; a new layout gets a new label.
const LABEL: &[u8] = b"bageo-packs-index-v1\n";

/// An Ed25519 public key.
pub type PublicKey = [u8; 32];
/// An Ed25519 signing key (its seed).
pub type Seed = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigError {
    /// No key to check with: every index is refused.
    NoKey,
    /// The index name is not a plain file name.
    BadName,
    /// The signature file is empty, too long or not 128 hex characters.
    Malformed,
    /// No trusted key made this signature over this index.
    Mismatch,
    /// The signing key could not be used.
    BadKey,
    /// The stamp's release number or times cannot be used.
    BadStamp,
    /// The index is past its expiry.
    Expired,
    /// The index's release number is lower than one already seen.
    Older,
    /// The key list is not a well-formed key list.
    BadStatement,
}

impl fmt::Display for SigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SigError::NoKey => "this Bageo has no key to check updates with",
            SigError::BadName => "not a plain index file name",
            SigError::Malformed => "the signature file is not a signature",
            SigError::Mismatch => "the signature does not match",
            SigError::BadKey => "the signing key cannot be used",
            SigError::BadStamp => "the release number or dates of the signature cannot be used",
            SigError::Expired => "the index has expired",
            SigError::Older => "the index is older than one already used",
            SigError::BadStatement => "the key list is not a key list",
        })
    }
}

impl std::error::Error for SigError {}

/// An index file name: what the release lists, never a path.
fn plain_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The bytes a signature covers: the label, the index's file name, a newline
/// and the index exactly as published.
pub fn signed_message(index_name: &str, index: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(LABEL.len() + index_name.len() + 1 + index.len());
    m.extend_from_slice(LABEL);
    m.extend_from_slice(index_name.as_bytes());
    m.push(b'\n');
    m.extend_from_slice(index);
    m
}

const fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// Exactly 2*N lowercase hex characters.
fn decode_hex<const N: usize>(hex: &[u8]) -> Option<[u8; N]> {
    if hex.len() != 2 * N {
        return None;
    }
    let mut out = [0u8; N];
    for (o, pair) in out.iter_mut().zip(hex.chunks_exact(2)) {
        *o = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// Lowercase hex.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// A public key written into a program, as 64 lowercase hex characters; a
/// malformed one stops the build.
pub const fn public_key(hex: &str) -> PublicKey {
    let b = hex.as_bytes();
    assert!(b.len() == 64, "a public key is 64 hex characters");
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        match (nibble(b[2 * i]), nibble(b[2 * i + 1])) {
            (Some(hi), Some(lo)) => out[i] = (hi << 4) | lo,
            _ => panic!("a public key is lowercase hex"),
        }
        i += 1;
    }
    out
}

/// A public key read from a file: 64 lowercase hex characters, else None.
pub fn parse_public_key(hex: &str) -> Option<PublicKey> {
    decode_hex::<32>(hex.as_bytes())
}

/// The signature in a `.sig` file: 128 lowercase hex characters and at most
/// one newline after them.
pub fn parse_signature(file: &[u8]) -> Option<[u8; 64]> {
    decode_hex::<64>(file.strip_suffix(b"\n").unwrap_or(file))
}

/// A signing key as kept in a file or a secret: 64 lowercase hex characters,
/// spaces and newlines around them ignored.
pub fn parse_seed(text: &str) -> Option<Seed> {
    decode_hex::<32>(text.trim().as_bytes())
}

/// A new signing key from the system's random numbers.
pub fn new_seed() -> Result<Seed, SigError> {
    let mut seed = [0u8; 32];
    SystemRandom::new().fill(&mut seed).map_err(|_| SigError::BadKey)?;
    Ok(seed)
}

fn key_pair(seed: &Seed) -> Result<Ed25519KeyPair, SigError> {
    Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| SigError::BadKey)
}

/// The public key of a signing key.
pub fn public_key_of(seed: &Seed) -> Result<PublicKey, SigError> {
    let pair = key_pair(seed)?;
    let mut out = [0u8; 32];
    out.copy_from_slice(pair.public_key().as_ref());
    Ok(out)
}

/// The `.sig` file for the index `index_name` holding `index`.
pub fn sign_index(seed: &Seed, index_name: &str, index: &[u8]) -> Result<String, SigError> {
    if !plain_name(index_name) {
        return Err(SigError::BadName);
    }
    let sig = key_pair(seed)?.sign(&signed_message(index_name, index));
    Ok(format!("{}\n", to_hex(sig.as_ref())))
}

/// Checks the `.sig` file `sig_file` of the index `index_name` holding
/// `index` against `keys`; any one of them may have made it.
pub fn verify_index(index_name: &str, index: &[u8], sig_file: &[u8], keys: &[PublicKey]) -> Result<(), SigError> {
    if keys.is_empty() {
        return Err(SigError::NoKey);
    }
    if !plain_name(index_name) {
        return Err(SigError::BadName);
    }
    if sig_file.len() as u64 > MAX_SIG_BYTES {
        return Err(SigError::Malformed);
    }
    let sig = parse_signature(sig_file).ok_or(SigError::Malformed)?;
    let msg = signed_message(index_name, index);
    if keys.iter().any(|k| UnparsedPublicKey::new(&ED25519, k).verify(&msg, &sig).is_ok()) {
        Ok(())
    } else {
        Err(SigError::Mismatch)
    }
}

// ---- stamped signatures ----

/// Appended to an index's file name to name its stamped signature file.
pub const SIG2_SUFFIX: &str = ".sig2";
/// A stamped signature file larger than this is refused unread.
pub const MAX_SIG2_BYTES: u64 = 512;
/// The first line of every stamped message.
const LABEL2: &[u8] = b"bageo-packs-index-v2\n";
/// The longest an index may stay valid after it is signed.
pub const MAX_VALID_DAYS: u32 = 366;
/// How long `packs sign-index` makes an index valid unless told otherwise.
pub const DEFAULT_VALID_DAYS: u32 = 90;
const DAY: i64 = 86_400;

/// What a stamped signature signs besides the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// The release number, YYYYMMDDNN (the release tag's).
    pub seq: u64,
    /// When it was signed, in seconds since 1970-01-01 UTC.
    pub issued: i64,
    /// From this moment on (seconds since 1970-01-01 UTC) it is refused.
    pub expires: i64,
}

impl Stamp {
    /// The stamp of release `seq` signed at `issued`, valid for `valid_days`
    /// (1 to [MAX_VALID_DAYS]).
    pub fn new(seq: u64, issued: i64, valid_days: u32) -> Result<Stamp, SigError> {
        if !(1..=MAX_VALID_DAYS).contains(&valid_days) {
            return Err(SigError::BadStamp);
        }
        let s = Stamp { seq, issued, expires: issued.saturating_add(i64::from(valid_days) * DAY) };
        if s.sound() {
            Ok(s)
        } else {
            Err(SigError::BadStamp)
        }
    }

    /// A release number of the YYYYMMDDNN shape with a real date, a signing
    /// time after 1970, and an expiry after it at most [MAX_VALID_DAYS] later.
    pub fn sound(&self) -> bool {
        seq_shape(self.seq) && self.issued > 0 && self.expires > self.issued && self.expires - self.issued <= i64::from(MAX_VALID_DAYS) * DAY
    }
}

/// Ten digits starting with a real date.
fn seq_shape(v: u64) -> bool {
    (1_000_000_000..10_000_000_000).contains(&v) && crate::util::valid_date((v / 1_000_000) as i64, (v / 10_000 % 100) as u32, (v / 100 % 100) as u32)
}

/// Whether an index stamped so may be used at `now` (seconds since 1970) by
/// a Bageo whose highest release number seen for that index is `seen`: a
/// number later than tomorrow is [SigError::BadStamp] (one taken in would
/// make every later release look older), a lower one [SigError::Older], and
/// an index past its expiry [SigError::Expired].
pub fn check_stamp(stamp: &Stamp, now: i64, seen: u64) -> Result<(), SigError> {
    if !stamp.sound() || crate::util::data_version(stamp.seq, now.div_euclid(DAY)).is_err() {
        return Err(SigError::BadStamp);
    }
    if stamp.seq < seen {
        return Err(SigError::Older);
    }
    if now >= stamp.expires {
        return Err(SigError::Expired);
    }
    Ok(())
}

/// The bytes a stamped signature covers: its label, the index's file name,
/// the stamp, one field a line, and the index exactly as published.
pub fn signed_message_v2(index_name: &str, stamp: &Stamp, index: &[u8]) -> Vec<u8> {
    stamped_message(LABEL2, index_name, stamp, index)
}

fn stamped_message(label: &[u8], name: &str, stamp: &Stamp, body: &[u8]) -> Vec<u8> {
    let head = format!("{name}\nseq {}\nissued {}\nexpires {}\n", stamp.seq, stamp.issued, stamp.expires);
    let mut m = Vec::with_capacity(label.len() + head.len() + body.len());
    m.extend_from_slice(label);
    m.extend_from_slice(head.as_bytes());
    m.extend_from_slice(body);
    m
}

/// A `.sig2` file: one line of JSON.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sig2File {
    seq: u64,
    issued: i64,
    expires: i64,
    sig: String,
}

/// The stamp and the signature in a `.sig2` file (unchecked).
pub fn parse_stamped(file: &[u8]) -> Option<(Stamp, [u8; 64])> {
    let f: Sig2File = serde_json::from_slice(file).ok()?;
    let sig = decode_hex::<64>(f.sig.as_bytes())?;
    Some((Stamp { seq: f.seq, issued: f.issued, expires: f.expires }, sig))
}

/// The `.sig2` file for the index `index_name` holding `index`, stamped so.
pub fn sign_index_v2(seed: &Seed, index_name: &str, index: &[u8], stamp: &Stamp) -> Result<String, SigError> {
    if !plain_name(index_name) {
        return Err(SigError::BadName);
    }
    if !stamp.sound() {
        return Err(SigError::BadStamp);
    }
    let sig = key_pair(seed)?.sign(&signed_message_v2(index_name, stamp, index));
    let file = Sig2File { seq: stamp.seq, issued: stamp.issued, expires: stamp.expires, sig: to_hex(sig.as_ref()) };
    serde_json::to_string(&file).map(|s| format!("{s}\n")).map_err(|_| SigError::Malformed)
}

/// Checks the `.sig2` file `sig_file` of the index `index_name` holding
/// `index` against `keys` (any one of them may have made it) and returns its
/// stamp, which the caller still holds to [check_stamp].
pub fn verify_index_v2(index_name: &str, index: &[u8], sig_file: &[u8], keys: &[PublicKey]) -> Result<Stamp, SigError> {
    if keys.is_empty() {
        return Err(SigError::NoKey);
    }
    if !plain_name(index_name) {
        return Err(SigError::BadName);
    }
    if sig_file.len() as u64 > MAX_SIG2_BYTES {
        return Err(SigError::Malformed);
    }
    let (stamp, sig) = parse_stamped(sig_file).ok_or(SigError::Malformed)?;
    let msg = signed_message_v2(index_name, &stamp, index);
    if !keys.iter().any(|k| UnparsedPublicKey::new(&ED25519, k).verify(&msg, &sig).is_ok()) {
        return Err(SigError::Mismatch);
    }
    if !stamp.sound() {
        return Err(SigError::BadStamp);
    }
    Ok(stamp)
}

// ---- Bageo's own release files ----

/// The first line of every signed program file: a label of its own, so a
/// program signature never passes for an index signature or the other way round.
const PROGRAM_LABEL: &[u8] = b"bageo-program-file-v1\n";

/// The release number of Bageo `x.y.z` (each part 0 to 999, no leading
/// zero): `x*1_000_000 + y*1_000 + z`; None for anything else, 0.0.0 included.
pub fn program_seq(version: &str) -> Option<u64> {
    let mut parts = version.split('.');
    let mut seq = 0u64;
    for _ in 0..3 {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 || (p.len() > 1 && p.starts_with('0')) || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        seq = seq * 1_000 + p.parse::<u64>().ok()?;
    }
    (parts.next().is_none() && seq > 0).then_some(seq)
}

/// A program file's stamp: a release number of [program_seq]'s shape, a
/// signing time after 1970, and an expiry after it at most [MAX_VALID_DAYS] later.
pub fn program_stamp_sound(s: &Stamp) -> bool {
    (1..1_000_000_000).contains(&s.seq) && s.issued > 0 && s.expires > s.issued && s.expires - s.issued <= i64::from(MAX_VALID_DAYS) * DAY
}

/// The stamp of Bageo `version`'s file signed at `issued`, valid for
/// `valid_days` (1 to [MAX_VALID_DAYS]).
pub fn program_stamp(version: &str, issued: i64, valid_days: u32) -> Result<Stamp, SigError> {
    let seq = program_seq(version).ok_or(SigError::BadStamp)?;
    if !(1..=MAX_VALID_DAYS).contains(&valid_days) {
        return Err(SigError::BadStamp);
    }
    let s = Stamp { seq, issued, expires: issued.saturating_add(i64::from(valid_days) * DAY) };
    if program_stamp_sound(&s) {
        Ok(s)
    } else {
        Err(SigError::BadStamp)
    }
}

/// Whether a program file stamped so may be used at `now` by a Bageo whose
/// highest release number seen for Bageo's own files is `seen`: signed more
/// than a day ahead of `now` is [SigError::BadStamp], a lower number
/// [SigError::Older], past its expiry [SigError::Expired].
pub fn check_program_stamp(stamp: &Stamp, now: i64, seen: u64) -> Result<(), SigError> {
    if !program_stamp_sound(stamp) || stamp.issued > now.saturating_add(DAY) {
        return Err(SigError::BadStamp);
    }
    if stamp.seq < seen {
        return Err(SigError::Older);
    }
    if now >= stamp.expires {
        return Err(SigError::Expired);
    }
    Ok(())
}

/// The `.sig2` file of Bageo's release file `name` holding `body`, stamped
/// so ([program_stamp]); the same one-line JSON as an index's.
pub fn sign_program_file(seed: &Seed, name: &str, body: &[u8], stamp: &Stamp) -> Result<String, SigError> {
    if !plain_name(name) {
        return Err(SigError::BadName);
    }
    if !program_stamp_sound(stamp) {
        return Err(SigError::BadStamp);
    }
    let sig = key_pair(seed)?.sign(&stamped_message(PROGRAM_LABEL, name, stamp, body));
    let file = Sig2File { seq: stamp.seq, issued: stamp.issued, expires: stamp.expires, sig: to_hex(sig.as_ref()) };
    serde_json::to_string(&file).map(|s| format!("{s}\n")).map_err(|_| SigError::Malformed)
}

/// Checks the `.sig2` file `sig_file` of Bageo's release file `name` holding
/// `body` against `keys` and returns its stamp, which the caller still holds
/// to [check_program_stamp].
pub fn verify_program_file(name: &str, body: &[u8], sig_file: &[u8], keys: &[PublicKey]) -> Result<Stamp, SigError> {
    if keys.is_empty() {
        return Err(SigError::NoKey);
    }
    if !plain_name(name) {
        return Err(SigError::BadName);
    }
    if sig_file.len() as u64 > MAX_SIG2_BYTES {
        return Err(SigError::Malformed);
    }
    let (stamp, sig) = parse_stamped(sig_file).ok_or(SigError::Malformed)?;
    let msg = stamped_message(PROGRAM_LABEL, name, &stamp, body);
    if !keys.iter().any(|k| UnparsedPublicKey::new(&ED25519, k).verify(&msg, &sig).is_ok()) {
        return Err(SigError::Mismatch);
    }
    if !program_stamp_sound(&stamp) {
        return Err(SigError::BadStamp);
    }
    Ok(stamp)
}

// ---- the key list ----

/// The key list's file name in a release and in the bageo-packs `keys/`
/// folder; its signatures are in `<name>.sig` ([parse_key_signatures]).
pub const KEYS_FILE: &str = "bageo-keys.json";
/// A key list larger than this is refused unread.
pub const MAX_KEYS_BYTES: u64 = 4096;
/// The format of [KEYS_FILE] this build reads and writes.
pub const KEYS_FORMAT: u64 = 1;
/// New index keys one list may name.
pub const MAX_ADDED_KEYS: usize = 2;
/// Revoked keys one list may name.
pub const MAX_REVOKED_KEYS: usize = 16;
/// The first line of every signed key list.
const KEYS_LABEL: &[u8] = b"bageo-packs-keys-v1\n";

/// A key list: from release `seq` on, the keys in `revoked` (index or backup
/// keys) are no longer trusted and the index keys in `keys` are trusted
/// besides the built-in ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyStatement {
    pub seq: u64,
    pub keys: Vec<PublicKey>,
    pub revoked: Vec<PublicKey>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStatement {
    format: u64,
    seq: u64,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    revoked: Vec<String>,
}

/// Reads a key list: `{"format": 1, "seq": YYYYMMDDNN, "keys": [..], "revoked": [..]}`,
/// public keys as 64 lowercase hex characters, at most [MAX_ADDED_KEYS] and
/// [MAX_REVOKED_KEYS], none twice, none both trusted and revoked.
pub fn parse_key_statement(body: &[u8]) -> Result<KeyStatement, String> {
    if body.len() as u64 > MAX_KEYS_BYTES {
        return Err(format!("larger than {MAX_KEYS_BYTES} bytes"));
    }
    let raw: RawStatement = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if raw.format != KEYS_FORMAT {
        return Err(format!("format {} (this build reads {KEYS_FORMAT})", raw.format));
    }
    if !seq_shape(raw.seq) {
        return Err(format!("seq {} is not YYYYMMDDNN", raw.seq));
    }
    if raw.keys.len() > MAX_ADDED_KEYS || raw.revoked.len() > MAX_REVOKED_KEYS {
        return Err(format!("at most {MAX_ADDED_KEYS} keys and {MAX_REVOKED_KEYS} revoked keys"));
    }
    if raw.keys.is_empty() && raw.revoked.is_empty() {
        return Err("names no key".into());
    }
    let read = |list: &[String]| -> Result<Vec<PublicKey>, String> {
        let mut out: Vec<PublicKey> = Vec::new();
        for k in list {
            let key = parse_public_key(k).ok_or_else(|| format!("{k:?} is not a public key (64 lowercase hex characters)"))?;
            if out.contains(&key) {
                return Err(format!("{k} is listed twice"));
            }
            out.push(key);
        }
        Ok(out)
    };
    let (keys, revoked) = (read(&raw.keys)?, read(&raw.revoked)?);
    if let Some(k) = keys.iter().find(|k| revoked.contains(k)) {
        return Err(format!("{} is both trusted and revoked", to_hex(k)));
    }
    Ok(KeyStatement { seq: raw.seq, keys, revoked })
}

/// The key list as JSON text (keys in lowercase hex).
pub fn key_statement_json(st: &KeyStatement) -> String {
    let hex = |l: &[PublicKey]| l.iter().map(|k| to_hex(k)).collect::<Vec<_>>();
    let raw = RawStatement { format: KEYS_FORMAT, seq: st.seq, keys: hex(&st.keys), revoked: hex(&st.revoked) };
    serde_json::to_string_pretty(&raw).map(|s| format!("{s}\n")).unwrap_or_default()
}

/// The bytes a key list's signature covers: its label and the file as published.
pub fn signed_keys_message(body: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(KEYS_LABEL.len() + body.len());
    m.extend_from_slice(KEYS_LABEL);
    m.extend_from_slice(body);
    m
}

/// How many different backup keys must sign a key list: both of the two, so
/// one backup key on its own can neither trust a key nor revoke one.
pub const KEY_LIST_SIGNERS: usize = 2;
/// Signatures one key list's `.sig` may hold.
const MAX_KEY_LIST_SIGS: usize = 4;
/// A key list's `.sig` larger than this is refused unread.
pub const MAX_KEYS_SIG_BYTES: u64 = 1024;

/// The signatures in a key list's `.sig`: one line per backup key,
/// `<public key> <signature>` (64 and 128 lowercase hex characters), each
/// key once, at most four lines.
pub fn parse_key_signatures(file: &[u8]) -> Option<Vec<(PublicKey, [u8; 64])>> {
    if file.len() as u64 > MAX_KEYS_SIG_BYTES {
        return None;
    }
    let text = std::str::from_utf8(file).ok()?;
    let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(text).split('\n').collect();
    if lines.is_empty() || lines.len() > MAX_KEY_LIST_SIGS {
        return None;
    }
    let mut out: Vec<(PublicKey, [u8; 64])> = Vec::new();
    for line in lines {
        let (k, s) = line.split_once(' ')?;
        let (k, s) = (parse_public_key(k)?, decode_hex::<64>(s.as_bytes())?);
        if out.iter().any(|(o, _)| *o == k) {
            return None;
        }
        out.push((k, s));
    }
    Some(out)
}

fn key_signatures_text(sigs: &[(PublicKey, [u8; 64])]) -> String {
    sigs.iter().map(|(k, s)| format!("{} {}\n", to_hex(k), to_hex(s))).collect()
}

/// The key list's `.sig` with this backup key's signature added to the ones
/// in `existing` (the file another backup key already wrote, if any). Every
/// signature already there must be of this very list; one by this key is
/// replaced. A list that does not read is not signed.
pub fn add_key_signature(existing: Option<&[u8]>, seed: &Seed, body: &[u8]) -> Result<String, SigError> {
    parse_key_statement(body).map_err(|_| SigError::BadStatement)?;
    let msg = signed_keys_message(body);
    let mut sigs = match existing {
        Some(f) => parse_key_signatures(f).ok_or(SigError::Malformed)?,
        None => Vec::new(),
    };
    if sigs.iter().any(|(k, s)| UnparsedPublicKey::new(&ED25519, k).verify(&msg, s).is_err()) {
        return Err(SigError::Mismatch);
    }
    let pair = key_pair(seed)?;
    let mut public = [0u8; 32];
    public.copy_from_slice(pair.public_key().as_ref());
    let mut sig = [0u8; 64];
    sig.copy_from_slice(pair.sign(&msg).as_ref());
    sigs.retain(|(k, _)| *k != public);
    if sigs.len() >= MAX_KEY_LIST_SIGS {
        return Err(SigError::Malformed);
    }
    sigs.push((public, sig));
    Ok(key_signatures_text(&sigs))
}

/// The `.sig` file of the key list `body` holding this backup key's
/// signature alone.
pub fn sign_key_statement(seed: &Seed, body: &[u8]) -> Result<String, SigError> {
    add_key_signature(None, seed, body)
}

/// Checks the key list `body` and its `.sig` file against the backup keys
/// `backup` and returns the list: [KEY_LIST_SIGNERS] different keys of
/// `backup` must have signed it (signatures by other keys count for nothing).
pub fn verify_key_statement(body: &[u8], sig_file: &[u8], backup: &[PublicKey]) -> Result<KeyStatement, SigError> {
    if backup.len() < KEY_LIST_SIGNERS {
        return Err(SigError::NoKey);
    }
    if body.len() as u64 > MAX_KEYS_BYTES {
        return Err(SigError::Malformed);
    }
    let sigs = parse_key_signatures(sig_file).ok_or(SigError::Malformed)?;
    let msg = signed_keys_message(body);
    let signed = sigs.iter().filter(|(k, s)| backup.contains(k) && UnparsedPublicKey::new(&ED25519, k).verify(&msg, s).is_ok()).count();
    if signed < KEY_LIST_SIGNERS {
        return Err(SigError::Mismatch);
    }
    parse_key_statement(body).map_err(|_| SigError::BadStatement)
}

/// The backup keys a key list may be signed with: the program's, less the
/// ones the program or the kept list revoke.
pub fn usable_backup_keys(builtin: &[PublicKey], statement: Option<&KeyStatement>, revoked: &[PublicKey]) -> Vec<PublicKey> {
    builtin.iter().filter(|k| !revoked.contains(*k) && !statement.is_some_and(|s| s.revoked.contains(*k))).copied().collect()
}

/// The list to keep after `new` arrives where `kept` was kept: None when
/// `new` is not newer. Revocations add up: a later list cannot trust a key
/// again once one revoked it.
pub fn merge_statements(kept: Option<&KeyStatement>, new: KeyStatement) -> Option<KeyStatement> {
    if kept.is_some_and(|k| new.seq <= k.seq) {
        return None;
    }
    let mut revoked = kept.map(|k| k.revoked.clone()).unwrap_or_default();
    for r in new.revoked {
        if !revoked.contains(&r) {
            revoked.push(r);
        }
    }
    let keys = new.keys.into_iter().filter(|k| !revoked.contains(k)).collect();
    Some(KeyStatement { seq: new.seq, keys, revoked })
}

/// The index keys to check with: the built-in ones and those the key list
/// adds, less the ones the program or the list revokes.
pub fn trusted_keys(builtin: &[PublicKey], statement: Option<&KeyStatement>, revoked: &[PublicKey]) -> Vec<PublicKey> {
    let added = statement.map(|s| s.keys.as_slice()).unwrap_or_default();
    let mut out: Vec<PublicKey> = Vec::new();
    for k in builtin.iter().chain(added) {
        let gone = revoked.contains(k) || statement.is_some_and(|s| s.revoked.contains(k));
        if !gone && !out.contains(k) {
            out.push(*k);
        }
    }
    out
}

/// The bageo-packs `keys/` folder, when there is one: only [KEYS_FILE] and
/// its `.sig`, both or neither, the list well formed and signed by
/// [KEY_LIST_SIGNERS] different keys, each signature good for the list as
/// it is. Whether those are Bageo's backup keys is for Bageo to check.
pub fn check_key_files(dir: &Path) -> Vec<Issue> {
    let keys = dir.join("keys");
    let Ok(rd) = std::fs::read_dir(&keys) else { return Vec::new() };
    let sig_name = format!("{KEYS_FILE}{SIG_SUFFIX}");
    let mut issues = Vec::new();
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for n in &names {
        if n != KEYS_FILE && n != &sig_name {
            issues.push(Issue::new(&format!("keys/{n}"), "", rule::KEYS, format!("only {KEYS_FILE} and {sig_name} belong in keys/")));
        }
    }
    let (has_list, has_sig) = (names.iter().any(|n| n == KEYS_FILE), names.iter().any(|n| n == &sig_name));
    if has_list != has_sig {
        issues.push(Issue::new("keys", "", rule::KEYS, format!("{KEYS_FILE} and {sig_name} come together")));
    }
    let mut body = None;
    if has_list {
        let file = format!("keys/{KEYS_FILE}");
        match std::fs::read(keys.join(KEYS_FILE)) {
            Ok(b) => match parse_key_statement(&b) {
                Ok(_) => body = Some(b),
                Err(e) => issues.push(Issue::new(&file, "", rule::KEYS, e)),
            },
            Err(e) => issues.push(Issue::new(&file, "", rule::KEYS, e.to_string())),
        }
    }
    if has_sig {
        let file = format!("keys/{sig_name}");
        match std::fs::read(keys.join(&sig_name)) {
            Ok(b) => match parse_key_signatures(&b) {
                None => issues.push(Issue::new(&file, "", rule::KEYS, "not signatures (one line per key: public key, a space, signature)")),
                Some(sigs) => {
                    if let Some(body) = &body {
                        let msg = signed_keys_message(body);
                        let good = sigs.iter().filter(|(k, s)| UnparsedPublicKey::new(&ED25519, k).verify(&msg, s).is_ok()).count();
                        if good != sigs.len() {
                            issues.push(Issue::new(&file, "", rule::KEYS, "a signature is not of this key list"));
                        } else if good < KEY_LIST_SIGNERS {
                            issues.push(Issue::new(&file, "", rule::KEYS, format!("signed by {good} key(s); both backup keys must sign")));
                        }
                    }
                }
            },
            Err(e) => issues.push(Issue::new(&file, "", rule::KEYS, e.to_string())),
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &str = "SHA256SUMS.txt";
    const BODY: &[u8] = b"ab  bageo-call-2.7.0-windows-x64-setup.exe\n";
    const NOW: i64 = 1_797_000_000;

    fn key() -> (Seed, PublicKey) {
        let seed = new_seed().unwrap();
        (seed, public_key_of(&seed).unwrap())
    }

    #[test]
    fn a_program_release_number_is_its_version() {
        for (v, want) in [("2.7.0", Some(2_007_000)), ("0.0.1", Some(1)), ("10.20.30", Some(10_020_030)), ("999.999.999", Some(999_999_999))] {
            assert_eq!(program_seq(v), want, "{v}");
        }
        for v in ["0.0.0", "2.7", "2.7.0.1", "2.07.0", "1000.0.0", "2.7.0-beta", "v2.7.0", " 2.7.0", "2..0", "", "２.7.0"] {
            assert_eq!(program_seq(v), None, "{v}");
        }
        assert!(program_seq("2.7.1") > program_seq("2.7.0") && program_seq("2.10.0") > program_seq("2.9.9"));
    }

    /// A program file's signature: its own key, name and bytes only; never
    /// taken for an index signature or the other way round; expired, older,
    /// signed ahead or unsound stamps refused.
    #[test]
    fn a_program_signature_fits_only_its_file_and_stamp() {
        let (a, pa) = key();
        let (_, pb) = key();
        let st = program_stamp("2.7.0", NOW - 60, 366).unwrap();
        let file = sign_program_file(&a, SUMS, BODY, &st).unwrap();
        assert_eq!(verify_program_file(SUMS, BODY, file.as_bytes(), &[pb, pa]), Ok(st));
        assert_eq!(verify_program_file(SUMS, BODY, file.as_bytes(), &[pb]), Err(SigError::Mismatch));
        assert_eq!(verify_program_file(SUMS, BODY, file.as_bytes(), &[]), Err(SigError::NoKey));
        assert_eq!(verify_program_file("SHA256SUMS.txt.bak", BODY, file.as_bytes(), &[pa]), Err(SigError::Mismatch));
        let mut changed = BODY.to_vec();
        changed[0] = b'c';
        assert_eq!(verify_program_file(SUMS, &changed, file.as_bytes(), &[pa]), Err(SigError::Mismatch));
        assert!(verify_index_v2(SUMS, BODY, file.as_bytes(), &[pa]).is_err(), "not an index signature");
        let idx_stamp = Stamp::new(2026121301, NOW - 60, 90).unwrap();
        let index_sig = sign_index_v2(&a, SUMS, BODY, &idx_stamp).unwrap();
        assert!(verify_program_file(SUMS, BODY, index_sig.as_bytes(), &[pa]).is_err(), "an index signature is not a program one");
        let bent = file.replace("\"seq\":2007000", "\"seq\":2007001");
        assert_eq!(verify_program_file(SUMS, BODY, bent.as_bytes(), &[pa]), Err(SigError::Mismatch));
        // The stamp.
        assert_eq!(check_program_stamp(&st, NOW, 0), Ok(()));
        assert_eq!(check_program_stamp(&st, NOW, 2_007_000), Ok(()), "the same release again");
        assert_eq!(check_program_stamp(&st, NOW, 2_007_001), Err(SigError::Older));
        assert_eq!(check_program_stamp(&st, st.expires, 0), Err(SigError::Expired));
        assert_eq!(check_program_stamp(&st, NOW - 2 * DAY, 0), Err(SigError::BadStamp), "signed ahead of the clock");
        for bad in [
            Stamp { seq: 0, ..st },
            Stamp { seq: 1_000_000_000, ..st },
            Stamp { expires: st.issued, ..st },
            Stamp { expires: st.issued + 367 * DAY, ..st },
            Stamp { issued: 0, ..st },
        ] {
            assert_eq!(check_program_stamp(&bad, NOW, 0), Err(SigError::BadStamp), "{bad:?}");
            assert_eq!(sign_program_file(&a, SUMS, BODY, &bad), Err(SigError::BadStamp), "{bad:?}");
        }
        assert_eq!(program_stamp("2.7.0", NOW, 0), Err(SigError::BadStamp));
        assert_eq!(program_stamp("2.7.0", NOW, 367), Err(SigError::BadStamp));
        assert_eq!(program_stamp("2.7", NOW, 30), Err(SigError::BadStamp));
        assert_eq!(sign_program_file(&a, "../SHA256SUMS.txt", BODY, &st), Err(SigError::BadName));
    }
}
