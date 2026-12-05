// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Console sign-ins. The browser trades the console password once
//! (`POST /calls/api/login`) for a random key the agent keeps; the key comes
//! back in a cookie the page's scripts cannot read (`HttpOnly`) and that other
//! sites never send (`SameSite=Strict`), so the page keeps no password. A
//! sign-in ends after [`TTL_SECS`], when its browser signs out, when every
//! sign-in is ended from the console, and when the console password changes:
//! each one remembers a salted hash of the password it was made with.
//!
//! The agent keeps only a hash of each key, in [`FILE`] next to `settings.json`
//! (owner-only), so sign-ins last over a restart.
//!
//! Before any password is set the console answers nobody. The first password
//! is set from this computer with a one-time setup code ([`start_setup`]) that
//! Bageo writes to [`SETUP_FILE`] (its log names only the file): a reverse proxy on this
//! computer can look exactly like this computer, but cannot read the code.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use axum::http::{header, HeaderMap, HeaderValue, Method};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The cookie that carries a sign-in over plain HTTP.
pub const COOKIE: &str = "bageo_session";
/// The cookie that carries a sign-in over TLS (`Secure`, bound to this host).
pub const HOST_COOKIE: &str = "__Host-bageo_session";
/// The path the plain HTTP cookie goes to: the console and its API only.
pub const COOKIE_PATH: &str = "/calls";
/// How long a sign-in lasts: 30 days.
pub const TTL_SECS: i64 = 30 * 24 * 60 * 60;
/// The header the console sends with every request. A page on another site
/// cannot add it: that needs the agent's permission (CORS), which it never gives.
pub const CONSOLE_HEADER: &str = "x-bageo-console";
/// Sign-ins kept at most; the oldest go first.
const MAX_SESSIONS: usize = 200;
/// The file in the data directory that holds the sign-ins.
const FILE: &str = "console-sessions.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// SHA-256 of the key, in hex.
    id: String,
    /// [`Sessions::tag`] of the password it was made with.
    pw: String,
    /// When it ends (unix seconds).
    exp: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    salt: String,
    #[serde(default)]
    sessions: Vec<Entry>,
}

/// The sign-ins, kept in a file (`path`) or, without one, for this run only.
#[derive(Debug)]
pub struct Sessions {
    salt: [u8; 32],
    list: Vec<Entry>,
    path: Option<PathBuf>,
}

