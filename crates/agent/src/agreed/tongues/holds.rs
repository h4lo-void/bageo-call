// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! More words of the languages of [`super::words`], written the same way.
//!
//! - `hold`: they ask, talk to or look at something first: no yes yet, whatever comes
//!   before it.
//! - `bye`: thanks, a goodbye and what is wished with it. A clause with one of these may
//!   have a word or two nobody listed ("thanks for your help").

pub(super) const HOLDS: &[(&str, &str)] = &[
    ("ar", "hold: أستشير, استشير, بستشير, نستشير, بسأل, نسأل, أكلم, اكلم, بكلم, أشاور, اشاور, بشاور, أتكلم مع, اتكلم مع, أحكي مع, احكي مع, أول شي, بالأول, أرد عليك, ارد عليك, أرد عليكم, أرجع لك, ارجع لك, خليني, خلني, سيبني, أراجع, اراجع, أتحقق, أناقش, أسألها, أسأله
bye: شكرا, شكرا جزيلا, جزيلا, ألف شكر, مشكور, مشكورة, تسلم, تسلمي, مع السلامة, في أمان الله, يعطيك العافية, الله يعافيك, الله يسلمك, إلى اللقاء, يومك سعيد, نهارك سعيد, أشوفك, نشوفك, أراك, أراكم, باي, حياك الله, سلام"),
    ("fa", "hold: مشورت, بپرسم, میپرسم, می‌پرسم, حرف بزنم, صحبت کنم, صحبت می‌کنم, صحبت میکنم, هماهنگ, اول باید, اول با, خبر میدم, خبر می‌دم, خبر می‌دهم, بررسی, اجازه بدید
bye: کاملا, کاملاً, ممنون, ممنونم, خیلی ممنون, مرسی, متشکرم, سپاس, سپاسگزارم, تشکر, خداحافظ, خدانگهدار, روز خوبی, روزتون بخیر, روز بخیر, روز خوش, وقت بخیر, می‌بینمتون, میبینمتون, به امید دیدار, لطف کردید, دستتون درد نکنه, سلامت باشید"),
    ("ur", "hold: پوچھوں, پوچھتا, پوچھتی, پوچھ کر, پوچھنا, بات کروں, بات کر کے, بات کرنی, بات کرتا, بات کرتی, مشورہ, پہلے, بتاتا, بتاتی, بتاؤں گا, بتاؤں گی, دیکھ کر, چیک
bye: شکریہ, بہت شکریہ, مہربانی, نوازش, اللہ حافظ, خدا حافظ, جزاک اللہ, ملتے ہیں, پھر ملیں گے, سلام"),
    ("ps", "hold: وپوښتم, پوښتم, خبرې وکړم, خبرې کوم, مشوره, لومړی, بیا به, خبر به, وګورم, چک
bye: مننه, ډېره مننه, ډیره مننه, تشکر, خدای په امان, خدای پامان, په مخه مو ښه, کور ودان"),
    ("sd", "hold: پڇان, پڇي, پڇندس, ڳالهايان, ڳالهائي, ڳالهائيندس, صلاح, پهريان, پهرين, ٻڌائيندس, ڏسي, چيڪ
bye: مهرباني, وڏي مهرباني, شڪريو, خدا حافظ, الله واهي, ملنداسين"),
    ("he", "hold: אדבר, לדבר, מדבר עם, מדברת עם, להתייעץ, אתייעץ, מתייעץ, מתייעצת, שואל, שואלת, קודם, לוודא, אוודא, בודק, בודקת, אחזור אליך, אחזור אלייך, אעדכן, נדבר
bye: תודה, תודה רבה, המון תודה, תודה לך, להתראות, ביי, נתראה, יום טוב, יום נעים, ערב טוב, שבוע טוב, כל טוב, יום מקסים, שבת שלום, בשמחה"),
    ("hi", "hold: पूछूँ, पूछूं, पूछता, पूछती, पूछकर, पूछना, पूछ कर, बात करूँ, बात करूँगा, बात करूँगी, बात करूंगा, बात करूंगी, बात करके, बात करनी, बात कर, बात करता, बात करती, सलाह, पहले, बताता, बताती, बताऊँगा, बताऊंगा, बताऊँगी, बताऊंगी, चेक
bye: फोन रखता हूँ, फोन रखती हूँ, अब मैं, चलिए, धन्यवाद, बहुत धन्यवाद, शुक्रिया, थैंक यू, थैंक्स, नमस्ते, नमस्कार, फिर मिलेंगे, मिलते हैं, अलविदा, बाय, आपका दिन शुभ हो, शुभ, मेहरबानी"),
    ("hi-latn", "hold: poochta, puchta, poochti, puchti, puchna, poochna, puchu, puchun, poochun, puch ke, puch kar, baat karunga, baat karungi, baat karke, baat kar, baat karni, baat karta, baat karti, salah, pehle, pahle, batata, batati, bataunga, bataungi, check, wife se, ask, talk
bye: shukriya, dhanyavaad, dhanyavad, thank you, thanks, thank you so much, bye, namaste, khuda hafiz, allah hafiz, phir milenge, milte hain, have a nice day, have a good day, meherbani"),
    ("mr", "hold: विचारतो, विचारते, विचारून, विचारावे, विचारायचं, बोलतो, बोलते, बोलून, बोलावं, बोलायचं, सल्ला, आधी, अगोदर, सांगतो, सांगते, कळवतो, कळवते, बघून, चेक
bye: धन्यवाद, थँक्यू, थँक्स, आभारी, आभार, नमस्कार, भेटू, भेटूया, बाय, शुभ दिवस, मनापासून"),
    ("ne", "hold: सोध्नु*, सोध्छु, सोध्न, सोधेर, सोधौं, कुरा गर्छु, कुरा गरेर, कुरा गर्नु*, सल्लाह, पहिला, पहिले, खबर गर्छु, भन्छु, हेरेर, जाँच्छु, चेक
bye: धन्यवाद, धेरै धन्यवाद, नमस्ते, नमस्कार, फेरि भेटौंला, भेटौंला, बाइ, बाइ बाइ, शुभ दिन, शुभ"),
    ("bn", "hold: জিজ্ঞেস, জিজ্ঞাসা, কথা বলি, কথা বলব, কথা বলে, কথা বলতে, কথা বলবো, পরামর্শ, আগে, জানাব, জানাবো, জানাচ্ছি, দেখে, চেক
bye: ধন্যবাদ, অনেক ধন্যবাদ, আপনাকে ধন্যবাদ, থ্যাংক ইউ, থ্যাংকস, খোদা হাফেজ, আল্লাহ হাফেজ, দেখা হবে, ভালো থাকবেন, বাই, শুভ দিন, নমস্কার"),
    ("pa", "hold: ਗੱਲ ਕਰਾਂਗਾ, ਗੱਲ ਕਰਾਂਗੀ, ਗੱਲ ਕਰਕੇ, ਗੱਲ ਕਰਦਾ, ਗੱਲ ਕਰਦੀ, ਗੱਲ ਕਰਨੀ, ਗੱਲ ਕਰ, ਸਲਾਹ, ਪਹਿਲਾਂ, ਦੱਸਾਂਗਾ, ਦੱਸਾਂਗੀ, ਦੱਸਦਾ, ਦੱਸਦੀ, ਵੇਖ ਕੇ, ਚੈੱਕ
bye: ਧੰਨਵਾਦ, ਬਹੁਤ ਧੰਨਵਾਦ, ਸ਼ੁਕਰੀਆ, ਮਿਹਰਬਾਨੀ, ਸਤਿ ਸ੍ਰੀ ਅਕਾਲ, ਫਿਰ ਮਿਲਾਂਗੇ, ਮਿਲਦੇ ਹਾਂ, ਬਾਏ"),
    ("gu", "hold: પૂછીશ, પૂછું, પૂછવું, પૂછી ને, વાત કરીશ, વાત કરું, વાત કરીને, વાત કરવી, વાત કરી, સલાહ, પહેલા, પહેલાં, જણાવીશ, જણાવું, કહીશ, ચેક
bye: આભાર, ખૂબ આભાર, ધન્યવાદ, થેંક્સ, થેંક યુ, આવજો, મળીએ, ફરી મળીશું, બાય, શુભ દિવસ"),
    ("or", "hold: ପଚାରିବି, ପଚାରେ, କଥା ହେବି, କଥା ହୋଇ, କଥାହେବି, ପରାମର୍ଶ, ଆଗେ, ପ୍ରଥମେ, ଜଣାଇବି, କହିବି, ଚେକ
bye: ଧନ୍ୟବାଦ, ବହୁତ ଧନ୍ୟବାଦ, ନମସ୍କାର, ଦେଖା ହେବ, ଶୁଭ ଦିନ, ବାଏ"),
    ("ta", "hold: கேக்கிறேன், கேட்கிறேன், கேக்கணும், கேட்கணும், கேட்கவேண்டும், பேசுறேன், பேசிட்டு, பேசணும், பேசிவிட்டு, பேசுகிறேன், பேசி, ஆலோசி*, முதல்ல, முதலில், சொல்றேன், சொல்கிறேன், செக்
bye: நன்றி, மிக்க நன்றி, ரொம்ப நன்றி, தேங்க்ஸ், தேங்க் யூ, வணக்கம், பார்க்கலாம், சந்திப்போம், பை, போய்ட்டு வரேன், நல்ல நாள்"),
    ("te", "hold: అడుగుతాను, అడగాలి, అడిగి, అడుగుతా, మాట్లాడి, మాట్లాడాలి, మాట్లాడతాను, మాట్లాడుతాను, మాట్లాడతా, సలహా, ముందు, ముందుగా, మొదట, చెప్తాను, చెబుతాను, చెక్
bye: ధన్యవాదాలు, చాలా ధన్యవాదాలు, థాంక్స్, థాంక్యూ, థ్యాంక్స్, కృతజ్ఞతలు, నమస్కారం, నమస్తే, కలుద్దాం, మళ్ళీ కలుద్దాం, బై, శుభదినం"),
    ("kn", "hold: ಕೇಳಿ, ಕೇಳ್ತೀನಿ, ಕೇಳುತ್ತೇನೆ, ಕೇಳಬೇಕು, ಮಾತಾಡಿ, ಮಾತನಾಡಿ, ಮಾತಾಡ್ತೀನಿ, ಮಾತನಾಡುತ್ತೇನೆ, ಮಾತಾಡಬೇಕು, ಮಾತನಾಡಬೇಕು, ಸಲಹೆ, ಮೊದಲು, ಹೇಳ್ತೀನಿ, ಹೇಳುತ್ತೇನೆ, ತಿಳಿಸುತ್ತೇನೆ, ಚೆಕ್
bye: ಧನ್ಯವಾದ, ಧನ್ಯವಾದಗಳು, ತುಂಬಾ ಧನ್ಯವಾದಗಳು, ಥ್ಯಾಂಕ್ಸ್, ಥ್ಯಾಂಕ್ಯೂ, ನಮಸ್ಕಾರ, ಸಿಗೋಣ, ಮತ್ತೆ ಸಿಗೋಣ, ಬೈ, ಶುಭ ದಿನ"),
    ("ml", "hold: ചോദിക്കാം, ചോദിക്കട്ടെ, ചോദിക്കണം, ചോദിച്ചിട്ട്, സംസാരിക്കാം, സംസാരിക്കണം, സംസാരിക്കട്ടെ, സംസാരിച്ചിട്ട്, സംസാരിച്ച്, ആദ്യം, പറയാം, അറിയിക്കാം, ചെക്ക്
bye: നന്ദി, വളരെ നന്ദി, താങ്ക്സ്, താങ്ക്യൂ, താങ്ക് യൂ, കാണാം, പിന്നെ കാണാം, നമസ്കാരം, ബൈ, ശുഭദിനം"),
    ("si", "hold: අහන්නම්, අහන්න, අහලා, කතා කරන්නම්, කතා කරලා, කතා කරන්න, උපදෙස්, මුලින්, කලින්, කියන්නම්, දන්වන්නම්, චෙක්
bye: ස්තූතියි, ස්තුතියි, බොහොම ස්තූතියි, ගොඩක් ස්තූතියි, තෑන්ක්ස්, තෑන්ක් යූ, ආයුබෝවන්, හමුවෙමු, හමු වෙමු, බායි, සුබ දවසක්"),
    ("ru", "hold: поговорю, поговорить, переговорю, посоветуюсь, посоветоваться, обсужу, обсудить, обсудим, спросить, уточнить, узнаю, узнать, сначала, сперва, сверюсь, проверить, посмотреть, согласую, согласовать, решу, решим, сообщу, перезвонить
bye: спасибо, спасибо большое, большое спасибо, благодарю, до свидания, до встречи, всего доброго, всего хорошего, хорошего дня, пока, удачи, увидимся, хорошего вечера, до понедельника, до завтра, давайте"),
    ("uk", "hold: поговорю, поговорити, пораджусь, порадитися, порадитись, обговорю, обговорити, спитати, запитати, уточню, уточнити, дізнаюсь, дізнатися, спочатку, спершу, перевірити, подивитися, узгоджу, вирішу, повідомлю
bye: дякую, щиро дякую, дуже дякую, красно дякую, до побачення, до зустрічі, гарного дня, гарного вечора, всього найкращого, на все добре, бувайте, па па, побачимось, до понеділка, до завтра"),
    ("be", "hold: пагавару, пагаварыць, параюся, параіцца, абмяркую, абмеркаваць, спытаць, удакладню, даведаюся, спачатку, спярша, праверыць, паглядзець, паведамлю
bye: дзякуй, вялікі дзякуй, дзякую, да пабачэння, да сустрэчы, добрага дня, усяго добрага, пакуль, убачымся, да панядзелка"),
    ("bg", "hold: питам, попитам, говоря, поговоря, посъветвам, обсъдя, обсъдим, проверя, първо, уточня, видя, да проверим, съобщя, ще говоря, жена си, мъжа си
bye: благодаря, много благодаря, благодаря ви, мерси, довиждане, приятен ден, хубав ден, лек ден, чао, до скоро, до понеделник, до утре, всичко добро, приятна вечер, ще се видим"),
    ("mk", "hold: прашам, попрашам, зборувам, разговарам, поразговарам, посоветувам, проверам, прво, прашувам, видам, дискутирам, јавам
bye: благодарам, многу благодарам, ви благодарам, фала, пријатно, довидување, добар ден, убав ден, пријатен ден, чао, се гледаме, до понеделник, до утре"),
    ("sr", "hold: питам, да питам, причам, попричам, разговарам, поразговарам, посаветујем, договорим, проверим, прво, видим, консултујем, јавим
bye: хвала, хвала пуно, хвала лепо, много хвала, хвала вам, довиђења, пријатно, пријатан дан, леп дан, поздрав, ћао, видимо се, до понедељка, до сутра, свако добро"),
    ("mn", "hold: ярьж, ярилцаад, ярилцъя, ярья, ярина, зөвлөлд*, зөвлөе, эхлээд, асууж, асуух, асууна, шалгаад, шалгаж, шалгая, хэлье, мэдэгдье, лавлая, лавлаад
bye: баярлалаа, маш их баярлалаа, их баярлалаа, баяртай, уулзъя, дараа уулзъя, сайхан өдөр, өдрийг сайхан өнгөрүүлээрэй, өнгөрүүлээрэй, сайхан"),
    ("kk", "hold: сөйлесейін, сөйлесіп, сөйлесемін, сөйлесуім, ақылдасайын, ақылдасып, ақылдасамын, кеңесейін, кеңесіп, алдымен, әуелі, сұраймын, сұрап, тексерейін, тексеріп, хабарлаймын, айтамын
bye: рахмет, көп рахмет, үлкен рахмет, рақмет, сау болыңыз, сау болыңызшы, көріскенше, күніңіз сәтті өтсін, сәтті, аман болыңыз"),
    ("el", "hold: συζητήσω, συζητήσουμε, μιλήσω, ρωτήσω, ρωτήσουμε, συνεννοηθώ, συμβουλευτώ, ελέγξω, τσεκάρω, πρώτα, κοιτάξω, επιβεβαιώσω πρώτα, ενημερώσω
bye: έτσι, ευχαριστώ, ευχαριστώ πολύ, σας ευχαριστώ, ευχαριστούμε, γεια σας, γεια, αντίο, καλή συνέχεια, καλημέρα, καλό βράδυ, καλή μέρα, καλή σας μέρα, καλησπέρα, να είστε καλά, τα λέμε, θα τα πούμε, καλό απόγευμα, χαίρετε"),
    ("ka", "hold: დაველაპარაკ*, ვილაპარაკ*, მოველაპარაკ*, გავესაუბრ*, მოვეთათბირ*, დავეკითხ*, ვკითხო, ვიკითხავ, უნდა ვკითხო, ჯერ, პირველად, შევამოწმებ, გადავამოწმო, შეგატყობინებთ, ვნახო
bye: მადლობა, დიდი მადლობა, გმადლობთ, მადლობთ, ნახვამდის, კარგად, კარგად ბრძანდებოდეთ, კარგ დღეს, შეხვედრამდე, სასიამოვნო, დროებით, გისურვებთ"),
    ("hy", "hold: խոսեմ, խոսեմ կնոջս, խորհրդակցեմ, խորհրդակցել, կխոսեմ, կհարցնեմ, հարցնել, քննարկեմ, նախ, սկզբում, կստուգեմ, ստուգել, կտեսնեմ, կհայտնեմ
bye: շնորհակալություն, շնորհակալ եմ, շատ շնորհակալ, մերսի, ցտեսություն, հաջողություն, առայժմ, լավ օր, բարի օր, կհանդիպենք, մինչ հանդիպում"),
    ("am", "hold: ልነጋገር, እነጋገራለሁ, ተነጋግሬ, ላናግር, አናግራለሁ, አናግሬ, ላማክር, አማክሬ, አማክራለሁ, መጀመሪያ, በመጀመሪያ, እጠይቃለሁ, መጠየቅ, ላረጋግጥ, አረጋግጬ, አሳውቃለሁ
bye: አመሰግናለሁ, በጣም አመሰግናለሁ, እናመሰግናለን, ደህና ሁኑ, ደህና ሁን, ደህና ሁኚ, ቻው, እንገናኛለን, መልካም ቀን, ሰላም"),
    ("th", "hold: คุยกับ, ต้องคุย, ปรึกษา, ถามก่อน, ต้องถาม, จะถาม, ขอคุย, เช็กก่อน, เช็คก่อน, ต้องเช็ก, ต้องเช็ค, ดูก่อน, จะบอก, แจ้งอีกที, ตรวจสอบก่อน
bye: ขอบคุณ, ขอบคุณมาก, ขอบคุณครับ, ขอบคุณค่ะ, ขอบคุณมากครับ, ขอบคุณมากค่ะ, ขอบพระคุณ, สวัสดี, สวัสดีครับ, สวัสดีค่ะ, แล้วเจอกัน, เจอกัน, แล้วพบกัน, พบกัน, บาย, ลาก่อน, โชคดี"),
    ("lo", "hold: ລົມກັບ, ຕ້ອງລົມ, ປຶກສາ, ຖາມກ່ອນ, ຕ້ອງຖາມ, ຈະຖາມ, ເຊັກກ່ອນ, ກວດເບິ່ງ, ຂໍລົມ, ເບິ່ງກ່ອນ, ຈະບອກ
bye: ຂອບໃຈ, ຂອບໃຈຫຼາຍ, ຂອບໃຈຫຼາຍໆ, ຂອບໃຈເດີ້, ຂອບໃຈຫຼາຍໆເດີ້, ສະບາຍດີ, ລາກ່ອນ, ພົບກັນ, ພົບກັນໃໝ່, ໂຊກດີ"),
    ("km", "hold: និយាយជាមួយ, ពិភាក្សា, ពិគ្រោះ, សួរ, ត្រូវសួរ, សួរប្រពន្ធ, ជាមុនសិន, សិន, ពិនិត្យ, ឆែក, ប្រាប់
bye: អរគុណ, អរគុណច្រើន, សូមអរគុណ, ជំរាបលា, លាហើយ, លាសិនហើយ, ជួបគ្នា, បាយ, សំណាងល្អ"),
    ("my", "hold: မေးမယ်, မေးပြီး, မေးရ, မေးလိုက်, ပြောပြီး, ပြောရ, ပြောကြည့်, တိုင်ပင်, ဆွေးနွေး, အရင်, စစ်ကြည့်, စစ်ပြီး, ပြန်ပြော, ပြန်ဆက်
bye: ကျေးဇူးတင်ပါတယ်, ကျေးဇူးအများကြီးတင်ပါတယ်, ကျေးဇူးပါ, ကျေးဇူးပဲ, ကျေးဇူး, တွေ့မယ်, တွေ့ကြမယ်, နှုတ်ဆက်ပါတယ်, ဘိုင်, မင်္ဂလာပါ, သာယာသော"),
    ("vi", "hold: hỏi, để hỏi, bàn với, bàn lại, nói chuyện với, trao đổi, hỏi vợ, hỏi chồng, trước đã, đã nhé, xem đã, báo lại, tham khảo
bye: cảm ơn, cám ơn, cảm ơn nhiều, xin phép, cúp máy, tạm biệt, chào anh, chào chị, chào em, hẹn gặp lại, gặp lại, bye, chúc, ngày tốt lành, vui vẻ"),
    ("id", "hold: bicara dulu, ngobrol dulu, bicara dengan, diskusi, diskusikan, bahas, rundingkan, konsultasi, dulu, tanyakan, menanyakan, konfirmasi dulu, saya cek, saya konfirmasi, kabari lagi
bye: terima kasih, makasih, terima kasih banyak, makasih banyak, trims, sampai jumpa, sampai ketemu, sampai nanti, dadah, bye, selamat siang, selamat pagi, selamat sore, selamat malam, salam, semoga, harinya, menyenangkan"),
    ("ms", "hold: bincang, berbincang, bincang dulu, cakap dengan, tanya, dulu, runding, berunding, saya semak, saya tanya, maklumkan, beritahu semula, periksa
bye: terima kasih, terima kasih banyak, terima kasih tau, jumpa lagi, selamat tinggal, bye, selamat hari, assalamualaikum, jumpa nanti, salam"),
    ("jv", "hold: rembugan, rembagan, rembug, takon, takon dhisik, dhisik, rumiyin, nyuwun pirsa, tangled, ngomong karo, matur kaliyan, priksa, ngecek
bye: matur nuwun, matur suwun, suwun, maturnuwun, matur sembah nuwun, pareng, monggo, ketemu maneh, sugeng, sampun nggih"),
    ("fil", "hold: kakausapin, kausapin, itatanong, itanong, magtatanong, magtanong, tatanungin ko, konsulta, kokonsulta, i check, iche check, che check, muna, pag uusapan, babalitaan, sasabihan, ask, check, talk
bye: salamat, maraming salamat, salamat po, maraming salamat po, thank you, thanks, paalam, bye, babay, ingat, kita kits, magandang, have a nice day, have a good day, sa tulong"),
    ("ceb", "hold: makig istorya, istoryahon, mangutana, pangutan on, konsulta, i check, usa pa, una sa, magsulti, ask, check, talk
bye: salamat, daghang salamat, salamat kaayo, daghan kaayong salamat, thank you, thanks, babay, bye, amping, magkita, maayong adlaw, have a nice day, have a good day"),
    ("it", "hold: parlo con, parlare con, parlarne, ne parlo, chiedere, sentire mia, sento mia, sento mio, sentire mio, consulto, consultare, verifico, verificare, controllare, prima devo, prima chiedo, prima parlo, prima sento, faccio sapere, confermo dopo, confermo più tarde, confermo più tardi, guardo, valuto
bye: grazie, grazie mille, mille grazie, molte grazie, tante grazie, ringrazio, arrivederci, arrivederla, a presto, buona giornata, buona serata, buongiorno, buonasera, ciao, saluti, a lunedì, a domani, ci vediamo"),
    ("ca", "hold: parlar amb, parlo amb, parlaré, parlar ne, consultar, consulto, consultaré, preguntaré, pregunto, li pregunto, primer he de, primer ho, abans, confirmaré, ho miro, reviso, verificar
bye: gràcies, moltes gràcies, merci, adéu, adéu siau, bon dia, bona tarda, bona nit, que vagi bé, fins aviat, fins dilluns, fins demà, ens veiem, salut"),
    ("gl", "hold: falar con, falo con, falarei, consultar, consulto, consultarei, preguntarei, pregunto, primeiro teño, antes, confirmarei, comprobo, revisar
bye: grazas, moitas grazas, adeus, ata logo, ata pronto, bo día, boa tarde, boa noite, que teña, vémonos, ata o luns, ata mañá, saúdos"),
    ("ro", "hold: vorbesc cu, vorbesc, vorbim, discut, discutăm, să discut, mă consult, mă sfătuiesc, întâi, mai întâi, prima dată, anunț, confirm mai târziu, mă uit
bye: mulțumesc, mulțumesc frumos, mulțumesc mult, vă mulțumesc, vă mulțumesc mult, mersi, la revedere, o zi bună, o zi frumoasă, zi bună, o seară bună, pe curând, pa, numai bine, ne vedem, pe luni, pe mâine"),
    ("nl", "hold: overleg, overleggen, bespreek, bespreken, praten, praat, vraag, vraag het, navragen, nagaan, eerst, checken, check, laat het weten, laat weten, met mijn vrouw overleggen
bye: dank u, dank u wel, dank je, dank je wel, dankjewel, dankuwel, bedankt, hartelijk dank, heel erg bedankt, tot ziens, tot dan, tot maandag, tot morgen, fijne dag, fijne dag nog, prettige dag, fijne avond, doei, dag hoor, groetjes"),
    ("af", "hold: praat, gesels, bespreek dit, eers, uitvind, vra my, vra eers, nagaan, check, kyk eers, laat weet, laat jou weet, laat u weet
bye: dankie, baie dankie, dankie tog, totsiens, tot siens, tot dan, lekker dag, mooi dag, geniet, koebaai, sien jou, sien u, mooi bly"),
    ("sv", "hold: prata med, pratar med, snacka med, snackar med, stämmer av, stämma av, diskutera, diskuterar, rådgöra, först, kollar med, kolla med, höra med, hör med, meddelar, dubbelkollar
bye: allt väl, allt bra, tack, tack så mycket, tusen tack, tack för hjälpen, tack ska du ha, hej då, hejdå, hej, vi ses, ses, ha det bra, ha det, ha en bra dag, ha en trevlig dag, trevlig dag, bra dag, adjö, vi hörs"),
    ("nb", "hold: snakke med, snakker med, prate med, prater med, diskutere, diskuterer, rådføre, først, høre med, hører med, avklare, gir beskjed, dobbeltsjekke
bye: takk, tusen takk, mange takk, takk skal du ha, takk for hjelpen, helt, ha det, ha det bra, hadet, ha en fin dag, ha en god dag, fin dag, god dag, vi sees, sees, snakkes, morna, hei hei"),
    ("da", "hold: snakke med, snakker med, tale med, taler med, drøfte, drøfter, vende det, vender det, først, høre med, hører med, giver besked, dobbelttjekke
bye: tak, mange tak, tusind tak, tak skal du have, tak for hjælpen, farvel, hej hej, hej, ha en god dag, hav en god dag, god dag, fortsat god dag, vi ses, ses, vi tales ved"),
    ("is", "hold: tala við, tala fyrst, ræða, ræða við, ráðfæra, fyrst, spyr, spyrja, tékka, athuga, læt vita, læt þig vita, kanna
bye: hjá þér, alveg, takk, takk fyrir, takk kærlega, þakka þér, þakka þér fyrir, þúsund þakkir, bless, bless bless, sjáumst, hafðu það gott, eigðu góðan dag, góðan dag, vertu sæll, vertu sæl"),
    ("fi", "hold: puhun, puhua, juttelen, jutella, keskustelen, keskustella, neuvottelen, neuvotella, kysyä, kysäisen, ensin, tarkistaa, varmistan, varmistaa, ilmoitan, katsoa
bye: kiitos, kiitos paljon, paljon kiitoksia, kiitoksia, kiitti, kiitos avusta, hei hei, hei, moi moi, moikka, heippa, näkemiin, nähdään, hyvää päivänjatkoa, päivänjatkoa, mukavaa päivää, hyvää päivää, kuulemiin, terveisiä"),
    ("et", "hold: räägin, rääkida, arutan, arutada, konsulteerin, pean nõu, nõu pidada, küsida, kõigepealt, esmalt, enne, kontrollida, uurin, annan teada, vaadata
bye: aitäh, suur aitäh, tänan, tänan väga, suur tänu, aitäh teile, nägemist, nägemiseni, head aega, head päeva, ilusat päeva, kohtumiseni, tsau, kõike head"),
    ("hu", "hold: megbeszél*, beszélek, beszélni, beszélnem, egyeztet*, megkérd*, kérdezem, kérdeznem, először, előbb, előtte, utánanéz*, leellenőriz*, konzultál*, szólok
bye: ez minden, mindent elintéztünk, köszönöm, köszönöm szépen, nagyon köszönöm, köszi, köszönjük, viszlát, viszontlátásra, viszonthallásra, viszont hallásra, szép napot, további szép napot, jó napot, minden jót, szia, sziasztok, találkozunk, akkor hétfőn"),
    ("pl", "hold: porozmawiam, porozmawiać, pogadam, skonsultuję, skonsultować, omówię, omówić, naradzę, spytam, zapytać, spytać, najpierw, uzgodnię, uzgodnić, upewnię, dam znać, dowiem
bye: dziękuję, dziękuję bardzo, bardzo dziękuję, dzięki, dziękuję ślicznie, do widzenia, do zobaczenia, do usłyszenia, miłego dnia, dobrego dnia, wszystkiego dobrego, pa, pozdrawiam, na razie, nawzajem, jeszcze raz, za pomoc, do poniedziałku, do jutra, miłego wieczoru"),
    ("cs", "hold: promluvím, promluvit, poradím, poradit, proberu, probrat, domluvím se, domluvit se, zeptat, nejdřív, nejdříve, nejprve, napřed, ověřím, ověřit, zjistím, dám vědět, prodiskutuji, prodiskutuju
bye: děkuji, děkuju, děkuji moc, moc děkuji, díky, díky moc, mockrát děkuji, děkuji za vyřízení, na shledanou, nashledanou, na viděnou, hezký den, pěkný den, krásný den, mějte se, ahoj, čau, uvidíme se, naslyšenou, hezký večer"),
    ("sk", "hold: porozprávam, porozprávať, poradím, poradiť, preberiem, prebrať, dohodnem sa, dohodnúť sa, opýtať, spýtam, spýtať, najprv, najskôr, overím, overiť, zistím, dám vedieť, prediskutujem
bye: ďakujem, ďakujem pekne, ďakujem veľmi pekne, veľmi pekne ďakujem, vďaka, dovidenia, do videnia, pekný deň, príjemný deň, majte sa, ahoj, čau, uvidíme sa, dopočutia, pekný večer"),
    ("sl", "hold: govoril, govorila, pogovorim, pogovoril, pogovorila, posvetujem, posvetoval, posvetovala, uskladim, vprašati, vprašal, vprašala, najprej, prej, preveriti, preveril, preverila, sporočim
bye: hvala, hvala lepa, najlepša hvala, lepa hvala, hvala vam, nasvidenje, na svidenje, lep dan, prijeten dan, lep pozdrav, adijo, čao, se vidimo, srečno, lep večer"),
    ("hr", "hold: pitam, da pitam, pitati, popričam, popričati, razgovaram, razgovarati, porazgovaram, porazgovarati, posavjetujem, posavjetovati, konzultiram, dogovorim, dogovoriti se, prvo, najprije, provjerim, provjeriti, vidim, javim
bye: hvala, hvala lijepa, hvala puno, puno hvala, hvala vam, najljepša hvala, doviđenja, prijatno, ugodan dan, lijep dan, lep dan, pozdrav, bok, ćao, vidimo se, čujemo se, sve najbolje, laku noć"),
    ("sq", "hold: flas me, të flas, flasim, bisedoj, të bisedoj, diskutoj, të diskutoj, konsultohem, të konsultohem, të pyes, do pyes, së pari, fillimisht, më parë, verifikoj, njoftoj, lajmëroj
bye: faleminderit, faleminderit shumë, shumë faleminderit, ju falënderoj, mirupafshim, ditën e mirë, ditë të mbarë, ditë të mirë, kalofshi mirë, shihemi, ciao, tung, gjithë të mirat"),
    ("lt", "hold: pakalbėsiu, pakalbėti, pasikalbėsiu, pasikalbėti, pasitarsiu, pasitarti, aptarsiu, aptarti, paklausti, pasiklausiu, pirmiausia, prieš tai, patikrinti, pasitikslinsiu, pranešiu
bye: ačiū, labai ačiū, dėkui, dėkoju, ačiū jums, viso gero, iki pasimatymo, iki, geros dienos, gražios dienos, gero vakaro, sudie, viso labo, iki susitikimo"),
    ("lv", "hold: parunāšu, parunāt, aprunāšos, aprunāties, konsultēšos, konsultēties, apspriedīšu, apspriest, apspriedīšos, pajautāt, jāpajautā, vispirms, sākumā, pirms tam, jāpārbauda, pārbaudīt, paziņošu, došu ziņu
bye: paldies, liels paldies, paldies jums, pateicos, uz redzēšanos, visu labu, jauku dienu, labu dienu, atā, čau, tiekamies, uz tikšanos, jauku vakaru"),
    ("tr", "hold: konuşayım, konuşacağım, konuşmam, konuşup, konuşurum, konuşalım, danışayım, danışacağım, danışmam, danışıp, soracağım, sorup, sorarım, önce, ilk önce, bakacağım, bakıp, bakarım, kontrol edeyim, görüşeyim, haber veririm, haber vereyim, haber vereceğim, netleştireyim
bye: teşekkürler, teşekkür ederim, çok teşekkürler, çok teşekkür ederim, sağ olun, sağolun, çok sağ olun, hoşça kalın, hoşçakalın, iyi günler, iyi günler dilerim, iyi akşamlar, iyi çalışmalar, kolay gelsin, görüşürüz, görüşmek üzere, güle güle, kendinize iyi bakın, dilerim, yardımınız için"),
    ("az", "hold: danışım, danışaram, danışmalıyam, danışıb, danışacağam, məsləhətləşim, məsləhətləşərəm, məsləhətləşib, soruşaram, soruşub, soruşmalıyam, əvvəlcə, əvvəl, öncə, dəqiqləşdirim, xəbər verərəm, baxıb, yoxlayıb
bye: təşəkkürlər, təşəkkür edirəm, çox sağ olun, sağ olun, sağolun, minnətdaram, xudahafiz, hələlik, görüşərik, görüşənədək, uğurlar, yaxşı günlər, xoş günlər, gününüz xoş keçsin"),
    ("eu", "hold: hitz egin, hitz egingo, hitz egin behar, kontsultatu*, galdetuko, galdetu behar, lehenengo, lehendabizi, aurretik, egiaztatu*, esango dizut, jakinaraziko, komentatu*
bye: eskerrik asko, mila esker, esker aunitz, esker anitz, agur, gero arte, ikusi arte, laster arte, egun on, arratsalde on, gabon, ondo izan, astelehena arte, bihar arte, aio"),
    ("sw", "hold: niongee, nitaongea, kuongea, nizungumze, nitazungumza, kuzungumza, nijadili, nitajadiliana, nishauriane, nitashauriana, kushauriana, kwanza, kuuliza, nihakikishe, nitahakikisha, nitakujulisha, nitakuambia, kuangalia
bye: asante, asante sana, ahsante, ahsante sana, nashukuru, shukrani, kwaheri, kwa heri, tutaonana, siku njema, uwe na siku njema, usiku mwema, jioni njema, baadaye basi, karibu"),
];
