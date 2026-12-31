// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A switch for tests only. What the model that reads a call was sent and what it answered
//! is kept in a file, and the ruling is made again from such a file with no model: how a
//! change to the ruling reads calls that were made before it can then be seen call by call.
//!
//! The files hold the whole call and the errand. Nothing is kept unless the environment
//! names a folder for it ([`KEEP_DIR`]) and that folder is there; it is for simulated calls
//! on a test machine and is never to be set where real calls are made.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::{locale, outcome_label, owner_answers_but, place_of, said_offset, their_record_noted, universal, words, Errand};
use crate::locale::Lang;

/// The folder the reads are kept in. Not set, or no folder: nothing is kept.
pub(super) const KEEP_DIR: &str = "BAGEO_TEST_RESULT_READS_DIR";

/// One answer of the model that read a call, with all the ruling is made from.
pub(super) struct Read<'a> {
    pub e: &'a Errand,
    pub home: &'a str,
    pub now: chrono::DateTime<chrono::FixedOffset>,
    pub lang: Lang,
    pub dialogue: &'a str,
    pub yes_unheard: bool,
    pub late: bool,
    pub system: &'a str,
    pub user: &'a str,
    pub reply: &'a str,
    pub model: &'a str,
}

impl Read<'_> {
    fn pack(&self) -> Value {
        json!({
            "errand": self.e, "home": self.home, "now": self.now.to_rfc3339(), "lang": self.lang.code(), "dialogue": self.dialogue,
            "yes_unheard": self.yes_unheard, "late": self.late, "system": self.system, "user": self.user, "reply": self.reply, "model": self.model,
        })
    }

    /// Kept in the folder of [`KEEP_DIR`], where there is one.
    pub(super) fn keep(&self) {
        let Some(dir) = std::env::var_os(KEEP_DIR).map(PathBuf::from).filter(|d| d.is_dir()) else { return };
        let id: String = self.e.id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(60).collect();
        let file = dir.join(format!("{id}-{}.json", chrono::Utc::now().format("%Y%m%dT%H%M%S%3f")));
        match serde_json::to_vec_pretty(&self.pack()).map_err(|e| e.to_string()).and_then(|bytes| std::fs::write(&file, bytes).map_err(|e| e.to_string())) {
            Ok(()) => tracing::warn!(errand = self.e.id.as_str(), "errand result: the test switch is on, the read of this call was kept in a file"),
            Err(err) => tracing::warn!(errand = self.e.id.as_str(), "errand result: the read of this call could not be kept: {err}"),
        }
    }
}

