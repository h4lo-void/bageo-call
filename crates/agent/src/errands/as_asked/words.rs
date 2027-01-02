// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The words of [`super`], the first net only: what a list does not have is caught by what
//! the AI and the result say is different, and by the numbers and days nobody asked for.

/// It counts only once they have looked, asked, or called back.
pub(super) const NOT_FINAL: &[&str] = &[
    "先幫您保留", "先幫你保留", "先帮您保留", "先帮你保留", "先保留", "暫時保留", "暂时保留", "暫時幫", "暂时帮", "再打來確認", "再打来确认", "再打給您確認", "再打给您确认", "再跟您確認", "再跟你確認", "再跟您确认", "再回電", "再回电", "再回覆您", "再回复您", "等我們回電", "等我们回电", "等我們確認", "等我们确认", "等我們通知", "等我们通知", "才算數", "才算数", "才算成立", "候補", "候补", "還不確定", "还不确定",
    "仮予約", "仮押さえ", "折り返し", "改めてご連絡", "確定ではありません", "確定ではございません", "キャンセル待ち", "確認してからご連絡", "가예약", "다시 연락드", "다시 전화드", "연락드려야 확정", "확정은 아니", "확인 후 연락", "대기자", "대기로",
    "call you back", "call back to confirm", "get back to you", "will confirm later", "to be confirmed", "not final", "provisional", "provisionally", "tentative", "tentatively", "pencil you in", "pencilled in", "waiting list", "waitlist", "subject to", "le llamaremos", "te llamaremos", "lo llamamos para confirmar", "le confirmaremos", "te confirmaremos", "provisional", "por confirmar", "lista de espera",
    "on vous rappelle", "nous vous rappellerons", "je vous rappelle", "vous confirmera", "provisoire", "sous réserve", "liste d'attente", "rufen sie zurück", "rufe sie zurück", "rufen zurück", "melden uns", "melde mich", "vorläufig", "unter vorbehalt", "warteliste", "ligamos para confirmar", "ligo para confirmar", "retornamos", "provisório", "provisória", "a confirmar", "lista de espera",
    "la richiamiamo", "la richiamo", "richiameremo", "provvisori", "provvisoria", "provvisorio", "da confermare", "lista d'attesa", "bellen u terug", "bel u terug", "voorlopig", "onder voorbehoud", "wachtlijst", "โทรกลับไปยืนยัน", "โทรกลับเพื่อยืนยัน", "โทรยืนยันอีกที", "รอยืนยัน", "ยังไม่ยืนยัน", "คิวสำรอง", "สำรองไว้ก่อน",
    "gọi lại để xác nhận", "gọi lại xác nhận", "sẽ gọi lại", "giữ chỗ tạm", "tạm giữ", "danh sách chờ", "chờ xác nhận", "سنتصل بك", "بنتصل عليك", "نرجع نتصل", "نتصل بك للتأكيد", "مبدئي", "مبدئيا", "مبدئيًا", "قائمة الانتظار", "перезвоним", "перезвоню", "предварительно", "лист ожидания", "передзвонимо", "попередньо", "oddzwonimy", "wstępnie", "zavoláme zpět", "předběžně", "sizi arayacağız", "geçici olarak",
    "kami hubungi kembali", "daftar tunggu", "sementara",
    "醫師同意", "醫生同意", "医生同意", "医师同意", "問一下醫", "問醫師", "問醫生", "问一下医", "问医生", "问医师", "問一下師傅", "問老闆", "问老板", "再通知您", "再通知你", "再打給您", "再打給你", "再打给您", "再打给你", "再打電話給", "再打电话给", "再跟您說", "再跟您说", "有位子再", "有位置再", "有空位再", "確認後再", "确认后再", "再確認一次", "不一定有", "可能沒", "可能没", "看看能不能", "不敢保證", "不能保证", "不保證", "不保证",
    "確認が取れ", "確認が取れましたら", "先生に確認", "確認いたしまして", "後ほどご連絡", "後ほどお電話", "またご連絡", "空きが出", "여쭤보고", "물어보고", "확인되면", "확인되는 대로", "자리가 나면", "연락 드리겠", "연락드리겠", "전화드리겠", "전화 드리겠",
    "check with the doctor", "ask the doctor", "check with my", "have to ask", "need to ask", "have to check with", "need to check with", "let you know", "call you to confirm", "if something opens", "if a slot opens", "no guarantee", "can't guarantee", "can't promise", "not sure yet", "standby", "preguntar al doctor", "preguntarle al", "consultarlo con", "consultar con", "le aviso", "te aviso", "le avisamos", "le avisaremos", "le confirmo luego", "le llamo para confirmar", "le devolvemos la llamada", "si se libera",
    "voir avec le médecin", "voir avec le docteur", "demander au médecin", "je vous confirme plus tard", "on vous confirmera", "vous tiendrai au courant", "vous recontacte", "vous recontactera", "si une place se libère", "den arzt fragen", "die ärztin fragen", "mit dem arzt", "gebe ihnen bescheid", "geben ihnen bescheid", "sage ihnen bescheid", "sagen ihnen bescheid", "wenn etwas frei wird", "ohne gewähr", "perguntar ao médico", "falar com o médico", "aviso você", "te aviso", "avisamos", "retorno para confirmar", "se abrir vaga",
    "chiedere al medico", "chiedere al dottore", "sentire il medico", "le faccio sapere", "le facciamo sapere", "se si libera", "aan de arts vragen", "overleggen met", "laat het u weten", "laten het u weten", "als er iets vrijkomt", "ถามหมอ", "ถามคุณหมอ", "เช็กกับหมอ", "แจ้งอีกที", "แจ้งให้ทราบ", "ติดต่อกลับ", "ถ้ามีคิวว่าง", "โทรกลับ", "โทรแจ้ง", "hỏi bác sĩ", "hỏi lại bác sĩ", "báo lại", "báo sau", "gọi lại cho", "nếu có chỗ",
    "أسأل الدكتور", "اسأل الدكتور", "نسأل الدكتور", "أسأل الطبيب", "نخبرك", "بنخبرك", "نبلغك", "بنرد عليك", "نرد عليك", "نكلمك", "بنكلمك", "إذا توفر", "спросить у врача", "спрошу у врача", "уточню у врача", "уточнить у врача", "вам сообщим", "вам сообщу", "сообщим вам", "если освободится", "не гарантир", "запитаю лікаря", "запитати лікаря", "повідомимо вам", "вам повідомимо", "zapytać lekarza", "dam znać", "damy znać", "zeptat lékaře", "dáme vědět", "dám vědět", "doktora sorayım", "doktora sormam", "haber veririz", "haber veririm", "size dönüş",
    "tanya dokter", "kami kabari", "saya kabari", "nanti dikabari", "डॉक्टर से पूछ", "बता देंगे", "बताएंगे", "वापस कॉल", "ডাক্তারকে জিজ্ঞেস", "জানিয়ে দেব", "जानकारी देंगे", "sună înapoi", "vă anunțăm", "vă sunăm", "ringer tillbaka", "återkommer", "ringer tilbake", "ringer tilbage", "gir beskjed", "soitamme takaisin", "ilmoitamme", "θα σας καλέσουμε", "θα σας ενημερώσ", "να ρωτήσω τον γιατρό", "visszahívjuk", "értesítjük", "נחזור אליך", "נעדכן", "לשאול את הרופא",
];

