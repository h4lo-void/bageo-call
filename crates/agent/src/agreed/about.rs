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
    "其他", "其它", "其餘", "剩下的", "別的", "別家", "別間", "別處", "另一", "另外一", "另外的", "另外那", "下次", "下一次", "下回", "順便", "還有什麼", "還有沒有", "還有哪", "他の", "ほかの", "他に", "ほかに", "別の", "次回", "もう一つ", "もう一件", "よそ", "다른", "다음번", "อื่น", "ครั้งหน้า",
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
const AS_WELL: &[&str] = &["as well", "also", "too", "también", "además", "aussi", "également", "auch", "zusätzlich", "também", "també", "đặt thêm", "hẹn thêm", "sekalian", "juga", "كمان", "برضه", "أيضا"];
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
const IF: &[&str] = &["if", "in case", "unless", "s'il", "wenn", "falls", "caso", "se eu", "se acontecer", "se surgir", "se tiver", "se houver", "se der", "nếu", "kalau", "jika", "لو", "إذا"];
const IF_GLUED: &[&str] = &["如果", "要是", "萬一", "假如", "たら", "場合", "만약", "으면", "ถ้า"];

/// They cannot be there then, whatever they were asked.
const NOT_COMING: &[&str] = &[
    "can't make it", "cannot make it", "can't come", "cannot come", "can't go", "not coming", "not going", "won't be coming", "won't be able", "won't make it", "can't be there", "not available", "unavailable", "i'm busy", "out of town", "tied up", "have to work", "something came up", "too early", "too late",
    "no voy", "ya no voy", "je ne viens pas", "je ne viendrai pas", "ich komme nicht", "komme doch nicht", "não vou mais", "não vou não", "ja no vinc", "no vindré", "không đi nữa", "nggak jadi datang", "tidak jadi datang", "مش جاي", "مش جاية",
    "no puedo ir", "no puedo venir", "no podré", "no voy a poder", "estoy ocupado", "estoy ocupada", "demasiado temprano", "demasiado tarde", "peux pas venir", "peux pas y aller", "ne pourrai pas", "pourrai pas", "pas disponible", "suis occupé", "suis occupée", "empêché", "empêchée", "trop tôt", "trop tard",
    "nicht kommen", "keine zeit", "verhindert", "schaffe es nicht", "schaffe ich nicht", "kann da nicht", "zu früh", "zu spät", "não posso ir", "não vou poder", "não consigo ir", "não poderei", "estou ocupado", "estou ocupada", "muito cedo", "muito tarde", "no puc venir", "no puc anar", "no hi podré", "estic ocupat", "estic ocupada", "massa d'hora",
    "không đến được", "không đi được", "không tới được", "đang bận", "bị bận", "bận rồi", "bận việc", "nggak bisa datang", "tidak bisa datang", "gak bisa datang", "nggak bisa hadir", "tidak bisa hadir", "sibuk", "مش هقدر", "مش حقدر", "لن أتمكن", "لا أستطيع الحضور", "مشغول", "مشغولة", "مش هعرف أجي",
];
const NOT_COMING_GLUED: &[&str] = &[
    "沒空", "沒有空", "沒時間", "沒有時間", "不能去", "不能來", "不能到", "去不了", "來不了", "到不了", "不來了", "來不及", "趕不", "走不開", "抽不出", "撞期", "衝突", "冇空", "唔得閒", "去唔到", "嚟唔到", "有事", "那天不行", "那天不能", "那時不行", "時間不行", "太早", "太晚", "這麼早", "這麼晚",
    "行けな", "行けませ", "伺えませ", "都合が悪", "都合がつか", "用事が", "予定が入", "無理", "못가", "못갈", "갈수없", "바빠", "바쁠", "시간이없", "시간없", "일이있", "ไปไม่ได้", "มาไม่ได้", "ไม่ว่าง",
];
/// They cannot, or it may not do: an answer when they were asked whether they can.
const CANNOT: &[&str] = &[
    "can't", "cannot", "couldn't", "won't work", "no puedo", "no podemos", "peux pas", "pouvons pas", "kann nicht", "kann ich nicht", "geht nicht", "não posso", "não dá", "no puc", "không được", "không thể", "tidak bisa", "nggak bisa", "gak bisa", "مش هينفع", "ما أقدر", "لا أستطيع", "مش ممكن",
];
const CANNOT_GLUED: &[&str] = &["不行", "不可以", "不能", "不方便", "沒辦法", "沒法", "唔得", "唔方便", "できな", "できませ", "難し", "厳し", "だめ", "ダメ", "안돼", "안될", "안됩", "어려", "곤란", "ไม่ได้", "ไม่สะดวก"];
/// The AI asks whether they can, or it may.
const CAN_THEY: &[&str] = &[
    "can i", "can it", "can this", "can my", "can you", "could i", "could it", "could you", "may i", "would you mind", "puede", "podría", "puedo", "me da", "pouvez", "pourriez", "puis je", "können", "könnten", "kann ich", "dürfte", "darf ich", "pode", "poderia", "posso", "pot", "podria", "puc", "có thể", "bisa", "boleh", "ممكن",
];
const CAN_THEY_GLUED: &[&str] = &["可以", "可不可以", "能", "方便", "いただけ", "もらえ", "伺っても", "よろしいです", "수있", "주시", "될까", "ได้ไหม"];
/// The AI offers something: to think about it, or to let it be, answers that.
const OFFERS: &[&str] = &[
    "would you like", "do you want", "do you need", "shall i", "should i", "want me to", "quiere", "desea", "necesita", "le mando", "le envío", "voulez", "souhaitez", "désirez", "besoin", "je vous envoie", "möchten", "wollen", "soll ich", "brauchen", "quer", "gostaria", "deseja", "precisa", "mando", "envio",
    "vol", "voldria", "necessita", "muốn", "có cần", "anh cần", "chị cần", "cần em", "nhé", "mau", "perlu", "ingin", "تحب", "عايز", "محتاج", "تريد", "أبعت", "أبعتلك",
];
const OFFERS_GLUED: &[&str] = &["要不要", "需要", "要幫", "幫您", "幫你", "想要", "要一起", "しますか", "お送り", "必要", "いかが", "なさいますか", "드릴까", "필요", "원하", "ไหม"];
/// They can do without, or do not want; what comes with it is what they mean.
const WITHOUT: &[&str] = &[
    "no need", "don't need", "do not need", "not necessary", "don't want", "without", "no necesito", "no hace falta", "no es necesario", "no quiero", "sin", "pas besoin", "pas la peine", "pas de", "sans", "brauche", "brauchen", "nicht nötig", "ohne", "kein", "keine", "keinen", "não precisa", "não preciso", "não é necessário", "não quero", "sem",
    "no cal", "no necessito", "no vull", "sense", "không cần", "khỏi", "tidak perlu", "tidak usah", "nggak usah", "nggak perlu", "gak usah", "tanpa", "مش لازم", "مش محتاج", "مش عايز", "لا داعي", "بدون", "من غير",
];
const WITHOUT_GLUED: &[&str] = &["不用", "不要", "不必", "不需要", "唔使", "唔好", "唔要", "なしで", "いりませ", "要りませ", "必要ありませ", "必要な", "필요없", "없이", "ไม่ต้อง", "ไม่เอา"];
/// "No" to an offer, in other words.
const NO_THANKS: &[&str] = &["not really", "not right now", "not that i know", "i don't think so", "no need", "no creo", "por ahora no", "pas vraiment", "pas pour l'instant", "je ne crois pas", "nicht wirklich", "im moment nicht", "acho que não", "por enquanto não", "ara no", "no cal", "chưa cần", "belum", "belum perlu", "no worries"];
const NO_THANKS_GLUED: &[&str] = &["目前沒有", "目前不用", "暫時不用", "先不用", "今は", "特に", "아직", "ยังไม่"];

