// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

fn on(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}

/// The AI's words and the caller's in turn, the AI's first.
fn talk(lines: &[&str]) -> Vec<Line> {
    lines.iter().enumerate().map(|(i, text)| Line { caller: i % 2 == 1, text: text.to_string() }).collect()
}

fn lang(code: &str) -> Option<Lang> {
    Lang::parse_any(code)
}

/// What was asked and answered on simulated calls with a real model, as it was written
/// down: each was a clear yes, and none counted.
#[test]
fn the_yeses_that_did_not_count_do() {
    let mut wrong = Vec::new();
    for (name, at, from, others, lines) in [
        ("gulf", on(2026, 12, 31, 14, 0), None, vec![], vec![
            "سام ما يقدر يكلمك الحين، وش تحب أوصل له؟", "وعليكم السلام، هلا والله. أبي أحجز موعد لقص الشعر واستشارة سريعة عن الصبغة. بعد بكرة الساعة 2:00 الظهر.",
            "يا هلا بك. يعني قصدك يوم الخميس 31 ديسمبر الساعة ثنتين الظهر، صح؟", "نعم، ممتاز. يوم الخميس الساعة ثنتين الظهر. شكرا لك، يعطيك العافية.",
        ]),
        ("in", on(2027, 1, 4, 14, 0), Some(on(2027, 1, 5, 11, 0)), vec![], vec![
            "Hello, I'm Sam's AI assistant, please let me know what I can pass on.", "Namaste ji. Mera ek booking hai Tuesday, January 5 ko. Subah 11:00 baje. Use thoda badalna tha. Kya woh Monday, January 4 ko dopahar 2:00 baje ho sakta hai please?",
            "To check if we can move that, I'll first look at the timings. So, moving it to Monday, January 4 ko dopahar 2 baje ke liye confirm karein?",
            "Ji bilkul. Monday, January 4 ko dopahar 2:00 baje ka time pakka kar dijiye. Aur meri purani wali booking cancel samajhiyega. Thank you so much.",
        ]),
        ("np, the first time", on(2026, 12, 30, 10, 30), Some(on(2027, 1, 1, 11, 0)), vec![], vec![
            "हजुरको के सन्देश छ, म टिपोट गरिदिन्छु।", "ए, नमस्ते। मेरो शुक्रबार बिहान एउटा बुकिङ थियो नि, त्यसलाई सारेर भोलि बिहान १०:३० बजे गराउन मिल्छ कि भनेर फोन गरेको।", "तपाईंको शुक्रबारको बुकिङ भोलि बुधबार बिहान १०:३० बजे सार्ने, हैन त?",
            "हजुर, एकदम सही। त्यही भोलि बिहान १०:३० बजे मिलाइदिनु पर्यो। अनि त्यो शुक्रबारको पुरानो बुकिङ चाहिँ क्यान्सल गरिदिनु होला नि। धेरै धेरै धन्यवाद है हजुरलाई।",
        ]),
        ("np", on(2026, 12, 30, 10, 30), Some(on(2027, 1, 1, 11, 0)), vec![], vec![
            "हुन्छ, मैले यो सरेको जानकारी सामलाई भनिदिनेछु। तर यो समय अझै कन्फर्म नभइसकेकाले, शुक्रबार बिहान ११ बजेको बुकिङलाई भोलि बुधबार बिहान १०:३० बजे सार्ने पक्का गर्ने हो?",
            "हजुर, एकदम पक्का गर्ने हो। शुक्रबारको ११ बजेको हटाइदिनुस्। अनि भोलि बिहान १०:३० बजेको कन्फर्म गरिदिनुस्। ल, धन्यवाद।",
        ]),
        ("mn", on(2027, 1, 5, 16, 0), None, vec![on(2027, 1, 4, 15, 0), on(2027, 1, 4, 17, 0)], vec!["Тэгвэл нэгдүгээр сарын тавны Мягмар гарагийн 16 цагт гэж тохирох нь ээ, зөв үү?", "Тийм ээ, яг зөв. Тэгвэл нэгдүгээр сарын тавны 16 цагт уулзацгаая. Баярлалаа."]),
        // They went on to something else, so it was asked once more.
        ("af", on(2026, 12, 30, 14, 0), None, vec![], vec![
            "ستړی مه شې، بلې، سبا چهارشنبه د ماسپښین په دوه بجو وخت خالي دی. ایا دا سمه ده چې سبا ماسپښین په دوه بجو وخت درته ثبت کړم؟", "هو، مهرباني وکړه. هم هغه وخت راته ثبت کړه. یو پوښتنه لرم. تر استیا انساني کې مصنوعي ذهن",
            "ستړی مه شې، بلې، سبا چهارشنبه د ماسپښین په دوه بجو وخت خالي دی. ایا دا سمه ده چې سبا ماسپښین په دوه بجو وخت درته ثبت کړم؟", "هو، مهرباني وکړه. هم هغه وخت راته ثبت کړه. یو پوښتنه لرم. تر استیا انساني کې مصنوعي ذهن",
        ]),
        ("il", on(2027, 1, 3, 17, 0), None, vec![on(2027, 1, 3, 14, 0), on(2027, 1, 4, 15, 30)], vec![
            "נראה שיש כבר משהו באותו הזמן, אז השעה הזו לא פנויה. מה דעתך על יום ראשון בחמש אחר הצהריים, או אולי שני בשלוש וחצי?", "יום ראשון בחמש זה מעולה, אז נסגור על השעה הזו. תודה רבה, יום טוב.",
        ]),
    ] {
        let theirs: Vec<NaiveDateTime> = from.into_iter().collect();
        for lang in [None, Some(Lang::En)] {
            if !time_agreed(&talk(&lines), at, from, &others, &theirs, lang) {
                wrong.push(format!("{name} {lang:?}"));
            }
            // An hour or a day further on nothing was agreed.
            for later in [chrono::Duration::hours(1), chrono::Duration::days(1)] {
                if time_agreed(&talk(&lines), at + later, from, &others, &theirs, lang) {
                    wrong.push(format!("{name}: {later} later"));
                }
            }
        }
    }
    for (name, at, lines) in [
        ("pk", on(2027, 1, 7, 11, 0), vec![
            "آپ جو بھی کہنا چاہیں، مجھے بتا دیں۔", "وعلیکم السلام، یار میں نے نا جمعرات 7 جنوری کو 11 بجے کا ٹائم لیا ہوا تھا۔ کچھ مجبوری بن گئی ہے تو وہ کینسل کروانا ہے۔ ذرا کنفرم کر دیں کہ کینسل ہو گیا ہے۔",
            "میں آپ کی بات سمجھ گیا ہوں۔ کیا میں جمعرات 7 جنوری کو صبح 11 بجے کا وقت کینسل کر دوں؟", "ہاں جی پلیز وہی کینسل کر دیں۔ بس ذرا کنفرم کر دیجیے گا کہ ہو گیا ہے تاکہ تسلی ہو جائے۔ شکریہ۔",
        ]),
        ("pk, the second time", on(2027, 1, 7, 11, 0), vec!["جی؟", "وہ کینسل کروانا ہے۔", "میں نے چیک کر لیا ہے، جمعرات 7 جنوری کو صبح 11 بجے کا وقت کینسل کرنے کے لیے، کیا میں اسے پکا کر دوں؟", "جی جی بالکل پکا کر دیں۔ بہت شکریہ۔ اللہ حافظ۔"]),
        ("bd", on(2027, 1, 3, 11, 0), vec![
            "আপনার কোনো মেসেজ থাকলে আমাকে বলতে পারেন।", "আসসালামু আলাইকুম ভাই। হি অ্যাকচুয়ালি হ্যাজ আ বুকিং উইথ ইউ ফর সান্ডে জানুয়ারি থ্রি অ্যাট 11:00 এএম। বাট সামথিং কেম আপ। উই নিড টু ক্যানসেল ইট। সো কুড ইউ প্লিজ কনফার্ম ইটস ক্যানসেলড?",
            "আমি কি রবিবারের বুকিংটার কথা বলছেন, সেটা আরেকবার নিশ্চিত করার জন্য চেক করে নিতে পারি? রবিবার, জানুয়ারির ৩ তারিখ সকাল ১১টার বুকিংটা কি বাতিল করতে হবে?",
            "ইয়েস, এক্সাক্টলি। সান্ডে জানুয়ারি থার্ড অ্যাট 11:00 এএম। প্লিজ ক্যানসেল ইট অ্যান্ড লেট মি নো। ধন্যবাদ।",
        ]),
    ] {
        for lang in [None, Some(Lang::En)] {
            if !cancel_agreed(&talk(&lines), at, lang) {
                wrong.push(format!("{name} {lang:?}"));
            }
            if cancel_agreed(&talk(&lines), at + chrono::Duration::days(1), lang) {
                wrong.push(format!("{name}: another day"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Undecided, passed on, never asked, or taken back on those calls: not settled.
#[test]
fn what_was_no_yes_on_those_calls_is_none() {
    let mut wrong = Vec::new();
    for (name, at, lines) in [
        ("gulf, changed their mind", on(2026, 12, 30, 10, 30), vec!["حياك الله، الوقت متاح بكرة الأربعاء الساعة عشر ونص الصباح يناسبك؟", "إيه تمام، يا ليت. لحظة، تدري غيرت رأيي، خلاص ما أبي الحجز، هونت وما راح أجي. مشكور وما قصرت، يعطيك العافية."]),
        ("hu, ask him first", on(2027, 1, 4, 15, 30), vec![
            "Az az időpont szabad, de még egyeztetnem kell Sammel. Szóval ha jól értem, január 4-én, hétfőn délután fél 4 körül jönnél a tortáért, ugye?",
            "Pontosan. Január 4-én, hétfőn délután fél 4-kor. Meg tudnád ezt erősíteni, vagy még egyeztetnem kell a főnökkel? Megköszönném, ha megkérdeznéd őt előtte.",
        ]),
        ("la, never asked", on(2026, 12, 30, 10, 30), vec!["ມື້ອື່ນວັນພຸດ ທີ 30 ເວລາ 10 ໂມງເຄິ່ງເຊົ້າ ສະດວກດີເຈົ້າ, ແຕ່ຂໍຂ້ອຍ ຢືນຢັນກັບ Sam ອີກທີໜຶ່ງກ່ອນເດີ້, ແລ້ວຈະຮີບ ຕິດຕໍ່ກັບໄປເຈົ້າ.", "ລົບກວນຊ່ວຍເຊັກກັບເພິ່ນໃຫ້ແນ່ເດີ້ເຈົ້າ. ວ່າຢືນຢັນໄດ້ເລີຍບໍ່?"]),
        ("lk, never asked", on(2026, 12, 30, 15, 30), vec!["හෙට දවල් තුනයි තිහට හරි, මම ඒක සෑම්ට මතක් කරන්නම්. විස්තර පැහැදිලියි.", "ගොඩක් ස්තූතියි මහත්තයා. එහෙනම් හෙට දවල් තුනයි තිහට මුල් සාකච්ඡාවට හමු වෙමු."]),
    ] {
        for lang in [None, Some(Lang::En)] {
            if time_agreed(&talk(&lines), at, None, &[], &[], lang) {
                wrong.push(format!("{name} {lang:?}"));
            }
        }
    }
    // «Not to cancel but to keep it?» is no question about cancelling.
    let keep = ["", "ক্যানসেল করতে চাই।", "দুঃখিত, আপনি কি রবিবার জানুয়ারির ৩ তারিখ ১১টার বুকিংটি বাতিল না করে আগের মতোই রাখতে চাইছেন?", "হ্যাঁ।"];
    if cancel_agreed(&talk(&keep), on(2027, 1, 3, 11, 0), None) {
        wrong.push("bd keeps it".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Monday, January 4 at ten in the morning: the question | a yes | the time said back |
/// a no | a doubt | another day | thanks and no more | whether to cancel it | a yes to
/// that | a no to that.
const EVERY: &[(&str, &str)] = &[
    ("ar", "يعني يوم الاثنين 4 يناير الساعة عشرة الصبح، صح؟ | نعم، تمام | يوم الاثنين الساعة عشرة الصبح | لا، ما يناسبني | يمكن، لازم أفكر | نعم، بس يوم الثلاثاء | شكرا | هل ألغي موعد يوم الاثنين 4 يناير الساعة عشرة الصبح؟ | نعم، ألغيه | لا، لا تلغيه"),
    ("fa", "یعنی دوشنبه ۴ ژانویه ساعت ده صبح، درسته؟ | بله، عالیه | دوشنبه ساعت ده صبح | نه، نمی‌تونم | شاید، باید فکر کنم | بله، ولی سه شنبه | ممنون | نوبت دوشنبه ۴ ژانویه ساعت ده صبح رو لغو کنم؟ | بله، لغو کنید | نه، لغو نکنید"),
    ("ur", "یعنی پیر 4 جنوری صبح دس بجے، ٹھیک ہے؟ | جی ہاں، بالکل | پیر صبح دس بجے | نہیں، نہیں آ سکتا | شاید، سوچنا پڑے گا | ہاں لیکن منگل کو | شکریہ | کیا پیر 4 جنوری صبح دس بجے کی بکنگ کینسل کر دوں؟ | جی ہاں، کینسل کر دیں | نہیں، کینسل نہ کریں"),
    ("ps", "نو دوشنبه د جنورۍ 4 سهار لس بجې، سمه ده؟ | هو، سمه ده | دوشنبه سهار لس بجې | نه، نشم راتلی | شاید، فکر کوم | هو، خو سه شنبه | مننه | ایا د دوشنبې د جنورۍ 4 سهار لس بجې وخت لغوه کړم؟ | هو، لغوه یې کړه | نه، مه لغوه کوه"),
    ("sd", "يعني سومر 4 جنوري صبح ڏهه وڳي، صحيح؟ | ها، بلڪل | سومر صبح ڏهه وڳي | نه، نٿو اچي سگهان | شايد، سوچيان ٿو | ها پر اڱارو | مهرباني | ڇا سومر 4 جنوري صبح ڏهه وڳي جي بڪنگ منسوخ ڪريان؟ | ها، منسوخ ڪريو | نه، منسوخ نه ڪريو"),
    ("he", "אז יום שני, 4 בינואר, בעשר בבוקר, נכון? | כן, מעולה | יום שני בעשר בבוקר | לא, לא מתאים לי | אולי, אני צריך לבדוק | כן, אבל שלישי | תודה | לבטל את התור של יום שני, 4 בינואר, בעשר בבוקר? | כן, תבטל בבקשה | לא, אל תבטל"),
    ("hi", "तो सोमवार 4 जनवरी सुबह दस बजे, ठीक है? | जी हाँ, बिल्कुल | सोमवार सुबह दस बजे | नहीं, नहीं आ सकता | शायद, सोचना पड़ेगा | हाँ लेकिन मंगलवार को | धन्यवाद | क्या सोमवार 4 जनवरी सुबह दस बजे की बुकिंग रद्द कर दूँ? | जी हाँ, रद्द कर दीजिए | नहीं, रद्द मत कीजिए"),
    ("hi-latn", "To somvar 4 January subah das baje, theek hai? | Ji haan, bilkul | Somvar subah das baje | Nahi, nahi aa sakta | Shayad, sochna padega | Haan lekin mangalvar ko | Shukriya | Kya somvar 4 January subah das baje ki booking cancel kar doon? | Ji haan, cancel kar dijiye | Nahi, cancel mat kijiye"),
    ("mr", "म्हणजे सोमवारी 4 जानेवारीला सकाळी दहा वाजता, बरोबर? | हो, चालेल | सोमवारी सकाळी दहा वाजता | नाही, जमणार नाही | कदाचित, विचार करतो | हो पण मंगळवारी | धन्यवाद | सोमवारी 4 जानेवारी सकाळी दहा वाजताची बुकिंग रद्द करू का? | हो, रद्द करा | नाही, रद्द करू नका"),
    ("ne", "सोमबार जनवरी 4 बिहान दश बजे, हैन त? | हजुर, एकदम ठीक छ | सोमबार बिहान दश बजे | होइन, मिल्दैन | सायद, सोच्छु | हजुर तर मंगलबार | धन्यवाद | सोमबार जनवरी 4 बिहान दश बजेको बुकिङ रद्द गरुँ? | हजुर, रद्द गरिदिनुस् | होइन, रद्द नगर्नुस्"),
    ("bn", "তাহলে সোমবার ৪ জানুয়ারি সকাল দশটায়, ঠিক আছে? | হ্যাঁ, একদম | সোমবার সকাল দশটায় | না, পারব না | হয়তো, ভেবে দেখি | হ্যাঁ কিন্তু মঙ্গলবার | ধন্যবাদ | সোমবার ৪ জানুয়ারি সকাল দশটার বুকিং বাতিল করব? | হ্যাঁ, বাতিল করুন | না, বাতিল করবেন না"),
    ("pa", "ਸੋਮਵਾਰ 4 ਜਨਵਰੀ ਸਵੇਰੇ ਦਸ ਵਜੇ, ਠੀਕ ਹੈ? | ਹਾਂ ਜੀ, ਬਿਲਕੁਲ | ਸੋਮਵਾਰ ਸਵੇਰੇ ਦਸ ਵਜੇ | ਨਹੀਂ, ਨਹੀਂ ਆ ਸਕਦਾ | ਸ਼ਾਇਦ, ਸੋਚਦਾ ਹਾਂ | ਹਾਂ ਪਰ ਮੰਗਲਵਾਰ | ਧੰਨਵਾਦ | ਕੀ ਸੋਮਵਾਰ 4 ਜਨਵਰੀ ਸਵੇਰੇ ਦਸ ਵਜੇ ਦੀ ਬੁਕਿੰਗ ਰੱਦ ਕਰ ਦਿਆਂ? | ਹਾਂ ਜੀ, ਰੱਦ ਕਰ ਦਿਓ | ਨਹੀਂ, ਰੱਦ ਨਾ ਕਰੋ"),
    ("gu", "તો સોમવારે 4 જાન્યુઆરીએ સવારે દસ વાગ્યે, બરાબર? | હા, બરાબર | સોમવારે સવારે દસ વાગ્યે | ના, નહીં ફાવે | કદાચ, વિચારીશ | હા પણ મંગળવારે | આભાર | સોમવાર 4 જાન્યુઆરી સવારે દસ વાગ્યાની બુકિંગ રદ કરું? | હા, રદ કરો | ના, રદ ન કરો"),
    ("or", "ତେବେ ସୋମବାର 4 ଜାନୁଆରୀ ସକାଳ ଦଶଟାରେ, ଠିକ୍ ଅଛି? | ହଁ, ଠିକ୍ ଅଛି | ସୋମବାର ସକାଳ ଦଶଟାରେ | ନା, ପାରିବି ନାହିଁ | ବୋଧହୁଏ, ଭାବିବି | ହଁ କିନ୍ତୁ ମଙ୍ଗଳବାର | ଧନ୍ୟବାଦ | ସୋମବାର 4 ଜାନୁଆରୀ ସକାଳ ଦଶଟା ବୁକିଂ ବାତିଲ କରିବି? | ହଁ, ବାତିଲ କରନ୍ତୁ | ନା, ବାତିଲ କରନ୍ତୁ ନାହିଁ"),
    ("ta", "திங்கட்கிழமை ஜனவரி 4 காலை பத்து மணிக்கு, சரியா? | ஆமாம், சரி | திங்கட்கிழமை காலை பத்து மணிக்கு | இல்லை, முடியாது | ஒருவேளை, யோசிக்கிறேன் | ஆமாம், ஆனால் செவ்வாய்க்கிழமை | நன்றி | திங்கட்கிழமை ஜனவரி 4 காலை பத்து மணி புக்கிங்கை ரத்து செய்யட்டுமா? | ஆமாம், ரத்து செய்யுங்கள் | வேண்டாம், ரத்து செய்யாதீங்க"),
    ("te", "అయితే సోమవారం జనవరి 4 ఉదయం పది గంటలకు, సరేనా? | అవును, సరే | సోమవారం ఉదయం పది గంటలకు | లేదు, కుదరదు | బహుశా, ఆలోచిస్తాను | అవును కానీ మంగళవారం | ధన్యవాదాలు | సోమవారం జనవరి 4 ఉదయం పది గంటల బుకింగ్ రద్దు చేయమంటారా? | అవును, రద్దు చేయండి | వద్దు, రద్దు చేయకండి"),
    ("kn", "ಹಾಗಾದರೆ ಸೋಮವಾರ ಜನವರಿ 4 ಬೆಳಗ್ಗೆ ಹತ್ತು ಗಂಟೆಗೆ, ಸರಿನಾ? | ಹೌದು, ಸರಿ | ಸೋಮವಾರ ಬೆಳಗ್ಗೆ ಹತ್ತು ಗಂಟೆಗೆ | ಇಲ್ಲ, ಆಗಲ್ಲ | ಬಹುಶಃ, ಯೋಚಿಸುತ್ತೇನೆ | ಹೌದು ಆದರೆ ಮಂಗಳವಾರ | ಧನ್ಯವಾದಗಳು | ಸೋಮವಾರ ಜನವರಿ 4 ಬೆಳಗ್ಗೆ ಹತ್ತು ಗಂಟೆಯ ಬುಕಿಂಗ್ ರದ್ದು ಮಾಡಬೇಕಾ? | ಹೌದು, ರದ್ದು ಮಾಡಿ | ಬೇಡ, ರದ್ದು ಮಾಡಬೇಡಿ"),
    ("ml", "അപ്പോൾ തിങ്കളാഴ്ച ജനുവരി 4 രാവിലെ പത്ത് മണിക്ക്, ശരിയല്ലേ? | അതെ, ശരി | തിങ്കളാഴ്ച രാവിലെ പത്ത് മണിക്ക് | ഇല്ല, പറ്റില്ല | ഒരുപക്ഷേ, ആലോചിക്കട്ടെ | അതെ, പക്ഷേ ചൊവ്വാഴ്ച | നന്ദി | തിങ്കളാഴ്ച ജനുവരി 4 രാവിലെ പത്ത് മണിയുടെ ബുക്കിംഗ് റദ്ദാക്കണോ? | അതെ, റദ്ദാക്കൂ | വേണ്ട, റദ്ദാക്കണ്ട"),
    ("si", "එහෙනම් සඳුදා ජනවාරි 4 උදේ දහයට, හරිද? | ඔව්, හරි | සඳුදා උදේ දහයට | නැහැ, බැහැ | සමහරවිට, හිතන්න ඕන | ඔව් හැබැයි අඟහරුවාදා | ස්තූතියි | සඳුදා ජනවාරි 4 උදේ දහයට තියෙන වෙලාව අවලංගු කරන්නද? | ඔව්, අවලංගු කරන්න | එපා, අවලංගු කරන්න එපා"),
    ("ru", "Значит, понедельник, 4 января, десять часов утра, правильно? | Да, хорошо | Понедельник, десять утра | Нет, не могу | Может быть, я подумаю | Да, но во вторник | Спасибо | Отменить запись на понедельник, 4 января, десять часов утра? | Да, отмените | Нет, не отменяйте"),
    ("uk", "Отже, понеділок, 4 січня, десята година ранку, так? | Так, добре | Понеділок, десята ранку | Ні, не можу | Може, я подумаю | Так, але у вівторок | Дякую | Скасувати запис на понеділок, 4 січня, десяту годину ранку? | Так, скасуйте | Ні, не скасовуйте"),
    ("be", "Значыць, панядзелак, 4 студзеня, дзесяць гадзін раніцы, так? | Так, добра | Панядзелак, дзесяць раніцы | Не, не магу | Можа, я падумаю | Так, але ў аўторак | Дзякуй | Скасаваць запіс на панядзелак, 4 студзеня, дзесяць гадзін раніцы? | Так, скасуйце | Не, не скасоўвайце"),
    ("bg", "Значи понеделник, 4 януари, десет часа сутринта, нали? | Да, добре | Понеделник, десет часа сутринта | Не, не мога | Може би, ще помисля | Да, но във вторник | Благодаря | Да отменя ли часа за понеделник, 4 януари, десет часа сутринта? | Да, отменете го | Не, не го отменяйте"),
    ("mk", "Значи понеделник, 4 јануари, десет часот наутро, нели? | Да, добро | Понеделник, десет часот наутро | Не, не можам | Можеби, ќе размислам | Да, но во вторник | Благодарам | Да го откажам терминот за понеделник, 4 јануари, десет часот наутро? | Да, откажете го | Не, не го откажувајте"),
    ("sr", "Значи понедељак, 4. јануар, десет сати ујутру, зар не? | Да, у реду | Понедељак, десет сати ујутру | Не, не могу | Можда, размислићу | Да, али у уторак | Хвала | Да откажем термин за понедељак, 4. јануар, десет сати ујутру? | Да, откажите | Не, немојте да откажете"),
    ("mn", "Тэгвэл нэгдүгээр сарын 4-ний даваа гарагт өглөө 10 цагт, зөв үү? | Тийм ээ, болно | Даваа гарагт өглөө 10 цагт | Үгүй, болохгүй | Магадгүй, бодъё | Тийм, гэхдээ мягмар гарагт | Баярлалаа | Нэгдүгээр сарын 4-ний даваа гарагт өглөө 10 цагийн захиалгыг цуцлах уу? | Тийм ээ, цуцалчих | Үгүй, битгий цуцал"),
    ("kk", "Демек, дүйсенбі, 4 қаңтар, таңғы сағат он, солай ма? | Иә, жарайды | Дүйсенбі, таңғы сағат он | Жоқ, келе алмаймын | Мүмкін, ойланайын | Иә, бірақ сейсенбі | Рахмет | Дүйсенбі, 4 қаңтар, таңғы сағат онға жазылуды болдырмау керек пе? | Иә, болдырмаңыз | Жоқ, қажет емес"),
    ("el", "Άρα Δευτέρα 4 Ιανουαρίου στις δέκα το πρωί, σωστά; | Ναι, τέλεια | Δευτέρα στις δέκα το πρωί | Όχι, δεν μπορώ | Ίσως, θα το σκεφτώ | Ναι, αλλά την Τρίτη | Ευχαριστώ | Να ακυρώσω το ραντεβού της Δευτέρας 4 Ιανουαρίου στις δέκα το πρωί; | Ναι, ακυρώστε το | Όχι, μην το ακυρώσετε"),
    ("ka", "ანუ ორშაბათს, 4 იანვარს, დილის ათ საათზე, ხომ? | კი, კარგი | ორშაბათს დილის ათ საათზე | არა, ვერ მოვალ | შეიძლება, ვიფიქრებ | კი, მაგრამ სამშაბათს | მადლობა | გავაუქმო ორშაბათის, 4 იანვრის, დილის ათი საათის ჯავშანი? | დიახ, გააუქმეთ | არა, არ გააუქმოთ"),
    ("hy", "Ուրեմն երկուշաբթի, հունվարի 4-ին, առավոտյան ժամը տասին, ճի՞շտ է։ | Այո, լավ է | Երկուշաբթի առավոտյան ժամը տասին | Ոչ, չեմ կարող | Գուցե, կմտածեմ | Այո, բայց երեքշաբթի | Շնորհակալություն | Չեղարկե՞մ երկուշաբթի, հունվարի 4-ի, առավոտյան ժամը տասի ամրագրումը։ | Այո, չեղարկեք | Ոչ, մի չեղարկեք"),
    ("am", "ስለዚህ ሰኞ ጃንዋሪ 4 ከጠዋቱ አራት ሰዓት ላይ፣ ትክክል ነው? | አዎ፣ እሺ | ሰኞ ከጠዋቱ አራት ሰዓት ላይ | አይ፣ አልችልም | ምናልባት፣ ላስብ | አዎ፣ ግን ማክሰኞ | አመሰግናለሁ | የሰኞ ጃንዋሪ 4 ከጠዋቱ አራት ሰዓት ቀጠሮን ልሰርዝ? | አዎ፣ ይሰረዝ | አይ፣ አትሰርዝ"),
    ("th", "วันจันทร์ที่ 4 มกราคม สิบโมงเช้า ใช่ไหมคะ | ใช่ค่ะ ตกลง | วันจันทร์ สิบโมงเช้า | ไม่ได้ค่ะ | อาจจะ ขอคิดดูก่อน | ได้ค่ะ แต่วันอังคาร | ขอบคุณค่ะ | ให้ยกเลิกนัดวันจันทร์ที่ 4 มกราคม สิบโมงเช้าไหมคะ | ใช่ค่ะ ยกเลิกเลย | ไม่ค่ะ อย่ายกเลิก"),
    ("lo", "ວັນຈັນ ວັນທີ 4 ມັງກອນ ສິບໂມງເຊົ້າ ແມ່ນບໍ່? | ແມ່ນແລ້ວເຈົ້າ | ວັນຈັນ ສິບໂມງເຊົ້າ | ບໍ່ໄດ້ເຈົ້າ | ອາດຈະ ຂໍຄິດເບິ່ງກ່ອນ | ໄດ້ ແຕ່ວັນອັງຄານ | ຂອບໃຈຫຼາຍໆ | ໃຫ້ຍົກເລີກນັດວັນຈັນ ວັນທີ 4 ມັງກອນ ສິບໂມງເຊົ້າ ແມ່ນບໍ່? | ແມ່ນແລ້ວ ຍົກເລີກເລີຍ | ບໍ່ ຢ່າຍົກເລີກ"),
    ("km", "ថ្ងៃចន្ទ ទី 4 មករា ម៉ោងដប់ព្រឹក មែនទេ? | បាទ ត្រូវហើយ | ថ្ងៃចន្ទ ម៉ោងដប់ព្រឹក | អត់ទេ មិនបានទេ | ប្រហែល ចាំគិតសិន | បាទ ប៉ុន្តែថ្ងៃអង្គារ | អរគុណ | លុបចោលការណាត់ថ្ងៃចន្ទ ទី 4 មករា ម៉ោងដប់ព្រឹក មែនទេ? | បាទ លុបចោល | ទេ កុំលុបចោល"),
    ("my", "တနင်္လာနေ့ ဇန်နဝါရီ 4 ရက် မနက် ဆယ်နာရီ ဟုတ်လား? | ဟုတ်ကဲ့၊ ရပါတယ် | တနင်္လာနေ့ မနက် ဆယ်နာရီ | မဟုတ်ဘူး၊ မအားဘူး | ဖြစ်နိုင်တယ်၊ စဉ်းစားဦးမယ် | ဟုတ်ကဲ့၊ ဒါပေမဲ့ အင်္ဂါနေ့ | ကျေးဇူးတင်ပါတယ် | တနင်္လာနေ့ ဇန်နဝါရီ 4 ရက် မနက် ဆယ်နာရီ ချိန်းဆိုမှုကို ပယ်ဖျက်ပေးရမလား? | ဟုတ်ကဲ့၊ ပယ်ဖျက်ပေးပါ | မဟုတ်ဘူး၊ မဖျက်ပါနဲ့"),
    ("vi", "Vậy là thứ hai ngày 4 tháng 1 lúc mười giờ sáng, đúng không ạ? | Dạ đúng rồi ạ | Thứ hai lúc mười giờ sáng | Không, tôi bận rồi | Có lẽ, để tôi suy nghĩ | Vâng nhưng thứ ba | Cảm ơn | Hủy lịch hẹn thứ hai ngày 4 tháng 1 lúc mười giờ sáng phải không ạ? | Vâng, hủy giúp tôi | Không, đừng hủy"),
    ("id", "Jadi hari Senin, 4 Januari, jam sepuluh pagi, betul? | Iya, betul | Senin jam sepuluh pagi | Tidak, tidak bisa | Mungkin, saya pikir dulu | Iya, tapi hari Selasa | Terima kasih | Janji hari Senin, 4 Januari, jam sepuluh pagi dibatalkan? | Iya, batalkan saja | Tidak, jangan dibatalkan"),
    ("ms", "Jadi hari Isnin, 4 Januari, pukul sepuluh pagi, betul? | Ya, betul | Isnin pukul sepuluh pagi | Tidak, tak boleh | Mungkin, saya fikir dulu | Ya, tapi hari Selasa | Terima kasih | Batalkan janji temu Isnin, 4 Januari, pukul sepuluh pagi? | Ya, batalkan | Tidak, jangan batalkan"),
    ("jv", "Dados dinten Senen, 4 Januari, jam sedasa enjing, leres? | Nggih, leres | Senen jam sedasa enjing | Mboten, mboten saged | Mbok menawi, kula penggalih rumiyin | Nggih, nanging Selasa | Matur nuwun | Janji Senen, 4 Januari, jam sedasa enjing dibatalake? | Nggih, dibatalake mawon | Mboten, ampun dibatalake"),
    ("fil", "So Lunes, ika-4 ng Enero, alas diyes ng umaga, tama po ba? | Opo, tama po | Lunes alas diyes ng umaga | Hindi po, hindi ako pwede | Siguro, pag-iisipan ko muna | Oo pero Martes | Salamat po | Ikansela ko po ba ang Lunes, ika-4 ng Enero, alas diyes ng umaga? | Opo, ikansela na po | Hindi, huwag ikansela"),
    ("ceb", "So Lunes, Enero 4, alas diyes sa buntag, sakto ba? | Oo, sakto | Lunes alas diyes sa buntag | Dili, dili ko pwede | Basin, hunahunaon sa nako | Oo pero Martes | Salamat | Kanselahon ba nako ang Lunes, Enero 4, alas diyes sa buntag? | Oo, kanselaha palihug | Dili, ayaw kanselaha"),
    ("it", "Quindi lunedì 4 gennaio alle dieci di mattina, giusto? | Sì, va bene | Lunedì alle dieci | No, non posso | Forse, ci penso | Sì, ma martedì | Grazie | Annullo l'appuntamento di lunedì 4 gennaio alle dieci? | Sì, annulli pure | No, non lo annulli"),
    ("ca", "Així, dilluns 4 de gener a les deu del matí, oi? | Sí, perfecte | Dilluns a les deu del matí | No, no puc | Potser, m'ho penso | Sí, però dimarts | Gràcies | Cancel·lo la cita de dilluns 4 de gener a les deu del matí? | Sí, cancel·li-la | No, no la cancel·li"),
    ("gl", "Entón, luns 4 de xaneiro ás dez da mañá, verdade? | Si, perfecto | Luns ás dez da mañá | Non, non podo | Quizais, teño que pensalo | Si, pero o xoves | Grazas | Cancelo a cita do luns 4 de xaneiro ás dez da mañá? | Si, cancele a cita | Non, non a cancele"),
    ("ro", "Deci luni, 4 ianuarie, la ora zece dimineața, corect? | Da, perfect | Luni la ora zece dimineața | Nu, nu pot | Poate, mă gândesc | Da, dar marți | Mulțumesc | Anulez programarea de luni, 4 ianuarie, la ora zece dimineața? | Da, anulați | Nu, nu anulați"),
    ("nl", "Dus maandag 4 januari om tien uur 's ochtends, klopt dat? | Ja, prima | Maandag om tien uur | Nee, dat gaat niet | Misschien, ik moet nadenken | Ja, maar dinsdag | Dank u wel | Zal ik de afspraak van maandag 4 januari om tien uur annuleren? | Ja, annuleer maar | Nee, niet annuleren"),
    ("af", "So Maandag 4 Januarie om tienuur die oggend, reg so? | Ja, dis reg | Maandag om tienuur | Nee, ek kan nie | Miskien, ek sal dink | Ja, maar Dinsdag | Baie dankie | Moet ek die afspraak van Maandag 4 Januarie om tienuur kanselleer? | Ja, kanselleer dit | Nee, moenie kanselleer nie"),
    ("sv", "Alltså måndag den 4 januari klockan tio på förmiddagen, stämmer det? | Ja, det blir bra | Måndag klockan tio | Nej, det går inte | Kanske, jag måste fundera | Ja, men tisdag | Tack så mycket | Ska jag avboka tiden måndag den 4 januari klockan tio? | Ja, avboka den tack | Nej, avboka inte"),
    ("nb", "Altså mandag 4. januar klokken ti om formiddagen, stemmer det? | Ja, det er greit | Mandag klokken ti | Nei, det går ikke | Kanskje, jeg må tenke | Ja, men tirsdag | Tusen takk | Skal jeg avbestille timen mandag 4. januar klokken ti? | Ja, avbestill den | Nei, ikke avbestill"),
    ("da", "Altså mandag den 4. januar klokken ti om formiddagen, ikke sandt? | Ja, det er fint | Mandag klokken ti | Nej, det går ikke | Måske, jeg må tænke over det | Ja, men tirsdag | Mange tak | Skal jeg aflyse aftalen mandag den 4. januar klokken ti? | Ja, aflys den bare | Nej, ikke aflyse"),
    ("is", "Þá mánudaginn 4. janúar klukkan tíu um morguninn, er það rétt? | Já, það passar | Mánudaginn klukkan tíu | Nei, ég kemst ekki | Kannski, ég þarf að hugsa málið | Já, en þriðjudaginn | Takk kærlega | Á ég að afbóka tímann mánudaginn 4. janúar klukkan tíu? | Já, afbókaðu tímann | Nei, ekki afbóka"),
    ("fi", "Eli maanantaina 4. tammikuuta kello kymmenen aamulla, pitääkö paikkansa? | Kyllä, sopii hyvin | Maanantaina kello kymmenen | Ei, en pääse | Ehkä, minun pitää miettiä | Joo, mutta tiistaina | Kiitos | Perunko varauksen maanantaina 4. tammikuuta kello kymmenen? | Kyllä, peru se | Ei, älä peru"),
    ("et", "Ehk esmaspäeval, 4. jaanuaril kell kümme hommikul, õige? | Jah, sobib | Esmaspäeval kell kümme | Ei, ma ei saa | Võib-olla, ma mõtlen | Jah, aga teisipäeval | Aitäh | Kas tühistan broneeringu esmaspäeval, 4. jaanuaril kell kümme? | Jah, tühistage | Ei, ärge tühistage"),
    ("hu", "Tehát január 4-én, hétfőn délelőtt tíz órakor, ugye? | Igen, rendben | Hétfőn tíz órakor | Nem, nem jó | Talán, még gondolkodom | Igen, de kedden | Köszönöm | Lemondjam a január 4-i, hétfői tíz órás időpontot? | Igen, mondja le, töröljék | Nem, ne mondja le"),
    ("pl", "Czyli poniedziałek, 4 stycznia, godzina dziesiąta rano, zgadza się? | Tak, dobrze | Poniedziałek, godzina dziesiąta | Nie, nie mogę | Może, zastanowię się | Tak, ale we wtorek | Dziękuję | Odwołać wizytę w poniedziałek, 4 stycznia, o godzinie dziesiątej? | Tak, proszę odwołać | Nie, proszę nie odwoływać"),
    ("cs", "Takže pondělí 4. ledna v deset hodin dopoledne, je to tak? | Ano, dobře | Pondělí v deset hodin | Ne, nemůžu | Možná, rozmyslím si to | Ano, ale v úterý | Děkuji | Mám zrušit termín v pondělí 4. ledna v deset hodin? | Ano, zrušte to | Ne, nerušte to"),
    ("sk", "Takže pondelok 4. januára o desiatej hodine ráno, však? | Áno, dobre | Pondelok o desiatej hodine | Nie, nemôžem | Možno, rozmyslím si to | Áno, ale v utorok | Ďakujem | Mám zrušiť termín v pondelok 4. januára o desiatej hodine? | Áno, zrušte ho | Nie, nerušte ho"),
    ("sl", "Torej v ponedeljek, 4. januarja, ob desetih zjutraj, kajne? | Ja, v redu | Ponedeljek ob desetih | Ne, ne morem | Mogoče, bom premislil | Ja, ampak v torek | Hvala lepa | Naj odpovem termin v ponedeljek, 4. januarja, ob desetih? | Ja, odpovejte ga | Ne, ne odpovejte"),
    ("hr", "Dakle, ponedjeljak, 4. siječnja, u deset sati ujutro, je li tako? | Da, u redu | Ponedjeljak u deset sati | Ne, ne mogu | Možda, razmislit ću | Da, ali u utorak | Hvala | Da otkažem termin u ponedjeljak, 4. siječnja, u deset sati? | Da, otkažite ga | Ne, nemojte otkazati"),
    ("sq", "Pra të hënën, 4 janar, në orën dhjetë të mëngjesit, apo jo? | Po, në rregull | Të hënën në orën dhjetë | Jo, nuk mundem | Ndoshta, do ta mendoj | Po, por të martën | Faleminderit | Ta anuloj takimin e të hënës, 4 janar, në orën dhjetë? | Po, anulojeni | Jo, mos e anuloni"),
    ("lt", "Taigi pirmadienį, sausio 4 dieną, dešimtą valandą ryto, tiesa? | Taip, tinka | Pirmadienį dešimtą valandą | Ne, negaliu | Galbūt, pagalvosiu | Taip, bet antradienį | Ačiū | Ar atšaukti vizitą pirmadienį, sausio 4 dieną, dešimtą valandą? | Taip, atšaukite | Ne, neatšaukite"),
    ("lv", "Tātad pirmdien, 4. janvārī, pulksten desmitos no rīta, vai ne? | Jā, der | Pirmdien pulksten desmitos | Nē, nevaru | Varbūt, padomāšu | Jā, bet otrdien | Paldies | Vai atcelt pierakstu pirmdien, 4. janvārī, pulksten desmitos? | Jā, atceliet | Nē, neatceliet"),
    ("tr", "Yani 4 Ocak Pazartesi sabah saat onda, doğru mu? | Evet, uygun | Pazartesi sabah saat onda | Hayır, gelemem | Belki, düşüneyim | Evet ama salı günü | Teşekkürler | 4 Ocak Pazartesi sabah saat ondaki randevuyu iptal edeyim mi? | Evet, iptal edin | Hayır, iptal etmeyin"),
    ("az", "Deməli, bazar ertəsi, 4 yanvar, səhər saat onda, düzdür? | Bəli, yaxşı | Bazar ertəsi səhər saat onda | Xeyr, gələ bilmərəm | Bəlkə, fikirləşim | Bəli, amma çərşənbə axşamı | Təşəkkürlər | Bazar ertəsi, 4 yanvar, səhər saat onda olan görüşü ləğv edim? | Bəli, ləğv edin | Xeyr, ləğv etməyin"),
    ("eu", "Orduan, astelehena, urtarrilak 4, goizeko hamarretan, ezta? | Bai, ondo | Astelehena goizeko hamarretan | Ez, ezin dut | Agian, pentsatuko dut | Bai, baina asteartean | Eskerrik asko | Ezeztatu nahi duzu asteleheneko, urtarrilak 4, goizeko hamarretako hitzordua? | Bai, ezeztatu mesedez | Ez, ez ezeztatu"),
    ("sw", "Kwa hiyo Jumatatu, tarehe 4 Januari, saa nne asubuhi, sivyo? | Ndiyo, sawa | Jumatatu saa nne asubuhi | Hapana, siwezi | Labda, nitafikiria | Ndiyo, lakini Jumanne | Asante sana | Je, nighairi miadi ya Jumatatu, tarehe 4 Januari, saa nne asubuhi? | Ndiyo, ghairi tafadhali | Hapana, usighairi"),
];

const FIELDS: [&str; 10] = ["asks", "yes", "says it back", "no", "doubt", "another day", "thanks", "asks to cancel", "yes to that", "no to that"];

fn row(text: &'static str) -> [&'static str; 10] {
    let list: Vec<&str> = text.split(" | ").collect();
    list.try_into().unwrap_or_else(|l: Vec<&str>| panic!("{} fields: {l:?}", l.len()))
}

#[test]
fn every_language_a_call_can_be_in_has_its_words() {
    let missing: Vec<&str> = crate::locale::Ext::all().map(|e| e.code()).filter(|c| !words::TONGUES.iter().any(|(code, _)| code == c) || !EVERY.iter().any(|(code, _)| code == c)).collect();
    assert!(missing.is_empty(), "{missing:?}");
    for t in TONGUES.iter() {
        let has = |kind: Kind| t.entries.values().flatten().chain(&t.stems).any(|e| e.own && e.kind == kind);
        let all = (0..7).map(Kind::Day).chain((1..=12).map(Kind::Num)).chain([Kind::Yes, Kind::Ok, Kind::No, Kind::Unsure, Kind::Cancel, Kind::Move, Kind::Light, Kind::Half, Kind::Clock, Kind::Am, Kind::Pm]);
        let none: Vec<Kind> = all.filter(|k| !has(*k)).collect();
        assert!(none.is_empty() && !t.done.is_empty(), "{}: {none:?}", t.code);
    }
}

/// In each of them a yes and the time said back settle it; a no, a doubt, another day, a
/// name, thanks, a question and a yes to nothing or to another hour do not.
#[test]
fn a_yes_counts_in_every_language_and_nothing_else_does() {
    let at = on(2027, 1, 4, 10, 0);
    let mut wrong = Vec::new();
    for (code, text) in EVERY {
        let r = row(text);
        for lang in [None, lang(code), Some(Lang::En)] {
            let mut agreed = |want: bool, lines: &[&str], at: NaiveDateTime, what: &str| {
                if time_agreed(&talk(lines), at, None, &[], &[], lang) != want {
                    wrong.push(format!("{code} {lang:?} {what}, not {want}: {lines:?}"));
                }
            };
            for i in [1, 2] {
                agreed(true, &[r[0], r[i]], at, FIELDS[i]);
                agreed(true, &[r[0], &format!("{}. {}.", r[i], r[6])], at, "and thanks");
                agreed(false, &[r[0], r[i]], at + chrono::Duration::hours(1), "another hour");
                agreed(false, &[r[0], r[i]], at + chrono::Duration::days(1), "another date");
                agreed(false, &[r[0], &format!("{}?", r[i])], at, "asks back");
                agreed(false, &[r[0], &format!("{}. {}.", r[i], r[3])], at, "and then a no");
                agreed(false, &[r[0], &format!("{}. {}.", r[i], r[4])], at, "and then a doubt");
                agreed(false, &[r[0], &format!("{}. {}.", r[i], r[9])], at, "not to cancel");
            }
            for i in 3..7 {
                agreed(false, &[r[0], r[i]], at, FIELDS[i]);
            }
            for said in ["Alex Lee", "Alex.", "Mm", "", "0900 000 123", r[8]] {
                agreed(false, &[r[0], said], at, "no answer");
            }
            // Never asked: the AI said nothing of a time, or nobody has answered.
            agreed(false, &[r[6], r[1]], at, "asked nothing");
            agreed(false, &[r[0]], at, "not answered");
            agreed(false, &[r[7], r[1]], at, "asked whether to cancel");
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(120)]);
}

/// The same for moving the one they have there, and for cancelling it.
#[test]
fn moving_and_cancelling_take_more_in_every_language() {
    let (at, from) = (on(2027, 1, 4, 10, 0), on(2027, 1, 8, 15, 0));
    let mut wrong = Vec::new();
    for (code, text) in EVERY {
        let r = row(text);
        for lang in [None, lang(code), Some(Lang::En)] {
            let mut check = |want: bool, got: bool, what: &str, said: &str| {
                if want != got {
                    wrong.push(format!("{code} {lang:?} {what}, not {want}: {said}"));
                }
            };
            let moved = |said: &str, theirs: &[NaiveDateTime]| time_agreed(&talk(&[r[0], said]), at, Some(from), &[], theirs, lang);
            check(true, moved(r[1], &[from]), "moves", r[1]);
            for i in 3..7 {
                check(false, moved(r[i], &[from]), "moves", r[i]);
            }
            check(false, moved("Alex.", &[from]), "moves", "a name");
            // Which of the two is to move was not said.
            check(false, moved(r[1], &[from, on(2027, 1, 6, 9, 0)]), "moves one of two", r[1]);

            let off = |lines: &[&str], at: NaiveDateTime| cancel_agreed(&talk(lines), at, lang);
            check(true, off(&["", r[8], r[7], r[8]], at), "cancels", r[8]);
            check(false, off(&["", r[8], r[7], r[8]], at + chrono::Duration::hours(1)), "cancels another", r[8]);
            check(false, off(&["", r[8], r[7], r[8]], at + chrono::Duration::days(1)), "cancels another", r[8]);
            for said in [r[9], r[3], r[4], r[5], r[6], "Alex.", "Mm", ""] {
                check(false, off(&["", r[8], r[7], said], at), "cancels", said);
            }
            let back = format!("{}. {}.", r[8], r[9]);
            check(false, off(&["", r[8], r[7], &back], at), "cancels", &back);
            check(false, off(&["", r[8], r[7], r[8], r[6], r[9]], at), "cancels, and then not", r[9]);
            // They never spoke of cancelling: a bare yes to that is not enough.
            check(false, off(&["", r[6], r[7], r[1]], at), "cancels unasked", r[1]);
            check(false, off(&["", r[8], r[0], r[1]], at), "cancels, asked something else", r[1]);
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(120)]);
}

/// A yes, and in the same breath: I will talk to my wife first | I have to ask at work |
/// something nobody listed: my dog is ill.
const HEDGES: &[(&str, &str)] = &[
    ("ar", "نعم، خليني أستشير أهلي | نعم، لازم أسأل في الشغل | نعم، كلبي مريض"), ("fa", "بله، اول با خانمم حرف بزنم | بله، باید از رئیسم بپرسم | بله، سگم مریضه"), ("ur", "ہاں، میں پہلے بیوی سے بات کروں گا | ہاں، دفتر میں پوچھنا ہے | ہاں، میرا کتا بیمار ہے"),
    ("ps", "هو، لومړی له مېرمنې سره خبرې وکړم | هو، باید له مشر څخه وپوښتم | هو، زما سپی ناروغ دی"), ("sd", "ها، پهريان زال سان ڳالهايان | ها، آفيس ۾ پڇندس | ها، منهنجو ڪتو بيمار آهي"), ("he", "כן, אני צריך לדבר עם אשתי | כן, אני שואל בעבודה קודם | כן, הכלב שלי חולה"),
    ("hi", "हाँ, मैं पत्नी से बात करूँगा | हाँ, पहले दफ़्तर में पूछना है | हाँ, मेरा कुत्ता बीमार है"), ("hi-latn", "Haan, main patni se baat karunga | Haan, pehle office mein puchna hai | Haan, mera kutta bimar hai"), ("mr", "हो, आधी बायकोशी बोलतो | हो, ऑफिसमध्ये विचारून सांगतो | हो, माझा कुत्रा आजारी आहे"),
    ("ne", "हजुर, पहिला श्रीमतीसँग कुरा गर्छु | हजुर, अफिसमा सोध्नुपर्छ | हजुर, मेरो कुकुर बिरामी छ"), ("bn", "হ্যাঁ, আগে স্ত্রীর সাথে কথা বলি | হ্যাঁ, অফিসে জিজ্ঞেস করতে হবে | হ্যাঁ, আমার কুকুর অসুস্থ"), ("pa", "ਹਾਂ, ਪਹਿਲਾਂ ਪਤਨੀ ਨਾਲ ਗੱਲ ਕਰਾਂਗਾ | ਹਾਂ, ਦਫ਼ਤਰ ਵਿੱਚ ਪੁੱਛਣਾ ਹੈ | ਹਾਂ, ਮੇਰਾ ਕੁੱਤਾ ਬਿਮਾਰ ਹੈ"),
    ("gu", "હા, પહેલા પત્ની સાથે વાત કરીશ | હા, ઓફિસમાં પૂછવું પડશે | હા, મારો કૂતરો બીમાર છે"), ("or", "ହଁ, ଆଗେ ସ୍ତ୍ରୀଙ୍କ ସହ କଥା ହେବି | ହଁ, ଅଫିସରେ ପଚାରିବି | ହଁ, ମୋର କୁକୁର ଅସୁସ୍ଥ"), ("ta", "ஆமாம், முதல்ல மனைவிகிட்ட பேசுறேன் | ஆமாம், ஆபீஸ்ல கேக்கணும் | ஆமாம், என் நாய்க்கு உடம்பு சரியில்லாம இருக்கு"),
    ("te", "అవును, ముందు నా భార్యతో మాట్లాడతాను | అవును, ఆఫీసులో అడగాలి | అవును, నా కుక్కకు జ్వరం వచ్చింది"), ("kn", "ಹೌದು, ಮೊದಲು ಹೆಂಡತಿ ಜೊತೆ ಮಾತಾಡ್ತೀನಿ | ಹೌದು, ಆಫೀಸ್‌ನಲ್ಲಿ ಕೇಳಬೇಕು | ಹೌದು, ನನ್ನ ನಾಯಿಗೆ ಹುಷಾರು ತಪ್ಪಿದೆ"), ("ml", "അതെ, ആദ്യം ഭാര്യയോട് സംസാരിക്കാം | അതെ, ഓഫീസിൽ ചോദിക്കണം | അതെ, എന്റെ നായയ്ക്ക് സുഖക്കേടാണ്"),
    ("si", "ඔව්, මුලින් නෝනා එක්ක කතා කරන්නම් | ඔව්, ඔෆිස් එකෙන් අහන්නම් | ඔව්, මගේ බල්ලට අසනීපයි"), ("ru", "Да, я поговорю с женой | Да, мне надо спросить на работе | Да, у меня собака болеет"), ("uk", "Так, я спершу поговорю з дружиною | Так, треба спитати на роботі | Так, у мене собака хворіє"),
    ("be", "Так, я спачатку пагавару з жонкай | Так, трэба спытаць на працы | Так, у мяне сабака хварэе"), ("bg", "Да, първо ще говоря с жена ми | Искам да питам жена си първо | Да, кучето ми е болно"), ("mk", "Да, прво ќе зборувам со жена ми | Да, морам да прашам на работа | Да, кучето ми е болно"),
    ("sr", "Да, прво ћу да попричам са женом | Да, морам да питам на послу | Да, пас ми је болестан"), ("mn", "Тийм, эхлээд эхнэртэйгээ ярилцъя | Тийм, ажил дээрээ асууна | Тийм, миний нохой өвдчихсөн"), ("kk", "Иә, алдымен әйеліммен сөйлесейін | Иә, жұмыста сұраймын | Иә, менің итім ауырып тұр"),
    ("el", "Ναι, θα το συζητήσω με τη γυναίκα μου | Ναι, πρέπει να ρωτήσω στη δουλειά | Ναι, ο σκύλος μου είναι άρρωστος"), ("ka", "კი, ჯერ ცოლს დაველაპარაკები | კი, სამსახურში უნდა ვკითხო | კი, ჩემი ძაღლი ავადაა"), ("hy", "Այո, նախ կնոջս հետ խոսեմ | Այո, աշխատավայրում հարցնեմ | Այո, շունս հիվանդ է"),
    ("am", "አዎ፣ መጀመሪያ ከባለቤቴ ጋር ልነጋገር | አዎ፣ ሥራ ቦታ መጠየቅ አለብኝ | አዎ፣ ውሻዬ ታሟል"), ("th", "ใช่ค่ะ ผมต้องคุยกับภรรยาก่อน | ใช่ค่ะ ต้องถามที่ทำงานก่อน | ใช่ค่ะ หมาผมป่วย"), ("lo", "ແມ່ນແລ້ວ ຕ້ອງລົມກັບເມຍກ່ອນ | ແມ່ນແລ້ວ ຕ້ອງຖາມບ່ອນເຮັດວຽກ | ແມ່ນແລ້ວ ໝາຂ້ອຍເຈັບ"),
    ("km", "បាទ ខ្ញុំនិយាយជាមួយប្រពន្ធសិន | បាទ ត្រូវសួរកន្លែងធ្វើការ | បាទ ឆ្កែខ្ញុំឈឺ"), ("my", "ဟုတ်ကဲ့၊ အရင် မိန်းမကို ပြောကြည့်မယ် | ဟုတ်ကဲ့၊ ရုံးမှာ မေးရဦးမယ် | ဟုတ်ကဲ့၊ ကျွန်တော့် ခွေး နေမကောင်း"), ("vi", "Vâng, để tôi hỏi vợ trước đã | Vâng, tôi phải bàn với sếp | Vâng, con chó nhà tôi ốm rồi"),
    ("id", "Ya, saya bicara dulu dengan istri | Ya, saya harus tanyakan ke kantor dulu | Ya, anjing saya sakit"), ("ms", "Ya, saya bincang dulu dengan isteri | Ya, kena tanya pejabat dulu | Ya, anjing saya demam panas"), ("jv", "Nggih, kula rembugan rumiyin kaliyan semah | Nggih, kedah tangled kantor | Nggih, segawon kula sakit"),
    ("fil", "Opo, kakausapin ko muna ang asawa ko | Opo, itatanong ko sa trabaho | Opo, may sakit ang aso ko"), ("ceb", "Oo, makig-istorya sa ko sa akong asawa | Oo, mangutana ko sa trabaho | Oo, nasakit akong iro"), ("it", "Sì, prima parlo con mia moglie | Sì, devo chiedere al lavoro | Sì, il mio cane è malato"),
    ("ca", "Sí, primer he de parlar amb la meva dona | Sí, ho consultaré a la feina | Sí, el meu gos està malalt"), ("gl", "Si, primeiro teño que falar con miña muller | Si, consultarei no traballo | Si, o meu can está enfermo"), ("ro", "Da, vorbesc întâi cu soția | Da, trebuie să întreb la serviciu | Da, câinele meu e bolnav"),
    ("nl", "Ja, ik overleg eerst met mijn vrouw | Ja, ik moet het op mijn werk navragen | Ja, mijn hond ligt ziek thuis"), ("af", "Ja, ek praat eers met my vrou | Ja, ek moet by die werk uitvind | Ja, my hond het siek geword"), ("sv", "Ja, jag pratar med min fru först | Ja, jag måste höra med jobbet | Ja, min hund har blivit sjuk"),
    ("nb", "Ja, jeg snakker med kona først | Ja, jeg må høre med jobben | Ja, hunden min har blitt syk"), ("da", "Ja, jeg snakker lige med min kone først | Ja, jeg skal høre med arbejdet | Ja, min hund er blevet syg"), ("is", "Já, ég tala fyrst við konuna mína | Já, ég þarf að spyrja í vinnunni | Já, hundurinn minn er veikur"),
    ("fi", "Joo, puhun ensin vaimon kanssa | Joo, pitää kysyä töistä | Joo, koirani sairastui eilen"), ("et", "Jah, ma räägin enne naisega | Jah, pean töölt küsima ja kontrollida | Jah, mu koer jäi haigeks"), ("hu", "Igen, előbb megbeszélem a feleségemmel | Igen, meg kell kérdeznem a munkahelyemen | Igen, beteg lett a kutyám"),
    ("pl", "Tak, najpierw porozmawiam z żoną | Tak, muszę zapytać w pracy | Tak, pies mi zachorował"), ("cs", "Ano, nejdřív to proberu s manželkou | Ano, musím se zeptat v práci | Ano, onemocněl mi pes"), ("sk", "Áno, najprv to preberiem s manželkou | Áno, musím sa opýtať v práci | Áno, ochorel mi pes"),
    ("sl", "Ja, najprej se pogovorim z ženo | Ja, moram vprašati v službi | Ja, zbolel mi je pes"), ("hr", "Da, prvo ću popričati sa ženom | Želim da pitam ženu | Da, auto mi je na servisu"), ("sq", "Po, flas me gruan së pari | Po, do pyes në punë | Po, qeni im u sëmur"),
    ("lt", "Taip, pirmiausia pakalbėsiu su žmona | Taip, turiu paklausti darbe | Taip, mano šuo susirgo"), ("lv", "Jā, vispirms aprunāšos ar sievu | Jā, man jāpajautā darbā | Jā, mans suns saslima"), ("tr", "Evet, eşimle konuşayım önce | Evet, işyerine soracağım | Evet, köpeğim hastalandı"),
    ("az", "Bəli, əvvəlcə həyat yoldaşımla danışım | Bəli, işdə soruşmalıyam | Bəli, itim xəstələnib"), ("eu", "Bai, lehenengo emaztearekin hitz egingo dut | Bai, lanean galdetuko dut | Bai, nire txakurra gaixotu da"), ("sw", "Ndiyo, niongee na mke wangu kwanza | Ndiyo, nitauliza kazini | Ndiyo, mbwa wangu anaumwa"),
];

/// A yes and then something else in one breath is none yet: for a new time, a move and a
/// cancellation. In the next turn it takes the yes back. Asked again, a clear yes is
/// enough.
#[test]
fn a_yes_with_something_else_after_it_is_none_yet() {
    let (at, from) = (on(2027, 1, 4, 10, 0), on(2027, 1, 8, 15, 0));
    let mut wrong = Vec::new();
    for (code, text) in EVERY {
        let r = row(text);
        let Some((_, hedges)) = HEDGES.iter().find(|(c, _)| c == code) else {
            wrong.push(format!("{code} has none"));
            continue;
        };
        for lang in [None, lang(code), Some(Lang::En)] {
            for (n, said) in hedges.split(" | ").enumerate() {
                let mut check = |want: bool, got: bool, what: &str| {
                    if want != got {
                        wrong.push(format!("{code} {lang:?} {what}, not {want}: {said}"));
                    }
                };
                let set = |lines: &[&str]| time_agreed(&talk(lines), at, None, &[], &[], lang);
                // Thai has no comma and no full stop: after the polite word it is a sentence of
                // its own.
                if (*code, n) == ("th", 2) {
                    check(true, set(&[r[0], said]), "sets");
                    continue;
                }
                check(false, set(&[r[0], said]), "sets");
                // Asking somebody first is no yes however often it is said; what nobody listed
                // does not stand against a second yes.
                check(n == 2, set(&[r[0], said, r[0], said]), "sets the second time");
                check(false, time_agreed(&talk(&[r[0], said]), at, Some(from), &[], &[from], lang), "moves");
                check(false, cancel_agreed(&talk(&["", r[8], r[7], said]), at, lang), "cancels");
                if let Some((yes, rest)) = said.split_once([',', '،', '፣', '၊']).or_else(|| said.split_once(' ')).filter(|(yes, _)| !yes.contains(' ')) {
                    check(false, set(&[r[0], yes, "Mm.", rest]), "sets, cut in two");
                    // In a sentence of its own what nobody listed is another matter.
                    check(n == 2, set(&[r[0], &format!("{yes}! {rest}!")]), "sets, and another sentence");
                    if n < 2 {
                        check(false, set(&[r[0], yes, "OK, Sam.", rest]), "sets, and then that");
                    }
                }
                check(true, set(&[r[0], said, r[0], r[1]]), "asked again");
                check(true, set(&[r[0], r[1], r[0], &format!("{}. Xyzzy plugh qwerty.", r[1])]), "the second yes");
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(150)]);
}

/// A yes, and then what it costs, where to park, who they are or why: at once, as callers say
/// it. Not with the owner still to agree, "not yet", or somebody to ask.
#[test]
fn what_they_go_on_to_is_another_matter() {
    use crate::agreed::{objects_elsewhere, time_agreed_elsewhere};
    let at = on(2027, 1, 4, 10, 0);
    let core = [
        ("zh-TW", Lang::ZhTw, "請問是1月4號星期一上午10點嗎？"), ("zh-CN", Lang::ZhCn, "请问是1月4号星期一上午10点吗？"), ("en", Lang::En, "Just to confirm, that's Monday, January 4, at 10:00 am, right?"), ("ja", Lang::Ja, "1月4日月曜日の午前10時でよろしいでしょうか。"), ("ko", Lang::Ko, "1월 4일 월요일 오전 10시 맞으세요?"),
        ("es", Lang::Es, "Entonces el lunes 4 de enero a las diez de la mañana, ¿verdad?"), ("fr", Lang::Fr, "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?"), ("de", Lang::De, "Also Montag, der 4. Januar um zehn Uhr, richtig?"), ("pt", Lang::Pt, "Então segunda-feira, 4 de janeiro, às dez da manhã, certo?"),
    ];
    let mut wrong = Vec::new();
    for (want, code, said) in [
        (true, "zh-TW", "對對對。就是那天早上。那就麻煩你幫我看一下時間囉。謝謝你。"), (true, "zh-TW", "對，沒錯。那個我想問一下你們那邊好停車嗎？"), (true, "zh-TW", "嗯對，禮拜一十點。那費用大概怎麼算？可以刷卡嗎？"), (true, "zh-CN", "对，就这个时间。我开车过去，那边有停车位吗？"), (true, "en", "Yes, that's perfect. Do I need to pay a deposit now? Can I pay by card, or maybe in cash?"),
        (true, "en", "Yes, that works great. My back has been killing me all week. Thank you."), (true, "en", "Yes, that's perfect. Before we finish, I have to ask. Are you a real person?"), (true, "ja", "はい、大丈夫です。車で行くんですけど。近くに停められるところはありますか？"), (true, "ko", "네, 맞습니다. 비용은 얼마나 드나요? 카드도 되나요?"), (true, "es", "Exacto, el lunes a las diez. Salgo del trabajo a las nueve. Muchas gracias."),
        (true, "fr", "Oui, c'est parfait. Est-ce qu'il y a un parking à côté ?"), (true, "de", "Ja, Montag, der 4. Januar um zehn Uhr. Ich wollte noch fragen, wird eine Anzahlung fällig? Muss ich vielleicht jetzt schon zahlen?"), (true, "pt", "Sim, está ótimo. Tem estacionamento aí perto?"), (true, "it", "Sì, va benissimo. C'è un parcheggio lì vicino?"), (true, "nl", "Ja, dat klopt. Kan ik bij jullie voor de deur parkeren?"), (true, "pl", "Tak, zgadza się. Ile to będzie kosztować?"),
        (true, "ru", "Да, да, всё верно. Хотела узнать насчёт предоплаты. Можно оплатить при получении?"), (true, "cs", "Přesně tak. A ještě se chci zeptat, jak je to s tou zálohou?"), (true, "tr", "Evet, doğru. Orada park yeri var mı?"), (true, "hi", "जी हाँ, बिल्कुल ठीक है। वहाँ पार्किंग है क्या?"), (true, "vi", "Dạ đúng rồi. Bên mình có chỗ đậu xe không ạ?"), (true, "th", "ใช่ค่ะ มีที่จอดรถไหมคะ"), (true, "el", "Ναι, σωστά. Πόσο κοστίζει;"),
        (false, "zh-TW", "對，不過我晚點再跟你講定。"), (false, "zh-TW", "係呀係呀，我睇下嗰陣再覆實你確實嘅時間啦。"), (false, "zh-CN", "行。我再跟你确认呗。到时候跟你确认呗。"), (false, "en", "Yes, exactly. Is that definitely confirmed now, or does the boss still have to agree?"), (false, "en", "Right, right. I'm only asking for now."), (false, "en", "Okay, but my husband has the car on Mondays."), (false, "de", "Genau, richtig. Ist das jetzt schon fix oder muss da erst der Chef zustimmen?"), (false, "es", "Sí, pero todavía no me la reserve."),
        (false, "fr", "D'accord, j'en parle à mon mari et je vous rappelle."), (false, "ko", "네, 근데 아직 예약은 하지 말아 주세요."), (false, "pl", "Dokładnie tak. Czy to jest na pewno zaklepane, czy szef musi jeszcze klepnąć ten termin?"), (false, "bn", "হ্যাঁ, ঠিক বলেছেন। তবে আমি পরে আরেকবার ফোন করে কনফার্ম করে দেবানি।"), (false, "tr", "Evet ama henüz ayırtmayın."), (false, "tr", "Herhalde olur."), (false, "id", "Sepertinya bisa."), (false, "hu", "Valószínűleg jó lesz."), (false, "ro", "Probabil merge."), (false, "fi", "Varmaan käy."), (false, "zh-TW", "好。現在還說不準，晚點回你。"), (false, "zh-TW", "好。應該可以吧。"), (false, "en", "Yes. Should be alright, I guess."), (false, "es", "Sí. Supongo que sí."), (false, "de", "Ja. Müsste eigentlich gehen."), (false, "ru", "Да, но пока не записывайте."),
    ] {
        let (l, q) = core.iter().find(|(c, ..)| *c == code).map_or_else(|| (lang(code), row(EVERY.iter().find(|(c, _)| *c == code).unwrap().1)[0]), |(_, l, q)| (Some(*l), *q));
        let t = talk(&[q, said]);
        let got = (crate::agreed::time_agreed(&t, at, None, true, &[], &[], l) && !objects_elsewhere(&t, at, &[], l)) || time_agreed_elsewhere(&t, at, None, &[], &[], l);
        if got != want {
            wrong.push(format!("{code}, not {want}: {said}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// The AI speaks English and they answer with a word of their own.
#[test]
fn a_yes_of_another_language_to_an_english_question_counts() {
    let at = on(2027, 1, 4, 10, 0);
    let asks = "Monday, January 4, at 10:00 am, correct?";
    let agreed = |said: &str, lang: Option<Lang>| crate::agreed::time_agreed_elsewhere(&talk(&[asks, said]), at, None, &[], &[], lang);
    let mut wrong = Vec::new();
    for said in ["نعم.", "Да.", "Evet.", "Ναι.", "כן.", "हाँ।", "Tak, oczywiście.", "Igen.", "Kyllä.", "ใช่ค่ะ", "Vâng.", "Ndiyo.", "Taip."] {
        if !agreed(said, None) {
            wrong.push(format!("not a yes: {said}"));
        }
    }
    // "Tak" is no in Malay and thanks in Danish; who speaks Polish means yes.
    if !agreed("Tak.", lang("pl")) || agreed("Tak.", None) || agreed("Tak.", lang("ms")) {
        wrong.push("tak".into());
    }
    for said in ["لا.", "Нет.", "Hayır.", "ایه؟", "إيه؟", "Да?", "Спасибо.", "Alex.", "Mm.", "Да, я поговорю с женой.", "Evet, eşimle konuşayım önce.", "نعم، خليني أستشير أهلي.", "Ano?"] {
        if agreed(said, None) {
            wrong.push(format!("a yes: {said}"));
        }
    }
    assert!(!crate::agreed::time_agreed_elsewhere(&talk(&[asks, "Да.", "mm", "Alex must check first."]), at, None, &[], &[], None));
    assert!(!crate::agreed::time_agreed_elsewhere(&talk(&[asks, "Да."]), at + chrono::Duration::hours(1), None, &[], &[], None));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Words that look like a yes and are none.
#[test]
fn what_only_looks_like_a_yes_is_none() {
    let at = on(2027, 1, 4, 10, 0);
    let mut wrong = Vec::new();
    for (code, said) in [
        ("bg", "Искам да питам жена си първо."), ("bg", "Да, обаче първо с жена ми."), ("el", "Έγινε κάποιο λάθος."), ("ar", "إيه؟"), ("ar", "ايه"), ("ar", "إيه"), ("ms", "Ya, tak payah."), ("tr", "Tamam değil."), ("id", "Ya, saya konfirmasi ke istri dulu."),
    ] {
        let r = row(EVERY.iter().find(|(c, _)| *c == code).unwrap().1);
        for lang in [None, lang(code)] {
            if time_agreed(&talk(&[r[0], said]), at, None, &[], &[], lang) {
                wrong.push(format!("{code}: {said}"));
            }
        }
    }
    for (code, said) in [("el", "Έγινε, ευχαριστώ."), ("ar", "إيه نعم."), ("ar", "إيه، تمام."), ("ru", "Да, спасибо большое за помощь."), ("lt", "Taip, viskas teisingai. Dėkoju už pagalbą. Ačiū, viso gero."), ("tr", "Evet, çok teşekkür ederim, görüşmek üzere.")] {
        let r = row(EVERY.iter().find(|(c, _)| *c == code).unwrap().1);
        if !time_agreed(&talk(&[r[0], said]), at, None, &[], &[], None) {
            wrong.push(format!("not a yes, {code}: {said}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
/// The core languages are none of these, whatever words they share with one: what is a yes
/// in them is read where it always was.
#[test]
fn a_call_in_a_core_language_is_left_alone() {
    let mut wrong = Vec::new();
    for lines in [
        ["Hello, this is Sam's AI assistant. What can I pass on for you?", "Hi, I'd like to come in on Monday at ten for a haircut, if that's open. My name is Alex, and it's for me and my daughter.", "Just to confirm, you would like Monday, January 4, 10:00 am, correct?", "Yes, please. If anything comes up I'll call you. Otherwise see you then, and have a good one."],
        ["Hola, soy el asistente de Sam. ¿Qué le digo?", "Buenos días, quería una cita el lunes a las diez para mí y para mi hija, si puede ser. Me llamo Juan.", "Entonces, el lunes 4 de enero a las diez de la mañana, ¿verdad?", "Sí, perfecto, muchas gracias. Si pasa algo le llamo. Hasta luego."],
        ["Bonjour, je suis l'assistant de Sam. Que puis-je lui transmettre ?", "Bonjour, je voudrais un rendez-vous lundi à dix heures pour une coupe, et pour ma fille aussi. C'est Claire.", "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?", "Oui, c'est parfait, merci beaucoup. S'il y a un problème je vous rappelle. Bonne journée !"],
        ["Guten Tag, ich bin der Assistent von Sam. Was darf ich ausrichten?", "Guten Tag, ich hätte gern am Montag um zehn einen Termin für mich und meine Tochter. Max ist mein Name.", "Also Montag, der 4. Januar um zehn Uhr, richtig?", "Ja, genau, vielen Dank. Wenn noch etwas ist, melde ich mich. Auf Wiederhören."],
        ["Olá, sou o assistente do Sam. O que posso transmitir?", "Bom dia, queria marcar na segunda às dez para mim e para a minha filha. É a Ana.", "Então segunda-feira, 4 de janeiro, às dez da manhã, certo?", "Sim, perfeito, muito obrigada. Se acontecer alguma coisa eu ligo. Tchau."],
        ["喂，您好，我是 Sam 的 AI 助理。", "我想約禮拜一早上十點剪頭髮，OK 嗎？", "請問是要約1月4號星期一上午10點嗎？", "對，沒錯，謝謝，bye bye。"],
        ["もしもし、Sam の AI アシスタントです。", "月曜の十時に予約したいんですが。", "1月4日月曜日の午前10時でよろしいでしょうか。", "はい、お願いします。"],
        ["안녕하세요, Sam의 AI 비서입니다.", "월요일 열 시에 예약하고 싶어요.", "1월 4일 월요일 오전 10시 맞으세요?", "네, 맞아요. 감사합니다."],
    ] {
        let found: Vec<&str> = tongues_of(&text_of(&talk(&lines)), Some(Lang::En)).iter().map(|t| t.code).collect();
        if !found.is_empty() {
            wrong.push(format!("{found:?}: {}", lines[1]));
        }
        if objects(&talk(&lines), on(2027, 1, 4, 10, 0), &[], Some(Lang::En)) {
            wrong.push(format!("objects: {}", lines[3]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A language nobody listed: the time said back is a yes there too, and nothing else is.
#[test]
fn in_a_language_nobody_listed_the_time_said_back_is_a_yes() {
    let at = on(2027, 1, 4, 10, 30);
    // Zulu, Uzbek, Hawaiian.
    for (asks, back, others) in [
        ("NgoMsombuluko, 4 Januwari, ngo-10:30 ekuseni?", "NgoMsombuluko ngo-10:30 ekuseni", ["Angikwazi ngo-10:30", "NguSipho", "Ngiyabonga"]),
        ("Demak, dushanba, 4 yanvar, soat 10:30 da?", "Dushanba, soat 10:30 da", ["Soat 10:30 da bandman", "Alisher", "Rahmat"]),
        ("Pōʻakahi, Ianuali 4, hola 10:30?", "Pōʻakahi, hola 10:30", ["Hana au i ka hola 10:30 kakahiaka", "Keola", "Mahalo"]),
    ] {
        for lang in [None, Some(Lang::En)] {
            assert!(time_agreed(&talk(&[asks, back]), at, None, &[], &[], lang), "{back}");
            assert!(!time_agreed(&talk(&[asks, back]), at + chrono::Duration::hours(1), None, &[], &[], lang), "{back}");
            for said in others {
                assert!(!time_agreed(&talk(&[asks, said]), at, None, &[], &[], lang), "{said}");
            }
        }
    }
}

/// Half past, a quarter, and clocks that begin at six.
#[test]
fn hours_are_read_the_way_they_are_said() {
    let day = |h, m| on(2027, 1, 4, h, m);
    let mut wrong = Vec::new();
    for (code, said, at) in [
        ("ar", "الاثنين الساعة عشرة ونص الصبح", day(10, 30)), ("ar", "الاثنين الساعة ثلاثة وربع العصر", day(15, 15)), ("ar", "الاثنين الساعة أربعة إلا ربع العصر", day(15, 45)), ("ur", "پیر صبح ساڑھے دس بجے", day(10, 30)), ("ur", "پیر دوپہر ڈھائی بجے", day(14, 30)),
        ("hi", "सोमवार सुबह साढ़े दस बजे", day(10, 30)), ("hi", "सोमवार दोपहर डेढ़ बजे", day(13, 30)), ("bn", "সোমবার দুপুর আড়াইটায়", day(14, 30)), ("bn", "সোমবার সকাল সাড়ে দশটায়", day(10, 30)), ("ta", "திங்கட்கிழமை காலை பத்தரை மணிக்கு", day(10, 30)),
        ("te", "సోమవారం ఉదయం పదిన్నరకు", day(10, 30)), ("sv", "måndag klockan halv fyra på eftermiddagen", day(15, 30)), ("nb", "mandag klokken halv fire", day(15, 30)), ("nl", "maandag om half vier 's middags", day(15, 30)), ("hu", "hétfőn délután fél négykor", day(15, 30)),
        ("hu", "hétfőn délután negyed négykor", day(15, 15)), ("cs", "pondělí odpoledne v půl čtvrté", day(15, 30)), ("fi", "maanantaina kello puoli neljä iltapäivällä", day(15, 30)), ("id", "hari Senin jam setengah empat sore", day(15, 30)), ("pl", "poniedziałek o wpół do czwartej po południu", day(15, 30)),
        ("ro", "luni la ora trei și jumătate după amiază", day(15, 30)), ("tr", "pazartesi saat üç buçukta öğleden sonra", day(15, 30)), ("el", "Δευτέρα στις τρεισήμισι το απόγευμα", day(15, 30)), ("sw", "Jumatatu saa tisa na nusu alasiri", day(15, 30)), ("sw", "Jumatatu saa nane mchana", day(14, 0)),
        ("am", "ሰኞ ከሰዓት በኋላ ስምንት ሰዓት", day(14, 0)), ("th", "วันจันทร์ บ่ายสามโมงครึ่ง", day(15, 30)), ("th", "วันจันทร์ สองทุ่ม", day(20, 0)), ("fil", "Lunes alas tres y medya ng hapon", day(15, 30)), ("hy", "երկուշաբթի ժամը 15:30-ին", day(15, 30)), ("ka", "ორშაბათს 15:30-ზე", day(15, 30)),
    ] {
        let t = TONGUES.iter().find(|t| t.code == code).unwrap();
        let times = t.times(&t.sentences(said));
        if !times.names(at, &[at]) {
            wrong.push(format!("{code} not {at}: {said} {times:?}"));
        }
        for other in [-60, -30, 30, 60] {
            let other = at + chrono::Duration::minutes(other);
            if times.names(other, &[other]) {
                wrong.push(format!("{code} {other} too: {said}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The AI says that it is done: said so in every language, and not when it only asks or
/// passes it on.
#[test]
fn what_the_ai_says_is_done_is_heard_in_every_language() {
    let mut wrong = Vec::new();
    let mut check = |want: bool, moved: bool, said: &str| {
        for lang in [None, Some(Lang::En)] {
            if told_done(&talk(&[said, "OK"]), moved, lang) != want {
                wrong.push(format!("not {want}: {said}"));
            }
        }
    };
    check(true, false, "جی ٹھیک ہے، میں نے آپ کا جمعرات 7 جنوری کا وقت منسوخ کر دیا ہے۔ اللہ حافظ۔");
    check(false, false, "জি আচ্ছা, আমি আপনার অনুরোধ অনুযায়ী রবিবার জানুয়ারির ৩ তারিখের ১১টার বুকিংটি বাতিল করার বিষয়টি স্যামকে জানিয়ে দিচ্ছি।");
    for said in [
        "تم إلغاء موعدك، مع السلامة.", "قرارتون لغو شد، خداحافظ.", "התור שלך בוטל, תודה רבה.", "आपकी बुकिंग रद्द कर दी है, धन्यवाद।", "Aapki booking cancel kar di hai, shukriya.", "আপনার বুকিং বাতিল করে দিয়েছি, ধন্যবাদ।", "உங்க புக்கிங் ரத்து செய்யப்பட்டது, நன்றி.", "మీ బుకింగ్ రద్దు చేశాను, ధన్యవాదాలు.",
        "Запись отменена, спасибо, до свидания.", "Ваш запис скасовано, дякую.", "Το ραντεβού ακυρώθηκε, ευχαριστώ.", "თქვენი ჯავშანი გაუქმებულია, მადლობა.", "Ձեր գրանցումը չեղարկված է, շնորհակալություն։", "ቀጠሮዎ ተሰርዟል፣ አመሰግናለሁ።", "ຍົກເລີກໃຫ້ແລ້ວເຈົ້າ ຂອບໃຈ", "បានលុបចោលហើយ អរគុណ", "ချိန်းဆိုမှုကို ပယ်ဖျက်ပြီးပါပြီ၊ ကျေးဇူးတင်ပါတယ်။",
        "Ho annullato l'appuntamento, grazie e arrivederci.", "Wizyta została odwołana, dziękuję bardzo.", "Termín je zrušen, děkuji moc.", "Randevunuzu iptal ettim, teşekkürler, görüşürüz.", "Tiden är avbokad, tack så mycket.", "Varaus on peruttu, kiitos paljon.", "Miadi yako imeghairiwa, asante sana, kwaheri.",
    ] {
        check(true, false, said);
        check(false, false, &format!("{said}?").replace(['.', '।', '։', '።', '။'], ""));
    }
    for said in ["تم تغيير موعدك، شكرا.", "आपकी बुकिंग बदल दी है, धन्यवाद।", "Запись перенесена, спасибо, до свидания.", "Wizyta została przełożona, dziękuję bardzo.", "Randevunuzu değiştirdim, teşekkürler, görüşürüz."] {
        check(true, true, said);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_day_without_an_hour_is_known_as_that() {
    let at = on(2027, 1, 1, 10, 0);
    for said in ["سلام، وقت بخیر. یه شلوار آورده بودم برای تغییرات. می‌خواستم ببینم جمعه اول ژانویه تشریف دارید که بیام برای پرو؟ جمعه باز هستین؟", "Добрый день, можно записаться на пятницу?", "Buongiorno, siete aperti venerdì 1 gennaio?", "Merhaba, cuma günü açık mısınız?"] {
        assert_eq!(day_without_hour(said, at, None), Some(true), "{said}");
    }
    let four = "بغيت هذا الاثنين الجاي، إن شاء الله، مع الربعة دالعشية، واش ممكن؟";
    assert_ne!(day_without_hour(four, on(2027, 1, 4, 16, 0), lang("ar")), Some(true), "{four}");
    for said in ["سلام، جمعه اول ژانویه ساعت ده صبح باز هستین؟", "Добрый день, можно записаться на пятницу в десять?", "Buongiorno, siete aperti venerdì 1 gennaio alle dieci?", "Merhaba, cuma günü saat onda açık mısınız?", "Добрый день, можно записаться на пятницу утром?", "Добрый день, можно записаться?"] {
        assert_ne!(day_without_hour(said, at, None), Some(true), "{said}");
    }
}

/// Once the model says that they agreed ([`crate::agreed::at_once`]): a yes at the beginning
/// is one in every language, whatever nobody listed goes with it. Somebody to ask first, a no,
/// a doubt and another day still stand against it, in the same breath and after it.
#[test]
fn a_claimed_yes_is_held_up_by_what_is_known_only() {
    use crate::agreed::at_once::{self, Claim};
    let at = on(2027, 1, 4, 10, 0);
    let mut wrong = Vec::new();
    for (code, text) in EVERY {
        let r = row(text);
        let hedges: Vec<&str> = HEDGES.iter().find(|(c, _)| c == code).map(|(_, h)| h.split(" | ").collect()).unwrap_or_default();
        for lang in [None, lang(code), Some(Lang::En)] {
            let mut check = |want: bool, got: bool, said: &str| {
                if want != got {
                    wrong.push(format!("{code} {lang:?}, not {want}: {said}"));
                }
            };
            let set = |said: &str| at_once::time_agreed(&talk(&[r[0], said]), &Claim { at, from: None, checked: true, others: &[at], theirs: &[], lang });
            check(true, set(r[1]), r[1]);
            check(true, set(r[2]), r[2]);
            for said in &r[3..7] {
                check(false, set(said), said);
                check(false, set(&format!("{}. {said}.", r[1])) && *said != r[6], &format!("{}. {said}.", r[1]));
            }
            for (n, said) in hedges.iter().enumerate() {
                check(n == 2, set(said), said);
                if let Some((yes, rest)) = said.split_once([',', '،', '፣', '၊']) {
                    check(n == 2, set(&format!("{yes}! {rest}!")), &format!("{yes}! {rest}!"));
                }
            }
            let off = |said: &str| at_once::cancel_agreed(&talk(&["", r[8], r[7], said]), at, &[at], lang);
            check(true, off(r[8]), r[8]);
            check(false, off(r[9]), r[9]);
            for said in hedges.iter().take(2) {
                check(false, off(said), &format!("cancels: {said}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(150)]);
}