/// They go and look. Said early on the call it is no more than that; where they say that it is
/// done, it is not.
pub(super) const LOOKS: &[&str] = &[
    "再看看", "看一下", "看看", "查一下", "我查", "再問", "再问", "確認一下", "确认一下", "見てみます", "お調べ", "確認します", "確認いたします", "볼게요", "보겠습니다", "확인해 볼", "let me see", "i'll see", "we'll see", "i will see", "let me check", "i'll check", "i will check", "déjeme ver", "voy a ver", "voy a mirar", "a ver si", "je vais voir", "je vais regarder", "je regarde", "laissez-moi voir",
    "ich schaue", "ich schau", "ich sehe nach", "mal sehen", "deixa eu ver", "vou ver", "vou verificar", "vediamo", "controllo", "verifico", "ik kijk", "even kijken", "ขอดูก่อน", "ขอเช็ก", "ขอเช็ค", "เดี๋ยวดู", "để em xem", "để xem", "kiểm tra", "خليني أشوف", "بشوف", "سأتحقق", "посмотрю", "проверю", "подивлюся", "sprawdzę", "podívám se", "bakayım", "bakacağım", "saya cek", "देखता हूँ", "देखती हूँ",
];

/// The owner takes it, and says what.
pub(super) const AGREES: &[&str] = &["接受", "同意", "承諾", "수락", "동의", "accept", "i accept", "i agree", "acepto", "j'accepte", "ich nehme", "annehmen", "aceito", "ยอมรับ", "أوافق", "موافق", "đồng ý", "согласен", "согласна", "accetto", "akkoord"];
/// They go away for a moment.
pub(super) const HOLDS: &[&str] = &[
    "稍等", "等一下", "稍候", "少々", "お待ちください", "잠시만", "잠깐만", "one moment", "a moment", "one second", "hold on", "bear with me", "un momento", "un segundo", "un instant", "un moment", "une seconde", "einen moment", "moment bitte", "augenblick", "um momento", "só um", "un attimo", "momentje", "รอสักครู่", "สักครู่", "chờ chút", "đợi chút", "chờ một", "đợi một", "لحظة", "دقيقة", "минутку", "секунду", "chwileczkę", "sebentar", "bir dakika",
];
/// The time is free: an offer, and no booking.
pub(super) const FREE_THEN: &[&str] = &[
    "有空", "有位", "可以", "還有", "还有", "空的", "空いて", "空きが", "可能です", "取れます", "お取りできます", "가능합니다", "가능해요", "비어", "자리 있", "is free", "are free", "have free", "available", "is open", "works", "is possible", "hay hueco", "hay sitio", "libre", "disponible", "es posible", "se puede", "c'est possible", "est possible", "est libre",
    "ist frei", "wäre frei", "noch frei", "ist möglich", "geht", "está livre", "disponível", "tem vaga", "é possível", "è libero", "è possibile", "c'è posto", "is vrij", "ว่าง", "còn trống", "còn chỗ", "متاح", "فاضي", "свободно", "есть место", "вільно", "jest wolne", "wolny termin", "je volno", "kosong", "tersedia", "müsait", "boş",
];
/// They look forward to it: that is a booking.
pub(super) const AWAITED: &[&str] = &["不見不散", "不见不散", "等您", "等你", "お待ち", "le espero", "te espero", "le esperamos", "we'll expect you", "expect you", "vi aspettiamo", "l'aspetto", "la aspettiamo", "ждем вас", "ждём вас", "chờ anh", "chờ chị", "ننتظرك", "erwarten sie", "vous attend", "esperamos"];
/// Asked of what has been: a "no" to it is about them, and not about the appointment.
pub(super) const EVER: &[&str] = &[
    "第一次", "初診", "初诊", "來過", "来过", "過嗎", "过吗", "初めて", "たことは", "처음", "적이", "first time", "first visit", "have you ever", "have you been", "have you booked", "have you had", "primera vez", "primera visita", "alguna vez", "ha tenido", "ha venido", "première fois", "première visite", "avez-vous déjà", "êtes-vous déjà", "schon einmal", "schon mal", "erste mal", "erste besuch",
    "primeira vez", "primeira consulta", "já veio", "já teve", "prima volta", "è già stato", "è già stata", "al eens", "eerste keer", "เคย", "ครั้งแรก", "đã từng", "lần đầu", "bao giờ", "من قبل", "أول مرة", "впервые", "первый раз", "были у нас", "вперше", "pernah", "pertama kali", "daha önce", "ilk kez",
];
/// A number with one of these is of no time and no amount.
pub(super) const PLACE_AFTER: &[&str] = &[
    "樓", "楼", "階", "층", "診", "诊", "號診", "号诊", "號櫃", "号柜", "號窗", "号窗", "號房", "号房", "號桌", "号桌", "番診察", "番窓口", "番の", "番カウンター", "호실", "번 창구", "번 진료실", "번 방", "碼", "码", "桁", "floor", "piso", "planta", "étage", "stock", "etage", "andar", "piano", "verdieping", "этаж", "поверх", "piętr", "patro", "kat",
];
pub(super) const PLACE_BEFORE: &[&str] = &[
    "room", "floor", "desk", "counter", "gate", "suite", "window", "door", "you're number", "you are number", "ending in", "ends in", "sala", "consultorio", "consultório", "ventanilla", "puerta", "piso", "planta", "terminado en", "terminación", "andar", "salle", "bureau", "étage", "guichet", "cabinet", "se terminant par", "zimmer", "raum", "schalter", "endet auf", "stanza", "ambulatorio", "sportello", "kamer", "balie", "кабинет", "кабинете", "кабінет", "этаж", "окно", "gabinet",
    "phòng", "tầng", "quầy", "ห้อง", "ชั้น", "เคาน์เตอร์", "غرفة", "الغرفة", "الطابق", "الدور", "ruang", "lantai", "loket", "末三碼", "末三码", "末四碼", "末四码", "後三碼", "后三码", "碼", "码", "下3桁", "下4桁", "끝자리", "뒷자리",
];
/// "2nd", "2e", "2º".
pub(super) const ORDINALS: &[&str] = &["st ", "nd ", "rd ", "th ", "er ", "e ", "ème ", "º", "°", "ª", ".", "-й ", "-м ", "-ом "];
/// After an hour.
pub(super) const CLOCK: &[&str] = &["點", "点", "時", "时", "시", ":", "：", "am", "a.m", "pm", "p.m", "uhr", "h ", "o'clock", "uur", "giờ", "час", "ч.", "โมง", "ทุ่ม", "de la"];

