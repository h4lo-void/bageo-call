    use super::{caller_wraps_up, mark_caller_turn, push_tx_window, turn_ends_with_closing, tx_carry, with_latest};
    use crate::closing::{ClosingMachine, ClosingStep};

    /// Plays a call as the session feeds it: each caller turn's pieces go into
    /// the caller window (with the break of a new turn after the AI spoke when
    /// `breaks`), the closing machine hears every piece with the window, then
    /// the AI's reply (none after the last turn). The step of the last piece.
    fn play(lang: &'static str, turns: &[(&[&str], &str)], breaks: bool) -> ClosingStep {
        let mut m = ClosingMachine::new(lang);
        let (mut window, mut held, mut ai_spoke) = (String::new(), false, false);
        let mut last = None;
        for (pieces, ai) in turns {
            let mut turn_break = std::mem::take(&mut ai_spoke) && breaks;
            for p in *pieces {
                let raw = tx_carry(&mut held, p);
                if turn_break && !raw.trim().is_empty() {
                    turn_break = false;
                    mark_caller_turn(&mut window);
                }
                push_tx_window(&mut window, &raw, 800);
                let s = p.trim();
                let heard = with_latest(&window, s);
                last = Some(m.on_caller(&heard, s, caller_wraps_up(&heard), false));
            }
            if !ai.is_empty() {
                m.on_ai_turn(ai, turn_ends_with_closing(ai), false);
                ai_spoke = true;
            }
        }
        last.expect("a caller piece")
    }

    /// The Thai clinic call as its speech to text came in (one piece per turn,
    /// no spaces between sentences): the caller's thanks, "see you next
    /// Thursday" and สวัสดีค่ะ came right after their own question of the turn
    /// before.
    const TH_CLINIC: &[(&[&str], &str)] = &[
        (&["สวัสดีค่ะ เรียนสายคุณหวังนะคะ"], "ใช่ครับ ผมพูดอยู่ครับ มีอะไรหรือเปล่าครับ"),
        (
            &["โทรมาจากคลินิกทันตกรรมนะคะ จะโทรมายืนยันนัดตรวจฟันของวันพฤหัสบดีหน้า เวลา 10:00 น. ค่ะ"],
            "นัดตรวจฟันวันพฤหัสบดีหน้า เวลาสิบโมงเช้า ใช่ไหมครับ",
        ),
        (
            &["ใช่ค่ะ และรบกวนมาก่อนเวลานัด 15 นาทีนะคะ คุณหวังสะดวกรับข้อความแจ้งเตือนล่วงหน้า 1 วันไหมคะ"],
            "ได้ครับ ส่งข้อความมาเตือนล่วงหน้าได้เลยครับ",
        ),
        (&["ขอบคุณมากค่ะแล้วพบกันวันพฤหัสบดีหน้านะคะสวัสดีค่ะ"], ""),
    ];

    #[test]
    fn a_thai_goodbye_right_after_the_last_turns_question_ends_the_call() {
        // Run together with the question before it, the goodbye was missed.
        assert!(!play("th", TH_CLINIC, false).ends_call);
        assert!(play("th", TH_CLINIC, true).ends_call);
        // Its speech to text in pieces, or with spaces, ends it as well.
        let mut pieces = TH_CLINIC.to_vec();
        pieces[3] = (&["ขอบคุณมากค่ะ", "แล้วพบกันวันพฤหัสบดีหน้านะคะ", "สวัสดีค่ะ"], "");
        assert!(play("th", &pieces, true).ends_call);
        pieces[3] = (&["ขอบคุณมากค่ะ แล้วพบกันวันพฤหัสบดีหน้านะคะ สวัสดีค่ะ"], "");
        assert!(play("th", &pieces, true).ends_call);
    }

    /// (language, the caller's question, the AI's answer, their goodbye, a
    /// question they come back with after thanking).
    const LANGS: &[(&str, &str, &str, &str, &str)] = &[
        ("th", "คุณหวังสะดวกรับข้อความแจ้งเตือนล่วงหน้า 1 วันไหมคะ", "ได้ครับ", "ขอบคุณค่ะสวัสดีค่ะ", "อ้อ ขอถามอีกเรื่อง พัสดุจะมาถึงกี่โมง"),
        (
            "ja",
            "明日の午後でよろしいですか",
            "はい、大丈夫です。",
            "ありがとうございました、では失礼いたします",
            "あ、もう一つだけ、配達は何時ごろになりますか",
        ),
        ("ko", "내일 오후 괜찮으세요", "네, 괜찮아요.", "네, 수고하세요", "아 그리고 하나만 더 여쭤볼게요, 택배는 언제 와요"),
        ("vi", "Anh có ở nhà không ạ", "Có, anh ở nhà.", "Cảm ơn anh, chào anh ạ", "À cho em hỏi thêm, mấy giờ giao hàng"),
        ("de", "Passt Ihnen Montag um zehn", "Ja, das passt.", "Auf Wiederhören! Schönen Tag noch!", "Ach, noch eine Frage, wann kommt das Paket"),
        ("es", "Le va bien el lunes a las diez", "Sí, perfecto.", "Chao, cuídate", "Ah, una cosa más, el paquete llega mañana"),
    ];

    #[test]
    fn a_goodbye_after_a_question_ends_the_call_and_a_new_question_does_not() {
        for (lang, question, answer, bye, follow_up) in LANGS {
            let opening: &[&str] = &["我要寄一個包裹給王先生 0912345678"];
            let (question, bye, follow_up): (&[&str], &[&str], &[&str]) = (&[*question], &[*bye], &[*follow_up]);
            let call = [(opening, "好。"), (question, *answer), (bye, "")];
            assert!(play(lang, &call, true).ends_call, "{lang}: {bye:?}");
            // Thanks first, the AI answers, then a new question: talk on.
            let thanks: &[&str] = &[match *lang {
                "th" => "ขอบคุณค่ะ",
                "ja" => "ありがとうございます。",
                "ko" => "감사합니다.",
                "vi" => "Dạ cảm ơn anh.",
                "de" => "Danke schön.",
                _ => "Muchas gracias.",
            }];
            let call = [(opening, "好。"), (thanks, *answer), (follow_up, "")];
            assert!(!play(lang, &call, true).ends_call, "{lang}: {follow_up:?}");
            // A greeting that opens the call does not close it.
            let hello: &[&str] = &[match *lang {
                "th" => "สวัสดีค่ะ",
                "ja" => "もしもし、お世話になっております",
                "ko" => "여보세요, 수고하십니다",
                "vi" => "Alo, chào anh ạ",
                "de" => "Hallo? Grüß Gott",
                _ => "¿Bueno? Hola",
            }];
            assert!(!play(lang, &[(hello, "")], true).ends_call, "{lang}: opening");
        }
    }

    #[test]
    fn the_break_goes_in_once_and_never_doubles() {
        let mut w = String::new();
        mark_caller_turn(&mut w);
        assert_eq!(w, "");
        w.push_str("คุณหวังสะดวกไหมคะ");
        mark_caller_turn(&mut w);
        mark_caller_turn(&mut w);
        assert_eq!(w, "คุณหวังสะดวกไหมคะ\n");
        push_tx_window(&mut w, " Thanks", 800);
        assert_eq!(w, "คุณหวังสะดวกไหมคะ\nThanks");
        assert_eq!(with_latest(&w, "Thanks"), w);
    }
