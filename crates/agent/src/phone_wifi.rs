// Copyright (C) 2026 h4lo-void (https://github.com/h4lo-void)
// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>
// See LICENSE, LICENSING.md (AGPL-3.0 Section 7 additional terms), and COMMERCIAL_LICENSE.md.

//! Phones over Wi-Fi: the pairing key and the addresses a phone is given.
//!
//! A phone plugged in by USB reaches the agent through `adb reverse` (it
//! connects to loopback). On that connection the agent hands it, in
//! `agent_info`, the Wi-Fi addresses of the agent with a random pairing key
//! (`ws://192.168.1.20:8788/ws?token=<key>`). Unplugged, the phone connects
//! there. The Wi-Fi entry (a listener that only serves `/ws`, started in
//! `main`) lets in nobody without that key or `DEVICE_TOKEN`.
//!
//! The key is made the first time it is needed, kept in [`KEY_FILE`] in the
//! call data folder (mode 600 on Unix) so it survives a restart, and replaced by
//! "Pair phones again" in the console ([`Pairing::renew`]), which also drops
//! every phone connected over Wi-Fi. It is never shown in the console,
//! `/health`, logs or chat replies.
//!
//! A phone that cannot be plugged in (the agent runs in Docker or on another
//! computer) gets the key with a pairing code instead ([`PairCodes`]): the
//! console makes a 6-digit code, the owner types it with the agent's address
//! in the app, and the app runs SPAKE2 with it ([`crate::pair_v2`],
//! `POST /api/phone-pairing/v2/start` and `…/v2/finish`) to get the key once.
//! It then connects to the address typed, on `/ws` with the key.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use tokio::sync::watch;

/// The file in the call data folder that holds the pairing key.
pub const KEY_FILE: &str = "phone-pairing.key";

/// Characters in a key: 32 random bytes in unpadded base64url.
const KEY_CHARS: usize = 43;

/// The pairing key and the signal that drops the phones connected over Wi-Fi.
pub struct Pairing {
    path: PathBuf,
    key: Mutex<Option<String>>,
    kick: watch::Sender<u64>,
    refresh: watch::Sender<u64>,
}

/// 32 random bytes (the system's random source, through uuid v4), base64url.
fn fresh_key() -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for _ in 0..4 {
        h.update(uuid::Uuid::new_v4().as_bytes());
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(h.finalize())
}

