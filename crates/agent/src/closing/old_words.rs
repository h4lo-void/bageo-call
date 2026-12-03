//! The word lists of this module as they were constants in the code before they moved into the data pack.
//! `tests::the_pack_reads_as_the_old_constants` compares the pack with them.

/// A question among the last words before it (「Mai anh có rảnh không. Chào anh」) is
/// asking, not parting; 「không sao」 / 「không có gì」 (no problem) are no question.
pub(super) const VI_QUESTION_WORDS: &[&str] = &["không", "chưa", "nào", "sao", "gì", "bao giờ", "mấy giờ", "ở đâu"];

/// The end announced, not yet said ("I won't keep you", 「那就先這樣」).
pub(super) const PRE_CLOSINGS: &[(&str, &[&str])] = &[
    ("en", &[
        "anyway i won't keep you", "i won't keep you", "won't keep you any longer",
        "i'll let you get back to it", "i'll let you get back to your day", "let me let you go",
        "i'll let you go", "that's all for now", "that's about it",
        // Getting back to them later ends this call too.
        "i'll call you back", "call you back later", "i'll text you back", "text you back later",
        "i'll get back to you", "get back to you later",
        // Not "gotta run" alone: "which program do I gotta run" asks something.
        "alright i gotta run", "okay i gotta run", "ok i gotta run", "anyway i gotta run", "sorry i gotta run",
        "well i gotta run", "i've gotta run", "sorry gotta run", "anyway gotta run",
        // Thanks for their help closes the call ("Thank you so much for your help").
        "thanks for your help", "thank you for your help", "thanks for the help", "thank you for the help",
        "thanks for helping", "thank you for helping", "appreciate your help", "appreciate the help",
    ]),
    ("zh-TW", &[
        "那就先這樣", "就先這樣", "先這樣", "先這樣子", "不耽誤你時間了", "不耽誤您時間了", "不耽誤你了",
        "不耽誤您了", "有問題再聯絡", "有問題再聯繫", "不打擾了", "不打擾您了", "不打擾你了",
        "再聯絡", "再聯繫", "再講", "再聊", "改天再聊", "晚點再說", "之後再說", "回頭再說",
        "再打給你", "再打給您", "再回電給你", "再回電給您", "再回你電話", "再回您電話", "再回你", "再回您",
        "簡訊回你", "簡訊回您",
        // Said to end the call: 「好那就這樣」「回頭聯絡」.
        "那就這樣", "好就這樣", "回頭聯絡", "回頭聯繫",
        // Thanks for their help closes the call.
        "謝謝你的幫忙", "謝謝您的幫忙", "謝謝幫忙", "謝謝你幫忙", "謝謝您幫忙", "感謝你的幫忙", "感謝您的幫忙",
    ]),
    ("zh-CN", &[
        "那就先这样", "就先这样", "先这样", "回头微信说", "回头微信聊", "不说了", "不耽误你时间了",
        "不耽误您时间了", "有问题再联系", "不打扰了", "不打扰您了", "再联系", "再联络", "再聊", "回头再说",
        "再打给你", "再打给您", "再回电给你", "再回你电话", "再回你", "再回您", "短信回你", "短信回您",
        "那就这样", "好就这样", "回头联系", "回头联络", "不打扰你了", "回聊",
        "谢谢你的帮忙", "谢谢您的帮忙", "谢谢帮忙", "感谢你的帮忙", "感谢您的帮忙",
    ]),
    ("yue", &[
        "係咁先", "系咁先", "就咁先", "唔阻你", "唔阻你啦", "唔阻你喇", "再打俾你", "再打畀你", "再覆你", "覆返你",
        "短訊覆你", "短讯覆你", "收線先", "收线先", "得閒再傾", "得闲再倾",
        "多謝你幫手", "多謝幫手", "多谢你帮手", "多谢帮手", "唔該你幫手", "唔该你帮手",
    ]),
    ("ja", &[
        "以上となりますが", "以上となります", "それではよろしくお願いいたします",
        "それではよろしくお願いします", "そろそろ切るね", "そろそろ切ります", "そろそろ失礼します",
        "折り返しご連絡いたします", "折り返しご連絡します", "折り返しお電話いたします", "折り返しお電話します",
        // A booking or a visit settled: 「それでは、当日はよろしくお願いいたします」 closes it.
        "当日はよろしくお願いいたします", "当日はよろしくお願いします",
        // Getting back to them later, as 折り返し does: 「また後ほどこちらからご連絡いたしますね」.
        "後ほどご連絡いたします", "後ほどご連絡します", "こちらからご連絡いたします", "こちらからご連絡します",
        "改めてご連絡いたします", "改めてご連絡します", "またご連絡いたします", "また連絡します",
        // 「では、お願いします」: leaving the matter in their hands ends the call.
        "ではお願いします", "ではお願いいたします", "じゃあお願いします", "ではよろしくお願いします",
        "ではよろしくお願いいたします", "じゃあよろしくお願いします",
    ]),
    ("ko", &[
        "나중에다시연락드릴게요", "다시연락드릴게요", "연락드릴게요", "연락드리겠습니다", "나끊는다", "그럼이만", "이만줄일게요",
        "이제끊을게요", "먼저끊을게요",
        "나중에통화해요",
        // Thanks for using the service or for the help: 「이용해 주셔서 감사합니다」.
        "이용해주셔서감사합니다", "이용해주셔서고맙습니다", "이용해주셔서감사드립니다",
        "도와주셔서감사합니다", "도와주셔서고맙습니다", "도와주셔서감사드립니다",
    ]),
    ("es", &[
        "bueno te dejo", "te dejo", "le dejo", "nada era solo eso", "era solo eso", "hablamos luego",
        "hablamos después", "hablamos despues",
        // Not "nos hablamos" alone: "desde entonces no nos hablamos" is no closing.
        "órale nos hablamos", "orale nos hablamos", "cualquier cosa te aviso", "cualquier cosa le aviso",
        // Thanks for the help: "Muchas gracias por la ayuda".
        "gracias por la ayuda", "gracias por su ayuda", "gracias por tu ayuda", "gracias por ayudarme",
        "gracias por atenderme", "le agradezco su ayuda", "te agradezco la ayuda",
    ]),
    ("fr", &[
        "je ne vous retiens pas plus longtemps", "je ne vous retiens pas", "je ne te retiens pas",
        "je vous laisse", "je te laisse", "je vous laisse à vos occupations", "je te laisse à tes occupations",
        "c'est noté", "c'est note",
        "merci pour votre aide", "merci de votre aide", "merci pour l'aide", "merci pour ton aide", "merci de ton aide",
    ]),
    ("de", &[
        "gut dann verbleiben wir so", "dann verbleiben wir so", "verbleiben wir so",
        "alles klar dann weiß ich bescheid", "dann weiß ich bescheid", "dann weiss ich bescheid",
        "danke für ihre hilfe", "danke für die hilfe", "danke für deine hilfe",
    ]),
    ("pt", &[
        "então tá bom", "entao ta bom", "combinado então", "combinado entao", "a gente se fala", "falamos depois",
        "obrigado pela ajuda", "obrigada pela ajuda", "obrigado pela atenção", "obrigada pela atenção",
        "obrigado pela atencao", "obrigada pela atencao",
    ]),
    ("th", &[
        "งั้นแค่นี้", "งั้นแค่นี้นะ", "แค่นี้นะ", "แค่นี้ก่อน", "แค่นี้", "เอาไว้คุยกันใหม่", "คุยกันแค่นี้ก่อน",
        // Thanks for using the service or for the help.
        "ขอบคุณที่ใช้บริการ", "ขอบคุณสำหรับความช่วยเหลือ", "ขอบคุณที่ช่วยเหลือ", "ขอบคุณที่ช่วย",
    ]),
    ("vi", &[
        "dạ vậy nhé", "vậy nhé", "vay nhe", "thế nhé", "the nhe", "thôi nhé",
        // "If anything, we'll be in touch later, okay": only with the closing particle.
        "có gì liên lạc sau nhé", "có gì liên lạc sau nha", "co gi lien lac sau nhe",
        "cảm ơn anh đã giúp", "cảm ơn chị đã giúp", "cảm ơn đã giúp đỡ", "cảm ơn vì đã giúp",
    ]),
    ("id", &[
        "oke sudah dulu ya", "sudah dulu ya", "sudah dulu", "udah dulu ya", "udah dulu", "segitu dulu ya", "itu saja",
        "saya tutup dulu ya", "saya tutup dulu", "tutup dulu ya",
        // Thanks for the help.
        "terima kasih atas bantuannya", "terima kasih atas bantuan anda", "terima kasih bantuannya",
        "makasih atas bantuannya", "makasih bantuannya", "terima kasih sudah membantu",
        "makasih infonya", "terima kasih infonya", "makasih atas infonya", "terima kasih atas infonya",
    ]),
    ("it", &[
        "allora ti lascio", "ti lascio", "la lascio", "non ti disturbo più", "non ti disturbo piu", "non la disturbo più", "non la disturbo piu",
        "non la trattengo", "non ti trattengo", "non la trattengo oltre", "non ti trattengo oltre", "per ora è tutto", "per ora e tutto",
        "è tutto per ora", "e tutto per ora", "ne parliamo dopo", "ti richiamo dopo", "la richiamo dopo", "ti chiamo dopo", "la chiamo dopo",
        "ti richiamo più tardi", "ti richiamo piu tardi", "la richiamo più tardi", "la richiamo piu tardi", "adesso attacco", "ora attacco",
        "grazie per l'aiuto", "grazie dell'aiuto", "grazie per la disponibilità", "grazie per la disponibilita",
        "grazie della disponibilità", "grazie della disponibilita",
    ]),
    ("ru", &["хорошо тогда до свидания", "ладно мне пора", "мне пора", "я перезвоню", "поговорим позже", "тогда пока", "всего вам доброго"]),
    ("ar", &["حسنا سأغلق الآن", "حسنا ساغلق الان", "لنتحدث لاحقا", "سأتصل بك لاحقا", "ساتصل بك لاحقا", "سأتركك الآن", "هذا كل شيء"]),
    ("hi", &[
        "ठीक है अब रखता हूँ", "बाद में बात करते हैं", "मैं बाद में कॉल करूँगा", "बस इतना ही", "अच्छा चलता हूँ",
        // Romanized "I'll put the phone down", only after okay / chalo: "main ek copy rakhta hoon" keeps a copy.
        "okay rakhta hoon", "ok rakhta hoon", "chalo rakhta hoon", "chalo ab rakhta hoon", "theek hai rakhta hoon",
        "okay rakhti hoon", "ok rakhti hoon", "chalo rakhti hoon", "chalo ab rakhti hoon", "theek hai rakhti hoon",
    ]),
    ("nl", &["ik houd u niet langer op", "ik hou je niet langer op", "dan spreken we later", "ik bel u later terug", "tot later"]),
    ("pl", &["nie zatrzymuję już", "nie zatrzymuje juz", "odezwę się później", "odezwe sie pozniej", "zadzwonię później", "zadzwonie pozniej", "to tyle na teraz"]),
    ("ro", &["nu vă mai rețin", "nu va mai retin", "nu te mai rețin", "nu te mai retin", "vorbim mai târziu", "vorbim mai tarziu"]),
    ("uk", &["добре тоді до побачення", "мені вже пора", "передзвоню пізніше", "поговоримо пізніше", "на все добре"]),
    ("bn", &["তাহলে এখন রাখছি", "পরে আবার কথা হবে", "আমি পরে ফোন করব", "আজ এই পর্যন্তই"]),
    ("mr", &["ठीक आहे आता ठेवतो", "नंतर बोलूया", "मी नंतर फोन करतो", "इतकेच होते"]),
    ("ta", &["சரி நான் வைக்கிறேன்", "பிறகு பேசலாம்", "நான் பிறகு அழைக்கிறேன்"]),
    ("te", &["సరే నేను పెడుతున్నాను", "తర్వాత మాట్లాడుదాం", "నేను తర్వాత ఫోన్ చేస్తాను"]),
    ("tr", &[
        "sizi daha fazla tutmayayım", "ben kapatıyorum", "kapatıyorum", "sonra konuşuruz", "sonra ararım",
        "tekrar ararım", "şimdilik bu kadar", "o zaman görüşürüz",
    ]),
    // Fourth batch. Not "I must go" alone (sl "moram iti", hr "moram ići"): "jutri moram
    // iti k zdravniku" goes on; not "þá er þetta komið" ("þá er þetta komið inn á skjáinn").
    ("is", &["takk fyrir símtalið", "við tölum saman síðar", "ég heyri í þér síðar", "hafðu það gott"]),
    ("sl", &[
        "ne bom vas več zadrževal", "ne bom vas več zadrževala", "ne bom te več zadrževal", "ne bom te več zadrževala",
        "to bi bilo vse",
    ]),
    ("mk", &["да не те задржувам повеќе", "да не ве задржувам повеќе", "фала што се јави", "толку од мене засега"]),
    ("sq", &["mos të të mbaj më gjatë", "mos t'ju mbaj më gjatë", "mbetemi në kontakt", "flasim më vonë"]),
    ("sv", &["jag ska inte hålla dig längre", "jag ska inte uppehålla dig längre", "tack för att du ringde", "jag ringer tillbaka senare"]),
    ("nb", &["jeg skal ikke holde deg lenger", "takk for at du ringte", "jeg ringer deg opp igjen senere"]),
    ("da", &["jeg skal ikke holde dig længere", "tak fordi du ringede", "jeg ringer tilbage lidt senere"]),
    ("fi", &["ei mulla muuta", "kiitos soitosta", "puhutaan myöhemmin lisää", "palataan asiaan"]),
    ("cs", &["nebudu vás zdržovat", "nebudu vás už zdržovat", "děkuji za zavolání", "zavoláme si později"]),
    ("sk", &["nebudem vás zdržiavať", "ďakujem za zavolanie", "zavoláme si neskôr"]),
    ("hu", &["nem tartom fel tovább", "most le kell tennem", "köszönöm a hívást", "később visszahívlak"]),
    ("bg", &["няма да ви задържам повече", "трябва да затварям", "хайде да не те задържам", "ще се обадя по късно"]),
    ("el", &["πρέπει να κλείσω", "δεν σας καθυστερώ άλλο", "θα σε πάρω αργότερα", "μιλάμε αργότερα"]),
    ("hr", &["neću vas više zadržavati", "nazvat ću kasnije", "moram prekinuti"]),
    ("sr", &["не бих вас више задржавао", "јавићу се касније", "ne bih vas više zadržavao", "javiću se kasnije"]),
    // Fifth batch: Asian, Middle Eastern, African and Baltic languages, and the
    // Bengali and Tamil ones the earlier lists did not have.
    ("he", &[
        "לא אעכב אותך יותר", "תודה על הזמן שלך", "זה הכול בינתיים", "אני חייבת לזוז", "זה הכל בינתיים",
        "אני חייב לזוז", "תודה על השיחה", "לא אעכב אותך", "תודה על הכול", "אחזור אלייך", "תודה על הכל", "אחזור אליך",
        "נהיה בקשר", "נמשיך מחר",
    ]),
    ("ms", &[
        "nanti saya hubungi semula", "nanti saya telefon balik", "itu sahaja daripada saya", "baiklah kalau macam tu",
        "saya ada kerja sikit", "saya minta diri dulu", "nanti kita sambung", "itu sahaja",
    ]),
    ("tl", &[
        "kailangan ko nang umalis", "tatawag ako ulit mamaya", "tawag na lang ulit", "usap tayo mamaya",
        "tatawag ako ulit", "mamaya na lang", "iyon lang muna", "yun lang muna",
        // Thanks for the help.
        "salamat sa tulong", "salamat po sa tulong", "salamat sa tulong mo", "salamat po sa tulong ninyo",
        "salamat po sa inyong tulong",
    ]),
    ("bn", &["এই পর্যন্তই থাক তাহলে", "তাহলে এখন রাখি", "পরে ফোন করছি"]),
    ("ur", &[
        "میں آپ کا مزید وقت نہیں لیتا", "میں آپ کا مزید وقت نہیں لیتی", "دعاؤں میں یاد رکھیے گا", "میں اجازت چاہوں گا",
        "میں اجازت چاہوں گی", "میں فون رکھتا ہوں", "میں فون رکھتی ہوں", "سلام کہیے گا",
    ]),
    ("ne", &["म अहिले राख्छु ल", "अहिलेलाई यति नै", "पछि फोन गर्छु", "यति नै गरौँ"]),
    ("si", &["දැන් තියන්නම්", "පස්සේ ගන්නම්", "හරි එහෙනම්"]),
    ("my", &["နောက်မှဆက်ပြောကြတာပေါ့", "အခုတော့ဒီလောက်ပဲ", "ဒီလောက်ပဲနော်", "ဒါပါပဲ"]),
    ("lo", &["ຂ້ອຍຕ້ອງໄປກ່ອນແລ້ວ", "ມີແຕ່ເທົ່ານີ້ແຫຼະ", "ບໍ່ລົບກວນແລ້ວເດີ້", "ດຽວໂທຫາໃໝ່ເດີ້", "ບໍ່ລົບກວນແລ້ວ"]),
    ("mn", &["би одоо явах хэрэгтэй байна", "утсаа тасалъя даа", "утсаа тасалъя", "орой залгая", "за ингээд"]),
    ("fa", &[
        "بیشتر از این وقتتون رو نمی‌گیرم", "من دیگه باید برم", "مزاحمتون نمیشم", "به کارهایت برس", "مزاحمت نمیشم",
        "سلام برسونید", "به کارات برس",
    ]),
    ("ps", &["په کور کې سلام ووایاست", "زه نور اجازه غواړم", "زه باید اوس لاړ شم", "نور مو نه مصروفوم"]),
    ("az", &[
        "sonra əlaqə saxlayarıq", "yaxşı mən bağlayıram", "başqa sualım yoxdur", "mən getməliyəm", "sizi yormayım",
        "zəngləşərik",
    ]),
    ("hy", &["էլ չխանգարեմ", "հետո կզանգեմ", "պետք է գնամ", "այսքանը"]),
    ("ka", &["კარგი გავთიშავ", "აღარ მოგაცდენ", "უნდა წავიდე", "სულ ეს იყო"]),
    ("sw", &[
        "nikuache uendelee na kazi", "sina swali lingine", "wacha nikate simu", "wacha nikuache", "basi inatosha",
        "ni hayo tu", "haya basi", "sawa basi",
    ]),
    ("am", &["ሌላ ጥያቄ የለኝም", "በኋላ እደውላለሁ", "ነገ እንቀጥላለን", "መሄድ አለብኝ", "ለዛሬ ይበቃል", "እሺ በቃ"]),
    ("af", &["ek moet nou gaan", "dis al"]),
    ("et", &[
        "rohkem küsimusi pole", "hea küll ma lõpetan", "pean nüüd minema", "tänan kõne eest", "ma lõpetan nüüd",
        "räägime hiljem",
    ]),
    ("lv", &[
        "tas arī viss no manas puses", "paldies par zvanu", "es jums atzvanīšu", "man tagad jāiet", "parunāsim vēlāk",
        "tas arī viss",
    ]),
    ("lt", &[
        "daugiau klausimų neturiu", "aš jums perskambinsiu", "pasikalbėsime vėliau", "ačiū už skambutį", "turiu bėgti",
    ]),
    ("be", &[
        "не буду вас больш затрымліваць", "пазней табе ператэлефаную", "дзякуй вам за дапамогу",
        "мушу класці слухаўку", "вялікі дзякуй за час", "пазней ператэлефаную", "дзякуй за дапамогу",
        "пазней пагаворым", "мне трэба бегчы", "мне пара ісці", "дзякуй за час", "на гэтым усё",
    ]),
    ("ta", &["நான் அப்புறம் கூப்பிடுறேன்", "வேற ஒண்ணும் இல்ல"]),
];

