// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What a caller's "no", "don't book" or "cancel" is about. The words are the same
//! whether they mean the appointment just set, a reminder, the next visit or what a
//! friend wants, so first comes what the AI had just asked, then what the clause itself
//! is about, and the word only after that. An appointment is taken off by itself only
//! when nothing else can be meant.

use super::*;

#[cfg(test)]
mod tests;

/// Another appointment, another time they come, another place.
const ELSEWHERE: &[&str] = &[
    "other", "others", "another", "anything else", "something else", "what else", "next time", "next one", "follow up", "followup", "the rest", "elsewhere", "otra", "otro", "otras", "otros", "algo más", "nada más", "próxima vez", "lo demás", "autre", "autres", "prochaine fois", "le reste", "ailleurs",
    "andere", "anderen", "anderes", "anderer", "anderem", "nächstes mal", "nächste mal", "der rest", "outra", "outro", "outras", "outros", "próxima vez", "o resto", "altra", "altre", "altres", "pròxima vegada", "la resta", "res més",
    "khác", "lần sau", "còn lại", "yang lain", "lainnya", "satunya", "satunya lagi", "lain kali", "berikutnya", "sisanya", "التاني", "التانية", "الثاني", "الثانية", "الآخر", "الأخرى", "المرة الجاية", "المرة القادمة", "الباقي",
];
const ELSEWHERE_GLUED: &[&str] = &[
    "其他", "其它", "別的", "別家", "別間", "別處", "另一", "另外一", "另外的", "另外那", "下次", "下一次", "下回", "順便", "還有什麼", "還有沒有", "還有哪", "他の", "ほかの", "他に", "ほかに", "別の", "次回", "もう一つ", "もう一件", "よそ", "다른", "다음번", "อื่น", "ครั้งหน้า",
];
/// No other appointment: this one at another time. Taken out before [`ELSEWHERE`] is looked for.
const ANOTHER_TIME: &[&str] = &[
    "another time", "another day", "other time", "other day", "otra hora", "otro día", "otro momento", "otro horario", "autre jour", "autre heure", "autre moment", "andere zeit", "anderen tag", "anderer tag", "outra hora", "outro dia", "outro horário", "altra hora", "altre dia", "altre moment",
    "giờ khác", "ngày khác", "hari yang lain", "waktu yang lain",
];
const ANOTHER_TIME_GLUED: &[&str] = &["別的時間", "別的日子", "別的時段", "其他時間再", "他の日", "他の時間", "別の日", "別の時間", "다른시간", "다른날"];

/// What can be cancelled or left out and is no appointment.
const OBJECTS: &[&str] = &[
    "reminder", "reminders", "text message", "texts", "email", "e mail", "sms", "receipt", "invoice", "parking", "membership", "subscription", "credit card", "card", "gym", "order", "insurance", "contract", "flight", "delivery", "loan",
    "recordatorio", "mensaje", "correo", "recibo", "factura", "tarjeta", "membresía", "suscripción", "gimnasio", "pedido", "póliza", "vuelo", "rappel par", "le rappel", "un rappel", "texto", "message", "reçu", "facture", "carte", "abonnement", "adhésion", "commande", "assurance", "salle de sport",
    "erinnerung", "nachricht", "quittung", "rechnung", "parkplatz", "kreditkarte", "karte", "mitgliedschaft", "abo", "fitnessstudio", "bestellung", "versicherung", "vertrag", "flug", "lembrete", "mensagem", "nota fiscal", "cartão", "assinatura", "academia", "voo",
    "recordatori", "missatge", "rebut", "targeta", "subscripció", "gimnàs", "comanda", "assegurança", "tin nhắn", "nhắc nhở", "lời nhắc", "hóa đơn", "thẻ tín dụng", "hội viên", "đơn hàng", "bảo hiểm",
    "pengingat", "struk", "kwitansi", "parkir", "kartu", "kartu kredit", "keanggotaan", "langganan", "pesanan", "asuransi", "رسالة", "الرسالة", "تذكير", "التذكير", "فاتورة", "الفاتورة", "بطاقة", "البطاقة", "اشتراك", "الاشتراك", "اشتراكي", "عضوية", "العضوية", "الجيم", "التأمين",
];
const OBJECTS_GLUED: &[&str] = &[
    "簡訊", "短信", "提醒", "郵件", "電郵", "發票", "收據", "停車", "車位", "包廂", "信用卡", "會員", "會籍", "訂閱", "訂單", "保險", "合約", "外送", "機票", "門號", "貸款", "email", "リマイン", "メッセージ", "メール", "領収書", "駐車", "個室", "カード", "会員", "ジム", "購読", "サブスク", "注文", "保険", "契約",
    "알림", "문자", "메시지", "메일", "영수증", "주차", "카드", "회원", "헬스장", "구독", "주문", "보험", "계약", "ข้อความ", "เตือน", "ใบเสร็จ", "บัตรเครดิต", "สมาชิก", "ฟิตเนส",
];
/// They speak of what they were sent, and may mean the appointment in it.
const RECEIVED: &[&str] = &["got your", "got a", "got the", "saw your", "recibí", "reçu un", "reçu votre", "bekommen", "recebi", "he rebut", "nhận được", "dapat", "وصلتني", "جالي"];
const RECEIVED_GLUED: &[&str] = &["收到", "看到", "届い", "もらった", "받았", "받고", "ได้รับ"];

