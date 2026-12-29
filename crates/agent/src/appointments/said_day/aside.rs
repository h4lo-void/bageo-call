// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Thanks for today", "I'll call again tomorrow", "how late are you open today?": a
//! day that is not the one of the appointment. The core languages, Thai, Vietnamese,
//! Indonesian and Arabic; in another one a day is always taken for that of the
//! appointment, and so is one nothing here knows better about.

use std::sync::LazyLock;

use chrono::{Duration, NaiveDate, NaiveTime};

use crate::urgency::{fold_compact, fold_spaced};

/// What a day is said of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    /// The time they want: with an hour, or "book tomorrow".
    Time,
    /// The same, and it stands where a time goes that something is moved to.
    Goal,
    /// The time they want too, but it does not outweigh another one: "is tomorrow all
    /// right?", the day and no more.
    Open,
    /// Something else, or it cannot be told: "I have to ask my husband tomorrow".
    Unclear,
    /// The same, and it may be a second choice: "or some time today".
    Either,
    /// They want to book, today: "I'd like to book a table today" does not say for when.
    /// True: there is an hour or a part of the day elsewhere in what they said.
    Wish(bool),
    /// Their calling, or their thanks.
    Else,
}

/// They call, or will. One word each; `*`: any ending.
const CALL: &[&str] = &[
    "call*", "phone", "phoning", "ring", "ringing", "llam*", "appel*", "rappel*", "ruf*", "anruf*", "zurückruf*", "meld*", "ligo", "liga*", "ligu*", "retorno", "telefon*", "gọi", "telepon*", "menelepon*", "telpon*", "nelpon*", "hubungi*", "menghubungi*",
    "أتصل", "اتصل", "سأتصل", "بتصل", "هتصل", "متصل", "اتصلت", "أكلمك", "هكلمك", "بكلمك", "أكلمكم", "هكلمكم", "بكلمكم",
];
/// "Me llamo Ana", "je m'appelle Marie": the word before, and how that one begins.
const NAMES: &[(&str, &str)] = &[("me", "llamo"), ("m", "appel")];
/// What may stand between that and the day.
const CALL_BETWEEN: &[&str] = &[
    "i", "i'm", "i'll", "i am", "i will", "we", "we'll", "we're", "just", "you", "back", "again", "then", "later", "first", "can", "in the", "yo", "le", "te", "les", "os", "vuelvo a", "volveré a", "de nuevo", "otra vez", "por la mañana", "por la tarde", "ya", "puedo", "je", "vous", "de nouveau", "vais", "peux", "ich", "sie", "dich",
    "ihnen", "euch", "mich", "uns", "noch", "mal", "nochmal", "nochmals", "noch einmal", "wieder", "werde", "kann", "dann", "bei ihnen", "an", "zurück", "eu", "lhe", "você", "vocês", "vou", "posso", "volto a", "torno a", "de novo", "estou", "tôi", "em", "anh", "chị", "mình", "sẽ", "sẽ còn", "lại", "cho anh", "cho chị", "cho em",
    "cho bạn", "saya", "aku", "kami", "akan", "lagi", "nanti", "kembali", "anda", "bapak", "ibu", "pak", "bu", "coba", "kak", "أنا", "بك", "بكم", "بيك", "بيكم", "فيك", "مرة", "تاني", "ثانية", "أخرى", "راح", "رح", "سوف", "حضرتك", "عليك", "عليكم",
];
const THANKS: &[&str] = &["thank you", "thank*", "gracias", "agradec*", "agradez*", "merci", "remerci*", "danke*", "dank", "obrigad*", "cảm ơn", "cám ơn", "kasih", "makasih", "شكرا", "شكرًا", "أشكرك", "أشكركم", "متشكر", "متشكرة"];
/// Beside the day and the thanks these say nothing.
const FILL: &[&str] = &[
    "yes", "no", "ok", "okay", "oh", "so", "then", "well", "um", "uh", "actually", "please", "the", "a", "i", "d", "ll", "m", "s", "we", "very", "much", "many", "lot", "it", "that", "that's", "just", "right", "sí", "pues", "entonces", "bueno", "vale", "por favor", "muchas", "muy", "el", "la", "yo", "me", "oui", "non", "alors", "donc", "d'accord",
    "s'il vous plaît", "beaucoup", "bien", "je", "le", "ja", "nein", "also", "gut", "bitte", "vielen", "schön", "sehr", "ich", "auch", "dann", "sim", "não", "então", "tá", "muito", "muita", "eu", "o", "vâng", "dạ", "ạ", "nhé", "nha", "thì", "vậy", "tôi", "em", "anh", "chị", "nhiều", "xin", "iya", "ya", "oke", "terima", "banyak", "saya", "aku", "mau",
    "kalau", "نعم", "أيوه", "ايوه", "لا", "طيب", "تمام", "جزيلا", "جدا", "أنا", "لو سمحت", "من فضلك", "يعني",
];
/// A booking, a wish or room for one: the day beside it may be the one they want.
const WISH: &[&str] = &[
    "book*", "reserv*", "appointment*", "schedul*", "table", "slot*", "free", "available", "availability", "like", "want", "is", "does", "could", "would", "should", "can", "do", "works", "work", "suits", "instead", "good", "better", "possible", "anything", "have", "cita", "citas", "mesa", "hora", "quiero", "quisiera", "quería", "querría",
    "puede", "puedo", "podría", "podríamos", "libre", "hueco", "mejor", "tiene", "tienen", "rendez*", "rdv", "table", "voudrais", "aimerais", "pouvez", "pourrais", "pourrait", "possible", "plutôt", "convient", "termin*", "tisch", "buch*", "möchte", "hätte*", "gern", "gerne", "geht", "ginge", "passt", "frei", "wäre", "lieber", "haben",
    "marcar", "agendar", "agendamento", "consulta", "horário", "queria", "gostaria", "pode", "poderia", "dá", "tem", "vaga", "melhor", "đặt", "hẹn", "lịch", "bàn", "muốn", "được", "còn", "pesan", "booking", "janji", "jadwal", "reservasi", "meja", "mau", "ingin", "bisa", "boleh", "kosong", "حجز", "أحجز", "احجز", "نحجز", "موعد", "ميعاد", "طاولة",
    "أريد", "عايز", "عاوز", "ممكن", "ينفع", "فاضي", "متاح",
];
/// How long the place is open.
const OPEN: &[&str] = &[
    "are you open", "you open", "you are open", "you're open", "open until", "open till", "you close", "do you close", "closing", "closed", "opening hours", "abierto", "abiertos", "abren", "abrís", "cierran", "cerráis", "cierra", "cerrado", "ouvert", "ouverts", "ouvrez", "fermez", "fermé", "fermés", "geöffnet", "schließen", "geschlossen",
    "öffnungszeiten", "habt ihr offen", "haben sie offen", "aberto", "abertos", "abrem", "fecham", "fecharam", "fechado", "fechados", "mở cửa", "đóng cửa", "buka", "tutup", "مفتوح", "مفتوحين", "فاتحين", "تفتحون", "بتفتحوا", "تغلقون", "بتقفلوا", "تقفلون", "قفلتوا", "قافلين",
];
/// Right before the day it is the day they want ...
const BEFORE: &[&str] = &[
    "for", "on", "to", "make it", "book", "booking", "reserve", "come", "come in", "available", "free", "anything", "open", "do", "have", "get", "want", "like", "prefer", "about", "instead", "better", "para", "reservar", "mejor", "a", "al", "cita", "mesa", "hora", "hueco", "que tal", "sería", "puede ser", "libre", "puedo ir", "podría ir", "puedo venir", "pour",
    "réserver", "plutôt", "à", "rendez-vous", "rdv", "c'est", "peux venir", "pourrais venir", "für", "auf", "lieber", "doch", "termin", "geht", "ginge", "passt", "passt es", "geht es", "ginge es", "wäre", "wie wäre es mit", "wie wär's mit", "frei", "kommen", "pra", "marcar", "melhor", "agendar", "consulta", "pode ser", "dá", "vaga", "horário", "cho", "sang", "qua",
    "vào", "đặt", "lịch", "hẹn", "là", "lấy", "trống", "đến", "untuk", "ke", "buat", "jadi", "pesan", "booking", "janji", "jadwal", "hari", "datang", "kosong", "إلى", "الى", "على", "يوم", "ليوم", "حجز", "أحجز", "احجز", "موعد", "ميعاد", "الموعد", "الميعاد", "الحجز", "خليها", "خليه", "نخليها", "نخليه", "ممكن", "ينفع", "آجي",
];
/// Of those, the ones of a time something is moved to.
const GOAL: &[&str] = &["to", "for", "make it", "para", "a", "pra", "pour", "à", "au", "auf", "für", "sang", "qua", "ke", "jadi", "إلى", "الى", "على"];
/// And the ones that book it.
const BOOKS: &[&str] = &["book", "reserve", "schedule", "reservar", "réserver", "marcar", "agendar", "đặt", "pesan", "أحجز", "احجز", "نحجز"];
/// One day or another.
const EITHER: &[&str] = &[
    "or", "either", "maybe", "perhaps", "otherwise", "alternatively", "could", "can", "possible", "quizá", "quizás", "tal vez", "puede", "podría", "ou", "peut", "pourrait", "oder", "vielleicht", "kann", "könnte", "talvez", "pode", "poderia", "hoặc", "hay", "có thể", "atau", "mungkin", "bisa", "أو", "او", "ولا", "ممكن", "يمكن",
];
/// ... and right after it.
const AFTER: &[&str] = &[
    "works", "work", "would", "is better", "is fine", "is ok", "is okay", "is good", "is best", "is possible", "is free", "is available", "instead", "if possible", "possible", "available", "free", "suits", "can i", "could i", "could we", "can we", "i'd like", "i would like", "i want", "for", "sería", "mejor", "puede ser", "podría", "podríamos", "puedo ir",
    "me viene", "me va", "estaría", "va bien", "está bien", "hay", "tiene", "tienen", "tendrían", "en lugar", "en vez", "quiero", "quisiera", "c'est possible", "c'est mieux", "ce serait", "serait", "plutôt", "ça", "me convient", "convient", "est-ce possible", "vous auriez", "vous avez", "je voudrais", "j'aimerais", "geht", "ginge", "passt", "wäre",
    "lieber", "hätte", "hätten", "haben sie", "noch etwas frei", "möchte", "statt", "frei", "würde", "pode", "pode ser", "poderia", "seria", "fica", "está bom", "dá", "tem", "é melhor", "queria", "gostaria", "được", "có được", "còn", "có trống", "rảnh", "tiện", "đi", "muốn đặt", "đặt", "thay", "tốt hơn", "bisa", "boleh", "saja", "aja", "ada",
    "lebih baik", "lebih cocok", "kosong", "mau pesan", "ممكن", "ينفع", "يناسبني", "مناسب", "أفضل", "أحسن", "متاح", "فاضي", "بدل", "أريد", "عايز", "عاوز",
];