/// Goodbyes said only at the end.
pub(super) const FAREWELLS: &[(&str, &[&str])] = &[
    ("en", &[
        "bye", "bye bye", "byebye", "goodbye", "good bye", "talk to you soon", "talk soon", "take care",
        "have a great rest of your day", "have a good rest of your day", "enjoy the rest of your day",
        "cheers mate", "lovely ta", "ta ta", "see you", "see ya", "catch you later",
        "catch ya later", "ta ra", "slán", "slan", "slán go fóill", "slan go foill",
        "have a nice day", "have a good one", "have a nice one",
        "have a great day", "have a good day", "have a wonderful day", "have a lovely day", "have a great one",
        "have a great weekend", "have a good weekend", "have a nice weekend", "have a good evening",
        "have a nice evening", "have a great evening", "enjoy your day",
    ]),
    ("zh-TW", &[
        "掰掰", "掰", "拜拜", "再見", "再會", "掰囉", "掰掰囉", "掛囉", "掛啦", "先掛了", "我掛了", "我先掛了", "那我掛了",
        "那掛了",
        "好掛了",
    ]),
    ("zh-CN", &["再见", "再会", "挂了啊", "先挂了", "我挂了", "那挂了", "好嘞拜拜", "挂啰", "挂咯", "挂啦", "那我挂了", "好挂了"]),
    ("yue", &["得啦唔該晒", "得啦唔该晒", "得啦唔該曬", "先掛啦", "先挂啦", "拜拜啦", "byebye", "收線啦", "收线啦", "得閒再傾", "得闲再倾", "遲啲再傾", "迟啲再倾"]),
    ("ja", &[
        // A bare 「ありがとうございました」 is thanks, like 謝謝 elsewhere; with 本日は／今日は it closes.
        // 「失礼いたします／します」 is in GREETING_BYES so opening phrases never close on Turn 1.
        "本日はありがとうございました", "今日はありがとうございました", "じゃあね", "じゃあまた",
        "またね", "さようなら", "お疲れ様でした", "お疲れさまでした", "ではまた", "それではまた", "バイバイ",
        "ばいばい", "切るね", "切ります", "じゃあ切るね", "おやすみなさい",
    ]),
    ("ko", &[
        "들어가세요", "수고하세요", "끊겠습니다", "끊을게요", "끊을게", "먼저끊을게", "잘가", "잘가요", "잘가세요",
        "응끊어", "어끊어", "그래끊어", "안녕히계세요", "안녕히가세요", "다음에봬요",
        "수고하십시오", "들어가십시오",
        // 「그럼 수요일에 뵙겠습니다」: seeing them on the day ends the call (처음 뵙겠습니다 opens one).
        "에뵙겠습니다", "그때뵙겠습니다", "그럼뵙겠습니다", "또뵙겠습니다", "에봬요", "그때봬요",
    ]),
    ("es", &[
        "chao", "chau", "hasta luego", "hasta pronto", "cuídate", "cuidate", "cuídese", "cuidese",
        "un abrazo", "un beso", "besos", "adiós", "adios", "nos vemos",
        "que le vaya bien", "que te vaya bien", "que tenga buen día", "que tenga buen dia", "que tengas buen día", "que tengas buen dia",
        "que tenga un buen día", "que tenga un buen dia", "que tenga un lindo día", "que tenga un lindo dia",
        "que pase un buen día", "que pase un buen dia", "hasta la próxima", "hasta la proxima",
    ]),
    ("fr", &[
        "au revoir", "bonne journée", "bonne journee", "bonne soirée", "bonne soiree", "à bientôt",
        "a bientot", "bisous", "bises", "à plus", "je raccroche", "bonne continuation", "à tout à l'heure", "a tout a l heure",
        "à très vite", "a tres vite", "allez salut",
        "bonne fin de journée", "bonne fin de journee", "bon après midi", "bon apres midi", "bonne après midi",
        "bonne apres midi", "à demain", "a demain",
    ]),
    ("de", &[
        "auf wiederhören", "auf wiederhoren", "wiederhören", "schönen tag noch", "schönen tag", "tschüss",
        "tschüs", "tschuss", "baba", "pfiat di", "pfiat eich", "gute nacht", "schönen abend noch", "schonen abend noch",
        "machs gut", "machen sie es gut",
        "auf wiedersehen", "wiedersehen", "bis bald", "bis dann",
        // Austrian and Swiss goodbyes.
        "schönen feierabend", "schonen feierabend", "tschö", "pfiati", "uf wiederluege", "wiederluege",
    ]),
    ("pt", &[
        "tchau tchau", "tchau", "até logo", "ate logo", "até mais", "um abraço", "um abraco", "abraço", "abraco", "beijos",
        "beijo", "fica com deus", "vai com deus", "fique bem", "bom trabalho",
        // Portugal: 「…e continuação de um bom dia」.
        "continuação de um bom dia", "continuação de bom dia", "continuacao de um bom dia", "tenha um bom dia",
        "boa continuação",
        "até já", "ate ja", "passe bem",
        "tenha um ótimo dia", "tenha um otimo dia", "tenha uma boa tarde", "tenha uma boa noite", "até a próxima",
        "ate a proxima",
    ]),
    ("th", &[
        "บ๊ายบาย", "บายบาย", "ไว้คุยกันใหม่", "แล้วคุยกันใหม่", "แล้วพบกันใหม่", "พบกันใหม่", "ไปก่อนนะ", "วางสายนะ",
        "ไว้เจอกัน", "ไว้เจอกันใหม่",
    ]),
    ("vi", &[
        "tạm biệt", "tam biet", "hẹn gặp lại", "hen gap lai", "chào nhé", "chao nhe", "một ngày tốt lành",
        "ngày tốt lành",
        // "Have a good afternoon / morning / evening": 「Chúc anh một buổi chiều tốt lành ạ」.
        "buổi chiều tốt lành", "buổi sáng tốt lành", "buổi tối tốt lành", "chiều tốt lành", "tối tốt lành",
        // Hanging up out loud; not 「đừng cúp máy」 ("don't hang up").
        "thôi mình cúp máy", "thôi em cúp máy", "thôi mình cúp máy nha", "thôi em cúp máy nha",
        "em xin phép cúp máy", "mình xin phép cúp máy", "con xin phép cúp máy", "tôi xin phép cúp máy",
    ]),
    ("id", &["sampai jumpa", "sampai ketemu", "dadah"]),
    ("it", &[
        "arrivederci", "arrivederla", "buona giornata", "buongiornata", "buona serata", "buonanotte",
        "buona continuazione", "grazie a lei", "stammi bene", "stia bene", "a presto", "a domani",
        "ci vediamo", "ci sentiamo", "ciao ciao", "a dopo", "a più tardi", "a piu tardi", "buon proseguimento",
        "buon weekend", "buon fine settimana", "buona domenica", "ci risentiamo", "ci rivediamo", "a risentirci",
        "la saluto", "ti saluto", "vi saluto", "cordiali saluti",
        // "Un saluto" only after thanks: "sì, un saluto" answers "any message for her?".
        "grazie un saluto",
    ]),
    ("ru", &[
        "до свидания", "до свиданья", "всего доброго", "всего хорошего", "хорошего дня", "хорошего вечера",
        "до встречи", "до связи", "пока пока",
        // "Пока" after a closing word; alone it is in GREETING_BYES ("я пока не знаю").
        // Not "ну всё пока": "ну всё пока понятно" is "all clear so far".
        "давай пока", "удачи пока", "ну всё счастливо", "ну все счастливо",
    ]),
    ("ar", &[
        "مع السلامة", "مع السلامه", "إلى اللقاء", "الى اللقاء", "في أمان الله", "في امان الله", "وداعاً",
        "وداعا", "باي باي",
        // "Good night", said only on leaving; "come on, bye".
        "تصبح على خير", "تصبحين على خير", "تصبحون على خير", "تصبحوا على خير", "يلا سلام", "يلا باي",
    ]),
    ("hi", &[
        "अलविदा", "फिर मिलेंगे", "फिर मिलते हैं", "फिर बात करते हैं", "बाद में बात करते हैं",
        "आपका दिन शुभ हो", "बाय बाय",
    ]),
    ("nl", &[
        "tot ziens", "tot spreeks", "doei", "dag hoor", "fijne dag nog", "fijne avond",
        "doeg", "tot snel", "tot binnenkort", "spreek je later",
    ]),
    // "Na razie" is "bye" as the last words (or before pa / cześć / thanks): "Na razie nie wiem" is no goodbye.
    // With a name or another goodbye after it ("No to na razie, Ania") the older check decides.
    ("pl", &[
        "do widzenia", "na razie", "na razie pa", "na razie cześć", "na razie czesc", "na razie dzięki",
        "na razie dzieki", "na razie dziękuję", "na razie dziekuje", "do usłyszenia", "do uslyszenia",
        "dobrego dnia", "miłego dnia", "milego dnia",
        "no to cześć", "no to czesc", "miłego wieczoru", "milego wieczoru",
    ]),
    ("ro", &["la revedere", "pa pa", "o zi bună", "o zi buna", "toate cele bune", "pe curând", "pe curand"]),
    ("uk", &["до побачення", "на все добре", "гарного дня", "бувайте", "до зустрічі", "до зв'язку"]),
    ("bn", &["বিদায়", "আল্লাহ হাফেজ", "ভালো থাকবেন", "আবার কথা হবে", "রাখছি তাহলে", "শুভ দিন"]),
    ("mr", &["नमस्कार पुन्हा बोलू", "काळजी घ्या", "शुभ दिवस", "आता ठेवतो", "बाय बाय"]),
    // Not வருகிறேன் / వస్తాను alone: "I am coming" is no goodbye, "I'll go and come" is.
    ("ta", &[
        "போய் வருகிறேன்", "போயிட்டு வருகிறேன்", "போயிட்டு வரேன்", "பை பை", "பிறகு பேசலாம்", "நல்ல நாள்",
        "கவனமாக இருங்கள்",
    ]),
    ("te", &[
        "వెళ్ళొస్తాను", "వెళ్లొస్తాను", "సరే ఉంటాను", "ఇక ఉంటాను", "బై బై", "మళ్ళీ మాట్లాడుదాం", "శుభ దినం",
        "జాగ్రత్త",
    ]),
    ("tr", &[
        "hoşça kal", "hoşça kalın", "hoşçakal", "hoşçakalın", "görüşürüz", "görüşmek üzere", "iyi geceler",
        "kendine iyi bak", "kendinize iyi bakın", "güle güle", "allaha ısmarladık", "bay bay",
    ]),
    // Swedish, Norwegian, Danish, Finnish. "Ha det bra", "vi ses" and "farvel" are
    // everyday words too: GREETING_BYES.
    ("sv", &["hej då", "hejdå"]),
    ("nb", &["hei så lenge", "takk for praten"]),
    ("da", &["fortsat god dag", "hav en god dag", "hav det godt", "tak for snakken"]),
    ("fi", &["kuulemiin", "kiitos ja hei", "hyvää päivänjatkoa"]),
    // Czech, Slovak. Not "zatím" alone: "je to tak zatím" is "so far".
    ("cs", &[
        "na shledanou", "nashledanou", "nashle", "mějte se", "mějte se hezky", "tak se mějte", "pěkný zbytek dne",
        "hezký zbytek dne", "zatím ahoj", "zatím čau", "tak pa",
    ]),
    ("sk", &[
        "dovidenia", "do videnia", "majte sa", "majte sa pekne", "maj sa", "maj sa pekne", "pekný zvyšok dňa",
        "zatiaľ ahoj", "zatiaľ čau",
    ]),
    ("hu", &[
        "viszlát", "viszontlátásra", "viszonthallásra", "további szép napot", "további szép napot kívánok", "akkor szia",
    ]),
    ("bg", &["дочуване", "айде чао"]),
    // Croatian and Serbian in Latin letters.
    ("hr", &["doviđenja", "dovidjenja", "do viđenja", "ajde bok"]),
    ("sr", &["ajde ćao"]),
    ("uk", &["давай бувай", "ну все па па"]),
    // Fourth batch: Icelandic, Slovenian, Macedonian and Albanian, and goodbyes the
    // earlier lists did not have. Words that are greetings or everyday words too
    // ("heyrumst", "se slišimo", "се слушаме", "dëgjohemi": also "we can hear each
    // other") are in GREETING_BYES.
    ("is", &["bless bless", "bless", "bæ bæ", "bæ", "bæjó", "vertu sæll", "vertu sæl", "vertu blessaður", "vertu blessuð"]),
    ("sl", &["nasvidenje", "na svidenje", "adijo", "lepo bodite", "fejst bodite", "se slišimo kasneje", "se slišiva kasneje"]),
    ("mk", &["ајде пријатно", "ајде се слушаме", "ајде чао", "до гледање", "збогум", "ајде со здравје", "ќе се чуеме"]),
    ("sq", &["mirupafshim", "mirë u pafshim", "hajde mirupafshim", "kalofsh mirë", "kalofshi mirë", "gjithë të mirat", "shihemi më vonë"]),
    // "Have a nice rest of the day": "…, ha en fin dag videre", "ha en fortsatt bra dag".
    ("sv", &["hej så länge", "ha en fortsatt bra dag", "ha en fortsatt trevlig dag", "fortsatt trevlig dag"]),
    ("nb", &["ha en fin dag videre", "ha en god dag videre", "ha en fin kveld videre", "ha en fortsatt fin dag"]),
    ("da", &["hej så længe", "kan du have det godt", "hav en fortsat god dag"]),
    ("fi", &["näkemiin", "kiitos hei"]),
    ("cs", &["na slyšenou", "měj se"]),
    ("sk", &["do počutia"]),
    ("hu", &["viszhall", "pá pá", "puszi"]),
    ("bg", &["довиждане", "до чуване", "ще се чуем", "чао засега"]),
    ("el", &["αντίο", "εις το επανιδείν", "τα ξαναλέμε"]),
    // A wish with "να έχετε" at the end ("Καλό υπόλοιπο ημέρας να έχετε!") is said on leaving.
    ("el", &[
        "καλό υπόλοιπο ημέρας να έχετε", "καλό υπόλοιπο να έχετε", "καλή συνέχεια να έχετε", "καλή μέρα να έχετε",
        "καλό απόγευμα να έχετε", "καλό βράδυ να έχετε",
    ]),
    // "Σας ευχαριστώ πολύ και καλή σας μέρα!": a wish joined to thanks with "και" is said on leaving.
    ("el", &[
        "και καλή σας μέρα", "και καλή σας ημέρα", "και καλή μέρα", "και καλή ημέρα", "και καλό σας απόγευμα",
        "και καλό απόγευμα", "και καλό σας βράδυ", "και καλό βράδυ", "και καλή σας συνέχεια", "και καλή συνέχεια",
    ]),
    ("hr", &["do slušanja", "čujemo se poslije"]),
    ("sr", &["довиђења", "ајде здраво", "ајде ћао", "ајд ћао", "ajde zdravo", "чујемо се после", "čujemo se posle"]),
    // Fifth batch. Greetings, wishes and everyday words that also say goodbye are in
    // GREETING_BYES: Hebrew "שלום" and "נדבר", Swahili "salama" ("nimefika salama"),
    // Georgian "კარგად" ("well"), Lithuanian "ate" and "iki" (English "ate", "until").
    ("he", &[
        "שיהיה לילה טוב", "ושיהיה יום טוב", "והמשך יום נעים", "שיהיה יום טוב", "שיהיה ערב טוב", "המשך יום נעים",
        "המשך ערב נעים", "המשך יום טוב", "נדבר אחר כך", "יאללה ביי", "ולילה טוב", "ושבת שלום", "ויום טוב", "וערב טוב",
        "ולהתראות", "טוב ביי", "ביי ביי", "להתראות", "וכל טוב", "להשתמע", "וביי", "ביי",
    ]),
    // "See you" (נתראה), alone or with a time ("נתראה בשישי", "נתראה ביום ראשון"): said on leaving.
    ("he", &[
        "נתראה", "נתראה בקרוב", "נתראה מחר", "נתראה אחר כך", "נתראה מאוחר יותר", "נתראה בשבוע הבא", "נתראה בשבת",
        "נתראה בראשון", "נתראה בשני", "נתראה בשלישי", "נתראה ברביעי", "נתראה בחמישי", "נתראה בשישי",
        "נתראה ביום ראשון", "נתראה ביום שני", "נתראה ביום שלישי", "נתראה ביום רביעי", "נתראה ביום חמישי",
        "נתראה ביום שישי", "נתראה ביום שבת",
        "נתראה אז", "נתראה שם", "ויום טוב גם לך", "יום טוב גם לך", "גם לך יום טוב",
    ]),
    ("ms", &[
        "nanti kita sembang lagi", "selamat tinggal", "saya letak dulu", "jumpa lagi", "ok lah bye", "gerak dulu",
        "jaga diri", "babai",
    ]),
    ("tl", &[
        "hanggang sa muli", "sige na bye", "ibaba ko na", "baba ko na", "una na ako", "paalam po", "kita kits",
        "sige bye", "bye na", "paalam",
    ]),
    ("bn", &[
        "ঠিক আছে রাখছি", "পরে কথা হবে", "আচ্ছা রাখছি", "খোদা হাফেজ", "তাহলে রাখি", "ভালো থেকো", "শুভরাত্রি", "টাটা",
        "বাই",
    ]),
    ("ur", &[
        "بعد میں بات کرتے ہیں", "اپنا خیال رکھیے گا", "اپنا خیال رکھنا", "فی امان اللہ", "پھر بات ہوگی",
        "پھر ملتے ہیں", "اللہ حافظ", "اچھا بائے", "خدا حافظ", "رب راکھا",
        "الله حافظ",
    ]),
    ("ne", &[
        "पछि कुरा गरौँला", "पछी कुरा गरौँला", "फोन राखेँ ल", "पछि बोलम्ला", "पछी बोलम्ला", "शुभ रात्री", "राखेँ है",
        "ल म गएँ", "टाटा", "बाइ",
    ]),
    ("si", &[
        "එහෙනම් මං කැපුනා", "ගිහිල්ලා එන්නම්", "එහෙනම් අපි ගියා", "එහෙනම් මං ගියා", "පස්සේ කතා කරමු", "ගිහින් එන්නම්",
        "ආයෙ සෙට් වෙමු", "බුදු සරණයි", "සුභ ගමන්", "බායි", "ටටා",
    ]),
    ("my", &[
        "ဖုန်းချလိုက်တော့မယ်နော်", "နောက်မှပြန်ဆက်လိုက်မယ်", "နောက်မှစကားပြောကြမယ်", "သွားတော့မယ်နော်", "ကောင်းသောညပါ",
        "ဘိုင်ဘိုင်", "ဒါပဲနော်", "တာ့တာ",
    ]),
    ("lo", &["ຊ່ຳນີ້ກ່ອນເດີ້", "ວາງສາຍກ່ອນເດີ້", "ໄປກ່ອນເດີ້", "ລົມກັນໃໝ່", "ພົບກັນໃໝ່", "ຝັນດີເດີ້", "ບ່າຍໆ"]),
    ("mn", &[
        "сайн сууж байгаарай", "сайхан амраарай", "дараа холбогдьё", "эргээд залгая", "дараа уулзъя", "түр баяртай",
        "эргээд ярья", "за баяртай", "дараа ярья", "баяртай",
    ]),
    ("fa", &[
        "مواظب خودتون باشید", "مراقب خودت باش", "مواظب خودت باش", "به امید دیدار", "خدا به همراهت", "خدانگهدار",
        "خداحافظ", "روز خوش", "شب خوش",
    ]),
    ("ps", &[
        "د خدای په امان", "خدای دې مل شه", "په مخه مو ښه", "په مخه دې ښه", "بیا به غږیږو", "په خیر اوسئ", "خدای پامان",
        "الله پامان", "ژوندي اوسئ", "مخه ښه",
    ]),
    ("az", &[
        "gecəniz xeyrə qalsın", "özünüzə yaxşı baxın", "sonra danışarıq", "özünə yaxşı bax", "sağlıqla qalın",
        "salamat qalın", "görüşərik", "xudahafiz", "hələlik",
    ]),
    ("hy", &["ցտեսություն", "լավ մնացեք", "կհանդիպենք", "բարի գիշեր", "լավ մնա"]),
    ("ka", &[
        "მოგვიანებით დაგირეკავ", "კარგად ბრძანდებოდეთ", "მერე ვილაპარაკოთ", "ღამე მშვიდობისა", "კარგად იყავით",
        "კარგად იყავი", "აბა დროებით", "აბა კარგად", "ნახვამდის",
    ]),
    ("sw", &[
        "tutazungumza baadaye", "tutaonana baadaye", "tutaongea kesho", "nenda salama", "usiku mwema", "baki salama",
        "tutaonana", "kwaheri",
    ]),
    ("am", &["በኋላ እንገናኝ", "ነገ እንገናኝ", "ደህና እደሩ", "በሰላም ሁኑ", "ደህና ሁኑ", "ደህና ሁን", "ደህና ሁኚ", "ደህና ዋሉ", "ደህና ዋል", "ቻው"]),
    ("af", &[
        "lekker aand verder", "lekker dag verder", "sien jou later", "praat later", "mooi loop", "tot later",
        "totsiens", "mooi bly", "goeienag", "tatta", "baai",
    ]),
    ("et", &[
        "kena päeva jätku", "jääme kuuldele", "kuulmiseni", "nägemiseni", "kõike head", "head aega", "nägemist",
        "homseni", "tšauki", "pakaa",
    ]),
    ("lv", &[
        "uz sadzirdēšanos", "uz saredzēšanos", "līdz rītdienai", "uz redzēšanos", "ar labu nakti", "jauku dienu",
        "visu labu", "atā",
    ]),
    ("lt", &["susiskambinsime", "iki pasimatymo", "iki malonaus", "geros dienos", "iki greito", "viso gero"]),
    ("be", &[
        "да хуткай сустрэчы", "усяго найлепшага", "усяго добрага", "да пабачэння", "да сустрэчы", "да заўтра",
        "дабранач", "бывайце",
    ]),
    ("ta", &[
        "பத்திரமா போயிட்டு வாங்க", "உடம்பை பார்த்துக்கோங்க", "சரிங்க வச்சிடறேன்", "அப்புறம் பேசலாம்",
        "நாளைக்கு பேசலாம்", "சரி வைக்கிறேன்", "போயிட்டு வாங்க", "சரி பாய்",
    ]),
    // Sixth batch: Cebuano, Haitian Creole, Kannada, Malayalam, Gujarati, Punjabi.
    ("ceb", &["amping kanunay", "hangtod sa sunod", "una na ko ha", "ari na ko", "sige babay", "babay na"]),
    ("ht", &["n a pale pita", "nap pale pita", "n a wè pita", "nap wè pita", "pran swen tèt ou", "pase yon bon jounen", "babay"]),
    ("kn", &["ಹೋಗಿ ಬರುತ್ತೇನೆ", "ಮತ್ತೆ ಸಿಗೋಣ", "ಮತ್ತೆ ಮಾತನಾಡೋಣ", "ಶುಭ ರಾತ್ರಿ", "ಇರುತ್ತೇನೆ", "ಬೈ ಬೈ"]),
    ("ml", &["പോയി വരാം", "പിന്നെ സംസാരിക്കാം", "പിന്നെ കാണാം", "ശരി വെക്കട്ടെ", "ശുഭരാത്രി", "ബൈ ബൈ"]),
    ("gu", &["પછી વાત કરીએ", "ફરી મળીશું", "ચાલો મૂકું છું", "આવજો", "શુભ રાત્રિ", "બાય બાય"]),
    ("pa", &["ਫਿਰ ਗੱਲ ਕਰਦੇ ਹਾਂ", "ਫਿਰ ਮਿਲਾਂਗੇ", "ਚੰਗਾ ਜੀ ਰੱਖਦਾ ਹਾਂ", "ਰੱਬ ਰਾਖਾ", "ਸ਼ੁਭ ਰਾਤਰੀ", "ਬਾਏ ਬਾਏ"]),
];

