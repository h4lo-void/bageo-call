    use super::turn_ends_with_closing;
    use crate::closing::ai_says_translated_farewell;

    /// (language, the AI's goodbye, a line that is none).
    const SAID: [(&str, &str, &str); 10] = [
        ("it", "Perfetto, allora a dopo.", "Il corso si chiama «A presto» e costa cento euro al mese."),
        ("th", "โอเคค่ะ ไว้คุยกันใหม่นะคะ", "อย่าเพิ่งลาก่อนนะคะ"),
        ("ar", "حسنًا، في أمان الله.", "هل ترغب في اللقاء غدا في المكتب؟"),
        ("tr", "Tamam, güle güle.", "Görüşürüz demeden önce bir şey daha soracağım, kaç taksit olacak"),
        ("vi", "Dạ vâng, tạm biệt anh.", "Hôm qua tôi đã nói tạm biệt với anh ấy rồi mà."),
        ("hi", "ठीक है, फिर बात करते हैं।", "अलविदा कहने से पहले एक बात और सुनिए।"),
        ("nl", "Oké, fijne avond.", "Tot ziens zeggen we pas als alles geregeld is."),
        ("pl", "Dobrze, do usłyszenia.", "Na razie nie podjąłem decyzji, ale chętnie posłucham dalej."),
        ("id", "Baik, sampai ketemu.", "Kemarin saya bilang sampai jumpa ke dia, tapi dia telepon lagi."),
        ("ru", "Хорошо, до встречи.", "До свидания я скажу, когда мы всё обсудим."),
    ];

    /// Lines of the AI in the core languages that are no goodbye, from the tests
    /// of the older check and of the closing words.
    const CORE_NO: &[&str] = &[
        "欸等一下，你剛剛說的利率是固定的嗎？",
        "那先這樣算的話，一個月要繳多少？",
        "我拜拜那天剛好有去，然後你說那個等待期是多久？",
        "喔你們今天要拜拜喔",
        "你在瞎掰吧",
        "我們在拜拜",
        "Sure, ok",
        "Yes, I am at home",
        "Hello, I am calling from the bank",
        "好，我知道了",
        "はい、わかりました",
        "네, 알겠습니다",
        "Sí, claro",
        "Oui, d'accord",
        "Ja, genau",
        "Sim, claro",
        "Na verdade, o pacote chega amanhã de manhã",
        "Ich rufe wegen Ihrer Bestellung an",
    ];

    #[test]
    fn the_ais_goodbye_in_each_translated_language_is_heard_and_other_lines_are_not() {
        crate::locales_store::testing::use_builtin();
        let checked = |code: &str| crate::locales_store::builtin().ai_farewells().iter().any(|(c, w)| *c == code && !w.is_empty());
        assert!(SAID.iter().all(|(c, _, _)| checked(c)));
        for (code, yes, no) in SAID {
            assert_eq!(ai_says_translated_farewell(yes), checked(code), "{code}: {yes}");
            assert!(turn_ends_with_closing(yes), "{code}: {yes}");
            assert!(!ai_says_translated_farewell(no), "{code}: {no}");
            assert!(!turn_ends_with_closing(no), "{code}: {no}");
        }
        // Without the translations the new check hears none of them.
        crate::locales_store::testing::use_empty();
        for (code, yes, _) in SAID {
            assert!(!ai_says_translated_farewell(yes), "{code}: {yes}");
        }
    }

    #[test]
    fn the_core_lines_that_were_no_goodbye_stay_so_with_the_translations() {
        for table in [0, 1] {
            if table == 0 {
                crate::locales_store::testing::use_empty();
            } else {
                crate::locales_store::testing::use_builtin();
            }
            for t in CORE_NO {
                assert!(!turn_ends_with_closing(t), "{table}: {t}");
                assert!(!ai_says_translated_farewell(t), "{table}: {t}");
            }
        }
    }