/// The AI says somebody will ring them.
const RINGS: &[&str] = &["call you back", "call you", "give you a call", "ring you", "le llame", "devuelva la llamada", "vous rappelle", "vous rappeler", "zurückrufen", "ruft sie", "lhe ligue", "ligue de volta", "li truqui", "truqui", "gọi lại", "menelepon", "telepon balik", "يتصل", "يكلمك"];
const RINGS_GLUED: &[&str] = &["回電", "回撥", "打給您", "打給你", "折り返し", "お電話いたし", "お電話差し上げ", "전화드리", "연락드리", "โทรกลับ"];
/// What else an AI asks for once a time is set, beside [`ASIDE`]: how many, what for.
const TOPICS: &[&str] = &[
    "how many", "what for", "what service", "allergies", "notes", "cuántos", "cuántas", "para qué", "qué servicio", "combien de", "quel service", "wie viele", "wofür", "welche leistung", "quantas", "quantos", "que serviço", "quants", "quantes", "quin servei", "mấy người", "bao nhiêu người", "dịch vụ nào",
    "berapa orang", "layanan apa", "keperluan", "كم شخص", "كام واحد", "الخدمة",
];
const TOPICS_GLUED: &[&str] = &["幾位", "幾個人", "人數", "多少人", "什麼項目", "哪個項目", "項目", "事由", "什麼事", "備註", "過敏", "何名", "ご用件", "メニュー", "몇분", "몇명", "용건", "어떤서비스", "กี่คน", "บริการอะไร"];

/// To make an appointment, and what it is called.
const BOOKS: &[&str] = &[
    "book", "booked", "booking", "schedule", "scheduled", "reserve", "reserved", "reservation", "appointment", "appointments", "cita", "citas", "reservar", "reserve", "reserva", "agendar", "réserver", "réservez", "réservation", "rendez", "buchen", "gebucht", "termin", "termine", "reservieren",
    "marcar", "marque", "marca", "agendamento", "consulta", "reservi", "reservis", "visita", "đặt", "lịch", "hẹn", "janji", "jadwal", "jadwalkan", "dibooking", "dipesan", "حجز", "الحجز", "أحجز", "تحجز", "تحجزش", "موعد", "الموعد", "ميعاد", "الميعاد",
];
const BOOKS_GLUED: &[&str] = &["約", "訂", "預約", "予約", "예약", "จอง", "นัด"];
/// The appointment by its name.
const NAMED_SO: &[&str] = &[
    "appointment", "booking", "reservation", "cita", "reserva", "rendez vous", "réservation", "termin", "buchung", "consulta", "agendamento", "lịch hẹn", "janji", "janji temu", "الموعد", "الحجز", "الميعاد", "موعدي", "حجزي",
];
const NAMED_SO_GLUED: &[&str] = &["預約", "訂位", "剛剛", "剛才", "剛約", "剛訂", "予約", "さっき", "先ほど", "예약", "방금", "นัด", "การจอง"];
/// Something to go with it, or to come after it.
const AS_WELL: &[&str] = &["as well", "also", "too", "también", "además", "aussi", "également", "auch", "zusätzlich", "também", "també", "thêm", "luôn", "sekalian", "juga", "كمان", "برضه", "أيضا"];
const AS_WELL_GLUED: &[&str] = &["也", "ついで", "あわせて", "추가", "같이", "ด้วยเลย"];