/// Greetings that also say goodbye: farewells only once the business is done
/// ([`ClosingMachine::greeting_bye_counts`]).
pub(super) const GREETING_BYES: &[(&str, &[&str])] = &[
    ("ja", &["失礼いたします", "失礼致します", "失礼します"]),
    ("ko", &["수고하십니다", "수고하셨습니다", "안녕"]),
    ("th", &["สวัสดีค่ะ", "สวัสดีครับ", "สวัสดี"]),
    ("vi", &[
        "chào anh ạ", "chào chị ạ", "chào cô ạ", "chào chú ạ", "chào bác ạ", "chào anh", "chào chị", "chào em",
        "chào bạn", "chào cô", "chào chú", "chào bác", "chào ông", "chào bà", "chao anh",
    ]),
    ("id", &[
        "selamat siang", "selamat pagi", "selamat sore", "selamat malam",
        // Opens a call as often as it ends one.
        "assalamualaikum", "assalamu'alaikum", "assalamu alaikum",
    ]),
    // "Buon lavoro" and "alla prossima" are everyday words too ("cerco un buon lavoro").
    ("it", &["ciao", "buongiorno", "buonasera", "buon pomeriggio", "buon lavoro", "alla prossima"]),
    // Swiss "tschau" and "adieu" are said on meeting too; "Ade" is also a name.
    ("de", &["servus", "tschau", "adieu", "ade"]),
    // "All the best" also sits inside sentences ("all the best doctors").
    ("en", &["all the best"]),
    ("fr", &["salut", "bonsoir"]),
    // "¡Feliz día!" also opens a call on a birthday or a holiday.
    ("es", &["buenas noches", "buenas tardes", "buen día", "buen dia", "buenos días", "buenos dias", "feliz día", "feliz dia"]),
    ("pt", &["boa noite", "boa tarde", "cumprimentos"]),
    // "Бывай" is also "be (here more often)", "созвонимся" also "we'll talk
    // (tomorrow)" in a plan.
    ("ru", &["пока", "созвонимся", "бывай"]),
    // Greetings at the start too (السلام عليكم, سلام, نهارك سعيد), or words of a
    // sentence ("عملية سلام", "لا تخاف، الله معك", "الأولاد في رعاية الله", "تفاح باي").
    ("ar", &[
        "السلام عليكم", "سلام عليكم", "سلام", "باي", "بأمان الله", "بامان الله", "في رعاية الله", "الله معك",
        "نهارك سعيد",
    ]),
    ("hi", &["नमस्ते", "नमस्कार"]),
    // "Het was een fijne dag", "ik ben bezig tot straks", "ik daag hem uit"; Flemish
    // "salu" and "hoi hoi" also greet.
    ("nl", &[
        "fijne dag", "prettige dag", "prettige avond", "goed weekend", "fijn weekend", "werk ze", "tot straks",
        "salukes", "salu", "hoi hoi", "daag", "goedendag", "dag",
    ]),
    // "Nic do zobaczenia" is "nothing to see", "trzymaj się poręczy" "hold the rail";
    // "wszystkiego dobrego" also opens a birthday call.
    ("pl", &["cześć", "czesc", "do zobaczenia", "trzymaj się", "trzymaj sie", "wszystkiego dobrego"]),
    ("ro", &["bună ziua", "buna ziua"]),
    ("uk", &["бувай", "па па"]),
    ("mr", &["नमस्कार"]),
    ("ta", &["வணக்கம்"]),
    ("te", &["నమస్కారం"]),
    // Not "eyvallah": "anladım, eyvallah" is "got it, thanks" in the middle of a call.
    ("tr", &["iyi günler", "iyi akşamlar", "kolay gelsin", "hayırlı günler"]),
    // Also everyday words: "Hon verkar ha det bra", "jag vet inte när vi ses", "sen var
    // det tack och hej". Not "vi hörs" / "vi høres": "we can hear each other".
    ("sv", &["ha det så bra", "ha det bra", "ha det gott", "vi ses", "tack och hej"]),
    // "I Norge er det norsk som snakkes", "Hun ser ut til å ha det godt".
    ("nb", &["ha det godt", "vi snakkes", "snakkes senere", "snakkes", "ha en fin dag"]),
    // "Vi tog et sidste farvel", "jeg ved ikke hvornår vi snakkes ved".
    ("da", &["farvel", "vi snakkes ved"]),
    // Greetings as well. Not "nähdään": "odotetaan ja nähdään" is "let's wait and see".
    ("fi", &["moikka", "heippa", "moi moi", "hei hei"]),
    ("cs", &["ahoj", "čau", "hezký den"]),
    // "Nemal som dobrú noc", "bol to pekný deň".
    ("sk", &["čaute", "pekný deň", "dobrú noc"]),
    // "Szép napot kívánok" also opens a call; "minden jót" a birthday call.
    ("hu", &["sziasztok", "szia", "szép napot kívánok", "szép napot", "minden jót"]),
    // "A fost o zi frumoasă". Not "ne auzim" ("nu ne auzim": we can't hear each other)
    // or "numai bine" ("Ce faceți? Mulțumesc, numai bine").
    ("ro", &["o zi frumoasă", "o zi frumoasa", "seară bună", "seara buna", "spor la treabă", "spor la treaba"]),
    // "Беше приятен ден", "днес имам лека работа". Not "живи и здрави": "how are you" is
    // answered with it.
    ("bg", &["чао чао", "чао", "приятен ден", "хубав ден", "лека вечер", "всичко добро", "лека работа", "до скоро"]),
    // "Έτσι τα λέμε", "ήταν καλό βράδυ", "η σειρά δεν είχε καλή συνέχεια"; "τι έγινε,
    // γεια" opens a call. Not "έλα γεια", which also opens one.
    ("el", &[
        "έγινε γεια", "εγινε γεια", "γεια σας", "γεια σου", "γεια χαρά", "τα λέμε", "καλό βράδυ", "καλό απόγευμα", "χαιρετώ",
        "καλή συνέχεια",
    ]),
    // "Mama šalje lijep pozdrav", "bio je ugodan dan". Not "čujemo se": "ne čujemo se"
    // is "we can't hear each other".
    // Slovenian "lep pozdrav" sits here, before "pozdrav", so it is read as a whole.
    ("hr", &["bok", "vidimo se", "ugodan dan", "lijep pozdrav", "lep pozdrav", "pozdrav", "svako dobro", "laku noć", "laku noc"]),
    // "Bilo je prijatno".
    ("sr", &["ćao", "prijatno", "sve najbolje"]),
    // "Ми завтра зідзвонимось", "лікар сказав: бережіть себе". Not "на зв'язку": "I'm on the line".
    ("uk", &[
        "тихого дня", "зідзвонимось", "зідзвонимося", "усього найкращого", "всього найкращого", "бережіть себе", "бережи себе",
    ]),
    // Fourth batch. "Við heyrumst miklu betur núna", "zdaj se slišiva bolj čisto", "добро
    // ли се слушаме", "a dëgjohemi": also "we can hear each other". "Bil je lep dan",
    // "denes vremeto e mnogu prijatno", "sapo i urova ditën e mirë korrierit". Not the
    // Slovenian "vse dobro": "Kako ste? Hvala, vse dobro" answers "how are you".
    ("is", &["sæll", "sæl", "blessaður", "blessuð", "heyrumst", "við heyrumst"]),
    ("sl", &["čao", "živjo", "lep dan", "lahko noč", "se slišimo", "se slišiva", "se vidimo", "se vidiva", "srečno"]),
    ("mk", &["се слушаме", "се гледаме", "убав ден", "добра ноќ"]),
    ("sq", &["tung", "tungjatjeta", "çao", "dëgjohemi", "shihemi", "ditën e mirë", "natën e mirë"]),
    // "Vi tog adjø med bilen", "vi hade en trevlig helg", "selv om vi sees i morgen".
    ("sv", &["adjö", "trevlig helg"]),
    ("nb", &["adjø", "god helg", "vi sees", "ha det fint"]),
    ("da", &["vi tales ved", "god weekend", "godnat"]),
    ("fi", &["soitellaan", "palaillaan", "kuullaan"]),
    ("hu", &["jó éjszakát", "majd beszélünk"]),
    // "Само затварям прозореца", "сега чуваме се по-ясно".
    ("bg", &["чуваме се", "всичко хубаво", "затварям"]),
    // Not "να είστε καλά": the older lists keep "Ευχαριστώ, να είστε καλά" open.
    ("el", &["καλό υπόλοιπο ημέρας", "καλό υπόλοιπο", "καλό μεσημέρι", "κλείνω"]),
    // "Καλή σας μέρα, είμαι από την τράπεζα…" opens a call.
    ("el", &[
        "καλή σας μέρα", "καλή σας ημέρα", "καλό σας απόγευμα", "καλό σας βράδυ", "καλή σας συνέχεια", "καλή μέρα", "καλή ημέρα",
        "καλημέρα σας",
    ]),
    ("hr", &["drži se", "ugodan ostatak dana"]),
    // Serbian in Cyrillic letters; "здраво", "пријатно" and "поздрав" are Macedonian too.
    ("sr", &["ћао", "здраво", "пријатно", "свако добро", "све најбоље", "видимо се", "поздрав", "лаку ноћ", "zdravo"]),
    // Fifth batch: greetings and wishes ("יום טוב", "magandang araw", "روز بخیر") and everyday
    // words ("ingat": careful, "baadaye": later, "დროებით": for now, "dag": day).
    ("he", &["לילה טוב", "שבת שלום", "יום טוב", "ערב טוב", "כל טוב", "שלום", "נדבר"]),
    // "You too" after the other side's wish: it answers a goodbye, and is no goodbye in a question.
    ("he", &["וגם לך", "גם לך"]),
    ("ms", &["salam sejahtera", "selamat jalan", "hati hati"]),
    ("tl", &[
        "magandang umaga", "magandang hapon", "magandang araw", "magandang gabi", "ingat po kayo", "ingat kayo",
        "ingat po", "ingat ka", "ingat",
    ]),
    ("bn", &["আসসালামু আলাইকুম", "দেখা হবে", "নমস্কার"]),
    ("ur", &["السلام علیکم", "خوش رہیں", "شب بخیر", "آداب"]),
    ("si", &["ආයුබෝවන්", "ජය වේවා"]),
    ("my", &["နားတော့မယ်နော်", "ဂရုစိုက်နော်"]),
    ("lo", &["ໂຊກດີເດີ້", "ສະບາຍດີ", "ໂຊກດີ"]),
    ("mn", &["амжилт хүсье"]),
    ("fa", &["قربان شما", "روز بخیر", "عصر بخیر", "شب بخیر", "قربانت", "فعلاً", "فعلا"]),
    ("ps", &["شپه مو پخیر"]),
    ("az", &["uğurlar"]),
    ("hy", &["հաջողություն", "կխոսենք", "առայժմ", "հաջող"]),
    ("ka", &["დროებით", "კარგად", "მაგრად"]),
    ("sw", &["siku njema", "kwaherini", "baadaye", "salama", "salaam"]),
    ("am", &["ጤና ይስጥልኝ", "መልካም ቀን", "ሰላም"]),
    ("af", &["goeiedag", "dag"]),
    ("et", &["tšau", "tsau", "hei"]),
    ("lv", &["sazvanāmies", "tiekamies", "sveiki", "čau"]),
    ("lt", &["sėkmės", "čiau", "viso", "iki", "ate"]),
    ("be", &["добрага вечара", "стэлефануемся", "беражы сябе", "добрага дня", "шчасліва", "пакуль"]),
    ("ta", &["வணக்கம்"]),
    ("ceb", &["maayong buntag", "maayong hapon", "maayong gabii", "maayong adlaw", "amping"]),
    ("ht", &["bonjou", "bonswa", "pase bon jounen"]),
    ("kn", &["ನಮಸ್ಕಾರ", "ಶುಭ ದಿನ"]),
    ("ml", &["നമസ്കാരം", "ശുഭദിനം"]),
    ("gu", &["નમસ્તે", "જય શ્રી કૃષ્ણ", "શુભ દિવસ"]),
    ("pa", &["ਸਤ ਸ੍ਰੀ ਅਕਾਲ", "ਸ਼ੁਭ ਦਿਨ"]),
];