const CALL_GLUED: &[&str] = &["打來", "打過來", "打給", "打電話", "打回", "再打", "打個電話", "來電", "回電", "致電", "電話", "お電話", "かけ直", "掛け直", "ご連絡", "連絡", "전화", "연락", "โทร", "ติดต่อ"];
const CALL_BETWEEN_GLUED: &[&str] = &[
    "我", "是", "會", "再", "就", "先", "晚點", "晚一點", "早上", "上午", "中午", "下午", "晚上", "的時候", "跟", "你們", "您", "你", "另外", "也", "才", "また", "もう一度", "改めて", "あらためて", "こちらから", "私から", "に", "も", "は", "다시", "또", "제가", "한번", "한 번", "더", "아침에", "오전에", "오후에", "은", "는", "에", "จะ", "ผม", "ดิฉัน", "ฉัน", "หนู", "เดี๋ยว",
    "กลับ", "มาใหม่", "หาใหม่", "ใหม่", "มา", "ไป", "หา", "อีกที", "อีกครั้ง", "ก็",
];
/// A number is no call.
const NO_CALL_GLUED: &[&str] = &["電話番號", "電話號碼", "電話幾號", "전화번호", "เบอร์โทร"];
const THANKS_GLUED: &[&str] = &["謝謝", "感謝", "多謝", "謝啦", "辛苦", "麻煩你了", "麻煩您了", "ありがと", "お世話", "감사", "고마", "고맙", "수고", "ขอบคุณ", "ขอบพระคุณ"];
const FILL_GLUED: &[&str] = &[
    "我們", "我", "你們", "您", "你", "大家", "那就", "那", "就", "想要", "想", "要", "嗯", "啊", "哦", "喔", "欸", "好", "對", "沒錯", "是的", "大概", "應該", "請", "幫", "麻煩", "的話", "的", "吧", "呀", "了", "啦", "也", "都", "真的", "真是", "非常", "很", "太", "早上", "上午", "中午", "下午", "晚上", "傍晚", "はい", "ええ", "じゃあ", "では", "です", "でお願いします",
    "お願いします", "お願い", "本当に", "どうも", "の", "で", "は", "も", "に", "ね", "午前", "午後", "朝", "夜", "네", "예", "그럼", "그냥", "이요", "이에요", "입니다", "으로", "로", "은", "는", "에", "도", "요", "정말", "진짜", "너무", "대단히", "오전", "오후", "아침", "저녁", "부탁드려요", "부탁드립니다", "해주세요", "ครับ", "ค่ะ", "คะ", "นะ", "จ้า", "ผม", "ดิฉัน", "ฉัน",
    "ก็", "งั้น", "ใช่", "โอเค", "แล้ว", "มาก", "เช้า", "บ่าย", "เย็น",
];
const WISH_GLUED: &[&str] = &[
    "約", "訂", "預", "改", "換", "空", "位子", "方便", "可以嗎", "可不可以", "行嗎", "好嗎", "有沒有", "予約", "取れ", "空い", "空き", "大丈夫", "できます", "でき", "行き", "伺", "変更", "お願いで", "예약", "자리", "가능", "되나", "될까", "돼요", "괜찮", "비어", "갈게", "จอง", "นัด", "คิว", "ว่าง", "ได้ไหม", "ได้มั้ย", "สะดวก", "โต๊ะ",
];
const OPEN_GLUED: &[&str] = &[
    "開到", "營業", "開門", "關門", "打烊", "幾點關", "幾點開", "有開", "沒開", "開著", "公休", "開店", "關店", "営業", "何時まで", "閉店", "開いて", "やってま", "閉まり", "定休", "영업", "몇시까지", "문닫", "문여", "열어요", "여세요", "닫아요", "닫으세요", "쉬세요", "เปิดถึง", "เปิดกี่", "ปิดกี่", "เปิดไหม", "เปิดมั้ย", "เปิดทำการ", "ร้านเปิด", "ร้านปิด",
];
const BEFORE_GLUED: &[&str] = &[
    "還是", "就是", "改", "改到", "改成", "改在", "改為", "換", "換到", "換成", "約", "約在", "訂", "訂在", "預約", "挪到", "移到", "延到", "提前到", "選", "排", "排在", "到", "在", "不如", "不然", "やっぱり", "変更して", "予約は", "예약은", "예약을", "차라리", "เป็น", "จอง", "นัด", "ขอ", "เอา", "เลื่อนไป", "เลื่อนมา", "เปลี่ยนเป็น", "คิว", "โต๊ะ",
];
const GOAL_GLUED: &[&str] = &["改", "改到", "改成", "改在", "改為", "換", "換到", "換成", "挪到", "移到", "延到", "提前到", "เลื่อนไป", "เลื่อนมา", "เปลี่ยนเป็น"];
const GOAL_AFTER_GLUED: &[&str] = &["に変", "にして", "に移", "로", "으로"];
const BOOKS_GLUED: &[&str] = &["約", "約在", "訂", "訂在", "預約", "排", "排在", "予約は", "예약은", "예약을", "จอง", "นัด"];
const EITHER_GLUED: &[&str] = &["或", "也許", "可能", "可以", "也行", "それとも", "または", "あるいは", "もしくは", "でもいい", "아니면", "또는", "혹은", "아마", "หรือ", "อาจ"];
const AFTER_GLUED: &[&str] = &[
    "呢", "可以嗎", "可不可以", "行嗎", "行不行", "好嗎", "好不好", "好了", "方便", "有空", "有位", "有沒有", "比較", "還有", "約", "訂", "預約", "過去", "過來", "能不能", "也可以", "都可以", "可以", "にして", "にし", "に変", "に予約", "に行", "に伺", "でお願い", "で予約", "でも", "の予約", "はどう", "はいかが", "は空", "は大丈夫", "は可能", "は行け", "はいけ", "なら", "がいい", "が良",
    "大丈夫", "空い", "空き", "行き", "行け", "伺", "予約", "로", "은어때", "은어떠", "은되", "은가능", "은괜찮", "이좋", "이나", "어때", "어떠", "되", "돼", "될", "가능", "괜찮", "예약", "갈", "자리", "시간", "ได้", "ดีกว่า", "ว่าง", "สะดวก", "แทน", "จอง", "มีคิว", "มีที่", "มีโต๊ะ",
];