/// The AI asks whether what is set is right, or whether they come.
const SURE: &[&str] = &[
    "sure", "certain", "correct", "right", "go ahead", "still", "all right", "okay with you", "ok with you", "work for you", "suit you", "make it", "able to come", "can you come", "seguro", "segura", "correcto", "le parece", "le va bien", "sigue", "todavía", "êtes sûr", "êtes sûre", "es sûr", "vous convient", "toujours",
    "sicher", "richtig", "passt das", "immer noch", "certeza", "certo", "está bem", "ainda", "segur", "segura", "correcte", "li va bé", "encara", "chắc chắn", "đúng không", "được không", "vẫn", "yakin", "betul", "benar", "tetap", "masih", "متأكد", "متأكدة", "صح", "مناسب", "لسه",
];
const SURE_GLUED: &[&str] = &["確定", "這樣", "對嗎", "對吧", "好嗎", "行嗎", "沒問題嗎", "能來", "會來", "能到", "來得了", "よろしい", "間違い", "大丈夫", "それで", "お越し", "확실", "맞으", "맞나", "맞죠", "그대로", "오실수", "แน่ใจ", "ถูกต้อง", "ใช่ไหม"];

/// Not to be booked, without the booking in the words: as good an answer to "a reminder?".
const UNSET_OF_ANYTHING: &[&str] = &["scrap that", "scratch that", "don't want it after all", "nggak jadi", "enggak jadi", "tidak jadi", "gak jadi"];
const UNSET_OF_ANYTHING_GLUED: &[&str] = &["やっぱなし", "やっぱりなし", "なしでお願い", "なしにして", "なかったことに", "入れないで", "없던걸로", "없었던걸로"];
/// "No need to book" is an answer to "anything else?" as well.
const NEEDLESS: &[&str] = &["don't bother booking", "no need to book", "pas la peine de réserver", "não precisa marcar", "no cal reservar", "no hace falta reservar", "khỏi đặt"];
const NEEDLESS_GLUED: &[&str] = &["不用訂", "不用約", "不用預約", "不必訂", "不必約", "不必預約", "ไม่ต้องจอง"];
/// They come back on what they said, beside [`WAIT`].
const REVERSES: &[&str] = &["actually", "on second thought", "en realidad", "mejor", "en fait", "finalement", "eigentlich", "doch nicht", "na verdade", "de fet", "al final", "thực ra", "sebenarnya", "في الحقيقة", "بصراحة"];
const REVERSES_GLUED: &[&str] = &["其實", "還是不", "還是先不", "還是別", "算了", "やっぱ", "아니다", "그냥"];
/// And on that again.
const AFTER_ALL: &[&str] = &["book it after all", "keep it after all"];
const AFTER_ALL_GLUED: &[&str] = &["還是約", "還是訂", "還是預約", "照約", "照訂"];

/// Somebody of whom what comes next is said. Not "él", which folds to an article, nor
/// "dia", which is a day.
const THIRD: &[&str] = &["he", "she", "they", "ella", "ellos", "elle", "ils", "er", "ele", "ela", "eles", "ell", "anh ấy", "cô ấy", "bạn ấy", "dia nggak", "dia tidak", "dia gak", "mereka", "هو", "هي"];
const THIRD_GLUED: &[&str] = &["他", "她", "彼は", "彼女は", "彼が", "彼女が", "걔", "그분"];
const FIRST_GLUED: &[&str] = &["我", "咱", "私", "僕", "俺", "저", "제가"];
const FRIENDS: &[&str] = &["friend", "friends", "colleague", "coworker", "amigo", "amiga", "ami", "amie", "collègue", "freund", "freundin", "kollege", "kollegin", "colega", "amic", "bạn em", "bạn tôi", "đồng nghiệp", "teman", "صاحبي", "صديقي", "صديقتي", "زميلي"];
const FRIENDS_GLUED: &[&str] = &["朋友", "同事", "同學", "友達", "同僚", "친구", "동료", "เพื่อน"];
const SAYS_GLUED: &[&str] = &["說", "講", "言って", "라고"];

