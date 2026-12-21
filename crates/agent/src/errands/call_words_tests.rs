// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand whose call speaks a language the checklist has no words for
//! (plan §8.6, §14.0: the owner's language at home, the other country's
//! abroad) goes on the old path, as with the setting off; one in a language
//! with its words still gets its checklist. Every value here is made up.

use super::*;

struct Rig {
    root: PathBuf,
    store: Arc<ErrandStore>,
    rt: RuntimeSettings,
    eff: Settings,
    http: Client,
    tasks: Arc<TaskStore>,
    calls: Arc<CallStore>,
    control: ControlRegistry,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-errand-words-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut eff = Settings::from_env();
        eff.call_notify = false;
        eff.summary_api_key.clear();
        eff.openrouter_api_key.clear();
        eff.summary_api_base.clear();
        eff.gemini_api_key = "".into();
        eff.trtc_llm_config = "".into();
        eff.public_url = "http://bageo.example/".into();
        let mut rt = RuntimeSettings::from_base(&eff);
        rt.owner_name = "Synth Wang".into();
        rt.language = "zh-TW".into();
        rt.country_code = "886".into();
        rt.errand_identity = "assistant".into();
        rt.errand_checklist = "restaurant.book".into();
        rt.sim_languages.clear();
        Rig {
            store: ErrandStore::open(root.join("errands.json"), SimBook::in_memory()),
            tasks: TaskStore::new(root.join("tasks")),
            calls: CallStore::new(root.join("calls"), false, false),
            root,
            rt,
            eff,
            http: Client::new(),
            control: ControlRegistry::default(),
        }
    }

    /// One phone, a SIM of each country on its own slot.
    fn env(&self, sims: &[(i64, &str)]) -> Env<'_> {
        Env {
            store: &self.store,
            rt: &self.rt,
            settings: &self.eff,
            http: &self.http,
            tasks: &self.tasks,
            control: &self.control,
            calls: &self.calls,
            phones: vec![PhoneView { serial: "pixel-words".into(), normal: false, busy: false, sims: sims.iter().map(|(s, c)| (*s, c.to_string())).collect() }],
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// F2 (P1): the restaurant booking the owner named, dialled from a SIM of the
/// country called. Turkish has no words in `errand_cues.json`: no checklist,
/// the old path; nor Arabic (Egypt) yet (plan §14.0, 2026-12-21: too few yes
/// words). Italian and the owner's Chinese at home have theirs.
#[tokio::test]
async fn checklist_call_words_a_language_without_them_goes_the_old_way() {
    let rig = Rig::new();
    let sims = [(1, "tr"), (2, "eg"), (3, "tw"), (4, "it")];
    let cases = [("+902123456789", 1, "tr", false), ("+20223456789", 2, "ar", false), ("0223456789", 3, "zh-TW", true), ("+390612345678", 4, "it", false)];
    for (i, (number, sub, speaks, kept)) in cases.into_iter().enumerate() {
        let (script, _) = script_plan(number, Some(sims[i].1), rig.rt.lang(), "886", &rig.rt.sim_languages, &rig.rt.cantonese_choice());
        assert_eq!((script.lang.code(), script.spoken), (speaks, None), "{number}: the call's language");
        let body = json!({
            "number": number, "task": "Book a table for two tomorrow at 7 pm", "spec": "restaurant.book",
            "serial": "pixel-words", "sub_id": sub,
            "scheduled_at": (chrono::Local::now() + chrono::Duration::minutes(300 + 200 * i as i64)).to_rfc3339(),
        });
        let made = create_with(&rig.env(&sims), &body).await.unwrap_or_else(|e| panic!("{number}: {}", e.code));
        assert_eq!(made.checklist.is_some(), kept, "{number} speaks {speaks}");
    }
}

/// P2-1: the card before dialling (console preflight, chat card) reads the
/// call's language on the line the errand takes, as [create_with] does, not
/// on the owner's country: a hk SIM set to Cantonese calling +852 (the line
/// picked for the number, or named), and a local number on the Turkish SIM
/// named. The controls: the same numbers on lines the checklist reads.
#[tokio::test]
async fn checklist_call_words_the_card_reads_the_line_the_errand_takes() {
    let mut rig = Rig::new();
    let sims = [(1, "hk"), (2, "tr"), (3, "tw")];
    let phones = rig.env(&sims).phones;
    let row = |speak: &str| -> std::collections::BTreeMap<String, crate::settings_store::SimLang> {
        [("hk".to_string(), crate::settings_store::SimLang::from_value(&json!({"lang": "zh-TW", "region": "hk", "speak": speak})))].into_iter().collect()
    };
    let cases = [
        ("yue", "+85221234560", json!({}), false),
        ("yue", "+85221234560", json!({"serial": "pixel-words:1"}), false),
        ("yue", "+85221234560", json!({"serial": "pixel-words", "sub_id": 1}), false),
        ("", "+85221234560", json!({}), true),
        ("", "0212 345 6789", json!({"serial": "pixel-words", "sub_id": 2}), false),
        ("", "0223456789", json!({"serial": "pixel-words", "sub_id": 3}), true),
        ("", "0223456789", json!({}), true),
    ];
    for (i, (speak, number, line, kept)) in cases.into_iter().enumerate() {
        rig.rt.sim_languages = row(speak);
        let before = checklist_reads_line(&rig.rt, &phones, number, &line);
        assert_eq!(before, kept, "card: {number} {line} {speak}");
        assert_eq!(checklist_reads_line(&rig.rt, &[], number, &line), checklist_reads_call(&rig.rt, number, None), "no line fits: the owner's country");
        let mut body = json!({
            "number": number, "task": "Book a table for two tomorrow at 7 pm", "spec": "restaurant.book",
            "serial": "pixel-words",
            "scheduled_at": (chrono::Local::now() + chrono::Duration::minutes(300 + 200 * i as i64)).to_rfc3339(),
        });
        let sub = match (line.get("sub_id"), line.get("serial").and_then(Value::as_str)) {
            (Some(sub), _) => sub.as_i64(),
            (None, Some(s)) => s.split_once(':').and_then(|(_, n)| n.parse().ok()),
            (None, None) => pick_phone(&phones, number, "", &home_region(&rig.rt)).ok().and_then(|p| p.sub_id),
        };
        body["sub_id"] = json!(sub);
        let made = create_with(&rig.env(&sims), &body).await.unwrap_or_else(|e| panic!("{number}: {}", e.code));
        assert_eq!(made.checklist.is_some(), kept, "create: {number} {line} {speak}");
    }
    // Before the fix the card read the owner's country: "reads" for both.
    rig.rt.sim_languages = row("yue");
    assert!(checklist_reads_call(&rig.rt, "+85221234560", None) && checklist_reads_call(&rig.rt, "0212 345 6789", None));
}