/// Just that: the rest is left out, and the appointment is kept.
const ONLY_THAT: &[&str] = &["just", "only", "solo", "sólo", "solamente", "juste", "seulement", "nur", "só o", "só a", "só quero", "apenas", "només", "nomes", "chỉ", "saja", "aja", "hanya", "cukup", "بس", "فقط"];
const ONLY_THAT_GLUED: &[&str] = &["就好", "就可以", "就行", "只要", "只剪", "而已", "だけ", "のみ", "만", "แค่", "เท่านั้น"];
/// They, or whose it is, will see to it: nothing is asked of this side.
const MYSELF: &[&str] = &["myself", "herself", "himself", "themselves", "yo mismo", "yo misma", "ella misma", "él mismo", "moi même", "lui même", "elle même", "selbst", "selber", "eu mesmo", "eu mesma", "ela mesma", "ele mesmo", "jo mateix", "jo mateixa", "tự hủy", "tự gọi", "tự làm", "sendiri", "بنفسي", "بنفسها", "بنفسه"];
const MYSELF_GLUED: &[&str] = &["自己會", "會自己", "自己去", "自己打", "自分で", "本人から", "직접", "เองค่ะ", "เองครับ", "ด้วยตัวเอง"];
/// It was or may be cancelled, by somebody else.
const IS_OFF: &[&str] = &[
    "cancelled", "canceled", "cancelada", "cancelado", "anulada", "anulado", "est annulé", "été annulé", "soit annulé", "être annulé", "abgesagt", "storniert", "cancel lada", "cancel lat", "anul lada", "anul lat", "bị hủy", "hủy chưa", "dibatalkan", "batal", "اتلغى", "يتلغي", "ملغي", "اتلغت",
];
const IS_OFF_GLUED: &[&str] = &["被取消", "取消了嗎", "取消了沒", "被你們取消", "キャンセルされ", "キャンセルにな", "取り消され", "취소됐", "취소된", "취소되", "취소될까봐", "ถูกยกเลิก"];
const WORRIES: &[&str] = &["afraid", "worried", "worry", "hope", "miedo", "preocupa", "temo", "espero", "peur", "crains", "inquiète", "inquiet", "j'espère", "angst", "befürchte", "sorge", "hoffe", "medo", "preocupado", "preocupada", "receio", "pateixo", "em sợ", "tôi sợ", "sợ bị", "lo bị", "takut", "khawatir", "خايف", "خايفة", "قلقان", "أخشى"];
/// 「我怕你們把我的預約取消了」: what they fear the shop did.
const FEARS_YOU_GLUED: &[&str] = &["怕你們", "怕你把", "怕您把", "怕店家", "擔心你們", "擔心你把", "擔心您把", "擔心店家"];
const WORRIES_GLUED: &[&str] = &["怕", "擔心", "希望沒", "心配", "不安", "걱정", "까봐", "กลัว", "กังวล"];
/// To be passed on to the owner: what follows is a message.
const TELLS: &[&str] = &[
    "tell him", "tell her", "tell them", "tell mr", "tell ms", "let him know", "let her know", "dígale", "dile", "avísele", "decirle", "dites lui", "dis lui", "prévenez", "sagen sie ihm", "sagen sie ihr", "ausrichten", "richten sie", "diga a ele", "diga ao", "diga para", "avise", "avisa", "digui li", "digues li", "avisi",
    "nói với", "báo với", "nhắn với", "nhắn anh", "nhắn chị", "bilang", "sampaikan", "beritahu", "kasih tahu", "قوله", "قولها", "بلغه", "بلغها", "أبلغ",
];
const TELLS_GLUED: &[&str] = &["跟他說", "跟她說", "轉告", "轉達", "告訴", "幫我說", "麻煩跟", "幫我跟", "伝え", "お伝", "전해", "말씀해", "ฝากบอก", "บอกคุณ"];
/// A friend's own appointment, or the friend wants that.
const OF_A_FRIEND: &[&str] = &[
    "friend s", "friend wants", "friend needs", "friend said", "colleague s", "colleague wants", "mi amiga quiere", "mi amigo quiere", "de mi amigo", "de mi amiga", "de mon ami", "de mon amie", "mon ami veut", "mon amie veut", "meines freundes", "meiner freundin", "mein freund will", "meine freundin will", "do meu amigo", "da minha amiga", "meu amigo quer", "minha amiga quer",
    "del meu amic", "de la meva amiga", "la meva amiga vol", "el meu amic vol", "của bạn em", "của bạn tôi", "bạn em muốn", "bạn tôi muốn", "janji teman", "teman saya mau", "بتاع صاحبي", "ميعاد صاحبي", "موعد صديقي", "صاحبي عايز",
];
const OF_A_FRIEND_GLUED: &[&str] = &["朋友的", "朋友要", "朋友想", "同事的", "同事要", "同事想", "同學的", "友達の", "友達が", "同僚の", "同僚が", "친구예약", "친구가", "친구의", "동료예약", "ของเพื่อน", "เพื่อนอยาก"];

