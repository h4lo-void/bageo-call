// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Whether each phone forwards its texts right away (also before the first unlock after a
//! restart), only after the unlock, or not at all, as the SMS forwarder last reported it
//! (`POST /calls/api/sms/hook-status`). Kept in memory only: the forwarder sends it again
//! every few minutes, so a restart of Bageo fills it again.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// A phone not reported for this long: the forwarder is not running (it reports every 5 minutes).
pub const STALE_MS: u64 = 15 * 60 * 1000;
/// At most this many phones are kept (the oldest report goes).
pub const MAX_PHONES: usize = 32;

const STATES: [&str; 3] = ["live", "unlocked", "off"];
/// Reasons the console has a sentence for; any other is kept as "unknown".
const REASONS: [&str; 11] = [
    "ok",
    "no_locked_hook",
    "block_unknown",
    "no_hook",
    "no_hook_point",
    "hook_failed",
    "queue",
    "no_root",
    "inbox",
    "receive_off",
    "stale",
];

#[derive(Clone, Debug, PartialEq)]
pub struct HookReport {
    pub serial: String,
    pub device: String,
    pub state: &'static str,
    pub reason: String,
    pub android: String,
    pub sdk: i64,
    pub rom: String,
    pub chip: String,
    pub unlocked_hooks: Vec<String>,
    pub locked_hooks: Vec<String>,
    pub locked_kind: String,
    pub block: String,
    pub at_ms: u64,
}

/// One printable line of at most `max` characters: what a phone or script sent is shown as is,
/// so line breaks, control and direction characters are taken out.
fn clean(v: Option<&Value>, max: usize) -> String {
    let s = v.and_then(Value::as_str).unwrap_or("");
    s.chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn word(v: Option<&Value>) -> String {
    let s = v.and_then(Value::as_str).unwrap_or("");
    if !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        s.to_string()
    } else {
        String::new()
    }
}

fn labels(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().take(8).map(|x| clean(Some(x), 80)).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

impl HookReport {
    /// The forwarder's report; Err with what is wrong.
    pub fn parse(body: &Value, now_ms: u64) -> Result<Self, &'static str> {
        let serial = clean(body.get("serial"), 64);
        if serial.is_empty() {
            return Err("serial is missing");
        }
        let state = body.get("state").and_then(Value::as_str).and_then(|s| STATES.iter().find(|x| **x == s)).copied().ok_or("state is not live, unlocked or off")?;
        let reason = word(body.get("reason"));
        let reason = if REASONS.contains(&reason.as_str()) { reason } else { "unknown".to_string() };
        Ok(Self {
            serial,
            device: clean(body.get("device"), 64),
            state,
            reason,
            android: clean(body.get("android"), 16),
            sdk: body.get("sdk").and_then(Value::as_i64).filter(|n| (0..1000).contains(n)).unwrap_or(0),
            rom: clean(body.get("rom"), 40),
            chip: clean(body.get("chip"), 40),
            unlocked_hooks: labels(body.get("unlocked_hooks")),
            locked_hooks: labels(body.get("locked_hooks")),
            locked_kind: word(body.get("locked_kind")),
            block: word(body.get("block")),
            at_ms: now_ms,
        })
    }

    /// For the console: what the owner reads (`state`, `reason`) and the details behind it.
    /// `receive_on` false: the owner turned receiving texts off, so none go out from any phone.
    pub fn json(&self, now_ms: u64, receive_on: bool) -> Value {
        let (state, reason) = if !receive_on {
            ("off", "receive_off")
        } else if now_ms.saturating_sub(self.at_ms) > STALE_MS {
            ("off", "stale")
        } else {
            (self.state, self.reason.as_str())
        };
        json!({
            "serial": self.serial,
            "device": self.device,
            "state": state,
            "reason": reason,
            "android": self.android,
            "sdk": self.sdk,
            "rom": self.rom,
            "chip": self.chip,
            "unlocked_hooks": self.unlocked_hooks,
            "locked_hooks": self.locked_hooks,
            "locked_kind": self.locked_kind,
            "block": self.block,
            "at_ms": self.at_ms,
        })
    }
}

/// The last report of each phone.
#[derive(Debug, Default)]
pub struct HookBook {
    phones: BTreeMap<String, HookReport>,
}

impl HookBook {
    pub const fn new() -> Self {
        Self { phones: BTreeMap::new() }
    }

    pub fn put(&mut self, r: HookReport) {
        self.phones.insert(r.serial.clone(), r);
        while self.phones.len() > MAX_PHONES {
            let oldest = self.phones.values().min_by_key(|r| r.at_ms).map(|r| r.serial.clone());
            match oldest {
                Some(s) => {
                    self.phones.remove(&s);
                }
                None => break,
            }
        }
    }