/// "I'd like to book": to want, to book, and to make what is booked.
const WANTS: &[&str] = &[
    "want to", "wanted to", "wanna", "like to", "love to", "looking to", "need to", "hoping to", "trying to", "quiero", "queremos", "quisiera", "quería", "querría", "necesito", "gustaría", "voudrais", "voudrait", "aimerais", "souhaite", "souhaiterais", "veux", "voulais", "möchte", "möchten", "wollte", "ich will", "will ich", "würde gern", "würde gerne",
    "quero", "queria", "gostaria", "preciso", "muốn", "cần đặt", "mau", "ingin", "pengen", "perlu", "أريد", "اريد", "عايز", "عايزة", "عاوز", "عاوزة", "أود", "بدي", "أبغى", "حاب",
];
const TO_BOOK: &[&str] = &["book*", "reserv*", "buch*", "marcar", "agendar", "đặt", "hẹn", "pesan", "booking", "أحجز", "احجز", "نحجز", "حجز"];
const TO_MAKE: &[&str] = &["make", "arrange", "schedule", "set up", "pedir", "sacar", "hacer", "prendre", "faire", "machen", "vereinbaren", "ausmachen", "fazer", "buat", "bikin", "أعمل", "اعمل", "آخذ", "اخد"];
const BOOKED: &[&str] = &[
    "appointment*", "table", "slot", "cita", "citas", "mesa", "hora", "turno", "rendez*", "rdv", "termin", "tisch", "consulta", "horário", "vaga", "lịch", "lịch hẹn", "bàn", "janji", "jadwal", "meja", "tempat", "موعد", "ميعاد", "طاولة", "حجز",
];
/// The day itself, no part of it.
const TODAY: &[&str] = &["today", "hoy", "aujourd'hui", "heute", "hoje", "hôm nay", "hari ini", "اليوم", "النهارده"];
/// Beside that it is the day they want: a part of it, or whether there is room.
const PARTS: &[&str] = &[
    "morning", "noon", "midday", "afternoon", "evening", "night", "tonight", "lunch", "dinner", "breakfast", "brunch", "later", "manana", "mediodía", "tarde", "noche", "cena", "cenar", "almuerzo", "comer", "matin", "midi", "soir", "déjeuner", "dîner", "vormittag", "mittag", "nachmittag", "abend", "nacht", "früh", "mittagessen", "abendessen", "noch",
    "manhã", "noite", "almoço", "jantar", "ainda", "buổi", "trưa", "chiều", "tối nay", "pagi", "siang", "sore", "malam", "الصبح", "الصباح", "الظهر", "العصر", "المغرب", "المساء", "المسا", "الليل", "بالليل",
];
const ROOM: &[&str] = &[
    "possible", "available", "free", "any time", "anytime", "what time", "posible", "libre", "puede", "cualquier hora", "qué hora", "disponible", "dispo", "quelle heure", "geht", "frei", "uhrzeit", "possível", "disponível", "que horas", "được", "còn", "trống", "mấy giờ", "bisa", "kosong", "berapa", "ممكن", "متاح", "فاضي", "فاضية", "ينفع", "كام",
];