/// They ring again, or tell later.
const RINGS_AGAIN: &[&str] = &[
    "i'll call", "i will call", "call again", "call you", "call back", "let you know", "ring you", "llamaré", "vuelvo a llamar", "le llamo", "te llamo", "les llamo", "je rappelle", "je vous rappelle", "je rappellerai", "je vous appelle", "rufe ich", "ich rufe", "melde mich", "melde ich mich", "sage ich bescheid", "ligo", "eu ligo", "te ligo", "vou ligar",
    "trucaré", "li truco", "et truco", "torno a trucar", "gọi lại", "em gọi", "tôi gọi", "sẽ gọi", "saya telepon", "saya hubungi", "saya kabari", "telepon lagi", "هتصل", "سأتصل", "هكلمك", "هكلمكم", "أتصل",
];
const RINGS_AGAIN_GLUED: &[&str] = &["再打", "再跟你說", "再跟您說", "再告訴", "再通知", "再聯絡", "再回覆", "再回你", "再回您", "打來", "打電話", "連絡します", "お電話します", "電話します", "ご連絡", "전화드릴", "전화할", "전화드리", "연락드릴", "연락할", "จะโทร", "โทรมา"];
/// "If", with [`says_if`].
const IF: &[&str] = &["if", "in case", "unless", "s'il", "wenn", "falls", "caso", "se eu", "se acontecer", "se surgir", "se tiver", "se houver", "se der", "nếu", "lỡ", "kalau", "jika", "لو", "إذا"];
const IF_GLUED: &[&str] = &["如果", "要是", "萬一", "假如", "たら", "場合", "만약", "으면", "ถ้า"];

struct About {
    elsewhere: Lists,
    another_time: Lists,
    objects: Lists,
    received: Lists,
    rings: Lists,
    topics: Lists,
    books: Lists,
    named_so: Lists,
    as_well: Lists,
    sure: Lists,
    of_anything: Lists,
    needless: Lists,
    reverses: Lists,
    after_all: Lists,
    third: Lists,
    third_glued: Vec<String>,
    first_glued: Vec<String>,
    friends: Lists,
    says: Lists,
    rings_again: Lists,
    if_words: Lists,
    known: std::collections::HashSet<String>,
    known_glued: Vec<String>,
}

/// Words that go with anything, beside those known of a cancellation.
const PLAIN: &[&str] = &[
    "need", "want", "still", "again", "anymore", "any", "more", "after", "all", "now", "yet", "not", "no", "don't", "didn't", "shall", "should", "go", "ahead", "or", "but", "said", "going", "there", "here", "think", "nope", "really", "deh", "dong", "dulu", "nữa", "thôi", "không", "cần", "tidak", "nggak", "nggak", "jangan", "perlu",
    "non", "pas", "ne", "besoin", "nein", "nicht", "kein", "brauche", "brauchen", "não", "precisa", "preciso", "necesito", "falta", "hace", "cal", "gràcies", "si us plau", "ho", "em", "li", "és", "vull", "لا", "مش", "ما", "لازم", "محتاج", "عايز", "أنا", "و", "في", "على", "ده", "دي",
];
const PLAIN_GLUED: &[&str] = &[
    "需要", "還需要", "還要", "不用", "不要", "不必", "不", "沒有", "沒", "別", "有", "好了", "好", "可以", "訂", "約", "預約", "現在", "目前", "的話", "話", "會", "來", "去", "所以", "因為", "其實", "算了", "等等", "再", "先", "然後", "やっぱ", "ちょっと", "いえ", "いや", "いいえ", "不要", "いりません", "入れ", "ないで", "します", "ました",
    "그냥", "하지", "마세요", "마", "세요", "주세요", "해주세요", "할게요", "안", "요", "네", "아", "예약", "은", "는", "이", "가", "을", "를", "도", "그", "거", "해", "ก่อน", "แล้ว", "ไม่", "ต้อง", "นี้",
];

