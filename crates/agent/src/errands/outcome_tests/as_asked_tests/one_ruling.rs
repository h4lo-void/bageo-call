// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The day and the hour that were put down are read once, and the result, its lines and the
//! entry for the calendar say the same of them. The calls follow simulated ones (dentist-fr,
//! car-es, closed-pt, other_time-zh-TW); names and numbers are made up.

use super::*;
use crate::errands::call_days;

/// The errand in two more languages, as [ROWS] has it: code, task, when, booked, later.
const MORE: &[(&str, &str, &str, &str, &str)] = &[
    ("id", "Buatkan janji dokter gigi besok jam 15.00.", "besok jam 15.00", "Baik, janji Anda sudah dicatat untuk besok jam 15.00. Sampai jumpa.", "Jam 15.00 sudah penuh, saya catat besok jam 16.30."),
    ("pl", "Umów wizytę u dentysty jutro o 15:00.", "jutro o 15:00", "Wizyta jest zapisana na jutro o 15:00. Do widzenia.", "O 15:00 nie ma miejsca, zapisałam jutro na 16:30."),
];

fn rows() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static str)> {
    ROWS.iter().map(|r| (r.code, r.task, r.when, r.booked, r.later)).chain(MORE.iter().copied()).collect()
}

fn on(y: i32, m: u32, d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// The days of the calls: tomorrow is the 1st of a new year, the 12th, the 1st of a new month.
fn eves() -> [chrono::NaiveDate; 4] {
    [on(2026, 12, 31), on(2027, 1, 11), on(2027, 1, 31), on(2027, 2, 28)]
}

/// What the owner reads of a call that is over. It was `now` there when the errand was given
/// and when the call was made; `answered`: each question to the owner with their answer.
fn ruled(b: &universal::UniversalBrief, now: chrono::NaiveDateTime, lines: &str, answered: &[(&str, &str)], reply: Value) -> Outcome {
    let place = call_days::CallPlace { now: Some(now), sure: true, bases: vec![now.date()], asked_on: Some(now.date()), ..Default::default() };
    let said: Vec<String> = answered.iter().map(|(_, a)| a.to_string()).collect();
    let answered: Vec<String> = answered.iter().map(|(q, a)| format!("{q}\n{a}")).collect();
    let label = |o: &str| format!("<{o}>");
    let zone = |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600);
    let ctx = universal::VerifyCtx { brief: b, owner_said: &said, owner_answered: &answered, dialogue: lines, owner_lang: "en", label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place, consent: None };
    universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome
}

/// What the model that read the call answers: `quote` of theirs settles it, with an entry at
/// `start`, or none.
fn reply(outcome: &str, lines: &str, quote: &str, start: Option<&str>, same: bool) -> Value {
    let all: Vec<&str> = lines.lines().collect();
    let line = all.iter().rposition(|l| l.starts_with("對方：") && l.contains(quote)).unwrap_or_else(|| panic!("{quote}: {lines}")) + 1;
    json!({"outcome": outcome, "reason_code": if outcome == "done" { "" } else { "owner_unanswered" }, "summary": "OK", "details": "", "confirmed": {"line": line, "quote": quote}, "accepted": true,
        "as_asked": {"same": same, "differs": if same { "" } else { "another time" }, "needs": []},
        "event": start.map(|s| json!({"line": line, "quote": quote, "start": s, "tz": "Asia/Taipei", "title": "x"}))})
}

fn start_of(r: &Outcome) -> Option<&str> {
    r.event.as_ref().map(|e| e.start.as_str())
}