/// To bring: no condition.
pub(super) const PAPERS: &[&str] = &[
    "健保卡", "健保", "證件", "证件", "身分證", "身份證", "身份证", "病歷", "病历", "轉診", "转诊", "保険証", "身分証", "診察券", "紹介状", "신분증", "보험증", "보험카드", "진료의뢰서", "id", "identity", "identification", "passport", "insurance card", "health card", "referral", "documento", "documentos", "identificación", "dni", "tarjeta sanitaria", "volante",
    "pièce d'identité", "carte vitale", "carte d'identité", "ordonnance", "versichertenkarte", "gesundheitskarte", "krankenkassenkarte", "ausweis", "überweisung", "carteirinha", "documento com foto", "rg", "tessera", "tessera sanitaria", "impegnativa", "identiteitsbewijs", "verzekeringspas", "legitimatie", "บัตรประชาชน", "บัตรประกัน", "thẻ bảo hiểm", "căn cước", "chứng minh", "الهوية", "بطاقة التأمين", "паспорт", "полис",
];
/// Ahead of the time: no condition where it is said of coming, and one of everything else.
pub(super) const EARLY: &[&str] = &[
    "提早", "提前", "早到", "早點", "早点", "早め", "分前", "일찍", "미리", "분 전", "early", "earlier", "ahead of time", "beforehand", "before", "antes", "avance", "plus tôt", "avant", "früher", "vorher", "cedo", "prima", "anticipo", "eerder", "van tevoren", "ก่อน", "ล่วงหน้า", "sớm", "trước", "قبل", "مبكرا", "مبكرًا", "пораньше", "заранее", "раньше",
];
pub(super) const COMES: &[&str] = &[
    "到", "來", "来", "分", "お越し", "오시", "오세", "와 주", "도착", "분", "minut", "min.", "arriv", "come", "be here", "be there", "lleg", "veng", "venir", "venez", "komm", "erschein", "cheg", "venga", "komen", "kom ", "aanwezig", "มา", "ถึง", "นาที", "đến", "tới", "phút", "دقيقة", "دقائق", "الحضور", "تعال", "احضر", "прийти", "приход", "подойти", "минут",
];
/// After a number they make it minutes of being early, no other number of the offer's.
pub(super) const MINUTES: &[&str] = &["minut", "min", "phút", "минут", "хвилин", "menit", "dakika", "λεπτ", "मिनट", "মিনিট", "דקות", "دقيقة", "دقائق", "นาที", "분", "分"];

