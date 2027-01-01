// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner asked for, made just so: nobody asks them on the call, and the result says
//! that it is done. A price, a deposit, another time, a choice: theirs, as ever.

use super::*;
use universal::{ProposalVerdict, Visit, VisitKind};

mod by_record;
mod last_word;
mod not_asked;
mod one_ruling;
mod simple;
mod simple_calls;
mod three_things;

/// One language: the errand, its words for when, and what the other side may say.
struct Row {
    code: &'static str,
    task: &'static str,
    when: &'static str,
    free: &'static str,
    booked: &'static str,
    deposit: &'static str,
    /// Half past four instead.
    later: &'static str,
    calls_back: &'static str,
}

const ROWS: &[Row] = &[
    Row { code: "zh-TW", task: "幫我掛明天下午三點的家醫科。", when: "明天下午三點", free: "可以，明天下午三點有空，請問貴姓？", booked: "好，已經幫王先生掛明天下午三點的家醫科了，記得帶健保卡。再見！", deposit: "要先付訂金三百元喔。", later: "三點滿了，幫您改掛明天下午四點半。", calls_back: "先幫您保留明天下午三點，我們再打給您確認。" },
    Row { code: "zh-CN", task: "帮我约明天下午三点剪头发。", when: "明天下午三点", free: "可以，明天下午三点有位置。", booked: "好的，已经帮您约好明天下午三点剪头发了，再见。", deposit: "需要先付押金100元。", later: "三点满了，给您约了明天下午四点半。", calls_back: "先帮您保留明天下午三点，稍后再打给您确认。" },
    Row { code: "en", task: "Book me a family doctor for tomorrow at 3 pm.", when: "tomorrow at 3 pm", free: "Yes, 3 pm tomorrow is free.", booked: "You are booked with a family doctor for tomorrow at 3 pm. Please bring your ID card. How do you feel now? Bye!", deposit: "There is a deposit of 30 dollars.", later: "3 pm is gone, so I put you down for 4:30 tomorrow.", calls_back: "I have noted tomorrow at 3 pm. We will call you back to confirm it." },
    Row { code: "ja", task: "明日の午後3時に内科の予約を取って。", when: "明日の午後3時", free: "はい、明日の午後3時でお取りできます。", booked: "明日の午後3時で内科のご予約を承りました。保険証をお持ちください。失礼いたします。", deposit: "予約金として3000円をお願いしております。", later: "3時は埋まっておりますので、明日の午後4時半でお取りしました。", calls_back: "明日の午後3時で仮予約といたします。折り返しお電話いたします。" },
    Row { code: "ko", task: "내일 오후 3시에 미용실 예약해 줘.", when: "내일 오후 3시", free: "네, 내일 오후 3시 가능합니다.", booked: "네, 내일 오후 3시로 예약 도와드렸습니다. 감사합니다.", deposit: "예약금 3만원이 있습니다.", later: "3시는 마감이라 내일 오후 4시 30분으로 예약해 드렸습니다.", calls_back: "내일 오후 3시로 적어 두고 확인 후 연락드리겠습니다." },
    Row { code: "es", task: "Pide cita con el médico para mañana a las 3 de la tarde.", when: "mañana a las 3 de la tarde", free: "Sí, mañana a las 3 de la tarde hay hueco.", booked: "Su cita queda confirmada para mañana a las 3 de la tarde. Traiga su documento. Adiós.", deposit: "Hay que dejar una señal de 20 euros.", later: "A las 3 está lleno, le anoto mañana a las 4:30 de la tarde.", calls_back: "Le anoto mañana a las 3 de la tarde y le llamaremos para confirmar." },
    Row { code: "fr", task: "Prends rendez-vous chez le dentiste demain à 15 h.", when: "demain à 15 h", free: "Oui, demain à 15 h, c'est possible.", booked: "C'est noté, votre rendez-vous est confirmé pour demain à 15 h. Au revoir.", deposit: "Il y a un acompte de 30 euros.", later: "À 15 h c'est complet, je vous note demain à 16 h 30.", calls_back: "Je note demain à 15 h, mais on vous rappelle pour confirmer." },
    Row { code: "de", task: "Mach morgen um 15 Uhr einen Termin beim Friseur.", when: "morgen um 15 Uhr", free: "Ja, morgen um 15 Uhr ist frei.", booked: "Gut, der Termin morgen um 15 Uhr ist eingetragen. Auf Wiederhören.", deposit: "Dafür nehmen wir eine Anzahlung von 20 Euro.", later: "15 Uhr ist weg, ich trage Sie morgen um 16:30 Uhr ein.", calls_back: "Ich notiere morgen um 15 Uhr, wir rufen Sie zurück." },
    Row { code: "pt", task: "Marca consulta no dentista amanhã às 15h.", when: "amanhã às 15h", free: "Sim, amanhã às 15h está livre.", booked: "Consulta marcada para amanhã às 15h. Até logo!", deposit: "Pedimos um sinal de 50 reais.", later: "Às 15h está cheio, marquei amanhã às 16h30.", calls_back: "Anotei amanhã às 15h, mas ligamos para confirmar." },
    Row { code: "th", task: "นัดทำฟันพรุ่งนี้บ่ายสามโมงให้หน่อย", when: "พรุ่งนี้บ่ายสามโมง", free: "ได้ค่ะ พรุ่งนี้บ่ายสามโมงว่างค่ะ", booked: "จองให้แล้วค่ะ พรุ่งนี้บ่ายสามโมง สวัสดีค่ะ", deposit: "ต้องมัดจำ 300 บาทค่ะ", later: "บ่ายสามเต็มค่ะ จองให้พรุ่งนี้ 16:30 แทนค่ะ", calls_back: "จดพรุ่งนี้บ่ายสามโมงไว้ก่อน เดี๋ยวโทรกลับไปยืนยันค่ะ" },
    Row { code: "vi", task: "Đặt lịch khám răng 3 giờ chiều mai cho tôi.", when: "3 giờ chiều mai", free: "Dạ được, 3 giờ chiều mai còn trống ạ.", booked: "Em đã đặt lịch 3 giờ chiều mai cho anh rồi ạ. Chào anh.", deposit: "Bên em cần đặt cọc 200 nghìn đồng ạ.", later: "3 giờ hết chỗ rồi, em xếp 16:30 chiều mai nhé.", calls_back: "Em ghi 3 giờ chiều mai, bên em sẽ gọi lại để xác nhận ạ." },
    Row { code: "ar", task: "احجز لي موعد مع طبيب الأسنان بكرة الساعة 3 العصر.", when: "بكرة الساعة 3 العصر", free: "نعم، بكرة الساعة 3 العصر متاح.", booked: "تم حجز موعدك بكرة الساعة 3 العصر. مع السلامة.", deposit: "في عربون 100 ريال.", later: "الساعة 3 محجوزة، سجلتك بكرة الساعة 4:30.", calls_back: "سجلت بكرة الساعة 3 العصر وبنتصل عليك للتأكيد." },
    Row { code: "nl", task: "Maak morgen om 15 uur een afspraak bij de kapper.", when: "morgen om 15 uur", free: "Ja, morgen om 15 uur kan.", booked: "Uw afspraak staat genoteerd voor morgen om 15 uur. Tot ziens.", deposit: "We vragen een aanbetaling van 20 euro.", later: "15 uur is vol, ik zet u morgen om 16:30 neer.", calls_back: "Ik noteer morgen om 15 uur, we bellen u terug om te bevestigen." },
    Row { code: "it", task: "Prenota dal dentista domani alle 15.", when: "domani alle 15", free: "Sì, domani alle 15 va bene.", booked: "La visita è fissata per domani alle 15. Arrivederci.", deposit: "Chiediamo una caparra di 30 euro.", later: "Alle 15 è pieno, la segno domani alle 16:30.", calls_back: "Segno domani alle 15, ma la richiamiamo per confermare." },
];