/// How calls are answered and opened; never a goodbye by themselves.
pub(super) const OPENING_GREETINGS: &[&str] = &[
    "喂", "你好", "您好", "哈囉", "哈啰", "もしもし", "お世話になっております", "お世話になります",
    "お疲れ様です", "お忙しいところ失礼いたします", "お忙しいところ失礼します", "夜分に失礼します",
    "夜分に失礼いたします", "恐れ入りますが", "こんにちは", "여보세요", "안녕하세요", "hello", "hi", "hey",
    "hiya", "good morning", "good afternoon", "good evening", "hola", "diga", "bueno", "aló", "alo",
    "allo", "allô", "buenos días", "buenos dias", "buenas", "bonjour", "hallo", "guten tag", "guten morgen",
    "grüß gott", "grüss gott", "gruss gott", "grüezi", "moin", "alô", "oi", "olá", "ola", "bom dia",
    "tudo bem", "ฮัลโหล", "a lô", "xin chào", "halo", "pronto", "salve", "ciao", "алло", "здравствуйте",
    "привет", "مرحباً", "مرحبا", "أهلاً", "أهلا", "السلام عليكم", "हेलो",
    "merhaba", "efendim", "buyurun",
    "buongiorno", "buonasera", "buon pomeriggio", "mi dica", "dica",
];

