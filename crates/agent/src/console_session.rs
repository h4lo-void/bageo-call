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

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use axum::http::{header, HeaderMap, HeaderValue, Method};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The cookie that carries a sign-in.
pub const COOKIE: &str = "bageo_session";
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

/// The sign-in key a request's cookies carry.
pub fn key_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .filter(|v| !v.is_empty())
}

/// The request carries a sign-in made with `password` that has not ended.
pub fn signed_in(headers: &HeaderMap, password: &str) -> bool {
    match key_of(headers) {
        Some(key) => with_store(|s| s.valid(&key, password, now_secs())),
        None => false,
    }
}

/// The cookie that keeps the sign-in `key` (`Secure` when the page came over TLS).
pub fn set_cookie(key: &str, secure: bool) -> HeaderValue {
    let v = format!(
        "{COOKIE}={key}; Path=/; Max-Age={TTL_SECS}; HttpOnly; SameSite=Strict{}",
        if secure { "; Secure" } else { "" }
    );
    HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static("bageo_session=; Path=/; Max-Age=0"))
}

/// The cookie that ends the sign-in in the browser.
pub fn clear_cookie(secure: bool) -> HeaderValue {
    if secure {
        HeaderValue::from_static("bageo_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict; Secure")
    } else {
        HeaderValue::from_static("bageo_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict")
    }
}

/// Takes the sign-in cookie out of a request; other cookies stay.
pub fn strip(headers: &mut HeaderMap) {
    let kept: Vec<String> = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .filter(|p| !p.is_empty() && p.split_once('=').map_or(*p, |(k, _)| k).trim() != COOKIE)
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
pub fn cookie_allowed(method: &Method, headers: &HeaderMap, public_url: &str) -> bool {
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
    let named = |raw: Option<&str>| {
        raw.and_then(|r| r.split(',').next())
            .and_then(split_authority)
            .is_some_and(|(h, p)| h == o_host && p.unwrap_or(o_port) == o_port)
    };
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    named(text("host"))
        || named(text("x-forwarded-host"))
        || origin_parts(public_url).is_some_and(|(h, p)| h == o_host && p == o_port)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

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
        let c = set_cookie(&"a".repeat(64), false);
        let c = c.to_str().unwrap();
        for part in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=2592000"] {
            assert!(c.contains(part), "{c}");
        }
        assert!(!c.contains("Secure"));
        assert!(set_cookie("k", true).to_str().unwrap().ends_with("; Secure"));
        assert!(clear_cookie(false).to_str().unwrap().contains("Max-Age=0"));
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
        assert!(cookie_allowed(&Method::GET, &req(&[host]), ""));
        assert!(cookie_allowed(&Method::HEAD, &req(&[host, ("origin", "http://evil.example")]), ""));
        // A change needs the console's header...
        assert!(!cookie_allowed(&post, &req(&[host]), ""));
        assert!(!cookie_allowed(&Method::PUT, &req(&[host, ("origin", "http://192.168.1.20:8787")]), ""));
        assert!(cookie_allowed(&post, &req(&[host, ours]), ""));
        // ... and, with an Origin, the address it was sent to.
        assert!(cookie_allowed(&post, &req(&[host, ours, ("origin", "http://192.168.1.20:8787")]), ""));
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "http://192.168.1.20:9000")]), ""), "another port");
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "http://evil.example")]), ""));
        assert!(!cookie_allowed(&post, &req(&[host, ours, ("origin", "null")]), ""));
        assert!(cookie_allowed(&Method::DELETE, &req(&[("host", "bageo.local"), ours, ("origin", "http://bageo.local")]), ""));
        assert!(cookie_allowed(&post, &req(&[("host", "bageo.local:80"), ours, ("origin", "http://BAGEO.local")]), ""));
        assert!(cookie_allowed(&post, &req(&[("host", "[::1]:8787"), ours, ("origin", "http://[::1]:8787")]), ""));
        // Behind a proxy: its forwarded host, or the console address.
        let proxied = [("host", "127.0.0.1:8787"), ours, ("origin", "https://calls.example.org")];
        assert!(!cookie_allowed(&post, &req(&proxied), ""));
        assert!(cookie_allowed(&post, &req(&proxied), "https://calls.example.org/"));
        assert!(!cookie_allowed(&post, &req(&proxied), "http://calls.example.org/"), "another scheme");
        let mut fwd = proxied.to_vec();
        fwd.push(("x-forwarded-host", "calls.example.org"));
        assert!(cookie_allowed(&post, &req(&fwd), ""));
        // A WebSocket names its page: only the console's own.
        let ws = [("upgrade", "websocket"), host];
        assert!(!cookie_allowed(&Method::GET, &req(&ws), ""));
        let mut ws_ok = ws.to_vec();
        ws_ok.push(("origin", "http://192.168.1.20:8787"));
        assert!(cookie_allowed(&Method::GET, &req(&ws_ok), ""));
        let mut ws_bad = ws.to_vec();
        ws_bad.push(("origin", "http://192.168.1.20:9000"));
        assert!(!cookie_allowed(&Method::GET, &req(&ws_bad), ""));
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