fn random_bytes() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    if getrandom::getrandom(&mut bytes).is_err() {
        bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    bytes
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex32(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The id a key is kept under: its SHA-256. None for anything that is not a key
/// this agent could have made (64 hex digits).
fn id_of(key: &str) -> Option<String> {
    from_hex32(key)?;
    Some(to_hex(&Sha256::digest(key.trim().to_ascii_lowercase().as_bytes())))
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Sessions {
    /// Sign-ins for this run only.
    pub fn in_memory() -> Self {
        Self { salt: random_bytes(), list: Vec::new(), path: None }
    }

    /// The sign-ins kept in `path`; none when it is missing or cannot be read.
    pub fn open(path: PathBuf) -> Self {
        let saved: Saved = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let salt = from_hex32(&saved.salt);
        let mut s = Self {
            salt: salt.unwrap_or_else(random_bytes),
            // Sign-ins made with another salt can never be checked again.
            list: if salt.is_some() { saved.sessions } else { Vec::new() },
            path: Some(path),
        };
        let now = now_secs();
        s.list.retain(|e| e.exp > now && e.exp <= now + TTL_SECS && from_hex32(&e.id).is_some());
        s
    }

    /// What a sign-in remembers of `password`.
    fn tag(&self, password: &str) -> String {
        let mut h = Sha256::new();
        h.update(b"bageo-session-pw1");
        h.update(self.salt);
        h.update(password.trim().as_bytes());
        to_hex(&h.finalize())
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved = Saved { salt: to_hex(&self.salt), sessions: self.list.clone() };
        let Ok(body) = serde_json::to_vec(&saved) else { return };
        let tmp = path.with_extension("json.tmp");
        if let Err(e) = crate::private_file::write_atomic(path, &tmp, &body) {
            tracing::warn!("console sign-ins {}: {e}", path.display());
        }
    }

    /// A new sign-in for `password` (the right one, checked by the caller): its key.
    pub fn issue(&mut self, password: &str, now: i64) -> String {
        let key = to_hex(&random_bytes());
        let tag = self.tag(password);
        // Sign-ins that ended, or that were made with another password, go now.
        self.list.retain(|e| e.exp > now && e.pw == tag);
        while self.list.len() >= MAX_SESSIONS {
            self.list.remove(0);
        }
        if let Some(id) = id_of(&key) {
            self.list.push(Entry { id, pw: tag, exp: now + TTL_SECS });
        }
        self.save();
        key
    }

    /// `key` is a sign-in that has not ended, made with `password`.
    pub fn valid(&self, key: &str, password: &str, now: i64) -> bool {
        if password.trim().is_empty() {
            return false;
        }
        let Some(id) = id_of(key) else { return false };
        let tag = self.tag(password);
        self.list.iter().any(|e| e.id == id && e.exp > now && e.pw == tag)
    }

    /// Ends the sign-in `key`. False when there was none.
    pub fn end(&mut self, key: &str) -> bool {
        let Some(id) = id_of(key) else { return false };
        let before = self.list.len();
        self.list.retain(|e| e.id != id);
        let ended = self.list.len() != before;
        if ended {
            self.save();
        }
        ended
    }

    /// Ends every sign-in.
    pub fn end_all(&mut self) {
        self.list.clear();
        self.save();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.list.len()
    }
}

/// The sign-ins of this agent ([`FILE`] in the data directory; for this run
/// only in tests).
fn store() -> &'static Mutex<Sessions> {
    static STORE: OnceLock<Mutex<Sessions>> = OnceLock::new();
    STORE.get_or_init(|| {
        Mutex::new(if cfg!(test) {
            Sessions::in_memory()
        } else {
            Sessions::open(crate::config::data_dir().join(FILE))
        })
    })
}

fn with_store<T>(f: impl FnOnce(&mut Sessions) -> T) -> T {
    f(&mut store().lock().unwrap_or_else(|e| e.into_inner()))
}

/// A new sign-in for the console password `password`: its key.
pub fn issue(password: &str) -> String {
    with_store(|s| s.issue(password, now_secs()))
}

/// Ends the sign-in `key`.
pub fn end(key: &str) -> bool {
    with_store(|s| s.end(key))
}

/// Ends every sign-in.
pub fn end_all() {
    with_store(Sessions::end_all)
}

/// Is `name` one of the sign-in cookies ([`COOKIE`], [`HOST_COOKIE`])?
fn is_session_cookie(name: &str) -> bool {
    let name = name.trim();
    name == COOKIE || name == HOST_COOKIE
}

/// The sign-in key a request's cookies carry (the `__Host-` one first).
pub fn key_of(headers: &HeaderMap) -> Option<String> {
    let pairs: Vec<(String, String)> = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').to_string()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    [HOST_COOKIE, COOKIE]
        .iter()
        .find_map(|name| pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
}

/// The request carries a sign-in made with `password` that has not ended.
pub fn signed_in(headers: &HeaderMap, password: &str) -> bool {
    match key_of(headers) {
        Some(key) => with_store(|s| s.valid(&key, password, now_secs())),
        None => false,
    }
}

/// The cookie that keeps the sign-in `key`. Over TLS it is `__Host-` with
/// `Secure` (the browser sends it only over TLS, to this host; that prefix
/// requires `Path=/`); over plain HTTP it goes to the console's paths only
/// (`/calls`), not to the rest of this host.
pub fn set_cookie(key: &str, secure: bool) -> HeaderValue {
    let v = if secure {
        format!("{HOST_COOKIE}={key}; Path=/; Max-Age={TTL_SECS}; HttpOnly; SameSite=Strict; Secure")
    } else {
        format!("{COOKIE}={key}; Path={COOKIE_PATH}; Max-Age={TTL_SECS}; HttpOnly; SameSite=Strict")
    };
    HeaderValue::from_str(&v).unwrap_or_else(|_| clear_cookie(secure))
}

/// The cookie that ends the sign-in in the browser.
pub fn clear_cookie(secure: bool) -> HeaderValue {
    if secure {
        HeaderValue::from_static("__Host-bageo_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict; Secure")
    } else {
        HeaderValue::from_static("bageo_session=; Path=/calls; Max-Age=0; HttpOnly; SameSite=Strict")
    }
}

/// Takes the sign-in cookies out of a request; other cookies stay.
pub fn strip(headers: &mut HeaderMap) {
    let kept: Vec<String> = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .filter(|p| !p.is_empty() && !is_session_cookie(p.split_once('=').map_or(*p, |(k, _)| k)))
        .map(str::to_string)
        .collect();
    headers.remove(header::COOKIE);
    if kept.is_empty() {
        return;
    }
    if let Ok(v) = HeaderValue::from_str(&kept.join("; ")) {
        headers.insert(header::COOKIE, v);
    }
}

/// A host and port as written in a `Host` header or an origin: the host in
/// lower case, without brackets or a trailing dot.
fn split_authority(raw: &str) -> Option<(String, Option<u16>)> {
    let raw = raw.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    let (host, port) = if let Some(rest) = raw.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p.parse::<u16>().ok()?),
            None if after.is_empty() => None,
            None => return None,
        };
        (h.to_string(), port)
    } else {
        match raw.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.to_string(), Some(p.parse::<u16>().ok()?)),
            Some(_) => return None,
            None => (raw.clone(), None),
        }
    };
    let host = host.trim_end_matches('.').to_string();
    (!host.is_empty()).then_some((host, port))
}

