    use super::{call_lang_plan, call_language_for, Outbound};
    use crate::lang_lock::Spoken;
    use crate::locale::Lang;
    use std::collections::BTreeMap;

    fn langs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// A Taiwan SIM set to Traditional Chinese taking a US number: English or
    /// Chinese, and nothing else on a misheard hello.
    #[test]
    fn a_us_number_on_a_taiwan_sim_holds_english_or_chinese() {
        let tw = langs(&[("tw", "zh-TW"), ("us", "zh-TW")]);
        let plan = call_lang_plan("+12025550143", Some("tw"), Lang::ZhTw, "886", &tw);
        assert_eq!(plan.opening, Some(Lang::En));
        assert_eq!(plan.sim_lang, Some(Lang::ZhTw));
        let on = crate::prompts::with_caller_language_note("x", Lang::ZhTw);
        let mut c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &on);
        assert!(c.follows_others());
        assert!(
            c.base().contains(&Spoken::Lang(Lang::En)) && c.base().contains(&Spoken::Lang(Lang::ZhTw)),
            "{:?}",
            c.base()
        );
        for said in ["Sí.", "Oi.", "Hallo", "das Frühstück", "Ja."] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.lang(), Some(Lang::En));
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
        // The setting off: the prompt has no note, the call keeps to its base.
        assert!(!call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, "x").follows_others());
        // The calls the phone dials always follow the callee.
        assert!(call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Errand, "x").follows_others());
    }

    /// The language a call opens in, in order: what the owner set for the SIM
    /// (`sim_languages`), the country of a number from abroad (+1 → English),
    /// then the SIM's country for a local or hidden number. After the opening, a
    /// hello in any language changes nothing.
    #[test]
    fn the_opening_follows_the_owners_setting_then_the_number_then_the_sim() {
        let hellos = ["Sí.", "Oi.", "Hallo", "das Frühstück", "喂？", "もしもし", "여보세요", "Allô ?", "Ciao."];
        // (number, SIM, the setting `language`, `sim_languages`, the opening, why)
        let cases: &[(&str, &str, Lang, &[(&str, &str)], Lang, &str)] = &[
            // 1. The owner's language for the SIM, over the SIM's country.
            ("2025550143", "us", Lang::En, &[("us", "zh-TW")], Lang::ZhTw, "us sim set to zh-TW"),
            ("0912345678", "tw", Lang::ZhTw, &[("tw", "en")], Lang::En, "tw sim set to en"),
            ("", "jp", Lang::ZhTw, &[("jp", "es")], Lang::Es, "jp sim set to es, hidden"),
            ("01012345678", "kr", Lang::Ko, &[("kr", "ja")], Lang::Ja, "kr sim set to ja"),
            // 2. A number from abroad: its country's language, whatever the SIM's setting.
            ("+12025550143", "tw", Lang::ZhTw, &[("tw", "zh-TW")], Lang::En, "+1 on tw"),
            ("+12025550143", "tw", Lang::ZhTw, &[], Lang::En, "+1 on tw, nothing set"),
            ("+81312345678", "tw", Lang::ZhTw, &[("tw", "zh-TW")], Lang::Ja, "+81 on tw"),
            ("+82212345678", "tw", Lang::ZhTw, &[], Lang::Ko, "+82 on tw"),
            ("+33123456789", "jp", Lang::Ja, &[], Lang::Fr, "+33 on jp"),
            ("+4930123456789", "us", Lang::En, &[], Lang::De, "+49 on us"),
            ("+34912345678", "de", Lang::De, &[], Lang::Es, "+34 on de"),
            ("+5511912345678", "fr", Lang::Fr, &[], Lang::Pt, "+55 on fr"),
            ("+12025550143", "jp", Lang::Ja, &[("jp", "ja")], Lang::En, "+1 on jp set to ja"),
            // 3. Local or hidden: the SIM's country.
            ("0912345678", "tw", Lang::ZhTw, &[], Lang::ZhTw, "tw local"),
            ("", "tw", Lang::ZhTw, &[], Lang::ZhTw, "tw hidden"),
            ("0312345678", "jp", Lang::ZhTw, &[], Lang::Ja, "jp local"),
            ("", "kr", Lang::ZhTw, &[], Lang::Ko, "kr hidden"),
            ("2025550143", "us", Lang::ZhTw, &[], Lang::En, "us local"),
            ("", "fr", Lang::En, &[], Lang::Fr, "fr hidden"),
            ("", "de", Lang::ZhTw, &[], Lang::De, "de hidden"),
            ("", "es", Lang::En, &[], Lang::Es, "es hidden"),
            ("", "br", Lang::En, &[], Lang::Pt, "br hidden"),
        ];
        for &(number, sim, lang, set, want, why) in cases {
            let langs = langs(set);
            let plan = call_lang_plan(number, Some(sim), lang, "886", &langs);
            let prompt = plan.prompt_lang.unwrap_or(lang);
            let opening = plan.opening.unwrap_or(prompt);
            assert!(opening == want || (opening.is_zh() && want.is_zh()), "{why}: {opening:?} {plan:?}");
            let mut c = call_language_for(&plan, plan.opening, prompt, true, Outbound::Incoming, &follow_note());
            for said in hellos {
                assert_eq!(c.caller_turn(said), None, "{why}: {said}");
            }
            assert!(c.lang().is_some_and(|l| l == want || (l.is_zh() && want.is_zh())), "{why}: {:?}", c.lang());
        }
    }

    /// A SIM with a main language and region and second languages with
    /// regions: a number from a second language's region opens in it, any other
    /// number from abroad in its country's language, a local or hidden one in
    /// the main language with the main region's local ways. All of them are
    /// base languages: one clear sentence moves the call between them.
    #[test]
    fn second_languages_open_calls_from_their_regions() {
        use crate::settings_store::{SimLang, SimLangMore};
        crate::locales_store::testing::use_builtin();
        let ext = |c: &str| Lang::Ext(crate::locale::Ext::from_code(c).unwrap());
        let sim_of = |sim: &str, lang: &str, region: &str, more: &[(&str, &str)]| -> BTreeMap<String, SimLang> {
            let more = more.iter().map(|(l, r)| SimLangMore { lang: l.to_string(), region: r.to_string() }).collect();
            [(sim.to_string(), SimLang { lang: lang.into(), region: region.into(), more, ..Default::default() })].into_iter().collect()
        };
        let tw = sim_of("tw", "zh-TW", "tw", &[("es", "us")]);
        let jp = sim_of("jp", "ja", "jp", &[("ko", "us"), ("zh-CN", "sg")]);
        let de = sim_of("de", "de", "de", &[("it", "ch"), ("fr", "be")]);
        let br = sim_of("br", "pt", "br", &[("th", "th"), ("vi", "vn")]);
        let us = sim_of("us", "zh-TW", "tw", &[("en", "")]);
        // (number, SIM, the setting `language`, the SIM's languages, the opening, why)
        let cases: Vec<(&str, &str, Lang, &BTreeMap<String, SimLang>, Lang, &str)> = vec![
            ("+12025550143", "tw", Lang::ZhTw, &tw, Lang::Es, "+1 is a second language's region"),
            ("+81312345678", "tw", Lang::ZhTw, &tw, Lang::Ja, "+81 is no one's: its country's"),
            ("0912345678", "tw", Lang::ZhTw, &tw, Lang::ZhTw, "local: the main language"),
            ("+12025550143", "jp", Lang::Ja, &jp, Lang::Ko, "+1 on jp: Korean"),
            ("+6561234567", "jp", Lang::Ja, &jp, Lang::ZhCn, "+65 on jp: Simplified Chinese"),
            ("+33123456789", "jp", Lang::Ja, &jp, Lang::Fr, "+33 on jp: French"),
            ("", "jp", Lang::Ja, &jp, Lang::Ja, "hidden on jp: Japanese"),
            ("+41441234567", "de", Lang::De, &de, ext("it"), "+41 on de: Italian"),
            ("+3221234567", "de", Lang::De, &de, Lang::Fr, "+32 on de: French"),
            ("+6621234567", "br", Lang::Pt, &br, ext("th"), "+66 on br: Thai"),
            ("+84912345678", "br", Lang::Pt, &br, ext("vi"), "+84 on br: Vietnamese"),
            ("+34912345678", "br", Lang::Pt, &br, Lang::Es, "+34 on br: Spanish"),
            ("2025550143", "us", Lang::En, &us, Lang::ZhTw, "local on us: the main language"),
            ("", "us", Lang::En, &us, Lang::ZhTw, "hidden on us: the main language"),
        ];
        for (number, sim, lang, sims, want, why) in cases {
            let plan = super::call_lang_plan_for(number, Some(sim), lang, "886", sims);
            let prompt = plan.prompt_lang.unwrap_or(lang);
            let opening = plan.opening.unwrap_or(prompt);
            assert_eq!(opening, want, "{why}: {plan:?}");
            for l in sims[sim].codes() {
                let l = crate::locales_store::lang_at(l, crate::locales_store::Stage::Call);
                assert!(plan.base_langs.contains(&l), "{why}: {l:?} in {:?}", plan.base_langs);
            }
        }
        // The main language's region sets the local ways: a US SIM held in Taiwan's.
        let plan = super::call_lang_plan_for("2025550143", Some("us"), Lang::En, "1", &us);
        assert_eq!(plan.region, crate::country_profile::Region::of_country("tw"));
        // +1 on the Taiwan SIM: Spanish, Chinese and English are base languages.
        let plan = super::call_lang_plan_for("+12025550143", Some("tw"), Lang::ZhTw, "886", &tw);
        let mut c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.lang(), Some(Lang::Es));
        for said in ["Hola.", "Oi.", "Hallo", "喂？", "Hello?"] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), Some(Spoken::Lang(Lang::ZhTw)));
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
        // Japanese is no base language: one sentence is not enough.
        assert_eq!(c.caller_turn("では、管理人室に預けておきますので、後で受け取ってください。"), None);
        assert_eq!(c.lang(), Some(Lang::En));
    }

    /// A SIM without a language set: its country's language is a base language
    /// too, so one clear sentence in it moves the call there; another language
    /// still needs two.
    #[test]
    fn an_unset_sims_country_language_is_a_base_language() {
        let none = BTreeMap::new();
        // (number, SIM, the setting `language`, the opening, a line in the SIM country's language, its language)
        let cases: &[(&str, &str, Lang, Lang, &str, Lang)] = &[
            ("+12025550143", "jp", Lang::ZhTw, Lang::En, "もしもし、大和運輸の田中です。お荷物のお届けに参りました。", Lang::Ja),
            ("+33123456789", "kr", Lang::De, Lang::Fr, "여보세요, 택배 왔는데 집에 계세요?", Lang::Ko),
            ("+81312345678", "fr", Lang::Es, Lang::Ja, "Bonjour, je vous appelle pour le colis de monsieur, il est chez le gardien.", Lang::Fr),
            ("+12025550143", "de", Lang::Pt, Lang::En, "Guten Tag, ich habe ein Paket für Sie, sind Sie heute zu Hause?", Lang::De),
            ("+34912345678", "tw", Lang::En, Lang::Es, "你好，我是快遞，你的包裹要放哪裡？", Lang::ZhTw),
        ];
        for &(number, sim, lang, opening, line, sim_lang) in cases {
            let plan = call_lang_plan(number, Some(sim), lang, "886", &none);
            assert_eq!(plan.opening, Some(opening), "{sim} {number}");
            assert!(plan.base_langs.contains(&sim_lang), "{sim}: {:?}", plan.base_langs);
            let prompt = plan.prompt_lang.unwrap_or(lang);
            let mut c = call_language_for(&plan, plan.opening, prompt, true, Outbound::Incoming, &follow_note());
            assert_eq!(c.lang(), Some(opening), "{sim}");
            assert_eq!(c.caller_turn(line), Some(Spoken::Lang(sim_lang)), "{sim}: {line}");
        }
        // A language that is none of them (German on a Japanese SIM, an English
        // owner, a Spanish number): the first turn with content moves the call.
        let plan = call_lang_plan("+34912345678", Some("jp"), Lang::En, "886", &none);
        let mut c = call_language_for(&plan, plan.opening, Lang::En, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.lang(), Some(Lang::Es));
        let de = "Guten Tag, ich habe ein Paket für Sie, sind Sie heute zu Hause?";
        assert_eq!(c.caller_turn(de), Some(Spoken::Lang(Lang::De)));
        assert_eq!(c.caller_turn(de), None);
    }

    /// A local number on an Indian SIM, a Traditional Chinese owner: the call
    /// opens the way India answers (English) and is held in English from the
    /// start, so the English opening is no drift toward the owner's Chinese;
    /// Hindi, the country's language the AI has no setting for, is a base
    /// language: one clear Hindi line takes the call there. The same for a
    /// local number on an Egyptian SIM (Arabic).
    #[test]
    fn a_call_opened_the_local_way_is_held_in_that_language_and_the_countrys_other_language_is_a_base_one() {
        crate::locales_store::testing::use_builtin();
        let ext = |c: &str| Lang::Ext(crate::locale::Ext::from_code(c).unwrap());
        let none = BTreeMap::new();
        let plan = call_lang_plan("+911125550100", Some("in"), Lang::ZhTw, "886", &none);
        assert_eq!(plan.opening, None);
        assert_eq!(plan.local_hello.as_ref().map(|h| h.code.as_str()), Some("en"));
        let mut c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.lang(), Some(Lang::En));
        assert!(c.base().contains(&Spoken::Lang(ext("hi"))), "{:?}", c.base());
        assert_eq!(c.ai_turn("Hello, Mr Wang is unable to take your call right now. May I take a message?", true), None);
        assert_eq!(
            c.caller_turn("नमस्ते, मैं वांग जी का दोस्त बोल रहा हूँ, क्या वे कल शाम आठ बजे खाली हैं?"),
            Some(Spoken::Lang(ext("hi")))
        );
        // The owner's language, said clearly, still takes it back.
        assert_eq!(c.caller_turn("你好，我是他的朋友，想約他明天晚上吃飯。"), Some(Spoken::Lang(Lang::ZhTw)));
        let plan = call_lang_plan("+20225550100", Some("eg"), Lang::ZhTw, "886", &none);
        let mut c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.lang(), Some(ext("ar")));
        assert_eq!(c.caller_turn("مرحبا، أنا صديق السيد وانغ، هل هو متاح غدا في المساء؟"), None);
        assert_eq!(c.lang(), Some(ext("ar")));
        // Hidden on a Taiwan SIM: no local way, the prompt's language as before.
        let plan = call_lang_plan("", Some("tw"), Lang::ZhTw, "886", &none);
        let c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.lang(), Some(Lang::ZhTw));
    }

    /// A prompt with the note on following the caller (the setting's default).
    fn follow_note() -> String {
        crate::prompts::with_caller_language_note("x", Lang::En)
    }

    /// A SIM's own language counts whatever the number: a US SIM set to
    /// Traditional Chinese taking a Japanese number, a Japanese SIM taking a
    /// Korean one, a German owner's French number.
    #[test]
    fn the_sims_language_is_a_base_language_whatever_the_number() {
        let us = langs(&[("us", "zh-TW")]);
        let plan = call_lang_plan("+81312345678", Some("us"), Lang::En, "1", &us);
        assert_eq!(plan.opening, Some(Lang::Ja));
        let c = call_language_for(&plan, plan.opening, Lang::En, true, Outbound::Incoming, "x");
        assert!(c.base().contains(&Spoken::Lang(Lang::Ja)) && c.base().contains(&Spoken::Lang(Lang::ZhTw)), "{:?}", c.base());
        let jp = langs(&[("jp", "ja")]);
        let plan = call_lang_plan("+82212345678", Some("jp"), Lang::Ja, "81", &jp);
        assert_eq!(plan.opening, Some(Lang::Ko));
        let mut c = call_language_for(&plan, plan.opening, Lang::Ja, true, Outbound::Incoming, "x");
        assert_eq!(c.caller_turn("여보세요"), None);
        assert_eq!(c.caller_turn("もしもし、大和運輸の田中です。お荷物のお届けに参りました。"), Some(Spoken::Lang(Lang::Ja)));
        let plan = call_lang_plan("+33123456789", Some("de"), Lang::De, "49", &BTreeMap::new());
        assert_eq!(plan.opening, Some(Lang::Fr));
        let mut c = call_language_for(&plan, plan.opening, Lang::De, true, Outbound::Incoming, "x");
        for said in ["Allô ?", "Oui.", "Hallo", "Ja."] {
            assert_eq!(c.caller_turn(said), None, "{said}");
        }
        assert_eq!(c.lang(), Some(Lang::Fr));
    }

    /// Languages people of a multilingual country speak are base languages, so one
    /// clear sentence moves the call. The opening itself is not changed.
    #[test]
    fn multilingual_region_base() {
        crate::locales_store::testing::use_builtin();
        let ext = |c: &str| Lang::Ext(crate::locale::Ext::from_code(c).unwrap());
        let none = BTreeMap::new();
        let speaks = |iso: &str, l: Lang| {
            crate::country_profile::Region::of_country(iso).is_some_and(|r| crate::country_profile::speaks(r, l))
                && crate::locales_store::stage(l) >= crate::locales_store::Stage::Call
        };
        // A Malaysian number on a Taiwan SIM: the opening stays the local way
        // (Malaysia has no language of the AI's), and Malay, English and Chinese
        // the region speaks are base languages. Japanese is not.
        let plan = call_lang_plan("+60123456789", Some("tw"), Lang::ZhTw, "886", &none);
        // Opening stays the setting's: Malaysia has no language of the AI's and no local hello.
        assert_eq!(plan.opening, None, "{plan:?}");
        assert!(plan.local_hello.is_none(), "{plan:?}");
        for l in [ext("ms"), Lang::En, Lang::ZhTw, Lang::ZhCn] {
            if speaks("my", l) {
                assert!(plan.base_langs.contains(&l), "{l:?} in {:?}", plan.base_langs);
            }
        }
        assert!(!plan.base_langs.contains(&Lang::Ja), "{:?}", plan.base_langs);
        // An Indian SIM, a Traditional Chinese owner: still opens the English way.
        // Hindi and English, when the region speaks them, are base languages.
        let plan = call_lang_plan("+911125550100", Some("in"), Lang::ZhTw, "886", &none);
        assert_eq!(plan.opening, None);
        assert_eq!(plan.local_hello.as_ref().map(|h| h.code.as_str()), Some("en"));
        for l in [ext("hi"), Lang::En] {
            if speaks("in", l) {
                assert!(plan.base_langs.contains(&l), "{l:?} in {:?}", plan.base_langs);
            }
        }
        assert!(!plan.base_langs.contains(&Lang::Ja), "{:?}", plan.base_langs);
        // A Malaysia SIM held in Chinese: English, a language of the region, takes
        // the call on one sentence even after the caller has spoken Chinese.
        use crate::settings_store::SimLang;
        let my = [(
            "my".to_string(),
            SimLang { lang: "zh-TW".into(), region: "my".into(), ..Default::default() },
        )]
        .into_iter()
        .collect();
        let plan = super::call_lang_plan_for("0123456789", Some("my"), Lang::ZhTw, "60", &my);
        assert!(plan.opening.is_none() || plan.opening == Some(Lang::ZhTw), "{plan:?}");
        assert!(plan.base_langs.contains(&Lang::En), "{:?}", plan.base_langs);
        let mut c = call_language_for(&plan, plan.opening, Lang::ZhTw, true, Outbound::Incoming, &follow_note());
        assert_eq!(c.caller_turn("你好，我是快遞，你的包裹要放哪裡？"), None);
        assert_eq!(c.caller_turn("I need to know if you are at home right now."), Some(Spoken::Lang(Lang::En)));
        // A US number on a Taiwan SIM still opens in English.
        let tw = langs(&[("tw", "zh-TW")]);
        let plan = call_lang_plan("+12025550143", Some("tw"), Lang::ZhTw, "886", &tw);
        assert_eq!(plan.opening, Some(Lang::En));
    }