/// Short replies to someone still talking (aizuchi): not a turn of their own,
/// not new content, not a goodbye.
pub(super) const BACKCHANNELS: &[(&str, &[&str])] = &[
    ("zh", &[
        "對對對", "对对对", "對對", "对对", "對", "对", "嗯嗯", "嗯", "嗯哼", "恩", "好喔", "好哦", "好", "好的",
        "是", "是的", "了解", "收到", "喔", "哦", "行", "好嘞", "沒錯", "没错", "係", "系", "係呀", "ok lah",
        "ok la", "okay lah",
    ]),
    ("ja", &["はい", "はいはい", "ええ", "なるほど", "そうですね", "うん", "うんうん", "そうそう", "はーい"]),
    ("ko", &["네", "네네", "예", "어", "응", "맞아요", "그렇죠", "네에", "그래요", "네알겠습니다", "알겠습니다"]),
    ("en", &[
        "uh huh", "mhm", "mm", "hmm", "right", "gotcha", "yeah", "yep", "yes", "okay", "ok", "sure", "i see",
        "got it",
    ]),
    ("es", &["vale", "claro", "dale", "sí", "si", "ajá", "aja", "ya"]),
    ("fr", &["d'accord", "tout à fait", "tout a fait", "oui", "ouais", "entendu", "bien sûr"]),
    ("de", &["genau", "alles klar", "ja", "jawohl", "stimmt"]),
    ("pt", &["entendi", "tá bom", "ta bom", "tá", "pois", "pois é", "sim", "uhum", "certo", "beleza"]),
    ("it", &[
        "va bene", "d'accordo", "ho capito", "capito", "certo", "perfetto", "ok grazie", "sì", "si", "esatto", "giusto", "benissimo",
        "ottimo", "chiaro", "sì sì", "si si", "certo certo",
    ]),
    ("th", &["ค่ะ", "ครับ", "อืม", "ใช่", "โอเคค่ะ", "โอเคครับ", "ได้ค่ะ", "ได้ครับ"]),
    ("vi", &[
        "vâng", "dạ", "ừ", "ờ", "dạ vâng", "ừ nhé", "u nhe", "vâng ạ", "vang a", "ok nhé", "oke nhé",
        // "Got it", "alright": 「Vâng em hiểu rồi, chào anh ạ」.
        "hiểu rồi", "được rồi",
    ]),
    ("id", &["iya", "oke"]),
    ("ru", &["да", "ага", "понятно", "хорошо", "ладно"]),
    ("ar", &["نعم", "أيوه", "أيوة", "تمام", "طيب"]),
    ("hi", &["हाँ", "हां", "जी", "अच्छा"]),
    ("tr", &["evet", "tamam", "tabii", "peki", "anladım", "aynen", "hı hı"]),
];

