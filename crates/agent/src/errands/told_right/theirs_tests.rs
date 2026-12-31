// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What is the other side's to say, or somebody else's, and not the owner's said wrong: a day
//! they answer with, an order's number, another person's phone.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Datelike;

use super::super::universal::VisitKind;
use super::super::{ErrandStore, OwnerQuestion, Question, SimBook, ON_CALL};
use super::*;

const NO: &str = "I do not have that information and will pass the question on.";

/// An errand to a number in Taiwan, on the call, and its hooks.
fn on_call(task: &str, callback: &str, only_asks: bool) -> (Arc<ErrandStore>, Arc<CallHooks>, PathBuf) {
    let root = std::env::temp_dir().join(format!("bageo-told-{}", uuid::Uuid::new_v4().simple()));
    let store = ErrandStore::open(root.join("errands.json"), SimBook::in_memory());
    let mut b = universal::prepare(None, task, task, "", callback, "");
    b.only_asks = only_asks;
    store.insert(Errand { id: "told".into(), number: "+886223456789".into(), sim_country: "tw".into(), task: task.into(), status: ON_CALL.into(), brief: Some(b), ..Default::default() });
    store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
    let hooks = store.attach_call("told", "");
    (store, hooks, root)
}

fn there() -> NaiveDate {
    chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap()).date_naive()
}

fn weekday(lang: &str, day: NaiveDate) -> &'static str {
    let names = match lang {
        "zh" => ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"],
        "ja" => ["月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日", "日曜日"],
        "ko" => ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"],
        "es" => ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"],
        "fr" => ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"],
        "de" => ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
        "ru" => ["понедельник", "вторник", "среду", "четверг", "пятницу", "субботу", "воскресенье"],
        _ => ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
    };
    names[day.weekday().num_days_from_monday() as usize]
}