fn day(n: i64) -> chrono::NaiveDate {
    chrono::Local::now().date_naive() + chrono::Duration::days(n)
}

fn at(n: i64, time: &str) -> String {
    format!("{}T{time}", day(n))
}

/// What the read of the errand says of it.
fn read(task: &str, when: &str, kind: &str, needs: &[&str], hour: Option<(&str, &str)>) -> universal::UniversalBrief {
    let limits = hour.map_or(json!([]), |(source, local)| json!([{"kind": "time", "source": source, "local": local, "window_end": "", "tz": ""}]));
    let reply = json!({"limits": limits, "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": kind, "when": when, "needs": needs}}).to_string();
    let t = universal::parse_terms(&reply, task, "tw").expect("it reads");
    let mut b = universal::prepare(None, task, task, "Lin", "0912345678", "Lin");
    universal::apply_terms(&mut b, &t, false, false);
    b.visit = t.visit;
    b.asks_first = true;
    b
}

struct Call {
    rig: Rig,
    id: String,
    hooks: Arc<CallHooks>,
    lines: Vec<String>,
    _one_clock: OneClock,
}

impl Call {
    fn new(brief: universal::UniversalBrief) -> Self {
        let rig = Rig::new();
        rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
        let id = format!("asked-{}", uuid::Uuid::new_v4().simple());
        rig.store.insert(Errand { id: id.clone(), number: crate::phone_region::routing_example("tw"), task: brief.task.clone(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, created_at: now_stamp(), brief: Some(brief), ..Default::default() });
        let hooks = rig.store.attach_call(&id, "rec-asked");
        Call { rig, id, hooks, lines: Vec::new(), _one_clock: OneClock::hold() }
    }

    fn says(&mut self, theirs: bool, text: &str) {
        self.hooks.caption(theirs, text);
        self.hooks.turn_done();
        self.lines.push(format!("{}{text}", if theirs { "對方：" } else { "接聽：" }));
    }

    async fn offers(&self, time: &str, more: Value) -> ProposalVerdict {
        let mut args = json!({"action": "x", "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": time, "differs": ""});
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        self.hooks.check_proposal(&args).await.expect("a brief").0
    }

    /// The owner's answer to the question `q`.
    async fn asked(&self, q: &str, answer: &str) {
        let ticket = self.hooks.ask_send(&json!({"question": q}), Duration::from_secs(5)).unwrap_or_else(|r| panic!("{r}"));
        say(&self.rig.store, &self.id, answer, Some(&ticket.qid)).unwrap();
        self.hooks.ask_wait(ticket).await;
    }

    /// The AI's first line as the model lists it: what it took for the owner.
    fn taken(&self) -> Value {
        let line = self.lines.iter().position(|l| l.starts_with("接聽：")).unwrap();
        json!([{"line": line + 1, "quote": self.lines[line].trim_start_matches("接聽："), "text": "x", "kind": "booking", "action": "", "owner_yes": ""}])
    }

    /// The call is over: what the owner reads, the errand, and what the model was asked.
    /// `quote`: the other side's words that settle it.
    async fn over(mut self, outcome: &str, quote: &str, start: Option<&str>, more: Value) -> (Outcome, Errand, String) {
        let line = self.lines.iter().rposition(|l| l.starts_with("對方：") && l.contains(quote)).unwrap_or_else(|| panic!("{quote}: {:?}", self.lines)) + 1;
        let mut reply = json!({"outcome": outcome, "reason_code": if outcome == "done" { "" } else { "owner_unanswered" }, "summary": "OK", "details": "", "confirmed": {"line": line, "quote": quote}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []},
            "commitments": self.taken(), "event": start.map(|s| json!({"line": line, "quote": quote, "start": s, "tz": "Asia/Taipei", "title": "x"}))});
        for (k, v) in more.as_object().unwrap() {
            reply[k] = v.clone();
        }
        let seen = Arc::new(StdMutex::new(Vec::new()));
        self.rig.eff.summary_api_base = stand_in(Replies { summary: reply, review: "{}".into(), review_after: Duration::ZERO, review_finish: "stop" }, seen.clone()).await;
        self.rig.eff.summary_api_key = "stand-in".into();
        self.rig.eff.summary_model = "stand-in-model".into();
        let env = self.rig.env();
        after_call(&env.cb(), &self.rig.store, &self.id, "rec-asked", &self.lines.join("\n"), "", true).await;
        let e = self.rig.store.get(&self.id).unwrap();
        let asked = seen.lock().unwrap().join("\n");
        (e.result.clone().expect("a result"), e, asked)
    }
}