/// The origin (`scheme://host[:port]`) of `url`: its host and port (the
/// scheme's own port when none is written).
fn origin_parts(url: &str) -> Option<(String, u16)> {
    let u = url::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    Some((host, u.port_or_known_default()?))
}

/// Whether a request may use its sign-in cookie. Reading (GET, HEAD) may: other
/// sites never send the cookie, and they cannot read the answer. A request that
/// changes something must come from the console itself: it carries
/// [`CONSOLE_HEADER`], and its `Origin`, when it has one, is the address it was
/// sent to (`Host`, a proxy's `X-Forwarded-Host`, or the console address in
/// `public_url`). A WebSocket must name such an `Origin` (it cannot carry the header).
/// A `Host` without a port stands for the request's own default port (`secure`:
/// it came over TLS, 443; else 80).
pub fn cookie_allowed(method: &Method, headers: &HeaderMap, public_url: &str, secure: bool) -> bool {
    let websocket = headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let reading = matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    if reading && !websocket {
        return true;
    }
    if !websocket && !headers.contains_key(CONSOLE_HEADER) {
        return false;
    }
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let Some(origin) = origin else {
        return !websocket;
    };
    let Some((o_host, o_port)) = origin_parts(origin) else {
        return false;
    };
    let default_port = if secure { 443 } else { 80 };
    let named = |raw: Option<&str>| {
        raw.and_then(|r| r.split(',').next())
            .and_then(split_authority)
            .is_some_and(|(h, p)| h == o_host && p.unwrap_or(default_port) == o_port)
    };
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    named(text("host"))
        || named(text("x-forwarded-host"))
        || origin_parts(public_url).is_some_and(|(h, p)| h == o_host && p == o_port)
}

// ---------------------------------------------------------------------------
// The first password
// ---------------------------------------------------------------------------

/// The file in the data directory that holds the setup code while no console
/// password is set (owner-only): Bageo Status reads it from there.
pub const SETUP_FILE: &str = "console-setup-code.txt";
/// Wrong setup codes after which a new code is made.
pub const SETUP_TRIES: u32 = 5;
/// New codes made for wrong ones within [`SETUP_RENEW_WINDOW`] at most: past
/// that the code stays (still about 59 bits against guessing), so a stranger
/// sending wrong codes cannot keep replacing the owner's.
pub const SETUP_RENEWALS: usize = 3;
pub const SETUP_RENEW_WINDOW: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// The letters of a setup code: no 0/O, 1/I/L that are easy to mix up.
const SETUP_ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
/// Letters in a setup code (about 59 bits).
const SETUP_LEN: usize = 12;

#[derive(Debug)]
struct Setup {
    code: String,
    wrong: u32,
    file: Option<PathBuf>,
    /// When codes were replaced after wrong ones (within the last window).
    renewed: Vec<std::time::Instant>,
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);

fn setup_lock() -> std::sync::MutexGuard<'static, Option<Setup>> {
    SETUP.lock().unwrap_or_else(|e| e.into_inner())
}