/// Thanks the shared list ([`crate::locale::strip_trailing_thanks`]) does not have.
pub(super) const EXTRA_THANKS: &[&str] = &[
    "ขอบคุณมาก", "ขอบคุณ", "ขอบพระคุณมาก", "ขอบพระคุณ", "ขอบใจมาก", "ขอบใจ",
    "唔該晒", "唔该晒", "唔該曬", "唔該哂", "唔该哂", "唔該", "唔该", "多謝晒", "多谢晒", "多謝曬",
    "多謝哂", "多谢哂", "多謝", "多谢",
    "cảm ơn anh nhiều", "cảm ơn chị nhiều", "cảm ơn anh", "cảm ơn chị", "cảm ơn em", "cảm ơn bạn",
    "cảm ơn nhiều", "cảm ơn", "cám ơn anh", "cám ơn chị", "cám ơn nhiều", "cám ơn",
    "cam on anh", "cam on chi", "cam on",
    "terima kasih banyak", "terima kasih", "makasih banyak", "makasih",
    "grazie mille", "molte grazie", "grazie tante", "mille grazie", "grazie infinite", "la ringrazio", "ti ringrazio", "vi ringrazio", "grazie",
    "большое спасибо", "спасибо большое", "спасибо вам", "благодарю", "спасибо",
    "شكراً جزيلاً", "شكرا جزيلا", "شكراً لك", "شكرا لك", "شكراً", "شكرا", "يعطيك العافية",
    "बहुत बहुत धन्यवाद", "बहुत धन्यवाद", "बहुत शुक्रिया", "धन्यवाद", "शुक्रिया",
    "çok teşekkür ederim", "teşekkür ederim", "teşekkürler", "sağ olun", "sağ ol", "sağolun", "sağol",
    "bardzo dziękuję", "dziękuję bardzo", "dziękuję", "dziekuje", "dzięki wielkie", "dzięki", "dzieki",
    "hartelijk bedankt", "bedankt", "dank je wel", "dank u wel", "dank je", "dank u",
    // Not the Danish "tak" alone: Polish "tak" is "yes".
    "tack så mycket", "tusen tack", "stort tack", "tack ska du ha", "tack",
    "tusen takk", "mange takk", "takk skal du ha", "takk",
    "tusind tak", "mange tak", "tak skal du have", "tak for det",
    "kiitos paljon", "paljon kiitoksia", "kiitoksia", "kiitos", "kiitti",
    "děkuji moc", "děkuju moc", "moc děkuji", "moc děkuju", "děkuji", "děkuju", "díky moc", "díky",
    "ďakujem veľmi pekne", "ďakujem pekne", "ďakujem", "vďaka",
    "köszönöm szépen", "nagyon köszönöm", "köszönöm", "köszönjük", "köszi", "kösz",
    "mulțumesc frumos", "mulțumesc mult", "mulțumesc", "multumesc", "mulțumim", "mersi",
    "много благодаря", "благодаря ви", "благодаря", "мерси",
    "ευχαριστώ πολύ", "ευχαριστούμε", "ευχαριστώ", "ευχαριστω",
    "hvala lijepa", "hvala lepo", "hvala puno", "puno hvala", "hvala vam", "hvala",
    "дуже дякую", "щиро дякую", "дякую вам", "дякуємо", "дякую",
    // Icelandic "takk" alone is the Norwegian one above (also "please": "já takk").
    "kærar þakkir", "takk kærlega", "takk fyrir", "þakka þér kærlega", "þakka þér fyrir",
    "najlepša hvala", "hvala lepa",
    "многу благодарам", "ви благодарам", "благодарам", "фала многу", "многу фала", "фала",
    "хвала лепо", "хвала вам", "хвала",
    "faleminderit shumë", "ju faleminderit", "faleminderit", "rrofshi", "rrofsh",
    // Fifth batch.
    "תודה רבה", "תודה", "maraming salamat po", "maraming salamat", "salamat po", "salamat", "অনেক ধন্যবাদ", "ধন্যবাদ",
    "بہت بہت شکریہ", "بہت شکریہ", "شکریہ", "බොහොම ස්තූතියි", "ස්තූතියි", "ස්තුතියි", "ကျေးဇူးအများကြီးတင်ပါတယ်",
    "ကျေးဇူးတင်ပါတယ်", "ကျေးဇူးပါ", "ကျေးဇူးပဲ", "ຂອບໃຈຫຼາຍໆເດີ້", "ຂອບໃຈຫຼາຍໆ", "ຂອບໃຈຫຼາຍ", "ຂອບໃຈເດີ້", "ຂອບໃຈ",
    "их баярлалаа", "баярлалаа", "خیلی ممنونم", "خیلی ممنون", "ممنونم", "ممنون", "متشکرم", "مرسی", "سپاسگزارم",
    "دستت درد نکنه", "ډېره مننه", "ډیره مننه", "مننه", "çox təşəkkür edirəm", "təşəkkür edirəm", "təşəkkürlər",
    "çox sağ olun", "çox sağ ol", "շատ շնորհակալ եմ", "շնորհակալություն", "շնորհակալ եմ", "մերսի", "დიდი მადლობა",
    "მადლობა", "გმადლობთ", "asante sana", "asanteni", "asante", "በጣም አመሰግናለሁ", "አመሰግናለሁ", "እናመሰግናለን", "baie dankie",
    "dankie", "suur aitäh", "aitäh", "tänan väga", "tänan", "aitüma", "liels paldies", "paldies", "labai ačiū", "ačiū",
    "dėkoju", "dėkui", "вялікі дзякуй", "дзякуй вам", "дзякуй", "ரொம்ப நன்றிங்க", "ரொம்ப நன்றி", "மிக்க நன்றி",
    "நன்றிங்க", "நன்றி",
];