    pub fn list_json(&self, now_ms: u64, receive_on: bool) -> Vec<Value> {
        self.phones.values().map(|r| r.json(now_ms, receive_on)).collect()
    }
}

static BOOK: Mutex<HookBook> = Mutex::new(HookBook::new());

pub fn record(r: HookReport) {
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).put(r);
}

pub fn list_json(now_ms: u64, receive_on: bool) -> Vec<Value> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).list_json(now_ms, receive_on)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(serial: &str, state: &str, reason: &str) -> Value {
        json!({
            "serial": serial, "device": "Test Phone", "state": state, "reason": reason,
            "android": "16", "sdk": 36, "rom": "android", "chip": "Test",
            "unlocked_hooks": ["InboundSmsHandler.dispatchIntent(7)"],
            "locked_hooks": ["InboundSmsHandler.filterSms(6)", "InboundSmsHandler.filterSms(7)"],
            "locked_kind": "filter", "block": "args",
        })
    }

    #[test]
    fn sms_hook_report_is_read_and_shown() {
        let r = HookReport::parse(&report("TESTSERIAL0001", "live", "ok"), 1000).unwrap();
        assert_eq!((r.state, r.reason.as_str(), r.sdk), ("live", "ok", 36));
        assert_eq!(r.locked_hooks.len(), 2);
        let v = r.json(2000, true);
        assert_eq!((v["state"].as_str(), v["reason"].as_str()), (Some("live"), Some("ok")));
        assert_eq!(v["device"], "Test Phone");
    }

    #[test]
    fn sms_hook_report_rejects_what_it_cannot_show() {
        assert!(HookReport::parse(&report("", "live", "ok"), 1).is_err());
        assert!(HookReport::parse(&report("S1", "maybe", "ok"), 1).is_err());
        assert!(HookReport::parse(&json!({"serial": "S1"}), 1).is_err());
        // An unknown reason is kept as unknown, never shown as sent.
        for odd in ["new_reason", "Text with spaces", "<b>x</b>", "", "ok;rm"] {
            assert_eq!(HookReport::parse(&report("S1", "unlocked", odd), 1).unwrap().reason, "unknown", "{odd:?}");
        }
    }

    #[test]
    fn sms_hook_report_texts_are_one_clean_line_in_any_script() {
        let mut body = report("S1", "live", "ok");
        body["device"] = json!("Téléphone\n de\u{202e} test 電話 هاتف Телефон ★");
        body["rom"] = json!("x".repeat(100));
        body["unlocked_hooks"] = json!(vec!["a"; 20]);
        let r = HookReport::parse(&body, 1).unwrap();
        assert_eq!(r.device, "Téléphone de test 電話 هاتف Телефон ★");
        assert_eq!(r.rom.chars().count(), 40);
        assert_eq!(r.unlocked_hooks.len(), 8);
        let long = json!({"serial": "S1", "state": "off", "device": "電".repeat(100)});
        assert_eq!(HookReport::parse(&long, 1).unwrap().device.chars().count(), 64);
    }

    #[test]
    fn sms_hook_old_report_or_receiving_off_says_off() {
        let r = HookReport::parse(&report("S1", "live", "ok"), 1000).unwrap();
        let stale = r.json(1000 + STALE_MS + 1, true);
        assert_eq!((stale["state"].as_str(), stale["reason"].as_str()), (Some("off"), Some("stale")));
        assert_eq!(r.json(1000 + STALE_MS, true)["state"], "live");
        let off = r.json(1000, false);
        assert_eq!((off["state"].as_str(), off["reason"].as_str()), (Some("off"), Some("receive_off")));
    }

    #[test]
    fn sms_hook_book_keeps_the_last_report_of_each_phone() {
        let mut book = HookBook::new();
        book.put(HookReport::parse(&report("S1", "live", "ok"), 1).unwrap());
        book.put(HookReport::parse(&report("S1", "unlocked", "no_locked_hook"), 2).unwrap());
        book.put(HookReport::parse(&report("S2", "off", "inbox"), 3).unwrap());
        let list = book.list_json(4, true);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0]["serial"].as_str(), list[0]["state"].as_str()), (Some("S1"), Some("unlocked")));
        for i in 0..(MAX_PHONES as u64 + 5) {
            book.put(HookReport::parse(&report(&format!("P{i:03}"), "live", "ok"), 10 + i).unwrap());
        }
        let list = book.list_json(100, true);
        assert_eq!(list.len(), MAX_PHONES);
        assert!(list.iter().all(|v| v["serial"] != "S2"), "the oldest went first");
    }
}
