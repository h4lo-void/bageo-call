    use super::call_lang_plan;
    use crate::locale::Lang;
    use std::collections::BTreeMap;

    fn hello_of(caller: &str, sim: &str, langs: &BTreeMap<String, String>) -> Option<String> {
        let p = call_lang_plan(caller, Some(sim), Lang::ZhTw, "886", langs);
        p.local_hello.map(|h| h.hello)
    }

    #[test]
    fn a_country_without_a_language_setting_answers_its_own_way() {
        let none = BTreeMap::new();
        assert_eq!(hello_of("+390612345678", "it", &none).as_deref(), Some("Pronto?"));
        assert_eq!(hello_of("+74951234567", "ru", &none).as_deref(), Some("Алло?"));
        assert_eq!(hello_of("+62812345678", "id", &none).as_deref(), Some("Halo?"));
        assert_eq!(hello_of("+66812345678", "th", &none).as_deref(), Some("ฮัลโหล"));
        assert_eq!(hello_of("+84912345678", "vn", &none).as_deref(), Some("A lô?"));
        assert_eq!(hello_of("+639171234567", "ph", &none).as_deref(), Some("Hello?"));
        assert_eq!(hello_of("+919812345678", "in", &none).as_deref(), Some("Hello?"));
        // A hidden number on that SIM too.
        assert_eq!(hello_of("", "it", &none).as_deref(), Some("Pronto?"));
        // A Thai number on a Taiwan SIM, as a Japanese one opens in Japanese.
        assert_eq!(hello_of("+66812345678", "tw", &none).as_deref(), Some("ฮัลโหล"));
        // A Taiwanese number on the Italian SIM keeps Chinese.
        assert_eq!(hello_of("+886912345678", "it", &none), None);
        // The owner set a language for that SIM: theirs.
        let it_en: BTreeMap<String, String> = [("it".to_string(), "en".to_string())].into_iter().collect();
        let p = call_lang_plan("+390612345678", Some("it"), Lang::ZhTw, "886", &it_en);
        assert_eq!((p.opening, p.local_hello), (Some(Lang::En), None));
        // Countries with a language of the AI's, and Malaysia (Chinese callers), are as before.
        assert_eq!(hello_of("+81312345678", "jp", &none), None);
        assert_eq!(hello_of("0912345678", "tw", &none), None);
        assert_eq!(hello_of("+60123456789", "my", &none), None);
        // Unknown SIM: a + number from Italy opens the Italian way, the same as
        // when the SIM is the owner's country.
        assert_eq!(
            call_lang_plan("+390612345678", None, Lang::ZhTw, "886", &none)
                .local_hello
                .as_ref()
                .map(|h| h.hello.as_str()),
            Some("Pronto?")
        );
    }

    #[test]
    fn the_opening_instruction_names_the_local_way() {
        let it = crate::prompts::local_hello("it").unwrap();
        let zh = crate::prompts::kick_open_local(Lang::ZhTw, false, &it, false);
        assert!(zh.contains("義大利文") && zh.contains("Pronto?") && zh.contains("Pronto, mi sente?"), "{zh}");
        assert!(!zh.contains('{'), "{zh}");
        let en = crate::prompts::kick_open_local(Lang::En, false, &it, true);
        assert!(en.contains("Italian") && en.contains("Pronto?") && !en.contains('{'), "{en}");
        let cn = crate::prompts::kick_open_local(Lang::ZhCn, true, &it, false);
        // The pack names languages in Traditional Chinese; Simplified is converted.
        assert!(cn.contains(&crate::zh_convert::to_cn(&it.name_tw)) && !cn.contains("義") && !cn.contains('{'), "{cn}");
    }

    /// Egypt opens in Egyptian Arabic; German-speaking Switzerland and Indonesia
    /// open as before and follow a caller into Swiss German or Javanese: by
    /// where the caller is (the number, else the SIM) and the language the
    /// call opens in. Nowhere else, and not in another language there.
    #[test]
    fn the_spoken_variety_goes_by_where_the_caller_is_and_the_opening() {
        use crate::prompts::Dialect;
        let none = BTreeMap::new();
        let dialect = |caller: &str, sim: Option<&str>, lang: Lang, langs: &BTreeMap<String, String>| {
            call_lang_plan(caller, sim, lang, "886", langs).dialect
        };
        // (caller, SIM, setting) → the variety
        let cases: [(&str, Option<&str>, Lang, Option<Dialect>); 16] = [
            ("+20212345678", Some("tw"), Lang::ZhTw, Some(Dialect::Egyptian)),
            ("+20212345678", Some("us"), Lang::En, Some(Dialect::Egyptian)),
            ("0212345678", Some("eg"), Lang::ZhTw, Some(Dialect::Egyptian)),
            ("", Some("eg"), Lang::En, Some(Dialect::Egyptian)),
            ("+41441234567", Some("tw"), Lang::ZhTw, Some(Dialect::SwissGerman)),
            ("0441234567", Some("ch"), Lang::En, Some(Dialect::SwissGerman)),
            ("+62812345678", Some("tw"), Lang::ZhTw, Some(Dialect::Javanese)),
            ("0812345678", Some("id"), Lang::ZhTw, Some(Dialect::Javanese)),
            ("", Some("id"), Lang::En, Some(Dialect::Javanese)),
            // Sudan shares Egypt's region; Saudi Arabia, Germany, Austria, Malaysia are other places.
            ("+249912345678", Some("tw"), Lang::ZhTw, None),
            ("+966512345678", Some("eg"), Lang::ZhTw, None),
            ("+4930123456", Some("ch"), Lang::ZhTw, None),
            ("+43123456789", Some("tw"), Lang::ZhTw, None),
            ("+60123456789", Some("id"), Lang::ZhTw, None),
            // A call that opens in another language there.
            ("+886912345678", Some("eg"), Lang::ZhTw, None),
            ("+886912345678", Some("ch"), Lang::ZhTw, None),
        ];
        for (caller, sim, lang, want) in cases {
            assert_eq!(dialect(caller, sim, lang, &none), want, "{caller} sim={sim:?} {lang:?}");
        }
        // A hidden number and no SIM: the owner's own country, never its region's
        // neighbours (Sudan shares Egypt's region, Liechtenstein Switzerland's).
        let ar = Lang::Ext(crate::locale::Ext::from_code("ar").unwrap());
        let home = |lang: Lang, code: &str| call_lang_plan("", None, lang, code, &none).dialect;
        assert_eq!(home(ar, "20"), Some(Dialect::Egyptian));
        assert_eq!(home(ar, "249"), None);
        assert_eq!(home(Lang::De, "41"), Some(Dialect::SwissGerman));
        assert_eq!(home(Lang::De, "423"), None);
        assert_eq!(home(Lang::De, "49"), None);
        // The owner set French for the Swiss SIM: no Swiss German.
        let ch_fr: BTreeMap<String, String> = [("ch".to_string(), "fr".to_string())].into_iter().collect();
        assert_eq!(dialect("0441234567", Some("ch"), Lang::ZhTw, &ch_fr), None);
        // Two plans that differ only in it do not serve the same call.
        let eg = call_lang_plan("+20212345678", Some("tw"), Lang::ZhTw, "886", &none);
        let mut plain = eg.clone();
        plain.dialect = None;
        assert_ne!(eg, plain);
    }