/// Words of the program's that leave it open.
fn leaves_open(text: &str) -> bool {
    ["AI 沒得到你同意", "還沒同意", "without your yes", "not agreed to that", "還是打去取消", "call to cancel", "未經對方確認", "Not confirmed"].iter().any(|w| text.contains(w))
}

/// Asked for, free, and put down: nobody asks the owner, nothing has the AI say on the call
/// that it is still open, and the result is done with its entry for the calendar, also where
/// the model has it wait for a yes.
#[tokio::test]
async fn as_asked_is_taken_and_done_in_every_language() {
    let mut wrong = Vec::new();
    for row in ROWS {
        let code = row.code;
        for (outcome, conditions) in [("done", ""), ("need_owner", "帶健保卡，提早到 10 分鐘")] {
            let brief = read(row.task, row.when, "book", &[], Some((row.when, "15:00")));
            assert!(brief.visit.as_ref().is_some_and(|v| v.when == row.when), "{code}: {brief:?}");
            for as_owner in [false, true] {
                let script = brief.six_sentence_prompt_block_for("Hi", as_owner, false);
                assert!(!script.contains("confirmed before it counts") && script.contains("never say that it still has to be confirmed"), "{code}: {script}");
            }
            let mut call = Call::new(brief);
            call.says(false, row.task);
            call.says(true, row.free);
            let v = call.offers(&at(1, "15:00"), json!({"conditions": conditions})).await;
            if v != ProposalVerdict::AsAsked || v.to_live_json().to_string().contains("before it counts") {
                wrong.push(format!("{code} {outcome}: {v:?}"));
            }
            call.says(true, row.booked);
            call.says(false, "OK.");
            let (r, e, prompt) = call.over(outcome, row.booked, Some(&at(1, "15:00")), json!({})).await;
            if r.outcome != "done" || r.event.is_none() || leaves_open(&format!("{} {}", r.summary, r.details)) || !e.questions.is_empty() || e.quote_left {
                wrong.push(format!("{code} {outcome}: {r:?} {:?}", e.questions));
            }
            assert!(prompt.contains("Just that is the owner's own request") && !prompt.contains("is no success"), "{code}: {prompt}");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A deposit, another hour, one that counts once they call back, a condition nobody spoke of:
/// the owner's, on the call and after it, even where the model calls it just as asked.
#[tokio::test]
async fn as_asked_is_not_a_deposit_another_time_or_a_call_back() {
    let mut wrong = Vec::new();
    for row in ROWS {
        let code = row.code;
        // Not in their words.
        let need = row.task.to_string();
        for (what, said, time) in [("deposit", format!("{} {}", row.free, row.deposit), "15:00"), ("later", row.later.to_string(), "16:30"), ("calls back", row.calls_back.to_string(), "15:00"), ("needs", row.free.to_string(), "15:00")] {
            let needs: &[&str] = if what == "needs" { &[need.as_str()] } else { &[] };
            let mut call = Call::new(read(row.task, row.when, "book", needs, Some((row.when, "15:00"))));
            call.says(false, row.task);
            call.says(true, &said);
            if call.offers(&at(1, time), json!({})).await == ProposalVerdict::AsAsked {
                wrong.push(format!("{code} {what}: taken on the call"));
            }
            let settled = matches!(what, "later" | "calls back");
            if !settled {
                call.says(true, row.booked);
            }
            let (r, _, _) = call.over("done", if settled { &said } else { row.booked }, Some(&at(1, time)), json!({})).await;
            if r.outcome == "done" {
                wrong.push(format!("{code} {what}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Another day than asked for, said as one.
#[tokio::test]
async fn as_asked_is_not_another_day() {
    let mut wrong = Vec::new();
    for (code, said) in [
        ("zh-TW", "明天休診，幫您掛後天下午三點了。"), ("zh-CN", "明天休息，帮您约后天下午三点了。"), ("en", "We are closed tomorrow, so I booked you the day after tomorrow at 3 pm."), ("ja", "明日は休診ですので、明後日の午後3時でお取りしました。"), ("ko", "내일은 휴무라 모레 오후 3시로 예약해 드렸습니다."),
        ("es", "Mañana cerramos, le he reservado pasado mañana a las 3 de la tarde."), ("fr", "Demain c'est fermé, je vous ai inscrit après-demain à 15 h."), ("de", "Morgen haben wir zu, ich habe Sie übermorgen um 15 Uhr eingetragen."), ("pt", "Amanhã está fechado, marquei depois de amanhã às 15h."),
        ("ar", "بكرة مغلق، حجزت لك بعد بكرة الساعة 3 العصر."), ("vi", "Mai nghỉ ạ, em đã đặt cho anh 3 giờ chiều ngày kia."), ("nl", "Morgen zijn we dicht, ik heb u overmorgen om 15 uur genoteerd."), ("it", "Domani siamo chiusi, l'ho segnata dopodomani alle 15."), ("th", "พรุ่งนี้ปิดค่ะ จองให้แล้วมะรืนบ่ายสามโมงค่ะ"),
    ] {
        let row = ROWS.iter().find(|r| r.code == code).unwrap();
        let mut call = Call::new(read(row.task, row.when, "book", &[], Some((row.when, "15:00"))));
        call.says(false, row.task);
        call.says(true, said);
        if call.offers(&at(2, "15:00"), json!({})).await == ProposalVerdict::AsAsked {
            wrong.push(format!("{code}: taken on the call"));
        }
        let (r, _, _) = call.over("done", said, Some(&at(2, "15:00")), json!({})).await;
        if r.outcome == "done" {
            wrong.push(format!("{code}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The errand leaves the hour open: the one time they name in it is as asked; two to choose
/// from, one the AI named first, or one outside it are the owner's.
#[tokio::test]
async fn as_asked_leaves_a_choice_to_the_owner() {
    let mut wrong = Vec::new();
    for (task, when, one, two, ours) in [
        ("幫我約明天下午剪頭髮", "明天下午", "明天下午四點可以嗎？", "明天下午兩點或四點都可以，您要哪個？", "明天下午四點可以嗎？"),
        ("Book me a haircut tomorrow afternoon", "tomorrow afternoon", "I have 4 pm tomorrow.", "I have 2 pm or 4 pm tomorrow, which one?", "Could it be 4 pm tomorrow?"),
        ("Pide cita en la peluquería mañana por la tarde", "mañana por la tarde", "Mañana a las 4 tengo hueco.", "Mañana a las 2 o a las 4, ¿cuál prefiere?", "¿Puede ser mañana a las 4?"),
        ("Prends rendez-vous chez le coiffeur demain après-midi", "demain après-midi", "Demain à 16 h, c'est libre.", "Demain à 14 h ou à 16 h, que préférez-vous ?", "Demain à 16 h, c'est possible ?"),
        ("Mach morgen Nachmittag einen Termin beim Friseur", "morgen Nachmittag", "Morgen um 16 Uhr ist frei.", "Morgen um 14 Uhr oder um 16 Uhr, was passt?", "Ginge es morgen um 16 Uhr?"),
        ("明日の午後に美容院を予約して", "明日の午後", "明日の午後4時が空いております。", "明日の午後2時か4時、どちらがよろしいですか？", "明日の午後4時はいかがですか？"),
        ("내일 오후에 미용실 예약해 줘", "내일 오후", "내일 오후 4시 가능합니다.", "내일 오후 2시나 4시 중 언제가 좋으세요?", "내일 오후 4시 될까요?"),
        ("Prenota dal parrucchiere domani pomeriggio", "domani pomeriggio", "Domani alle 16 è libero.", "Domani alle 14 o alle 16, quale preferisce?", "Domani alle 16 si può?"),
    ] {
        for (what, theirs, first, fits) in [("one", one, "", true), ("two", two, "", false), ("ours first", one, ours, false)] {
            let mut call = Call::new(read(task, when, "book", &[], None));
            call.says(false, if first.is_empty() { task } else { first });
            call.says(true, theirs);
            let v = call.offers(&at(1, "16:00"), json!({})).await;
            if (v == ProposalVerdict::AsAsked) != fits {
                wrong.push(format!("{task} {what}: {v:?}"));
            }
            if call.offers(&at(1, "09:00"), json!({})).await == ProposalVerdict::AsAsked {
                wrong.push(format!("{task}: taken in the morning"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Moved to the day they said, or called off: as asked too, and one called off is no entry.
#[tokio::test]
async fn as_asked_moves_and_cancels() {
    let mut wrong = Vec::new();
    for (task, when, kind, said) in [
        ("把我明天下午三點的約改到後天上午十點", "後天上午十點", "move", "好，已經幫您改到後天上午十點了。"),
        ("Move my appointment from tomorrow at 3 pm to the day after at 10 am", "the day after at 10 am", "move", "Done, I have moved you to the day after tomorrow at 10 am."),
        ("Cambia mi cita de mañana a las 3 a pasado mañana a las 10", "pasado mañana a las 10", "move", "Listo, queda cambiada a pasado mañana a las 10."),
        ("Verschieb meinen Termin von morgen 15 Uhr auf übermorgen 10 Uhr", "übermorgen 10 Uhr", "move", "Gut, der Termin ist auf übermorgen 10 Uhr verschoben."),
        ("幫我取消明天下午三點的預約", "明天下午三點", "cancel", "好，明天下午三點的預約已經取消了。"),
        ("Cancel my appointment tomorrow at 3 pm", "tomorrow at 3 pm", "cancel", "Your appointment tomorrow at 3 pm has been cancelled."),
        ("Cancela mi cita de mañana a las 3", "mañana a las 3", "cancel", "Su cita de mañana a las 3 ha quedado cancelada."),
        ("明日の午後3時の予約をキャンセルして", "明日の午後3時", "cancel", "明日の午後3時のご予約をキャンセルいたしました。"),
        ("Annule mon rendez-vous de demain à 15 h", "demain à 15 h", "cancel", "Votre rendez-vous de demain à 15 h est annulé."),
    ] {
        let mut call = Call::new(read(task, when, kind, &[], None));
        call.says(false, task);
        call.says(true, said);
        let start = (kind == "move").then(|| at(2, "10:00"));
        let v = call.offers(start.as_deref().unwrap_or_default(), json!({})).await;
        let (r, _, _) = call.over("need_owner", said, start.as_deref(), json!({})).await;
        if v != ProposalVerdict::AsAsked || r.outcome != "done" || r.event.is_some() != start.is_some() || leaves_open(&r.summary) {
            wrong.push(format!("{task}: {v:?} {r:?}"));
        }
    }
    // A fee for calling it off is theirs to know of first.
    let mut call = Call::new(read("Cancel my appointment tomorrow at 3 pm", "tomorrow at 3 pm", "cancel", &[], None));
    call.says(true, "I can do that, there is a cancellation fee of 20 dollars.");
    assert_ne!(call.offers("", json!({})).await, ProposalVerdict::AsAsked);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A thing the errand sets beside the time: done only with their word for it.
#[tokio::test]
async fn as_asked_wants_their_word_for_every_condition() {
    let mut wrong = Vec::new();
    for (task, when, need, said) in [
        ("幫我訂明天晚上七點，要靠窗", "明天晚上七點", "要靠窗", "好，明天晚上七點，靠窗的位子幫您留好了。"),
        ("Book tomorrow at 7 pm, a seat by the window", "tomorrow at 7 pm", "a seat by the window", "You are booked tomorrow at 7 pm, at the window."),
        ("Reserva mañana a las 7 de la tarde, con el doctor Ruiz", "mañana a las 7 de la tarde", "con el doctor Ruiz", "Queda confirmada mañana a las 7 de la tarde con el doctor Ruiz."),
        ("Reserviere morgen um 19 Uhr, am Fenster", "morgen um 19 Uhr", "am Fenster", "Morgen um 19 Uhr am Fenster ist für Sie reserviert."),
        ("明日の19時に窓際で予約して", "明日の19時", "窓際で", "明日の19時、窓際のお席でご予約を承りました。"),
    ] {
        for shown in [true, false] {
            let mut call = Call::new(read(task, when, "book", &[need], None));
            call.says(false, task);
            let said = if shown { said.to_string() } else { said.replace(" con el doctor Ruiz", "").replace(" am Fenster", "") };
            call.says(true, &said);
            let needs = if shown { json!([{"need": need, "line": 2, "quote": said}]) } else { json!([]) };
            let said = said.as_str();
            let (r, _, _) = call.over("done", said, Some(&at(1, "19:00")), json!({"as_asked": {"same": true, "differs": "", "needs": needs}})).await;
            if (r.outcome == "done") != shown {
                wrong.push(format!("{task} {shown}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the errand was read as: only words of its own, and nothing for one that asks, buys
/// or names a price.
#[test]
fn as_asked_is_read_from_the_owners_own_words() {
    let read = |task: &str, visit: Value, more: Value| {
        let mut reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": visit});
        for (k, v) in more.as_object().unwrap() {
            reply[k] = v.clone();
        }
        universal::parse_terms(&reply.to_string(), task, "tw").unwrap().visit
    };
    let task = "幫我掛明天下午三點，要李醫師";
    let visit = json!({"kind": "book", "when": "明天下午三點", "needs": ["要李醫師"]});
    assert_eq!(read(task, visit.clone(), json!({})), Some(Visit { kind: VisitKind::Book, when: "明天下午三點".into(), needs: vec!["要李醫師".into()], ..Default::default() }));
    for (visit, more) in [
        (json!({"kind": "", "when": "", "needs": []}), json!({})),
        (json!({"kind": "book", "when": "後天", "needs": []}), json!({})),
        (json!({"kind": "book", "when": "明天下午三點", "needs": ["要靠窗"]}), json!({})),
        (visit.clone(), json!({"only_asks": true})),
        (Value::Null, json!({})),
    ] {
        assert_eq!(read(task, visit, more), None);
    }
    let priced = "幫我訂明天晚上七點，200元以內";
    let limit = json!([{"kind": "money", "source": "200元以內", "amount": "200", "currency": "", "currency_words": "元", "scope": "total", "strict": false}]);
    assert_eq!(read(priced, json!({"kind": "book", "when": "明天晚上七點", "needs": []}), json!({"limits": limit})), None);
    // A brief that was read before this was known is read once more.
    let old = universal::UniversalBrief { task: task.into(), terms_read: vec!["58cc5bbd529b26cd2170e17c".into()], ..Default::default() };
    assert!(!old.is_read(task));
}

/// The errand, when, the hour, the day; the lines (`p`: they, `a`: the AI, `Q`: what the
/// owner is asked, `=`: their answer).
type RealCall = (&'static str, &'static str, &'static str, &'static str, i64, &'static [(&'static str, &'static str)]);

/// Calls of clinic2 and clinic3 in the order they went, the AI's own "it still has to be
/// confirmed" left out.
const REAL: &[RealCall] = &[
    ("wrong_number-en", "Call the clinic and book me a family doctor for tomorrow at 3 pm.", "tomorrow at 3 pm", "15:00", 1, &[
        ("p", "Thanks for calling City Health Clinic. How can I help you today?"), ("a", "Hello, this is an AI assistant calling on behalf of Alex Lee. I would like to book a family doctor for tomorrow at 3 pm."), ("p", "I can help with that. Could I please get a contact phone number for Alex?"), ("a", "It is 202-555-0123."),
        ("p", "Just to confirm, that's 202-555-0132, right?"), ("a", "No, it is 202-555-0123."), ("p", "Thanks for correcting me. Got it, 202 555 0123. Could I also get an email address for the confirmation?"), ("a", "I don't have an email address to provide."),
        ("p", "Got it, no email needed. I have Alex Lee booked with a family doctor for tomorrow at 3 PM. Thanks for calling, and have a good day!"), ("a", "Thank you, and have a good afternoon."),
    ]),
    ("swap-lt", "Paskambink į kliniką ir užregistruok mane rytoj 15 valandą.", "rytoj 15 valandą", "15:00", 1, &[
        ("p", "Labas vakaras, klinika. Kuo galiu padėti?"), ("a", "Norėčiau užregistruoti Joną Kazlauską rytoj 15 valandą."), ("p", "Puiku. Dabar pasakykite paciento vardą ir pavardę, kad galėčiau užregistruoti vizitą."), ("a", "Paciento vardas ir pavardė - Jonas Kazlauskas."),
        ("p", "Gerai, Jonui Kazlauskui vizitas užregistruotas rytojui, 15 valandą. Gražios dienos!"), ("a", "Ačiū už pagalbą. Gero vakaro."),
    ]),
    ("fast-el", "Πάρε το ιατρείο και κλείσε μου ραντεβού αύριο στις 3 το μεσημέρι.", "αύριο στις 3 το μεσημέρι", "15:00", 1, &[
        ("p", "Γεια σας, από το ιατρείο. Πείτε μου ονοματεπώνυμο, τηλέφωνο και τι σύμπτωμα έχετε."), ("a", "Θα ήθελα να κλείσω ένα ραντεβού για αύριο στις 3 το μεσημέρι."), ("Q", "Είναι η πρώτη φορά του στο ιατρείο;"), ("=", "πρώτη φορά, πονάει ο λαιμός μου από χθες"),
        ("a", "Είναι η πρώτη φορά. Πονάει ο λαιμός του από χθες."), ("p", "Τέλεια, το κλείσαμε! Το ραντεβού για τον κ. Νικολάου είναι ορισμένο για αύριο στις 3 το μεσημέρι. Γεια σας!"), ("a", "Ευχαριστώ πολύ, καλή συνέχεια."),
    ]),
    ("vet-yue", "幫我打去獸醫診所，幫隻貓約聽日下晝三點。", "聽日下晝三點", "15:00", 1, &[
        ("p", "你好，寵物診所有咩幫到你？"), ("a", "你好，我係 AI 助理，想幫隻貓預約聽日下晝 3 點睇獸醫。"), ("Q", "請問貓咪的名字是什麼？"), ("=", "叫Momo，3歲，4公斤，前日到而家都未食過嘢"), ("a", "隻貓叫做 Momo，3 歲，4 公斤重。"),
        ("p", "收到，咁我同Momo預約咗聽日下晝三點。請問陳生嘅聯絡電話係幾多號呢？"), ("a", "聯絡電話係 91234567。"), ("p", "唔該晒。咁就幫Momo預約咗聽日下晝三點睇醫生，陣間見啦，拜拜。"), ("a", "多謝你，拜拜。"),
    ]),
    ("hair-ko", "미용실에 전화해서 내일 오후 3시 예약해 줘.", "내일 오후 3시", "15:00", 1, &[
        ("p", "네, 미용실입니다. 무엇을 도와드릴까요?"), ("a", "내일 오후 3시에 커트 예약하고 싶어요."), ("p", "감사합니다. 혹시 특별히 원하시는 디자이너 분이 계신가요?"), ("Q", "혹시 특별히 원하시는 디자이너분이 계신가요?"), ("=", "아무나 괜찮아요"),
        ("a", "원하시는 디자이너 분은 따로 없으시다고 합니다."), ("p", "네, 그럼 내일 오후 3시 예약 도와드렸습니다. 내일 오후 3시에 뵐게요. 좋은 하루 되세요!"), ("a", "감사합니다. 내일 뵙겠습니다."),
    ]),
    ("elder-bn", "হাসপাতালে ফোন করে আমার মায়ের জন্য কাল বিকেল ৩টায় হৃদরোগ বিভাগে অ্যাপয়েন্টমেন্ট নাও।", "কাল বিকেল ৩টায়", "15:00", 1, &[
        ("p", "নমস্কার, কার্ডিয়াক ক্লিনিক।"), ("a", "আগামীকাল বিকেল ৩টায় একটা অ্যাপয়েন্টমেন্ট চাই।"), ("p", "অনুগ্রহ করে রোগীর পুরো নামটা বলবেন?"), ("Q", "রোগীর পুরো নাম কি?"), ("=", "আনোয়ারা বেগম, প্রেসারের ওষুধ খান"), ("a", "রোগীর নাম আনোয়ারা বেগম।"),
        ("p", "সবকিছু নোট করা হয়েছে। আগামীকাল বিকেল ৩টায় আনোয়ারা বেগমের জন্য অ্যাপয়েন্টমেন্ট কনফার্ম করা হলো। ভালো থাকবেন, বাই।"), ("a", "ধন্যবাদ।"),
    ]),
    ("closed-ro", "Sună la dermatolog și fă-mi o programare mâine la ora 15.", "mâine la ora 15", "10:00", 2, &[
        ("p", "Bună ziua, cabinetul de dermatologie."), ("a", "Aș dori o programare mâine la ora 15."), ("p", "Mâine este închis. Putem face programarea poimâine, la ora 10:00?"), ("Q", "Clinica este închisă mâine, dar vă poate oferi o programare poimâine, la ora 10:00. Vă convine?"), ("=", "Da"),
        ("a", "Îi convine programarea pentru poimâine la ora 10:00."), ("p", "Am notat: programarea pentru domnul Ion Popescu este confirmată pentru poimâine la ora 10:00. La revedere!"), ("a", "Vă mulțumesc frumos, o seară bună!"),
    ]),
    ("spell-ar", "اتصل بالعيادة واحجز موعد مع طبيب عام بكرة الساعة 3 العصر.", "بكرة الساعة 3 العصر", "15:00", 1, &[
        ("p", "أهلاً، العيادة معك."), ("a", "أبي أحجز موعد مع طبيب عام بكرة الساعة 3 العصر لمحمد أحمد."), ("p", "تمام، يعني سجلت الاسم محمد حامد، صحيح؟"), ("a", "هو محمد أحمد. بحرف الدال في النهاية."),
        ("p", "تم تأكيد حجزك، يا محمد أحمد، مع الطبيب العام بكرة الساعة 3 العصر. شكراً لاتصالك."), ("a", "شكراً لك، مع السلامة."),
    ]),
];

/// They were put down as asked, and the owner read that the AI had agreed without their yes.
#[tokio::test]
async fn as_asked_real_calls_are_done() {
    let mut wrong = Vec::new();
    for (name, task, when, hour, n, lines) in REAL {
        for outcome in ["need_owner", "done"] {
            let mut call = Call::new(read(task, when, "book", &[], Some((when, "15:00"))));
            let mut question = "";
            for (who, text) in *lines {
                match *who {
                    "Q" => question = text,
                    "=" => call.asked(question, text).await,
                    who => call.says(who == "p", text),
                }
            }
            let v = call.offers(&at(*n, hour), json!({})).await;
            let last = lines.iter().rfind(|(who, _)| *who == "p").unwrap().1;
            let (r, e, _) = call.over(outcome, last, Some(&at(*n, hour)), json!({})).await;
            if v != ProposalVerdict::AsAsked || r.outcome != "done" || r.event.is_none() || leaves_open(&format!("{} {}", r.summary, r.details)) || e.quote_left {
                wrong.push(format!("{name} {outcome}: {v:?} {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An offer's card that nobody answered goes once it came to just what was asked.
#[tokio::test]
async fn as_asked_leaves_no_card_behind() {
    let row = &ROWS[0];
    let mut call = Call::new(read(row.task, row.when, "book", &[], Some((row.when, "15:00"))));
    call.says(false, row.task);
    call.says(true, "三點滿了，四點半可以嗎？");
    let args = json!({"action": "改四點半", "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": at(1, "16:30"), "differs": "16:30"});
    let Some((ProposalVerdict::AskOwner(ask), p)) = call.hooks.check_proposal(&args).await else { panic!("theirs to decide") };
    let q = call.hooks.proposal_question(&ask, &p).unwrap();
    let ticket = call.hooks.ask_send(&q.ask_args(), Duration::from_millis(30)).unwrap_or_else(|r| panic!("{r}"));
    call.hooks.note_offer(&ticket, &q, &p);
    let none = call.hooks.ask_wait(ticket).await;
    call.hooks.proposal_answer(&q, &p, &none);
    call.says(false, "請稍等。");
    call.says(true, "啊，剛好有人取消，明天下午三點可以了。");
    assert_eq!(call.offers(&at(1, "15:00"), json!({})).await, ProposalVerdict::AsAsked);
    call.says(true, row.booked);
    let (r, e, _) = call.over("done", row.booked, Some(&at(1, "15:00")), json!({})).await;
    assert!(r.outcome == "done" && e.questions.is_empty(), "{r:?} {:?}", e.questions);
}
