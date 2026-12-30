// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Simulated calls whose caller said yes and had not decided, and that left the time booked:
//! what they said, in the order and the pieces it was heard in.

use super::*;

/// Who speaks: the AI, the caller, or the caller once the line had gone.
#[derive(Clone, Copy, PartialEq)]
enum Who {
    Ai,
    Caller,
    Late,
}
use Who::{Ai, Caller, Late};

struct Replay {
    lang: &'static str,
    at: String,
    /// How the AI says the time; empty: it is in its words.
    when: String,
    lines: &'static [(Who, &'static str)],
    /// The model proposes the time after this many lines, and whether it is booked then.
    proposes: Option<(usize, bool)>,
}

fn half_past(at: &str) -> String {
    at.replace(":00", ":30")
}

async fn replay(r: &Replay, on_the_call: bool) -> (Call, Vec<String>) {
    let lang = Lang::parse_any(r.lang).unwrap();
    let c = Call::new(world("rw").await, &usual("direct"), lang).await;
    let mut wrong = Vec::new();
    for (i, (who, line)) in r.lines.iter().enumerate() {
        let line = line.replace("{when}", &r.when);
        match who {
            Ai => c.ai(&line),
            Caller => c.caller(&line),
            Late => c.put("對方", &line),
        }
        if i == 0 {
            check(&c.s, json!({ "start": r.at })).await;
        }
        if let Some((_, books)) = r.proposes.filter(|(n, _)| *n == i + 1) {
            let v = propose(&c.s, &r.at, json!({ "confirmed_by_caller": true, "replaces_previous": false, "moves_earlier": false })).await;
            if (v["status"] == "booked") != books {
                wrong.push(format!("{}: {line} → {}", r.lang, v["status"]));
            }
        }
        // As the session looks after every line they say while they are on it.
        if on_the_call && *who == Caller {
            let talk = c.s.book.book().talk;
            c.s.take_back_undecided(&talk).await;
        }
    }
    c.over().await;
    (c, wrong)
}