fn valid_key(s: &str) -> bool {
    s.len() >= KEY_CHARS && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Same bytes, compared in time that does not depend on where they differ:
/// their SHA-256s, compared by `subtle` (through `hmac`'s `CtOutput`).
fn same(a: &str, b: &str) -> bool {
    use sha2::{Digest, Sha256};
    hmac::digest::CtOutput::<Sha256>::new(Sha256::digest(a.as_bytes())) == hmac::digest::CtOutput::new(Sha256::digest(b.as_bytes()))
}

/// Constant-time comparison for pairing keys and device tokens.
pub fn same_token(a: &str, b: &str) -> bool {
    same(a, b)
}

/// Write `key` to `path` (mode 600 on Unix), through a temporary file.
fn write_key(path: &Path, key: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("key.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(key.as_bytes())?;
        f.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

impl Pairing {
    /// The pairing of the call data folder `dir`: the key saved there, if any.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(KEY_FILE);
        let key = std::fs::read_to_string(&path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| valid_key(s));
        #[cfg(unix)]
        if key.is_some() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Self {
            path,
            key: Mutex::new(key),
            kick: watch::channel(0).0,
            refresh: watch::channel(0).0,
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.key.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The key, made and saved now when there is none yet. When it cannot be
    /// saved it still works until the agent restarts.
    pub fn key(&self) -> String {
        let mut slot = self.slot();
        if let Some(k) = slot.as_ref() {
            return k.clone();
        }
        let k = fresh_key();
        if let Err(e) = write_key(&self.path, &k) {
            tracing::warn!(
                "phone pairing: could not save the key in {} ({e}); phones must be plugged in again after a restart",
                self.path.display()
            );
        }
        *slot = Some(k.clone());
        k
    }

    /// The key when one was made; never makes one.
    pub fn peek(&self) -> Option<String> {
        self.slot().clone()
    }

    /// Read the key file again (a backup put it back). Another key: the phones
    /// on Wi-Fi are dropped and plugged-in phones get the new one. No key in
    /// the file: this one stays.
    pub fn reload(&self) {
        let key = std::fs::read_to_string(&self.path).ok().map(|s| s.trim().to_string()).filter(|s| valid_key(s));
        let changed = {
            let mut slot = self.slot();
            match key {
                Some(k) if slot.as_deref() != Some(k.as_str()) => {
                    *slot = Some(k);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.kick();
            self.notify_refresh();
        }
    }

    /// `token` is the pairing key. False while there is none.
    pub fn accepts(&self, token: Option<&str>) -> bool {
        match (token.map(str::trim).filter(|t| !t.is_empty()), self.slot().as_deref()) {
            (Some(t), Some(k)) => same(t, k),
            _ => false,
        }
    }

    /// "Pair phones again": a new key replaces the old one (which stops
    /// working at once) and the phones connected over Wi-Fi are dropped.
    pub fn renew(&self) -> std::io::Result<()> {
        let k = fresh_key();
        write_key(&self.path, &k)?;
        *self.slot() = Some(k);
        self.kick();
        self.notify_refresh();
        Ok(())
    }

    /// Drop every phone connected over Wi-Fi (the Wi-Fi entry, or the pairing key).
    pub fn kick(&self) {
        self.kick.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Changes when the phones connected over Wi-Fi must be dropped.
    pub fn kicked(&self) -> watch::Receiver<u64> {
        self.kick.subscribe()
    }

    /// Notify plugged-in USB phones to push updated `agent_info`.
    pub fn notify_refresh(&self) {
        self.refresh.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Changes when plugged-in USB phones should receive updated `agent_info`.
    pub fn refreshed(&self) -> watch::Receiver<u64> {
        self.refresh.subscribe()
    }
}

static PAIRING: OnceLock<Pairing> = OnceLock::new();

/// Use the call data folder `dir` (at start, before the first phone connects).
pub fn init(dir: &Path) -> &'static Pairing {
    PAIRING.get_or_init(|| Pairing::open(dir))
}

/// The agent's pairing ([`init`]; else the folder `CALLS_DATA_DIR` names).
pub fn pairing() -> &'static Pairing {
    PAIRING.get_or_init(|| {
        if cfg!(test) {
            return Pairing::open(&std::env::temp_dir().join(format!("bageo-pair-{}", uuid::Uuid::new_v4().simple())));
        }
        let default_dir = if Path::new("/data/calls").is_dir() { "/data/calls" } else { "data/calls" };
        Pairing::open(Path::new(&crate::config::env_or("CALLS_DATA_DIR", default_dir)))
    })
}

/// The port of the running Wi-Fi entry; 0 while there is none.
static ENTRY_PORT: AtomicU16 = AtomicU16::new(0);

pub fn set_entry_port(port: u16) {
    ENTRY_PORT.store(port, Ordering::Relaxed);
}

/// The port of the running Wi-Fi entry.
pub fn entry_port() -> Option<u16> {
    Some(ENTRY_PORT.load(Ordering::Relaxed)).filter(|p| *p != 0)
}

/// May a phone use the Wi-Fi entry: its `token` is the pairing key or
/// `DEVICE_TOKEN` (`device_token`). No exception for loopback or an unset token.
pub fn entry_allows(token: Option<&str>, device_token: &str, pairing: &Pairing) -> bool {
    let device_token = device_token.trim();
    let device_ok = !device_token.is_empty() && token.is_some_and(|t| same(t.trim(), device_token));
    device_ok || pairing.accepts(token)
}

/// The addresses a phone tries over Wi-Fi, in order: the LAN IPv4 address,
/// then `<mdns_host>.local` (left out when the network name is off). Empty
/// without a LAN address.
pub fn wifi_urls(lan_ip: Option<Ipv4Addr>, port: u16, mdns_host: &str, key: &str) -> Vec<String> {
    wifi_urls_pinned(lan_ip, port, mdns_host, key, None, false)
}

/// [`wifi_urls`] with optional SHA-256 leaf-certificate pinning (`wss://…&pin=<sha256>`
/// tried first, followed by `ws://` unless `tls_only` is true). With `tls_only` and
/// no pin there is nothing to give: plain `ws://` is never the fallback. Kept within
/// the phone's 4-URL candidate limit (`ConnectionPlan.MAX_WIFI_URLS`).
pub fn wifi_urls_pinned(
    lan_ip: Option<Ipv4Addr>,
    port: u16,
    mdns_host: &str,
    key: &str,
    tls_pin: Option<&str>,
    tls_only: bool,
) -> Vec<String> {
    let Some(ip) = lan_ip else {
        return Vec::new();
    };
    let pin = tls_pin
        .map(str::trim)
        .filter(|p| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut urls = Vec::new();
    if let Some(pin) = pin {
        let p = pin.to_ascii_lowercase();
        urls.push(format!("wss://{ip}:{port}/ws?token={key}&pin={p}"));
        if !mdns_host.is_empty() {
            urls.push(format!("wss://{mdns_host}.local:{port}/ws?token={key}&pin={p}"));
        }
    }
    if !tls_only {
        urls.push(format!("ws://{ip}:{port}/ws?token={key}"));
        if !mdns_host.is_empty() {
            urls.push(format!("ws://{mdns_host}.local:{port}/ws?token={key}"));
        }
    }
    urls
}

/// How long a pairing code works.
pub const CODE_TTL: Duration = Duration::from_secs(10 * 60);
/// Wrong tries on the code in use from one source, after which that source
/// is refused until a new code is made. The code keeps working for the others.
pub const CODE_MAX_WRONG: u32 = 5;
/// Wrong tries on the code in use from all sources together, after which only
/// a source that has not guessed wrong may still try, once ([`PairCodes`]).
/// The code is not voided: other sources cannot take it from the phone being paired.
pub const CODE_MAX_WRONG_ALL: u32 = 20;
/// Wrong tries per minute from one source, after which its tries are refused
/// until its minute is over.
pub const CLAIM_WRONG_PER_MINUTE_EACH: u32 = 10;
/// Wrong tries per minute from all sources together, after which, for the
/// rest of the minute, only a source that has not guessed wrong may try, once.
pub const CLAIM_WRONG_PER_MINUTE: u32 = 40;
/// Sources whose wrong tries are kept at most (older, finished ones are
/// dropped first); past that, a new source counts in the totals only.
const MAX_SOURCES: usize = 1024;
const _: () = assert!(CODE_MAX_WRONG < CODE_MAX_WRONG_ALL && CLAIM_WRONG_PER_MINUTE_EACH < CLAIM_WRONG_PER_MINUTE);
/// Digits in a pairing code.
pub const CODE_DIGITS: usize = 6;

/// How long a started exchange waits for the phone's confirmation; one left
/// waiting counts as a wrong try.
pub const SESSION_TTL: Duration = Duration::from_secs(30);
/// Started exchanges waiting at most, from all sources together (one per
/// source). When full, a source that has not guessed wrong still gets in: the
/// oldest exchange ends to make room, as one wrong try.
pub const MAX_SESSIONS: usize = 256;

/// Why a pairing code was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimError {
    /// No code in use: none was made, it expired, or it was used.
    NoCode,
    /// Not the code in use (the phone's confirmation did not match).
    Wrong,
    /// Too many wrong tries in the last minute, or too many exchanges waiting.
    TooMany,
    /// No such exchange waiting: unknown, finished, or past [`SESSION_TTL`].
    NoSession,
    /// The system's random source failed.
    Unavailable,
}

impl ClaimError {
    /// The `code` of the API's error answer.
    pub fn code(self) -> &'static str {
        match self {
            Self::NoCode => "no_code",
            Self::Wrong => "wrong_code",
            Self::TooMany => "too_many_tries",
            Self::NoSession => "no_session",
            Self::Unavailable => "unavailable",
        }
    }
}

struct PendingCode {
    code: String,
    made: Instant,
    wrong: u32,
    /// Which code this is: exchanges started on an older one cannot use it.
    serial: u64,
    /// Tries the old way checked against it ([`OLD_APP_MAX_TRIES`]).
    old_tries: u32,
}

/// A started exchange: Bageo's side of SPAKE2, waiting for the phone's cA.
struct Session {
    from: IpAddr,
    made: Instant,
    serial: u64,
    /// The SHA-256 of the certificate the start came over (in the exchange).
    pin: String,
    exchange: crate::pair_v2::Exchange,
}

/// One source's wrong tries: in its current minute, and on the code in use.
#[derive(Clone, Copy)]
struct SourceTries {
    window_start: Instant,
    window_wrong: u32,
    code_wrong: u32,
}

#[derive(Default)]
struct CodesInner {
    pending: Option<PendingCode>,
    serial: u64,
    window_start: Option<Instant>,
    window_wrong: u32,
    sources: HashMap<IpAddr, SourceTries>,
    sessions: HashMap<String, Session>,
    /// The last code was voided because an app too old for this pairing
    /// sent it ([`PairCodes::note_old_app`]); until a new code is made.
    old_app: bool,
}

/// A finished exchange: Bageo's confirmation (cB) for the phone.
pub struct Paired {
    pub host_confirm: [u8; crate::pair_v2::MAC_LEN],
}

/// The pairing code the console made: one at a time, [`CODE_TTL`] long, good
/// once. A phone proves it with SPAKE2 ([`crate::pair_v2`]): [`Self::start`]
/// takes its pA and answers pB, [`Self::finish`] checks its cA and only then
/// gives cB (and the caller the keys). Each exchange is one try: a wrong cA,
/// an exchange left waiting past [`SESSION_TTL`] or replaced by its source's
/// next start, counts as a wrong try. A source has one exchange at a time.
///
/// Wrong tries are counted per source ([`source_key`]) and in total: a
/// source is held back after [`CODE_MAX_WRONG`] on the code or
/// [`CLAIM_WRONG_PER_MINUTE_EACH`] in a minute, so one source cannot use up
/// the tries of the phone being paired. Past [`CODE_MAX_WRONG_ALL`] on the
/// code or [`CLAIM_WRONG_PER_MINUTE`] in a minute, every source that guessed
/// wrong is held back and any other gets a single try: guessing from many
/// sources stays bounded, and no wrong guess can void the code or hold back the
/// phone being paired. Only a new code, its expiry, its use or an app too old
/// for this pairing sending this very code ([`Self::note_old_app`]) ends it. Never logged.
#[derive(Default)]
pub struct PairCodes {
    inner: Mutex<CodesInner>,
}

/// Tries the old way ([`PairCodes::note_old_app`]) checks on one code at
/// most, from all sources together, until a new code is made: guessing one of 10^6 that way
/// cannot end it, and a real old app (one or two tries) still does.
pub const OLD_APP_MAX_TRIES: u32 = 5;
/// The longest `cnonce` the old way takes (the apps sent 32 hex digits).
pub const OLD_APP_MAX_CNONCE: usize = 128;

/// What an app too old for this pairing sent for the code on the old way
/// (`POST /api/phone-pairing/claim`, [`PairCodes::note_old_app`]). Made from
/// a request with [`Self::code`] or [`Self::mac`], which take only the form
/// the apps sent.
pub enum OldTry<'a> {
    /// The code itself (`{"code"}`, the first apps, over plain HTTP).
    Code(&'a str),
    /// `{"cnonce", "code_mac"}` (the apps before SPAKE2): HMAC-SHA256 keyed
    /// by the code over `bageo-claim-req-v1:<cnonce>:<certificate SHA-256>`,
    /// checked against Bageo's own certificate.
    Mac { cnonce: &'a str, mac: [u8; 32], cert_pin_sha256: &'a str },
}

impl<'a> OldTry<'a> {
    /// `{"code"}`: [`CODE_DIGITS`] digits (spaces around them aside), or None.
    pub fn code(sent: &'a str) -> Option<Self> {
        let sent = sent.trim();
        (sent.len() == CODE_DIGITS && sent.bytes().all(|b| b.is_ascii_digit())).then_some(Self::Code(sent))
    }

    /// `{"cnonce", "code_mac"}`: a cnonce of 1 to [`OLD_APP_MAX_CNONCE`]
    /// characters and a MAC of 32 bytes in hex, or None.
    pub fn mac(cnonce: &'a str, code_mac: &str, cert_pin_sha256: &'a str) -> Option<Self> {
        let cnonce = cnonce.trim();
        if cnonce.is_empty() || cnonce.chars().count() > OLD_APP_MAX_CNONCE {
            return None;
        }
        let mac = <[u8; 32]>::try_from(crate::pair_v2::hex_decode(code_mac)?).ok()?;
        Some(Self::Mac { cnonce, mac, cert_pin_sha256 })
    }

    /// Whether it has the form [`Self::code`] and [`Self::mac`] take.
    fn well_formed(&self) -> bool {
        match self {
            Self::Code(sent) => Self::code(sent).is_some(),
            Self::Mac { cnonce, .. } => {
                let cnonce = cnonce.trim();
                !cnonce.is_empty() && cnonce.chars().count() <= OLD_APP_MAX_CNONCE
            }
        }
    }

    /// Whether this is `code`, compared in time that does not depend on
    /// where it differs.
    fn is(&self, code: &str) -> bool {
        match self {
            Self::Code(sent) => same(sent.trim(), code),
            Self::Mac { cnonce, mac, cert_pin_sha256 } => {
                use hmac::Mac as _;
                let Ok(mut m) = hmac::Hmac::<sha2::Sha256>::new_from_slice(code.as_bytes()) else {
                    return false;
                };
                m.update(format!("bageo-claim-req-v1:{}:{}", cnonce.trim(), cert_pin_sha256.trim().to_ascii_lowercase()).as_bytes());
                m.verify_slice(mac).is_ok()
            }
        }
    }
}

/// Whose tries a pairing code try counts as: the address, an IPv6 one by its
/// /64 network (one device can take any address in it).
pub fn source_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// A random number below 10^[`CODE_DIGITS`], from the system's random source
/// (through uuid v4), without bias.
fn fresh_code() -> String {
    const SPAN: u32 = 1_000_000;
    const LIMIT: u32 = u32::MAX - (u32::MAX % SPAN);
    loop {
        let b = uuid::Uuid::new_v4().into_bytes();
        let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if n < LIMIT {
            return format!("{:0width$}", n % SPAN, width = CODE_DIGITS);
        }
    }
}

/// An exchange's name: 16 random bytes in hex.
fn fresh_session_id() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok()?;
    Some(crate::pair_v2::hex(&b))
}

impl PairCodes {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CodesInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new code; the one before stops working.
    pub fn issue(&self, now: Instant) -> String {
        let code = fresh_code();
        let mut inner = self.lock();
        inner.serial += 1;
        let serial = inner.serial;
        inner.pending = Some(PendingCode { code: code.clone(), made: now, wrong: 0, serial, old_tries: 0 });
        inner.old_app = false;
        for s in inner.sources.values_mut() {
            s.code_wrong = 0;
        }
        code
    }

    /// An app too old for this pairing sent `tried` the old way. Only when it
    /// is the code in use does that code stop working at once (the old app
    /// may have sent it where others on the network can see it), and the
    /// console then says to update the app until a new code is made
    /// ([`Self::status`]). Anything else changes nothing: not the code, not
    /// the console, not the wrong tries (the old way never gives a key, so
    /// it cannot be used to guess). Only [`OLD_APP_MAX_TRIES`] tries are
    /// checked against one code; later ones change nothing either. Whether
    /// it voided the code.
    pub fn note_old_app(&self, tried: &OldTry<'_>, now: Instant) -> bool {
        if !tried.well_formed() {
            return false;
        }
        // Under the lock only what the check needs; the HMAC is worked out after.
        let checked = {
            let mut inner = self.lock();
            inner.expire_code(now);
            inner.pending.as_mut().filter(|p| p.old_tries < OLD_APP_MAX_TRIES).map(|p| {
                p.old_tries += 1;
                (p.code.clone(), p.serial)
            })
        };
        // With nothing to check (no code in use, or its tries used up) the
        // same work is done on a stand-in, so the answer does not come back
        // sooner; the paths then differ only by the copy of six digits.
        const STAND_IN: &str = "000000";
        let right = tried.is(checked.as_ref().map_or(STAND_IN, |(code, _)| code.as_str())) && checked.is_some();
        let mut inner = self.lock();
        inner.expire_code(now);
        // Still the code checked: a new one made meanwhile is not voided.
        let Some((_, serial)) = checked.filter(|_| right) else {
            return false;
        };
        if !inner.pending.as_ref().is_some_and(|p| p.serial == serial) {
            return false;
        }
        inner.pending = None;
        inner.old_app = true;
        true
    }

    /// `(in use, an old app voided the last code)` for the console.
    pub fn status(&self, now: Instant) -> (bool, bool) {
        let mut inner = self.lock();
        inner.expire_code(now);
        (inner.pending.is_some(), inner.old_app)
    }

    /// Start an exchange for the phone at `from` with its pA (checked by
    /// [`crate::pair_v2::decode_point`]): its name and pB. Nothing derived
    /// from the keys is given before [`Self::finish`] checked the phone's cA.
    pub fn start(
        &self,
        pa: &p256::ProjectivePoint,
        cert_pin_sha256: &str,
        from: IpAddr,
        now: Instant,
    ) -> Result<(String, Vec<u8>), ClaimError> {
        let from = source_key(from);
        let mut inner = self.lock();
        inner.roll_window(now);
        inner.expire_code(now);
        inner.sweep(now);
        // One exchange per source: a new start ends the one waiting, as a wrong try.
        let mine: Vec<String> = inner.sessions.iter().filter(|(_, s)| s.from == from).map(|(id, _)| id.clone()).collect();
        for id in mine {
            inner.end_session(&id);
        }
        let source = inner.source(from, now);
        if source.is_some_and(|s| s.window_wrong >= CLAIM_WRONG_PER_MINUTE_EACH) {
            return Err(ClaimError::TooMany);
        }
        let open_all = u32::try_from(inner.sessions.len()).unwrap_or(u32::MAX);
        let open_on_code = inner.open_on_code();
        // A source that has not guessed wrong (and is counted).
        let clean = source.is_some_and(|s| s.window_wrong == 0 && s.code_wrong == 0);
        // Many wrong tries: only a clean source may try, and its one wrong try
        // holds it back too.
        let crowded = inner.window_wrong + open_all >= CLAIM_WRONG_PER_MINUTE
            || inner.pending.as_ref().is_some_and(|p| p.wrong + open_on_code >= CODE_MAX_WRONG_ALL);
        if crowded && !clean {
            return Err(ClaimError::TooMany);
        }
        let Some((code, serial)) = inner.pending.as_ref().map(|p| (p.code.clone(), p.serial)) else {
            inner.count_wrong(from, false);
            return Err(ClaimError::NoCode);
        };
        if source.is_some_and(|s| s.code_wrong >= CODE_MAX_WRONG) {
            return Err(ClaimError::TooMany);
        }
        if inner.sessions.len() >= MAX_SESSIONS {
            if !clean {
                return Err(ClaimError::TooMany);
            }
            // Full: the oldest exchange makes room for a clean source, as a wrong try.
            let oldest = inner.sessions.iter().min_by_key(|(_, s)| s.made).map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                inner.end_session(&id);
            }
        }
        let (exchange, pb) = crate::pair_v2::HostSide::respond(&code, cert_pin_sha256, pa).ok_or(ClaimError::Unavailable)?;
        let id = fresh_session_id().ok_or(ClaimError::Unavailable)?;
        let pin = cert_pin_sha256.trim().to_ascii_lowercase();
        inner.sessions.insert(id.clone(), Session { from, made: now, serial, pin, exchange });
        Ok((id, pb))
    }

    /// Finish exchange `id` with the phone's cA, over the connection whose
    /// certificate has SHA-256 `cert_pin_sha256` (the same one as the start):
    /// Ok once, for the code in use, which then stops working. The exchange
    /// ends either way.
    pub fn finish(
        &self,
        id: &str,
        phone_confirm: &[u8],
        cert_pin_sha256: &str,
        from: IpAddr,
        now: Instant,
    ) -> Result<Paired, ClaimError> {
        let from = source_key(from);
        let mut inner = self.lock();
        inner.roll_window(now);
        inner.expire_code(now);
        let session = inner.sessions.remove(id);
        inner.sweep(now);
        let Some(session) = session else {
            // No such exchange says nothing about the code: it counts against
            // this source only, within the source's limit per minute.
            if inner.source(from, now).is_some_and(|s| s.window_wrong >= CLAIM_WRONG_PER_MINUTE_EACH) {
                return Err(ClaimError::TooMany);
            }
            inner.count_wrong_here(from);
            return Err(ClaimError::NoSession);
        };
        let on_code = inner.pending.as_ref().is_some_and(|p| p.serial == session.serial);
        if now.saturating_duration_since(session.made) >= SESSION_TTL {
            inner.charge(session.from, on_code);
            return Err(ClaimError::NoSession);
        }
        if !cert_pin_sha256.trim().eq_ignore_ascii_case(&session.pin) || !session.exchange.check_phone(phone_confirm) {
            inner.charge(session.from, on_code);
            return Err(ClaimError::Wrong);
        }
        if !on_code {
            return Err(ClaimError::NoCode);
        }
        inner.pending = None;
        Ok(Paired { host_confirm: session.exchange.host_confirm() })
    }

    /// One whole exchange with `code` from one fixed source (tests).
    #[cfg(test)]
    pub fn claim(&self, code: &str, now: Instant) -> Result<(), ClaimError> {
        self.claim_from(code, IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), now)
    }

    /// One whole exchange with `code`, as the app runs it, from `from` (tests).
    #[cfg(test)]
    pub fn claim_from(&self, code: &str, from: IpAddr, now: Instant) -> Result<(), ClaimError> {
        let pin = "a1".repeat(32);
        let phone = crate::pair_v2::PhoneSide::start(code.trim(), &pin);
        let pa = crate::pair_v2::decode_point(phone.share()).expect("pA is a point");
        let (id, pb) = self.start(&pa, &pin, from, now)?;
        let mine = phone.finish(&pb).expect("pB is a point");
        let paired = self.finish(&id, &mine.phone_confirm(), &pin, from, now)?;
        assert!(mine.check_host(&paired.host_confirm), "the phone takes Bageo's confirmation");
        Ok(())
    }
}

impl CodesInner {
    fn roll_window(&mut self, now: Instant) {
        if self.window_start.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(60)) {
            self.window_start = Some(now);
            self.window_wrong = 0;
        }
    }

    fn expire_code(&mut self, now: Instant) {
        if self.pending.as_ref().is_some_and(|p| now.saturating_duration_since(p.made) >= CODE_TTL) {
            self.pending = None;
        }
    }

    /// Exchanges left waiting past [`SESSION_TTL`] end, each a wrong try.
    fn sweep(&mut self, now: Instant) {
        let stale: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| now.saturating_duration_since(s.made) >= SESSION_TTL)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.end_session(&id);
        }
    }

    /// End exchange `id` unfinished: a wrong try from its source.
    fn end_session(&mut self, id: &str) {
        if let Some(s) = self.sessions.remove(id) {
            let on_code = self.pending.as_ref().is_some_and(|p| p.serial == s.serial);
            self.charge(s.from, on_code);
        }
    }

    /// Exchanges waiting on the code in use.
    fn open_on_code(&self) -> u32 {
        let Some(serial) = self.pending.as_ref().map(|p| p.serial) else {
            return 0;
        };
        u32::try_from(self.sessions.values().filter(|s| s.serial == serial).count()).unwrap_or(u32::MAX)
    }

    /// A failed exchange from `from` (`on_code`: on the code in use).
    fn charge(&mut self, from: IpAddr, on_code: bool) {
        if on_code {
            if let Some(p) = self.pending.as_mut() {
                p.wrong = p.wrong.saturating_add(1);
            }
        }
        self.count_wrong(from, on_code);
    }

    /// `from`'s tries, its minute started over when it is past; None for a
    /// source not counted (none yet, or no room).
    fn source(&mut self, from: IpAddr, now: Instant) -> Option<SourceTries> {
        if !self.sources.contains_key(&from) {
            if self.sources.len() >= MAX_SOURCES {
                let pending = self.pending.is_some();
                let open: std::collections::HashSet<IpAddr> = self.sessions.values().map(|s| s.from).collect();
                self.sources.retain(|ip, s| {
                    now.saturating_duration_since(s.window_start) < Duration::from_secs(60)
                        || (pending && s.code_wrong > 0)
                        || open.contains(ip)
                });
            }
            if self.sources.len() >= MAX_SOURCES {
                return None;
            }
            self.sources.insert(from, SourceTries { window_start: now, window_wrong: 0, code_wrong: 0 });
        }
        let s = self.sources.get_mut(&from)?;
        if now.saturating_duration_since(s.window_start) >= Duration::from_secs(60) {
            s.window_start = now;
            s.window_wrong = 0;
        }
        Some(*s)
    }

    /// A wrong try from `from` (`on_code`: a wrong code while one is in use).
    fn count_wrong(&mut self, from: IpAddr, on_code: bool) {
        self.window_wrong += 1;
        if let Some(s) = self.sources.get_mut(&from) {
            s.window_wrong += 1;
            if on_code {
                s.code_wrong += 1;
            }
        }
    }

    /// A wrong try counted against `from` alone, not in the totals.
    fn count_wrong_here(&mut self, from: IpAddr) {
        if let Some(s) = self.sources.get_mut(&from) {
            s.window_wrong += 1;
        }
    }
}