const WANTS_GLUED: &[&str] = &["想要", "想", "要", "需要", "打算", "希望", "อยากจะ", "อยาก", "ต้องการ", "จะ"];
const TO_BOOK_GLUED: &[&str] = &["預約", "預訂", "預定", "約", "訂", "定位", "掛號", "จอง", "นัด"];
/// Between the day, the wanting and the booking.
const WANTS_BETWEEN_GLUED: &[&str] = &["我們", "我", "是", "就", "也", "還", "先", "再", "來", "主要", "只", "跟你們", "跟您", "跟你", "向你們", "麻煩你們", "請你們", "幫", "ผม", "ดิฉัน", "ฉัน", "หนู", "ก็", "มา", "เลย"];
/// The booking first, as Japanese and Korean have it, and the wanting.
const BOOKED_GLUED: &[&str] = &["予約", "席", "예약", "자리"];
const WANTS_AFTER_GLUED: &[&str] = &["したい", "したく", "とりたい", "取りたい", "入れたい", "しようと", "하고싶", "하고자", "하려", "잡고싶", "잡으려"];
/// "今日の予約": the booking is one for today.
const FOR_IT_GLUED: &[&str] = &["の", "に", "で", "로", "으로", "에", "的"];
const TODAY_GLUED: &[&str] = &["今天", "今日", "本日", "오늘", "วันนี้"];
const PARTS_GLUED: &[&str] = &[
    "早上", "上午", "中午", "下午", "晚上", "傍晚", "晚餐", "午餐", "早餐", "宵夜", "午前", "午後", "朝", "昼", "夕方", "夜", "晩", "ランチ", "ディナー", "오전", "오후", "아침", "점심", "저녁", "밤", "เช้า", "สาย", "บ่าย", "เย็น", "ค่ำ", "เที่ยง", "คืนนี้",
];
const ROOM_GLUED: &[&str] = &["幾點", "隨時", "可以", "行嗎", "好嗎", "還有", "有空", "有位", "有沒有", "空い", "空き", "何時", "いつでも", "大丈夫", "でき", "行き", "行っ", "伺", "되나", "돼", "될까", "가능", "몇시", "아무때", "ว่าง", "ไหม", "มั้ย", "กี่โมง"];