/// Whole words for a charge beside those the calls know already.
pub(super) const MORE_CHARGES: &[&str] = &[
    "低消", "最低消費", "最低消费", "掛號費", "挂号费", "費用", "费用", "收費", "收费", "付費", "付费", "違約金", "违约金", "開瓶費", "最低料金", "料金", "費用が", "キャンセル料", "요금", "비용", "위약금", "최소 주문", "minimum spend", "minimum charge", "no-show", "prepay", "pay in advance", "paid in advance", "payer d'avance", "consumo mínimo", "seña", "penalización", "señal de", "cobramos", "cobra",
    "minimum de consommation", "pénalité", "payant", "mindestverzehr", "mindestumsatz", "ausfallhonorar", "ausfallgebühr", "kosten", "consumação mínima", "sinal de", "multa", "cobramos", "caparra", "acconto", "penale", "cauzione", "consumazione minima", "aanbetaling", "borg", "toeslag", "minimale besteding", "no-showkosten", "ขั้นต่ำ", "ค่าปรับ", "ค่าใช้จ่าย", "เรียกเก็บ", "phí", "đặt cọc", "cọc", "tối thiểu",
    "عربون", "رسوم", "الحد الأدنى", "غرامة", "تأمين مسترد", "предоплата", "предоплату", "залог", "депозит", "штраф", "завдаток", "передоплата", "zadatek", "zaliczka", "záloha", "zálohu", "kaucja", "kaparo", "depozito", "uang muka", "deposito", "handpenning", "depositum", "varausmaksu", "avans", "előleg", "foglaló", "προκαταβολή", "अग्रिम", "एडवांस", "অগ্রিম",
    "ユーロ", "ドル", "유로", "달러", "евро", "євро", "долларов", "доларів", "ยูโร", "يورو", "دولار", "euro", "euros", "dollars", "dollar", "bucks", "quid", "pesos", "reais", "rupees", "lira", "tl", "liras", "ribu", "juta", "dp", "zł", "złotych", "kč", "korun", "грн", "гривень", "гривні", "lei", "forint", "kronor", "kroner", "franken", "francs", "ευρώ", "שקל", "שקלים", "ש\"ח", "nghìn", "ngàn", "triệu", "giá", "taksa", "cobro", "tarif", "tarifa",
];
/// Beginnings of words of paying.
pub(super) const PAY_BEGINS: &[&str] = &["pay", "paid", "price", "billed", "billing", "invoice", "copay", "co-pay", "card on file", "credit card", "debit card", "pago", "paga", "pagu", "abonar", "abono", "coût", "verser", "règle", "régl", "regler", "maksu", "maksa", "hinta", "cena je", "cena wizyty", "plată", "plăt", "fizet", "taxă", "avgift", "gebyr", "betal"];
/// Of paying wherever they stand in a word: "Stornogebühr", "annuleringskosten".
pub(super) const PAY_INSIDE: &[&str] = &[
    "自費", "自费", "自付", "匯款", "汇款", "轉帳", "转帐", "轉賬", "转账", "刷卡", "信用卡", "綁卡", "绑卡", "付款", "付錢", "付钱", "付清", "支付", "先付", "付現", "付现", "現金", "现金", "繳", "缴", "扣", "錢", "钱", "全額", "全额", "전액", "加收", "多收", "另收", "酌收", "補差", "补差", "至少點", "至少点", "每人至少", "一人至少", "每位至少", "低銷", "收你", "收您",
    "席料", "お通し", "チャージ", "キャンセル代", "代金", "代をいただ", "自費", "自己負担", "ドリンク制", "オーダー制", "払", "振込", "振り込", "クレジット", "カード番号", "有料", "会計", "費用", "진료비", "입금", "비용", "요금", "결제", "지불", "유료", "신용카드", "내셔야", "비가 있", "비가 따로", "비는 따로", "1메뉴", "1 메뉴", "이체",
    "cost", "cuesta", "precio", "tarjeta de crédito", "tarjeta de débito", "tarjeta para", "señal", "empreinte", "carte bancaire", "carte de crédit", "paiement", "prix", "honoraires", "kost", "gebühr", "pauschale", "bezahl", "zahlung", "kreditkarte", "preis", "hälfte", "custa", "preço", "sinal", "caução", "cartão de crédito", "prezzo", "carta di credito", "creditcard", "prijs", "vooraf betal",
    "โอน", "จ่าย", "ค่าจอง", "ค่ามัดจำ", "ค่ารักษา", "ราคา", "ชำระ", "บัตรเครดิต", "เงิน", "chuyển khoản", "trả tiền", "thanh toán", "trả trước", "tiền", "تدفع", "ندفع", "الدفع", "دفع", "كشفية", "غرامة", "تكلف", "تكلفة", "سعر", "فلوس", "رسوم", "عربون", "مبلغ", "ائتمان", "بنكي", "платн", "плата", "оплат", "предоплат", "передплат", "передоплат", "доплат", "стоимост", "стоит", "вартіст", "кошту", "тысяч", "рубл", "штраф", "залог", "аванс",
    "biaya", "bayar", "harga", "फीस", "फ़ीस", "शुल्क", "पैसे", "रुपय", "रुपए", "भुगतान", "खर्च", "जमा कर", "টাকা", "খরচ", "ücret", "kapora", "ödeme", "fiyat", "koszt", "opłat", "zapłac", "zapłat", "płatn", "poplat", "zaplat", "platb", "stojí", "κοστίζ", "πληρω", "χρέωσ", "תשלום", "לשלם", "עולה", "עלות", "kostar", "koster",
];
/// For nothing: taken out before the words of paying are looked for.
pub(super) const FREE: &[&str] = &[
    "不用錢", "不用钱", "不用付錢", "不用付钱", "不用付費", "不用付费", "不用繳", "不用缴", "免費", "免费", "不收錢", "不收钱", "無料", "무료", "free of charge", "at no cost", "no cost", "sin costo", "sin coste", "sans frais", "kostenlos", "kostenfrei", "kosteloos", "gratis", "бесплатн", "безкоштовн", "безплатн", "bezpłatn", "ücretsiz", "निःशुल्क", "ฟรี", "miễn phí", "مجانا", "مجانًا", "مجاني",
];
/// The care of a patient and who is in charge: the word of a charge in them is none.
pub(super) const CARE: &[&str] = &["pour la prise en charge", "pour une prise en charge", "pour votre prise en charge", "pour sa prise en charge", "pour une meilleure prise en charge", "pour vous prendre en charge", "pour la prendre en charge", "pour le prendre en charge", "person in charge", "is in charge"];
/// Beside [CARE]: who pays is what they speak of.
pub(super) const INSURES: &[&str] = &["sécu", "assurance", "mutuelle", "cpam", "vitale", "rembours", "partiel", "insurance"];
/// Before a number they make it money: 「收兩百」.
pub(super) const TAKES: &[char] = &['收', '交', '付', '扣', '繳', '缴', '補', '补', '押', '花'];