static CODES: OnceLock<PairCodes> = OnceLock::new();

/// The agent's pairing code.
pub fn codes() -> &'static PairCodes {
    CODES.get_or_init(PairCodes::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bageo-pair-{tag}-{}", uuid::Uuid::new_v4().simple()))
    }

    #[test]
    fn the_wifi_entry_wants_the_pairing_key_or_the_device_token() {
        let dir = temp_dir("entry");
        let p = Pairing::open(&dir);
        assert!(!entry_allows(None, "", &p), "nothing set, nothing sent");
        assert!(!entry_allows(Some(""), "", &p), "an empty token is no token");
        assert!(!entry_allows(Some("anything"), "", &p), "no key made yet");
        let key = p.key();
        assert!(!entry_allows(None, "", &p), "no token");
        assert!(!entry_allows(Some("wrong"), "", &p), "wrong token");
        assert!(!entry_allows(Some(&key[..KEY_CHARS - 1]), "", &p), "part of the key");
        assert!(entry_allows(Some(&key), "", &p), "the pairing key");
        assert!(entry_allows(Some("dev-test-token"), "dev-test-token", &p), "DEVICE_TOKEN");
        assert!(!entry_allows(Some("dev-test-token"), "", &p));
        assert!(!entry_allows(None, "dev-test-token", &p));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_survives_a_restart_and_pairing_again_replaces_it() {
        let dir = temp_dir("keep");
        let first = Pairing::open(&dir);
        assert_eq!(first.peek(), None, "made only when needed");
        assert!(!dir.join(KEY_FILE).exists());
        let key = first.key();
        assert!(valid_key(&key) && key.len() == KEY_CHARS, "{} characters", key.len());
        assert_eq!(first.key(), key, "same key on the next call");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(KEY_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let restarted = Pairing::open(&dir);
        assert_eq!(restarted.peek().as_deref(), Some(key.as_str()), "same key after a restart");
        assert!(restarted.accepts(Some(&key)));

        let kicked = restarted.kicked();
        let refreshed = restarted.refreshed();
        restarted.renew().unwrap();
        assert!(kicked.has_changed().unwrap(), "the phones on Wi-Fi are dropped");
        assert!(refreshed.has_changed().unwrap(), "USB phones receive the new pairing");
        let renewed = restarted.key();
        assert_ne!(renewed, key);
        assert!(!restarted.accepts(Some(&key)), "the old key stops working");
        assert!(restarted.accepts(Some(&renewed)));
        assert_eq!(Pairing::open(&dir).peek().as_deref(), Some(renewed.as_str()), "the new key is saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_key_file_is_replaced() {
        let dir = temp_dir("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(KEY_FILE), "short").unwrap();
        let p = Pairing::open(&dir);
        assert_eq!(p.peek(), None);
        assert!(!p.accepts(Some("short")));
        let key = p.key();
        assert_eq!(std::fs::read_to_string(dir.join(KEY_FILE)).unwrap(), key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wifi_addresses_ip_first_then_the_network_name() {
        let ip = Some(Ipv4Addr::new(192, 168, 1, 20));
        assert_eq!(
            wifi_urls(ip, 8788, "bageo", "k3y"),
            vec!["ws://192.168.1.20:8788/ws?token=k3y".to_string(), "ws://bageo.local:8788/ws?token=k3y".to_string()]
        );
        assert_eq!(wifi_urls(ip, 8788, "", "k3y"), vec!["ws://192.168.1.20:8788/ws?token=k3y".to_string()], "network name off");
        assert!(wifi_urls(None, 8788, "bageo", "k3y").is_empty(), "no LAN address");

        let pin = "a1".repeat(32);
        assert_eq!(
            wifi_urls_pinned(ip, 8788, "bageo", "k3y", Some(&pin), false),
            vec![
                format!("wss://192.168.1.20:8788/ws?token=k3y&pin={pin}"),
                format!("wss://bageo.local:8788/ws?token=k3y&pin={pin}"),
                "ws://192.168.1.20:8788/ws?token=k3y".to_string(),
                "ws://bageo.local:8788/ws?token=k3y".to_string(),
            ]
        );
        assert_eq!(
            wifi_urls_pinned(ip, 8788, "bageo", "k3y", Some(&pin), true),
            vec![
                format!("wss://192.168.1.20:8788/ws?token=k3y&pin={pin}"),
                format!("wss://bageo.local:8788/ws?token=k3y&pin={pin}"),
            ]
        );
        assert!(
            wifi_urls_pinned(ip, 8788, "bageo", "k3y", None, true).is_empty(),
            "no certificate: no plain ws:// in its place"
        );
    }

    #[test]
    fn a_pairing_code_is_six_digits_and_works_once() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        assert_eq!(code.len(), CODE_DIGITS);
        assert!(code.bytes().all(|b| b.is_ascii_digit()), "{code:?}");
        assert_eq!(codes.claim(&format!(" {code} "), t0), Ok(()), "blanks around it are fine");
        assert_eq!(codes.claim(&code, t0), Err(ClaimError::NoCode), "used: it stops working");
    }

    #[test]
    fn a_pairing_code_expires_after_ten_minutes() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        assert_eq!(codes.claim(&code, t0 + CODE_TTL), Err(ClaimError::NoCode));
        let code = codes.issue(t0);
        assert_eq!(codes.claim(&code, t0 + CODE_TTL - Duration::from_secs(1)), Ok(()), "still good just before");
    }

    #[test]
    fn five_wrong_tries_hold_back_that_source_only() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..CODE_MAX_WRONG {
            assert_eq!(codes.claim(wrong, t0), Err(ClaimError::Wrong));
        }
        assert_eq!(codes.claim(&code, t0), Err(ClaimError::TooMany), "held back: even the right code is refused");
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        assert_eq!(codes.claim_from(&code, phone, t0), Ok(()), "another source still pairs");
        let code = codes.issue(t0);
        assert_eq!(codes.claim(&code, t0), Ok(()), "a new code works for the held-back source too");
    }

    #[test]
    fn one_source_cannot_use_up_the_tries_of_another() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let attacker: IpAddr = "203.0.113.5".parse().unwrap();
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        // No code in use: the attacker spends its minute.
        for _ in 0..CLAIM_WRONG_PER_MINUTE_EACH {
            assert_eq!(codes.claim_from("123456", attacker, t0), Err(ClaimError::NoCode));
        }
        assert_eq!(codes.claim_from("123456", attacker, t0), Err(ClaimError::TooMany));
        let code = codes.issue(t0);
        assert_eq!(codes.claim_from(&code, attacker, t0), Err(ClaimError::TooMany), "the attacker waits out its minute");
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert_eq!(codes.claim_from(wrong, phone, t0), Err(ClaimError::Wrong), "a typo from the phone");
        assert_eq!(codes.claim_from(&code, phone, t0), Ok(()), "the phone pairs in the same minute");
    }

    #[test]
    fn ipv6_addresses_of_one_network_count_as_one_source() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for n in 0..CODE_MAX_WRONG {
            let ip: IpAddr = format!("2001:db8:1:2::{:x}", n + 1).parse().unwrap();
            assert_eq!(codes.claim_from(wrong, ip, t0), Err(ClaimError::Wrong));
        }
        let same_net: IpAddr = "2001:db8:1:2::ffff".parse().unwrap();
        assert_eq!(codes.claim_from(&code, same_net, t0), Err(ClaimError::TooMany));
        let mapped: IpAddr = "::ffff:192.168.1.30".parse().unwrap();
        assert_eq!(source_key(mapped), "192.168.1.30".parse::<IpAddr>().unwrap());
        assert_eq!(codes.claim_from(&code, mapped, t0), Ok(()), "another network pairs");
    }

    #[test]
    fn many_sources_together_cannot_void_the_code() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for n in 0..CODE_MAX_WRONG_ALL {
            let ip: IpAddr = format!("198.51.100.{}", n / 2 + 1).parse().unwrap();
            assert_eq!(codes.claim_from(wrong, ip, t0), Err(ClaimError::Wrong), "try {n}");
        }
        let guesser: IpAddr = "198.51.100.1".parse().unwrap();
        assert_eq!(codes.claim_from(&code, guesser, t0), Err(ClaimError::TooMany), "a source that guessed wrong waits");
        let fresh: IpAddr = "198.51.100.200".parse().unwrap();
        assert_eq!(codes.claim_from(wrong, fresh, t0), Err(ClaimError::Wrong), "a new source gets one try");
        assert_eq!(codes.claim_from(&code, fresh, t0), Err(ClaimError::TooMany), "and no more");
        for n in 0..50u32 {
            let ip: IpAddr = format!("203.0.113.{}", n + 1).parse().unwrap();
            assert_eq!(codes.claim_from(wrong, ip, t0 + Duration::from_secs(u64::from(n))), Err(ClaimError::Wrong));
            assert_eq!(codes.claim_from(wrong, ip, t0 + Duration::from_secs(u64::from(n))), Err(ClaimError::TooMany));
        }
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        assert_eq!(codes.claim_from(&code, phone, t0 + Duration::from_secs(60)), Ok(()), "the phone being paired still pairs");
    }

    #[test]
    fn a_new_code_replaces_the_old_one() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let old = codes.issue(t0);
        let mut new = codes.issue(t0);
        while new == old {
            new = codes.issue(t0);
        }
        assert_eq!(codes.claim(&old, t0), Err(ClaimError::Wrong), "the old one no longer works");
        assert_eq!(codes.claim(&new, t0), Ok(()));
    }

    #[test]
    fn a_busy_minute_holds_back_only_the_sources_that_guessed_wrong() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        for n in 0..CLAIM_WRONG_PER_MINUTE {
            let ip: IpAddr = format!("198.51.100.{}", n / CODE_MAX_WRONG + 1).parse().unwrap();
            assert_eq!(codes.claim_from("123456", ip, t0), Err(ClaimError::NoCode));
        }
        let code = codes.issue(t0);
        let guesser: IpAddr = "198.51.100.1".parse().unwrap();
        assert_eq!(codes.claim_from(&code, guesser, t0), Err(ClaimError::TooMany), "held for the rest of the minute");
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        assert_eq!(codes.claim_from(&code, phone, t0), Ok(()), "the phone being paired is not held back");
        let code = codes.issue(t0);
        assert_eq!(codes.claim_from(&code, guesser, t0 + Duration::from_secs(60)), Ok(()), "the next minute it works");
    }

    #[test]
    fn guessing_with_no_code_in_use_cannot_block_the_next_one() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        for n in 0..200u32 {
            let ip: IpAddr = format!("198.51.100.{}", n + 1).parse().unwrap();
            let _ = codes.claim_from("123456", ip, t0);
        }
        let code = codes.issue(t0 + Duration::from_secs(1));
        let phone: IpAddr = "2001:db8:5::30".parse().unwrap();
        assert_eq!(codes.claim_from(&code, phone, t0 + Duration::from_secs(2)), Ok(()));
    }

    const PIN: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";

    /// A phone's first step with `code`: its side, and Bageo's answer.
    fn begin(
        codes: &PairCodes,
        code: &str,
        pin: &str,
        from: IpAddr,
        now: Instant,
    ) -> (crate::pair_v2::PhoneSide, Result<(String, Vec<u8>), ClaimError>) {
        let phone = crate::pair_v2::PhoneSide::start(code, pin);
        let pa = crate::pair_v2::decode_point(phone.share()).unwrap();
        let started = codes.start(&pa, PIN, from, now);
        (phone, started)
    }

    fn other(code: &str) -> &'static str {
        if code == "000000" { "000001" } else { "000000" }
    }

    #[test]
    fn an_exchange_works_once_and_its_confirmation_cannot_be_sent_again() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let phone_ip: IpAddr = "192.168.1.30".parse().unwrap();
        let (phone, started) = begin(&codes, &code, PIN, phone_ip, t0);
        let (id, pb) = started.unwrap();
        let ca = phone.finish(&pb).unwrap().phone_confirm();
        let paired = codes.finish(&id, &ca, PIN, phone_ip, t0).expect("paired");
        assert!(phone.finish(&pb).unwrap().check_host(&paired.host_confirm));
        assert_eq!(codes.finish(&id, &ca, PIN, phone_ip, t0).err(), Some(ClaimError::NoSession), "cA sent again");
        assert_eq!(codes.claim_from(&code, phone_ip, t0), Err(ClaimError::NoCode), "the code is used");
    }

    #[test]
    fn a_wrong_confirmation_is_one_wrong_try_and_gives_nothing() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let guesser: IpAddr = "203.0.113.5".parse().unwrap();
        let (_, started) = begin(&codes, other(&code), PIN, guesser, t0);
        let (id, _) = started.unwrap();
        assert_eq!(codes.finish(&id, &[0u8; 32], PIN, guesser, t0).err(), Some(ClaimError::Wrong));
        for _ in 1..CODE_MAX_WRONG {
            assert_eq!(codes.claim_from(other(&code), guesser, t0), Err(ClaimError::Wrong));
        }
        assert_eq!(codes.claim_from(&code, guesser, t0), Err(ClaimError::TooMany), "five exchanges, five tries");
        assert_eq!(codes.claim_from(&code, "192.168.1.30".parse().unwrap(), t0), Ok(()));
    }

    #[test]
    fn the_phone_must_have_seen_bageos_certificate() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let from: IpAddr = "192.168.1.30".parse().unwrap();
        // The phone talked to another certificate (someone in between): the keys differ.
        let (phone, started) = begin(&codes, &code, &"0f".repeat(32), from, t0);
        let (id, pb) = started.unwrap();
        let ca = phone.finish(&pb).unwrap().phone_confirm();
        assert_eq!(codes.finish(&id, &ca, PIN, from, t0).err(), Some(ClaimError::Wrong));
        assert_eq!(codes.claim_from(&code, from, t0), Ok(()), "the code still works with the right certificate");
    }

    #[test]
    fn an_exchange_left_waiting_counts_as_a_wrong_try() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let guesser: IpAddr = "203.0.113.5".parse().unwrap();
        for _ in 0..CODE_MAX_WRONG {
            assert!(begin(&codes, other(&code), PIN, guesser, t0).1.is_ok());
        }
        assert_eq!(codes.lock().sessions.len(), 1, "one exchange per source: each start ended the one before");
        assert_eq!(begin(&codes, &code, PIN, guesser, t0).1.err(), Some(ClaimError::TooMany), "five ended unfinished are five tries");
        assert!(codes.lock().sessions.is_empty());
        let later = t0 + SESSION_TTL;
        assert_eq!(codes.claim_from(&code, guesser, later), Err(ClaimError::TooMany), "they ran out: five wrong tries");
        assert_eq!(codes.claim_from(&code, "192.168.1.30".parse().unwrap(), later), Ok(()), "the phone still pairs");
    }

    #[test]
    fn a_late_confirmation_is_refused_and_counted() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let from: IpAddr = "192.168.1.30".parse().unwrap();
        let (phone, started) = begin(&codes, &code, PIN, from, t0);
        let (id, pb) = started.unwrap();
        let ca = phone.finish(&pb).unwrap().phone_confirm();
        assert_eq!(codes.finish(&id, &ca, PIN, from, t0 + SESSION_TTL).err(), Some(ClaimError::NoSession));
        assert_eq!(codes.lock().sources[&from].code_wrong, 1, "one wrong try, not two");
        assert_eq!(codes.claim_from(&code, from, t0 + SESSION_TTL), Ok(()), "a new exchange in time works");
    }

    #[test]
    fn an_exchange_on_a_replaced_code_cannot_use_the_new_one() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let old = codes.issue(t0);
        let from: IpAddr = "192.168.1.30".parse().unwrap();
        let (phone, started) = begin(&codes, &old, PIN, from, t0);
        let (id, pb) = started.unwrap();
        let new = codes.issue(t0);
        let ca = phone.finish(&pb).unwrap().phone_confirm();
        assert_eq!(codes.finish(&id, &ca, PIN, from, t0).err(), Some(ClaimError::NoCode));
        assert_eq!(codes.claim_from(&new, from, t0), Ok(()));
    }

    #[test]
    fn a_full_table_still_lets_a_clean_source_in() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let ip = |n: usize| -> IpAddr { format!("10.0.{}.{}", n / 250, n % 250 + 1).parse().unwrap() };
        for n in 0..MAX_SESSIONS {
            let at = t0 + Duration::from_millis(n as u64);
            assert!(begin(&codes, other(&code), PIN, ip(n), at).1.is_ok(), "exchange {n}");
        }
        assert_eq!(codes.lock().sessions.len(), MAX_SESSIONS);
        let at = t0 + Duration::from_secs(1);
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        let (mine, started) = begin(&codes, &code, PIN, phone, at);
        let (id, pb) = started.expect("a source that has not guessed wrong gets in");
        assert_eq!(codes.lock().sessions.len(), MAX_SESSIONS, "the oldest made room");
        assert_eq!(codes.lock().sources[&ip(0)].code_wrong, 1, "the oldest ended as a wrong try");
        assert_eq!(begin(&codes, other(&code), PIN, ip(0), at).1.err(), Some(ClaimError::TooMany), "one that guessed wrong waits");
        let ca = mine.finish(&pb).unwrap().phone_confirm();
        assert!(codes.finish(&id, &ca, PIN, phone, at).is_ok(), "the phone pairs");
    }

    #[test]
    fn unknown_exchanges_count_against_their_source_only() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let prober: IpAddr = "203.0.113.9".parse().unwrap();
        for n in 0..CLAIM_WRONG_PER_MINUTE_EACH {
            let unknown = codes.finish(&format!("{n:032x}"), &[0u8; 32], PIN, prober, t0).err();
            assert_eq!(unknown, Some(ClaimError::NoSession), "try {n}");
        }
        for _ in 0..50 {
            let held = codes.finish(&"00".repeat(16), &[0u8; 32], PIN, prober, t0).err();
            assert_eq!(held, Some(ClaimError::TooMany), "past its limit per minute");
        }
        assert_eq!(codes.lock().window_wrong, 0, "nothing in the totals: nobody else is held back");
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        let wrong = other(&code);
        assert_eq!(codes.claim_from(wrong, phone, t0), Err(ClaimError::Wrong), "a typo");
        assert_eq!(codes.claim_from(&code, phone, t0), Ok(()), "the phone still pairs");
    }

    #[test]
    fn the_finish_must_come_over_the_same_certificate() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let from: IpAddr = "192.168.1.30".parse().unwrap();
        let (phone, started) = begin(&codes, &code, PIN, from, t0);
        let (id, pb) = started.unwrap();
        let ca = phone.finish(&pb).unwrap().phone_confirm();
        let other_pin = "0f".repeat(32);
        assert_eq!(codes.finish(&id, &ca, &other_pin, from, t0).err(), Some(ClaimError::Wrong));
        assert_eq!(codes.lock().sources[&from].code_wrong, 1, "counted as a wrong try");
        assert_eq!(codes.finish(&id, &ca, PIN, from, t0).err(), Some(ClaimError::NoSession), "and the exchange is over");
        assert_eq!(codes.claim_from(&code, from, t0), Ok(()));
    }

    /// The code an app before SPAKE2 sent: an HMAC keyed by it.
    fn old_mac(code: &str, cnonce: &str, pin: &str) -> String {
        use hmac::Mac as _;
        let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(code.as_bytes()).unwrap();
        m.update(format!("bageo-claim-req-v1:{cnonce}:{pin}").as_bytes());
        crate::pair_v2::hex(&m.finalize().into_bytes())
    }

    #[test]
    fn the_console_hears_of_an_old_app() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        assert!(!codes.note_old_app(&OldTry::Code("123456"), t0));
        assert_eq!(codes.status(t0), (false, false), "no code in use");
        let code = codes.issue(t0);
        assert_eq!(codes.status(t0), (true, false));
        assert!(codes.note_old_app(&OldTry::Code(&format!(" {code} ")), t0));
        assert_eq!(codes.status(t0), (false, true), "voided, and the console still says why");
        assert_eq!(codes.status(t0 + CODE_TTL), (false, true), "until a new code is made");
        let code = codes.issue(t0);
        assert_eq!(codes.status(t0), (true, false), "a new code starts clean");
        assert_eq!(codes.claim(&code, t0), Ok(()));
        assert_eq!(codes.status(t0), (false, false), "used");
        let code = codes.issue(t0);
        assert_eq!(codes.status(t0 + CODE_TTL), (false, false), "expired");
        assert!(!codes.note_old_app(&OldTry::Code(&code), t0 + CODE_TTL));
        assert_eq!(codes.status(t0 + CODE_TTL), (false, false), "an expired code is not voided again");
    }

    /// An old app that sent another code, or nothing it can be checked
    /// against, changes nothing: the code still pairs, no wrong try counted.
    #[test]
    fn an_old_app_with_another_code_voids_nothing() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let other = if code == "000000" { "000001" } else { "000000" };
        let cnonce = "ab".repeat(16);
        let (mac_of_other, mac_other_pin) = (old_mac(other, &cnonce, PIN), old_mac(&code, &cnonce, &"0f".repeat(32)));
        for tried in [
            OldTry::Code(other),
            OldTry::Code(""),
            OldTry::Code(&code[..5]),
            OldTry::mac(&cnonce, &mac_of_other, PIN).unwrap(),
            OldTry::mac(&cnonce, &mac_other_pin, PIN).unwrap(),
        ] {
            assert!(!codes.note_old_app(&tried, t0));
        }
        assert!(OldTry::mac(&cnonce, "zz", PIN).is_none());
        assert_eq!(codes.status(t0), (true, false), "still in use, and the console says nothing");
        {
            let inner = codes.lock();
            assert!(inner.sources.is_empty() && inner.window_wrong == 0, "no wrong try counted");
            assert_eq!(inner.pending.as_ref().map(|p| (p.wrong, p.old_tries)), Some((0, 3)), "only the well-formed checked");
        }
        assert_eq!(codes.claim(&code, t0), Ok(()), "the code still pairs");
    }

    /// The old way checks [`OLD_APP_MAX_TRIES`] tries on a code, from anyone:
    /// after that even the code itself voids nothing, until a new code is made.
    #[test]
    fn the_old_way_checks_five_tries_a_code() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let other = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..OLD_APP_MAX_TRIES {
            assert!(!codes.note_old_app(&OldTry::code(other).unwrap(), t0));
        }
        let cnonce = "ab".repeat(16);
        let mac = old_mac(&code, &cnonce, PIN);
        assert!(!codes.note_old_app(&OldTry::code(&code).unwrap(), t0), "the sixth try is not checked");
        assert!(!codes.note_old_app(&OldTry::mac(&cnonce, &mac, PIN).unwrap(), t0), "nor its MAC");
        assert_eq!(codes.status(t0), (true, false), "still in use, and the console says nothing");
        assert_eq!(codes.lock().pending.as_ref().map(|p| p.old_tries), Some(OLD_APP_MAX_TRIES), "no more counted");
        assert_eq!(codes.claim(&code, t0), Ok(()), "the code still pairs");

        let code = codes.issue(t0);
        assert_eq!(codes.lock().pending.as_ref().map(|p| p.old_tries), Some(0), "a new code starts over");
        for _ in 1..OLD_APP_MAX_TRIES {
            assert!(!codes.note_old_app(&OldTry::code(other).unwrap(), t0));
        }
        assert!(codes.note_old_app(&OldTry::code(&code).unwrap(), t0), "the fifth try is checked");
        assert_eq!(codes.status(t0), (false, true));
    }

    /// Only the form the old apps sent is taken: anything else is not
    /// checked, voids nothing and is not counted.
    #[test]
    fn the_old_way_takes_only_what_old_apps_sent() {
        for sent in ["", "   ", "12345", "1234567", "12a456", "12 456", "+12345", "１２３４５６"] {
            assert!(OldTry::code(sent).is_none(), "{sent:?}");
        }
        assert!(matches!(OldTry::code(" 012345 "), Some(OldTry::Code("012345"))));
        let mac = "ab".repeat(32);
        let long = "c".repeat(OLD_APP_MAX_CNONCE + 1);
        for cnonce in ["", "  ", long.as_str()] {
            assert!(OldTry::mac(cnonce, &mac, PIN).is_none(), "cnonce of {}", cnonce.len());
        }
        assert!(OldTry::mac(&"c".repeat(OLD_APP_MAX_CNONCE), &mac, PIN).is_some());
        for code_mac in ["ab".repeat(31), "ab".repeat(33), format!("{mac}a"), format!("zz{}", &mac[2..]), String::new()] {
            assert!(OldTry::mac("cd", &code_mac, PIN).is_none(), "{code_mac}");
        }
        assert!(OldTry::mac("cd", &mac.to_ascii_uppercase(), PIN).is_some(), "either case");

        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let padded = format!("{code}0");
        for tried in [
            OldTry::Code(&padded),
            OldTry::Code(""),
            OldTry::Mac { cnonce: &long, mac: [0; 32], cert_pin_sha256: PIN },
            OldTry::Mac { cnonce: " ", mac: [0; 32], cert_pin_sha256: PIN },
        ] {
            assert!(!codes.note_old_app(&tried, t0));
        }
        assert_eq!(codes.lock().pending.as_ref().map(|p| p.old_tries), Some(0), "not counted");
        assert_eq!(codes.status(t0), (true, false));
    }

    /// An app before SPAKE2 sent this very code as its MAC: voided.
    #[test]
    fn an_old_app_mac_of_the_code_voids_it() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let cnonce = "cd".repeat(16);
        let mac = old_mac(&code, &cnonce, PIN).to_ascii_uppercase();
        assert!(codes.note_old_app(&OldTry::mac(&cnonce, &mac, PIN).unwrap(), t0));
        assert_eq!(codes.status(t0), (false, true));
        assert_eq!(codes.claim(&code, t0), Err(ClaimError::NoCode));
    }

    /// An old app sent the code its own way: that code cannot pair any more,
    /// not even by SPAKE2, nor finish an exchange started before.
    #[test]
    fn a_code_an_old_app_tried_no_longer_pairs() {
        let codes = PairCodes::new();
        let t0 = Instant::now();
        let code = codes.issue(t0);
        let phone: IpAddr = "192.168.1.30".parse().unwrap();
        let (early, started) = begin(&codes, &code, PIN, phone, t0);
        let (id, pb) = started.unwrap();
        assert!(codes.note_old_app(&OldTry::Code(&code), t0));
        let ca = early.finish(&pb).unwrap().phone_confirm();
        assert_eq!(codes.finish(&id, &ca, PIN, phone, t0).err(), Some(ClaimError::NoCode), "started before");
        assert_eq!(codes.claim_from(&code, phone, t0), Err(ClaimError::NoCode), "the same code, the new way");
        let fresh = codes.issue(t0);
        assert_eq!(codes.claim_from(&fresh, phone, t0), Ok(()), "a new code pairs");
    }
}