/// Of languages none of this knows a word of.
const NOT_KNOWN: &[&str] = &[
    "dopodomani", "overmorgen", "i overmorgen", "i övermorgon", "pojutrze", "послезавтра", "післязавтра", "परसों", "μεθαύριο", "מחרתיים", "پس فردا", "domani", "imorgon", "i morgon", "jutro", "завтра", "yarın", "कल", "αύριο", "מחר", "فردا", "holnap", "huomenna", "oggi", "stasera", "vandaag", "vanavond", "idag", "i dag",
    "dzisiaj", "dziś", "сегодня", "сьогодні", "bugün", "आज", "σήμερα", "היום", "امروز",
];

/// The day and `call*` so far apart at most, in words.
const FAR: usize = 7;

/// Phrases of whole words, folded; one that ends in `*` goes on.
struct Phrases(Vec<(Vec<String>, bool)>);

impl Phrases {
    fn new(list: &[&str]) -> Self {
        let mut all: Vec<(Vec<String>, bool)> = list.iter().map(|w| (fold_spaced(w).split_whitespace().map(str::to_string).collect(), w.ends_with('*'))).filter(|(p, _): &(Vec<String>, bool)| !p.is_empty()).collect();
        all.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        Self(all)
    }

    /// How many words of `list` one of them is that it begins with.
    fn starts(&self, list: &[&str]) -> Option<usize> {
        let fits = |(p, more): &&(Vec<String>, bool)| {
            list.len() >= p.len() && p.iter().zip(list).enumerate().all(|(i, (a, b))| if *more && i + 1 == p.len() { b.starts_with(a.as_str()) } else { a == b })
        };
        self.0.iter().find(fits).map(|(p, _)| p.len())
    }

    /// The same at its end.
    fn ends(&self, list: &[&str]) -> Option<usize> {
        let longest = self.0.first().map_or(0, |(p, _)| p.len());
        (1..=longest.min(list.len())).rev().find(|n| self.starts(&list[list.len() - n..]) == Some(*n))
    }

    fn within(&self, list: &[&str]) -> bool {
        (0..list.len()).any(|i| self.starts(&list[i..]).is_some())
    }

    /// `list` without them.
    fn cut<'a>(&self, mut list: &[&'a str]) -> Vec<&'a str> {
        let mut rest = Vec::new();
        while let Some(first) = list.first() {
            let n = self.starts(list).unwrap_or_else(|| {
                rest.push(*first);
                1
            });
            list = &list[n..];
        }
        rest
    }
}

/// The same for scripts without spaces: the longer ones first.
struct Glued(Vec<String>);

impl Glued {
    fn new(list: &[&str]) -> Self {
        let mut all: Vec<String> = list.iter().map(|w| fold_compact(w)).collect();
        all.sort_by_key(|w| std::cmp::Reverse(w.len()));
        Self(all)
    }

    fn starts<'a>(&self, text: &'a str) -> Option<&'a str> {
        self.0.iter().find_map(|w| text.strip_prefix(w.as_str()))
    }

    fn ends<'a>(&self, text: &'a str) -> Option<&'a str> {
        self.0.iter().find_map(|w| text.strip_suffix(w.as_str()))
    }

    fn within(&self, text: &str) -> bool {
        self.0.iter().any(|w| text.contains(w.as_str()))
    }

    fn cut(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |text, w| text.replace(w.as_str(), " "))
    }
}

struct Words {
    call: Phrases,
    call_between: Phrases,
    thanks: Phrases,
    fill: Phrases,
    wish: Phrases,
    open: Phrases,
    before: Phrases,
    goal: Phrases,
    books: Phrases,
    either: Phrases,
    after: Phrases,
    not_known: Phrases,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| Words {
    call: Phrases::new(CALL),
    call_between: Phrases::new(CALL_BETWEEN),
    thanks: Phrases::new(THANKS),
    fill: Phrases::new(FILL),
    wish: Phrases::new(WISH),
    open: Phrases::new(OPEN),
    before: Phrases::new(BEFORE),
    goal: Phrases::new(GOAL),
    books: Phrases::new(BOOKS),
    either: Phrases::new(EITHER),
    after: Phrases::new(AFTER),
    not_known: Phrases::new(NOT_KNOWN),
});