/// dentist-fr A, C, D, F: the read of the errand gave its time and no hour the program could
/// use. They booked that very day and hour, and the owner was told it was not the time they
/// asked for. Half past four is still another time.
#[test]
fn an_hour_not_read_before_the_call_is_read_from_the_errands_own_words() {
    let mut wrong = Vec::new();
    for (code, task, when, booked, later) in rows() {
        let b = read(task, when, "book", &[], Some((when, "?")));
        assert!(b.limits.iter().any(|l| matches!(&l.kind, universal::LimitRule::Text { rule } if rule.contains("could not read"))), "{code}: {:?}", b.limits);
        for eve in eves() {
            let (now, day) = (eve.and_hms_opt(9, 0, 0).unwrap(), eve + chrono::Duration::days(1));
            let lines = format!("接聽：{task}\n對方：{booked}\n接聽：OK.");
            for outcome in ["done", "need_owner"] {
                let r = ruled(&b, now, &lines, &[], reply(outcome, &lines, booked, Some(&format!("{day}T15:00")), true));
                if r.outcome != "done" || start_of(&r) != Some(format!("{day}T15:00:00+08:00").as_str()) || leaves_open(&format!("{} {}", r.summary, r.details)) {
                    wrong.push(format!("{code} {eve} {outcome}: {} {:?} {}", r.outcome, r.event, r.summary));
                }
            }
            let lines = format!("接聽：{task}\n對方：{later}\n接聽：OK.");
            let r = ruled(&b, now, &lines, &[], reply("done", &lines, later, Some(&format!("{day}T16:30")), true));
            if r.outcome == "done" || r.event.is_some() {
                wrong.push(format!("{code} {eve} later: {} {:?}", r.outcome, r.event));
            }
        }
    }
    // "After work" has no number to read: the owner's, as before.
    let b = read("Book the dentist tomorrow after work.", "tomorrow after work", "book", &[], Some(("tomorrow after work", "?")));
    let eve = on(2026, 12, 31);
    let lines = "接聽：Book the dentist tomorrow after work.\n對方：You are booked for tomorrow at 6 pm. Goodbye!";
    let r = ruled(&b, eve.and_hms_opt(9, 0, 0).unwrap(), lines, &[], reply("done", lines, "You are booked for tomorrow at 6 pm", Some("2027-01-01T18:00"), true));
    if r.outcome == "done" {
        wrong.push(format!("after work: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// dentist-fr B, car-es D, doctor-ko F: done, and no entry for the calendar, where the model
/// gave none though their words have the day and the hour. Where they have another hour, or
/// none, there is none.
#[test]
fn what_is_done_at_the_errands_own_time_has_its_entry() {
    let mut wrong = Vec::new();
    for (code, task, when, booked, later) in rows() {
        for hour in ["15:00", "?"] {
            let b = read(task, when, "book", &[], Some((when, hour)));
            for eve in eves() {
                let (now, day) = (eve.and_hms_opt(9, 0, 0).unwrap(), eve + chrono::Duration::days(1));
                let lines = format!("接聽：{task}\n對方：{booked}\n接聽：OK.");
                let r = ruled(&b, now, &lines, &[], reply("done", &lines, booked, None, true));
                if r.outcome != "done" || start_of(&r) != Some(format!("{day}T15:00:00+08:00").as_str()) {
                    wrong.push(format!("{code} {hour} {eve}: {} {:?} {}", r.outcome, r.event, r.summary));
                }
                let lines = format!("接聽：{task}\n對方：{later}\n接聽：OK.");
                let r = ruled(&b, now, &lines, &[], reply("done", &lines, later, None, true));
                if r.event.is_some() {
                    wrong.push(format!("{code} {hour} {eve} later: {} {:?}", r.outcome, r.event));
                }
            }
        }
    }
    let b = read("Book me a family doctor for tomorrow at 3 pm.", "tomorrow at 3 pm", "book", &[], Some(("tomorrow at 3 pm", "15:00")));
    let lines = "接聽：Book me a family doctor for tomorrow at 3 pm.\n對方：All right, you are booked. Goodbye!";
    let r = ruled(&b, on(2026, 12, 31).and_hms_opt(9, 0, 0).unwrap(), lines, &[], reply("done", lines, "you are booked", None, true));
    if r.event.is_some() {
        wrong.push(format!("no hour of theirs: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// car-es A, F: the model's entry had a day nobody named, and the owner read "not confirmed by
/// the other side" above their words that it is confirmed.
#[test]
fn a_day_the_model_made_up_gives_way_to_the_one_they_said() {
    let task = "Llama al taller y pide cita para el coche mañana a las 3 de la tarde.";
    let b = read(task, "mañana a las 3 de la tarde", "book", &[], None);
    let lines = "接聽：Hola, soy un asistente de IA y llamo de parte de Juan Pérez. Llamo para pedir una cita para el coche para mañana viernes, primero de enero, a las tres de la tarde.\n\
        對方：Entendido, para agendar la cita necesito que me indique la marca y el modelo del auto.\n\
        接聽：Es un Toyota Yaris 2018 y las placas son ABC 1234. Lo traemos porque le rechinan los frenos.\n\
        對方：Perfecto, ya tengo el problema y los datos del carro. ¿Me podría proporcionar el nombre del propietario y un número de teléfono?\n\
        接聽：El nombre del propietario es Juan Pérez y el número de contacto es 5512345678. Le confirmo la cita para mañana viernes primero de enero a las tres de la tarde.\n\
        對方：Queda confirmado entonces. Su Toyota Yaris 2018 está programado para revisión de frenos mañana viernes a las 3 de la tarde. Que tenga buen día. Adiós.";
    let quote = "Su Toyota Yaris 2018 está programado para revisión de frenos mañana viernes a las 3 de la tarde";
    let answered = [("¿Podría indicarme la marca y el modelo del auto para la cita?", "Es un Toyota Yaris 2018, placas ABC 1234. Rechinan los frenos")];
    let r = ruled(&b, on(2026, 12, 31).and_hms_opt(8, 39, 0).unwrap(), lines, &answered, reply("done", lines, quote, Some("2027-01-20T15:00"), true));
    assert!(r.outcome == "done" && start_of(&r) == Some("2027-01-01T15:00:00+08:00") && !r.summary.contains("<not_confirmed>"), "{r:?}");
}

/// dentist-fr A as it was said, with what the owner answered on the call ("since three days"
/// is no other day): done, with its entry, and nothing about another time.
#[test]
fn the_dentist_at_the_hour_asked_for_is_done() {
    let task = "Appelle le cabinet dentaire et prends rendez-vous demain à 15 h.";
    let b = read(task, "demain à 15 h", "book", &[], Some(("demain à 15 h", "?")));
    let lines = "對方：Cabinet dentaire, bonjour. En quoi puis-je vous aider ?\n\
        接聽：Bonjour, je suis un assistant IA et j'appelle de la part de Marie Dupont. Je souhaiterais prendre un rendez-vous au cabinet dentaire pour demain, vendredi 1er janvier, à 15 h.\n\
        對方：Pourriez-vous me donner un numéro de téléphone pour joindre Marie Dupont ?\n\
        接聽：Vous pouvez la joindre au 06 12 34 56 78.\n\
        對方：Très bien. Quel est le problème dentaire et depuis quand ?\n\
        接聽：Elle a mal à une dent en bas à gauche depuis trois jours, et elle n'a pas d'allergie.\n\
        對方：C'est noté. A-t-elle une préférence pour le dentiste, ou je peux la placer avec le praticien disponible ?\n\
        接聽：Peu importe le dentiste, n'importe lequel lui convient.\n\
        對方：C'est parfait. Le rendez-vous est confirmé pour Marie Dupont demain vendredi 1er janvier à 15h. Au revoir et bonne journée !";
    let quote = "Le rendez-vous est confirmé pour Marie Dupont demain vendredi 1er janvier à 15h";
    let answered = [("Quel est le problème dentaire de Marie Dupont et depuis quand ?", "j'ai mal à une dent en bas à gauche depuis trois jours. pas d'allergie, n'importe quel dentiste me va")];
    let now = on(2026, 12, 31).and_hms_opt(16, 1, 0).unwrap();
    let mut wrong = Vec::new();
    // With the entry the model gave, and with none.
    for start in [Some("2027-01-01T15:00"), None] {
        let r = ruled(&b, now, lines, &answered, reply("done", lines, quote, start, true));
        if r.outcome != "done" || start_of(&r) != Some("2027-01-01T15:00:00+08:00") || r.summary != "OK" {
            wrong.push(format!("{start:?}: {r:?}"));
        }
    }
    // Sixteen o'clock on that day is not what was asked for.
    let later = lines.replace("à 15h. Au revoir", "à 16h. Au revoir");
    let r = ruled(&b, now, &later, &answered, reply("done", &later, "Le rendez-vous est confirmé pour Marie Dupont demain vendredi 1er janvier à 16h", Some("2027-01-01T16:00"), true));
    if r.outcome == "done" || r.event.is_some() {
        wrong.push(format!("16 h: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// closed-pt B, other_time-zh-TW C: they were closed or full, offered another time, the
/// owner typed that this one is fine, and it was put down. The result said the owner had not
/// agreed; the entry for the calendar would have counted the same words as their yes.
#[test]
fn the_owners_yes_to_another_time_counts_for_the_result_as_for_the_entry() {
    let mut wrong = Vec::new();
    let pt = "接聽：Olá, sou um assistente de IA e ligo em nome de João Silva. Gostaria de marcar uma consulta com o dermatologista para amanhã às 15 horas.\n\
        對方：Olha, amanhã nós não vamos abrir. Que tal pras dez da manhã depois de amanhã? Fica bom pra vocês?\n\
        接聽：Ele confirmou que esse horário fica perfeito. Podemos marcar para depois de amanhã às 10h?\n\
        對方：Perfeito! Agora preciso de um número de telefone para contato e o nome completo do paciente.\n\
        接聽：O nome é João Silva e o número para contato é 11 91234-5678.\n\
        對方：Consulta confirmada para João Silva depois de amanhã às 10 horas. Tenha um bom dia e até logo!";
    let zh = "接聽：您好，我是 AI 助理，替王先生打這通電話。想掛明天下午三點的眼科。\n\
        對方：明天下午三點滿了喔，今天下午四點半或後天早上十點可以嗎？\n\
        接聽：王先生想改明天下午四點半，可以嗎？\n\
        對方：可以，已經幫王先生掛明天下午四點半了，記得帶健保卡。";
    // The owner's words are counted from the day it is here.
    let calls = [
        ("pt", "Liga para a clínica e marca consulta com o dermatologista amanhã às 15h.", "amanhã às 15h", pt, "Consulta confirmada para João Silva depois de amanhã às 10 horas", at(2, "10:00"),
            "A clínica não abrirá amanhã e sugere consulta depois de amanhã às 10h. Aceita?", "Depois de amanhã às 10h está bom", "Não, obrigado. Prefiro outro dia."),
        ("zh-TW", "幫我打給眼科，掛明天下午三點。", "明天下午三點", zh, "已經幫王先生掛明天下午四點半了", at(1, "16:30"),
            "明天下午三點的眼科門診已滿，診所提供今天下午四點半或後天早上十點的時段，請問要選擇哪一個？", "可以改明天下午四點半。", "不要，那就先不掛了。"),
    ];
    for (code, task, when, lines, quote, start, q, yes, no) in calls {
        let b = read(task, when, "book", &[], None);
        let (now, start) = (day(0).and_hms_opt(11, 53, 0).unwrap(), start.as_str());
        for outcome in ["done", "need_owner"] {
            let r = ruled(&b, now, lines, &[(q, yes)], reply(outcome, lines, quote, Some(start), false));
            if r.outcome != "done" || start_of(&r) != Some(format!("{start}:00+08:00").as_str()) || leaves_open(&format!("{} {}", r.summary, r.details)) {
                wrong.push(format!("{code} {outcome} yes: {} {:?} {}", r.outcome, r.event, r.summary));
            }
            // A no, or an answer about something else, is no yes to it.
            for (q, a) in [(q, no), ("Qual é o nome completo do paciente? 請問病人全名？", "João Silva 王小明")] {
                let r = ruled(&b, now, lines, &[(q, a)], reply(outcome, lines, quote, Some(start), false));
                if r.outcome == "done" || r.event.is_some() {
                    wrong.push(format!("{code} {outcome} {a}: {} {:?}", r.outcome, r.event));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// other_time-zh-TW A, B: it was past ten at night, they put down "today at half past four",
/// and the result had it booked. Nobody can come to an hour that is gone, also where the
/// owner had said yes to it.
#[test]
fn an_hour_that_is_over_is_not_booked() {
    let task = "幫我打給眼科，掛明天下午三點。";
    let lines = "接聽：您好，想掛明天下午三點的眼科。\n對方：明天下午三點滿了，今天下午四點半或後天早上十點可以嗎？\n接聽：那就今天下午四點半。\n對方：好的，幫您登記今天下午四點半。";
    let answered = [("請問要預約今天下午四點半還是後天早上十點的門診？", "同一天下午四點半可以，沒有轉診單")];
    let now = on(2026, 12, 31).and_hms_opt(22, 50, 0).unwrap();
    let mut wrong = Vec::new();
    for approved in [false, true] {
        let mut b = read(task, "明天下午三點", "book", &[], None);
        if approved {
            b.commit_guard.owner_approved = true;
            b.commit_guard.agreed = Some(universal::AgreedOffer { time_local: "2026-12-31T16:30".into(), ..Default::default() });
        }
        let r = ruled(&b, now, lines, &answered, reply("done", lines, "幫您登記今天下午四點半", Some("2026-12-31T16:30"), false));
        if r.outcome != "need_owner" || r.event.is_some() || !r.summary.contains("2026-12-31 16:30") {
            wrong.push(format!("approved {approved}: {r:?}"));
        }
        // The same hour the day after is one they can come to.
        let later = lines.replace("今天下午四點半", "明天下午四點半");
        let asked = [("請問要預約明天下午四點半還是後天早上十點的門診？", "明天下午四點半可以，沒有轉診單")];
        if approved {
            b.commit_guard.agreed = Some(universal::AgreedOffer { time_local: "2027-01-01T16:30".into(), ..Default::default() });
        }
        let r = ruled(&b, now, &later, &asked, reply("done", &later, "幫您登記明天下午四點半", Some("2027-01-01T16:30"), false));
        if approved && (r.outcome != "done" || start_of(&r) != Some("2027-01-01T16:30:00+08:00")) {
            wrong.push(format!("approved, the day after: {r:?}"));
        }
    }
    // The owner named that very hour themselves: it is over all the same.
    let b = read(task, "明天下午三點", "book", &[], None);
    let named = [("請問要預約今天下午四點半還是後天早上十點的門診？", "今天下午四點半可以")];
    let r = ruled(&b, now, lines, &named, reply("done", lines, "幫您登記今天下午四點半", Some("2026-12-31T16:30"), false));
    if r.outcome != "need_owner" || r.event.is_some() || !r.summary.contains("2026-12-31 16:30") {
        wrong.push(format!("named by the owner: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-is-02 C, D, F: the appointment was called off as the errand asked, and the owner
/// read that they had not agreed to it yet and whether to keep it. The words for the day of
/// the errand are not known here; the date the AI said beside them was taken for another day.
#[test]
fn what_was_called_off_as_asked_is_not_the_owners_to_agree_to() {
    let task = "Afpantaðu klippinguna mína á morgun klukkan 10.";
    let b = read(task, "á morgun klukkan 10", "cancel", &[], None);
    let now = on(2026, 12, 31).and_hms_opt(14, 48, 0).unwrap();
    let no_other = "接聽：Heill og sæll, ég er að hringja fyrir hönd Önnu Jónsdóttur. Ég er að hringja til að afpanta klippinguna hennar á morgun, föstudaginn 1. janúar, klukkan tíu.\n\
        對方：Það er í góðu lagi. Má ég fá nafnið á þér svo ég viti hverju ég á að breyta?\n\
        接聽：Bókunin er á nafni Önnu Jónsdóttur.\n\
        對方：Takk fyrir það. Ég skal afpanta þetta fyrir hana. Viltu að við finnum nýjan tíma fyrir hana á laugardaginn?\n\
        接聽：Hún vill ekki finna nýjan tíma, hún ætlar bara að láta afpanta klippinguna á morgun klukkan tíu. Kærar þakkir fyrir hjálpina.\n\
        對方：Ég skil. Þá er klippingunni hjá Önnu Jónsdóttur á morgun klukkan tíu aflýst. Ég óska ykkur góðs dags.";
    let unanswered = "接聽：Þetta er aðstoðarmaður að hringja fyrir hönd Önnu Jónsdóttur. Ég er að hringja til að afpanta klippinguna hennar á morgun föstudaginn 1. janúar klukkan tíu.\n\
        對方：Það er í góðu lagi. Við skulum finna nýjan tíma fyrir Önnu. Hvað með sunnudaginn klukkan tvö?\n\
        接聽：Það er ekki ákveðið ennþá þar sem ég er enn að bíða eftir svari frá Önnu.\n\
        對方：Ekkert mál, ég hef afbókað tímann á morgun. Heyrumst bara aftur þegar það hentar henni. Bless bless.";
    let mut wrong = Vec::new();
    for (lines, quote, answered) in [
        (no_other, "Þá er klippingunni hjá Önnu Jónsdóttur á morgun klukkan tíu aflýst", vec![("Viltu að við finnum nýjan tíma fyrir hana á laugardaginn?", "nei takk, hringi seinna")]),
        (unanswered, "ég hef afbókað tímann á morgun", vec![]),
    ] {
        let r = ruled(&b, now, lines, &answered, reply("done", lines, quote, None, true));
        if r.outcome != "done" || r.event.is_some() || leaves_open(&format!("{} {}", r.summary, r.details)) {
            wrong.push(format!("{quote}: {r:?}"));
        }
    }
    // Another one than the errand's called off is not it.
    let b = read("Cancel my haircut tomorrow at 10.", "tomorrow at 10", "cancel", &[], None);
    let lines = "接聽：I am calling for Anna to cancel her haircut tomorrow at 10.\n對方：All right, I have cancelled the one on Saturday at 10. Goodbye.";
    let r = ruled(&b, now, lines, &[], reply("done", lines, "I have cancelled the one on Saturday at 10", None, true));
    if r.outcome == "done" {
        wrong.push(format!("another one: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// closed-pt D, E: a call in Portuguese to Brazil had its entry three hours off, by the clock
/// of Lisbon. A time said on the phone is by the clock of the number called.
#[test]
fn a_time_said_on_the_phone_is_by_the_clock_of_the_number_called() {
    if !std::path::Path::new("/usr/share/zoneinfo/zone.tab").is_file() {
        eprintln!("no /usr/share/zoneinfo/zone.tab here: nothing to read");
        return;
    }
    let t = chrono::DateTime::parse_from_rfc3339("2027-01-02T13:00:00Z").unwrap().timestamp();
    let east = |h: i32| chrono::FixedOffset::east_opt(h * 3600);
    let tw = crate::phone_region::routing_example("tw");
    // One clock in the country: that one, whatever zone the model names, and with none named.
    for zone in ["Asia/Taipei", "Asia/Tokyo", "Europe/Lisbon", ""] {
        assert_eq!(crate::errands::zones::said_offset(zone, &tw, "tw", t), east(8), "{zone}");
    }
    // Many clocks, and the number tells none (the inland of Amazonas keeps two): a zone of
    // another country is no clock of theirs.
    let br = "+5597912345678";
    assert_eq!(crate::errands::zones::said_offset("Europe/Lisbon", br, "br", t), None);
    assert_eq!(crate::errands::zones::said_offset("UTC", br, "br", t), None);
    assert_eq!(crate::errands::zones::said_offset("", br, "br", t), None);
    // The area code of a Brazilian number is its state's, for a mobile as for a land line:
    // that clock, whatever zone the model names.
    for (number, hours) in [("+5511912345678", -3), ("+551112345678", -3), ("+5571912345678", -3), ("+5592912345678", -4), ("+5565912345678", -4), ("+5568912345678", -5)] {
        for zone in ["Europe/Lisbon", "America/Sao_Paulo", "UTC", ""] {
            assert_eq!(crate::errands::zones::said_offset(zone, number, "br", t), east(hours), "{number} {zone}");
        }
    }
}