/// People, after their number.
pub(super) const PEOPLE: &[&str] = &["位", "人", "名", "명", "인", "people", "persons", "guests", "seats", "covers", "personas", "comensales", "personnes", "couverts", "personen", "leute", "gäste", "pessoas", "lugares", "persone", "coperti", "คน", "ท่าน", "ที่นั่ง", "người", "khách", "أشخاص", "اشخاص", "человек", "человека", "осіб", "людей", "orang", "kişi", "osób", "osoby", "osob", "personer", "henkilö", "persoane", "άτομα", "fő", "लोग", "लोगों", "জন"];
/// People, before it.
pub(super) const TABLE_FOR: &[&str] = &["table for", "party of", "room for", "seats for", "mesa para", "table pour", "tisch für", "tavolo per", "tafel voor", "стол на", "столик на", "stolik dla", "bàn cho", "meja untuk"];

/// The owner stops it, or puts it off, in the middle of an answer.
pub(super) const STOPS: &[&str] = &[
    "不要約", "不要约", "先不要", "先不用", "別約", "别约", "不用約", "不用约", "不約", "不约", "先別", "先别", "不要訂", "不要订", "別訂", "算了", "取消", "再想", "想一想", "想一下", "想看看", "考慮", "考虑", "先問", "先问", "暫停", "暂停", "等一下", "等等", "やめ", "キャンセル", "待って", "考え", "保留", "취소", "하지 마", "하지마", "잠깐", "생각해", "보류",
    "hold off", "don't book", "do not book", "stop", "cancel", "never mind", "forget it", "let me think", "think about it", "not yet", "wait", "ask first", "first ask", "no reserve", "no reserves", "cancela", "espera", "espere", "déjalo", "pensarlo", "annule", "annulez", "attends", "attendez", "laisse tomber", "réfléchir", "réfléchis", "nicht buchen", "abbrechen", "warte", "warten sie", "überlegen", "überleg", "não marque", "não marca", "deixa pra lá", "pensar",
    "ยกเลิก", "อย่าเพิ่ง", "รอก่อน", "ขอคิด", "hủy", "khoan", "đừng", "đợi", "suy nghĩ", "ألغ", "الغي", "انتظر", "توقف", "أفكر", "لا تحجز", "отмени", "отмените", "отмена", "подожди", "подождите", "не надо", "подумаю", "не записывай", "скасуй", "зачекай", "annulla", "aspetta", "lascia stare", "ci penso", "annuleer", "wacht", "batal", "tunggu", "iptal", "bekle", "anuluj", "poczekaj", "zrušit", "počkej",
];
/// An answer goes on with something of its own.
pub(super) const TIES: &[&str] = &[
    "但", "不過", "不过", "可是", "只要", "只能", "只跟", "只看", "一定要", "必須", "必须", "我要", "而且要", "另外", "順便", "顺便", "でも", "ただ", "ただし", "だけ", "あと", "하지만", "그런데", "대신", "꼭", "but", "only", "also", "make sure", "pero", "solo", "sólo", "además", "mais", "seulement", "uniquement", "surtout", "aber", "nur", "außerdem", "mas", "só", "somente", "também", "แต่", "เท่านั้น", "ด้วยว่า", "nhưng", "chỉ", "لكن", "بس", "فقط", "но", "только", "але", "лише", "тільки", "ma", "però", "soltanto", "maar", "alleen", "tapi", "hanya", "ama", "sadece", "ale", "tylko", "jen",
];
/// The question was about having it at all.
pub(super) const BOOKS: &[&str] = &["約", "约", "訂", "订", "掛號", "挂号", "登記", "登记", "確定要", "确定要", "予約", "取り", "예약", "book", "appointment", "reserve", "reservation", "confirm", "go ahead", "cita", "reserva", "confirm", "rendez-vous", "réserv", "termin", "buch", "reservier", "consulta", "marcar", "marco", "จอง", "นัด", "đặt", "hẹn", "حجز", "موعد", "أحجز", "запис", "брон", "prenot", "appuntament", "afspraak", "reserveer", "janji", "randevu", "wizyt", "termín"];