struct GluedWords {
    call: Glued,
    call_between: Glued,
    no_call: Glued,
    thanks: Glued,
    fill: Glued,
    wish: Glued,
    open: Glued,
    before: Glued,
    goal: Glued,
    books: Glued,
    either: Glued,
    after: Glued,
    goal_after: Glued,
}

static GLUED: LazyLock<GluedWords> = LazyLock::new(|| GluedWords {
    call: Glued::new(CALL_GLUED),
    call_between: Glued::new(CALL_BETWEEN_GLUED),
    no_call: Glued::new(NO_CALL_GLUED),
    thanks: Glued::new(THANKS_GLUED),
    fill: Glued::new(FILL_GLUED),
    wish: Glued::new(WISH_GLUED),
    open: Glued::new(OPEN_GLUED),
    before: Glued::new(BEFORE_GLUED),
    goal: Glued::new(GOAL_GLUED),
    books: Glued::new(BOOKS_GLUED),
    either: Glued::new(EITHER_GLUED),
    after: Glued::new(AFTER_GLUED),
    goal_after: Glued::new(GOAL_AFTER_GLUED),
});

struct Wishes {
    wants: Phrases,
    to_book: Phrases,
    to_make: Phrases,
    booked: Phrases,
    today: Phrases,
    parts: Phrases,
    room: Phrases,
    wants_glued: Glued,
    to_book_glued: Glued,
    between_glued: Glued,
    booked_glued: Glued,
    wants_after_glued: Glued,
    for_it_glued: Glued,
    today_glued: Glued,
    parts_glued: Glued,
    room_glued: Glued,
}

static WISHES: LazyLock<Wishes> = LazyLock::new(|| Wishes {
    wants: Phrases::new(WANTS),
    to_book: Phrases::new(TO_BOOK),
    to_make: Phrases::new(TO_MAKE),
    booked: Phrases::new(BOOKED),
    today: Phrases::new(TODAY),
    parts: Phrases::new(PARTS),
    room: Phrases::new(ROOM),
    wants_glued: Glued::new(WANTS_GLUED),
    to_book_glued: Glued::new(TO_BOOK_GLUED),
    between_glued: Glued::new(WANTS_BETWEEN_GLUED),
    booked_glued: Glued::new(BOOKED_GLUED),
    wants_after_glued: Glued::new(WANTS_AFTER_GLUED),
    for_it_glued: Glued::new(FOR_IT_GLUED),
    today_glued: Glued::new(TODAY_GLUED),
    parts_glued: Glued::new(PARTS_GLUED),
    room_glued: Glued::new(ROOM_GLUED),
});

/// "I'd like to book a table today", and no word of when: that is when they ask. "Book it
/// for today" and "I'd like to book today" name the day. `next`: what follows, for "today,
/// I'd like to book".
pub(super) fn wants_to_book(list: &[&str], from: usize, to: usize, next: &str) -> bool {
    let (words, w) = (&*WORDS, &*WISHES);
    let (before, after) = (&list[..from], &list[to..]);
    if w.today.starts(&list[from..to]) != Some(to - from) || (words.before.ends(before).is_some() && w.booked.ends(before).is_none()) {
        return false;
    }
    let mut said: Vec<&str> = list.to_vec();
    if words.fill.cut(before).is_empty() && words.fill.cut(after).is_empty() {
        said.extend(next.split_whitespace());
    }
    // "Good morning" stands before both.
    let Some(want) = (0..said.len()).find(|i| w.wants.starts(&said[*i..]).is_some()) else {
        return false;
    };
    let said = &said[want.min(from)..];
    (w.to_book.within(said) || (w.to_make.within(said) && w.booked.within(said))) && !w.parts.within(said) && !w.room.within(said)
}

/// The same in a script without spaces, `today` between `before` and `after`.
pub(super) fn wants_to_book_glued(before: &str, today: &str, after: &str, next: &str) -> bool {
    let (words, w) = (&*GLUED, &*WISHES);
    if !w.today_glued.starts(today).is_some_and(|rest| rest.is_empty()) || words.before.ends(before).is_some() || w.for_it_glued.starts(after).is_some() {
        return false;
    }
    let said = if ["", "は", "은", "는"].contains(&after) { format!("{after}{next}") } else { after.to_string() };
    if w.parts_glued.within(&said) || w.room_glued.within(&said) {
        return false;
    }
    let past = |mut rest: &str| {
        while let Some(next) = w.between_glued.starts(rest) {
            rest = next;
        }
        rest.len()
    };
    let from = |len: usize| &said[said.len() - len..];
    let wants_first = w.wants_glued.starts(from(past(&said))).is_some_and(|rest| w.to_book_glued.starts(from(past(rest))).is_some());
    let booked = w.booked_glued.0.iter().filter_map(|b| said.find(b.as_str())).min();
    wants_first || booked.is_some_and(|at| w.wants_after_glued.within(&said[at..]))
}

/// A part of the day is named.
pub(super) fn has_part(clause: &str) -> bool {
    WISHES.parts.within(&fold_spaced(clause).split_whitespace().collect::<Vec<_>>()) || WISHES.parts_glued.within(&fold_compact(clause))
}

