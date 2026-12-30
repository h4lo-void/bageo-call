// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! They have not made up their mind, in the languages of [`super::words`] and written the
//! same way: not decided or not sure yet, only listening, to be left open, or confirmed
//! another time. No yes while it is there, and said once a time is set it is not set any
//! more ([`super::super::undecided_since`]). "I'll call you" is not here: that may be about
//! anything. The core languages have it in [`super::super::about`].
//!
//! And what else goes with an answer: `hold` has whose word it still takes (the boss),
//! `light` that they have a question for us, which is none to somebody else first, and
//! `unsure` how one says that it probably will do.

pub(super) const OPENS: &[(&str, &str)] = &[
    ("ar", "open: لسه ما قررت, لسا ما قررت, ما قررت, لم أقرر, مقررتش, لسه مقررتش, مش متأكد, مش متأكدة, مو متأكد, مو متأكدة, لست متأكدا, مو أكيد, مش أكيد, كنت بسمع بس, بس بسمع, بس كنت أسمع, خليه مفتوح, خليها مفتوحة, بدون التزام, أأكد لك بعدين, أأكدلك بعدين, بأكد لك بعدين, بأكدلك بعدين, هأكد لك بعدين, هأكدلك بعدين, راح أأكد لك, سأؤكد لاحقا, سأؤكد لك لاحقا
hold: المسؤول, المدير
yes: يا ريت طبعا, طبعا, مظبوط, مزبوط, مضبوط
ok: أكد, أكدلي, أكد لي, اعتمد, نعتمد, مناسبني
idiom: ما عندي مشكلة
light: كنت عايز أستفسر, كنت عايزة أستفسر, أستفسر, بدي أسأل, حابب أسأل, بغيت أسأل, ممكن أسأل, عندي سؤال, سؤال
unsure: أظن, أظنه, أظنها, أعتقد, على ما أظن, غالبا"),
    ("fa", "open: هنوز تصمیم نگرفتم, تصمیم نگرفتم, تصمیم نگرفته‌ام, فقط گوش میدادم, فقط گوش می‌دادم, مطمئن نیستم, هنوز معلوم نیست, هنوز قطعی نیست, قطعی نیست, بعدا تایید میکنم, بعداً تأیید می‌کنم, بعدا تایید می‌کنم, بعدا قطعی
hold: رئیس, مدیر, مسئول
light: می‌خواستم بپرسم, میخواستم بپرسم, یه سوال, یک سوال
unsure: احتمالا, احتمالاً, فکر کنم, به نظرم"),
    ("ur", "open: ابھی فیصلہ نہیں, فیصلہ نہیں کیا, ابھی طے نہیں, صرف سن رہا, صرف سن رہی, بس سن رہا, بس سن رہی, بعد میں کنفرم, بعد میں تصدیق, بعد میں بتا, بعد میں بتاؤں گا, بعد میں بتاؤں گی, پکا نہیں, ابھی پکا نہیں, یقین نہیں
hold: مالک, باس, مینیجر
ok: پکا سمجھ لیں, پکا سمجھیں, سمجھ لیں, پکا کر دیں, فائنل کر دیں
light: پوچھنا تھا, ایک سوال, پوچھنا چاہتا, پوچھنا چاہتی
unsure: غالبا, غالباً"),
    ("ps", "open: لا مې پرېکړه نه ده کړې, پرېکړه نه ده, پریکړه نه ده, پرېکړه مې نه ده, یوازې اورم, یوازې مې اورېدل, وروسته به تایید, وروسته تایید, لا معلومه نه ده, ډاډه نه یم
light: یوه پوښتنه لرم, یو پوښتنه لرم, پوښتنه لرم"),
    ("sd", "open: اڃا فيصلو نه, فيصلو نه ڪيو, رڳو ٻڌي رهيو, رڳو ٻڌي رهي, بعد ۾ ڪنفرم, بعد ۾ تصديق, پڪ ناهي, پڪ نه آهي"),
    ("he", "open: עוד לא החלטתי, לא החלטתי, עדיין לא החלטתי, רק הקשבתי, רק מקשיב, רק מקשיבה, תשאיר פתוח, תשאירי פתוח, להשאיר פתוח, תשאיר את זה פתוח, בלי התחייבות, לא סגור, עוד לא סגור, אאשר אחר כך, אאשר מאוחר יותר, אאשר בהמשך, לא בטוח, לא בטוחה
hold: הבוס, המנהל, המנהלת
light: רציתי לשאול, שאלה, יש לי שאלה
unsure: כנראה, נראה לי, אני חושב, אני חושבת"),
    ("hi", "open: अभी तय नहीं, तय नहीं किया, तय नहीं, फैसला नहीं, फ़ैसला नहीं, बस सुन रहा, बस सुन रही, सिर्फ सुन रहा, सिर्फ सुन रही, बाद में कन्फर्म, बाद में कंफर्म, बाद में पक्का, बाद में बता*, पक्का नहीं, खुला रखिए, खुला रखें
hold: बॉस, मालिक, मैनेजर
light: पूछना था, एक सवाल, पूछना चाहता, पूछना चाहती
unsure: संभवतः, मेरे ख्याल से"),
    ("hi-latn", "open: tay nahi, tay nahin, decide nahi, decide nahin, bas sun raha, bas sun rahi, sirf sun raha, sirf sun rahi, baad mein confirm, baad me confirm, baad mein bata*, baad me bata*, pakka nahi, pakka nahin
hold: boss, malik, manager
light: poochna tha, puchna tha, ek sawal"),
    ("mr", "open: अजून ठरवलं नाही, ठरवलं नाही, ठरवले नाही, ठरलं नाही, फक्त ऐकत होतो, फक्त ऐकत होते, नंतर कन्फर्म, नंतर सांग*, नक्की नाही, अजून नक्की नाही
hold: बॉस, मालक, मॅनेजर
light: विचारायचं होतं, एक प्रश्न"),
    ("ne", "open: अझै निर्णय, निर्णय गरेको छैन, टुंगो लागेको छैन, सुनिरहेको मात्र, सुनेको मात्र, पछि कन्फर्म, पछि पक्का, पछि भन्छु, पक्का छैन, निश्चित छैन
hold: मालिक, म्यानेजर
light: सोध्नु थियो, एउटा प्रश्न"),
    ("bn", "open: এখনো ঠিক করিনি, এখনও ঠিক করিনি, ঠিক করিনি, সিদ্ধান্ত নিইনি, সিদ্ধান্ত নেইনি, শুধু শুনছিলাম, পরে কনফার্ম, পরে নিশ্চিত, ফোন করে কনফার্ম, পরে জানাব, পরে জানাবো, পাকা কথা, এখনো নিশ্চিত না, নিশ্চিত নই, শিওর না
hold: মালিক, বস, ম্যানেজার
light: একটা প্রশ্ন, জানতে চাইছিলাম, জিজ্ঞেস করতে চাই
unsure: মনে হয়, সম্ভবত"),
    ("pa", "open: ਫ਼ੈਸਲਾ ਨਹੀਂ, ਫੈਸਲਾ ਨਹੀਂ, ਬੱਸ ਸੁਣ ਰਿਹਾ, ਬੱਸ ਸੁਣ ਰਹੀ, ਬਾਅਦ ਵਿੱਚ ਕਨਫਰਮ, ਬਾਅਦ ਵਿੱਚ ਪੱਕਾ, ਬਾਅਦ ਵਿੱਚ ਦੱਸ*, ਪੱਕਾ ਨਹੀਂ"),
    ("gu", "open: હજી નક્કી નથી, નક્કી નથી, નક્કી નથી કર્યું, ફક્ત સાંભળ*, ખાલી સાંભળ*, પછી કન્ફર્મ, પછી નક્કી, પછી જણાવ*"),
    ("or", "open: ସ୍ଥିର କରିନାହିଁ, ସ୍ଥିର କରିନି, ନିଷ୍ପତ୍ତି ନେଇନାହିଁ, ନିଷ୍ପତ୍ତି ନେଇନି, କେବଳ ଶୁଣୁଥିଲି, ପରେ କନଫର୍ମ, ପରେ ନିଶ୍ଚିତ, ପରେ ଜଣାଇ*, ନିଶ୍ଚିତ ନୁହେଁ"),
    ("ta", "open: இன்னும் முடிவு, முடிவு பண்ணல, முடிவு செய்யவில்லை, சும்மா கேட்டுட்டு, அப்புறம் கன்ஃபார்ம், பிறகு உறுதி, அப்புறம் சொல்*, பிறகு சொல்*, உறுதியில்லை, உறுதி இல்லை"),
    ("te", "open: నిర్ణయించుకోలేదు, ఇంకా నిర్ణయించుకోలేదు, ఇంకా డిసైడ్, ఊరికే వింటున్నా*, తర్వాత కన్ఫర్మ్, తర్వాత చెప్తా*, తర్వాత చెబుతా*, ఖచ్చితంగా తెలియదు"),
    ("kn", "open: ಇನ್ನೂ ನಿರ್ಧರಿಸಿಲ್ಲ, ನಿರ್ಧರಿಸಿಲ್ಲ, ನಿರ್ಧಾರ ಮಾಡಿಲ್ಲ, ಸುಮ್ಮನೆ ಕೇಳ*, ಆಮೇಲೆ ಕನ್ಫರ್ಮ್, ನಂತರ ಖಚಿತ*, ಆಮೇಲೆ ಹೇಳ*, ಖಚಿತವಿಲ್ಲ, ಖಚಿತ ಇಲ್ಲ"),
    ("ml", "open: തീരുമാനിച്ചിട്ടില്ല, തീരുമാനിച്ചില്ല, ഇതുവരെ തീരുമാനിച്ചിട്ടില്ല, വെറുതെ കേൾക്ക*, പിന്നെ കൺഫേം, പിന്നീട് ഉറപ്പ*, പിന്നെ പറയ*, ഉറപ്പില്ല, ഉറപ്പായിട്ടില്ല"),
    ("si", "open: තීරණය කළේ නැහැ, තීරණය කරලා නැහැ, තාම තීරණය, නිකන් අහගෙන, පස්සේ කන්ෆර්ම්, පස්සේ තහවුරු, පස්සේ කියන්නම්, ෂුවර් නැහැ, ස්ථිර නැහැ"),
    ("ru", "open: ещё не решил, ещё не решила, не решил, не решила, не определился, не определилась, просто слушал, просто слушала, просто слушаю, оставьте открытым, оставим открытым, пока не точно, не точно, не уверен, не уверена, подтвержу позже, подтвержу потом, позже подтвержу, потом подтвержу, перезвоню и подтвержу, перезвоню подтвердить, без обязательств
hold: начальник*, шеф*, хозяин*, хозяйк*, жду подтверждения, буду ждать подтверждения
light: хотел узнать, хотела узнать, хотел спросить, хотела спросить, хочу спросить, хотел уточнить, хотела уточнить, можно спросить, вопрос
fixed: тринадцать=13:00, четырнадцать=14:00, пятнадцать=15:00, шестнадцать=16:00, семнадцать=17:00, восемнадцать=18:00, девятнадцать=19:00
unsure: вероятно, наверно, кажется, вроде"),
    ("uk", "open: ще не вирішив, ще не вирішила, не вирішив, не вирішила, не визначився, не визначилась, не визначилася, просто слухав, просто слухала, просто слухаю, залиште відкритим, поки не точно, не точно, не впевнений, не впевнена, підтверджу пізніше, підтверджу потім, пізніше підтверджу, потім підтверджу
hold: шеф*, керівник*, начальник*, власник*
light: хотів запитати, хотіла запитати, хотів спитати, хотіла спитати, хочу запитати, хотів уточнити, хотіла уточнити, питання
fixed: тринадцята=13:00, чотирнадцята=14:00, п'ятнадцята=15:00, шістнадцята=16:00, сімнадцята=17:00, вісімнадцята=18:00, дев'ятнадцята=19:00, двадцята=20:00, тринадцяту=13:00, чотирнадцяту=14:00, п'ятнадцяту=15:00, шістнадцяту=16:00, сімнадцяту=17:00, вісімнадцяту=18:00, дев'ятнадцяту=19:00, двадцяту=20:00, тринадцятій=13:00, чотирнадцятій=14:00, п'ятнадцятій=15:00, шістнадцятій=16:00, сімнадцятій=17:00, вісімнадцятій=18:00, дев'ятнадцятій=19:00, двадцятій=20:00
unsure: здається, ймовірно, наче"),
    ("be", "open: яшчэ не вырашыў, яшчэ не вырашыла, не вырашыў, не вырашыла, проста слухаў, проста слухала, пакуль не дакладна, не ўпэўнены, не ўпэўнена, пацверджу пазней, пазней пацверджу, потым пацверджу
hold: шэф*, начальнік*, гаспадар*
light: хацеў спытаць, хацела спытаць, пытанне
unsure: напэўна, здаецца"),
    ("bg", "open: още не съм решил, още не съм решила, не съм решил, не съм решила, просто слушах, само слушах, само слушам, оставете го отворено, не е сигурно, не съм сигурен, не съм сигурна, ще потвърдя по-късно, ще потвърдя после, по-късно ще потвърдя, после ще потвърдя
hold: шеф*, собственик*, началник*, ще ти звънна, ще ви звънна, ще ти се обадя, ще ви се обадя, чакам да ми звъннеш, чакам да ми звъннете, ще го погледна
light: исках да попитам, да ви попитам, да ви питам, да те питам, един въпрос
fixed: тринадесет=13:00, четиринадесет=14:00, петнадесет=15:00, шестнадесет=16:00, седемнадесет=17:00, осемнадесет=18:00, деветнадесет=19:00
unsure: вероятно, май, мисля че"),
    ("mk", "open: уште не сум решил, уште не сум решила, не сум решил, не сум решила, само слушав, само слушам, оставете го отворено, не е сигурно, не сум сигурен, не сум сигурна, ќе потврдам подоцна, подоцна ќе потврдам, после ќе потврдам
hold: газда*, шеф*, сопственик*
light: да ве прашам, само да ве прашам, едно прашање
unsure: веројатно, мислам дека"),
    ("sr", "open: још нисам одлучио, још нисам одлучила, нисам одлучио, нисам одлучила, само сам слушао, само сам слушала, само слушам, оставите отворено, није сигурно, нисам сигуран, нисам сигурна, потврдићу касније, касније ћу потврдити, потврдићу после
hold: шеф*, газда*, власник*
light: да вас питам, једно питање
fixed: тринаест=13:00, четрнаест=14:00, петнаест=15:00, шеснаест=16:00, седамнаест=17:00, осамнаест=18:00, деветнаест=19:00
unsure: вероватно, ваљда, мислим да"),
    ("mn", "open: хараахан шийдээгүй, шийдээгүй байна, шийдээгүй, зүгээр сонсож, дараа баталгаажуул*, дараа нь баталгаажуул*, дараа хэлье, дараа хэлнэ, тодорхойгүй
hold: дарга*, эзэн*
light: нэг асуулт, асуух юм байна"),
    ("kk", "open: әлі шешкен жоқпын, шешкен жоқпын, әлі шешпедім, шешпедім, жай тыңдап, кейін растаймын, кейін растайын, кейін айтамын, нақты емес, сенімді емеспін
hold: бастық*, қожайын*
light: бір сұрақ, сұрайын деп едім
unsure: шамасы"),
    ("el", "open: δεν έχω αποφασίσει, δεν αποφάσισα, απλώς άκουγα, απλά άκουγα, μόνο άκουγα, να το αφήσω ανοιχτό, αφήστε το ανοιχτό, αφήσουμε ανοιχτό, το αφήνω ανοιχτό, χωρίς δέσμευση, χωρίς να δεσμευτ*, δεν είμαι σίγουρος, δεν είμαι σίγουρη, δεν είναι σίγουρο, θα το επιβεβαιώσω αργότερα, θα επιβεβαιώσω αργότερα, επιβεβαιώνω αργότερα, θα σας επιβεβαιώσω
off: απελευθέρωσα, το αφήνουμε ελεύθερο, την ελευθέρωσα
hold: αφεντικ*, υπεύθυν*, το αφεντικό
light: ήθελα να ρωτήσω, να σας ρωτήσω, μια ερώτηση
unsure: μάλλον, νομίζω, πιθανόν, πιθανώς"),
    ("ka", "open: ჯერ არ გადამიწყვეტია, არ გადამიწყვეტია, ვერ გადავწყვიტე, უბრალოდ ვუსმენდი, მხოლოდ ვუსმენდი, მოგვიანებით დავადასტურებ, მერე დავადასტურებ, შემდეგ დავადასტურებ, არ ვარ დარწმუნებული, ზუსტად არ ვიცი, გადავიფიქრე
hold: უფროს*, მფლობელ*
ok: იყოს, იყოს მაშინ, ჩამწერეთ, ზუსტად
light: ერთი კითხვა, მინდოდა მეკითხა
clock: საათსა
unsure: ალბათ"),
    ("hy", "open: դեռ չեմ որոշել, չեմ որոշել, միայն լսում էի, ուղղակի լսում էի, հետո կհաստատեմ, ավելի ուշ կհաստատեմ, վստահ չեմ, դեռ հստակ չէ, հստակ չէ
hold: շեֆ*, տնօրեն*, ղեկավար*
light: ուզում էի հարցնել, մի հարց
light: մի հատ, որ չմոռանամ
unsure: երևի, կարծում եմ, հավանաբար"),
    ("am", "open: ገና አልወሰንኩም, አልወሰንኩም, እየሰማሁ ብቻ, ብቻ እየሰማሁ, በኋላ አረጋግጣለሁ, በኋላ እነግርዎታለሁ, እርግጠኛ አይደለሁም
hold: አለቃ*
light: አንድ ጥያቄ"),
    ("th", "open: ยังไม่ได้ตัดสินใจ, ยังไม่ตัดสินใจ, ยังไม่แน่ใจ, ยังไม่แน่นอน, ยังไม่ชัวร์, แค่ฟังอยู่, แค่ฟัง, เปิดไว้ก่อน, ไว้คอนเฟิร์ม, จะคอนเฟิร์มอีกที, คอนเฟิร์มอีกที, ยืนยันอีกที, จะยืนยันอีกครั้ง, ยืนยันทีหลัง, ค่อยยืนยัน, ไว้บอกอีกที
hold: เจ้านาย, หัวหน้า, เจ้าของร้าน
light: ขอถามหน่อย, ขอสอบถาม, อยากถามว่า, อยากสอบถาม
unsure: น่าจะ, คงจะ"),
    ("lo", "open: ຍັງບໍ່ໄດ້ຕັດສິນໃຈ, ຍັງບໍ່ຕັດສິນໃຈ, ຍັງບໍ່ແນ່ໃຈ, ຍັງບໍ່ແນ່, ພຽງແຕ່ຟັງ, ຢືນຢັນອີກທີ, ຈະຢືນຢັນພາຍຫຼັງ, ຢືນຢັນພາຍຫຼັງ, ຄ່ອຍຢືນຢັນ
hold: ເຈົ້ານາຍ, ຫົວໜ້າ
ok: ຢືນຢັນຕາມນັ້ນເລີຍ, ຢືນຢັນຕາມນັ້ນ
light: ຂໍຖາມແດ່, ຢາກຖາມ
unsure: ຄົງຈະ"),
    ("km", "open: មិនទាន់សម្រេចចិត្ត, មិនទាន់សម្រេច, មិនទាន់ច្បាស់, គ្រាន់តែស្តាប់, បញ្ជាក់ពេលក្រោយ, ចាំបញ្ជាក់, នឹងបញ្ជាក់ពេលក្រោយ, មិនប្រាកដ
hold: ថៅកែ, ប្រធាន
light: ចង់សួរ, សូមសួរ
unsure: ប្រហែលជា"),
    ("my", "open: မဆုံးဖြတ်ရသေး, မဆုံးဖြတ်သေး, နားထောင်နေတာပဲ, နောက်မှအတည်ပြု, နောက်မှကွန်ဖမ်း, မသေချာသေး, မသေချာဘူး
hold: သူဌေး, မန်နေဂျာ
yes: လုံးဝသေချာပါတယ်
come: လာခဲ့ပါမယ်, လာပါမယ်
light: အဲဒါဆို, အဲဒါဆိုရင်, မေးချင်လို့, မေးပါရစေ
ask: ပါနော်, သေချာပါနော်
unsure: ထင်တယ်"),
    ("vi", "open: chưa quyết định, chưa quyết, vẫn chưa quyết, chỉ nghe thôi, chỉ đang nghe, để ngỏ, cứ để mở, chưa chắc, chưa chắc chắn, xác nhận sau, xác nhận lại sau, báo lại sau, gọi lại xác nhận
hold: sếp, chủ tiệm, quản lý
light: cho em hỏi, cho tôi hỏi, cho anh hỏi, cho chị hỏi, em muốn hỏi, tôi muốn hỏi
unsure: chắc là, hình như"),
    ("id", "open: belum memutuskan, belum saya putuskan, belum diputuskan, cuma mendengarkan, hanya mendengarkan, cuma dengar, biarkan terbuka, belum pasti, belum yakin, nanti saya konfirmasi, saya konfirmasi nanti, saya konfirmasi lagi nanti, saya kabari lagi, nanti saya kabari
hold: bos, atasan, pemilik
come: nanti saya datang
light: mau tanya, mau nanya, ingin bertanya, boleh tanya, numpang tanya
unsure: sepertinya, kayaknya, rasanya"),
    ("ms", "open: belum buat keputusan, belum putuskan, belum pasti, belum confirm, cuma dengar, hanya dengar, nanti saya confirm, nanti saya sahkan, saya confirm nanti, nanti saya beritahu
hold: bos, majikan, pemilik
come: nanti saya datang
light: nama saya, nak tanya, boleh saya tanya
unsure: sepertinya, rasanya, nampaknya, rasa saya"),
    ("jv", "open: durung mutusake, durung mutuske, durung mesthi, mung ngrungokake, mung ngrungokne, mengko tak konfirmasi, mengko tak kabari
unsure: kadose, kayane"),
    ("fil", "open: hindi pa ako nakapagpasya, wala pa akong desisyon, hindi pa sigurado, di pa sigurado, hindi pa ako sigurado, nakikinig lang, iwan mong bukas, kumpirmahin ko mamaya, i confirm ko mamaya, ikokonpirma ko mamaya, sasabihan kita, sasabihan ko kayo, balikan kita, balikan ko kayo
hold: boss, amo, may ari
light: itanong ko lang, may tanong ako, may tanong
unsure: parang, yata, palagay ko"),
    ("ceb", "open: wala pa ko nakadesisyon, wala pa koy desisyon, dili pa sigurado, dili pa ko sigurado, naminaw lang, i confirm ra nako unya, mokumpirma ko unya, pahibaw on tika
unsure: murag"),
    ("it", "open: non ho ancora deciso, non ho deciso, devo ancora decidere, stavo solo ascoltando, ascoltavo solo, ascoltavo e basta, lasciamo aperto, lasciate aperto, lasci aperto, senza impegno, non è sicuro, non sono sicuro, non sono sicura, confermo dopo, confermo più tardi, confermo più avanti, poi confermo, poi le confermo, le confermo dopo, le confermerò, richiamo per confermare
hold: il capo, titolare, il responsabile
light: volevo chiedere, volevo chiederle, una domanda
unsure: suppongo, probabilmente, credo di sì, penso di sì"),
    ("ca", "open: encara no ho he decidit, no ho he decidit, no he decidit, només escoltava, només estava escoltant, deixem-ho obert, deixi-ho obert, deixa-ho obert, sense compromís, no és segur, no estic segur, no estic segura, ho confirmo més tard, ja ho confirmaré, ja li confirmaré, ja t'ho confirmaré, trucaré per confirmar
hold: el cap, la cap, l'encarregat
yes: entesos
ok: queda confirmat, em va genial, em va bé, em va súper bé
light: volia preguntar, una pregunta
unsure: suposo, probablement, crec que sí"),
    ("gl", "open: aínda non decidín, non decidín, só escoitaba, só estaba escoitando, déixao aberto, sen compromiso, non é seguro, non estou seguro, non estou segura, confirmo despois, confirmo máis tarde, xa confirmarei
hold: o xefe, a xefa
light: quería preguntar, unha pregunta
unsure: supoño, probablemente, creo que si"),
    ("ro", "open: nu m-am hotărât, nu m-am decis, încă nu m-am decis, doar ascultam, lăsați deschis, lasă deschis, fără obligații, nu e sigur, nu sunt sigur, nu sunt sigură, confirm mai târziu, vă confirm mai târziu, o să confirm mai târziu, confirm ulterior, revin cu confirmarea, sun să confirm
hold: șeful, șefa, patronul, patroana
light: voiam să întreb, vreau să întreb, o întrebare
unsure: probabil, cred că, presupun"),
    ("nl", "open: nog niet besloten, nog niet beslist, nog geen beslissing, nog niet uit, luisterde alleen, luisterde gewoon, laat het open, open laten, openlaten, vrijblijvend, nog niet zeker, niet zeker, bevestig het later, bevestig later, later bevestigen, laat het nog weten, laat nog weten
hold: de baas, uw baas, je baas, de eigenaar
light: wilde vragen, wou vragen, wil ik vragen, mag ik vragen, een vraag
unsure: waarschijnlijk, vermoedelijk, ik denk, ik neem aan"),
    ("af", "open: nog nie besluit, nie besluit nie, het net geluister, luister net, los dit oop, nog nie seker, nie seker nie, bevestig later, later bevestig, laat weet later
hold: die baas, die eienaar
light: wou vra, wil vra, n vraag
unsure: waarskynlik, ek dink, seker maar"),
    ("sv", "open: inte bestämt mig, inte bestämt, lyssnade bara, bara lyssnade, lämna det öppet, inte säkert, inte säker, bekräftar senare, bekräftar sen, återkommer med besked
hold: chefen, din chef, ägaren
light: ville fråga, undrar, en fråga
fixed: tretton=13:00, fjorton=14:00, femton=15:00, sexton=16:00, sjutton=17:00, arton=18:00, nitton=19:00
fixed: niotiden=9:00, tiotiden=10:00, elvatiden=11:00, tolvtiden=12:00, tolvstiden=12:00, ettiden=13:00, tvåtiden=14:00, tretiden=15:00, fyratiden=16:00, femtiden=17:00
unsure: förmodligen, antagligen, troligen, jag tror"),
    ("nb", "open: ikke bestemt meg, ikke bestemt, bare hørte på, bare hører på, hold det åpent, la det stå åpent, ikke sikkert, ikke sikker, bekrefter senere, bekrefter det senere, gir beskjed senere, kommer tilbake med svar
hold: sjefen, eieren
light: ville spørre, lurer på, et spørsmål
fixed: tretten=13:00, fjorten=14:00, femten=15:00, seksten=16:00, sytten=17:00, atten=18:00, nitten=19:00
fixed: nitiden=9:00, titiden=10:00, ellevetiden=11:00, tolvtiden=12:00, ettiden=13:00, totiden=14:00, tretiden=15:00, firetiden=16:00, femtiden=17:00
unsure: sannsynligvis, antakelig, antagelig, jeg tror"),
    ("da", "open: ikke besluttet, ikke besluttet mig, ikke bestemt mig, lyttede bare, lytter bare, lad det stå åbent, holde det åbent, ikke sikkert, ikke sikker, bekræfter senere, bekræfter det senere, giver besked senere, vender tilbage
hold: chefen, ejeren
light: ville spørge, et spørgsmål
fixed: tretten=13:00, fjorten=14:00, femten=15:00, seksten=16:00, sytten=17:00, atten=18:00, nitten=19:00
unsure: sandsynligvis, formentlig, jeg tror"),
    ("is", "open: ekki búinn að ákveða, ekki búin að ákveða, ekki ákveðið, var bara að hlusta, bara að hlusta, hafa það opið, ekki viss, ekki víst, staðfesti seinna, staðfesti það seinna, læt vita seinna
hold: yfirmaður*, eigandi*
light: vildi spyrja, ein spurning
unsure: líklega, sennilega, ég held"),
    ("fi", "open: en ole päättänyt, en ole vielä päättänyt, kuuntelin vain, vain kuuntelin, jätetään auki, jätä auki, ei ole varmaa, en ole varma, vahvistan myöhemmin, vahvistan sen myöhemmin, ilmoitan myöhemmin, palaan asiaan
hold: pomo*, omistaja*
light: halusin kysyä, haluaisin kysyä, yksi kysymys
unsure: varmaan, luultavasti, todennäköisesti, kai"),
    ("et", "open: pole veel otsustanud, ei ole otsustanud, pole otsustanud, lihtsalt kuulasin, kuulasin ainult, jätame lahtiseks, jätke lahtiseks, pole kindel, ei ole kindel, kinnitan hiljem, kinnitan selle hiljem, annan hiljem teada
hold: ülemus*, šeff, omanik*
light: tahtsin küsida, üks küsimus
unsure: ilmselt, arvatavasti, tõenäoliselt, ma arvan"),
    ("hu", "open: még nem döntöttem, nem döntöttem el, nem döntöttem, csak hallgattam, csak hallgatom, hagyjuk nyitva, hagyja nyitva, nem biztos, nem vagyok biztos, később megerősítem, majd megerősítem, később visszajelzek, majd visszajelzek, később szólok
hold: főnök*, tulajdonos*
light: azt szeretném kérdezni, szeretném megkérdezni, meg akartam kérdezni, egy kérdés
fixed: tizenhárom=13:00, tizennégy=14:00, tizenöt=15:00, tizenhat=16:00, tizenhét=17:00, tizennyolc=18:00, tizenkilenc=19:00
unsure: valószínűleg, azt hiszem, gondolom"),
    ("pl", "open: jeszcze nie zdecydowałem, jeszcze nie zdecydowałam, nie zdecydowałem, nie zdecydowałam, tylko słuchałem, tylko słuchałam, tylko słucham, zostawmy otwarte, proszę zostawić otwarte, bez zobowiązań, to nie jest pewne, nie jestem pewien, nie jestem pewna, jeszcze niepewne, potwierdzę później, później potwierdzę, potem potwierdzę, dam znać później, oddzwonię i potwierdzę
hold: szef*, właściciel*
ok: idealnie
light: chciałem zapytać, chciałam zapytać, chcę zapytać, mam pytanie
fixed: trzynasta=13:00, czternasta=14:00, piętnasta=15:00, szesnasta=16:00, siedemnasta=17:00, osiemnasta=18:00, dziewiętnasta=19:00, dwudziesta=20:00, trzynastej=13:00, czternastej=14:00, piętnastej=15:00, szesnastej=16:00, siedemnastej=17:00, osiemnastej=18:00, dziewiętnastej=19:00, dwudziestej=20:00, trzynastą=13:00, czternastą=14:00, piętnastą=15:00, szesnastą=16:00, siedemnastą=17:00, osiemnastą=18:00, dziewiętnastą=19:00, dwudziestą=20:00
unsure: prawdopodobnie, raczej, myślę że"),
    ("cs", "open: nerozhodl jsem se, nerozhodla jsem se, jsem se nerozhodl, jsem se nerozhodla, jen jsem poslouchal, jen jsem poslouchala, jen poslouchám, nechte to otevřené, nechme to otevřené, nezávazně, není to jisté, nejsem si jistý, nejsem si jistá, potvrdím později, později potvrdím, potvrdím to později, dám vědět později
hold: šéf*, majitel*
light: se chci zeptat, chtěl jsem se zeptat, chtěla jsem se zeptat, chci se zeptat, mám otázku
fixed: třináct=13:00, čtrnáct=14:00, patnáct=15:00, šestnáct=16:00, sedmnáct=17:00, osmnáct=18:00, devatenáct=19:00
unsure: pravděpodobně, snad, myslím že"),
    ("sk", "open: som sa nerozhodol, som sa nerozhodla, nerozhodol som sa, nerozhodla som sa, len som počúval, len som počúvala, len počúvam, nechajte to otvorené, nechajme to otvorené, nezáväzne, nie je to isté, nie som si istý, nie som si istá, potvrdím neskôr, neskôr potvrdím, potvrdím to neskôr, dám vedieť neskôr
hold: šéf*, majiteľ*
light: sa chcem opýtať, chcel som sa opýtať, chcela som sa opýtať, chcem sa opýtať, mám otázku
fixed: trinástej=13:00, štrnástej=14:00, pätnástej=15:00, šestnástej=16:00, sedemnástej=17:00, osemnástej=18:00, devätnástej=19:00
unsure: pravdepodobne, snáď, azda, myslím že"),
    ("sl", "open: še nisem odločen, še nisem odločena, nisem se odločil, nisem se odločila, se še nisem odločil, se še nisem odločila, samo poslušal sem, samo poslušala sem, samo poslušam, pustite odprto, ni še sigurno, nisem prepričan, nisem prepričana, potrdim kasneje, potrdil bom kasneje, potrdila bom kasneje, kasneje potrdim
hold: šef*, lastnik*
light: da vas vprašam, sem hotel vprašati, sem hotela vprašati, me zanima, eno vprašanje
fixed: trinajstih=13:00, štirinajstih=14:00, petnajstih=15:00, šestnajstih=16:00, sedemnajstih=17:00, osemnajstih=18:00, devetnajstih=19:00
unsure: verjetno, najbrž, mislim da"),
    ("hr", "open: još nisam odlučio, još nisam odlučila, nisam odlučio, nisam odlučila, samo sam slušao, samo sam slušala, samo slušam, ostavite otvoreno, nije sigurno, nisam siguran, nisam sigurna, potvrdit ću kasnije, kasnije ću potvrditi, potvrdiću kasnije, javit ću naknadno
hold: šef*, gazda*, vlasnik*
light: da vas pitam, htio bih pitati, htjela bih pitati, volio znati, voljela znati, jedno pitanje
fixed: trinaest=13:00, četrnaest=14:00, petnaest=15:00, šesnaest=16:00, sedamnaest=17:00, osamnaest=18:00, devetnaest=19:00
unsure: vjerojatno, vjerovatno, valjda, mislim da"),
    ("sq", "open: nuk kam vendosur, ende nuk kam vendosur, s'kam vendosur, vetëm po dëgjoja, thjesht po dëgjoja, lëreni të hapur, nuk është e sigurt, nuk jam i sigurt, nuk jam e sigurt, e konfirmoj më vonë, do ta konfirmoj më vonë, konfirmoj më vonë
hold: shefi, shefin, pronari, pronarin
light: doja të pyesja, një pyetje
unsure: ndoshta, besoj, mbase"),
    ("lt", "open: dar neapsisprendžiau, neapsisprendžiau, dar nenusprendžiau, nenusprendžiau, tik klausiausi, tik klausau, palikime atvirą, palikite atvirą, dar neaišku, nesu tikras, nesu tikra, patvirtinsiu vėliau, vėliau patvirtinsiu, pranešiu vėliau
hold: vadov*, šef*, savinink*
light: norėjau paklausti, vienas klausimas
unsure: tikriausiai, turbūt, manau"),
    ("lv", "open: vēl neesmu izlēmis, vēl neesmu izlēmusi, neesmu izlēmis, neesmu izlēmusi, tikai klausījos, tikai klausos, atstājiet atvērtu, nav droši, neesmu drošs, neesmu droša, apstiprināšu vēlāk, vēlāk apstiprināšu, paziņošu vēlāk
hold: priekšniek*, šef*, īpašniek*
light: gribēju pajautāt, viens jautājums
unsure: laikam, droši vien, domāju ka"),
    ("tr", "open: henüz karar vermedim, daha karar vermedim, karar vermedim, sadece dinliyordum, sadece dinliyorum, açık bırakın, açık kalsın, kesin değil, henüz kesin değil, emin değilim, sonra teyit, sonra teyit ederim, daha sonra teyit, sonra onaylarım, sonra haber veririm
hold: patron*, müdür*, şef*
yes: tam olarak
ok: o şekilde
light: sormak istiyorum, bir şey sorayım, bir şey soracaktım, bir soru
unsure: herhalde, galiba, sanırım, muhtemelen"),
    ("az", "open: hələ qərar verməmişəm, qərar verməmişəm, sadəcə dinləyirdim, sadəcə qulaq asırdım, açıq qalsın, dəqiq deyil, hələ dəqiq deyil, əmin deyiləm, sonra təsdiqləyərəm, sonra təsdiq edərəm, sonra xəbər verərəm
hold: müdir*, rəis*, sahib*
idiom: problem deyil
light: başa düşürəm, soruşmaq istəyirəm, bir şey soruşum, bir sual
unsure: yəqin, deyəsən, məncə, ehtimal ki"),
    ("eu", "open: ez dut erabaki, oraindik ez dut erabaki, entzuten bakarrik, entzuten ari nintzen, zabalik utzi, ez da segurua, ez nago ziur, gero baieztatuko dut, geroago baieztatuko dut, gero esango dizut
hold: nagusia, jabea
light: galdera bat, galdetu nahi nuen
unsure: ziurrenik, uste dut"),
    ("sw", "open: bado sijaamua, sijaamua, nilikuwa nasikiliza tu, nasikiliza tu, acha wazi, si hakika, sina uhakika, nitathibitisha baadaye, nitakujulisha baadaye, nitathibitisha kesho
hold: bosi, mmiliki
light: swali moja, nilitaka kuuliza
unsure: nadhani, huenda"),
];