static ABOUT: LazyLock<About> = LazyLock::new(|| {
    let mut known = CANCEL_WORDS.known.clone();
    known.extend(words(&[PLAIN, BOOKS, SURE, YES, CANCEL, NO_WORD]));
    let mut known_glued: Vec<String> = CANCEL_WORDS.known_glued.iter().cloned().chain(glued(&[PLAIN_GLUED, BOOKS_GLUED].concat())).filter(|w| !w.is_empty()).collect();
    known_glued.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    About {
        elsewhere: Lists::of(ELSEWHERE, ELSEWHERE_GLUED),
        another_time: Lists::of(ANOTHER_TIME, ANOTHER_TIME_GLUED),
        objects: Lists::of(OBJECTS, OBJECTS_GLUED),
        received: Lists::of(RECEIVED, RECEIVED_GLUED),
        rings: Lists::of(RINGS, RINGS_GLUED),
        topics: Lists::of(TOPICS, TOPICS_GLUED),
        books: Lists::of(BOOKS, BOOKS_GLUED),
        named_so: Lists::of(NAMED_SO, NAMED_SO_GLUED),
        as_well: Lists::of(AS_WELL, AS_WELL_GLUED),
        sure: Lists::of(SURE, SURE_GLUED),
        of_anything: Lists::of(UNSET_OF_ANYTHING, UNSET_OF_ANYTHING_GLUED),
        needless: Lists::of(NEEDLESS, NEEDLESS_GLUED),
        reverses: Lists::of(&[REVERSES, WAIT].concat(), &[REVERSES_GLUED, WAIT_GLUED].concat()),
        after_all: Lists::of(AFTER_ALL, AFTER_ALL_GLUED),
        third: Lists::of(THIRD, &[]),
        third_glued: glued(THIRD_GLUED),
        first_glued: glued(FIRST_GLUED),
        friends: Lists::of(FRIENDS, FRIENDS_GLUED),
        says: Lists::of(REPORTS, SAYS_GLUED),
        rings_again: Lists::of(RINGS_AGAIN, RINGS_AGAIN_GLUED),
        if_words: Lists::of(IF, IF_GLUED),
        known,
        known_glued,
    }
});

fn is_thai(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F))
}

/// Written without spaces between the words, or, in Korean, with endings on them.
fn is_glued(text: &str) -> bool {
    is_thai(text) || text.chars().any(|c| matches!(c as u32, 0x1100..=0x11FF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF))
}

/// [`clauses_of`]; Thai has spaces where others have commas.
fn split(text: &str) -> Vec<&str> {
    clauses_of(text).flat_map(|c| if is_thai(c) { c.split_whitespace().collect() } else { vec![c] }).collect()
}

/// What `text` has beside `said`, the time and words that go with anything: what it is
/// about, when that is something of its own.
fn own_words(text: &str, said: &[&Lists], at: NaiveDateTime) -> Vec<String> {
    let (spaced, compact) = said.iter().fold((fold_spaced(text), fold_compact(text)), |(s, c), list| list.cut(&s, &c));
    if !is_glued(text) {
        return spaced.split_whitespace().filter(|t| !ABOUT.known.contains(*t) && !is_time_word(t, at)).map(str::to_string).collect();
    }
    let mut out = Vec::new();
    for piece in cut_time(&compact, at).split_whitespace() {
        let (mut rest, mut own) = (piece, String::new());
        while let Some(c) = rest.chars().next() {
            if let Some(next) = begins(rest, &ABOUT.known_glued) {
                out.extend((!own.is_empty()).then(|| std::mem::take(&mut own)));
                rest = next;
            } else {
                own.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out.extend((!own.is_empty()).then_some(own));
    }
    out
}

/// Of another appointment than this one.
fn of_another(text: &str) -> bool {
    let (spaced, compact) = ABOUT.another_time.cut(&fold_spaced(text), &fold_compact(text));
    ABOUT.elsewhere.is_in(&spaced, &compact)
}

/// What the AI's last words leave the caller to answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Put {
    Nothing,
    /// Whether what is set is right.
    It,
    /// Whether to cancel or change it: a no keeps it.
    Undo,
    /// Whether there is anything else.
    More,
    /// Whether to make another appointment.
    Extra,
    /// A reminder, a name, how many, or anything else of its own.
    Thing,
}

pub(super) struct Before<'a> {
    pub(super) put: Put,
    /// The words that ask it.
    words: &'a str,
}

