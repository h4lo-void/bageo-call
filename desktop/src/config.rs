// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Settings file and password storage.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const KEYCHAIN_SERVICE: &str = "bageo-status";
const KEYCHAIN_USER: &str = "console";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Empty means "find Bageo automatically".
    pub address: String,
    pub autostart: bool,
    /// Show a desktop notification when a call comes in.
    pub notify_calls: bool,
    /// Show a desktop notification when a text message arrives.
    pub notify_sms: bool,
    /// Show a desktop notification when the summary of a finished call is ready.
    /// On by default, also for settings files written before this existed.
    pub notify_summary: bool,
    /// The console was opened once after Bageo first answered on this computer.
    pub opened_console: bool,
    /// Where the Bageo program was last found. macOS can run a downloaded app
    /// from a temporary copy, away from the folder Bageo is in.
    pub agent_path: String,
    /// The owner typed `address` under Settings (or saved Settings with it
    /// shown). Only then does the password go there: an address found on the
    /// network and accepted with "Connect" gets nothing until then. True for
    /// settings files written before this existed.
    pub address_typed: bool,
    /// A Bageo from before sign-ins at this address may get the password with
    /// every request: the owner said so ("Send it").
    pub legacy_ok: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            address: String::new(),
            autostart: false,
            notify_calls: false,
            notify_sms: false,
            notify_summary: true,
            opened_console: false,
            agent_path: String::new(),
            address_typed: true,
            legacy_ok: String::new(),
        }
    }
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("config.json"))
}

/// Returns the saved settings and whether the file already existed.
pub fn load(app: &AppHandle) -> (Config, bool) {
    let Some(p) = path(app) else {
        return (Config::default(), true);
    };
    match fs::read_to_string(&p) {
        Ok(text) => (from_file(&text), true),
        Err(_) => (Config::default(), p.exists()),
    }
}

/// The settings in `text`. A file from before `address_typed` existed may hold
/// a name found on the network and accepted with "Connect" (`bageo.local`):
/// such an address gets the password only once the owner saves it under
/// Settings; one on this computer or written as an IP address keeps it.
fn from_file(text: &str) -> Config {
    let mut cfg: Config = serde_json::from_str(text).unwrap_or_default();
    let had_mark = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .is_some_and(|v| v.get("address_typed").is_some());
    if !had_mark && !cfg.address.trim().is_empty() && !host_is_ip_or_loopback(&cfg.address) {
        cfg.address_typed = false;
    }
    cfg
}

fn host_is_ip_or_loopback(address: &str) -> bool {
    let rest = address.trim().split("://").nth(1).unwrap_or(address.trim());
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(v6) = host_port.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        host_port.rsplit_once(':').map_or(host_port, |(h, _)| h)
    };
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok()
}

pub fn save(app: &AppHandle, cfg: &Config) -> Result<(), String> {
    let p = path(app).ok_or_else(|| "config".to_string())?;
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|_| "config".to_string())?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|_| "config".to_string())?;
    fs::write(&p, text).map_err(|_| "config".to_string())
}

fn entry() -> Option<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER).ok()
}

#[derive(Serialize, Deserialize)]
struct I18nCache {
    code: String,
    strings: HashMap<String, String>,
}

fn cache_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("i18n-cache.json"))
}

fn parse_i18n_cache(raw: &str) -> Option<(String, HashMap<String, String>)> {
    let c: I18nCache = serde_json::from_str(raw).ok()?;
    if c.code.is_empty() || c.strings.is_empty() {
        return None;
    }
    Some((c.code, c.strings))
}

fn encode_i18n_cache(code: &str, strings: &HashMap<String, String>) -> Option<String> {
    serde_json::to_string(&I18nCache { code: code.to_string(), strings: strings.clone() }).ok()
}

pub fn load_i18n_cache(app: &AppHandle) -> Option<(String, HashMap<String, String>)> {
    let p = cache_path(app)?;
    let raw = fs::read_to_string(p).ok()?;
    parse_i18n_cache(&raw)
}