/// Thanks for something, at the very end ("Thanks for your help", "thank you
/// for calling", "gracias por su ayuda"): thanks as well, with up to
/// [THANKS_FOR_MAX_WORDS] words after it.
pub(super) const THANKS_FOR: &[&str] = &[
    "thank you so much for", "thank you very much for", "thanks so much for", "thanks again for", "thank you for",
    "thanks for", "many thanks for", "muchas gracias por", "gracias por", "merci beaucoup pour", "merci pour",
    "vielen dank für", "danke für", "obrigado pela", "obrigada pela", "obrigado pelo", "obrigada pelo",
    "obrigado por", "obrigada por", "grazie mille per", "grazie per",
    "tack så mycket för", "tack för", "tusen takk for", "takk for", "tusind tak for", "mange tak for", "tak for", "děkuji za", "děkuju za",
    "díky za", "ďakujem za", "vďaka za", "köszönöm a", "köszönöm az", "mulțumesc mult pentru", "mulțumesc pentru",
    "hvala na", "hvala za", "takk fyrir", "faleminderit për",
    "asante sana kwa", "asante kwa", "terima kasih atas", "terima kasih kerana", "maraming salamat sa", "salamat po sa",
    "salamat sa", "baie dankie vir", "dankie vir", "liels paldies par", "paldies par", "labai ačiū už", "ačiū už", "dėkoju už",
];

/// Whom thanks or a goodbye is said to, after it (「唔該晒王生」「謝謝王先生」
/// 「再見陳小姐」): a title, with up to two letters of a name before it.
pub(super) const ADDRESS_TITLES: &[&str] = &[
    "先生", "小姐", "太太", "女士", "師傅", "师傅", "老闆", "老板", "經理", "经理", "醫師", "医师", "醫生", "医生", "老師",
    "老师", "姐", "哥",
];

/// Particles after the last word: 「先這樣囉」, 「นะคะ」.
pub(super) const ZH_PARTICLES: &str = "喔哦囉啰啦呢吧耶齁欸啊喇嘞呀噢";

/// 「ครับผม」 is the polite 「ครับ」 a man often ends on: 「ขอบคุณมากครับผม」.
pub(super) const TH_PARTICLES: &[&str] = &["ครับผม", "ค่ะ", "คะ", "ครับ", "คับ", "นะ", "จ้ะ", "จ้า", "จ๊ะ", "ฮะ"];

/// Japanese sentence-end particles after a closing: 「ご連絡いたしますね」.
pub(super) const JA_PARTICLES: &[&str] = &["よね", "ねー", "ね", "よ"];

/// Words that may follow a goodbye: whom it is said to, a particle.
pub(super) const TAIL_WORDS: &[&str] = &[
    "mate", "then", "now", "too", "again", "dear", "sir", "madam", "ma'am", "anh", "chị", "chi", "em", "ạ",
    "pak", "bu", "bapak", "ibu", "kak", "señor", "señora", "senhor", "senhora", "monsieur", "madame",
    "signore", "signora", "lei", "mucho", "ya", "you", "जी", "nhé", "nhe",
    "efendim", "hanım", "bey",
    // Fifth batch: Filipino "po" and "ha", Malay "encik", Urdu "جی", Swahili "bwana", Latvian "jums".
    "po", "ha", "encik", "cik", "puan", "tuan", "جی", "bwana", "jums",
];

/// A "don't" right before a translated closing word: "อย่าเพิ่งลาก่อน" (don't say
/// goodbye yet), "đừng tạm biệt".
pub(super) const EXTRA_NEGATIONS: &[&str] = &[
    "อย่าเพิ่ง", "อย่า", "ไม่ต้อง", "ยังไม่", "đừng", "không", "don't", "do not", "non", "nie", "не", "لا", "jangan", "niet",
    "मत", "नहीं",
];

/// What may stand right before a translated word written without spaces
/// ("ขอบคุณค่ะลาก่อน"): anything else makes it part of another word
/// ("ขอเวลาก่อน", give me a moment, holds "ลาก่อน").
pub(super) const UNSPACED_LEADS: &[&str] = &["ครับ", "คับ", "ค่ะ", "คะ", "นะ", "จ้า", "ขอ", "ขอตัว", "งั้น", "แล้ว", "โอเค"];

/// Chinese goodbyes that are also other words: 「拜拜」 is worshipping at a
/// temple, 「掰」 is 「瞎掰」 (talking nonsense) and 「掰開」 (to break apart).
pub(super) const ZH_BYE_WORDS: &[&str] = &["掰掰", "拜拜", "掰"];

/// What may stand right before a Chinese 「拜拜／掰」 for it to be a goodbye
/// (after punctuation or at the start, anything may): an answer, thanks, a
/// wrap-up word, or another goodbye. 「去拜拜」「在拜拜」「瞎掰」 are none of them.
/// Not a bare 「先」 or 「就」: 「我們要先拜拜」「祖先拜拜」「初一就拜拜」 are worship.
pub(super) const ZH_BYE_CUES: &[&str] = &[
    "好", "好的", "好啦", "好喔", "好哦", "好了", "那", "那就", "那先", "嗯", "喔", "哦", "啊", "欸", "ok", "okay",
    "謝謝", "謝謝你", "謝謝您", "感謝", "謝啦", "我先", "那我先", "就先", "那我就", "我就先", "說", "講", "了", "囉", "啦", "吧", "齁",
    "掰", "掰掰", "拜拜", "bye", "再見", "晚安", "沒問題", "不會", "收到", "了解", "知道了", "沒事", "辛苦了",
    "麻煩你", "麻煩您", "再聯絡", "再聯繫", "先這樣", "就這樣",
    "谢谢", "谢谢你", "谢谢您", "感谢", "谢啦", "说", "讲", "啰", "再见", "没问题", "不会", "没事",
    "麻烦你", "麻烦您", "再联络", "再联系", "先这样", "就这样",
    // How a call ends without punctuation: 「下次見拜拜」「沒關係拜拜」「你路上小心拜拜」
    // 「我明天再打來拜拜」「沒事你忙你的拜拜」.
    "見", "沒關係", "消息", "休息", "小心", "看看", "打來", "聊", "電話", "你忙", "您忙", "先忙", "去忙", "忙你的",
    "早安", "午安", "快樂", "愉快", "保重", "加油", "慢走", "安全", "知道", "不好意思", "抱歉",
    "對不起", "客氣", "謝",
    "见", "没关系", "打来", "电话", "快乐", "对不起", "客气", "谢",
    // Cantonese thanks: 「唔該晒，拜拜」.
    "唔該晒", "唔该晒", "唔該", "唔该",
];

/// "You" right before the goodbye is a cue as well (「好我再打給你掰」) — unless
/// one of [`ZH_NOT_BEFORE_YOU`] stands before it: 「我會幫你拜拜」「明天我陪你拜拜」
/// are worship done for or with them.
pub(super) const ZH_YOU: &str = "你妳您";

pub(super) const ZH_NOT_BEFORE_YOU: &str = "幫帮替陪帶带跟叫要等讓让和為为代";

/// Pre-closings people hang up on without another bye (their end of
/// [PRE_CLOSINGS] entries): after them no bye of the caller's is waited for.
pub(super) const FINAL_WRAPUPS: &[(&str, &[&str])] = &[
    ("zh-TW", &["先這樣", "先這樣子", "那就這樣", "好就這樣"]),
    ("zh-CN", &["先这样", "那就这样", "好就这样"]),
    ("ja", &[
        "ではお願いします", "ではお願いいたします", "じゃあお願いします", "ではよろしくお願いします",
        "ではよろしくお願いいたします", "じゃあよろしくお願いします",
    ]),
];

/// Core-language lines that do not end a call: a new closing word may not make
/// any of them end one.
pub(super) const CORE_NOT_ENDS: &[&str] = &[
    "Sure, ok",
    "Yes, I am at home",
    "Hello, I am calling from the bank",
    "好，我知道了",
    "喂，你好，我是快遞",
    "はい、わかりました",
    "네, 알겠습니다",
    "Sí, claro",
    "Oui, d'accord",
    "Ja, genau",
    "Sim, claro",
];

/// Indonesian "see you" with a day after it ("Sampai ketemu Rabu pagi, Pak",
/// "sampai jumpa hari Senin ya, Bu"): the day, time and address words come off
/// so the goodbye before them is read. Only after "sampai jumpa／ketemu":
/// "tunggu sampai besok pagi" (wait until tomorrow morning) keeps its words.
pub(super) const ID_TIME_WORDS: &[&str] = &[
    "hari", "senin", "selasa", "rabu", "kamis", "jumat", "sabtu", "minggu", "besok", "lusa", "pagi", "siang", "sore",
    "malam", "depan", "nanti", "lagi", "ya", "pak", "bu", "bapak", "ibu", "mas", "mbak", "kak",
];

/// "Understood" in Japanese ([`SETTLED`] has 「承知」 as a stem): right before
/// 「では／じゃ」 it settles the matter, 「わかりました、では失礼いたします」.
pub(super) const JA_UNDERSTOOD: &[&str] = &[
    "かしこまりました", "承知しました", "承知いたしました", "承知致しました", "承知です", "承知", "わかりました",
    "分かりました",
];

/// Thai "see you" ("แล้วพบกัน", "ไว้เจอกัน") with a time right after it
/// ("…วันพฤหัสบดีหน้านะคะ", see you next Thursday): the call is closing, so a
/// สวัสดี after it is a goodbye. Not a question ("…ได้ไหมคะ", can we meet…?),
/// and the bare "พบกัน"/"เจอกัน" only at the start of the last run of letters
/// ("เราเจอกันวันจันทร์ที่แล้ว…", we met last Monday, is no goodbye).
pub(super) const TH_SEE_YOU: &[&str] = &[
    "แล้วพบกัน", "ไว้พบกัน", "ค่อยพบกัน", "งั้นพบกัน", "แล้วเจอกัน", "ไว้เจอกัน", "ค่อยเจอกัน", "งั้นเจอกัน", "เจอกัน", "พบกัน",
];

pub(super) const TH_SEE_YOU_TIMES: &[&str] = &[
    "พรุ่งนี้", "มะรืน", "วัน", "อาทิตย์หน้า", "สัปดาห์หน้า", "เดือนหน้า", "ปีหน้า", "คืนนี้", "เย็นนี้", "บ่ายนี้", "เช้านี้",
    "ตอนเช้า", "ตอนบ่าย", "ตอนเย็น", "ครั้งหน้า", "คราวหน้า", "เสาร์", "อาทิตย์",
];

pub(super) const TH_QUESTION_WORDS: &[&str] = &["ไหม", "มั้ย", "หรือเปล่า", "หรือยัง", "หรือไม่", "เมื่อไหร่", "กี่โมง", "ไหน", "อะไร", "ยังไง"];

pub(super) const CUE_SHORTLY_QUESTIONS: &[(&str, &[&str])] = &[
    ("th", TH_QUESTION_WORDS),
    ("vi", VI_QUESTION_WORDS),
    ("id", &["apa", "apakah", "kapan", "bagaimana", "gimana", "berapa", "mana", "siapa"]),
];