/// The ruling made again from a kept read (`pack`), with no model: what the answer in it
/// comes to as the program rules now, with what the other side holds of the owner's number
/// and name. What is done with the store after a call (a price they left with, an answer
/// that came late, a recording) is not made again.
pub(super) fn again(pack: &Value) -> Result<Value, String> {
    let e: Errand = serde_json::from_value(pack.get("errand").cloned().unwrap_or_default()).map_err(|e| format!("errand: {e}"))?;
    let b = e.brief.as_ref().ok_or("the errand has no brief")?;
    let text = |key: &str| pack.get(key).and_then(Value::as_str).unwrap_or_default();
    let now = chrono::DateTime::parse_from_rfc3339(text("now")).map_err(|e| format!("now: {e}"))?;
    let lang = Lang::parse_any(text("lang")).unwrap_or(Lang::En);
    let (home, dialogue) = (text("home"), text("dialogue"));
    let w = words(lang);
    let place = place_of(&e, home, now);
    // As the result is asked for: a yes to an offer that another one took the place of agrees to nothing.
    let answers = owner_answers_but(&e, |q| b.commit_guard.of_another_offer(&q.id));
    let owner_answered: Vec<String> = answers.iter().filter_map(|(q, a)| a.as_ref().map(|a| format!("{q}\n{a}"))).collect();
    let owner_said: Vec<String> = answers.into_iter().filter_map(|(_, a)| a).chain(e.owner_instructions.iter().cloned()).collect();
    let label = |o: &str| match o {
        universal::NOT_CONFIRMED => format!("{}{}", w.not_confirmed, locale::notify_kv_sep()),
        o => outcome_label(&w, o).to_string(),
    };
    let zone = |tz: &str, t: i64| said_offset(tz, &e.number, home, t);
    let yes_unheard = pack.get("yes_unheard").and_then(Value::as_bool).unwrap_or(false);
    let ctx = universal::VerifyCtx { brief: b, owner_said: &owner_said, owner_answered: &owner_answered, dialogue, owner_lang: lang.code(), label: &label, zone: &zone, event_title: e.who(), yes_unheard, place };
    let read = universal::parse_and_verify_outcome(text("reply"), &ctx).map_err(|problem| format!("the answer does not read: {problem:?}"))?;
    let mut r = read.outcome;
    their_record_noted(&mut r, &e, b, &place_of(&e, &e.sim_country, now), dialogue, read.effects.they_hold, lang);
    Ok(json!({
        "id": e.id, "outcome": r.outcome, "reason_code": r.reason_code, "summary": r.summary, "details": r.details, "event": r.event.as_ref().map(|s| s.start.clone()),
        "unanswered": r.unanswered_by_owner, "original_text": r.original_text, "as_asked": read.effects.as_asked, "they_hold": read.effects.they_hold,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(reply: Value) -> Value {
        let task = "Book me a family doctor for tomorrow at 3 pm.";
        let mut e = Errand { id: "kept-1".into(), number: "+886212345678".into(), task: task.into(), sim_country: "tw".into(), ..Default::default() };
        let terms = json!({"limits": [{"kind": "time", "source": "tomorrow at 3 pm", "local": "15:00", "window_end": "", "tz": ""}], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "",
            "visit": {"kind": "book", "when": "tomorrow at 3 pm", "needs": []}});
        let terms = universal::parse_terms(&terms.to_string(), task, "tw").expect("it reads");
        let mut b = universal::prepare(None, task, task, "Lin", "0912345678", "Lin");
        universal::apply_terms(&mut b, &terms, false, false);
        b.visit = terms.visit;
        b.asks_first = true;
        e.brief = Some(b);
        let dialogue = "接聽：Book me a family doctor for tomorrow at 3 pm.\n對方：What is the phone number?\n接聽：0912345678.\n對方：You are booked with a family doctor for tomorrow at 3 pm. Bye!";
        let now = chrono::DateTime::parse_from_rfc3339("2027-01-11T09:00:00+08:00").unwrap();
        Read { e: &e, home: "tw", now, lang: Lang::En, dialogue, yes_unheard: false, late: false, system: "s", user: "u", reply: &reply.to_string(), model: "m" }.pack()
    }

    /// What was kept of a read is enough to rule on it again, and a read that says another
    /// thing comes to another ruling: nothing of the first one is carried along.
    #[test]
    fn rejudge_rules_again_from_what_was_kept() {
        let quote = "You are booked with a family doctor for tomorrow at 3 pm";
        let done = json!({"outcome": "done", "reason_code": "", "summary": "Booked.", "details": "", "confirmed": {"line": 4, "quote": quote}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []},
            "event": {"line": 4, "quote": quote, "start": "2027-01-12T15:00", "tz": "Asia/Taipei", "title": "Doctor"}});
        let r = again(&kept(done)).unwrap();
        assert_eq!((r["outcome"].as_str(), r["event"].as_str()), (Some("done"), Some("2027-01-12T15:00:00+08:00")), "{r}");
        assert!(r["details"].as_str().is_some_and(|d| d.contains("did not read the phone number back")), "{r}");
        // The model has it refused, and their own words say that it is booked: the owner's to look at.
        let none = json!({"outcome": "not_done", "reason_code": "callee_refused", "summary": "They would not.", "details": "", "confirmed": null, "accepted": false, "event": null});
        let r = again(&kept(none)).unwrap();
        assert_eq!((r["outcome"].as_str(), r["event"].as_str(), r["they_hold"].as_bool()), (Some("need_owner"), None, Some(true)), "{r}");
        assert!(again(&json!({"errand": {}})).is_err());
        assert!(again(&kept(json!("no result in it"))).is_err());
    }

    /// The reads kept in the folder of [`KEEP_DIR`], each ruled on again and written beside
    /// it in `rejudged`. With no folder named this does nothing: it is run by hand.
    #[test]
    fn rejudge_kept_reads() {
        let Some(dir) = std::env::var_os(KEEP_DIR).map(PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("{KEEP_DIR} names no folder: nothing to rule on again");
            return;
        };
        let out = dir.join("rejudged");
        std::fs::create_dir_all(&out).unwrap();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().filter_map(|f| f.ok().map(|f| f.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
            let ruled = std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())).and_then(|pack| again(&pack));
            let v = ruled.unwrap_or_else(|err| json!({"error": err}));
            println!("{name}\t{}\t{}\t{}", v["outcome"].as_str().unwrap_or("-"), v["event"].as_str().unwrap_or("-"), v["summary"].as_str().or(v["error"].as_str()).unwrap_or_default().replace('\n', " / "));
            std::fs::write(out.join(&name), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        }
    }
}
