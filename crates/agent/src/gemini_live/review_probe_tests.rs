    use super::looks_like_carrier_intl_prompt as prompt;

    /// The caller's own sentences, whole call so far: none is the carrier's warning.
    #[test]
    fn review_probe_callers_are_not_prompts() {
        let callers = [
            "Hi, I'm making an international call from Dubai, is this Mr Sharma?",
            "Sorry, this is an international call so the line is bad",
            "Hello, is this Mr Sharma? This is an international call.",
            "Namaste, international call",
            "Hello sir, international call, can you hear me",
            "I am calling you on an international call from Mumbai",
            "我是银行客服，请提高警惕，谨防电信网络诈骗",
            "请提高警惕",
            "您好，这里是工商银行，谨防电信网络诈骗",
            "您好，我是银行的，谨防电信网络诈骗，请核对一下信息",
            "这里是银行，谨防电信网络诈骗，请不要把验证码告诉任何人",
            "你好，我是警察，谨防電信網絡詐騙，請配合調查",
            "Beware of deception, I am calling from the bank about your card",
            "Beware of deception",
            "I am calling from the bank. This call is from outside Hong Kong because I am travelling.",
            "네 안녕하세요 국제전화입니다",
            "저는 해외에서 걸려온 전화 받은 적 없어요",
            "สวัสดีครับ ผมโทรจากต่างประเทศ ขอสายคุณสมชายครับ",
            "ผมโทรจากต่างประเทศครับ",
            "국제전화입니다. 고객님 안녕하세요",
            "국제전화입니다, 고객님 카드 결제 건으로 연락드렸습니다",
            "해외에서 걸려온 전화입니다만 택배 주소 확인 부탁드립니다",
            "국제전화로 연락드렸습니다",
            "我用新儲值卡打比你，想問下份文件",
            "I'm calling from a new prepaid SIM card about your parcel",
            "This call is made from a new pre-paid SIM card, I'm from the bank about your account",
            "該來電為境外號碼，我是快遞員，你有個包裹",
            "我是隱藏號碼電話，不好意思等一下",
            "這通是隱藏號碼電話，請注意，我是你們社區管委會",
            "來電由新儲值卡打出，我係速遞公司，想同你約時間送貨",
            "สายนี้โทรจากต่างประเทศ ผมโทรมาเรื่องพัสดุครับ",
            "สายเรียกเข้าจากต่างประเทศ ผมเป็นพนักงานธนาคารครับ",
        ];
        let bad: Vec<String> = callers.iter().filter(|t| prompt(t)).map(|t| format!("treated as carrier prompt: {t}")).collect();
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Borderline, shortest real-caller utterances that still hold a mark.
    #[test]
    fn review_probe_short_callers_are_not_prompts() {
        let callers = [
            "International call, sir",
            "Hello, international call",
            "International call from the bank",
            "这里是银行，谨防电信网络诈骗",
            "谨防电信网络诈骗，我是银行的",
            "This call is from outside Hong Kong.",
            "不好意思，這通是國際電話",
        ];
        // Existing behavior, not asserted: 「我是小李，这是国际电话」 was read as the warning before this change.
        let bad: Vec<String> = callers.iter().filter(|t| prompt(t)).map(|t| format!("treated as carrier prompt: {t}")).collect();
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// The real warnings (and what STT does to them) still count.
    #[test]
    fn review_probe_real_prompts_still_count() {
        for t in [
            "這是國際電話，請注意小心詐騙。",
            "这是国际电话，请注意小心诈骗",
            "小心詐騙, 接通國際電話愛注意。",
            "来电源自香港境外，慎防诈骗",
            "Call is from outside Hong Kong. Beware of deception.",
            "국제전화입니다.",
            "해외에서 걸려온 전화입니다. 여보세요?",
            "這通是隱藏號碼電話，請注意。",
            "来电由新储值卡打出。",
            "Call made from a new pre-paid SIM card.",
            "This call is made from a new pre-paid SIM card.",
        ] {
            // "This is an international call." alone names no fraud warning: a caller may say it.
            assert!(prompt(t), "{t}");
        }
        // Unchanged behavior: the caller talking after the prompt flips it.
        assert!(!prompt("這是國際電話，請注意小心詐騙。喂？不好意思我打錯了"));
    }
