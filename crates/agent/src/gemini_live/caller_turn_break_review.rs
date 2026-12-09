    use super::{
        caller_wraps_up, caller_withdraws_bye, is_urgent_whitelist_turn, mark_caller_turn, push_tx_window,
        turn_ends_with_closing, tx_carry, with_latest,
    };
    use crate::closing::{ClosingMachine, ClosingStep};

    /// What the session sees, in order: the local VAD opens a caller turn, a piece
    /// of the caller's speech to text comes in, the AI's audio starts (even a
    /// short "mm"), the AI's turn finishes with its words.
    #[derive(Clone, Copy)]
    enum Ev {
        Open,
        Piece(&'static str),
        AiAudio,
        AiDone(&'static str),
    }
    use Ev::*;

    /// Same flags and calls as run_session: ai_spoke is set by the AI's audio, taken
    /// at the next caller turn's open into turn_break, which the first non-blank
    /// piece after it spends on mark_caller_turn. Returns every caller piece's
    /// step with the words as the closing check read them, and the final window.
    fn run(lang: &'static str, evs: &[Ev], breaks: bool) -> (Vec<(ClosingStep, String)>, String) {
        let mut m = ClosingMachine::new(lang);
        let (mut window, mut held) = (String::new(), false);
        let (mut ai_spoke, mut turn_break) = (false, false);
        let mut steps = Vec::new();
        for ev in evs {
            match *ev {
                Open => {
                    if std::mem::take(&mut ai_spoke) && breaks {
                        turn_break = true;
                    }
                }
                Piece(p) => {
                    let raw = tx_carry(&mut held, p);
                    if turn_break && !raw.trim().is_empty() {
                        turn_break = false;
                        mark_caller_turn(&mut window);
                    }
                    push_tx_window(&mut window, &raw, 800);
                    let s = p.trim();
                    let heard = with_latest(&window, s);
                    let step = m.on_caller(&heard, s, caller_wraps_up(&heard), false);
                    steps.push((step, heard.into_owned()));
                }
                AiAudio => ai_spoke = true,
                AiDone(t) => {
                    ai_spoke = true;
                    m.on_ai_turn(t, turn_ends_with_closing(t), false);
                }
            }
        }
        (steps, window)
    }

    #[test]
    fn a_turn_the_ai_cut_into_with_an_mm_still_closes_on_the_goodbye_in_thai() {
        // The caller's thanks, the AI's "mm", the caller goes on with the goodbye
        // that ran right after their own question: two breaks, one call.
        let evs = [
            Open,
            Piece("สวัสดีค่ะ เรียนสายคุณหวังนะคะ"),
            AiDone("ใช่ครับ ผมพูดอยู่ครับ"),
            Open,
            Piece("ยืนยันนัดตรวจฟันวันพฤหัสบดีหน้า คุณหวังสะดวกรับข้อความแจ้งเตือนล่วงหน้า 1 วันไหมคะ"),
            AiDone("ได้ครับ"),
            Open,
            Piece("ขอบคุณมากค่ะ"),
            AiAudio,
            Open,
            Piece("แล้วพบกันวันพฤหัสบดีหน้านะคะสวัสดีค่ะ"),
        ];
        for (breaks, ends) in [(false, false), (true, true)] {
            let (steps, w) = run("th", &evs, breaks);
            assert_eq!(steps.last().unwrap().0.ends_call, ends, "breaks={breaks}: {w:?}");
        }
        // The thanks alone, nothing after it: no hang-up on thanks alone.
        let (steps, _) = run("th", &evs[..8], true);
        assert!(!steps.last().unwrap().0.ends_call);
    }

    #[test]
    fn an_mm_inside_a_question_keeps_the_question_a_question() {
        // The goodbye, the AI hums, then the rest of the ask: the break between them
        // still reads as the same ask.
        for (lang, bye, rest) in [
            ("zh-TW", "那就先這樣", "嗎？"),
            ("en", "That's all", "for today, right?"),
            ("ja", "ではこれで失礼いたします", "…でよろしいですか"),
            ("ko", "그럼 이만 끊을게요", "근데 하나만 더 물어봐도 될까요"),
            ("es", "Bueno, eso es todo", "¿verdad?"),
            ("de", "Das wäre alles", "oder haben Sie noch etwas?"),
        ] {
            for breaks in [false, true] {
                let evs = [Open, Piece(bye), AiAudio, Open, Piece(rest)];
                let (steps, w) = run(lang, &evs, breaks);
                let (step, heard) = steps.last().unwrap();
                assert!(!step.ends_call, "{lang} breaks={breaks}: hung up on {heard:?}");
                assert!(caller_withdraws_bye(&w, rest), "{lang} breaks={breaks}: goodbye not taken back {w:?}");
            }
        }
    }

    #[test]
    fn a_goodbye_and_the_question_that_follows_it_in_one_turn_are_taken_back() {
        // No AI speech between them: no break at all, the check is as it was.
        for (lang, bye, rest) in [
            ("zh-TW", "好那就先這樣", "對了我想再問一下，明天幾點會到？"),
            ("ja", "ありがとうございました、では失礼します", "あ、すみません、明日は何時に届きますか"),
            ("ko", "네 감사합니다, 수고하세요", "아 참, 내일 몇 시에 오나요?"),
            ("en", "Okay thanks, goodbye", "Wait, what time does it come tomorrow?"),
            ("es", "Vale, gracias, adiós", "Espera, ¿a qué hora llega mañana?"),
            ("de", "Okay, danke, auf Wiederhören", "Moment, wann kommt es denn morgen?"),
        ] {
            let evs = [Open, Piece(bye), Piece(rest)];
            let (steps, w) = run(lang, &evs, true);
            assert!(!steps.last().unwrap().0.ends_call, "{lang}: {w:?}");
            assert!(caller_withdraws_bye(&w, rest), "{lang}: {w:?}");
            assert!(!w.contains('\n'), "{lang}: no break without the AI speaking between");
        }
    }

    #[test]
    fn the_break_is_one_line_feed_between_turns_and_a_silent_open_adds_none() {
        let evs = [Open, Piece("Is that okay"), AiDone("Yes."), Open, Piece(" Thanks"), Piece(" bye")];
        let (steps, w) = run("en", &evs, true);
        assert_eq!(w, "Is that okay\nThanks bye");
        assert!(steps.last().unwrap().0.ends_call);
        let (_, w) = run("en", &[Open, Piece("Hello"), AiAudio, Open, Piece("  "), Piece(" there")], true);
        assert_eq!(w, "Hello\nthere");
    }

    #[test]
    fn a_break_does_not_change_whether_an_urgent_matter_is_heard() {
        // The urgent check reads sentences apart at a line feed.
        for (a, b) in [
            ("我爸剛剛", "昏倒了，救護車來了"),
            ("Dad just", "collapsed and the ambulance is here"),
            ("お父さんが", "倒れて救急車を呼びました"),
            ("아버지가", "쓰러지셔서 구급차 불렀어요"),
            ("Papa ist gerade", "zusammengebrochen, der Notarzt ist da"),
            ("Mi padre se", "desmayó y viene la ambulancia"),
        ] {
            let (_, w0) = run("en", &[Open, Piece(a), AiAudio, Open, Piece(b)], false);
            let (_, w1) = run("en", &[Open, Piece(a), AiAudio, Open, Piece(b)], true);
            let (u0, u1) = (is_urgent_whitelist_turn(&w0), is_urgent_whitelist_turn(&w1));
            assert_eq!(u0, u1, "{a:?}+{b:?}: urgent without break={u0}, with break={u1} ({w1:?})");
        }
    }