/// "At ten", "in the morning": a word of an hour or of a part of the day.
fn of_the_clock(word: &str) -> bool {
    let day = NaiveDate::from_ymd_opt(2030, 1, 7).unwrap_or_default().and_time(NaiveTime::MIN);
    word.starts_with(|c: char| c.is_ascii_digit()) || matches!(word, "at" | "las" | "as" | "um" | "jam" | "gio" | "luc" | "الساعه") || (0..24).any(|h| crate::booking::is_time_word(word, day + Duration::hours(h)))
}

/// Twelve, said as a word: it is an hour like any other.
const NOON: &[&str] = &["noon", "midday", "mediodía", "medio día", "midi", "meio-dia", "الظهر"];
const NOON_GLUED: &[&str] = &["正午", "中午", "정오", "เที่ยงวัน"];

fn is_noon(spaced: &str, compact: &str) -> bool {
    let spaced = spaced.replace(&fold_spaced("après-midi"), " ");
    NOON.iter().any(|w| spaced.contains(&fold_spaced(w))) || NOON_GLUED.iter().any(|w| compact.contains(&fold_compact(w)))
}

/// An hour is named, not asked for.
pub(in crate::appointments) fn has_hour(clause: &str) -> bool {
    let (spaced, compact) = (fold_spaced(clause), fold_compact(clause));
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let beside = |word: &str, before: bool, no: &[&str]| {
        list.iter().enumerate().filter(|(_, w)| **w == word).any(|(i, _)| {
            let next = if before { i.checked_sub(1).map(|i| list[i]) } else { list.get(i + 1).copied() };
            next.is_some_and(|w| !no.contains(&w))
        })
    };
    let french = list.windows(2).any(|w| matches!(w[1], "heures" | "heure") && of_the_clock(w[0]));
    let thai = ["โมง", "ทุ่ม"].iter().any(|w| compact.contains(&fold_compact(w))) && !["กี่โมง", "กี่ทุ่ม"].iter().any(|w| compact.contains(&fold_compact(w)));
    crate::preflight::names_clock(clause) || is_noon(&spaced, &compact) || french || thai || beside("gio", true, &["may", "bay", "bao", "gio"]) || beside("jam", false, &["berapa", "buka", "tutup"]) || beside("الساعه", false, &["كام", "كم"])
}

/// Of the day in `list[from..to]`, `days` on from today, in a language with spaces.
/// `hour`: [`has_hour`].
pub(super) fn in_words(list: &[&str], from: usize, to: usize, days: i64, hour: bool) -> Of {
    let w = &*WORDS;
    if w.not_known.starts(&list[from..to]) == Some(to - from) {
        return Of::Time;
    }
    let (before, after) = (&list[..from], &list[to..]);
    let wished = || w.wish.within(before) || w.wish.within(after);
    if calls(before, after) && !((hour || days > 0) && wished()) {
        return Of::Else;
    }
    if days == 0 && !hour {
        if let Some(of) = thanks(before, after) {
            return of;
        }
    }
    let have = ["anything", "slot", "slots", "table", "have", "available"];
    if (w.open.within(before) || w.open.within(after)) && !list.iter().any(|t| have.contains(t)) {
        return Of::Unclear;
    }
    let (mut head, mut tail) = (before, after);
    let mut booked = false;
    let says = loop {
        booked |= w.books.ends(head).is_some();
        if w.before.ends(head).is_some() {
            break true;
        }
        match w.fill.ends(head) {
            Some(n) => head = &head[..head.len() - n],
            None => break false,
        }
    };
    let goes_on = loop {
        if w.after.starts(tail).is_some() {
            break true;
        }
        match w.fill.starts(tail) {
            Some(n) => tail = &tail[n..],
            None if tail.first().is_some_and(|t| of_the_clock(t)) => tail = &tail[1..],
            None => break false,
        }
    };
    if w.goal.ends(before).is_some() || list[from].starts_with('ل') {
        return Of::Goal;
    }
    if hour || booked {
        return Of::Time;
    }
    if says || goes_on {
        return Of::Open;
    }
    let rest = [w.fill.cut(before), w.fill.cut(after)].concat();
    let rest = w.thanks.cut(&rest);
    // "O mañana": it is an article in Portuguese.
    let either = w.either.within(before) || w.either.within(after) || matches!(before.last(), Some(&"o") | Some(&"u"));
    match rest.iter().filter(|t| **t != "|" && !of_the_clock(t)).count() {
        0 | 1 => Of::Open,
        _ if either => Of::Either,
        _ => Of::Unclear,
    }
}

fn calls(before: &[&str], after: &[&str]) -> bool {
    let w = &*WORDS;
    let named = |list: &[&str], i: usize| i > 0 && NAMES.iter().any(|(word, call)| list[i - 1] == *word && list[i].starts_with(call));
    let mut rest = after;
    // "Can I come tomorrow I'm calling from the car".
    while !rest.is_empty() && after.len() - rest.len() < FAR && w.before.ends(before).is_none() {
        if w.call.starts(rest).is_some() {
            if named(after, after.len() - rest.len()) {
                break;
            }
            return true;
        }
        match w.call_between.starts(rest) {
            Some(n) => rest = &rest[n..],
            None if of_the_clock(rest[0]) => rest = &rest[1..],
            None => break,
        }
    }
    let mut rest = before;
    while !rest.is_empty() && before.len() - rest.len() < FAR {
        if w.call.ends(rest).is_some() {
            return !named(before, rest.len() - 1);
        }
        match w.call_between.ends(rest) {
            Some(n) => rest = &rest[..rest.len() - n],
            None => return false,
        }
    }
    false
}