pub(super) fn before(ai: &str, at: NaiveDateTime) -> Before<'_> {
    let a = &*ABOUT;
    let lines = lines_of(ai);
    let asks = |s: &str| is_question(s) || sentences(s, at, None).iter().any(|s| s.asks);
    let questions: Vec<Before> = lines.iter().copied().filter(|s| asks(s)).map(|q| asked(q, at)).collect();
    // One on the appointment itself is the one that counts.
    if let Some(i) = questions.iter().position(|q| q.put == Put::It).or(questions.len().checked_sub(1)) {
        return questions.into_iter().nth(i).unwrap_or(Before { put: Put::It, words: "" });
    }
    // "I'll send you a reminder" is answered like a question.
    let words = lines.last().and_then(|s| split(s).pop()).unwrap_or_default();
    let offers = (has(&a.objects, words) || has(&a.rings, words)) && !has(&ASKED.done[2], words);
    Before { put: if offers { Put::Thing } else { Put::Nothing }, words }
}

/// What the question `q` is about.
fn asked(q: &str, at: NaiveDateTime) -> Before<'_> {
    let a = &*ABOUT;
    // "You're booked for Tuesday, would you like a reminder?" asks for the reminder.
    let last = split(q).pop().unwrap_or(q);
    let more = |s: &str| has(&ASKED.other, s) || of_another(s);
    let words = if more(last) || !own_words(last, &[], at).is_empty() { last } else { q };
    let (books, object) = (has(&a.books, words), has(&a.objects, words));
    let put = if (wants_cancel(words) || speaks_of_moving(words)) && !object && !more(words) {
        Put::Undo
    } else if has(&WORDS_KEEP, words) && !object {
        Put::It
    } else if books && (more(words) || has(&a.as_well, words) || crate::booking::wants_another(words)) {
        Put::Extra
    } else if has(&ASKED.other, words) {
        Put::More
    } else if object || of_another(words) || has(&ASKED.aside, words) || has(&a.topics, words) || has(&a.rings, words) {
        Put::Thing
    } else if speaks_of(words, at, &[]) || has(&a.sure, words) || own_words(words, &[], at).is_empty() {
        Put::It
    } else if books {
        Put::Extra
    } else {
        Put::Thing
    };
    Before { put, words }
}

impl Before<'_> {
    /// `text` speaks of the very thing that was asked about: "dyeing, not yet" after
    /// "shall I book you in for dyeing as well?".
    fn takes_up(&self, text: &str, at: NaiveDateTime) -> bool {
        if !matches!(self.put, Put::Thing | Put::Extra) {
            return false;
        }
        let (spaced, compact) = (fold_spaced(self.words), fold_compact(self.words));
        let glued = is_glued(text);
        own_words(text, &[&ASKED.unset], at).iter().any(|w| if glued { compact.contains(w.as_str()) } else { w.chars().count() > 3 && spaced.contains(&format!(" {w} ")) })
    }
}

/// What a clause is about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Aim {
    This,
    Unsure,
    Other,
}

/// A clause of the caller's.
pub(super) struct Part<'a> {
    pub(super) text: &'a str,
    sentence: &'a str,
    /// The sentence asks.
    asks: bool,
    /// By the thing it names, or the one named right before it: "the reminder, cancel that".
    aim: Aim,
}

pub(super) fn parts(turn: &str, at: NaiveDateTime) -> Vec<Part<'_>> {
    let a = &*ABOUT;
    let mut out = Vec::new();
    for sentence in turn.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '…', '\n', ';', '；']).filter(|s| s.chars().any(char::is_alphanumeric)) {
        let asks = is_question(sentence) || sentences(sentence, at, None).iter().any(|s| s.asks);
        let mut before = Aim::This;
        for text in split(sentence) {
            let object = has(&a.objects, text) && !has(&a.received, text);
            let own = if of_another(text) || (object && !has(&a.named_so, text)) {
                Aim::Other
            } else if object {
                Aim::Unsure
            } else {
                Aim::This
            };
            let aim = if own == Aim::This && !has(&a.named_so, text) { before } else { own };
            let judges = has(&ASKED.unset, text) || has(&ASKED.rethink, text) || wants_cancel(text) || Clause::new(text, at, None).says_no();
            before = match own {
                _ if judges => Aim::This,
                Aim::This => before,
                _ if object => Aim::Other,
                _ => Aim::Unsure,
            };
            out.push(Part { text, sentence, asks, aim });
        }
    }
    out
}

