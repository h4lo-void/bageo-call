// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What people say beside a yes, in the languages of [`super::words`] and written the same
//! way. The core languages have it in [`super::super::shape`].
//!
//! - `small`: a small request (send me a message, the address, a reminder, note it down),
//!   and whom they bring. A clause with one may have one word nobody listed.
//! - `come`: they will be there, early or on time. That answers "at ten, right?" by itself.

pub(super) const ASIDES: &[(&str, &str)] = &[
    ("ar", "small: هتصل, هتصل بكرة, تاني, رسالة, رساله, مسج, واتساب, العنوان, عنوان, اللوكيشن, تذكير, ابعث, ابعثلي, ابعتلي, ارسل, أرسل, أرسلي, ارسلي, ارسل لي, ذكرني, ذكروني, سجل, سجلني, اكتب, زوجتي, زوجي, بنتي, ابني, أولادي, صديقي, مع, باسمي, وابعث, وابعثلي, وارسل, وأرسل
come: بجي, بكون موجود, بكون هناك, راح أجي, راح اجي, راح أكون, بوصل, أوصل, سأكون, سآتي, سأحضر, سأصل, جاي, هاجي, هكون, هوصل
small: بدري, أبكر, قبلها, في الموعد, على الموعد, دقائق"),
    ("fa", "small: پیام, پیامک, اس ام اس, آدرس, یادآوری, بفرستید, بفرستین, بفرست, ارسال, یادداشت, بنویسید, خانمم, همسرم, دخترم, پسرم, بچه ها, دوستم, به اسم من, واتساپ
come: میام, می‌آیم, میایم, میرسم, می‌رسم, اونجا هستم, اونجام, خواهم بود, خدمت میرسم
small: زودتر, سر وقت, به موقع, حضور دارم"),
    ("ur", "small: میسج, پیغام, ایس ایم ایس, پتہ, ایڈریس, یاد دہانی, بھیج, بھیجیں, بھیج دیں, لکھ, لکھ لیں, نوٹ, بیوی, شوہر, بیٹی, بیٹا, بچے, دوست, ساتھ, میرے نام, واٹس ایپ, کہ, ہو گیا, ہو جائے, تاکہ, تسلی
come: آؤں گا, آؤں گی, آ جاؤں گا, آ جاؤں گی, آتا ہوں, آتی ہوں, پہنچ جاؤں گا, پہنچ جاؤں گی, پہنچوں گا, پہنچوں گی
small: جلدی, وقت پر, پہلے آ"),
    ("ps", "small: پیغام, مسیج, پته, یادونه, راولېږه, راولیږه, راواستوه, ولیکه, مېرمن, زوی, لور, ملګری, سره, زما په نوم
come: راځم, درځم, راشم, درشم, هلته به یم, رسېږم, در رسېږم
small: وختي, پر وخت"),
    ("sd", "small: نياپو, ميسيج, پتو, ياد, موڪليو, موڪلي, لکو, زال, مڙس, ڌيء, پٽ, دوست, ساڻ, سان, منهنجي نالي
come: ايندس, ايندس مان, اچان ٿو, اچان ٿي, پهچندس, پهچي ويندس
small: جلدي, وقت تي"),
    ("he", "small: הודעה, הודעת, סמס, מסרון, ווטסאפ, וואטסאפ, כתובת, הכתובת, תזכורת, תשלח, תשלחי, תשלחו, שלחו, שלח, שלחי, ותשלח, ותשלחי, ותשלחו, תרשום, תרשמי, תזכירו, תזכיר, אשתי, בעלי, הבת, הבן, הילדים, חבר, חברה, עם, על שמי
come: אגיע, מגיע, מגיעה, נגיע, אבוא, אהיה שם, נהיה שם
small: מוקדם, לפני הזמן, בזמן, דקות"),
    ("hi", "small: मैसेज, मेसेज, संदेश, एसएमएस, व्हाट्सएप, पता, एड्रेस, रिमाइंडर, याद, भेज, भेजिए, भेजिएगा, भेज दीजिए, लिख, लिख लीजिए, नोट, पत्नी, पति, बेटी, बेटा, बेटे, बच्चे, दोस्त, साथ, के साथ, मेरे नाम
come: आऊँगा, आऊंगा, आऊँगी, आऊंगी, आ जाऊँगा, आ जाऊंगा, आ जाऊँगी, आ जाऊंगी, आता हूँ, आती हूँ, पहुँच जाऊँगा, पहुंच जाऊंगा, पहुँच जाऊँगी, पहुंच जाऊंगी
small: जल्दी, समय पर, टाइम पर, पहले आ, पहले पहुँच"),
    ("hi-latn", "small: message, msg, sms, whatsapp, address, reminder, bhej, bhejna, bhejiye, bhej dijiye, bhej do, likh, note, patni, wife, pati, husband, beti, beta, bachche, dost, saath, ke saath, mere naam, send, remind
come: aaunga, aaungi, aa jaunga, aa jaungi, aata hoon, aati hoon, pahunch jaunga, pahunch jaungi, pohunch
small: jaldi, time par, time pe, early, i'll be there"),
    ("mr", "small: मेसेज, मॅसेज, संदेश, एसएमएस, व्हॉट्सअॅप, पत्ता, रिमाइंडर, आठवण, पाठवा, पाठव, लिहा, लिहून, नोंद, बायको, नवरा, मुलगी, मुलगा, मुलं, मित्र, सोबत, माझ्या नावाने
come: येईन, येतो, येते, येऊ, पोहोचेन, पोहोचतो, पोहोचते
small: लवकर, वेळेवर, हजर"),
    ("ne", "small: मेसेज, म्यासेज, सन्देश, एसएमएस, ठेगाना, रिमाइन्डर, सम्झना, पठाउनु*, पठाइदिनु*, लेख्नु*, टिप्नु*, श्रीमती, श्रीमान, छोरी, छोरा, साथी, सँग, मेरो नाममा
come: आउँछु, आउनेछु, आइपुग्छु, पुग्छु, पुग्नेछु
small: चाँडै, छिटो, समयमै"),
    ("bn", "small: মেসেজ, এসএমএস, বার্তা, হোয়াটসঅ্যাপ, ঠিকানা, রিমাইন্ডার, পাঠান, পাঠাবেন, পাঠিয়ে, পাঠিয়ে দিন, পাঠিয়ে দেবেন, লিখে, লিখুন, নোট, স্ত্রী, স্বামী, মেয়ে, ছেলে, বাচ্চা, বন্ধু, সাথে, সঙ্গে, আমার নামে
come: আসব, আসবো, আসছি, পৌঁছে যাব, পৌঁছে যাবো, পৌঁছাব, থাকব, থাকবো
small: তাড়াতাড়ি, সময়মতো, আগেই"),
    ("pa", "small: ਮੈਸੇਜ, ਸੁਨੇਹਾ, ਐਸਐਮਐਸ, ਪਤਾ ਭੇਜ, ਐਡਰੈੱਸ, ਯਾਦ, ਭੇਜ, ਭੇਜੋ, ਭੇਜ ਦਿਓ, ਲਿਖ, ਨੋਟ, ਪਤਨੀ, ਪਤੀ, ਧੀ, ਪੁੱਤ, ਬੱਚੇ, ਦੋਸਤ, ਨਾਲ, ਮੇਰੇ ਨਾਂ
come: ਆਵਾਂਗਾ, ਆਵਾਂਗੀ, ਆ ਜਾਵਾਂਗਾ, ਆ ਜਾਵਾਂਗੀ, ਪਹੁੰਚ ਜਾਵਾਂਗਾ, ਪਹੁੰਚ ਜਾਵਾਂਗੀ
small: ਜਲਦੀ, ਸਮੇਂ ਸਿਰ, ਟਾਈਮ ਤੇ"),
    ("gu", "small: મેસેજ, સંદેશ, એસએમએસ, સરનામું, એડ્રેસ, રિમાઇન્ડર, યાદ, મોકલો, મોકલજો, મોકલી, લખો, લખી, નોંધ, પત્ની, પતિ, દીકરી, દીકરો, બાળકો, મિત્ર, સાથે, મારા નામે
come: આવીશ, આવું છું, આવી જઈશ, પહોંચી જઈશ, પહોંચીશ
small: વહેલો, વહેલી, વહેલા, સમયસર"),
    ("or", "small: ମେସେଜ, ବାର୍ତ୍ତା, ଏସଏମଏସ, ଠିକଣା, ମନେ, ପଠାନ୍ତୁ, ପଠାଇ, ଲେଖନ୍ତୁ, ଲେଖି, ସ୍ତ୍ରୀ, ସ୍ୱାମୀ, ଝିଅ, ପୁଅ, ସାଙ୍ଗ, ସହିତ, ମୋ ନାଁରେ
come: ଆସିବି, ଆସୁଛି, ପହଞ୍ଚିବି, ପହଞ୍ଚିଯିବି
small: ଶୀଘ୍ର, ସମୟରେ"),
    ("ta", "small: மெசேஜ், செய்தி, எஸ்எம்எஸ், வாட்ஸ்அப், முகவரி, அட்ரஸ், நினைவூட்டல், ஞாபக*, அனுப்பு*, அனுப்பி*, எழுதி*, குறிச்சு*, மனைவி*, கணவர்*, மகள்*, மகன்*, பிள்ளைகள்*, நண்பர்*, கூட, என் பேர்ல
come: வர்றேன், வரேன், வருகிறேன், வருவேன், வந்துடுவேன், வந்துடறேன், வந்துவிடுவேன்
small: சீக்கிரம், சீக்கிரமா, நேரத்துக்கு, முன்னாடியே"),
    ("te", "small: మెసేజ్, సందేశం, ఎస్ఎంఎస్, వాట్సాప్, అడ్రస్, చిరునామా, రిమైండర్, గుర్తు, పంపండి, పంపించండి, పంపిం*, రాసి*, రాయండి, నోట్, భార్య*, భర్త*, కూతురు*, కొడుకు*, పిల్లలు*, స్నేహితు*, తో, నా పేరు*
come: వస్తాను, వస్తా, వచ్చేస్తాను, వచ్చేస్తా, ఉంటాను, చేరుకుంటాను
small: త్వరగా, సమయానికి, ముందే"),
    ("kn", "small: ಮೆಸೇಜ್, ಸಂದೇಶ, ಎಸ್ಎಂಎಸ್, ವಾಟ್ಸಾಪ್, ವಿಳಾಸ, ಅಡ್ರೆಸ್, ನೆನಪಿ*, ಕಳಿಸಿ, ಕಳುಹಿಸಿ, ಬರೆದು*, ಬರೆಯಿರಿ, ನೋಟ್, ಹೆಂಡತಿ*, ಗಂಡ*, ಮಗಳು*, ಮಗ*, ಮಕ್ಕಳು*, ಸ್ನೇಹಿತ*, ಜೊತೆ, ನನ್ನ ಹೆಸರಲ್ಲಿ
come: ಬರ್ತೀನಿ, ಬರುತ್ತೇನೆ, ಬಂದುಬಿಡ್ತೀನಿ, ಇರ್ತೀನಿ, ಇರುತ್ತೇನೆ, ತಲುಪುತ್ತೇನೆ
small: ಬೇಗ, ಸಮಯಕ್ಕೆ ಸರಿಯಾಗಿ, ಮುಂಚೆ"),
    ("ml", "small: മെസേജ്, സന്ദേശം, എസ്എംഎസ്, വാട്സാപ്പ്, വിലാസം, അഡ്രസ്, ഓർമ്മി*, അയക്കൂ, അയക്കണം, അയച്ചു*, അയച്ചേക്കൂ, എഴുതി*, നോട്ട്, ഭാര്യ*, ഭർത്താവ്*, മകൾ*, മകൻ*, കുട്ടികൾ*, സുഹൃത്ത്*, കൂടെ, എന്റെ പേരിൽ
come: വരാം, വരും, വന്നേക്കാം, എത്താം, എത്തും, ഉണ്ടാകും, ഉണ്ടാവും
small: നേരത്തെ, കൃത്യസമയത്ത്"),
    ("si", "small: මැසේජ්*, පණිවිඩය*, පණිවුඩය*, එස්එම්එස්, ලිපිනය, ඇඩ්‍රස්*, මතක්*, එවන්න, එවලා, යවන්න, ලියලා, ලියාගන්න, නෝනා, මහත්තයා, දුව, පුතා, ළමයි, යාළුවා, එක්ක, මගේ නමට
come: එන්නම්, එනවා, ඉන්නම්, ඇවිත්
small: කලින්ම, වේලාසනින්, වෙලාවටම"),
    ("ru", "small: сообщение*, смс, смску, ватсап*, вотсап*, адрес, напоминание, пришлите, отправьте, скиньте, пришли, скинь, напишите, напомните, запишите, жена, женой, жены, муж, мужем, мужа, дочка, дочь, дочкой, дочерью, сын, сыном, сына, дети, детьми, друг, другом, подруга, подругой, с, со, на мое имя, на имя
come: приду, придем, подойду, подъеду, приеду, приедем, буду, будем, буду там, буду вовремя
small: пораньше, раньше, заранее, вовремя, без опозданий"),
    ("uk", "small: повідомлення, смс, есемес*, вайбер, адресу, адреса, нагадування, надішліть, пришліть, скиньте, відправте, напишіть, нагадайте, запишіть, дружина, дружиною, чоловік, чоловіком, донька, донькою, син, сином, діти, дітьми, друг, другом, подруга, з, зі, на моє ім'я
come: прийду, прийдемо, підійду, під'їду, приїду, буду, будемо, буду там
small: раніше, заздалегідь, вчасно"),
    ("be", "small: паведамленне, смс, адрас, напамін*, дашліце, прышліце, адпраўце, напішыце, нагадайце, запішыце, жонка, жонкай, муж, мужам, дачка, дачкой, сын, сынам, дзеці, сябар, з, са, на маё імя
come: прыйду, прыйдзем, падыду, прыеду, буду, будзем
small: раней, загадзя, своечасова"),
    ("bg", "small: съобщение, смс, есемес, вайбър, адреса, адрес, напомняне, изпратете, пратете, прати, напишете, напомнете, запишете, жена, мъж, дъщеря, син, деца, приятел, приятелка, с, със, на мое име
come: ще дойда, ще бъда там, ще бъда, идвам, пристигам
small: по рано, по-рано, навреме, точно навреме"),
    ("mk", "small: порака, смс, вајбер, адреса, потсетник, пратете, испратете, напишете, потсетете, запишете, жена, маж, ќерка, син, деца, пријател, со, на мое име
come: ќе дојдам, ќе бидам таму, ќе бидам, доаѓам, пристигнувам
small: порано, навреме"),
    ("sr", "small: порук*, смс, вајбер, адрес*, подсетник, пошаљите, пошаљи, напишите, подсетите, запишите, жена, женом, супруга, муж, мужем, ћерка, ћерком, син, сином, деца, децом, пријатељ, са, на моје име
come: доћи ћу, бићу, бићу тамо, стижем, стићи ћу, долазим
small: раније, на време, тачно на време"),
    ("mn", "small: мессеж*, зурвас, хаяг*, сануулга*, илгээ*, явуул*, бичээд, бичиж, тэмдэглэ*, эхнэр*, нөхөр*, охин*, хүү*, хүүхэд*, найз*, хамт, миний нэр*
come: очно, ирнэ, хүрээд очно, байж байя
small: эрт, эртхэн, цагтаа"),
    ("kk", "small: хабарлама*, смс, ватсап*, мекенжай*, еске*, жіберіңіз, жібере салыңыз, жазыңыз, жазып алыңыз, әйелім*, күйеуім*, қызым*, ұлым*, балалар*, досым*, бірге, менің атыма
come: келемін, барамын, боламын, жетемін
small: ертерек, ерте, уақытында"),
    ("el", "small: μήνυμα, sms, viber, διεύθυνση, υπενθύμιση, στείλτε, στείλε, στείλτε μου, γράψτε, σημειώστε, θυμίστε, γυναίκα, άντρας, σύζυγος, κόρη, γιος, γιο, παιδιά, φίλος, φίλη, μαζί, στο όνομά μου, ένα
come: θα έρθω, θα είμαι εκεί, θα είμαι, έρχομαι, θα έρθουμε
small: νωρίτερα, νωρίς, στην ώρα μου, πέντε λεπτά"),
    ("ka", "small: შეტყობინება, მესიჯი, ესემესი, მისამართი, შეხსენება, გამომიგზავნეთ, მომწერეთ, გამოგზავნეთ, ჩაინიშნეთ, შემახსენეთ, ცოლი*, ქმარი*, ქალიშვილი*, შვილი*, ბავშვები*, მეგობარი*, ერთად, ჩემს სახელზე
come: მოვალ, მოვალთ, ვიქნები, მანდ ვიქნები, მოვდივარ
small: ადრე, უფრო ადრე, დროულად, დროზე"),
    ("hy", "small: հաղորդագրություն*, սմս, հասցեն, հասցե, հիշեցում, ուղարկեք, ուղարկեք ինձ, գրեք, հիշեցրեք, կնոջս, կնոջ, ամուսնուս, աղջկաս, տղայիս, երեխաներ*, ընկերոջս, հետ, իմ անունով
come: կգամ, կգանք, կլինեմ, կլինեմ այնտեղ, գալիս եմ
small: շուտ, ավելի շուտ, ժամանակին"),
    ("am", "small: መልዕክት, መልእክት, ኤስኤምኤስ, አድራሻ, አድራሻውን, ማስታወሻ, ላኩልኝ, ላክልኝ, ይላኩልኝ, ይጻፉ, ጻፍልኝ, አስታውሱኝ, ባለቤቴ*, ልጄ*, ልጆቼ*, ጓደኛዬ*, ጋር, በስሜ
come: እገኛለሁ, እደርሳለሁ, እመጣለሁ
small: ቀደም ብዬ, በሰዓቱ, ቶሎ"),
    ("th", "small: โทรมาใหม่, จะโทรมาใหม่, โทรมา, ข้อความ, ส่ง, ส่งข้อความ, ส่งข้อความให้, ส่งมา, ส่งให้, ไลน์, ที่อยู่, โลเคชั่น, แผนที่, เตือน, แจ้งเตือน, จด, จดไว้, บันทึก, ภรรยา, สามี, ลูก, ลูกสาว, ลูกชาย, เพื่อน, กับ, พา, ในชื่อ, ชื่อ
come: จะไป, จะไปถึง, ไปถึง, จะไปก่อน, จะมา, ไปตามนัด
small: ก่อนเวลา, ตรงเวลา, ห้านาที, ถึงก่อน"),
    ("lo", "small: ຂໍ້ຄວາມ, ສົ່ງ, ສົ່ງຂໍ້ຄວາມ, ສົ່ງໃຫ້, ທີ່ຢູ່, ເຕືອນ, ຈົດ, ຈົດໄວ້, ເມຍ, ຜົວ, ລູກ, ລູກສາວ, ລູກຊາຍ, ໝູ່, ກັບ, ພາ, ຊື່
come: ຈະໄປ, ຊິໄປ, ໄປຮອດ, ຈະມາ, ຊິມາ
small: ກ່ອນເວລາ, ຕົງເວລາ, ຫ້ານາທີ"),
    ("km", "small: សារ, ផ្ញើ, ផ្ញើសារ, ផ្ញើមក, អាសយដ្ឋាន, ទីតាំង, រំលឹក, កត់, កត់ត្រា, ប្រពន្ធ, ប្តី, កូន, កូនស្រី, កូនប្រុស, មិត្ត, ជាមួយ, ឈ្មោះ
come: នឹងទៅ, នឹងមក, ទៅដល់, មកដល់
small: មុនម៉ោង, ទាន់ម៉ោង, ទៀងម៉ោង, ប្រាំនាទី"),
    ("my", "small: မက်ဆေ့ခ်ျ, မက်ဆေ့, စာ, စာပို့, ပို့, ပို့ပေးပါ, လိပ်စာ, သတိပေး, မှတ်ထား, မှတ်ထားပေးပါ, မိန်းမ, ယောက်ျား, သမီး, သား, ကလေး, သူငယ်ချင်း, အတူ, နာမည်
come: လာမယ်, လာပါ့မယ်, လာခဲ့ပါ့မယ်, ရောက်မယ်, ရောက်အောင်
small: စောစော, အချိန်မီ, အချိန်မှန်"),
    ("vi", "small: nhắn, nhắn tin, tin nhắn, sms, zalo, địa chỉ, gửi, nhắc, nhắc nhở, ghi, ghi lại, ghi chú, vợ, chồng, con gái, con trai, bé, bạn tôi, bạn em, cùng, dẫn, tên tôi, tên em, giùm, tới, dùm
come: sẽ đến, sẽ tới, em đến, tôi đến, em tới, tôi tới, sẽ qua, em qua, tôi qua, sẽ có mặt, có mặt, đến sớm, tới sớm
small: sớm, đúng giờ, năm phút, phút"),
    ("id", "move: dipindah, dipindahkan, digeser, diganti
small: telepon lagi, saya telepon lagi, ke, pesan, sms, wa, whatsapp, alamat, alamatnya, lokasi, pengingat, kirim, kirimkan, kirimin, ingatkan, catatkan, tulis, istri, suami, anak, teman, sama, dengan, bareng, atas nama
come: saya datang, saya akan datang, saya ke sana, saya sampai, saya hadir, datang
small: lebih awal, lebih cepat, tepat waktu, menit"),
    ("ms", "small: mesej, sms, whatsapp, alamat, lokasi, peringatan, hantar, hantarkan, ingatkan, tulis, isteri, suami, anak, kawan, dengan, sekali, atas nama
come: saya datang, saya akan datang, saya sampai, saya hadir, datang
small: awal, lebih awal, tepat pada masa, minit"),
    ("jv", "small: pesen, sms, wa, alamat, pangeling, kirim, kintun, dikirim, dikintun, tulis, bojo, semah, garwa, anak, lare, kanca, kaliyan, karo, bareng, atas nama
come: kula dugi, kula badhe dugi, aku teka, aku mrono, kula rawuh
small: luwih awal, langkung enggal, tepat wektu, menit"),
    ("fil", "small: mensahe, message, text, i text, itext, address, reminder, paalala, magpadala, padalhan, ipadala, send, i send, isulat, note, asawa, anak, kaibigan, kasama, sa pangalan ko
come: pupunta ako, darating ako, nandiyan ako, nandyan ako, dadating ako, andyan ako
small: maaga, mas maaga, on time, sa oras, minuto"),
    ("ceb", "small: mensahe, message, text, i text, address, reminder, ipadala, padad i, send, isulat, note, asawa, bana, anak, higala, kauban, sa akong ngalan
come: moadto ko, muadto ko, moabot ko, muabot ko, naa ko didto, anha ko
small: sayo, mas sayo, sakto sa oras, minuto"),
    ("it", "small: messaggio, un messaggio, sms, whatsapp, l'indirizzo, indirizzo, promemoria, conferma scritta, mi mandi, mandi, mandami, mandatemi, mi invii, inviatemi, mi scriva, scrivetemi, mi ricordi, segnatelo, scriva, annoti, moglie, marito, figlia, figlio, figli, bambini, amico, amica, con, porto, a nome mio, a nome, un, una
come: ci sarò, ci saremo, arrivo, arriverò, verrò, vengo, veniamo, sarò lì, sarò puntuale
small: in anticipo, prima, puntuale, minuti"),
    ("ca", "small: missatge, un missatge, sms, whatsapp, adreça, l'adreça, recordatori, envieu me, enviï m, envia m, enviar me, envieu, apunti m, apunteu m, dona, marit, filla, fill, fills, nens, amic, amiga, amb, a nom meu, un, una
come: hi seré, hi serem, vindré, vindrem, arribaré, arribo, vinc
small: abans d'hora, puntual, més aviat, minuts"),
    ("gl", "small: mensaxe, unha mensaxe, sms, whatsapp, enderezo, o enderezo, recordatorio, mándeme, mándame, envíeme, envíame, apúnteme, muller, marido, filla, fillo, fillos, nenos, amigo, amiga, con, ao meu nome, un, unha
come: alí estarei, estarei, irei, iremos, chegarei, chego, vou
small: antes, puntual, máis cedo, minutos"),
    ("ro", "small: mesaj, un mesaj, sms, whatsapp, adresa, un memento, reamintire, trimiteți, trimiteți mi, trimite mi, să mi trimiteți, scrieți mi, notați, amintiți mi, soția, soțul, fiica, fiul, copiii, prieten, prietenă, cu, pe numele meu, un
come: ajung, vin, venim, o să vin, voi veni, voi ajunge, voi fi acolo, sunt acolo
small: mai devreme, la timp, punctual, minute"),
    ("nl", "small: bericht, berichtje, een bericht, sms, sms'je, whatsapp, appje, adres, het adres, herinnering, bevestiging, stuur, stuur me, stuurt u, sturen, noteer, schrijf, vrouw, man, dochter, zoon, kinderen, vriend, vriendin, met, op mijn naam
come: ik ben er, ik kom, we komen, wij komen, ik zal er zijn, zal er zijn, we zijn er
small: eerder, vroeger, op tijd, minuten, minuutjes"),
    ("af", "small: boodskap, 'n boodskap, sms, whatsapp, adres, die adres, herinnering, stuur, stuur my, stuur vir my, skryf, vrou, man, dogter, seun, kinders, vriend, vriendin, met, saam, op my naam
come: ek sal daar wees, ek kom, ons kom, ek is daar, ons sal daar wees
small: vroeër, vroeg, betyds, op tyd, minute"),
    ("sv", "small: meddelande, ett meddelande, sms, adress, adressen, påminnelse, bekräftelse, skicka, skicka ett, skriv ner, anteckna, fru, man, dotter, son, barn, barnen, vän, kompis, med, i mitt namn, ett, en
come: jag kommer, vi kommer, jag är där, jag dyker upp, vi är där, kommer jag
small: tidigare, lite tidigare, i tid, i god tid, minuter"),
    ("nb", "small: melding, en melding, beskjed på sms, sms, adresse, adressen, påminnelse, bekreftelse, send, send meg, send en, noter, kona, kone, mannen, mann, datter, datteren, sønn, sønnen, barna, barn, venn, venninne, med, i mitt navn
come: jeg kommer, vi kommer, jeg er der, jeg møter opp, vi er der, kommer jeg
small: tidligere, litt før, i tide, presis, minutter"),
    ("da", "small: besked, en besked, sms, adresse, adressen, påmindelse, bekræftelse, send, send mig, send en, skriv ned, noter, kone, mand, datter, søn, børn, børnene, ven, veninde, med, i mit navn
come: jeg kommer, vi kommer, jeg er der, jeg dukker op, vi er der, kommer jeg
small: tidligere, lidt før, til tiden, i god tid, minutter"),
    ("is", "small: skilaboð, sms, heimilisfang, heimilisfangið, áminningu, áminning, staðfestingu, sendu, sendið, sendu mér, senda mér, skrifaðu, konan, konunni, maðurinn, manninum, dóttir, dóttur, sonur, syni, börnin, vinur, með, á mínu nafni
come: ég mæti, ég kem, við komum, ég verð þar, ég verð mætt, ég verð mættur, við mætum
small: fyrr, snemma, á réttum tíma, tímanlega, mínútum"),
    ("fi", "small: viesti, viestin, tekstiviesti, tekstari, osoite, osoitteen, muistutus, vahvistus, lähetä, lähettäkää, laita, laittakaa, kirjaa, kirjoita, vaimo, vaimon, mies, miehen, tytär, tyttären, poika, pojan, lapset, lasten, ystävä, ystävän, kanssa, minun nimellä
come: tulen, tulemme, olen paikalla, olemme paikalla, saavun, tullaan
small: etuajassa, aikaisemmin, ajoissa, hyvissä ajoin, minuuttia"),
    ("et", "small: sõnum, sõnumi, sms, aadress, aadressi, meeldetuletus, kinnitus, saatke, saada, kirjutage, märkige, naine, naisega, mees, mehega, tütar, tütrega, poeg, pojaga, lapsed, lastega, sõber, sõbraga, koos, minu nimele
come: tulen, tuleme, olen kohal, oleme kohal, jõuan
small: varem, natuke varem, õigel ajal, õigeks ajaks, minutit"),
    ("hu", "small: üzenet, üzenetet, sms, sms t, cím, címet, emlékeztető, emlékeztetőt, visszaigazolás, küldjön, küldjenek, küldj, írja, jegyezze, feleségem*, férjem*, lányom*, fiam*, gyerekek*, barátom*, barátnőm*, együtt, a nevemre, egy
come: ott leszek, ott leszünk, megyek, megyünk, jövök, érkezem, érkezünk
small: korábban, hamarabb, időben, pontosan ott, perccel"),
    ("pl", "small: wiadomość, wiadomości, sms, sms a, esemes*, adres, przypomnienie, potwierdzenie, proszę o, wyślijcie, proszę wysłać, proszę przysłać, przyślijcie, proszę zapisać, zanotować, żona, żoną, mąż, mężem, córka, córką, syn, synem, dzieci, dziećmi, przyjaciel, koleżanka, z, na moje nazwisko
come: przyjdę, przyjdziemy, przyjadę, będę, będziemy, będę na miejscu, dotrę
small: wcześniej, trochę wcześniej, na czas, punktualnie, minut"),
    ("cs", "small: zprávu, zpráva, sms, smsku, adresu, adresa, připomínku, připomenutí, potvrzení, pošlete, pošlete mi, pošli, napište, poznamenejte, zapište si, manželka, manželkou, manžel, manželem, dcera, dcerou, syn, synem, děti, dětmi, kamarád, kamarádka, s, se, na moje jméno
come: přijdu, přijdeme, přijedu, dorazím, dorazíme, budu tam, budeme tam
small: dřív, dříve, o něco dřív, včas, minut"),
    ("sk", "small: správu, správa, sms, smsku, adresu, adresa, pripomienku, potvrdenie, pošlite, pošlite mi, pošli, napíšte, poznačte, zapíšte si, manželka, manželkou, manžel, manželom, dcéra, dcérou, syn, synom, deti, deťmi, kamarát, kamarátka, s, so, na moje meno
come: prídem, prídeme, dorazím, dorazíme, budem tam, budeme tam
small: skôr, o niečo skôr, včas, načas, minút"),
    ("sl", "small: sporočilo, sms, naslov, opomnik, potrditev, pošljite, pošljite mi, pošlji, napišite, zabeležite, žena, ženo, mož, možem, hči, hčerko, sin, sinom, otroci, otroki, prijatelj, prijateljica, z, s, na moje ime
come: pridem, pridemo, bom tam, bomo tam, prispem, prej pridem
small: bolj zgodaj, malo prej, pravočasno, točen, točna, minut"),
    ("hr", "small: poruku, poruka, sms, viber, whatsapp, adresu, adresa, podsjetnik, podsetnik, potvrdu, pošaljite, pošaljite mi, pošalji, napišite, zabilježite, žena, ženom, supruga, suprugom, muž, mužem, kći, kćerkom, kćer, sin, sinom, djeca, djecom, prijatelj, prijateljica, s, sa, na moje ime
come: doći ću, bit ću tamo, bit ću, biću, stižem, stići ću, dolazim, dolazimo
small: ranije, malo ranije, na vrijeme, točan, točna, minuta"),
    ("sq", "small: mesazh, një mesazh, sms, whatsapp, adresën, adresa, kujtesë, konfirmim, dërgoni, më dërgoni, dërgo, më dërgo, shkruani, shënoni, gruaja, gruan, burri, burrin, vajza, vajzën, djali, djalin, fëmijët, shoku, shoqja, bashkë, në emrin tim, një
come: do të vij, do vij, po vij, do të jem, do jem aty, do të jem aty, do të arrij, vijmë
small: më herët, në kohë, minuta"),
    ("lt", "small: žinutę, žinutė, sms, adresą, adresas, priminimą, priminimas, patvirtinimą, atsiųskite, atsiųsk, parašykite, pažymėkite, užrašykite, žmona, vyras, vyru, dukra, sūnus, sūnumi, vaikai, vaikais, draugas, draugu, draugė, drauge, kartu, mano vardu
come: ateisiu, ateisime, atvyksiu, atvažiuosiu, būsiu, būsiu ten, būsime
small: anksčiau, truputį anksčiau, laiku, minutėmis"),
    ("lv", "small: ziņu, ziņa, īsziņu, sms, adresi, adrese, atgādinājumu, atgādinājums, apstiprinājumu, atsūtiet, atsūti, nosūtiet, uzrakstiet, pierakstiet sev, sieva, sievu, vīrs, vīru, meita, meitu, dēls, dēlu, bērni, bērniem, draugs, draugu, kopā, uz mana vārda
come: būšu, būšu klāt, būsim, atnākšu, atbraukšu, ieradīšos, nākšu
small: agrāk, mazliet agrāk, laikā, laicīgi, minūtes"),
    ("tr", "small: mesaj, bir mesaj, sms, whatsapp, adres, adresi, konum, hatırlatma, onay, gönderin, gönderir misiniz, gönder, atın, atar mısınız, yazın, not edin, hatırlatın, eşim, eşimle, karım, kocam, kızım*, oğlum*, çocuklar*, arkadaşım*, birlikte, adıma, bir
come: geleceğim, geliyorum, gelirim, geliriz, geleceğiz, orada olacağım, orada olurum, oradayım
small: erken, erkenden, daha erken, zamanında, vaktinde, dakika erken"),
    ("az", "small: mesaj, bir mesaj, sms, vatsap, ünvan, ünvanı, xatırlatma, təsdiq, göndərin, göndər, yazın, qeyd edin, xatırladın, həyat yoldaşım*, arvadım*, ərim*, qızım*, oğlum*, uşaqlar*, dostum*, birlikdə, adıma, bir
come: gələcəyəm, gəlirəm, gələrəm, gələcəyik, orada olacağam, orda olacam
small: tez, daha tez, vaxtında, dəqiqə tez"),
    ("eu", "small: mezu, mezua, mezu bat, sms, whatsapp, helbidea, gogorarazpena, berrespena, bidali, bidali iezadazu, bidalidazu, idatzi, apuntatu, emaztea*, senarra*, alaba*, semea*, haurrak*, laguna*, lagunarekin, nire izenean, bat
come: joango naiz, etorriko naiz, han izango naiz, hor izango naiz, iritsiko naiz, joango gara
small: lehenago, goizago, garaiz, puntual, minutu"),
    ("sw", "small: ujumbe, meseji, sms, whatsapp, anwani, kumbukumbu, kikumbusho, uthibitisho, nitumie, tuma, tafadhali tuma, mnitumie, andika, unikumbushe, mke, mke wangu, mume, mume wangu, binti, mtoto, watoto, rafiki, pamoja, kwa jina langu
come: nitafika, nitakuja, nitakuwepo, nitakuwa hapo, nakuja, tutafika
small: mapema, mapema zaidi, kwa wakati, dakika"),
];