pub fn save_i18n_cache(app: &AppHandle, code: &str, strings: &HashMap<String, String>) {
    let Some(p) = cache_path(app) else { return };
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Some(raw) = encode_i18n_cache(code, strings) {
        let _ = fs::write(p, raw);
    }
}

pub fn read_password() -> Option<String> {
    entry()?.get_password().ok().filter(|p| !p.is_empty())
}

pub fn store_password(password: &str) -> Result<(), String> {
    entry()
        .ok_or_else(|| "keychain".to_string())?
        .set_password(password)
        .map_err(|_| "keychain".to_string())
}

pub fn delete_password() -> Result<(), String> {
    match entry().map(|e| e.delete_credential()) {
        None | Some(Ok(())) | Some(Err(keyring::Error::NoEntry)) => Ok(()),
        Some(Err(_)) => Err("keychain".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_file_keeps_the_password_only_for_this_computer_or_an_ip() {
        for (address, typed) in [
            ("http://bageo.local:8787/", false),
            ("http://büro-bageo.local/", false),
            ("http://127.0.0.1:8787/", true),
            ("http://localhost:8787", true),
            ("http://192.168.1.20:8787/", true),
            ("http://[::1]:8787/", true),
            ("", true),
        ] {
            let old = serde_json::json!({ "address": address }).to_string();
            assert_eq!(from_file(&old).address_typed, typed, "{address}");
        }
        // A file that has the mark keeps what it says.
        let new = serde_json::json!({ "address": "http://bageo.local/", "address_typed": true }).to_string();
        assert!(from_file(&new).address_typed);
    }

    #[test]
    fn config_reads_partial_and_empty_json() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Config::default());
        let c: Config = serde_json::from_str(r#"{"address":"http://192.168.1.20:8787/"}"#).unwrap();
        assert_eq!(c.address, "http://192.168.1.20:8787/");
        assert!(!c.autostart);
        assert!(!c.notify_calls && !c.notify_sms);
    }

    #[test]
    fn old_config_file_without_notify_fields_still_loads() {
        let c: Config = serde_json::from_str(r#"{"address": "", "autostart": true}"#).unwrap();
        assert!(c.autostart);
        assert!(!c.notify_calls);
        assert!(!c.notify_sms);
        let c: Config = serde_json::from_str(r#"{"notify_calls": true, "notify_sms": true}"#).unwrap();
        assert!(c.notify_calls && c.notify_sms);
    }

    #[test]
    fn old_config_file_without_opened_console_still_loads() {
        let old = r#"{"address": "", "autostart": false, "notify_calls": true, "notify_sms": false}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(c.notify_calls);
        assert!(!c.opened_console);
        let c: Config = serde_json::from_str(r#"{"opened_console": true}"#).unwrap();
        assert!(c.opened_console);
        assert!(serde_json::to_string(&c).unwrap().contains("\"opened_console\":true"));
    }

    #[test]
    fn call_summary_notice_is_on_unless_the_file_says_otherwise() {
        assert!(Config::default().notify_summary);
        let c: Config = serde_json::from_str("{}").unwrap();
        assert!(c.notify_summary);
        let old = r#"{"address": "", "autostart": true, "notify_calls": true, "notify_sms": false}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(c.notify_summary && c.notify_calls && !c.notify_sms);
        let c: Config = serde_json::from_str(r#"{"notify_summary": false}"#).unwrap();
        assert!(!c.notify_summary);
    }

    #[test]
    fn i18n_cache_roundtrip_and_rejects_empty() {
        let mut strings = HashMap::new();
        strings.insert("quit".to_string(), "Esci".to_string());
        let raw = encode_i18n_cache("it", &strings).unwrap();
        let (code, got) = parse_i18n_cache(&raw).unwrap();
        assert_eq!(code, "it");
        assert_eq!(got.get("quit").map(String::as_str), Some("Esci"));
        assert!(parse_i18n_cache(r#"{"code":"","strings":{"a":"b"}}"#).is_none());
        assert!(parse_i18n_cache(r#"{"code":"it","strings":{}}"#).is_none());
    }
}