/// A new setup code, written `XXXX-XXXX-XXXX` (each letter drawn evenly from
/// [`SETUP_ALPHABET`]).
fn new_setup_code() -> String {
    let n = SETUP_ALPHABET.len();
    let limit = 256 - 256 % n;
    let mut letters = Vec::with_capacity(SETUP_LEN);
    while letters.len() < SETUP_LEN {
        for b in random_bytes() {
            if (b as usize) < limit && letters.len() < SETUP_LEN {
                letters.push(SETUP_ALPHABET[b as usize % n] as char);
            }
        }
    }
    letters.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// A typed setup code as it is compared: letters and digits only, in upper
/// case. Full-width letters, digits, spaces and dashes (typed with a Chinese,
/// Japanese or Korean keyboard) count as the plain ones; spaces and dashes of
/// any kind are dropped.
pub fn normalize_setup_code(typed: &str) -> String {
    typed
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn write_setup_file(path: &std::path::Path, code: &str) {
    let tmp = path.with_extension("txt.tmp");
    if let Err(e) = crate::private_file::write_atomic(path, &tmp, format!("{code}\n").as_bytes()) {
        tracing::warn!("setup code {}: {e}", path.display());
    }
}

/// No console password is set: makes the setup code that the first password
/// needs, keeps it in `file` (none in tests) and returns it.
pub fn start_setup(file: Option<PathBuf>) -> String {
    let code = new_setup_code();
    if let Some(path) = &file {
        write_setup_file(path, &code);
    }
    *setup_lock() = Some(Setup { code: code.clone(), wrong: 0, file, renewed: Vec::new() });
    code
}

/// A console password is set: the setup code is gone, its file too.
pub fn end_setup(file: Option<&std::path::Path>) {
    let old = setup_lock().take();
    for path in [old.and_then(|s| s.file), file.map(std::path::Path::to_path_buf)].into_iter().flatten() {
        let _ = std::fs::remove_file(path);
    }
}

/// The setup code in use, if any.
pub fn setup_code() -> Option<String> {
    setup_lock().as_ref().map(|s| s.code.clone())
}

/// What a typed setup code came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupCheck {
    Right,
    Wrong,
    /// Wrong, and the last of [`SETUP_TRIES`]: a new code was made.
    Renewed,
    /// No setup code is in use (a password is set, or Bageo runs inside the phone app).
    NoCode,
}

/// Checks a typed setup code (in constant time). After [`SETUP_TRIES`] wrong
/// ones a new code is made, at most [`SETUP_RENEWALS`] times an hour. The new
/// code goes to the file only, never to the log.
pub fn check_setup(typed: &str) -> SetupCheck {
    let mut guard = setup_lock();
    let Some(setup) = guard.as_mut() else {
        return SetupCheck::NoCode;
    };
    let want = normalize_setup_code(&setup.code);
    let got = normalize_setup_code(typed);
    if !got.is_empty() && crate::mcp::same(&got, &want) {
        return SetupCheck::Right;
    }
    setup.wrong += 1;
    if setup.wrong < SETUP_TRIES {
        return SetupCheck::Wrong;
    }
    setup.wrong = 0;
    let now = std::time::Instant::now();
    setup.renewed.retain(|at| now.duration_since(*at) < SETUP_RENEW_WINDOW);
    if setup.renewed.len() >= SETUP_RENEWALS {
        tracing::warn!("{SETUP_TRIES} more wrong setup codes: the code stays (enough new ones this hour)");
        return SetupCheck::Wrong;
    }
    setup.renewed.push(now);
    setup.code = new_setup_code();
    if let Some(path) = &setup.file {
        write_setup_file(path, &setup.code);
    }
    tracing::warn!(
        "{SETUP_TRIES} wrong setup codes: a new setup code is in {}",
        setup.file.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| SETUP_FILE.to_string())
    );
    SetupCheck::Renewed
}