/// Words that settle a matter before closing thanks: agreement, "got it", an
/// apology for a wrong number. Space-separated scripts are matched as whole words;
/// the others are compared without spaces.
pub(super) const SETTLED: &[&str] = &[
    "好的", "好喔", "好哦", "好啊", "好啦", "好呀", "好嘞", "沒問題", "没问题", "冇問題", "冇问题", "無問題", "无问题", "沒錯",
    "没错", "就是這樣", "就是这样", "了解", "明白", "知道了", "收到", "那就", "那我就", "打錯", "打错", "不好意思", "抱歉",
    "かしこまりました", "承知", "わかりました", "分かりました", "失礼しました", "すみません", "申し訳",
    "알겠습니다", "알겠어요", "잘못걸", "죄송", "okay", "ok", "alright", "all right", "sure", "perfect", "great",
    "got it", "understood", "sorry", "wrong number", "will do", "no problem", "sounds good", "vale", "perfecto",
    "de acuerdo", "entendido", "perdón", "perdone", "disculpe", "número equivocado", "d'accord", "parfait",
    "entendu", "très bien", "désolé", "désolée", "pardon", "alles klar", "in ordnung", "verstanden", "perfekt",
    "entschuldigung", "falsch verbunden", "certo", "perfeito", "combinado", "entendi", "tá bom", "ta bom",
    "desculpa", "desculpe", "beleza",
    "va bene", "perfetto", "d'accordo", "ho capito", "capito", "nessun problema", "mi scusi", "scusi", "numero sbagliato",
    "benissimo", "ottimo", "chiaro", "esatto", "scusate", "scusa", "mi dispiace", "ho sbagliato numero",
    "dạ vâng", "vâng", "được rồi", "hiểu rồi", "không sao", "xin lỗi", "nhầm số", "gọi nhầm",
    "baik", "siap", "mengerti", "paham", "tidak masalah", "maaf", "salah sambung", "salah nomor",
    "โอเค", "ตกลง", "ได้เลย", "รับทราบ", "เข้าใจแล้ว", "ไม่มีปัญหา", "ขอโทษ", "โทรผิด",
    "хорошо", "ладно", "понял", "поняла", "понятно", "договорились", "без проблем", "извините", "не туда попал", "ошибся номером",
    "حسناً", "حسنا", "تمام", "طيب", "فهمت", "لا مشكلة", "آسف", "الرقم غلط", "رقم غلط",
    "ठीक है", "अच्छा", "समझ गया", "समझ गई", "कोई बात नहीं", "माफ़ कीजिए", "माफ कीजिए", "गलत नंबर",
    "tamam", "peki", "anladım", "sorun değil", "özür dilerim", "yanlış numara", "yanlış aradım",
    "sige", "sige po", "okay po", "noted po", "naintindihan ko po", "naintindihan ko",
];

/// Settling words that close a call with nothing more said: a wrong number.
pub(super) const SETTLED_ALONE: &[&str] = &[
    "打錯", "打错", "wrong number", "잘못걸", "número equivocado", "falsch verbunden", "失礼しました",
    "numero sbagliato", "ho sbagliato numero", "nhầm số", "gọi nhầm", "salah sambung", "salah nomor", "โทรผิด",
    "не туда попал", "ошибся номером", "الرقم غلط", "رقم غلط", "गलत नंबर",
    "yanlış numara", "yanlış aradım",
];

/// Words that ask something even without a question mark (「那明天幾點到」,
/// "what time tomorrow", 「何時ですか」): such words before thanks are no wrap-up.
pub(super) const ASKS_RUNS: &[&str] = &[
    "幾點", "几点", "什麼", "什么", "哪裡", "哪里", "哪天", "多少", "怎麼", "怎么", "為什麼", "为什么", "是不是",
    "有沒有", "有没有", "可不可以", "能不能", "要不要", "何時", "いつ", "どこ", "何で", "なぜ", "ですか", "ますか",
    "언제", "어디", "몇", "뭐", "왜", "กี่โมง", "เมื่อไหร่", "ที่ไหน", "เท่าไหร่",
];

pub(super) const ASKS_WORDS: &[&str] = &[
    "what", "when", "where", "which", "how", "who", "why", "can you", "could you", "is there", "are you", "do you",
    "will you", "qué", "cuándo", "dónde", "cómo", "quand", "où", "comment", "quel", "quelle", "wann", "wo", "wie",
    "was", "welche", "quando", "onde", "como", "qual", "dove", "che ora", "a che ora", "che ore", "quale", "quanto", "quanti", "perché",
    "perche", "cosa", "bao giờ", "mấy giờ", "ở đâu",
    "jam berapa", "kapan", "di mana", "когда", "где", "сколько", "почему", "متى", "أين", "كم", "कब", "कहाँ", "कितना",
    "ne zaman", "nerede", "kaç", "nasıl", "neden",
];

/// Swedish, Norwegian, Danish and Finnish thanks also say "please" at the end of a
/// request ("Kan jag få ditt nummer, tack"; "Ja, takk" is "yes, please"): a wrap-up
/// only after nothing but settling words ([`nordic_settled_only`]).
pub(super) const NORDIC_THANKS: &[&str] = &[
    "tack så mycket", "tusen tack", "stort tack", "tack ska du ha", "tack", "tusen takk", "mange takk", "takk skal du ha",
    "takk", "tusind tak", "mange tak", "tak skal du have", "tak for det", "kiitos paljon", "paljon kiitoksia", "kiitoksia",
    "kiitos", "kiitti",
];

pub(super) const NORDIC_THANKS_FOR: &[&str] = &["tack så mycket för", "tack för", "tusen takk for", "takk for", "mange tak for", "tak for"];

/// Words that settle a matter before Nordic thanks. Not "ja" / "joo" / "kyllä" alone
/// ("yes, please"), "bra" / "fint" / "godt" / "hyvää" ("fine, thanks" answers "how are
/// you") or "nej" / "nei" / "ei" alone ("no, thanks").
pub(super) const NORDIC_SETTLED: &[&str] = &[
    "okej", "ok", "okay", "okei", "perfekt", "utmärkt", "uppfattat", "jag förstår", "då vet jag det", "då vet jag", "det var allt",
    "det var bara det", "då gör vi så", "det låter bra", "låter bra", "greit", "den er grei", "flott", "supert", "skjønner",
    "jeg skjønner", "da vet jeg det", "da vet jeg", "det var alt", "da gjør vi det sånn", "høres bra ut", "notert", "forstått", "super",
    "forstået", "i orden", "det er i orden", "så ved jeg det", "det var det", "det gør vi", "det lyder godt", "lyder godt",
    "selvä", "selvä homma", "selvä juttu", "hyvä on", "ymmärrän", "nyt tiedän", "sitten tiedän", "se oli siinä",
    "siinä kaikki", "ei muuta", "kuulostaa hyvältä",
];

/// Short words that may stand next to them: "Nej, det var allt, tack", "Okej, bra, tack".
pub(super) const NORDIC_FILLERS: &[&str] = &[
    "ja", "jaha", "jo", "joo", "kyllä", "nej", "nei", "ei", "nå", "no", "niin", "då", "da", "så", "bra", "fint", "godt", "hyvä",
];

pub(super) const JA_OPENING_APOLOGY_OPENERS: &[&str] = &[
    "お忙しいところ", "お忙しい中", "夜分に", "夜分遅く", "夜遅く", "朝早く", "朝から", "突然",
    "恐れ入りますが", "おそれいりますが", "初めてお電話", "初めてご連絡", "お取り込み中",
    "お電話口で", "何度も失礼", "度々失礼", "たびたび失礼",
];

pub(super) const JA_PARTING_MOMENT: &[&str] = &["ちょっと", "少々", "一旦", "いったん"];

pub(super) const JA_CLOSING_REQUEST_ASK: &[&str] = &["よろしくお願いいたします", "よろしくお願い致します", "よろしくお願いします"];

pub(super) const JA_CLOSING_REQUEST_WRAP: &[&str] = &["それでは", "それじゃ", "では", "じゃあ"];

pub(super) const JA_CLOSING_REQUEST_WAIT: &[&str] = &["お待ちしております", "お待ちしています"];

pub(super) const JA_ASKS_REQUESTS: &[&str] = &["ください", "くださいませ", "いただけ", "もらえ", "お願いできますか"];

pub(super) const JA_WRAP_CUE_UNCONDITIONAL: &[&str] = &[
    "それでは", "それじゃあ", "それじゃ", "じゃあ", "ではでは", "以上です", "以上となります",
    "以上になります", "そろそろ", "よろしくお願いいたします", "よろしくお願いします",
    "よろしくおねがいいたします", "またあとで", "また後で", "また明日", "お先に",
];

pub(super) const HAS_MATTER_FILLER: &[&str] = &["oh", "ah", "um", "uh", "so", "and", "then", "well", "yes", "yeah", "thanks", "thank", "you"];

/// `closing/ID_SEE_YOU` moved first (its own test is in `core_pack`); kept here so the whole file is checked.
const ID_SEE_YOU: &[&str] = &["sampai jumpa", "sampai ketemu"];

#[test]
fn the_pack_reads_as_the_old_constants() {
    use crate::core_pack::{export, words::closing as pack};
    use std::collections::BTreeMap;

    let mut expected = BTreeMap::new();
    macro_rules! same {
        ($($name:ident),+ $(,)?) => {$(
            let (new, old) = (*pack::$name, $name);
            assert_eq!(new.len(), old.len(), "{}: length", stringify!($name));
            assert_eq!(new, old, "{}: items, order, repeats", stringify!($name));
            expected.insert(stringify!($name).to_string(), export::entry(&old));
        )+};
    }
    same!(ID_SEE_YOU, VI_QUESTION_WORDS, PRE_CLOSINGS, FAREWELLS, GREETING_BYES, OPENING_GREETINGS, BACKCHANNELS, EXTRA_THANKS, THANKS_FOR, ADDRESS_TITLES, ZH_PARTICLES, TH_PARTICLES, JA_PARTICLES, TAIL_WORDS, EXTRA_NEGATIONS, UNSPACED_LEADS, ZH_BYE_WORDS, ZH_BYE_CUES, ZH_YOU, ZH_NOT_BEFORE_YOU, FINAL_WRAPUPS, CORE_NOT_ENDS, ID_TIME_WORDS, JA_UNDERSTOOD, TH_SEE_YOU, TH_SEE_YOU_TIMES, TH_QUESTION_WORDS, CUE_SHORTLY_QUESTIONS, SETTLED, SETTLED_ALONE, ASKS_RUNS, ASKS_WORDS, NORDIC_THANKS, NORDIC_THANKS_FOR, NORDIC_SETTLED, NORDIC_FILLERS, JA_OPENING_APOLOGY_OPENERS, JA_PARTING_MOMENT, JA_CLOSING_REQUEST_ASK, JA_CLOSING_REQUEST_WRAP, JA_CLOSING_REQUEST_WAIT, JA_ASKS_REQUESTS, JA_WRAP_CUE_UNCONDITIONAL, HAS_MATTER_FILLER);
    let file = std::fs::read_to_string(export::words_dir().join("closing.json")).unwrap();
    let lists: BTreeMap<String, serde_json::Value> = serde_json::from_str(&file).unwrap();
    assert_eq!(lists, expected, "the file holds the old constants, no more, no less");
    assert_eq!(export::render(&expected), file, "the file is the exporter's output");
}