// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The words of a call going on now, for the owner's page while the AI talks
//! (`GET /api/call/{id}/live`): each phone's running transcript, the one the
//! record is made from when the call ends. Kept in memory only; a phone's entry
//! is replaced when its next call starts, and read only for a call still live
//! that began before the entry was made (never the last call's words).
//!
//! Where the AI's voice was cut off, the words it did not get to say are kept
//! here too, apart from the transcript ([`note_unheard`]), for the record.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, Utc};

struct Entry {
    words: Arc<Mutex<String>>,
    since: DateTime<Utc>,
    /// The words not heard, one per cut-off reply, in order.
    unheard: Vec<String>,
}

fn entries() -> &'static Mutex<HashMap<String, Entry>> {
    static ENTRIES: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    ENTRIES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The transcript a phone's call now writes into.
pub fn started(serial: &str, words: &Arc<Mutex<String>>) {
    if let Ok(mut m) = entries().lock() {
        m.insert(serial.to_string(), Entry { words: words.clone(), since: Utc::now(), unheard: Vec::new() });
    }
}

/// The AI's words that did not play where its voice was cut off, on the call
/// that writes into `words` ([`crate::heard::Cut::unheard`]).
pub fn note_unheard(serial: &str, words: &Arc<Mutex<String>>, unheard: String) {
    if let Ok(mut m) = entries().lock() {
        if let Some(e) = m.get_mut(serial).filter(|e| Arc::ptr_eq(&e.words, words)) {
            e.unheard.push(unheard);
        }
    }
}

/// What [`note_unheard`] kept for the call that writes into `words`, once.
pub fn take_unheard(serial: &str, words: &Arc<Mutex<String>>) -> Vec<String> {
    let Ok(mut m) = entries().lock() else {
        return Vec::new();
    };
    match m.get_mut(serial).filter(|e| Arc::ptr_eq(&e.words, words)) {
        Some(e) => std::mem::take(&mut e.unheard),
        None => Vec::new(),
    }
}

/// What has been said so far on the call that started at `call_started`
/// (RFC 3339) on `serial`, one line per speaker run as the record has it;
/// None when that phone's transcript belongs to an earlier call.
pub fn words(serial: &str, call_started: &str) -> Option<String> {
    let started = DateTime::parse_from_rfc3339(call_started).ok()?.with_timezone(&Utc);
    let words = {
        let m = entries().lock().ok()?;
        let e = m.get(serial)?;
        if e.since < started {
            return None;
        }
        e.words.clone()
    };
    Some(read(&words))
}

/// `words` as a call's record has them: one line per speaker run.
pub fn read(words: &Arc<Mutex<String>>) -> String {
    let raw = words.lock().unwrap_or_else(|e| e.into_inner()).clone();
    crate::locale::fix_names(&crate::gemini_live::merge_dialogue_fragments(raw.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_call_after_the_transcript_started_reads_it() {
        let serial = format!("live-text-{}", uuid::Uuid::new_v4().simple());
        let before = (Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
        assert!(words(&serial, &before).is_none());
        let buf = Arc::new(Mutex::new(String::new()));
        started(&serial, &buf);
        buf.lock().unwrap().push_str("對方：Hello,\n對方： is anyone there?\n接聽：Yes, this is the assistant.");
        let got = words(&serial, &before).unwrap();
        assert!(got.contains("對方：Hello") && got.contains("接聽：Yes"), "{got}");
        assert_eq!(got.lines().count(), 2, "{got}");
        // A call that began after the transcript did: the words are not its own.
        let later = (Utc::now() + chrono::Duration::seconds(5)).to_rfc3339();
        assert!(words(&serial, &later).is_none());
    }

    /// The words not heard belong to the call writing into that transcript, and
    /// are handed over once; a new call starts with none.
    #[test]
    fn words_not_heard_go_with_their_call() {
        let serial = format!("live-text-{}", uuid::Uuid::new_v4().simple());
        let buf = Arc::new(Mutex::new(String::new()));
        let other = Arc::new(Mutex::new(String::new()));
        note_unheard(&serial, &buf, "nothing started yet".into());
        started(&serial, &buf);
        note_unheard(&serial, &buf, " will be delivered tomorrow.".into());
        note_unheard(&serial, &other, "another transcript".into());
        note_unheard(&serial, &buf, "、明日の午前中にお届けします。".into());
        assert!(take_unheard(&serial, &other).is_empty());
        assert_eq!(take_unheard(&serial, &buf), vec![" will be delivered tomorrow.", "、明日の午前中にお届けします。"]);
        assert!(take_unheard(&serial, &buf).is_empty(), "once");
        note_unheard(&serial, &buf, " encore".into());
        started(&serial, &buf);
        assert!(take_unheard(&serial, &buf).is_empty(), "a new call");
    }
}