/// "If", in a language where it is not "yes" without its accent.
fn says_if(text: &str) -> bool {
    let plain_si = || text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "si");
    has(&ABOUT.if_words, text) || (plain_si() && !Clause::new(text, NaiveDateTime::default(), None).says_si())
}

/// It may come to that one day, and they would ring again: "if something comes up I'll
/// call to cancel", "how do I cancel if I can't come?".
fn some_day(p: &Part) -> bool {
    says_if(p.sentence) && (p.asks || has(&ABOUT.rings_again, p.sentence))
}

/// "Don't book", said in `text`. "Đúng, đặt" (right, book it) folds to the same as "đừng đặt".
fn unsets(text: &str) -> bool {
    has(&ASKED.unset, text) && (!fold_spaced(text).contains(" dung dat ") || text.to_lowercase().contains("đừng"))
}

/// Who does not want it, when that is somebody else: "my husband says he is not coming
/// along" is no word on theirs.
fn of_somebody(p: &Part, turn: &str) -> Aim {
    let a = &*ABOUT;
    let compact = fold_compact(p.text).replace("其他", " ");
    let last = |list: &[String]| list.iter().filter_map(|w| compact.rfind(w.as_str())).max();
    let third = last(&a.third_glued).is_some_and(|i| last(&a.first_glued).is_none_or(|n| n < i)) || a.third.is_in(&fold_spaced(p.text), "");
    let friend = has(&a.friends, p.text);
    if !third && !friend {
        return Aim::This;
    }
    // "He says not to book" may be said of theirs.
    let said_after = last(&a.third_glued).map_or_else(|| has(&a.says, p.text), |i| a.says.is_in("", &compact[i..]));
    if !said_after || has(&a.friends, turn) { Aim::Other } else { Aim::Unsure }
}

/// Whether `turn`, said after `ai`, takes the appointment set at `at` back in so many words.
/// Some(false): it says so of something, and that may be this one. None: it does not, or of
/// something else.
pub(super) fn takes_off(ai: &str, turn: &str, at: NaiveDateTime) -> Option<bool> {
    let a = &*ABOUT;
    let before = before(ai, at);
    let list = parts(turn, at);
    let reversed = has(&a.reverses, turn);
    let answers = list.first().is_some_and(|p| bare_no(p.text) || has(&ASKED.no_more, p.text));
    let mut found = None;
    for (i, p) in list.iter().enumerate() {
        if p.asks || !unsets(p.text) || some_day(p) {
            continue;
        }
        let aim = match p.aim {
            Aim::This if before.takes_up(p.text, at) => Aim::Other,
            Aim::This => of_somebody(p, turn),
            aim => aim,
        };
        let anything = has(&a.of_anything, p.text);
        let sure = match (aim, before.put) {
            (Aim::Other, _) => continue,
            (Aim::Unsure, _) => false,
            (_, Put::Nothing | Put::It | Put::Undo) => true,
            (_, Put::More) if has(&a.needless, p.text) && !reversed => continue,
            (_, Put::More) => (reversed || puts_off(turn) || has(&ASKED.rethink, turn)) && !(answers && !reversed),
            (_, Put::Thing) if anything && !reversed => continue,
            (_, Put::Thing) => reversed && !anything,
            (_, Put::Extra) if !reversed => continue,
            (_, Put::Extra) => false,
        };
        // "The other one no more, don't book": what was just spoken of is meant as well as not.
        let led = i > 0 && list[i - 1].sentence == p.sentence && list[i - 1].aim == Aim::Other;
        let own = own_words(p.text, &[&ASKED.unset], at);
        let beyond = names_beyond(p.text, &[at]);
        let back = list[i + 1..].iter().any(|p| has(&a.after_all, p.text));
        found = Some(found.unwrap_or(false) || (sure && !led && own.is_empty() && !beyond && !back));
    }
    found
}

/// `turn` asks for the appointment itself to be cancelled, and not for what the AI had
/// just asked about or what they had just spoken of.
pub(super) fn cancels_it(ai: &str, turn: &str, at: NaiveDateTime) -> bool {
    let named = || has(&ABOUT.named_so, turn) || names_exactly(turn, at, &[]);
    let elsewhere = matches!(before(ai, at).put, Put::Thing | Put::Extra) && !named();
    !elsewhere && parts(turn, at).iter().any(|p| p.aim == Aim::This && !some_day(p) && Clause::new(p.text, at, None).cancels())
}