/// Tests that use the one setup code of this program take turns.
#[cfg(test)]
pub(crate) fn setup_test_turn() -> &'static tokio::sync::Mutex<()> {
    static TURN: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    TURN.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn setup_codes_are_long_plain_and_different() {
        let a = new_setup_code();
        assert_eq!(a.len(), SETUP_LEN + 2, "{a}");
        assert!(a.split('-').all(|g| g.len() == 4), "{a}");
        assert!(normalize_setup_code(&a).bytes().all(|b| SETUP_ALPHABET.contains(&b)), "{a}");
        assert_ne!(a, new_setup_code());
    }

    #[test]
    fn a_setup_code_is_read_however_it_is_typed() {
        let want = "ABCD2345WXYZ";
        for typed in [
            "ABCD-2345-WXYZ",
            "abcd 2345 wxyz",
            " abcd2345wxyz\n",
            // Full-width letters, digits, dash and space (Chinese, Japanese and Korean keyboards).
            "ＡＢＣＤ－２３４５　ＷＸＹＺ",
            "ａｂｃｄ２３４５ｗｘｙｚ",
        ] {
            assert_eq!(normalize_setup_code(typed), want, "{typed:?}");
        }
        // Other scripts are not letters of a code.
        for typed in ["設定碼", "кодАБВ", "رمز", "קוד", "कोड", "รหัส", "e\u{301}"] {
            let n = normalize_setup_code(typed);
            assert!(n.chars().all(|c| c.is_ascii_alphanumeric()), "{typed:?} -> {n:?}");
            assert_ne!(n, want);
        }
    }

    #[tokio::test]
    async fn wrong_setup_codes_make_a_new_one() {
        let _turn = setup_test_turn().lock().await;
        let dir = std::env::temp_dir().join(format!("bageo-setup-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join(SETUP_FILE);
        let code = start_setup(Some(path.clone()));
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), code);
        assert_eq!(setup_code().as_deref(), Some(code.as_str()));
        assert_eq!(check_setup(""), SetupCheck::Wrong);
        for _ in 1..SETUP_TRIES - 1 {
            assert_eq!(check_setup("AAAA-AAAA-AAAA"), SetupCheck::Wrong);
        }
        assert_eq!(check_setup(&code.to_ascii_lowercase()), SetupCheck::Right, "right before the limit");
        assert_eq!(check_setup("AAAA-AAAA-AAAA"), SetupCheck::Renewed);
        let renewed = setup_code().unwrap();
        assert_ne!(renewed, code);
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), renewed, "the file has the new one");
        assert_eq!(check_setup(&code), SetupCheck::Wrong, "the old one no longer works");
        assert_eq!(check_setup(&renewed), SetupCheck::Right);
        end_setup(None);
        assert!(!path.exists(), "a set password removes the file");
        assert_eq!(check_setup(&renewed), SetupCheck::NoCode);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sign_in_works_until_it_ends() {
        let mut s = Sessions::in_memory();
        let key = s.issue("right-password", NOW);
        assert_eq!(key.len(), 64);
        assert!(s.valid(&key, "right-password", NOW));
        assert!(s.valid(&key.to_ascii_uppercase(), "right-password", NOW), "hex in either case");
        assert!(s.valid(&key, "right-password", NOW + TTL_SECS - 1));
        assert!(!s.valid(&key, "right-password", NOW + TTL_SECS), "30 days later");
        assert!(!s.valid(&key, "", NOW), "no password set: nothing to sign in to");
        assert!(!s.valid("", "right-password", NOW));
        assert!(!s.valid("not-a-key", "right-password", NOW));
        assert!(!s.valid(&"0".repeat(64), "right-password", NOW), "a key it never made");
        let other = s.issue("right-password", NOW);
        assert_ne!(key, other);
        assert!(s.end(&key));
        assert!(!s.end(&key));
        assert!(!s.valid(&key, "right-password", NOW), "signed out");
        assert!(s.valid(&other, "right-password", NOW), "the other browser stays");
        s.end_all();
        assert!(!s.valid(&other, "right-password", NOW));
    }

    #[test]
    fn a_new_password_ends_every_sign_in() {
        let mut s = Sessions::in_memory();
        let a = s.issue("old-password-1", NOW);
        let b = s.issue("old-password-1", NOW);
        assert!(s.valid(&a, "old-password-1", NOW) && s.valid(&b, "old-password-1", NOW));
        for new in ["new-password-2", "old-password-1 ", "OLD-PASSWORD-1"] {
            assert_eq!(s.valid(&a, new, NOW), new.trim() == "old-password-1", "{new:?}");
        }
        // Signing in with the new password drops the old ones.
        let c = s.issue("new-password-2", NOW);
        assert!(s.valid(&c, "new-password-2", NOW));
        assert_eq!(s.len(), 1);
        assert!(!s.valid(&a, "old-password-1", NOW));
    }

    #[test]
    fn passwords_in_every_script_are_told_apart() {
        let pws = [
            "密碼測試一二三四", "パスワードです", "비밀번호입니다", "Contraseña-ñ", "пароль-Ёж", "كلمة السر", "סיסמה סודית",
            "पासवर्ड नमस्ते", "รหัสผ่านไทย", "ពាក្យសម្ងាត់", "Пароль👍🏽", "e\u{301}cole-pass", "école-pass",
        ];
        let salt = Sessions::in_memory().salt;
        for (i, p) in pws.iter().enumerate() {
            let mut s = Sessions { salt, list: Vec::new(), path: None };
            let key = s.issue(p, NOW);
            for (j, q) in pws.iter().enumerate() {
                assert_eq!(s.valid(&key, q, NOW), i == j, "{p} with {q}");
            }
        }
    }

    #[test]
    fn sign_ins_last_over_a_restart_and_the_file_holds_no_key() {
        let dir = std::env::temp_dir().join(format!("bageo-sessions-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join(FILE);
        let now = now_secs();
        let key = Sessions::open(path.clone()).issue("restart-password", now);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains(&key), "the key itself is not kept");
        assert!(!raw.contains("restart-password"));
        let again = Sessions::open(path.clone());
        assert!(again.valid(&key, "restart-password", now));
        // A broken file: no sign-ins, nothing fails.
        std::fs::write(&path, b"{not json").unwrap();
        assert!(!Sessions::open(path.clone()).valid(&key, "restart-password", now));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn at_most_max_sessions_are_kept() {
        let mut s = Sessions::in_memory();
        let first = s.issue("many-password", NOW);
        for _ in 0..MAX_SESSIONS + 5 {
            s.issue("many-password", NOW);
        }
        assert_eq!(s.len(), MAX_SESSIONS);
        assert!(!s.valid(&first, "many-password", NOW), "the oldest went first");
    }

    #[test]
    fn the_cookie_is_read_among_others_and_taken_out_alone() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("pca_lang=ja; bageo_session=abc; x=1"));
        assert_eq!(key_of(&h).as_deref(), Some("abc"));
        strip(&mut h);
        assert_eq!(h.get(header::COOKIE).unwrap(), "pca_lang=ja; x=1");
        assert_eq!(key_of(&h), None);
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("bageo_session=abc"));
        strip(&mut h);
        assert!(h.get(header::COOKIE).is_none());
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("xbageo_session=abc; bageo_session_x=1"));
        assert_eq!(key_of(&h), None, "only the exact name");
        // Plain HTTP: the console's paths only.
        let c = set_cookie(&"a".repeat(64), false);
        let c = c.to_str().unwrap();
        assert!(c.starts_with("bageo_session="), "{c}");
        for part in ["HttpOnly", "SameSite=Strict", "; Path=/calls;", "Max-Age=2592000"] {
            assert!(c.contains(part), "{c}");
        }
        assert!(!c.contains("Secure"));
        // Over TLS: __Host- (Secure, Path=/, no Domain), read before the plain one.
        let s = set_cookie("k", true);
        let s = s.to_str().unwrap();
        assert!(s.starts_with("__Host-bageo_session=k; Path=/;") && s.ends_with("; Secure") && !s.contains("Domain"), "{s}");
        assert!(clear_cookie(false).to_str().unwrap().contains("Max-Age=0; ") && clear_cookie(false).to_str().unwrap().contains("Path=/calls"));
        assert!(clear_cookie(true).to_str().unwrap().starts_with("__Host-bageo_session=;"));
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("bageo_session=plain; __Host-bageo_session=tls; pca_lang=ko"));
        assert_eq!(key_of(&h).as_deref(), Some("tls"));
        strip(&mut h);
        assert_eq!(h.get(header::COOKIE).unwrap(), "pca_lang=ko");
    }

    #[tokio::test]
    async fn new_setup_codes_are_made_a_few_times_an_hour_at_most() {
        let _turn = setup_test_turn().lock().await;
        let first = start_setup(None);
        let mut codes = vec![first.clone()];
        for _ in 0..SETUP_RENEWALS {
            for _ in 0..SETUP_TRIES - 1 {
                assert_eq!(check_setup("WRONG"), SetupCheck::Wrong);
            }
            assert_eq!(check_setup("WRONG"), SetupCheck::Renewed);
            codes.push(setup_code().unwrap());
        }
        let kept = setup_code().unwrap();
        for _ in 0..SETUP_TRIES * 2 {
            assert_eq!(check_setup("WRONG"), SetupCheck::Wrong, "no more new codes this hour");
        }
        assert_eq!(setup_code().as_deref(), Some(kept.as_str()), "the owner's code stays");
        codes.dedup();
        assert_eq!(codes.len(), SETUP_RENEWALS + 1);
        assert_eq!(check_setup(&kept), SetupCheck::Right);
        end_setup(None);
    }

    fn req(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn only_the_console_itself_may_change_things_with_the_cookie() {
        let post = Method::POST;
        let host = ("host", "192.168.1.20:8787");
        let ours = (CONSOLE_HEADER, "1");
        // Reading is fine from anywhere the browser sends the cookie.
        assert!(cookie_allowed(&Method::GET, &req(&[host]), "", false));
        assert!(cookie_allowed(&Method::HEAD, &req(&[host, ("origin", "http://evil.example")]), "", false));
        // A change needs the console's header...
        assert!(!cookie_allowed(&post, &req(&[host]), "", false));
        assert!(!cookie_allowed(&Method::PUT, &req(&[host, ("origin", "http://192.168.1.20:8787")]), "", false));
        assert!(cookie_allowed(&post, &req(&[host, ours]), "", false));
        // ... and, with an Origin, the address it was sent to.
        assert!(cookie_allowed(&post, &req(&[host, ours, ("origin", "http://192.168.1.20:8787")]), "", false));
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "http://192.168.1.20:9000")]), "", false), "another port");
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "http://evil.example")]), "", false));
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "null")]), "", false));
        assert!(cookie_allowed(&Method::DELETE, &req(&[("host", "bageo.local"), ours, ("origin", "http://bageo.local")]), "", false));
        assert!(cookie_allowed(&post, &req(&[("host", "bageo.local:80"), ours, ("origin", "http://BAGEO.local")]), "", false));
        assert!(cookie_allowed(&post, &req(&[("host", "[::1]:8787"), ours, ("origin", "http://[::1]:8787")]), "", false));
        // Behind a proxy: its forwarded host, or the console address.
        let proxied = [("host", "127.0.0.1:8787"), ours, ("origin", "https://calls.example.org")];
        assert!(!cookie_allowed(&post, &req(&proxied), "", false));
        assert!(cookie_allowed(&post, &req(&proxied), "https://calls.example.org/", false));
        assert!(!cookie_allowed(&post, &req(&proxied), "http://calls.example.org/", false), "another scheme");
        let mut fwd = proxied.to_vec();
        fwd.push(("x-forwarded-host", "calls.example.org"));
        assert!(cookie_allowed(&post, &req(&fwd), "", true), "the proxy says it came over TLS");
        assert!(!cookie_allowed(&post, &req(&fwd), "", false), "a host without a port is the plain port 80");
        // A WebSocket names its page: only the console's own.
        let ws = [("upgrade", "websocket"), host];
        assert!(!cookie_allowed(&Method::GET, &req(&ws), "", false));
        let mut ws_ok = ws.to_vec();
        ws_ok.push(("origin", "http://192.168.1.20:8787"));
        assert!(cookie_allowed(&Method::GET, &req(&ws_ok), "", false));
        let mut ws_bad = ws.to_vec();
        ws_bad.push(("origin", "http://192.168.1.20:9000"));
        assert!(!cookie_allowed(&Method::GET, &req(&ws_bad), "", false));
    }

    #[test]
    fn hosts_in_every_form() {
        assert_eq!(split_authority("Example.ORG."), Some(("example.org".into(), None)));
        assert_eq!(split_authority("192.168.1.20:8787"), Some(("192.168.1.20".into(), Some(8787))));
        assert_eq!(split_authority("[2001:db8::1]:80"), Some(("2001:db8::1".into(), Some(80))));
        assert_eq!(split_authority("[::1]"), Some(("::1".into(), None)));
        assert_eq!(split_authority("a:b"), None);
        assert_eq!(split_authority("::1"), None);
        assert_eq!(split_authority(""), None);
        assert_eq!(split_authority("[::1]x"), None);
        // An internationalized name comes as the browser sends it (punycode).
        assert_eq!(origin_parts("http://xn--fiqs8s.example"), Some(("xn--fiqs8s.example".into(), 80)));
        assert_eq!(origin_parts("http://中文.example").map(|o| o.0), Some("xn--fiq228c.example".into()));
    }
}