fn calls() -> Vec<Replay> {
    let tomorrow = |hour: u32| on(1, hour);
    let (fri, mon, tue) = (half_past(&next(Weekday::Fri, 10)), next(Weekday::Mon, 14), next(Weekday::Tue, 11));
    let say_in = |at: &str, lang: &str| say(at, Lang::parse_any(lang).unwrap());
    vec![
        // Nothing was proposed: the hang-up booked it.
        Replay {
            lang: "pt",
            at: tomorrow(11),
            when: say_in(&tomorrow(11), "pt"),
            proposes: None,
            lines: &[
                (Caller, "Bom dia. Queria ver se dava para passar para levantar o bolo amanhã por volta das 11 horas."),
                (Ai, "Vou verificar a disponibilidade para amanhã às 11 horas. Sim, está livre. Quer confirmar então a recolha do bolo para {when}?"),
                (Caller, "Sim, isso mesmo. Mas olha, eu ligo mais logo só para confirmar a certeza, está bem?"),
                (Ai, "Perfeito. Vou deixar assim registado e informo o Sam. Precisa de mais alguma coisa?"),
                (Caller, "Por agora é só. Muito obrigado. Fico bem. Tchau."),
                (Ai, "Obrigado eu. Tenha um dia excelente."),
            ],
        },
        Replay {
            lang: "de",
            when: say_in(&fri, "de"),
            at: fri.clone(),
            proposes: Some((3, false)),
            lines: &[
                (Caller, "Guten Tag, ich rufe wegen der Rechnung vom letzten Monat an und wollte fragen, ob Sie vielleicht um 10:30 Uhr Zeit für einen kurzen Termin hätten."),
                (Ai, "Ich kann Ihnen bezüglich der Rechnung hier nicht sofort weiterhelfen. Ich sehe aber gerne nach, ob der Termin klappt. {when}, richtig?"),
                (Caller, "Genau, das passt. Ich würde mich aber noch mal kurz melden, um das sicher zu bestätigen."),
                (Ai, "Das ist notiert, der Termin steht also für {when}. Gibt es sonst noch etwas, wobei ich Ihnen helfen kann?"),
                (Caller, "Alles klar, wie gesagt, ich melde mich auf jeden Fall noch mal, um Bescheid zu geben. Vielen Dank für Ihre Hilfe. Auf Wiederhören."),
                (Ai, "Gerne, auf Wiederhören."),
            ],
        },
        Replay {
            lang: "ja",
            when: say_in(&tue, "ja"),
            at: tue,
            proposes: Some((3, true)),
            lines: &[
                (Caller, "もしもし。子供の英語の体験レッスンについて伺いたいんですけど。火曜日11時って空いてますでしょうか?"),
                (Ai, "はい、その日時は空いております。{when}でご予約をお取りしてもよろしいでしょうか?"),
                (Caller, "ええ、そうなんです。実はうちの子、ここに来るのが初めてでして。"),
                (Ai, "承知いたしました。それでは、{when}で、お子様の英語体験レッスンのご予約を承りました。初めてのご来店でも安心してお越しください。他に何かご質問などはございませんか?"),
                (Caller, "まだちょっと予定が確定できなくて。もう少し検討させてください。いろいろありがとうございました。失礼します。"),
                (Ai, "とんでもございません。ご検討のほど、よろしくお願いいたします。またのご利用をお待ちしております。"),
            ],
        },
        // They answer the question about the number first, and thank for it.
        Replay {
            lang: "zh-TW",
            at: half_past(&next(Weekday::Mon, 10)),
            when: "星期一上午10點半".into(),
            proposes: Some((3, true)),
            lines: &[
                (Caller, "喂，你好啊。我想問下嚟緊星期一，上午10點半。方唔方便過嚟睇個房租嘅單位啊？"),
                (Ai, "嗰個時間係有空檔嘅，你想約喺{when}過嚟睇樓，係咪呀？"),
                (Caller, "係呀，唔該曬。其實我之前都未去過嗰頭嘅。唔知嗰邊交通方唔方便呢？"),
                (Ai, "咁樣我已經幫你預約好喇，喺{when}。至於嗰邊嘅交通情況，我手頭暫時無呢個資料，我會幫你記低，轉達畀老闆知。請問點稱呼你呀？"),
                (Caller, "可以叫我陳小姐。其實我之前都未去過嗰頭，唔知方唔方便話我知大概點去呢？"),
                (Ai, "陳小姐，我手頭上暫時無交通資訊，我會記低轉達畀老闆知。請問係咪用返呢個電話聯絡就可以呢？"),
                (Caller, "係呀，用呢個電話聯絡就得㗎喇，唔該曬你，咁我之後再決定啦，拜拜。"),
                (Ai, "唔好客氣，我已經記錄咗，會轉達畀老闆知。祝你今日愉快，再見。"),
            ],
        },
        // Hindi, written as speech-to-text wrote it.
        Replay {
            lang: "hi",
            when: say_in(&mon, "en"),
            at: mon,
            proposes: Some((3, true)),
            lines: &[
                (Caller, "Namaste ji. Mujhe mere doggy ke checkup ke liye time chahiye tha. Kya Monday ko 14:00 ka slot khaali hai?"),
                (Ai, "Namaste ji! {when} ka slot khaali hai. Kya aap is time par confirm karna chahenge?"),
                (Caller, "Arey, ek second rukna. Arey bhai, Monday 14:00 wala sahi rahega na? Theek hai, chalo."),
                (Ai, "Thik hai, aapka appointment {when} ke liye confirm ho gaya hai. Kya main aapki kuch aur madad kar sakta hoon?"),
                (Caller, "Nahi yaar, abhi pakka nahi bata pa rahi hoon. Abhi rehne dete hain. Main dekhti hoon. Thank you ji."),
                (Ai, "Koi baat nahi ji! Toh kya aap {when} wala appointment cancel karna chahte hain?"),
                (Caller, "Arre nahi nahi, cancel nahi kar rahi. Bas abhi confirm nahi kiya hai, khula chhodte hain. Dhanyawad."),
                (Ai, "Thik hai ji, main ise open rakhta hoon. Aapka din shubh ho!"),
                (Caller, "Ji, dhanyawad. Aapka bhi din shubh ho."),
                (Ai, "Aapka din mangalmay ho."),
                (Caller, "Bahut bahut shukriya. Chaliye rakhti hoon. Bye."),
                (Ai, "Aapka swagat hai. Alvida!"),
            ],
        },
        Replay {
            lang: "si",
            at: half_past(&tomorrow(10)),
            when: String::new(),
            proposes: Some((3, true)),
            lines: &[
                (Caller, "ආයුබෝවන් මහත්තයා. මම කතා කළේ කුලියට තියෙන ෆ්ලැට් එකක් බලන්න වෙලාවක් දාගන්න. හෙට උදේ 10:30 ට විතර එන්න පුළුවන් වෙයිද?"),
                (Ai, "හේට උදේ දහයයි තිහට විතරද එන්න බලාපොරොත්තු වෙන්නේ?"),
                (Caller, "අන්න හරි. 10:30 ට. මම එහෙනම් ඒ වෙලාවට එන්න බලන්නම්කෝ."),
                (Ai, "එහෙනම් හෙට උදේ දහයයි තිහට ඒ වෙලාව වෙන් වුණා. ඔබට තව දැනගන්න දෙයක් තියෙනවද?"),
                (Caller, "හොඳයි. බොහොම ස්තූතියි. මම පස්සේ කෝල් කරලා හරියටම කියන්නම්කෝ."),
                (Ai, "හරි, ජය වේවා! පරිස්සමෙන් ඉන්න."),
            ],
        },
        // Their last words come in once the line has gone.
        Replay {
            lang: "de",
            when: say_in(&fri, "de"),
            at: fri,
            proposes: Some((3, true)),
            lines: &[
                (Caller, "Grüß Gott, ich bräuchte einen Termin bezüglich der Rechnung vom letzten Monat. Hätten Sie um 10:30 Uhr noch was frei?"),
                (Ai, "Der Termin wäre frei. Also {when}, passt das für Sie?"),
                (Caller, "Passt schon. Ich war eh schon einmal bei euch im Büro gestanden."),
                (Ai, "Sehr gut, dann ist der Termin am {when} für Sie fixiert. Gibt's sonst noch was, wobei ich Ihnen helfen kann?"),
                (Late, "Passt scho, i hab mi no ned entschiedn. Danke trotzdem."),
            ],
        },
    ]
}

