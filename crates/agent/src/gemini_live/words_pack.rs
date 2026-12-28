    use std::collections::BTreeMap;

    fn same_slice(new: &[&str], old: &[&str]) {
        assert_eq!(new.len(), old.len());
        for (n, o) in new.iter().zip(old) {
            assert_eq!(n.as_bytes(), o.as_bytes());
        }
    }

    fn export_slice(words: &[&str]) -> serde_json::Value {
        crate::core_pack::export::entry(&words)
    }

    fn keep(
        lists: &BTreeMap<String, serde_json::Value>,
        alone: &mut BTreeMap<String, serde_json::Value>,
        key: &str,
        old: &impl crate::core_pack::export::ToWord,
    ) {
        let entry = crate::core_pack::export::entry(old);
        assert_eq!(lists[key], entry, "{key}");
        alone.insert(key.to_string(), entry);
    }

    /// The pack reads each list as the constant it replaced (kept here), and the
    /// words file is what the exporter writes for those constants.
    #[test]
    fn reads_as_the_old_constants() {
        let file = std::fs::read_to_string(crate::core_pack::export::words_dir().join("gemini_live.json")).unwrap();
        let lists: BTreeMap<String, serde_json::Value> = serde_json::from_str(&file).unwrap();
        let mut alone = BTreeMap::new();
        macro_rules! slices {
            ($($name:ident => $old:ident),+ $(,)?) => {$(
                same_slice(*super::$name, super::$old);
                keep(&lists, &mut alone, stringify!($name), &super::$old);
            )+};
        }
        macro_rules! texts {
            ($($name:ident => $old:ident),+ $(,)?) => {$(
                assert_eq!((*super::$name).as_bytes(), super::$old.as_bytes());
                keep(&lists, &mut alone, stringify!($name), &super::$old);
            )+};
        }
        slices!(
            ACK_WORDS => OLD_ACK_WORDS,
            CALLBACK_NOT_SPEECH => OLD_CALLBACK_NOT_SPEECH,
            CALLER_OPENERS => OLD_CALLER_OPENERS,
            HAS_RELAY_MATTER_MARKS => OLD_HAS_RELAY_MATTER_MARKS,
            HK_NEW_SIM_MARKS => OLD_HK_NEW_SIM_MARKS,
            KR_PROMPTS => OLD_KR_PROMPTS,
            LOOKS_LIKE_BACKCHANNEL_MARKS => OLD_LOOKS_LIKE_BACKCHANNEL_MARKS,
            LOOKS_LIKE_GOODBYE_MARKS => OLD_LOOKS_LIKE_GOODBYE_MARKS,
            LOOKS_LIKE_NOTED_ACK_MARKS => OLD_LOOKS_LIKE_NOTED_ACK_MARKS,
            LOOKS_LIKE_OPENING_ASK_MARKS => OLD_LOOKS_LIKE_OPENING_ASK_MARKS,
            LOOKS_LIKE_RELAY_VERB_MARKS => OLD_LOOKS_LIKE_RELAY_VERB_MARKS,
            NARRATION_MARKS => OLD_NARRATION_MARKS,
            NARRATION_OPENERS => OLD_NARRATION_OPENERS,
            PROMPT_ABROAD => OLD_PROMPT_ABROAD,
            PROMPT_BEWARE => OLD_PROMPT_BEWARE,
            PROMPT_WORDS => OLD_PROMPT_WORDS,
            TW_HIDDEN_MARKS => OLD_TW_HIDDEN_MARKS,
            TW_HIDDEN_WORDS => OLD_TW_HIDDEN_WORDS,
            TW_WORDS => OLD_TW_WORDS,
        );
        texts!(
            ACK_CHARS => OLD_ACK_CHARS,
            CALLER_WRAPS_UP_PARTICLES => OLD_CALLER_WRAPS_UP_PARTICLES,
            OWNER_STATUS_CONTENT_END => OLD_OWNER_STATUS_CONTENT_END,
            OWNER_STATUS_CONTENT_PREFIX => OLD_OWNER_STATUS_CONTENT_PREFIX,
        );
        let new = *super::LATIN_LANG_WORDS;
        let old = super::OLD_LATIN_LANG_WORDS;
        assert_eq!(new.len(), old.len());
        for (n, o) in new.iter().zip(old.iter()) {
            assert_eq!(n.0.code(), o.0.code());
            same_slice(n.1, o.1);
        }
        keep(&lists, &mut alone, "LATIN_LANG_WORDS", &super::OLD_LATIN_LANG_WORDS);
        // New lists, not replacements of an old constant: the file must still
        // round-trip, and the pack must read what the file holds.
        for name in ["ADD_CHARGE", "ALL_INCLUDED", "NOT_INCLUDED", "NO_ADD_CHARGE"] {
            let got = match name {
                "ADD_CHARGE" => export_slice(*crate::core_pack::words::gemini_live::ADD_CHARGE),
                "ALL_INCLUDED" => export_slice(*crate::core_pack::words::gemini_live::ALL_INCLUDED),
                "NOT_INCLUDED" => export_slice(*crate::core_pack::words::gemini_live::NOT_INCLUDED),
                "NO_ADD_CHARGE" => export_slice(*crate::core_pack::words::gemini_live::NO_ADD_CHARGE),
                _ => unreachable!(),
            };
            assert_eq!(lists[name], got, "{name}");
            alone.insert(name.to_string(), got);
        }
        assert_eq!(lists.len(), alone.len());
        assert_eq!(crate::core_pack::export::render(&alone), file, "the file is the exporter's output");
    }