/// "Thanks for your help today"; "today, thanks" may be the day they want.
fn thanks(before: &[&str], after: &[&str]) -> Option<Of> {
    let w = &*WORDS;
    let first = (0..after.len().min(FAR)).find(|i| w.thanks.starts(&after[*i..]).is_some());
    let last = (before.len().saturating_sub(FAR)..before.len()).rev().find(|i| w.thanks.starts(&before[*i..]).is_some());
    let (between, beyond) = match (last, first) {
        (Some(i), _) => (&before[i..], &after[..after.len().min(3)]),
        (None, Some(i)) => (&after[..i], &after[i..]),
        (None, None) => return None,
    };
    if w.wish.within(between) || w.wish.within(beyond) {
        return None;
    }
    let more = |list: &[&str]| !w.thanks.cut(&w.fill.cut(list)).is_empty();
    Some(if more(between) || (last.is_none() && more(beyond)) { Of::Else } else { Of::Unclear })
}

/// The same in a script without spaces: `before` and `after` the day in the clause.
pub(super) fn in_glued(before: &str, after: &str, days: i64, hour: bool) -> Of {
    let w = &*GLUED;
    let wished = || w.wish.within(before) || w.wish.within(after);
    if calls_glued(before, after, days) && !((hour || days > 0) && wished()) {
        return Of::Else;
    }
    if days == 0 && !hour {
        if let Some(of) = thanks_glued(before, after) {
            return of;
        }
    }
    if w.open.within(before) || w.open.within(after) {
        return Of::Unclear;
    }
    if w.goal.ends(before).is_some() || w.goal_after.starts(after).is_some() {
        return Of::Goal;
    }
    if hour {
        return Of::Time;
    }
    // 「我今天是幫我媽約的」
    if days == 0 && after.starts_with('是') && !after.starts_with("是不是") {
        return Of::Unclear;
    }
    let (mut head, mut tail) = (before, after);
    loop {
        if w.books.ends(head).is_some() {
            return Of::Time;
        }
        if w.before.ends(head).is_some() {
            return Of::Open;
        }
        let Some(rest) = w.fill.ends(head) else { break };
        head = rest;
    }
    loop {
        if w.after.starts(tail).is_some() {
            return Of::Open;
        }
        let Some(rest) = w.fill.starts(tail) else { break };
        tail = rest;
    }
    let rest: String = [before, after].iter().map(|t| w.thanks.cut(&w.fill.cut(t))).collect();
    let rest: Vec<char> = rest.chars().filter(|c| !c.is_whitespace() && *c != '|').collect();
    let han = rest.iter().all(|c| matches!(*c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF));
    let still = fold_compact("還是");
    let either = w.either.within(before) || w.either.within(after) || before.ends_with(&still) || after.ends_with(&still);
    match rest.len() < if han { 2 } else { 4 } {
        true => Of::Open,
        false if either => Of::Either,
        false => Of::Unclear,
    }
}

fn calls_glued(before: &str, after: &str, days: i64) -> bool {
    let w = &*GLUED;
    if w.no_call.within(after) {
        return false;
    }
    let of_time = |c: char| c.is_ascii_digit() || "点时半分一二两三四五六七八九十시분".contains(c);
    // 「今日は予約をしたくてお電話しました」: what they do today.
    let about = ["は", "은", "는"].iter().any(|w| after.starts_with(w)) && (w.call.within(after) || after.ends_with("の件で"));
    if days == 0 && about {
        return true;
    }
    let mut rest = after;
    while !rest.is_empty() {
        if w.call.starts(rest).is_some() {
            return true;
        }
        match w.call_between.starts(rest).or_else(|| rest.strip_prefix(of_time)) {
            Some(next) => rest = next,
            None => break,
        }
    }
    // โทรกลับพรุ่งนี้
    let mut rest = before;
    while !rest.is_empty() {
        if w.call.ends(rest).is_some() {
            return true;
        }
        match w.call_between.ends(rest) {
            Some(next) => rest = next,
            None => break,
        }
    }
    false
}

fn thanks_glued(before: &str, after: &str) -> Option<Of> {
    let w = &*GLUED;
    if w.wish.within(before) && !w.thanks.within(before) || w.wish.within(after) {
        return None;
    }
    // 「今日はお忙しいところありがとうございました」
    if after.starts_with('は') && w.thanks.within(after) {
        return Some(Of::Else);
    }
    let mut rest = after;
    while let Some(next) = w.fill.starts(rest) {
        rest = next;
    }
    if let Some(end) = w.thanks.starts(rest) {
        let to_whom = ["你", "您", "大家"].iter().any(|w| end.contains(w));
        return Some(if to_whom { Of::Else } else { Of::Unclear });
    }
    let mut rest = before;
    let mut whom = false;
    loop {
        if w.thanks.ends(rest).is_some() {
            return Some(if whom { Of::Else } else { Of::Unclear });
        }
        if let Some(next) = rest.strip_suffix(['你', '您']).or_else(|| rest.strip_suffix("สำหรับ")) {
            (rest, whom) = (next, true);
        } else if let Some(next) = w.fill.ends(rest) {
            rest = next;
        } else {
            return None;
        }
    }
}