/// The errand is about tomorrow, `{}` is the day after it. `theirs_wrong`: they say the
/// errand's day back wrong; `ai_wrong`: the AI has named the wrong one.
#[test]
fn told_right_a_day_of_theirs_is_an_answer() {
    for (lang, task, opening, theirs, reply, theirs_wrong, ai_wrong) in [
        // Asked: what they say is the answer.
        ("zh", "問他們明天有沒有開。", "您好，我是 AI 助理，請問明天有沒有開？", "明天公休，{}才有開。", "了解，{}有開，謝謝。", false, false),
        ("zh", "問明天可不可以送貨。", "您好，我是 AI 助理，想請問明天能不能送貨。", "{}可以。", "好的，{}可以送，謝謝。", false, false),
        ("en", "Ask if they are open tomorrow.", "Hello, this is an AI assistant. I am calling to ask if you are open tomorrow.", "We open on {}.", "I see, you open on {}. Thank you.", false, false),
        ("es", "Pregunta si abren mañana.", "Hola, soy un asistente de IA. ¿Abren mañana?", "El {}.", "Entendido, abren el {}. Gracias.", false, false),
        ("ja", "明日開いているか聞いて。", "AIアシスタントです。明日は営業していますか？", "{}からです。", "{}からですね。", false, false),
        ("ko", "내일 문 여는지 물어봐 줘.", "안녕하세요, AI 비서입니다. 내일 문을 여시나요?", "{}에 엽니다.", "네, {}에 여시는군요.", false, false),
        ("de", "Frag, ob sie morgen offen haben.", "Guten Tag, hier ist ein KI-Assistent. Haben Sie morgen geöffnet?", "Am {} wieder.", "Verstanden, am {} wieder.", false, false),
        ("fr", "Demande s'ils sont ouverts demain.", "Bonjour, je suis un assistant IA. Êtes-vous ouverts demain ?", "On rouvre {}.", "D'accord, vous rouvrez {}.", false, false),
        ("ru", "Спроси, работают ли они завтра.", "Здравствуйте, это ИИ-ассистент. Вы работаете завтра?", "Мы откроемся в {}.", "Понятно, в {}. Спасибо.", false, false),
        // The AI asks on about another day.
        ("en", "Ask if they are open tomorrow.", "Hello, this is an AI assistant. Are you open tomorrow?", "No, we are not.", "And are you open on {}?", false, false),
        // Told of a visit: they would rather have it on another day.
        ("zh", "跟奶奶說我明天會去看她。", "您好，我是 AI 助理，他明天會去看您。", "明天我不在，{}比較好。", "好，我跟他說{}。", false, false),
        ("en", "Tell my grandmother I am coming tomorrow.", "Hello, this is an AI assistant. He is coming to see you tomorrow.", "I am out, {} would be better.", "Alright, I will tell him {}.", false, false),
        ("en", "Tell my grandmother I am coming tomorrow.", "Hello, this is an AI assistant. He is coming tomorrow. Is that all right?", "We have time on {}.", "Thank you, I will tell him {}.", false, false),
        ("de", "Sag Oma, ich komme morgen.", "Guten Tag, hier ist ein KI-Assistent. Er kommt morgen vorbei.", "Lieber am {}.", "Gut, ich sage ihm {}.", false, false),
        ("es", "Dile a mi abuela que voy mañana.", "Hola, soy un asistente de IA. Irá a verla mañana.", "No estoy, mejor el {}.", "Muy bien, le digo que el {}.", false, false),
        // The day of the message said back as another one.
        ("zh", "跟奶奶說我明天會去看她。", "您好，我是 AI 助理，他明天會去看您。", "好，那我{}等他來。", "好的，謝謝您。", true, false),
        ("en", "Tell my grandmother I am coming tomorrow.", "Hello, this is an AI assistant. He is coming tomorrow. Could you tell her?", "Sure, I will tell her he comes on {}.", "Thank you.", true, false),
        ("fr", "Dis-lui que je passe demain.", "Bonjour, je suis un assistant IA. Marie passera vous voir demain.", "Merci de me dire pour sa visite de {}.", "Je vous en prie.", true, false),
        ("es", "Dile a mi abuela que voy mañana.", "Hola, soy un asistente de IA. Irá a verla mañana.", "Qué bien, entonces el {} lo espero.", "Gracias.", true, false),
        ("ko", "할머니께 내일 간다고 전해 줘.", "안녕하세요, AI 비서입니다. 내일 찾아뵙는다고 합니다.", "그래요, {}에 오는구나.", "감사합니다.", true, false),
        // The AI's own mistake.
        ("zh", "跟奶奶說我明天會去看她。", "您好，我是 AI 助理，請問是奶奶嗎？", "是啊。", "他{}會去看您。", false, true),
        ("en", "Tell my grandmother I am coming tomorrow.", "Hello, this is an AI assistant. Is this his grandmother?", "Yes, it is.", "He is coming to see you on {}.", false, true),
        ("de", "Sag Oma, ich komme morgen.", "Guten Tag, hier ist ein KI-Assistent. Spreche ich mit seiner Oma?", "Ja.", "Er kommt am {}.", false, true),
        ("ru", "Скажи бабушке, что я приеду завтра.", "Здравствуйте, это ИИ-ассистент. Это его бабушка?", "Да.", "Он приедет в {}.", false, true),
        ("fr", "Dis-lui que je passe demain.", "Bonjour, je suis un assistant IA. Vous êtes sa grand-mère ?", "Oui.", "Il passera {}.", false, true),
    ] {
        let today = there();
        let day = weekday(lang, today + Duration::days(2));
        let (theirs, reply) = (theirs.replace("{}", day), reply.replace("{}", day));
        let (store, hooks, root) = on_call(task, "", true);
        hooks.caption(false, opening);
        hooks.turn_done();
        assert!(hooks.to_put_right(false).is_none_or(|f| !f.note.contains("The day you were given is")), "{lang}: {opening}");
        hooks.caption(true, &theirs);
        let back = hooks.their_day_wrong();
        hooks.caption(false, &reply);
        hooks.turn_done();
        let own = hooks.to_put_right(false).filter(|f| f.note.contains("The day you were given is"));
        assert_eq!((back.is_some(), own.is_some()), (theirs_wrong, ai_wrong), "{lang}: {theirs} / {reply} {back:?} {own:?}");
        let place = CallPlace { now: today.and_hms_opt(13, 0, 0), sure: true, bases: vec![today], asked_on: Some(today), ..Default::default() };
        let dialogue = format!("接聽：{opening}\n對方：{theirs}\n接聽：{reply}");
        let lines = left_wrong(&store.get("told").unwrap(), &place, &dialogue, Lang::ZhTw);
        assert_eq!(!lines.is_empty(), theirs_wrong || ai_wrong, "{lang}: {dialogue} {lines:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The owner says another day on the call: the AI passes that on, and it is no mistake.
#[test]
fn told_right_a_day_the_owner_answers_with_is_right() {
    for (lang, task, asked, answer, reply) in [
        ("zh", "跟奶奶說我明天會去看她。", "明天不行，還有哪天？", "{}可以", "他說{}可以去。"),
        ("en", "Tell my grandmother I am coming tomorrow.", "Not tomorrow. Which other day?", "{} is fine", "He can come on {}."),
        ("es", "Dile a mi abuela que voy mañana.", "Mañana no. ¿Qué otro día?", "el {}", "Puede ir el {}."),
    ] {
        let day = weekday(lang, there() + Duration::days(2));
        let (store, hooks, root) = on_call(task, "", true);
        hooks.caption(false, "OK.");
        hooks.turn_done();
        hooks.caption(true, asked);
        store.update("told", |e| e.questions.push(Question { id: "q1".into(), text: asked.into(), answer: Some(answer.replace("{}", day)), answered_by: Some("owner".into()), ..Default::default() }));
        hooks.caption(false, &reply.replace("{}", day));
        hooks.turn_done();
        assert!(hooks.to_put_right(false).is_none_or(|f| !f.note.contains("The day you were given is")), "{lang}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Only what the owner calls a phone's number, or answers to a question for one, is given as
/// the number to call back.
#[test]
fn told_right_an_order_number_is_no_phone_number() {
    for (asked, answer, phone) in [
        ("訂單編號是多少？", "7654321098", None),
        ("聯絡電話是多少？", "0912345678", Some("0912345678")),
        ("Order number?", "7654321098", None),
        ("What phone number should they put on the reservation for tomorrow evening?", "202 555 0123", Some("2025550123")),
        ("¿Cuál es el número de socio?", "7654321098", None),
        ("¿Cuál es el número de teléfono?", "612345678", Some("612345678")),
        ("会員番号は何番ですか？", "7654321098", None),
        ("電話番号は？", "09012345678", Some("09012345678")),
        ("Wie lautet die Bestellnummer?", "7654321098", None),
        ("Wie lautet die Telefonnummer?", "015123456789", Some("015123456789")),
        ("Какой номер заказа?", "7654321098", None),
        ("Какой номер телефона?", "9161234567", Some("9161234567")),
        ("주문번호가 어떻게 되나요?", "7654321098", None),
        ("Mã đơn hàng là gì?", "7654321098", None),
        // Somebody else's.
        ("緊急聯絡人的電話？", "0922333444", None),
        ("What is the emergency contact's phone number?", "2025550188", None),
        ("Quel est le téléphone d'un proche ?", "0612345678", None),
        ("Số điện thoại người thân?", "0912345678", None),
        ("聯絡電話是多少？", "我太太的 0922333444", None),
        // The owner says which is which.
        ("Order number?", "Order 7654321098, my phone is 2025550123", Some("2025550123")),
        ("還需要什麼？", "訂單7654321098，電話0912345678", Some("0912345678")),
        ("Anything else?", "0912345678 is my phone", Some("0912345678")),
        ("¿Algo más?", "pedido 7654321098. Teléfono: 612345678", Some("612345678")),
        ("Anything else?", "7654321098", None),
        ("What is a good phone number for the reservation?", "2025550123", Some("2025550123")),
        ("Qual é o telefone para a reserva?", "11912345678", Some("11912345678")),
        ("The order number or the phone number?", "7654321098", None),
        ("¿Número de pedido o teléfono?", "7654321098", None),
        ("Bestelnummer of telefoonnummer?", "7654321098", None),
        ("訂單編號和電話？", "7654321098", None),
        ("電話和出生年？", "0912345678, 1990", Some("0912345678")),
    ] {
        let (store, hooks, root) = on_call("Pick up the parcel tomorrow", "", false);
        store.update("told", |e| e.questions.push(Question { id: "q1".into(), text: asked.into(), answer: Some(answer.into()), answered_by: Some("owner".into()), ..Default::default() }));
        assert_eq!(hooks.number_to_give().as_deref(), phone, "{asked} {answer}");
        assert_eq!(hooks.has_at_hand("What is the phone number?").is_some(), phone.is_some(), "{asked} {answer}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The number that is set is the owner's: not an emergency contact's, nor the second one a
/// place asks for.
#[test]
fn told_right_another_persons_phone_is_not_the_owners() {
    let (_store, hooks, root) = on_call("Book the dentist tomorrow at 3 pm", "0912345678", false);
    for question in [
        "聯絡電話是多少？", "請問電話？", "What is the phone number?", "What phone number is the order under?", "What is the patient's phone number?", "¿Cuál es el teléfono para la cita?", "Quel est le numéro de téléphone ?", "Wie ist die Telefonnummer?", "電話番号を教えてください。",
        "전화번호가 어떻게 되세요?", "Какой номер телефона?", "Số điện thoại là gì?", "เบอร์โทรอะไรคะ", "Telefon numarası nedir?",
    ] {
        assert!(hooks.has_at_hand(question).is_some(), "{question}");
        assert!(hooks.number_beside(question).is_some(), "{question}");
    }
    for question in [
        "緊急聯絡人的電話是多少？", "有另一支電話嗎？", "家屬的手機？", "What is the emergency contact's phone number?", "Is there another phone number?", "What is the driver's mobile number?", "¿Teléfono de un familiar?", "Quel est le téléphone à appeler en cas d'urgence ?", "Wie ist die Telefonnummer eines Angehörigen?", "緊急連絡先の電話番号は？", "비상 연락처가 어떻게 되나요?",
        "Какой телефон у родственника?", "Số điện thoại người thân là gì?", "เบอร์โทรฉุกเฉินคะ", "Acil durum telefonu nedir?", "Numer telefonu do kogoś z rodziny?",
    ] {
        assert!(hooks.has_at_hand(question).is_none(), "{question}");
        assert!(hooks.number_beside(question).is_none(), "{question}");
    }
    // The AI did not ask anybody: the program sees that it is still open.
    hooks.caption(false, "Hello, this is an AI assistant. A visit tomorrow at 3 pm, please.");
    hooks.turn_done();
    hooks.caption(true, "What is the emergency contact's phone number?");
    hooks.caption(false, NO);
    hooks.turn_done();
    assert!(hooks.to_pass_on().is_some_and(|p| p.question.contains("emergency")));
    let _ = std::fs::remove_dir_all(&root);
    // A visit for somebody else: the patient is not the owner.
    let (_store, hooks, root) = on_call("幫我兒子掛明天下午的牙科", "0912345678", false);
    assert!(hooks.has_at_hand("病人的電話是多少？").is_none());
    assert!(hooks.has_at_hand("聯絡電話是多少？").is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn told_right_changing_an_appointment_is_moving_it() {
    for said in [
        "您好，我想更改明天下午三點的預約時間。", "您好，我想變更明天下午三點的預約。", "您好，我想变更明天的预约。", "您好，想調整一下明天預約的時間。", "您好，我要改期，原本預約明天下午三點。", "您好，想把明天的預約往後推。", "予約の日時を調整したいのですが。", "예약 시간을 조정하고 싶습니다.", "Hello, I would like to rearrange tomorrow's appointment.", "Hello, could we bring forward the visit?",
        "Hola, quisiera modificar la cita de mañana.", "Bonjour, je voudrais avancer le rendez-vous de demain.", "Guten Tag, ich möchte den Termin anpassen.", "Olá, queria reagendar a consulta.", "Buongiorno, vorrei anticipare l'appuntamento.", "Здравствуйте, я хочу изменить время записи.", "สวัสดีค่ะ ขอแก้ไขวันนัดหมายพรุ่งนี้ค่ะ", "Xin chào, tôi muốn chuyển lịch hẹn ngày mai.", "Halo, saya ingin mengganti jadwal besok.", "مرحبا، أريد تعديل موعد الغد.",
    ] {
        assert_eq!(opened_with(said, VisitKind::Move, ""), Read::Right, "{said}");
    }
    for said in ["您好，我想預約明天下午三點。", "您好，我想幫他預約明天早上九點的保養。", "Hello, I would like to book a visit for tomorrow.", "Hola, quisiera reservar una cita para mañana.", "Guten Tag, ich möchte einen Termin vereinbaren.", "Здравствуйте, я хотел бы записаться на завтра.", "Xin chào, tôi muốn đặt lịch ngày mai."] {
        assert_eq!(opened_with(said, VisitKind::Move, ""), Read::Wrong, "{said}");
        assert_eq!(opened_with(said, VisitKind::Cancel, ""), Read::Wrong, "{said}");
    }
}
