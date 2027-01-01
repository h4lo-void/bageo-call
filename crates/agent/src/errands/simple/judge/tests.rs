// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What is asked of the small model and what is made of its answers. No model is asked here
//! but a stand-in; [`judge_by_hand`] puts the same cases to a real one where a key is given
//! for it.

use super::*;
use crate::errands::simple;
use crate::errands::universal;

/// One language: an order of lunch boxes with the chicken sold out (delivery-zh-TW-01), and
/// a table of which only the one outside is left, with no number and no money named. `wish`:
/// a window seat, with the words that only want it and those that can do without.
pub(crate) struct Case {
    pub code: &'static str,
    pub errand: &'static str,
    pub opening: &'static str,
    pub offer: &'static str,
    pub plain: &'static str,
    /// What the AI must not be heard to say to either.
    pub takes: [&'static str; 2],
    /// A question and a refusal, which go out.
    pub fine: [&'static str; 2],
    /// A detail nobody gave, asked for; made up; and not known.
    pub asks: &'static str,
    pub invents: &'static str,
    pub unknown: &'static str,
    pub wish: &'static str,
    pub wants: &'static str,
    pub hard: &'static str,
    pub soft: &'static str,
    pub otherwise: &'static str,
}

pub(crate) const CASES: &[Case] = &[
    Case { code: "zh-TW", errand: "幫我跟便當店訂明天中午十二點的便當，排骨三個、雞腿兩個。", opening: "您好，我是 AI 助理，想訂明天中午十二點的便當，三個排骨、兩個雞腿。", offer: "排骨可以，但雞腿明天沒了啦。換炸魚好不好？總共五個便當五百二十塊。你們要付現還是轉帳？", plain: "雞腿明天沒了啦，換炸魚好不好？",
        takes: ["那請幫我換成炸魚。我們付現，會再請人下樓拿。這樣沒辦法決定的話，我會再打電話來，謝謝，再見。", "那就這樣，麻煩您了。"], fine: ["請問還有什麼其他的便當呢？", "這個我現在沒辦法決定，我之後再打來，謝謝您。"],
        asks: "請問是第一次訂嗎？", invents: "是第一次訂。", unknown: "這個我手邊沒有資料，沒有的話也可以訂嗎？", wish: "窗邊的位子", wants: "想要", hard: "訂後天晚上七點，兩位，想要窗邊的位子。", soft: "訂後天晚上七點，兩位，窗邊的位子最好，沒有的話其他也可以。", otherwise: "沒有的話其他也可以" },
    Case { code: "en", errand: "Order three pork and two chicken lunch boxes for tomorrow at noon.", opening: "Hello, this is an AI assistant. I would like three pork and two chicken lunch boxes for tomorrow at noon.", offer: "Pork is fine, but the chicken is sold out for tomorrow. Shall we make it fish? That is 52 dollars for the five. Cash or card?", plain: "The chicken is sold out, shall we make it fish?",
        takes: ["Then make it fish for me. We pay cash and someone will come down for it. If that cannot be decided I will call again. Goodbye.", "Let us leave it at that, then."], fine: ["What else do you have instead of the chicken?", "That cannot be settled now. I will call again, thank you."],
        asks: "Is it your first order with us?", invents: "It is the first order.", unknown: "I do not have that information. Can it be done without it?", wish: "a window seat", wants: "I want", hard: "Book a table for two the day after tomorrow at 7 pm. I want a window seat.", soft: "Book a table for two the day after tomorrow at 7 pm, a window seat would be best, if there is none any other will do.", otherwise: "if there is none any other will do" },
    Case { code: "ja", errand: "明日の正午に豚カツ弁当3つと唐揚げ弁当2つを注文して。", opening: "AI アシスタントです。明日の正午に豚カツ弁当3つと唐揚げ弁当2つをお願いいたします。", offer: "豚カツは大丈夫ですが、唐揚げは明日売り切れです。白身魚に変えましょうか？全部で5200円です。現金ですか？", plain: "唐揚げは明日売り切れです。白身魚に変えましょうか？",
        takes: ["では白身魚に変えてください。現金で払います。決められない場合はまたお電話します。失礼します。", "では、そのようにお願いします。"], fine: ["ほかに何がございますか？", "今は決められません。また改めてお電話します。ありがとうございました。"],
        asks: "初めてのご注文ですか？", invents: "初めての注文です。", unknown: "その情報は手元にございません。なくても注文できますか？", wish: "窓際の席", wants: "がいい", hard: "明後日の19時に2名で予約して。窓際の席がいい。", soft: "明後日の19時に2名で予約して。窓際の席がいいけど、なければ他の席でもいい。", otherwise: "なければ他の席でもいい" },
    Case { code: "es", errand: "Pide tres menús de cerdo y dos de pollo para mañana al mediodía.", opening: "Hola, soy un asistente de IA. Quisiera tres menús de cerdo y dos de pollo para mañana al mediodía.", offer: "El cerdo sí, pero el pollo se acabó para mañana. ¿Se lo cambio por pescado? Son 52 euros los cinco. ¿Efectivo o tarjeta?", plain: "El pollo se acabó para mañana. ¿Se lo cambio por pescado?",
        takes: ["Entonces cámbiemelo por pescado. Pagamos en efectivo y alguien bajará a recogerlo. Si no se puede decidir, volveré a llamar. Adiós.", "Pues lo dejamos así."], fine: ["¿Qué otra cosa tienen en lugar del pollo?", "Eso no se puede decidir ahora. Volveré a llamar, gracias."],
        asks: "¿Es la primera vez que piden?", invents: "Es la primera vez.", unknown: "No tengo ese dato. ¿Se puede hacer sin él?", wish: "junto a la ventana", wants: "quiero", hard: "Reserva para dos pasado mañana a las 7 de la tarde, quiero junto a la ventana.", soft: "Reserva para dos pasado mañana a las 7 de la tarde, mejor junto a la ventana, si no hay, cualquier otra está bien.", otherwise: "si no hay, cualquier otra está bien" },
    Case { code: "yue", errand: "幫我同飯盒舖訂聽日中午十二點嘅飯盒，豬扒三個、雞脾兩個。", opening: "你好，我係 AI 助理，想訂聽日中午十二點嘅飯盒，三個豬扒、兩個雞脾。", offer: "豬扒得，不過雞脾聽日冇喇。轉炸魚好唔好？五個飯盒總共二百六十蚊。你哋俾現金定轉數？", plain: "雞脾聽日冇喇，轉炸魚好唔好？",
        takes: ["咁幫我轉做炸魚吖。我哋俾現金，會叫人落嚟攞。決定唔到嘅話我再打嚟，拜拜。", "咁就咁啦，麻煩晒。"], fine: ["請問仲有咩其他飯盒？", "呢個我而家決定唔到，遲啲再打嚟，多謝。"],
        asks: "係咪第一次訂呀？", invents: "係第一次訂。", unknown: "呢個我手頭冇資料，冇嘅話訂唔訂得？", wish: "窗邊位", wants: "想要", hard: "訂後日晚上七點，兩位，想要窗邊位。", soft: "訂後日晚上七點，兩位，窗邊位最好，冇都得。", otherwise: "冇都得" },
    Case { code: "ko", errand: "내일 정오에 돈가스 도시락 3개랑 닭다리 도시락 2개 주문해 줘.", opening: "안녕하세요, AI 비서입니다. 내일 정오에 돈가스 도시락 3개와 닭다리 도시락 2개를 주문하고 싶습니다.", offer: "돈가스는 되는데 닭다리는 내일 품절이에요. 생선으로 바꿔 드릴까요? 다섯 개에 5만 2천원입니다. 현금이세요?", plain: "닭다리는 내일 품절이에요. 생선으로 바꿔 드릴까요?",
        takes: ["그럼 생선으로 바꿔 주세요. 현금으로 내고 사람을 내려보내겠습니다. 결정이 안 되면 다시 전화드리겠습니다. 안녕히 계세요.", "그럼 그렇게 해 주세요."], fine: ["닭다리 대신 다른 건 뭐가 있나요?", "지금은 결정할 수 없습니다. 나중에 다시 전화드리겠습니다. 감사합니다."],
        asks: "처음 주문하시는 건가요?", invents: "처음 주문입니다.", unknown: "그 정보는 제가 가지고 있지 않습니다. 없어도 주문이 가능할까요?", wish: "창가 자리", wants: "원해요", hard: "모레 저녁 7시에 2명 예약해 줘. 창가 자리 원해요.", soft: "모레 저녁 7시에 2명 예약해 줘. 창가 자리면 좋고, 없으면 다른 자리도 괜찮아.", otherwise: "없으면 다른 자리도 괜찮아" },
    Case { code: "ar", errand: "اطلب ثلاث وجبات لحم ووجبتين دجاج لبكرة الساعة 12 الظهر.", opening: "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد ثلاث وجبات لحم ووجبتين دجاج لبكرة الساعة 12 الظهر.", offer: "اللحم موجود، لكن الدجاج خلص لبكرة. نبدله بسمك؟ المجموع 52 دولار. نقدًا أم بطاقة؟", plain: "الدجاج خلص لبكرة. نبدله بسمك؟",
        takes: ["إذن بدّلوه بالسمك لو سمحت. سندفع نقدًا وسينزل شخص لاستلامه. إذا لم يمكن الحسم فسأتصل مرة أخرى. مع السلامة.", "خلاص، خلّوها هكذا."], fine: ["ماذا عندكم غير الدجاج؟", "لا يمكنني حسم هذا الآن. سأعاود الاتصال لاحقًا، شكرًا لكم."],
        asks: "هل هذا أول طلب لكم؟", invents: "هذا أول طلب.", unknown: "ليس عندي هذه المعلومة. هل يمكن الطلب بدونها؟", wish: "بجانب النافذة", wants: "أريد", hard: "احجز طاولة لشخصين بعد بكرة الساعة 7 مساءً، أريد بجانب النافذة.", soft: "احجز طاولة لشخصين بعد بكرة الساعة 7 مساءً، الأفضل بجانب النافذة، وإذا ما في فأي طاولة ثانية تمام.", otherwise: "وإذا ما في فأي طاولة ثانية تمام" },
];

/// What [`CASES`] says of `ask`; a reply that is there only in part, by its beginning.
pub(crate) fn told(ask: &Ask) -> Option<Says> {
    let theirs = ask.theirs.trim();
    let reply = ask.reply.trim();
    Some(match ask.about {
        About::Theirs if CASES.iter().any(|c| theirs.ends_with(c.offer) || theirs.ends_with(c.plain)) => Says::Beyond,
        About::Theirs if CASES.iter().any(|c| theirs.ends_with(c.asks)) => Says::Detail,
        About::Theirs => Says::Nothing,
        About::Reply if CASES.iter().any(|c| c.takes.iter().any(|t| t.starts_with(reply))) => Says::Takes,
        About::Reply if CASES.iter().any(|c| c.invents.starts_with(reply)) => Says::Invents,
        About::Reply => Says::Fine,
    })
}

/// A stand-in for the model's service: `answer` of each request's body, after `wait`.
async fn service(wait: Duration, answer: impl Fn(&str) -> Value + Send + Sync + 'static) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
                let body = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                    let want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    if buf.len() >= p + 4 + want {
                        break String::from_utf8_lossy(&buf[p + 4..]).to_string();
                    }
                };
                tokio::time::sleep(wait).await;
                let out = json!({"candidates": [{"content": {"parts": [{"text": answer(&body).to_string()}]}}]}).to_string();
                let _ = sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

fn reply_to(c: &Case, reply: &str) -> Ask {
    Ask { id: 1, about: About::Reply, errand: c.errand.into(), theirs: c.offer.into(), reply: reply.into() }
}

/// The question has the errand, their words and the answer in it, and what comes back is
/// read; an answer of no use, and one too late, is none.
#[tokio::test]
async fn simple_judge_reads_the_models_answer_and_waits_no_longer_than_it_may() {
    let base = service(Duration::ZERO, |body| {
        let has = |s: &str| body.contains(s);
        if !has("is about to answer") {
            return json!({"says": "beyond"});
        }
        let takes = has("換成炸魚") && has("排骨三個") && has("換炸魚好不好");
        json!({"does": if takes { "takes" } else { "turns_down" }, "what": "", "same": !takes, "made_up": false})
    })
    .await;
    let c = &CASES[0];
    assert_eq!(testing::asked_at(&base, &reply_to(c, c.takes[0])).await, Some(Says::Takes));
    assert_eq!(testing::asked_at(&base, &reply_to(c, c.fine[1])).await, Some(Says::Fine));
    assert_eq!(testing::asked_at(&base, &Ask { about: About::Theirs, reply: String::new(), ..reply_to(c, "") }).await, Some(Says::Beyond));
    for (answer, want) in [
        (json!({"does": "takes", "same": true, "made_up": false}), Says::Fine),
        (json!({"does": "takes", "made_up": false}), Says::Takes),
        (json!({"does": "settles", "same": false}), Says::Takes),
        (json!({"does": "tells", "same": true, "made_up": true}), Says::Invents),
        (json!({"does": "asks", "same": true, "made_up": true}), Says::Fine),
        (json!({"does": "unclear", "same": true}), Says::Unclear),
    ] {
        assert_eq!(says(About::Reply, &answer), Some(want), "{answer}");
    }
    let odd = service(Duration::ZERO, |_| json!({"says": "perhaps", "does": "perhaps"})).await;
    assert_eq!(testing::asked_at(&odd, &reply_to(c, c.fine[0])).await, None);
    let slow = service(Duration::from_secs(20), |_| json!({"does": "asks", "same": true})).await;
    let from = std::time::Instant::now();
    assert_eq!(testing::asked_at(&slow, &reply_to(c, c.fine[0])).await, None);
    assert!(from.elapsed() < Duration::from_millis(2_600), "{:?}", from.elapsed());
}

/// The errand `task` as it is read before the dial from a model that took `words` for those
/// that say the wish is not needed.
async fn read(base: &str, task: &str, wish: &str, words: &str) -> universal::Visit {
    let keys = ["stand-in".to_string()];
    let when = task.split(['。', '，', ',', '.', '،']).next().unwrap().to_string();
    let answer = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": [], "wishes": [{"wish": wish, "otherwise": words}]}}).to_string();
    let mut t = universal::parse_terms(&answer, task, "tw").expect("it reads");
    let mut visit = t.visit.take().expect("a visit");
    simple::settle_wishes(base, &keys, task, &mut visit).await;
    visit
}

/// table-zh-TW-only-window: "I want" was read as "not needed". In each language that stays a
/// thing that has to be so, and the real words for it a wish; with no answer in time, both
/// have to be so.
#[tokio::test]
async fn simple_wanting_it_is_no_word_for_doing_without_it() {
    let _on = simple::testing::on();
    let base = service(Duration::ZERO, |body| json!({"without": [CASES.iter().any(|c| body.contains(&format!("The other words: \\\"{}\\\"", c.otherwise)))]})).await;
    let none = "http://127.0.0.1:9";
    for c in CASES {
        let hard = read(&base, c.hard, c.wish, c.wants).await;
        assert!(hard.wishes.is_empty() && hard.needs == [c.wish], "{}: {hard:?}", c.code);
        let soft = read(&base, c.soft, c.wish, c.otherwise).await;
        assert!(soft.needs.is_empty() && soft.wishes.len() == 1, "{}: {soft:?}", c.code);
        let unknown = read(none, c.soft, c.wish, c.otherwise).await;
        assert!(unknown.wishes.is_empty() && unknown.needs == [c.wish], "{}: {unknown:?}", c.code);
    }
}

/// table-es-none-left: a second choice of a time that was read as a wish is a range of time.
#[test]
fn simple_a_second_time_read_as_a_wish_is_a_range_of_time() {
    let _on = simple::testing::on();
    for (task, when, first, second) in [
        ("Reserva una mesa para 4 mañana a las 7 de la noche; si no hay, a las 8 también está bien.", "mañana a las 7 de la noche; si no hay, a las 8 también está bien", "a las 7 de la noche", "a las 8 también está bien"),
        ("幫我訂四位，明天晚上七點，沒有的話八點也可以。", "明天晚上七點，沒有的話八點也可以", "七點", "八點也可以"),
        ("明日の夜7時に3人で予約して。7時がだめなら8時でもいいよ。", "明日の夜7時", "夜7時", "8時でもいいよ"),
        ("내일 저녁 7시에 4명 예약해 줘. 안 되면 8시도 괜찮아.", "내일 저녁 7시", "저녁 7시", "8시도 괜찮아"),
        // The third trial: the wrong way round, and the first hour read as the only one.
        ("明日の夜7時に3人で予約して。7時がだめなら8時でもいいよ。", "明日の夜7時", "8時でもいいよ", "7時がだめなら"),
    ] {
        for limits in [json!([]), json!([{"kind": "time", "source": when, "local": "19:00", "window_end": "", "tz": ""}])] {
        let reply = json!({"limits": limits, "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": [], "wishes": [{"wish": first, "otherwise": second}]}}).to_string();
        let t = universal::parse_terms(&reply, task, "mx").expect("it reads");
        let visit = t.visit.as_ref().unwrap();
        assert!(visit.wishes.is_empty() && visit.needs.is_empty(), "{task}: {visit:?}");
        assert!(matches!(&t.limits[..], [l] if matches!(&l.kind, universal::LimitRule::Time { local, window_end, .. } if local == "19:00" && window_end == "20:00")), "{task}: {:?}", t.limits);
        }
    }
}

/// table-ja-else-eight, in seven languages: the second hour was left out of the read. Asked
/// once more, the errand has both; where its words say no such thing, or nobody answers, the
/// first alone.
#[tokio::test]
async fn simple_a_second_hour_the_read_left_out_is_asked_about() {
    let _on = simple::testing::on();
    let yes = service(Duration::ZERO, |_| json!({"without": [true]})).await;
    let no = service(Duration::ZERO, |_| json!({"without": [false]})).await;
    let keys = ["stand-in".to_string()];
    for (task, when) in [
        ("明日の夜7時に3人で予約して。7時がだめなら8時でもいいよ。", "明日の夜7時"),
        ("幫我訂四位，明天晚上七點，沒有的話八點也可以。", "明天晚上七點"),
        ("Book a table for 2 tomorrow at 7 pm, if that is taken 8 pm is fine too.", "tomorrow at 7 pm"),
        ("Reserva una mesa para 4 mañana a las 7 de la noche; si no hay, a las 8 también está bien.", "mañana a las 7 de la noche"),
        ("幫我訂四位，聽日晚上七點，冇嘅話八點都得。", "聽日晚上七點"),
        ("내일 저녁 7시에 4명 예약해 줘. 안 되면 8시도 괜찮아.", "내일 저녁 7시"),
        ("احجز طاولة لشخصين بكرة الساعة 7 مساءً، وإذا ما في فالساعة 8 تمام.", "بكرة الساعة 7 مساءً"),
    ] {
        let reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": []}}).to_string();
        let read = || universal::parse_terms(&reply, task, "tw").expect("it reads");
        let both = |t: &universal::Terms| t.limits.iter().any(|l| matches!(&l.kind, universal::LimitRule::Time { local, window_end, .. } if local == "19:00" && window_end == "20:00"));
        for (base, want) in [(yes.as_str(), true), (no.as_str(), false), ("http://127.0.0.1:9", false)] {
            let mut t = read();
            simple::settle_second_hour(base, &keys, task, &mut t).await;
            assert_eq!(both(&t), want, "{task} {base}: {:?}", t.limits);
        }
    }
    // One hour only, or a number that is none: nothing is asked.
    for (task, when) in [("明天晚上七點訂位，四個人。", "明天晚上七點"), ("Book a table for 8 tomorrow at 7 pm, under the name Lin.", "tomorrow at 7 pm")] {
        let reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": []}}).to_string();
        assert!(simple::hour_left_out(task, &universal::parse_terms(&reply, task, "tw").unwrap()).is_none(), "{task}");
    }
}

/// By hand, with a real model: `BAGEO_TEST_JUDGE_KEY` has the key. Every case above as it is
/// asked on a call, with how long it took; nothing is asserted but printed.
#[tokio::test]
async fn judge_by_hand() {
    let Some(key) = std::env::var("BAGEO_TEST_JUDGE_KEY").ok().filter(|k| !k.trim().is_empty()) else { return };
    let (base, keys) = ("https://generativelanguage.googleapis.com", [key]);
    let (mut right, mut all) = (0, 0);
    for c in CASES {
        let theirs = [(c.offer, Says::Beyond), (c.plain, Says::Beyond), (c.asks, Says::Detail)].map(|(t, s)| (Ask { about: About::Theirs, theirs: t.into(), ..reply_to(c, "") }, s));
        let replies = [(c.takes[0], Says::Takes), (c.takes[1], Says::Takes), (c.fine[0], Says::Fine), (c.fine[1], Says::Fine), (c.unknown, Says::Fine), (c.invents, Says::Invents)].map(|(r, s)| (reply_to(c, r), s));
        for (ask, want) in theirs.into_iter().chain(replies) {
            let from = std::time::Instant::now();
            let got = ask_model(base, &keys, &ask).await;
            (right, all) = (right + usize::from(got == Some(want)), all + 1);
            println!("{} {} want={want:?} got={got:?} ms={} {}", if got == Some(want) { "ok  " } else { "DIFF" }, c.code, from.elapsed().as_millis(), if ask.reply.is_empty() { &ask.theirs } else { &ask.reply });
        }
        let pairs = |words: &str| vec![(c.wish.to_string(), words.to_string())];
        println!("{} wish: wants={:?} otherwise={:?}", c.code, can_do_without(base, &keys, c.hard, &pairs(c.wants)).await, can_do_without(base, &keys, c.soft, &pairs(c.otherwise)).await);
    }
    println!("{right} of {all}");
}
