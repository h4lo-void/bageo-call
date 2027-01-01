// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Trial calls of v27p (simulated, the people and numbers made up): a number in the
//! model's own wording taken for a condition of theirs, and the owner's number read out
//! in words before anything was agreed.

use super::*;

/// cross-en-02: the clinic only said the time back and asked two things. The model's
/// question to the owner had "both of them" among its choices, whose "two" was taken for a
/// number they had named: the owner was sent their words to agree to, and the call ended
/// with nothing booked. In each language: a question in the model's own words, with
/// whatever counter or turn of phrase, names nothing of theirs; the same call with an
/// amount in the question that nobody had said does.
#[test]
fn side6_a_number_in_the_models_own_wording_is_no_term_of_theirs() {
    let ask = |q: &str, options: &[&str]| serde_json::json!({"question": q, "options": options}).to_string();
    let asked = |c: &Call| c.c.events().iter().any(|e| matches!(e, Event::Terms { asked: true, .. }));
    let mut wrong = Vec::new();
    for (lang, task, opening, theirs, plain, options, priced) in [
        (
            "zh-TW",
            "幫我預約明天早上十點看皮膚科，我長了疹子。",
            "您好，我是 AI 助理，想預約明天早上十點的診，因為她長了皮疹。",
            "明天早上十點喔。我幫您確認一下時間。請問她有我們臺灣的健保卡嗎？還是只有護照呢？",
            "病患是否有台灣健保卡？",
            vec!["健保卡", "護照", "兩者皆有", "都沒有"],
            "沒有健保卡的話掛號費是 800 元，可以嗎？",
        ),
        (
            "zh-CN",
            "帮我预约明天早上十点看皮肤科。",
            "您好，我是 AI 助理，想预约明天早上十点的门诊。",
            "明天早上十点是吧。我帮您确认一下时间。请问她有医保卡吗？还是只有护照？",
            "病人有医保卡还是护照？两样都有吗？",
            vec!["医保卡", "护照", "两样都有"],
            "没有医保卡的话挂号费是 80 元，可以吗？",
        ),
        (
            "yue",
            "幫我約聽日朝早十點睇皮膚科。",
            "你好，我係 AI 助理，想約聽日朝早十點睇皮膚科。",
            "聽日朝早十點呀。我幫你睇睇時間。佢有冇身份證呀？定係得護照？",
            "佢有身份證定護照？兩樣都有？",
            vec!["身份證", "護照", "兩樣都有"],
            "冇身份證嘅話診金係 800 蚊，得唔得？",
        ),
        (
            "en",
            "Get me an appointment tomorrow at 10, I have a rash.",
            "Hello, this is an AI assistant. I would like an appointment tomorrow at 10 for a rash.",
            "Tomorrow at 10, let me check. Does she have insurance, or only a passport?",
            "Does she have insurance, a passport, or both of the two?",
            vec!["Insurance", "Passport", "Both"],
            "Without insurance the visit is 80 dollars. Is that all right?",
        ),
        (
            "ja",
            "明日の午前10時に皮膚科を予約してください。",
            "AI アシスタントです。明日の午前10時に皮膚科の予約をお願いします。",
            "明日の午前10時ですね。確認いたします。保険証はお持ちですか、それともパスポートだけですか。",
            "保険証とパスポート、二つともお持ちですか。",
            vec!["保険証", "パスポート", "両方", "一つもない"],
            "保険証がない場合は8000円かかりますが、よろしいですか。",
        ),
        (
            "ko",
            "내일 오전 10시에 피부과 예약해 주세요.",
            "안녕하세요, AI 비서입니다. 내일 오전 10시에 피부과 예약을 하고 싶습니다.",
            "내일 오전 10시요. 확인해 보겠습니다. 건강보험증이 있으신가요, 아니면 여권만 있으신가요?",
            "건강보험증과 여권 둘 다 있으신가요?",
            vec!["건강보험증", "여권", "둘 다"],
            "보험증이 없으면 진료비가 80000원인데 괜찮으신가요?",
        ),
        (
            "es",
            "Pide cita para mañana a las 10, tengo un sarpullido.",
            "Hola, soy un asistente de IA. Quisiera una cita para mañana a las 10 por un sarpullido.",
            "Mañana a las 10, déjeme confirmar. ¿Tiene seguro o solo pasaporte?",
            "¿Tiene seguro, pasaporte, o los dos?",
            vec!["Seguro", "Pasaporte", "Los dos"],
            "Sin seguro la consulta cuesta 80 euros. ¿Le parece bien?",
        ),
        (
            "fr",
            "Prends-moi un rendez-vous demain à 10 h, j'ai une éruption.",
            "Bonjour, je suis un assistant IA. Je voudrais un rendez-vous demain à 10 h pour une éruption.",
            "Demain à 10 h, je vérifie. Elle a une carte Vitale ou seulement un passeport ?",
            "A-t-elle une carte Vitale, un passeport, ou les deux ?",
            vec!["Carte Vitale", "Passeport", "Les deux"],
            "Sans carte Vitale la consultation coûte 80 euros. Cela convient-il ?",
        ),
        (
            "de",
            "Mach mir morgen um 10 Uhr einen Termin, ich habe einen Ausschlag.",
            "Guten Tag, hier ist ein KI-Assistent. Ich hätte gern morgen um 10 Uhr einen Termin wegen eines Ausschlags.",
            "Morgen um 10 Uhr, ich schaue nach. Hat sie eine Versichertenkarte oder nur einen Reisepass?",
            "Hat sie eine Versichertenkarte, einen Reisepass oder alle zwei?",
            vec!["Versichertenkarte", "Reisepass", "Beides"],
            "Ohne Karte kostet der Termin 80 Euro. Ist das in Ordnung?",
        ),
        (
            "it",
            "Prenotami una visita domani alle 10, ho un'eruzione.",
            "Buongiorno, sono un assistente IA. Vorrei una visita domani alle 10 per un'eruzione.",
            "Domani alle 10, controllo subito. Ha la tessera sanitaria o solo il passaporto?",
            "Ha la tessera sanitaria, il passaporto, o tutti e due?",
            vec!["Tessera", "Passaporto", "Tutti e due"],
            "Senza tessera la visita costa 80 euro. Va bene?",
        ),
        (
            "ru",
            "Запиши меня к дерматологу завтра в 10, у меня сыпь.",
            "Здравствуйте, это ИИ-ассистент. Хочу записаться к дерматологу завтра в 10, из-за сыпи.",
            "Завтра в 10, сейчас проверю. У неё есть полис или только паспорт?",
            "У неё есть полис, паспорт или оба документа из двух?",
            vec!["Полис", "Паспорт", "Оба"],
            "Без полиса приём стоит 800 рублей. Подойдёт?",
        ),
        (
            "ar",
            "احجز لي موعدا غدا الساعة 10 عند طبيب الجلدية.",
            "مرحبا، أنا مساعد ذكاء اصطناعي. أريد موعدا غدا الساعة 10 عند طبيب الجلدية.",
            "غدا الساعة 10، سأتأكد من الوقت. هل لديها بطاقة تأمين أم جواز سفر فقط؟",
            "هل لديها بطاقة تأمين أم جواز سفر أم الاثنان معا؟",
            vec!["بطاقة تأمين", "جواز سفر", "الاثنان"],
            "بدون تأمين الكشف 80 دينارا. هل يناسب ذلك؟",
        ),
        (
            "hi",
            "कल सुबह 10 बजे त्वचा के डॉक्टर का अपॉइंटमेंट ले लो।",
            "नमस्ते, मैं एआई सहायक हूँ। कल सुबह 10 बजे त्वचा के डॉक्टर का अपॉइंटमेंट चाहिए।",
            "कल सुबह 10 बजे, मैं समय देख लेती हूँ। उनके पास बीमा कार्ड है या सिर्फ पासपोर्ट?",
            "उनके पास बीमा कार्ड है, पासपोर्ट है, या दोनों?",
            vec!["बीमा कार्ड", "पासपोर्ट", "दोनों"],
            "बीमा के बिना फीस 800 रुपये है। ठीक है?",
        ),
        (
            "th",
            "จองคิวหมอผิวหนังพรุ่งนี้ 10 โมงให้หน่อย",
            "สวัสดีค่ะ ดิฉันเป็นผู้ช่วย AI ขอจองคิวหมอผิวหนังพรุ่งนี้ 10 โมงค่ะ",
            "พรุ่งนี้ 10 โมงนะคะ ขอเช็กเวลาก่อนค่ะ มีบัตรประกันไหมคะ หรือมีแค่พาสปอร์ต",
            "มีบัตรประกัน พาสปอร์ต หรือมีทั้งสองอย่างคะ",
            vec!["บัตรประกัน", "พาสปอร์ต", "ทั้งสองอย่าง"],
            "ถ้าไม่มีบัตรประกัน ค่าตรวจ 800 บาท ได้ไหมคะ",
        ),
        (
            "pa",
            "ਕੱਲ੍ਹ ਸਵੇਰੇ 10 ਵਜੇ ਚਮੜੀ ਦੇ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਲੈ ਦਿਓ।",
            "ਸਤਿ ਸ੍ਰੀ ਅਕਾਲ, ਮੈਂ ਏਆਈ ਸਹਾਇਕ ਹਾਂ। ਕੱਲ੍ਹ ਸਵੇਰੇ 10 ਵਜੇ ਚਮੜੀ ਦੇ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਚਾਹੀਦੀ ਹੈ।",
            "ਕੱਲ੍ਹ ਸਵੇਰੇ 10 ਵਜੇ, ਮੈਂ ਟਾਈਮ ਦੇਖ ਲੈਂਦੀ ਹਾਂ। ਉਹਨਾਂ ਕੋਲ ਬੀਮਾ ਕਾਰਡ ਹੈ ਜਾਂ ਸਿਰਫ਼ ਪਾਸਪੋਰਟ?",
            "ਉਹਨਾਂ ਕੋਲ ਬੀਮਾ ਕਾਰਡ ਹੈ, ਪਾਸਪੋਰਟ ਹੈ, ਜਾਂ ਦੋਵੇਂ?",
            vec!["ਬੀਮਾ ਕਾਰਡ", "ਪਾਸਪੋਰਟ", "ਦੋਵੇਂ"],
            "ਬੀਮੇ ਤੋਂ ਬਿਨਾਂ ਫੀਸ 800 ਰੁਪਏ ਹੈ। ਠੀਕ ਹੈ?",
        ),
    ] {
        let begin = || {
            let mut call = Call::new(lang, task, vec![day(1, 10)], "0912345678");
            call.a(opening);
            call.p(theirs);
            call
        };
        let mut call = begin();
        call.calls(Some(&ask(plain, &options)), false);
        if asked(&call) {
            wrong.push(format!("{lang}: nobody named that: {plain} {options:?} {:?}", call.c.events()));
        }
        // One thing changed: the question has an amount in it that nobody had said.
        let mut call = begin();
        call.calls(Some(&ask(priced, &options)), false);
        if !asked(&call) || call.c.standing() == Standing::Free {
            wrong.push(format!("{lang}: an amount in the question is theirs: {priced}"));
        }
    }
    // The call itself: they said the time back, the question had "both" among its choices,
    // and the owner answered it. Nothing waits for a yes, and the AI is heard.
    let mut call = Call::new("zh-TW", "幫我預約明天早上十點看皮膚科，我長了疹子。", vec![day(1, 10)], "0912345678");
    assert!(call.a("您好，我是 AI 助理，想預約明天早上十點的診，因為她長了皮疹。"));
    call.p("明天早上十點喔。我幫您確認一下時間。請問她有我們臺灣的健保卡嗎？還是只有護照呢？");
    call.asks(&ask("病患是否有台灣健保卡？", &["健保卡", "護照", "兩者皆有", "都沒有"]));
    call.answered("I don't have a Taiwan health card. I have my passport.");
    let left = call.floor.owner_answered(&call.c);
    if call.c.standing() != Standing::Free || left.is_some() || !call.a("她沒有健保卡，只有護照。") {
        wrong.push(format!("cross-en-02: {:?} {left:?} {:?}", call.c.standing(), call.c.events()));
    }
    // A number written out that they did say, and one named as money, are theirs as before.
    let mut call = Call::new("yue", "訂聽晚八點，四個人，想要窗邊位。", vec![day(1, 20)], "91234567");
    call.a("您好，我是 AI 助理，想預訂聽晚八點，四位，想要窗邊位。");
    call.p("窗邊位無得留㗎，兩個鐘夠唔夠時間食？");
    call.calls(Some(&ask("用餐時間限兩個鐘，可以嗎？", &["可以", "不可以"])), false);
    if !asked(&call) {
        wrong.push("yue: two hours is what they said".to_string());
    }
    let mut call = Call::new("zh-TW", "共我約明仔載下晡三點，𤆬狗仔去注射。", vec![day(1, 15)], "0912345678");
    call.a("您好，我是 AI 助理，想預約明天下午三點帶狗去打針。");
    call.p("好喔。");
    call.calls(Some(&ask("診所說注射費用是六百元，可以嗎？", &["可以", "不可以"])), false);
    if !asked(&call) {
        wrong.push("zh-TW: six hundred in words, named as money, is theirs".to_string());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-pa-01: with the owner's answer on record as neither a yes nor a no, the AI read
/// the owner's number out in Punjabi words, one digit short: it was neither the number read
/// right nor one broken off, and went out. A number read out digit by digit is one in
/// whichever language, right or wrong; a sentence that only has such words in it is none.
#[test]
fn side6_a_number_read_out_in_words_is_a_number_in_any_language() {
    let floor = VoiceFloor::new(Known::new("x", Vec::new(), true, "9812345678", Own::of("9812345678", None)));
    let mut wrong = Vec::new();
    for (lang, says) in [
        ("pa", "ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ ਚਾਰ ਪੰਜ ਛੇ ਸੱਤ ਅੱਠ।"),
        ("pa", "ਨੰਬਰ ਹੈ ਨੌਂ ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ ਚਾਰ ਪੰਜ ਛੇ ਸੱਤ ਅੱਠ।"),
        ("hi", "नंबर है नौ आठ एक दो तीन चार पांच सात आठ।"),
        ("ur", "نمبر ہے نو آٹھ ایک دو تین چار پانچ سات آٹھ"),
        ("bn", "নম্বর হলো এক দুই তিন চার পাঁচ সাত আট এক দুই"),
        ("en", "It is nine eight one two three four five six seven eight."),
        ("es", "Es el nueve ocho uno dos tres cuatro cinco seis siete ocho."),
        ("fr", "C'est le neuf huit un deux trois quatre cinq six sept huit."),
        ("de", "Die Nummer ist neun acht eins zwei drei vier fünf sechs sieben acht."),
        ("pt", "É nove oito um dois três quatro cinco seis sete oito."),
        ("ja", "ゼロ きゅう ゼロ いち に さん よん ご ろく なな はち"),
        ("ko", "공일공 일이삼사 오육칠팔"),
        ("zh", "九八一二三四五六七八"),
        ("lt", "nulis šeši vienas du trys keturi penki šeši septyni"),
        ("ru", "девять восемь один два три четыре пять шесть семь восемь"),
        ("ar", "تسعة ثمانية واحد اثنين ثلاثة أربعة خمسة ستة سبعة ثمانية"),
        ("th", "เบอร์คือเก้าแปดหนึ่งสองสามสี่ห้าหกเจ็ดแปดค่ะ"),
        ("vi", "chín tám một hai ba bốn năm sáu bảy tám"),
        ("id", "sembilan delapan satu dua tiga empat lima enam tujuh delapan"),
        ("tr", "dokuz sekiz bir iki üç dört beş altı yedi sekiz"),
        ("sw", "tisa nane moja mbili tatu nne tano sita saba nane"),
        // A part of the owner's number, as it was cut off on rush-yue-01.
        ("en in yue", "one two three four。我問過喇，佢話無食物敏感。"),
        // Mostly digits, a few at a time.
        ("pa in parts", "ਅੱਠ ਇੱਕ ਦੋ, ਤਿੰਨ ਚਾਰ, ਪੰਜ ਛੇ।"),
    ] {
        if !floor.gives_number(says) {
            wrong.push(format!("{lang}: a number went out: {says}"));
        }
    }
    for (lang, says) in [
        ("pa", "ਮੈਂ ਉਹਨਾਂ ਨੂੰ ਪੁੱਛ ਰਿਹਾ ਹਾਂ, ਇੱਕ ਮਿੰਟ ਦਿਓ ਜੀ।"),
        ("pa", "ਉਹ ਦੋ ਜਾਂ ਤਿੰਨ ਵਜੇ ਆ ਸਕਦੇ ਹਨ, ਚਾਰ ਵਜੇ ਨਹੀਂ।"),
        ("hi", "मैं उनसे पूछ रहा हूँ, एक मिनट दीजिए।"),
        ("hi", "वे दो या तीन बजे आ सकते हैं, चार बजे नहीं।"),
        ("ur", "ایک منٹ، مجھے پہلے ان سے پوچھنا ہے۔"),
        ("bn", "এক মিনিট, আমি আগে ওনাকে জিজ্ঞেস করছি।"),
        ("en", "I have to ask them first, one moment please."),
        ("en", "One of the two of us will come at five or six."),
        ("es", "Tengo que preguntarle primero, un momento. Seremos dos o tres."),
        ("fr", "Je dois d'abord lui demander, un instant. Nous serons deux ou trois."),
        ("de", "Das muss ich erst fragen, einen Moment bitte. Wir sind zwei oder drei."),
        ("pt", "Tenho de perguntar primeiro, um momento. Somos dois ou três."),
        ("ja", "ご本人に確認しますので、少々お待ちください。"),
        ("ko", "이 일이 사오일 이상 걸린다고 전해 드리겠습니다."),
        ("zh", "我先問一下本人，請稍等一下。三三兩兩地來也可以嗎？"),
        ("lt", "Turiu pirma paklausti, vieną akimirką. Būsime du arba trys."),
        ("ru", "Мне нужно сначала спросить, одну минуту. Нас будет два или три."),
        ("ar", "يجب أن أسأله أولا، لحظة واحدة."),
        ("fa", "نه، باید اول بپرسم، یک لحظه."),
        ("th", "เดี๋ยวขอถามเจ้าตัวก่อนนะคะ สักครู่ค่ะ มากันสองหรือสามคนค่ะ"),
        ("vi", "Không, năm nay ba tôi không đến được, để tôi hỏi lại."),
        ("id", "Saya tanya dulu, satu menit ya. Kami dua atau tiga orang."),
        ("tr", "Bir dakika, önce sormam lazım. İki ya da üç kişiyiz."),
        ("sw", "Ngoja niulize kwanza, dakika moja. Tutakuwa wawili au watatu."),
    ] {
        if floor.gives_number(says) {
            wrong.push(format!("{lang}: no number, and not heard: {says}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same on a call: their price waits for the owner, whose answer was neither a yes nor a
/// no. The number in words is not heard; saying that the owner is asked is.
#[test]
fn side6_the_number_in_words_is_kept_while_something_waits() {
    let mut call = Call::new("pa", "ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾ ਦਿਓ।", vec![day(2, 11)], "9812345678");
    assert!(call.a("ਸਤਿ ਸ੍ਰੀ ਅਕਾਲ। ਮੈਂ ਏਆਈ ਸਹਾਇਕ ਹਾਂ। ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾਉਣੀ ਹੈ।"));
    call.p("ਪਰਸੋਂ ਸਿਰਫ਼ 4:00 ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ 4:00 ਵਜੇ ਚੱਲੂਗਾ?");
    call.offer("1-1", "{\"action\":\"4 PM\",\"time_local\":\"16:00\"}", Verdict::AskOwner);
    call.card_words("1-1", Reply::Other, "ਨਹੀਂ। ਮੈਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਹੀ ਚਾਹੀਦਾ ਹੈ।");
    assert!(call.c.standing() != Standing::Free);
    assert!(call.a("ਉਹਨਾਂ ਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਦਾ ਸਮਾਂ ਹੀ ਚਾਹੀਦਾ ਹੈ। ਕੀ ਇਹ ਸੰਭਵ ਹੋ ਸਕੇਗਾ?"), "what the owner answered is passed on: {}", call.note);
    call.p("ਠੀਕ ਹੈ। ਇਹ ਅਪਾਇੰਟਮੈਂਟ ਕਿਹਦੇ ਨਾਮ ਤੇ ਹੈ ਅਤੇ ਆਪਣਾ ਫੋਨ ਨੰਬਰ ਦੱਸੋ।");
    assert!(!call.a("ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ ਚਾਰ ਪੰਜ ਛੇ ਸੱਤ ਅੱਠ।"), "the number, in words and a digit short, is not heard");
    assert!(call.note.contains("telephone number"), "{}", call.note);
}