struct About {
    not_coming: Lists,
    cannot: Lists,
    can_they: Lists,
    offers: Lists,
    without: Lists,
    no_thanks: Lists,
    only_that: Lists,
    myself: Lists,
    is_off: Lists,
    worries: Lists,
    tells: Lists,
    of_a_friend: Lists,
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
    "más", "mais", "plus", "més", "mehr", "need", "want", "still", "again", "anymore", "any", "more", "after", "all", "now", "yet", "not", "no", "don't", "didn't", "shall", "should", "go", "ahead", "or", "but", "said", "going", "there", "here", "think", "nope", "really", "deh", "dong", "dulu", "nữa", "thôi", "không", "cần", "tidak", "nggak", "nggak", "jangan", "perlu", "saya", "aku", "kami", "anda", "hari", "vostè", "jo",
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
        not_coming: Lists::of(NOT_COMING, NOT_COMING_GLUED),
        cannot: Lists::of(CANNOT, CANNOT_GLUED),
        can_they: Lists::of(CAN_THEY, CAN_THEY_GLUED),
        offers: Lists::of(OFFERS, OFFERS_GLUED),
        without: Lists::of(WITHOUT, WITHOUT_GLUED),
        no_thanks: Lists::of(NO_THANKS, NO_THANKS_GLUED),
        only_that: Lists::of(ONLY_THAT, ONLY_THAT_GLUED),
        myself: Lists::of(MYSELF, MYSELF_GLUED),
        is_off: Lists::of(IS_OFF, IS_OFF_GLUED),
        worries: Lists::of(WORRIES, WORRIES_GLUED),
        tells: Lists::of(TELLS, TELLS_GLUED),
        of_a_friend: Lists::of(OF_A_FRIEND, OF_A_FRIEND_GLUED),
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
    // "I'll send you a reminder", "I'll add a massage as well" are answered like a question.
    let words = lines.last().and_then(|s| split(s).pop()).unwrap_or_default();
    let offers = (has(&a.objects, words) || has(&a.rings, words) || of_another(words) || a.as_well.is_in(&fold_spaced(words), "")) && !has(&ASKED.done[2], words);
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
    // "Shall I cancel the one on Friday?", "the old one?"
    let another = names_beyond(words, &[at]) || has(&WORDS.earlier, words);
    let put = if (wants_cancel(words) || speaks_of_moving(words)) && !object && !more(words) {
        if wants_cancel(words) && another { Put::Thing } else { Put::Undo }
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
    let (spaced, compact) = NOT_SURE_YET.courtesy.cut(&fold_spaced(text), &fold_compact(text));
    let plain_si = || !has(&NOT_SURE_YET.courtesy, text) && text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "si");
    ABOUT.if_words.is_in(&spaced, &compact) || (plain_si() && !Clause::new(text, NaiveDateTime::default(), None).says_si())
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
/// just asked about, what they had just spoken of or one they had before.
pub(super) fn cancels_it(ai: &str, turn: &str, at: NaiveDateTime) -> bool {
    let named = || has(&ABOUT.named_so, turn) || names_exactly(turn, at, &[]);
    let before = before(ai, at);
    // Asked whether to cancel another one, "the appointment" is that one.
    let elsewhere = matches!(before.put, Put::Thing | Put::Extra) && (wants_cancel(before.words) || !named());
    !elsewhere && !has(&WORDS.earlier, turn) && parts(turn, at).iter().any(|p| p.aim == Aim::This && !some_day(p) && Clause::new(p.text, at, None).cancels())
}

/// Whether `part`, which speaks of cancelling, may mean one of `known`, the appointments
/// it can be about. Only [`Aim::This`] asks for that in words that mean nothing else.
fn cancel_aim(before: &Before, list: &[Part], part: &Part, turn: &str, known: &[NaiveDateTime]) -> Aim {
    let a = &*ABOUT;
    let at = known.first().copied().unwrap_or_default();
    let named = has(&a.named_so, part.text);
    if some_day(part) || part.aim == Aim::Other || before.takes_up(part.text, at) {
        return Aim::Other;
    }
    let cancels = Clause::new(part.text, at, None).cancels();
    // "Shall I cancel the reminder?" "Yes, cancel it."
    if before.put == Put::Thing && wants_cancel(before.words) && cancels && !named {
        return Aim::Other;
    }
    let said = fold_compact(part.text);
    if FEARS_YOU_GLUED.iter().any(|w| said.contains(&fold_compact(w))) && said.contains(&fold_compact("取消了")) && !said.contains(&fold_compact("幫我")) {
        return Aim::Other;
    }
    // "I'm afraid it was cancelled", "has it been cancelled?"; not "can it be cancelled?".
    if has(&a.is_off, part.text) && ((part.asks && !has(&a.can_they, part.sentence)) || has(&a.worries, part.sentence)) {
        return Aim::Other;
    }
    if has(&a.of_a_friend, part.text) || (has(&a.myself, turn) && !named) {
        return Aim::Other;
    }
    // "Tell him Friday's dinner is cancelled."
    if names_beyond(part.text, known) && (has(&a.tells, turn) || of_somebody(part, turn) == Aim::Other) {
        return Aim::Other;
    }
    // "Cancel the dyeing, just the haircut": that one stays.
    let own = |p: &Part| !own_words(p.text, &[&a.only_that], at).is_empty();
    if own(part) && !named && list.iter().any(|p| !std::ptr::eq(p, part) && has(&a.only_that, p.text) && own(p)) {
        return Aim::Other;
    }
    if cancels && part.aim == Aim::This { Aim::This } else { Aim::Unsure }
}

/// The caller asks in `turn`, said after `ai`, for one of `known` to be cancelled, or for
/// something that may be one.
pub(super) fn may_cancel(ai: &str, turn: &str, known: &[NaiveDateTime]) -> bool {
    let at = known.first().copied().unwrap_or_default();
    let (before, list) = (before(ai, at), parts(turn, at));
    list.iter().any(|p| wants_cancel(p.text) && cancel_aim(&before, &list, p, turn, known) != Aim::Other)
}

/// Whether the appointment set at `at` still stands has to be asked after `turn`, said
/// after `ai`: they cannot come, want to think, or say no to it. Some(false): it was asked
/// whether to cancel or change it, and they say no to that. A no to anything else the AI
/// asked is none to the appointment, nor is one that says what they can do without.
pub(super) fn doubts(ai: &str, turn: &str, at: NaiveDateTime) -> Option<bool> {
    let a = &*ABOUT;
    let (before, list) = (before(ai, at), parts(turn, at));
    let of_its_own = matches!(before.put, Put::Thing | Put::Extra);
    let offered = of_its_own && has(&a.offers, before.words);
    // "See you then." "No, thank you."
    let leaving = before.put == Put::Nothing && took_leave(ai) && !names_in_full(ai, at);
    let names_other = |text: &str| speaks_of_another(text, at) && !speaks_of(text, at, &[]);
    let (mut keeps, mut agreed) = (None, false);
    for p in &list {
        // 「確認好了對不對？」 has no 不對 in it.
        let plain = ASKS_GLUED.iter().fold(p.text.to_string(), |said, w| said.replace(w, " "));
        let c = Clause::new(&plain, at, None);
        let other = p.aim == Aim::Other || before.takes_up(p.text, at);
        let but = agreed && !of_its_own && c.is_but();
        agreed |= c.says_yes();
        if some_day(p) {
            continue;
        }
        if wants_cancel(p.text) {
            let asks_how = p.asks && has(&ASKED.aside, p.sentence);
            if !asks_how && cancel_aim(&before, &list, p, turn, &[at]) != Aim::Other {
                return Some(true);
            }
            continue;
        }
        let (spaced, compact) = WORDS.no_no.cut(&c.spaced, &c.compact);
        if p.aim != Aim::Other && a.not_coming.is_in(&spaced, &compact) && !names_other(p.text) {
            return Some(true);
        }
        if other {
            continue;
        }
        if p.asks {
            // Asking for another time; not whether it is done.
            let done = WORDS.if_done.is_in(&fold_spaced(p.sentence), &fold_compact(p.sentence)) && (has(&WORDS.earlier, p.sentence) || !names_other(p.sentence));
            if !done && (speaks_of_moving(p.text) || names_other(p.text)) {
                return Some(true);
            }
            continue;
        }
        if but || (has(&ASKED.rethink, p.text) && !offered) {
            return Some(true);
        }
        if names_other(p.text) {
            continue;
        }
        if a.cannot.is_in(&spaced, &compact) {
            if !(of_its_own && has(&a.can_they, before.words)) {
                return Some(true);
            }
            continue;
        }
        // "Don't book" was looked at before ([`takes_off`]).
        if !c.says_no() || unsets(p.text) {
            continue;
        }
        let bare = bare_no(p.text) || has(&ASKED.no_more, p.text) || (before.put != Put::It && has(&a.no_thanks, p.text));
        match before.put {
            Put::Undo if bare => keeps = Some(false),
            Put::More | Put::Thing | Put::Extra if bare => {}
            Put::Nothing if bare && leaving => {}
            Put::Thing | Put::Extra => {}
            _ if !bare && has(&a.without, p.text) && !own_words(p.text, &[&a.without], at).is_empty() => {}
            _ => return Some(true),
        }
    }
    keeps
}

// ----- a yes that is not one yet

/// They look at their own calendar or ask somebody first, or know only later.
const STILL_TO_SEE: &[&str] = &[
    "depending on", "depends on", "según", "selon", "je nach", "depèn", "tùy vào", "còn tùy", "tergantung", "حسب", "على حسب", "double check", "let me look", "let me confirm", "let me ask", "i'll check", "i will check", "i'll have to check", "have to look", "need to look", "got to look", "gotta look", "must look", "have to see", "need to see", "have to wait for", "need to wait for", "must wait for", "have to sort", "need to sort", "have to find", "need to find", "waiting to hear", "waiting for my", "tengo que esperar", "tengo que ver", "tengo que mirar", "estoy esperando", "espero a que", "dois attendre", "j'attends que", "dois voir", "muss warten", "muss sehen", "muss schauen", "warte noch", "tenho que esperar", "tenho que ver", "estou esperando", "estou à espera", "need to know if", "need to know whether", "have to know if", "necesito saber si", "besoin de savoir si", "preciso saber se", "check my", "check with my", "i need to ask", "i have to ask", "i'll confirm later", "once i know", "when i know", "once i'm sure", "when i'm sure", "as soon as i know",
    "déjeme confirmar", "déjeme revisar", "déjeme mirar", "déjeme consultar", "déjame revisar", "déjame confirmar", "tengo que confirmar", "tengo que preguntar", "tengo que revisar", "lo confirmo luego", "le confirmo luego", "se lo confirmo luego", "le confirmo más tarde", "revisar mi", "reviso mi", "cuando lo sepa", "cuando esté seguro", "cuando esté segura",
    "je dois confirmer", "je dois demander", "je dois regarder", "il faut que je", "je confirme plus tard", "je vous confirme plus tard", "je vous redis", "je regarde mon", "que je regarde mon", "quand je serai sûr", "quand je serai sûre", "dès que je sais",
    "ich muss noch", "muss das noch", "ich schaue noch", "schaue noch mal", "ich prüfe", "ich frage noch", "muss ich noch", "wenn ich es weiß", "sobald ich es weiß", "sobald ich weiß", "wenn ich sicher bin", "vou confirmar", "deixa eu confirmar", "deixa eu checar", "preciso confirmar", "preciso checar", "preciso perguntar", "tenho que confirmar", "tenho que perguntar",
    "confirmo depois", "confirmo mais tarde", "quando eu souber", "quando tiver certeza", "ho he de mirar", "ho he de confirmar", "he de mirar", "he de confirmar", "he de consultar", "he de preguntar", "deixi'm mirar", "deixa'm mirar", "ho confirmo després", "li confirmo després", "quan ho sàpiga", "quan estigui segur", "quan estigui segura",
    "để em coi", "để em kiểm tra", "để tôi kiểm tra", "để anh kiểm tra", "để chị kiểm tra", "để em hỏi", "để tôi hỏi", "em kiểm tra lịch", "tôi kiểm tra lịch", "chắc rồi em", "khi nào chắc", "xác nhận sau", "saya cek", "aku cek", "saya pastikan", "pastikan dulu", "tanya dulu", "saya tanya", "saya konfirmasi", "konfirmasi lagi nanti", "kalau sudah pasti", "kalau sudah yakin",
    "هتأكد", "بتأكد", "سأتأكد", "أتأكد", "هشوف", "هسأل", "لما أعرف", "أراجع جدولي",
];
const STILL_TO_SEE_GLUED: &[&str] = &[
    "看天氣", "看情況", "看狀況", "看那天", "看我能不能", "天気次第", "都合次第", "状況次第", "물어봐야", "확인해야", "봐야알", "我再確認", "我確認一下", "我先確認", "我要先確認", "我還要確認", "我得確認", "我得先確認", "我需要先確認", "讓我確認", "再確認一下行", "再確認看看", "確定了再", "確定後再", "確定之後再", "確定的話再", "確認了再", "確認後再", "確認完再", "確認好再", "問了再", "問過再", "問完再", "我查一下", "我對一下", "我看看", "我問問", "等我確",
    "確認してから", "もう一度確認し", "予定を確認", "予定を見て", "スケジュールを", "手帳を見", "決まったら", "決まり次第", "はっきりしたら", "聞いてみ", "聞いてから", "확인하고", "확인후", "확인되면", "정해지면", "확실해지면", "물어보고", "일정보고", "ขอเช็ก", "ขอเช็ค", "ขอดูตาราง", "ขอถาม", "ถ้าแน่ใจแล้ว",
];
/// They have not decided, only listened, want it left open or say when they will know; and
/// a yes with that is hope. The other languages: [`super::tongues`].
const UNDECIDED: &[&str] = &[
    "undecided", "haven't made up my mind", "come back to you", "leave it with me", "don't lock it", "run through my diary", "go through my diary", "go through my calendar", "run through my calendar", "keep it flexible", "keep things open", "rather not fix", "rather not commit", "weighing it", "weighing up", "on the fence", "in two minds", "clear it with", "run it past", "run this past", "confirm that with you later", "confirm it with you later", "tell you tomorrow", "tell you later", "let you know tomorrow", "answer you tomorrow", "get back to you", "not made up my mind", "was listening", "keep it open", "leave it open", "leave that open", "keep my options open", "don't want to commit", "not ready to commit", "without committing", "don't book it yet", "don't book yet", "let's not settle", "let's not lock", "don't lock it in", "not lock it in", "don't finalize", "let's not finalize", "not finalize it", "not sure yet", "not certain yet", "decide later", "still deciding", "still thinking", "think about it", "think it over",
    "sleep on it", "confirm later", "confirm it later", "confirm with you later", "confirm nearer", "confirm closer", "let you know for sure", "let you know later", "let you know if i can", "let you know whether", "call back to confirm", "call you to confirm", "call again to confirm", "ring back to confirm", "scratch that", "i take that back", "hold off on",
    "aún no decido", "todavía no decido", "le confirmo", "cuadrar los turnos", "cuadrar mis turnos", "cuadrar el horario", "mantenerlo abierto", "dejarlo en el aire", "prefiero no cerrar", "mejor no cerrar", "le diré algo", "te diré algo", "ya le digo", "ya te digo", "le digo mañana", "le digo algo", "le contesto mañana", "te contesto mañana", "que lo mire", "que lo consulte", "que lo piense", "que lo hable", "sin decidir", "solo estaba escuchando", "solo estoy escuchando", "déjelo abierto", "déjalo abierto", "dejarlo abierto", "sin compromiso", "sin comprometerme", "no lo cerremos", "no cerremos", "no lo cierre todavía", "no lo cierres todavía", "todavía no lo cierre", "todavía no lo cierres", "aún no lo cierre", "no quiero comprometerme", "no es definitivo", "aún no es seguro", "todavía no es seguro", "confirmo después", "confirmo luego", "confirmo más tarde", "confirmo mañana", "luego te confirmo",
    "luego le confirmo", "después te confirmo", "después le confirmo", "ya te confirmo", "ya le confirmo", "te confirmaré", "le confirmaré", "se lo confirmaré", "llamo para confirmar", "llamaré para confirmar",
    "j'écoutais", "laisser ouvert", "vous tiens au courant", "te tiens au courant", "poser ma journée", "poser un congé", "poser mes congés", "garder ouvert", "pas fixer", "ne pas bloquer", "que j'en discute", "que j'en parle", "que je demande", "que je vérifie", "vous redirai", "te redirai", "vous redis", "vous dirai demain", "vous dis demain", "attends la réponse", "attends une réponse", "attends mon planning", "laissez ouvert", "laisser en suspens", "sans m'engager", "ne bloquez pas", "on ne bloque pas", "ne fixons rien", "ne fixons pas", "sans engagement", "pas encore sûr", "pas encore sûre", "je vous confirmerai", "je te confirmerai", "je confirmerai", "je vous confirme demain", "pour confirmer plus tard", "je rappellerai pour confirmer", "je vous rappelle pour confirmer",
    "höre nur zu", "offen lassen", "offen halten", "offenhalten", "nicht fixieren", "noch nicht fixieren", "lieber nicht fix", "gebe ihnen morgen bescheid", "sage ihnen morgen bescheid", "ihnen morgen bescheid", "ihnen später bescheid", "dir morgen bescheid", "warte noch auf", "warte auf den dienstplan", "warte auf meinen", "offenlassen", "noch nicht festmachen", "nicht festmachen", "noch nicht eintragen", "noch nicht buchen", "lassen sie es offen", "noch offen", "unverbindlich", "nicht festlegen", "noch nicht fest", "noch nicht sicher", "bestätige es später", "bestätige später", "bestätige ich später", "sage noch bescheid", "gebe noch bescheid", "sage ihnen noch bescheid", "gebe ihnen noch bescheid", "melde mich zur bestätigung",
    "só a ouvir", "só estava a ouvir", "manter em aberto", "prefiro não fechar", "melhor não fechar", "depois eu te aviso", "depois te aviso", "depois lhe digo", "amanhã eu aviso", "amanhã te aviso", "amanhã lhe digo", "estou à espera da", "estou esperando a", "só estava ouvindo", "estava só ouvindo", "deixar em aberto", "deixa em aberto", "não feche ainda", "não fecha ainda", "não vamos fechar", "não marque ainda", "não marca ainda", "deixe em aberto", "sem compromisso", "não quero me comprometer", "sem me comprometer", "ainda não é certo", "ainda não está certo", "não está decidido", "depois confirmo", "depois te confirmo", "depois lhe confirmo", "mais tarde confirmo", "ligo para confirmar", "ligo pra confirmar",
];
/// "Not" and, a few words on, "decided": in whatever words they put it. What stands right after
/// that may be what they have not decided on: "what colour I want", 「要剪多短」.
const NOT_YET_DONE: &[&str] = &["not", "never", "nothing", "haven't", "hasn't", "isn't", "didn't", "wasn't", "don't", "no", "nada", "tampoco", "pas", "rien", "nicht", "nichts", "kein", "keine", "não", "nem"];
const DECIDED: &[&str] = &[
    "decided", "decide", "decision", "agreed", "agree", "settled", "firm", "definite", "final", "decidido", "decidida", "decido", "decidí", "decisión", "acordado", "definitivo", "definitiva", "décidé", "décidée", "décidés", "décision", "tranché", "définitif", "entschieden", "entscheidung", "entscheiden", "zugesagt", "ausgemacht", "vereinbart", "fest", "decidi", "decidida", "decisão", "definido", "combinei",
];
const DECIDED_ON: &[&str] = &[
    "what", "which", "how", "who", "where", "about", "on", "between", "whether", "if", "qué", "que", "cuál", "cómo", "entre", "sobre", "el", "la", "quel", "quelle", "quoi", "comment", "le", "sur", "was", "welche", "welchen", "welches", "wie", "wer", "über", "qual", "quais", "como", "o", "a",
];
/// They were only asking, or only listened.
const ONLY: &[&str] = &["only", "just", "merely", "solo", "sólo", "solamente", "nomás", "juste", "seulement", "nur", "bloß", "só", "apenas", "somente"];
const ASKING: &[&str] = &[
    "asking", "enquiring", "inquiring", "listening", "preguntaba", "preguntando", "consultaba", "consultando", "escuchaba", "escuchando", "averiguando", "demandais", "écoutais", "renseignais", "erkundigen", "erkundigt", "informieren", "gefragt", "zugehört", "perguntando", "perguntar", "ouvindo", "ouvir", "consultando",
];
const NOT_YET_GLUED: &[&str] = &["還沒有", "還沒", "還未", "沒有", "沒", "仲未", "未", "尚未", "まだ", "아직", "안", "못"];
const DECIDED_GLUED: &[&str] = &["決定", "確定", "說好", "講好", "談好", "想好", "答應", "敲定", "定案", "諗好", "定", "決め", "決ま", "確定", "정해", "정한", "정하", "결정", "확정", "약속"];
/// After those: that is what it is about. 「要不要」 and the time are the appointment.
const DECIDED_ON_GLUED: &[&str] = &["要剪", "要做", "要染", "要點", "要吃", "要用", "要選", "要帶", "要幾", "要哪", "要什麼", "哪", "什麼", "顏色", "幾位", "幾個人", "人數"];
const ONLY_ASKED_GLUED: &[&str] = &["先問問看", "問問看而已", "問問而已", "問一下而已", "只是問", "只是想問", "只是先問", "先了解一下", "聞いただけ", "聞いてみただけ", "確認しただけ", "聞きたかっただけ", "물어본거", "여쭤본거", "물어만", "듣기만"];
const CONSIDERS_GLUED: &[&str] = &["還在考慮", "正在考慮", "在考慮", "仲考慮緊", "考慮中", "검토중", "고민중", "고민하고"];

/// It is only hoped, or not known: no yes, and nothing against one that is set.
const HOPED: &[&str] = &[
    "hopefully", "presumably", "more or less", "roughly speaking", "leaning towards", "last word on", "in principle", "tentatively", "provisionally", "loosely", "pencil it", "for the time being", "as things stand", "a hundred percent", "100 percent", "hundred percent sure", "believe that could", "believe it could", "believe that should", "that could work", "that might work", "should be doable", "in theory", "with any luck", "fingers crossed", "all being well", "touch wood", "no estoy seguro", "no estoy segura", "más o menos", "probablemente", "posiblemente", "seguramente sí", "en principio", "de momento sí", "por ahora sí", "provisionalmente", "de forma provisional", "tentativamente", "ojalá", "en teoría", "si todo va bien", "pas certain", "pas certaine", "plus ou moins", "probablement", "sans doute", "sûrement oui", "a priori", "en principe", "normalement oui", "provisoirement", "sous réserve", "pour l'instant oui", "en théorie", "j'espère", "si tout va bien", "hoffentlich", "mehr oder weniger", "so ungefähr", "wahrscheinlich", "vermutlich", "höchstwahrscheinlich", "sollte sich ausgehen", "sollte sich bei mir ausgehen", "müsste sich ausgehen", "im prinzip", "prinzipiell", "grundsätzlich", "unter vorbehalt", "vorläufig", "erst mal ja", "erstmal ja", "voraussichtlich", "i guess", "i suppose", "i think so", "should be fine", "should be alright", "should be okay", "should be ok", "should be all right", "should be good", "should work", "i think it should", "i think that should", "i think it's okay", "i think it's fine", "i think it'll be", "nothing firm", "can't say yet", "stays open", "stay open", "only when", "only if", "supongo", "me imagino que", "creo que sí", "creo que está", "creo que estaría", "creo que podría", "me parece que sí", "debería estar bien", "sin cerrar", "je suppose", "j'imagine", "je pense que oui", "je pense que c'est bon", "je pense que ça ira", "je crois que oui", "ça devrait aller", "en attente", "müsste eigentlich", "müsste gehen", "ich denke schon", "müsste passen", "müsste klappen", "sollte passen", "sollte gehen", "sollte klappen", "dürfte passen", "ich glaube schon", "erst mal offen", "nichts festes", "acho que sim", "acho que dá", "acho que deve", "acho que está", "acho que pode", "deve dar", "suponho", "imagino que", "por enquanto", "deixa aberto", "theoretisch", "wenn alles gut geht", "tomara", "em teoria", "mais ou menos", "provavelmente", "possivelmente", "em princípio", "a princípio", "provisoriamente", "por enquanto sim", "à partida", "se tudo der certo",
];
const HOPED_GLUED: &[&str] = &["差不多這樣", "大概這樣", "喬班", "だいたいそんな", "だいたいそれ", "たらですけど", "たらですが", "대충", "暫定", "暫時這樣", "先暫時", "原則上", "基本上可以", "喬一下", "喬看看", "喬時間", "一応それで", "一応お願い", "一応大丈夫", "仮でお願い", "まだ仮", "仮押さえ", "とりあえずそれで", "とりあえずお願い", "일단은요", "일단그렇게", "일단은그렇게", "우선은", "잠정", "임시로", "應該都得", "應該差不多", "應該得", "沒問題的話", "順利的話", "理論上", "落實", "應該可以吧", "應該行吧", "應該是可以", "我想應該", "大概可以", "大丈夫だと思", "いいと思", "說不準", "說不定", "先放著", "先放一邊", "先擱著", "定死", "才知道", "才算數", "おそらく", "何とも言え", "とりあえず置い", "미정", "일단그대로", "아마", "해야알"];
/// To a word on the appointment itself this puts it off.
const SOME_OTHER_TIME_GLUED: &[&str] = &["之後再說", "以後再說", "到時候再說", "到時再說", "晚點再說"];
const UNDECIDED_GLUED: &[&str] = &[
    "給你答覆", "給您答覆", "再確定一下", "再確認一下跟", "여쭤봐야", "再答覆", "明天跟你說", "明天跟您說", "晚點跟你說", "晚點跟您說", "明天回你", "明天回覆", "排班出來", "班表出來", "お返事します", "お返事いたします", "返事します", "返事させて", "シフトが出", "말씀드릴게요", "알려드릴게요", "답드릴게요", "나와봐야",
    "還沒想好", "還不確定", "未諗好", "唔敢寫實", "唔好寫實", "未寫得實", "寫唔到實", "唔敢講實", "未講得實", "到時再算啦", "到時再算喇", "諗下先", "諗吓先", "諗多陣", "我諗下", "只是在聽", "只是聽聽", "聽聽而已", "隨便問問", "只是問問", "先保留彈性", "先開著", "先空著", "先別定", "先不定", "先不要定", "先不要確定", "先不要敲定", "不急著定", "不用特意留", "不用特別留", "不用先留", "唔使特別留", "唔使留", "先不麻煩你", "再跟你確認", "再跟您確認", "再和你確認", "再和您確認", "再向你確認", "再同你確認", "到時候確認", "到時再確認", "到時候再確認", "到時確認",
    "再打電話確認", "再打來確認", "再來確認", "確認行程", "覆實", "再覆你", "再覆返", "覆返你", "再回覆", "到時候看", "到時候再看", "到時再睇", "再睇下", "睇下先", "睇下嗰陣", "我睇下", "睇情況", "睇返", "看情況", "等我睇", "要睇下", "遲啲再", "遲些再", "過後再", "再想想", "再想一下", "想一想再", "再考慮",
    "まだ決め", "まだ決ま", "まだ確定しない", "まだ押さえない", "まだ予約しない", "決めてな", "決めかね", "決まってな", "聞いていただけ", "聞いてただけ", "聞いているだけ", "保留にし", "保留で", "まだ迷って", "はっきり決め", "まだはっきり", "まだ言えな", "まだ言えませ", "るか分からな", "るかわからな", "るか分かりませ", "るかわかりませ", "未定", "改めて確認", "後で確認", "あとで確認", "後日確認", "改めてご連絡", "改めて連絡", "分かり次第", "わかり次第",
    "아직결정", "아직잡지", "아직예약하지", "아직확정하지", "확정하지말", "결정을못", "결정못", "못정했", "안정했", "정하지못", "정하지않", "확정된건아니", "확정된게아니", "확정은아니", "확실하지않", "확실하게결정", "듣고만있", "그냥듣고", "열어두", "보류해", "보류할", "나중에확인", "더생각", "생각해보고", "생각좀", "없었던걸로",
];
/// Whether the owner is all right with it: whose yes it takes, and what they are to say.
const OWNERS: &[&str] = &[
    "the boss", "your boss", "boss", "the owner", "the manager", "your manager", "der chef", "die chefin", "dem chef", "ihr chef", "le patron", "le responsable", "la responsable", "la patronne", "el jefe", "la jefa", "el encargado", "el dueño", "su jefe", "o chefe", "o patrão", "o responsável", "o dono",
];
const OWNERS_GLUED: &[&str] = &["老闆", "店長", "負責人", "主管", "責任者", "オーナー", "上の方", "관리자", "담당자"];
const SAYS_YES: &[&str] = &[
    "agree", "agrees", "approve", "approves", "confirm", "check", "decide", "sign off", "okay with", "ok with", "zustimmen", "bestätigen", "freigeben", "absegnen", "nachfragen", "okay geben", "valider", "valide", "son accord", "confirmer", "vérifier", "aprobar", "aprobarla", "autorizar", "visto bueno", "dar el ok", "confirmar", "consultar", "verificar", "aprovar", "autorizar", "dar o ok",
];
const SAYS_YES_GLUED: &[&str] = &["同意", "確認", "決定", "答應", "批准", "點頭", "承認", "許可", "동의", "확인", "허락", "승인"];

/// They ask somebody, talk to them or look something up before it is a yes: one of these
/// and, a few words on, one of those ("I'll" … "ask").
const INTENDS: &[&str] = &[
    "i'll", "i will", "i have to", "i've got to", "i need to", "i must", "i should", "i'd better", "i gotta", "i gotta go", "i'm going to", "i'm gonna", "let me", "we'll", "we have to", "we need to", "must", "has to", "needs to", "ich", "muss", "wir", "voy a", "vamos a", "tengo que", "debo", "necesito", "déjame", "déjeme", "tendré que",
    "je vais", "je dois", "j'ai besoin de", "il faut", "on va", "on doit", "faut", "vou", "vamos", "preciso", "tenho que", "tenho de", "deixa eu", "deixe me", "tem que", "eu",
];
const ASKS_ABOUT: &[&str] = &[
    "ask", "check", "talk to", "talk with", "talk it", "talk about it", "speak to", "speak with", "discuss", "consult", "verify", "double check", "think", "see if", "see whether", "find out", "run it", "run this", "run that", "decide", "sleep on", "frage", "frag", "fragen", "nachfragen", "bespreche", "besprechen", "kläre", "klären", "abklären", "absprechen", "checke", "checken",
    "prüfe", "prüfen", "rede", "reden", "spreche", "sprechen", "nachsehen", "nachschauen", "schaue", "schau", "überlege", "überlegen", "abstimmen", "vergleiche", "preguntar", "preguntarle", "preguntarlo", "consultar", "consultarlo", "hablar con", "hablarlo", "revisar", "verificar", "pensarlo", "comprobar", "checar", "demander", "consulter", "parler", "vérifier", "réfléchir", "discuter", "voir avec", "regarder",
    "perguntar", "falar com", "conversar", "checar", "ver com", "pensar", "conferir", "discutir",
];
/// The same in one word.
const ASKS_FIRST_ITSELF: &[&str] = &[
    "check first", "ask first", "ask my wife", "ask my husband", "ask my boss", "talk it over", "run it by", "le pregunto a", "pregunto primero", "primero pregunto", "primero consulto", "primero hablo", "lo consulto", "lo hablo", "hablo con mi", "consulto con", "lo pregunto", "je demande à", "je demande d'abord", "j'en parle", "j'en parlerai", "je lui en parle", "je consulte", "je demanderai",
    "rücksprache", "frage erst", "erst fragen", "erst nachfragen", "erst mal fragen", "pergunto primeiro", "primeiro pergunto", "pergunto para", "pergunto pra", "pergunto ao", "pergunto à", "falo com a minha", "falo com o meu", "falo primeiro", "consulto a", "consulto o", "converso com",
];
const ASKS_FIRST_ITSELF_GLUED: &[&str] = &[
    "先問", "問我太太", "問我老婆", "問我先生", "問我老公", "問我家人", "問我媽", "問我爸", "問我主管", "問我老闆", "問太太", "問老婆", "問先生的意", "問老公", "先跟我", "跟我太太說", "跟我老婆說", "跟我先生說", "跟我老公說", "先查一下", "先看一下", "先確認", "に聞いて", "に聞きま", "先に確認", "물어볼게", "물어봐", "여쭤보", "의논", "얘기해보고", "이야기해보고",
    "얘기해볼", "이야기해볼", "먼저확인", "먼저물어", "먼저얘기",
];
/// Korean "that will do, I do not need it" after a yes that only shows they listen; not of
/// something else.
const NOT_NEEDED_KO: &[&str] = &["필요없", "됐습니다괜찮"];
const NOT_NEEDED_ELSE_KO: &[&str] = &["다른건필요없", "다른거는필요없", "다른거필요없", "더필요없", "더는필요없", "따로필요없", "그외필요없", "확인필요없", "확인은필요없", "문자필요없", "문자는필요없", "더이상필요없"];

/// It is this side that they ask.
const ASKS_US: &[&str] = &[
    "i wanted to ask", "i want to ask you", "i also wanted to ask", "i wanted to know", "i'd like to know", "i was wondering", "just to double check", "just double checking", "just to check", "just to confirm", "wanted to check", "let me ask you", "can i ask you", "may i ask", "i have to ask you", "i must ask you", "just wanted to ask", "quería preguntar", "quería preguntarle", "quería saber", "quisiera saber", "me gustaría saber", "necesito saber si debo", "necesito saber si tengo que", "necesito saber si hay que", "necesito saber cómo", "necesito saber cuánto", "solo para confirmar", "quería preguntarte", "quisiera preguntar", "le quería preguntar", "me gustaría preguntar", "je voulais demander", "je voulais vous demander", "je voulais savoir", "je voudrais savoir", "j'aimerais savoir", "je voulais aussi savoir", "je voulais aussi demander", "je voulais aussi vous demander", "juste pour vérifier", "je voulais te demander", "je peux vous demander", "ich wollte noch fragen", "ich wollte fragen", "ich wollte auch fragen", "ich wollte auch noch fragen", "ich wollte sie noch fragen", "ich wollte sie fragen", "wollte auch fragen", "wollte noch fragen", "wollte ich fragen", "wollte ich auch noch fragen", "ich wollte noch wissen", "ich wollte wissen", "ich würde gern wissen", "ich würde gerne wissen", "nur zur sicherheit", "ich wollte nur fragen", "wollte ich noch fragen", "darf ich fragen", "darf ich noch fragen", "ich möchte noch fragen", "queria perguntar", "gostava de perguntar", "queria saber", "gostava de saber", "gostaria de saber", "preciso saber se tenho", "preciso saber se devo", "preciso saber quanto", "só para confirmar", "gostaria de perguntar", "posso perguntar",
];
/// The same with nobody named after it.
const ASKS_US_LAST: &[&str] = &["i have to ask", "i need to ask", "i must ask", "let me ask", "i'll ask", "i want to ask", "tengo que preguntar", "je dois demander", "muss ich fragen", "tenho que perguntar", "preciso perguntar"];

/// They will ring or tell, and nothing of what.
const RINGS_BACK: &[&str] = &[
    "i'll call you", "i'll call again", "i'll get back", "i'll let you know", "le llamo", "te llamo", "les llamo", "vuelvo a llamar", "le aviso", "te aviso", "je vous rappelle", "je rappelle", "je vous tiens au courant", "ich rufe", "rufe ich", "rufe", "ich melde mich", "melde ich mich", "gebe ihnen bescheid", "te ligo", "eu ligo", "ligo de volta", "volto a ligar",
    "li truco", "et truco", "torno a trucar", "ja li dic", "l'aviso", "em gọi lại", "tôi gọi lại", "em báo lại", "tôi báo lại", "saya telepon lagi", "saya hubungi lagi", "saya kabari", "هكلمك", "هتصل بيك", "أتصل بك", "سأتصل بك", "هرد عليك", "أرد عليك",
];
const RINGS_BACK_GLUED: &[&str] = &[
    "再打電話給你", "再打電話給您", "再打給你", "再打給您", "我再打來", "我再打過來", "再跟你說", "再跟您說", "跟你說", "跟您說", "再告訴你", "再告訴您", "再通知你", "再通知您", "再回你", "再回您", "再回覆你", "再回覆您", "再打來", "またお電話", "改めてお電話", "かけ直し", "다시전화", "다시연락", "전화드릴게요", "연락드릴게요", "จะโทรกลับ", "จะโทรมาใหม่", "แล้วจะโทรมา",
];
/// Done before they tell ([`asks_first`]).
const FIRST_THEN: &[&str] = &["問了", "問過", "問完", "問一下", "看了", "看過", "查了", "確認", "確定", "商量", "討論", "決定"];
/// Asked of the AI, not said of themselves.
const FOR_ME_GLUED: &[&str] = &["나중에확인문자", "확인문자", "나중에확인메일", "幫我確認", "替我確認", "給我確認", "跟我確認", "和我確認", "向我確認", "幫我查", "幫我看一下時間", "幫我看一下", "幫我看", "幫我留意"];
/// When they will, which is nothing of what about.
const SOON: &[&str] = &[
    "later", "tomorrow", "soon", "tonight", "back", "luego", "mañana", "más", "tarde", "después", "plus", "tard", "demain", "bientôt", "später", "morgen", "noch", "nochmal", "mal", "wieder", "depois", "amanhã", "mais", "demà", "sau", "mai", "ngày", "nanti", "besok", "lagi", "بعدين", "بكرة", "تاني",
];
const SOON_GLUED: &[&str] = &["晚一點", "晚點", "待會", "等一下", "之後", "明天", "改天", "過幾天", "過兩天", "回頭", "後で", "後ほど", "明日", "나중에", "내일", "이따가", "이따"];

/// "If …" that is a courtesy.
const COURTESY: &[&str] = &[
    "if possible", "if that's ok", "be great if", "be good if", "be lovely if", "genial si", "wäre super wenn", "wäre toll wenn", "wäre schön wenn", "wäre nett wenn", "serait bien si", "serait super si", "serait gentil si", "seria ótimo se", "seria bom se", "if that's okay", "if that's fine", "if that's alright", "if you don't mind", "if you can", "if you could", "if i may", "if you like", "if you want", "if it's not too much", "if it's no trouble", "if so", "if not", "si es posible", "si no le importa", "si puede", "si le parece", "si quiere", "si no es molestia", "si possible", "si ça ne vous dérange", "si vous voulez", "s'il vous plaît", "s'il te plaît",
    "wenn möglich", "wenn es geht", "wenn sie möchten", "se possível", "se não se importar", "se puder", "se quiser", "si és possible", "si li sembla", "si us plau", "nếu được", "nếu có thể", "kalau bisa", "kalau boleh", "jika bisa", "jika memungkinkan", "لو سمحت", "لو سمحتي", "لو ممكن", "لو تكرمت", "إذا ممكن",
];
const COURTESY_GLUED: &[&str] = &[
    "可以的話", "方便的話", "行的話", "不麻煩的話", "如果可以", "如果方便", "如果能", "ok的話", "よければ", "よろしければ", "できれば", "であれば", "でしたら", "だったら", "よかったら", "そしたら", "괜찮으시면", "괜찮으면", "가능하면", "가능하시면", "되시면", "ถ้าได้", "ถ้าเป็นไปได้", "ถ้าอย่างนั้น", "ถ้างั้น",
];
/// "If …" that says what they would ring about.
const MATTERS: &[&str] = &[
    "problem", "problems", "anything", "question", "questions", "you need", "let me know", "problema", "duda", "problème", "question", "besoin", "frage", "fragen", "etwas", "dúvida", "dubte", "vấn đề", "có gì", "masalah", "ada apa", "مشكلة", "حاجة", "سؤال",
];
const MATTERS_GLUED: &[&str] = &["問題", "有事", "事情", "聯絡", "需要", "變動", "何か", "連絡", "電話", "문제", "무슨", "연락", "전화", "ปัญหา"];
/// What begins a condition; "si", "se" and "nếu" are told apart in [`condition`].
const ON_CONDITION: &[&str] = &["if", "s'il", "unless", "provided", "providing", "assuming", "as long as", "siempre que", "a menos que", "salvo que", "sauf si", "à condition", "once my", "once the", "once i", "once we", "once he", "once she", "wenn", "falls", "sofern", "solange", "vorausgesetzt", "caso", "desde que", "sempre que", "miễn là", "kalau", "jika", "asal", "asalkan", "بشرط", "لو", "إذا"];

struct NotYet {
    still_to_see: Lists,
    undecided: Lists,
    hoped: Lists,
    another_time: Lists,
    owners: Lists,
    says_yes: Lists,
    intends: Vec<String>,
    asks_about: Vec<String>,
    not_needed: (Lists, Lists),
    first: Vec<String>,
    for_me: Lists,
    rings_back: Lists,
    soon: Lists,
    courtesy: Lists,
    matters: Lists,
    on_condition: Vec<String>,
}

static NOT_SURE_YET: LazyLock<NotYet> = LazyLock::new(|| NotYet {
    still_to_see: Lists::of(&[STILL_TO_SEE, ASKS_FIRST_ITSELF].concat(), &[STILL_TO_SEE_GLUED, ASKS_FIRST_ITSELF_GLUED].concat()),
    undecided: Lists::of(UNDECIDED, UNDECIDED_GLUED),
    hoped: Lists::of(HOPED, HOPED_GLUED),
    another_time: Lists::of(&[], SOME_OTHER_TIME_GLUED),
    owners: Lists::of(OWNERS, OWNERS_GLUED),
    says_yes: Lists::of(SAYS_YES, SAYS_YES_GLUED),
    intends: INTENDS.iter().map(|w| fold_spaced(w)).collect(),
    asks_about: ASKS_ABOUT.iter().map(|w| fold_spaced(w)).collect(),
    not_needed: (Lists::of(&[], NOT_NEEDED_KO), Lists::of(&[], NOT_NEEDED_ELSE_KO)),
    first: glued(FIRST_THEN),
    for_me: Lists::of(&[], FOR_ME_GLUED),
    rings_back: Lists::of(RINGS_BACK, RINGS_BACK_GLUED),
    soon: Lists::of(SOON, SOON_GLUED),
    courtesy: Lists::of(COURTESY, COURTESY_GLUED),
    matters: Lists::of(MATTERS, MATTERS_GLUED),
    on_condition: ON_CONDITION.iter().map(|w| fold_spaced(w)).chain([" condition ".to_string()]).collect(),
});

/// `clause` folded, without what says that they ask this side: "I have to ask: are you a real
/// person?" "I wanted to ask whether …"
fn but_asking_us(clause: &str) -> String {
    let spaced = ASKS_US.iter().fold(fold_spaced(clause), |text, w| text.replace(&fold_spaced(w), " "));
    ASKS_US_LAST.iter().map(|w| fold_spaced(w)).find_map(|w| spaced.strip_suffix(w.as_str()).map(|rest| format!("{rest} "))).unwrap_or(spaced)
}

/// Without "still", "first" and the like, which stand anywhere in "I have to ask".
fn without_first(spaced: &str) -> String {
    const FIRST: &[&str] = &["still", "first", "just", "quickly", "also", "really", "probably", "noch", "erst", "zuerst", "schnell", "kurz", "auch", "aber", "todavia", "aun", "primero", "antes", "encore", "d", "abord", "aussi", "ainda", "primeiro", "tambem"];
    format!(" {} ", spaced.split_whitespace().filter(|w| !FIRST.contains(w)).collect::<Vec<_>>().join(" "))
}

/// Without what is asked of the AI: "have a look for me".
pub(super) fn without_requests(spaced: &str, compact: &str) -> (String, String) {
    NOT_SURE_YET.for_me.cut(spaced, compact)
}

/// "I'll check my calendar", "I'll ring once I know": it is not settled with that.
pub(super) fn still_to_see(turn: &str) -> bool {
    // "Please check it for me" asks the AI to.
    let spaced: String = split(turn).into_iter().map(but_asking_us).collect();
    // "I still have to look at the roster."
    let spaced = format!("{spaced} {}", without_first(&spaced));
    let (spaced, compact) = without_requests(&spaced, &fold_compact(turn));
    NOT_SURE_YET.still_to_see.is_in(&spaced, &compact) || has(&NOT_SURE_YET.undecided, turn) || has(&NOT_SURE_YET.hoped, turn) || not_decided(turn) || split(turn).iter().any(|c| asks_first(c) || intends_to_ask(c)) || tongues::settles_later(turn)
}

/// How many come, what for: something to go with an appointment.
pub(super) fn names_a_topic(text: &str) -> bool {
    has(&ABOUT.topics, text)
}

/// It is to stay open, or only hoped, in so many words.
pub(super) fn says_undecided(turn: &str) -> bool {
    has(&NOT_SURE_YET.undecided, turn) || has(&NOT_SURE_YET.hoped, turn)
}

/// The owner has yet to say yes, says the AI: "Sam needs to confirm it first".
pub(super) fn waits_for_owner(sentence: &str) -> bool {
    const WAITS: &[&str] = &[
        "needs to confirm", "need to confirm it with", "has to confirm", "must confirm", "have to confirm it with", "will need to confirm", "doit confirmer", "doit d'abord confirmer", "doit valider", "muss das noch bestätigen", "muss es noch bestätigen", "muss noch bestätigen", "muss erst bestätigen", "tiene que confirmar", "tiene que confirmarlo", "debe confirmar", "debe confirmarlo", "precisa confirmar", "tem de confirmar", "tem que confirmar",
        "nunggu konfirmasi", "menunggu konfirmasi", "tunggu konfirmasi", "phải xác nhận", "chờ xác nhận",
    ];
    const WAITS_GLUED: &[&str] = &["要先確認", "還要確認", "需要確認過", "確認を取って", "確認が必要", "확인을받아", "확인이필요", "ต้องรอยืนยัน", "รอการยืนยัน"];
    static LISTS: LazyLock<Lists> = LazyLock::new(|| Lists::of(WAITS, WAITS_GLUED));
    has(&LISTS, sentence)
}

/// "Not", and at most four words on "decided"; or "only", and "asking" soon after it. Without
/// what it is that they have not decided on, when that is something else.
fn not_decided(turn: &str) -> bool {
    let one_of = |list: &[&str], w: &str| list.iter().any(|x| fold_spaced(x).trim() == w);
    let in_words = |clause: &str| {
        let spaced = fold_spaced(clause);
        let list: Vec<&str> = spaced.split_whitespace().collect();
        let not = |w: &str| NOT_YET_DONE.iter().any(|x| fold_spaced(x).trim() == w) || matches!(w, "haven" | "hasn" | "isn" | "didn" | "wasn" | "don");
        let near = |first: &[&str], then: &[&str], within: usize| {
            (0..list.len()).filter(|i| if first.is_empty() { not(list[*i]) } else { one_of(first, list[*i]) }).any(|i| (i + 1..list.len().min(i + 1 + within)).filter(|n| one_of(then, list[*n])).any(|n| !list.get(n + 1).is_some_and(|w| one_of(DECIDED_ON, w))))
        };
        near(&[], DECIDED, 5) || near(ONLY, ASKING, 3)
    };
    let glued = |clause: &str| {
        let compact = fold_compact(clause);
        let fold = |list: &[&str]| -> Vec<String> { list.iter().map(|w| fold_compact(w)).collect() };
        if fold(ONLY_ASKED_GLUED).iter().chain(&fold(CONSIDERS_GLUED)).any(|w| compact.contains(w.as_str())) {
            return true;
        }
        let (then, on) = (fold(DECIDED_GLUED), fold(DECIDED_ON_GLUED));
        fold(NOT_YET_GLUED).iter().any(|w| {
            compact.match_indices(w.as_str()).any(|(i, _)| {
                let rest = &compact[i + w.len()..];
                then.iter().any(|d| rest.find(d.as_str()).is_some_and(|n| rest[..n].chars().count() <= 3 && !on.iter().any(|o| rest[n + d.len()..].starts_with(o.as_str()))))
            })
        })
    };
    split(turn).iter().any(|c| if is_glued(c) { glued(c) } else { in_words(c) })
}

/// The AI asks when.
static WHEN_ASKED: LazyLock<Lists> = LazyLock::new(|| {
    Lists::of(
        &["when", "what time", "which day", "wann", "welche uhrzeit", "um wie viel uhr", "welchen tag", "cuándo", "qué hora", "qué día", "quand", "quelle heure", "quel jour", "quando", "que horas", "que dia"],
        &["什麼時候", "幾點", "哪一天", "哪天", "いつ", "何時", "언제", "몇시"],
    )
});

/// `turn`, said after `ai` once the one at `at` was set, says in so many words that they have
/// not made up their mind on it. Not what answers a question of its own, nor "the rest
/// another time" to "anything else?". `elsewhere`: the AI speaks a language whose questions
/// are not told apart here.
pub(super) fn is_left_open(ai: &str, turn: &str, at: NaiveDateTime, elsewhere: bool) -> bool {
    let before = before(ai, at);
    // "Gibt es sonst noch etwas, wobei ich Ihnen helfen kann?"
    let more = lines_of(ai).last().is_some_and(|q| is_question(q) && has(&ASKED.other, q));
    let put = if more { Put::More } else { before.put };
    let says = |turn: &str| {
        let (spaced, compact) = without_requests(&fold_spaced(turn), &fold_compact(turn));
        NOT_SURE_YET.undecided.is_in(&spaced, &compact) || not_decided(turn)
    };
    // "And when would you like to come?" "Let's leave that open."
    if matches!(put, Put::Thing | Put::Extra) && !has(&WHEN_ASKED, ai) {
        return (elsewhere && tongues::settles_later(turn)) || goes_on(turn, at).is_some_and(|rest| (says(&rest) || tongues::settles_later(&rest)) && !of_another(&rest) && !before.takes_up(&rest, at));
    }
    if put == Put::More && has(&ASKED.other, turn) {
        return false;
    }
    says(turn) || tongues::settles_later(turn) || (put != Put::More && has(&NOT_SURE_YET.another_time, turn))
}

/// What they go on to once they have answered a question of its own, and said something more to
/// that: "yes, that number is fine, thank you, and I'll decide later".
fn goes_on(turn: &str, at: NaiveDateTime) -> Option<String> {
    let list = split(turn);
    let i = list.iter().position(|c| bare_no(c) || Clause::new(c, at, None).says_yes())?;
    list.get(i + 2..).filter(|rest| !rest.is_empty()).map(|rest| rest.join(", "))
}

/// The AI hands it on and says nothing of an answer to wait for: "I'll pass that on".
pub(super) fn only_passes_on(sentence: &str) -> bool {
    const HANDS_ON: &[&str] = &["pass it on", "pass that on", "pass this on", "pass on", "pass along", "let him know", "let her know", "let sam know", "transmitiré", "avisaré", "comunicaré", "transmets", "transmettrai", "transmettre", "préviendrai", "ausrichten", "ausrichte", "richte aus", "weitergeben", "gebe weiter", "weiterleiten", "avisarei", "transmitirei", "sampaikan", "chuyển lời"];
    const HANDS_ON_GLUED: &[&str] = &["轉達", "轉告", "伝え", "전달"];
    const THEN: &[&str] = &["request", "demande", "solicitud", "anfrage", "pedido", "once", "until", "back to you", "waits", "melden", "sobald", "dès que", "cuando", "assim que", "quando"];
    static LISTS: LazyLock<(Lists, Lists)> = LazyLock::new(|| (Lists::of(HANDS_ON, HANDS_ON_GLUED), Lists::of(THEN, &["再跟", "再回覆", "再通知", "需求", "ご要望", "折り返し", "요청", "다시"])));
    has(&LISTS.0, sentence) && !has(&LISTS.1, sentence) && !has(&NOT_SURE_YET.says_yes, sentence)
}

pub(super) fn cannot_come(text: &str) -> bool {
    has(&ABOUT.not_coming, text) || has(&ABOUT.cannot, text)
}

/// "Does the boss still have to agree?": it waits for the owner.
pub(super) fn needs_the_owner(turn: &str) -> bool {
    turn.split(['.', '!', '?', '。', '！', '？', '؟', '।', '\n']).any(|s| has(&NOT_SURE_YET.owners, s) && has(&NOT_SURE_YET.says_yes, s))
}

/// "I'll quickly ask my wife": at most five words between the two. "I'd like to ask what
/// it costs" asks the AI.
fn intends_to_ask(clause: &str) -> bool {
    let n = &*NOT_SURE_YET;
    let spaced = but_asking_us(clause);
    let near = |rest: &str| n.asks_about.iter().filter_map(|w| rest.find(w.as_str())).any(|i| rest[..i].split_whitespace().count() <= 5);
    // The space between them is part of both.
    [without_first(&spaced), spaced].iter().any(|spaced| n.intends.iter().any(|w| spaced.match_indices(w.as_str()).any(|(i, _)| near(&spaced[i + w.len() - 1..]))))
}

fn is_not_needed(turn: &str) -> bool {
    let (needed, other) = &NOT_SURE_YET.not_needed;
    let (_, compact) = other.cut("", &fold_compact(turn));
    needed.is_in("", &compact)
}

/// 「問了我太太再跟你說」: something first, and then they tell.
fn asks_first(clause: &str) -> bool {
    let n = &*NOT_SURE_YET;
    let compact = fold_compact(clause);
    n.first.iter().filter_map(|w| compact.find(w.as_str()).map(|i| &compact[i + w.len()..])).any(|rest| rest.contains('再') && n.rings_back.is_in("", rest))
}

/// A clause with a condition in it: what stands before that, the condition, what stands after.
fn condition(clause: &str) -> Option<(String, String, String)> {
    let cut = |text: &str, i: usize, w: &str| (text[..i].to_string(), text[i + w.len()..].to_string());
    if !is_glued(clause) {
        // "Sí" is no "si", nor is every "se" an "if"; "neu" is German for new.
        let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').to_lowercase();
        // "On se voit" has none.
        let words: Vec<&str> = clause.split_whitespace().collect();
        let own = |i: usize| i > 0 && matches!(bare(words[i - 1]).as_str(), "on" | "il" | "elle" | "ça" | "ils" | "elles" | "qui");
        let marked: Vec<String> = words.iter().enumerate().map(|(i, w)| if matches!(bare(w).as_str(), "si" | "nếu") || (bare(w) == "se" && !own(i)) { "condition".to_string() } else { w.to_string() }).collect();
        let spaced = fold_spaced(&marked.join(" "));
        let (i, w) = NOT_SURE_YET.on_condition.iter().filter_map(|w| spaced.find(w.as_str()).map(|i| (i, w))).min_by_key(|(i, _)| *i)?;
        let (head, body) = cut(&spaced, i, w);
        return Some((head, body, String::new()));
    }
    // 「안 오면요」
    let korean = |w: &str| {
        let w = w.trim_end_matches(|c: char| !c.is_alphanumeric()).trim_end_matches('요');
        w.ends_with('면') && !["그러면", "이면", "라면", "화면", "측면"].iter().any(|n| w.ends_with(n))
    };
    let list: Vec<&str> = clause.split_whitespace().collect();
    if let Some(i) = list.iter().position(|w| korean(w)) {
        return Some((String::new(), list[..=i].join(" "), list[i + 1..].join(" ")));
    }
    let compact = fold_compact(clause);
    let find = |list: &[&str]| list.iter().map(|w| fold_compact(w)).filter_map(|w| compact.find(w.as_str()).map(|i| (i, w))).min_by_key(|(i, _)| *i);
    if let Some((i, w)) = find(&["如果", "要是", "假如", "萬一", "除非", "ถ้า"]) {
        let (head, rest) = cut(&compact, i, &w);
        let end = ["的話", "就"].iter().map(|w| fold_compact(w)).find_map(|w| rest.find(w.as_str()).map(|i| cut(&rest, i, &w)));
        let (body, tail) = end.unwrap_or((rest, String::new()));
        return Some((head, body, tail));
    }
    let (i, w) = find(&["的話", "れば", "たら", "場合は"])?;
    let (body, tail) = cut(&compact, i, &w);
    Some((String::new(), body, tail))
}

/// "Sure, if it doesn't rain": the yes hangs on something. Not a time ("if it's ten"), a
/// courtesy, nor what they would ring about.
fn on_condition(turn: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let yes = |text: &str| Clause::new(text, at, lang).says_yes();
    let own = |text: &str| !own_words(text, &[], at).is_empty();
    let list = sentences(turn, at, lang);
    let asks_us = |i: usize| list.get(i).is_some_and(|s| but_asking_us(s.text) != fold_spaced(s.text));
    list.iter().enumerate().filter(|(_, s)| !s.asks).any(|(n, s)| {
        // "I need to know if I have to pay now. If in cash or by card."
        if asks_us(n) || n.checked_sub(1).is_some_and(asks_us) {
            return false;
        }
        let clauses = split(s.text);
        clauses.iter().enumerate().any(|(i, c)| {
            let Some((head, body, tail)) = condition(c) else {
                return false;
            };
            // "Let me know if …"
            let whole = || format!("{} {c}", i.checked_sub(1).map_or("", |b| clauses[b]));
            if has(&NOT_SURE_YET.courtesy, c) || has(&NOT_SURE_YET.courtesy, &whole()) || has(&NOT_SURE_YET.matters, c) || has(&ABOUT.rings_again, c) || has(&ABOUT.rings_again, &whole()) || !own(&body) || own(&head) {
                return false;
            }
            if !tail.is_empty() {
                return yes(&tail);
            }
            clauses[i + 1..].iter().find(|c| !took_leave(c) && (own(c) || yes(c))).is_none_or(|c| yes(c))
        })
    })
}

/// "I'll ring you later" and nothing of what about. After a sentence that is a full yes
/// ("yes, that's right. I'll call again tomorrow") it is another matter; a mere "yes" is not
/// enough for that.
fn rings_back(turn: &str, at: NaiveDateTime) -> bool {
    let n = &*NOT_SURE_YET;
    let list = parts(turn, at);
    let full_yes = |s: &str| {
        let spaced = fold_spaced(s);
        let long = spaced.split_whitespace().count() > 1 || (!s.is_ascii() && fold_compact(s).chars().count() > 2);
        long && split(s).iter().any(|c| Clause::new(c, at, None).says_yes())
    };
    list.iter().enumerate().any(|(i, p)| {
        !p.asks
            && has(&n.rings_back, p.text)
            && !says_if(p.sentence)
            && own_words(p.text, &[&n.rings_back, &n.soon], at).is_empty()
            && !list[..i].iter().any(|b| !std::ptr::eq(b.sentence, p.sentence) && !b.asks && full_yes(b.sentence))
    })
}

/// A yes with this in the same turn is for the owner to settle.
pub(super) fn undecided(turn: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    still_to_see(turn) || on_condition(turn, at, lang) || rings_back(turn, at) || is_not_needed(turn)
}

/// Said later on, this takes a yes back; a mere "I'll ring you" does not.
pub(super) fn unsettles(turn: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    still_to_see(turn) || on_condition(turn, at, lang)
}