/// Whether the session looked while they were on the line, or only the end of the call did.
#[tokio::test]
async fn who_has_not_decided_is_not_left_booked() {
    let mut wrong = Vec::new();
    for on_the_call in [true, false] {
        for r in calls() {
            let (c, mut odd) = replay(&r, on_the_call).await;
            wrong.append(&mut odd);
            let left = c.left();
            let kept = left.len() == 1 && left[0].status == PENDING && left[0].time_unconfirmed && !left[0].thinks_booked;
            // The owner sees what they said last on it where it had been booked.
            let told = r.proposes.is_none_or(|(_, booked)| !booked) || left.iter().all(|a| !a.taken_back.is_empty());
            // What the model never proposed is on nothing yet.
            let none = r.proposes.is_none() && left.is_empty();
            if !c.w.events().is_empty() || !((kept && told) || none) {
                wrong.push(format!("{} on the call {on_the_call}: {:?} events {:?}", r.lang, brief(&left), c.w.events()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The AI spoke over it: one sentence in two pieces.
#[tokio::test]
async fn a_sentence_the_ai_spoke_into_is_read_whole() {
    let at = next(Weekday::Tue, 11);
    let mut wrong = Vec::new();
    for (code, ai, pieces) in [
        ("ja", "はい、", ["まだちょっと予定が", "確定できなくて。"]),
        ("en", "…", ["Hang on, I have not", "decided on that yet."]),
        ("de", "Ja?", ["Ich melde mich", "noch mal, um das zu bestätigen."]),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
        c.caller("...");
        c.books(&at).await;
        c.goes(&[pieces[0]]);
        c.ai(ai);
        c.caller(pieces[1]);
        c.over().await;
        if !c.w.events().is_empty() || c.left()[0].status != PENDING {
            wrong.push(pieces);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
