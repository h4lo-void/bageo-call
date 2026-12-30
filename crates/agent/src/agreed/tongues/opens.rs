// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! They have not made up their mind, in the languages of [`super::words`] and written the
//! same way: not decided or not sure yet, only listening, to be left open, or confirmed
//! another time. No yes while it is there, and said once a time is set it is not set any
//! more ([`super::super::undecided_since`]). "I'll call you" is not here: that may be about
//! anything. The core languages have it in [`super::super::about`].
//!
//! And what else goes with an answer: `boss` has whose word it still takes,
//! `light` and `wonders` that they have a question for us, which is none to somebody else
//! first (whatever else is in the sentence of the second), and
//! `maybe` how one says that it probably will do.

pub(super) const OPENS: &[(&str, &str)] = &[
    ("ar", "open: لسه ما قررت, لسا ما قررت, ما قررت, لم أقرر, مقررتش, لسه مقررتش, مش متأكد, مش متأكدة, مو متأكد, مو متأكدة, لست متأكدا, مو أكيد, مش أكيد, كنت بسمع بس, بس بسمع, بس كنت أسمع, خليه مفتوح, خليها مفتوحة, بدون التزام, أأكد لك بعدين, أأكدلك بعدين, بأكد لك بعدين, بأكدلك بعدين, هأكد لك بعدين, هأكدلك بعدين, راح أأكد لك, سأؤكد لاحقا, سأؤكد لك لاحقا
boss: المسؤول, المدير
yes: يا ريت طبعا, طبعا, مظبوط, مزبوط, مضبوط
ok: أكد, أكدلي, أكد لي, اعتمد, نعتمد, مناسبني
idiom: ما عندي مشكلة
light: كنت عايز أستفسر, كنت عايزة أستفسر, أستفسر, بدي أسأل, حابب أسأل, بغيت أسأل, ممكن أسأل, عندي سؤال, سؤال
maybe: أظن, أظنه, أظنها, أعتقد, على ما أظن, غالبا
idiom: لا تنسى, لا تنسي, ما تنسى, ما تنساش, عشان ما أنسى, عشان منساش
open: لا تحجز الحين, لا تثبته الحين, خلينا ما نثبت, ما تحجزش دلوقتي, لا تأكده الحين
yes: يا ريت
light: لو ممكن, إذا ممكن, اذا ممكن, لو سمحت
hold: لازم أسأل, لازم اسأل, أسأل زوج*, أسأل أهل*, أسأل مدير*
maybe: مبدئيا, مبدئياً, بشكل مبدئي, مؤقتا
open: بخبرك بكرة, أخبرك بكرة, هقولك بكرة, أرد لك خبر, برد لك خبر, أستنى الجدول, مستني الرد
maybe: تقريبا كذا, تقريبا كده, يعني تقريبا
nums: الوحدة | الجوج, جوج | التلاتة, تلاتة | الربعة | الخمسة | الستة | السبعة | التمنية, تمنية | التسعود, تسعود | العشرة | الحداش, حداش | الطناش, طناش
pm: دالعشية, د العشية, العشية, فالعشية
am: دالصباح, د الصباح, فالصباح"),
    ("fa", "open: هنوز تصمیم نگرفتم, تصمیم نگرفتم, تصمیم نگرفته‌ام, فقط گوش میدادم, فقط گوش می‌دادم, مطمئن نیستم, هنوز معلوم نیست, هنوز قطعی نیست, قطعی نیست, بعدا تایید میکنم, بعداً تأیید می‌کنم, بعدا تایید می‌کنم, بعدا قطعی
boss: رئیس, مدیر, مسئول
light: می‌خواستم بپرسم, میخواستم بپرسم, یه سوال, یک سوال
maybe: احتمالا, احتمالاً, فکر کنم, به نظرم
wonders: می‌خواستم بدونم, میخواستم بدونم, می‌خوام بپرسم, میخوام بپرسم, سوال داشتم
idiom: یادتون نره, یادتان نرود, یادم نره, فراموش نکنید
open: فعلا ثبت نکن*, فعلاً ثبت نکن*, هنوز ثبت نکن*, فعلا قطعیش نکن*
light: اگر ممکنه, اگه ممکنه, اگه میشه, اگر میشه
maybe: فعلا بله, فعلاً بله, موقتا, موقتاً, اصولا, تا حدودی
maybe: کم و بیش, تقریبا همین"),
    ("ur", "open: ابھی فیصلہ نہیں, فیصلہ نہیں کیا, ابھی طے نہیں, صرف سن رہا, صرف سن رہی, بس سن رہا, بس سن رہی, بعد میں کنفرم, بعد میں تصدیق, بعد میں بتا, بعد میں بتاؤں گا, بعد میں بتاؤں گی, پکا نہیں, ابھی پکا نہیں, یقین نہیں
boss: مالک, باس, مینیجر
ok: پکا سمجھ لیں, پکا سمجھیں, سمجھ لیں, پکا کر دیں, فائنل کر دیں
light: پوچھنا تھا, ایک سوال, پوچھنا چاہتا, پوچھنا چاہتی
maybe: غالبا, غالباً
wonders: یہ بتائیے, یہ بتائیں, پوچھنا تھا کہ, جاننا چاہتا, جاننا چاہتی
idiom: بھولیے گا نہیں, بھولنا نہیں, بھول نہ جاؤں
open: ابھی بک نہ, ابھی پکا نہ, ابھی فائنل نہ
light: اگر ہو سکے, اگر ممکن ہو
maybe: فی الحال ہاں, اصولی طور پر, عارضی طور پر
maybe: کم و بیش, تقریباً ایسا"),
    ("ps", "open: لا مې پرېکړه نه ده کړې, پرېکړه نه ده, پریکړه نه ده, پرېکړه مې نه ده, یوازې اورم, یوازې مې اورېدل, وروسته به تایید, وروسته تایید, لا معلومه نه ده, ډاډه نه یم
light: یوه پوښتنه لرم, یو پوښتنه لرم, پوښتنه لرم"),
    ("sd", "open: اڃا فيصلو نه, فيصلو نه ڪيو, رڳو ٻڌي رهيو, رڳو ٻڌي رهي, بعد ۾ ڪنفرم, بعد ۾ تصديق, پڪ ناهي, پڪ نه آهي"),
    ("he", "open: עוד לא החלטתי, לא החלטתי, עדיין לא החלטתי, רק הקשבתי, רק מקשיב, רק מקשיבה, תשאיר פתוח, תשאירי פתוח, להשאיר פתוח, תשאיר את זה פתוח, בלי התחייבות, לא סגור, עוד לא סגור, אאשר אחר כך, אאשר מאוחר יותר, אאשר בהמשך, לא בטוח, לא בטוחה
boss: הבוס, המנהל, המנהלת
light: רציתי לשאול, שאלה, יש לי שאלה
maybe: כנראה, נראה לי, אני חושב, אני חושבת
wonders: רציתי גם לשאול, רציתי לדעת, אני רוצה לשאול, רוצה לשאול
idiom: אל תשכח, אל תשכחי, שלא אשכח, לא לשכוח
open: עוד לא לסגור, אל תסגור עדיין, אל תסגרי עדיין, בוא לא נסגור
light: אם אפשר, אם זה אפשרי
maybe: בעיקרון, באופן עקרוני, בינתיים כן, זמנית
open: אגיד לך מחר, אעדכן מחר, אודיע לך, מחכה לתשובה, מחכה לסידור עבודה
maybe: פחות או יותר, בערך ככה"),
    ("hi", "open: अभी तय नहीं, तय नहीं किया, तय नहीं, फैसला नहीं, फ़ैसला नहीं, बस सुन रहा, बस सुन रही, सिर्फ सुन रहा, सिर्फ सुन रही, बाद में कन्फर्म, बाद में कंफर्म, बाद में पक्का, बाद में बता*, पक्का नहीं, खुला रखिए, खुला रखें
boss: बॉस, मालिक, मैनेजर
light: पूछना था, एक सवाल, पूछना चाहता, पूछना चाहती
maybe: संभवतः, मेरे ख्याल से
wonders: ये बताइए, यह बताइए, पूछना था कि, जानना चाहता, जानना चाहती, जानना था
idiom: भूलिएगा मत, भूलना मत, भूल न जाऊं, भूल ना जाऊं, भूलिए मत
open: अभी बुक मत, अभी पक्का मत, अभी फाइनल मत, अभी कन्फर्म मत
yes: यस, एग्ज़ैक्टली, परफेक्ट, करेक्ट, राइट
light: अगर हो सके, अगर मुमकिन हो, अगर संभव हो
maybe: फिलहाल हाँ, फ़िलहाल हाँ, फिलहाल के लिए, अस्थायी
maybe: लगभग ऐसा ही, मोटे तौर पर"),
    ("hi-latn", "open: tay nahi, tay nahin, decide nahi, decide nahin, bas sun raha, bas sun rahi, sirf sun raha, sirf sun rahi, baad mein confirm, baad me confirm, baad mein bata*, baad me bata*, pakka nahi, pakka nahin
boss: boss, malik, manager
light: poochna tha, puchna tha, ek sawal"),
    ("mr", "open: अजून ठरवलं नाही, ठरवलं नाही, ठरवले नाही, ठरलं नाही, फक्त ऐकत होतो, फक्त ऐकत होते, नंतर कन्फर्म, नंतर सांग*, नक्की नाही, अजून नक्की नाही
boss: बॉस, मालक, मॅनेजर
light: विचारायचं होतं, एक प्रश्न"),
    ("ne", "open: अझै निर्णय, निर्णय गरेको छैन, टुंगो लागेको छैन, सुनिरहेको मात्र, सुनेको मात्र, पछि कन्फर्म, पछि पक्का, पछि भन्छु, पक्का छैन, निश्चित छैन
boss: मालिक, म्यानेजर
light: सोध्नु थियो, एउटा प्रश्न
wonders: सोध्न मन थियो, सोध्न खोजेको, एउटा कुरा सोध्नु
idiom: नबिर्सनुस्, नबिर्सनुहोस्, नबिर्सियोस्
light: सम्भव भए, मिल्छ भने
maybe: अहिलेलाई, अस्थायी
yes: भने जस्तै
come: भेटौं, भेटौँ, आउँछु"),
    ("bn", "open: এখনো ঠিক করিনি, এখনও ঠিক করিনি, ঠিক করিনি, সিদ্ধান্ত নিইনি, সিদ্ধান্ত নেইনি, শুধু শুনছিলাম, পরে কনফার্ম, পরে নিশ্চিত, ফোন করে কনফার্ম, পরে জানাব, পরে জানাবো, পাকা কথা, এখনো নিশ্চিত না, নিশ্চিত নই, শিওর না
boss: মালিক, বস, ম্যানেজার
light: একটা প্রশ্ন, জানতে চাইছিলাম, জিজ্ঞেস করতে চাই
maybe: মনে হয়, সম্ভবত
wonders: জানতে চাই, জানতে চাচ্ছিলাম, একটা কথা জিজ্ঞেস, একটা কথা জিজ্ঞাসা
idiom: ভুলবেন না, ভুলে যাবেন না, ভুলে না যাই, ভুলো না
open: এখনই বুক করবেন না, এখন কনফার্ম করবেন না, এখনই কনফার্ম করবেন না
yes: ইয়েস, এক্সাক্টলি, পারফেক্ট, কারেক্ট, রাইট
light: যদি সম্ভব হয়, সম্ভব হলে
maybe: আপাতত, মোটামুটি হ্যাঁ, অস্থায়ীভাবে
maybe: মোটামুটি"),
    ("pa", "open: ਫ਼ੈਸਲਾ ਨਹੀਂ, ਫੈਸਲਾ ਨਹੀਂ, ਬੱਸ ਸੁਣ ਰਿਹਾ, ਬੱਸ ਸੁਣ ਰਹੀ, ਬਾਅਦ ਵਿੱਚ ਕਨਫਰਮ, ਬਾਅਦ ਵਿੱਚ ਪੱਕਾ, ਬਾਅਦ ਵਿੱਚ ਦੱਸ*, ਪੱਕਾ ਨਹੀਂ
hold: ਪੁੱਛਣਾ ਹੈ, ਪੁੱਛਾਂਗਾ, ਪੁੱਛਾਂਗੀ, ਪੁੱਛ ਕੇ"),
    ("gu", "open: હજી નક્કી નથી, નક્કી નથી, નક્કી નથી કર્યું, ફક્ત સાંભળ*, ખાલી સાંભળ*, પછી કન્ફર્મ, પછી નક્કી, પછી જણાવ*"),
    ("or", "open: ସ୍ଥିର କରିନାହିଁ, ସ୍ଥିର କରିନି, ନିଷ୍ପତ୍ତି ନେଇନାହିଁ, ନିଷ୍ପତ୍ତି ନେଇନି, କେବଳ ଶୁଣୁଥିଲି, ପରେ କନଫର୍ମ, ପରେ ନିଶ୍ଚିତ, ପରେ ଜଣାଇ*, ନିଶ୍ଚିତ ନୁହେଁ"),
    ("ta", "open: இன்னும் முடிவு, முடிவு பண்ணல, முடிவு செய்யவில்லை, சும்மா கேட்டுட்டு, அப்புறம் கன்ஃபார்ம், பிறகு உறுதி, அப்புறம் சொல்*, பிறகு சொல்*, உறுதியில்லை, உறுதி இல்லை"),
    ("te", "open: నిర్ణయించుకోలేదు, ఇంకా నిర్ణయించుకోలేదు, ఇంకా డిసైడ్, ఊరికే వింటున్నా*, తర్వాత కన్ఫర్మ్, తర్వాత చెప్తా*, తర్వాత చెబుతా*, ఖచ్చితంగా తెలియదు"),
    ("kn", "open: ಇನ್ನೂ ನಿರ್ಧರಿಸಿಲ್ಲ, ನಿರ್ಧರಿಸಿಲ್ಲ, ನಿರ್ಧಾರ ಮಾಡಿಲ್ಲ, ಸುಮ್ಮನೆ ಕೇಳ*, ಆಮೇಲೆ ಕನ್ಫರ್ಮ್, ನಂತರ ಖಚಿತ*, ಆಮೇಲೆ ಹೇಳ*, ಖಚಿತವಿಲ್ಲ, ಖಚಿತ ಇಲ್ಲ"),
    ("ml", "open: തീരുമാനിച്ചിട്ടില്ല, തീരുമാനിച്ചില്ല, ഇതുവരെ തീരുമാനിച്ചിട്ടില്ല, വെറുതെ കേൾക്ക*, പിന്നെ കൺഫേം, പിന്നീട് ഉറപ്പ*, പിന്നെ പറയ*, ഉറപ്പില്ല, ഉറപ്പായിട്ടില്ല"),
    ("si", "open: තීරණය කළේ නැහැ, තීරණය කරලා නැහැ, තාම තීරණය, නිකන් අහගෙන, පස්සේ කන්ෆර්ම්, පස්සේ තහවුරු, පස්සේ කියන්නම්, ෂුවර් නැහැ, ස්ථිර නැහැ
wonders: අහන්න ඕන, අහන්න තියෙනවා"),
    ("ru", "open: ещё не решил, ещё не решила, не решил, не решила, не определился, не определилась, просто слушал, просто слушала, просто слушаю, оставьте открытым, оставим открытым, пока не точно, не точно, не уверен, не уверена, подтвержу позже, подтвержу потом, позже подтвержу, потом подтвержу, перезвоню и подтвержу, перезвоню подтвердить, без обязательств
boss: начальник*, шеф*, хозяин*, хозяйк*, жду подтверждения, буду ждать подтверждения
light: хотел узнать, хотела узнать, хотел спросить, хотела спросить, хочу спросить, хотел уточнить, хотела уточнить, можно спросить, вопрос
fixed: тринадцать=13:00, четырнадцать=14:00, пятнадцать=15:00, шестнадцать=16:00, семнадцать=17:00, восемнадцать=18:00, девятнадцать=19:00
maybe: вероятно, наверно, кажется, вроде
wonders: хотел спросить, хотела спросить, хотел узнать, хотела узнать, хочу спросить, хочу узнать, хотел уточнить, хотела уточнить, один вопрос, есть вопрос
idiom: не забудьте, не забудь, чтобы не забыть, чтоб не забыть, не забуду
open: пока не записывайте, пока не бронируйте, не закрепляйте, давайте пока не будем
light: если можно, если возможно, если не сложно, если не трудно
wonders: хотелось бы узнать, хотел бы узнать, хотела бы узнать, хотелось бы знать
maybe: в принципе, предварительно, ориентировочно, условно, пока так
open: завтра скажу, вам завтра скажу, потом скажу, позже скажу, дам знать, дам ответ, жду график, жду ответа, завтра отвечу, завтра сообщу
maybe: более менее, более-менее, примерно так"),
    ("uk", "open: ще не вирішив, ще не вирішила, не вирішив, не вирішила, не визначився, не визначилась, не визначилася, просто слухав, просто слухала, просто слухаю, залиште відкритим, поки не точно, не точно, не впевнений, не впевнена, підтверджу пізніше, підтверджу потім, пізніше підтверджу, потім підтверджу
boss: шеф*, керівник*, начальник*, власник*
light: хотів запитати, хотіла запитати, хотів спитати, хотіла спитати, хочу запитати, хотів уточнити, хотіла уточнити, питання
fixed: тринадцята=13:00, чотирнадцята=14:00, п'ятнадцята=15:00, шістнадцята=16:00, сімнадцята=17:00, вісімнадцята=18:00, дев'ятнадцята=19:00, двадцята=20:00, тринадцяту=13:00, чотирнадцяту=14:00, п'ятнадцяту=15:00, шістнадцяту=16:00, сімнадцяту=17:00, вісімнадцяту=18:00, дев'ятнадцяту=19:00, двадцяту=20:00, тринадцятій=13:00, чотирнадцятій=14:00, п'ятнадцятій=15:00, шістнадцятій=16:00, сімнадцятій=17:00, вісімнадцятій=18:00, дев'ятнадцятій=19:00, двадцятій=20:00
maybe: здається, ймовірно, наче
wonders: хотів запитати, хотіла запитати, хотів спитати, хотіла спитати, хочу запитати, хотів дізнатися, хотіла дізнатися, хочу спитати
idiom: не забудьте, не забудь, щоб не забути, не забуду
open: поки не записуйте, поки не бронюйте, давайте поки не будемо
light: якщо можна, якщо можливо, якщо не важко
wonders: хотів би дізнатися, хотіла б дізнатися, хотілося б дізнатися
maybe: в принципі, попередньо, орієнтовно, поки так
open: завтра скажу, потім скажу, пізніше скажу, дам знати, чекаю на графік, чекаю відповіді, завтра повідомлю
maybe: більш менш, більш-менш, приблизно так"),
    ("be", "open: яшчэ не вырашыў, яшчэ не вырашыла, не вырашыў, не вырашыла, проста слухаў, проста слухала, пакуль не дакладна, не ўпэўнены, не ўпэўнена, пацверджу пазней, пазней пацверджу, потым пацверджу
boss: шэф*, начальнік*, гаспадар*
light: хацеў спытаць, хацела спытаць, пытанне
maybe: напэўна, здаецца
wonders: хацеў запытаць, хацела запытаць, хачу спытаць, хацеў даведацца, хацела даведацца
idiom: не забудзьце, каб не забыцца, не забудзь
light: калі можна
maybe: у прынцыпе, папярэдне, пакуль так
open: заўтра скажу, потым скажу, дам ведаць, чакаю адказу
maybe: больш менш, больш-менш"),
    ("bg", "open: още не съм решил, още не съм решила, не съм решил, не съм решила, просто слушах, само слушах, само слушам, оставете го отворено, не е сигурно, не съм сигурен, не съм сигурна, ще потвърдя по-късно, ще потвърдя после, по-късно ще потвърдя, после ще потвърдя
boss: шеф*, собственик*, началник*, ще ти звънна, ще ви звънна, ще ти се обадя, ще ви се обадя, чакам да ми звъннеш, чакам да ми звъннете, ще го погледна
light: исках да попитам, да ви попитам, да ви питам, да те питам, един въпрос
fixed: тринадесет=13:00, четиринадесет=14:00, петнадесет=15:00, шестнадесет=16:00, седемнадесет=17:00, осемнадесет=18:00, деветнадесет=19:00
maybe: вероятно, май, мисля че
wonders: исках да питам, искам да попитам, искам да ви попитам, искам да ви питам, имам въпрос
idiom: не забравяйте, не забравяй, да не забравя
open: не записвайте още, още не записвайте, нека не го затваряме
light: ако може, ако е възможно
wonders: бих искал да знам, бих искала да знам
maybe: по принцип, засега, предварително, временно
open: утре ще ви кажа, ще ви кажа утре, после ще ви кажа, чакам отговор, чакам графика
maybe: горе долу, горе-долу, повече или по малко"),
    ("mk", "open: уште не сум решил, уште не сум решила, не сум решил, не сум решила, само слушав, само слушам, оставете го отворено, не е сигурно, не сум сигурен, не сум сигурна, ќе потврдам подоцна, подоцна ќе потврдам, после ќе потврдам
boss: газда*, шеф*, сопственик*
light: да ве прашам, само да ве прашам, едно прашање
maybe: веројатно, мислам дека
wonders: сакав да прашам, сакам да прашам, сакав да ве прашам, имам прашање
idiom: не заборавајте, да не заборавам
light: ако може
maybe: во принцип, засега, привремено
open: утре ќе ви кажам, ќе ви кажам утре, чекам одговор
maybe: повеќе или помалку, отприлика"),
    ("sr", "open: још нисам одлучио, још нисам одлучила, нисам одлучио, нисам одлучила, само сам слушао, само сам слушала, само слушам, оставите отворено, није сигурно, нисам сигуран, нисам сигурна, потврдићу касније, касније ћу потврдити, потврдићу после
boss: шеф*, газда*, власник*
light: да вас питам, једно питање
fixed: тринаест=13:00, четрнаест=14:00, петнаест=15:00, шеснаест=16:00, седамнаест=17:00, осамнаест=18:00, деветнаест=19:00
maybe: вероватно, ваљда, мислим да
wonders: хтео сам да питам, хтела сам да питам, желео сам да питам, желела сам да питам, имам питање
idiom: не заборавите, да не заборавим
open: немојте још, немојмо још
light: ако може
maybe: у принципу, за сада, оквирно, привремено
open: сутра ћу вам рећи, јавићу сутра, чекам одговор, чекам распоред
idiom: нема везе, ма нема везе
maybe: мање више, мање-више, отприлике"),
    ("mn", "open: хараахан шийдээгүй, шийдээгүй байна, шийдээгүй, зүгээр сонсож, дараа баталгаажуул*, дараа нь баталгаажуул*, дараа хэлье, дараа хэлнэ, тодорхойгүй
boss: дарга*, эзэн*
light: нэг асуулт, асуух юм байна
wonders: асуух гэ юм, нэг зүйл асуух, асуух гэсэн юм, асуух гэсэн
idiom: битгий мартаарай, мартахгүйн
maybe: түр зуур, ерөнхийдөө"),
    ("kk", "open: әлі шешкен жоқпын, шешкен жоқпын, әлі шешпедім, шешпедім, жай тыңдап, кейін растаймын, кейін растайын, кейін айтамын, нақты емес, сенімді емеспін
boss: бастық*, қожайын*
light: бір сұрақ, сұрайын деп едім
maybe: шамасы
wonders: сұрағым келеді, бір нәрсе сұрайын
maybe: негізі, әзірге"),
    ("el", "open: δεν έχω αποφασίσει, δεν αποφάσισα, απλώς άκουγα, απλά άκουγα, μόνο άκουγα, να το αφήσω ανοιχτό, αφήστε το ανοιχτό, αφήσουμε ανοιχτό, το αφήνω ανοιχτό, χωρίς δέσμευση, χωρίς να δεσμευτ*, δεν είμαι σίγουρος, δεν είμαι σίγουρη, δεν είναι σίγουρο, θα το επιβεβαιώσω αργότερα, θα επιβεβαιώσω αργότερα, επιβεβαιώνω αργότερα, θα σας επιβεβαιώσω
off: απελευθέρωσα, το αφήνουμε ελεύθερο, την ελευθέρωσα
boss: αφεντικ*, υπεύθυν*, το αφεντικό
light: ήθελα να ρωτήσω, να σας ρωτήσω, μια ερώτηση
maybe: μάλλον, νομίζω, πιθανόν, πιθανώς
wonders: θα ήθελα να ρωτήσω, θα ήθελα επίσης να ρωτήσω, να σας κάνω μια ερώτηση, ήθελα επίσης να ρωτήσω
idiom: μην ξεχάσετε, μην ξεχάσεις, να μην ξεχάσω, να μην το ξεχάσω
open: μην το κλείσετε ακόμα, μην το κλείσεις ακόμα, ας μην το κλείσουμε
light: αν γίνεται, αν είναι δυνατόν, αν μπορείτε, εάν είναι δυνατόν
hold: πρέπει να ρωτήσω, θα ρωτήσω, να ρωτήσω τη, να ρωτήσω τον, να ρωτήσω στη
wonders: θα ήθελα να ξέρω, ήθελα να ξέρω
maybe: καταρχήν, κατ αρχήν, προσωρινά, για την ώρα ναι, θεωρητικά
open: θα σας πω αύριο, θα σας ενημερώσω, θα σε ενημερώσω, περιμένω απάντηση, περιμένω το πρόγραμμα
maybe: πάνω κάτω, περίπου έτσι, λίγο πολύ"),
    ("ka", "open: ჯერ არ გადამიწყვეტია, არ გადამიწყვეტია, ვერ გადავწყვიტე, უბრალოდ ვუსმენდი, მხოლოდ ვუსმენდი, მოგვიანებით დავადასტურებ, მერე დავადასტურებ, შემდეგ დავადასტურებ, არ ვარ დარწმუნებული, ზუსტად არ ვიცი, გადავიფიქრე
boss: უფროს*, მფლობელ*
ok: იყოს, იყოს მაშინ, ჩამწერეთ, ზუსტად
light: ერთი კითხვა, მინდოდა მეკითხა
clock: საათსა
maybe: ალბათ
wonders: მინდა გკითხოთ, მინდოდა მეკითხა, ერთი კითხვა მაქვს
idiom: არ დაგავიწყდეთ, არ დამავიწყდეს
light: თუ შეიძლება, თუ შესაძლებელია
maybe: პრინციპში, ჯერჯერობით, წინასწარ
maybe: მეტ ნაკლებად, მეტ-ნაკლებად"),
    ("hy", "open: դեռ չեմ որոշել, չեմ որոշել, միայն լսում էի, ուղղակի լսում էի, հետո կհաստատեմ, ավելի ուշ կհաստատեմ, վստահ չեմ, դեռ հստակ չէ, հստակ չէ
boss: շեֆ*, տնօրեն*, ղեկավար*
light: ուզում էի հարցնել, մի հարց
light: մի հատ, որ չմոռանամ
maybe: երևի, կարծում եմ, հավանաբար
wonders: ուզում եմ հարցնել, մի բան հարցնեմ, հարց ունեմ
idiom: չմոռանաք, չմոռանամ
light: եթե հնարավոր է, եթե կարելի է
hold: հարցնեմ, կհարցնեմ, պետք է հարցնեմ
maybe: սկզբունքորեն, առայժմ, նախնական
maybe: քիչ թե շատ, մոտավորապես"),
    ("am", "open: ገና አልወሰንኩም, አልወሰንኩም, እየሰማሁ ብቻ, ብቻ እየሰማሁ, በኋላ አረጋግጣለሁ, በኋላ እነግርዎታለሁ, እርግጠኛ አይደለሁም
boss: አለቃ*
light: አንድ ጥያቄ"),
    ("th", "open: ยังไม่ได้ตัดสินใจ, ยังไม่ตัดสินใจ, ยังไม่แน่ใจ, ยังไม่แน่นอน, ยังไม่ชัวร์, แค่ฟังอยู่, แค่ฟัง, เปิดไว้ก่อน, ไว้คอนเฟิร์ม, จะคอนเฟิร์มอีกที, คอนเฟิร์มอีกที, ยืนยันอีกที, จะยืนยันอีกครั้ง, ยืนยันทีหลัง, ค่อยยืนยัน, ไว้บอกอีกที
boss: เจ้านาย, หัวหน้า, เจ้าของร้าน
light: ขอถามหน่อย, ขอสอบถาม, อยากถามว่า, อยากสอบถาม
maybe: น่าจะ, คงจะ
idiom: อย่าลืม, จะได้ไม่ลืม, กันลืม
open: อย่าเพิ่งจอง, ยังไม่ต้องจอง, ยังไม่จอง, อย่าเพิ่งคอนเฟิร์ม
light: ถ้าเป็นไปได้, ถ้าได้, ถ้าสะดวก
maybe: เบื้องต้น, ชั่วคราว, คร่าวๆ, ตอนนี้เอาตามนี้ไปก่อน
open: เดี๋ยวบอกอีกที, พรุ่งนี้จะบอก, รอตารางงาน, รอคำตอบ
maybe: ประมาณนั้น, ราวๆ นั้น"),
    ("lo", "open: ຍັງບໍ່ໄດ້ຕັດສິນໃຈ, ຍັງບໍ່ຕັດສິນໃຈ, ຍັງບໍ່ແນ່ໃຈ, ຍັງບໍ່ແນ່, ພຽງແຕ່ຟັງ, ຢືນຢັນອີກທີ, ຈະຢືນຢັນພາຍຫຼັງ, ຢືນຢັນພາຍຫຼັງ, ຄ່ອຍຢືນຢັນ
boss: ເຈົ້ານາຍ, ຫົວໜ້າ
ok: ຢືນຢັນຕາມນັ້ນເລີຍ, ຢືນຢັນຕາມນັ້ນ
light: ຂໍຖາມແດ່, ຢາກຖາມ
maybe: ຄົງຈະ
wonders: ຢາກຖາມວ່າ, ຂໍຖາມຫນ່ອຍ
idiom: ຢ່າລືມ
light: ຖ້າເປັນໄປໄດ້
maybe: ເບື້ອງຕົ້ນ, ຊົ່ວຄາວ"),
    ("km", "open: មិនទាន់សម្រេចចិត្ត, មិនទាន់សម្រេច, មិនទាន់ច្បាស់, គ្រាន់តែស្តាប់, បញ្ជាក់ពេលក្រោយ, ចាំបញ្ជាក់, នឹងបញ្ជាក់ពេលក្រោយ, មិនប្រាកដ
boss: ថៅកែ, ប្រធាន
light: ចង់សួរ, សូមសួរ
maybe: ប្រហែលជា
wonders: ចង់សួរថា, សួរបន្តិច
idiom: កុំភ្លេច
light: បើអាច, ប្រសិនបើអាច
maybe: បណ្តោះអាសន្ន"),
    ("my", "open: မဆုံးဖြတ်ရသေး, မဆုံးဖြတ်သေး, နားထောင်နေတာပဲ, နောက်မှအတည်ပြု, နောက်မှကွန်ဖမ်း, မသေချာသေး, မသေချာဘူး
boss: သူဌေး, မန်နေဂျာ
yes: လုံးဝသေချာပါတယ်
come: လာခဲ့ပါမယ်, လာပါမယ်
light: အဲဒါဆို, အဲဒါဆိုရင်, မေးချင်လို့, မေးပါရစေ
ask: ပါနော်, သေချာပါနော်
maybe: ထင်တယ်
wonders: မေးချင်တာ, တစ်ခုမေးချင်, မေးစရာ
idiom: မမေ့ပါနဲ့, မမေ့နဲ့
light: ဖြစ်နိုင်ရင်, ရနိုင်ရင်
maybe: လောလောဆယ်, ယာယီ
light: ဒါဆိုရင်, ဒါဆို, ဒါဆိုလျှင်"),
    ("vi", "open: chưa quyết định, chưa quyết, vẫn chưa quyết, chỉ nghe thôi, chỉ đang nghe, để ngỏ, cứ để mở, chưa chắc, chưa chắc chắn, xác nhận sau, xác nhận lại sau, báo lại sau, gọi lại xác nhận
boss: sếp, chủ tiệm, quản lý
light: cho em hỏi, cho tôi hỏi, cho anh hỏi, cho chị hỏi, em muốn hỏi, tôi muốn hỏi
maybe: chắc là, hình như
idiom: đừng quên, khỏi quên, để không quên
open: khoan chốt, đừng chốt, chưa chốt, khoan đặt, đừng đặt vội
light: nếu được, nếu có thể
maybe: tạm thời, tạm vậy, về nguyên tắc, trên lý thuyết
open: mai em báo, mai tôi báo, để em bàn, để tôi bàn, đang chờ lịch, chờ chồng, chờ vợ
maybe: đại khái, tương đối"),
    ("id", "open: belum memutuskan, belum saya putuskan, belum diputuskan, cuma mendengarkan, hanya mendengarkan, cuma dengar, biarkan terbuka, belum pasti, belum yakin, nanti saya konfirmasi, saya konfirmasi nanti, saya konfirmasi lagi nanti, saya kabari lagi, nanti saya kabari
boss: bos, atasan, pemilik
come: nanti saya datang
light: mau tanya, mau nanya, ingin bertanya, boleh tanya, numpang tanya
maybe: sepertinya, kayaknya, rasanya
wonders: mau tanya, mau nanya, ingin bertanya, saya mau tanya
idiom: jangan lupa, biar nggak lupa, biar tidak lupa, supaya tidak lupa
open: jangan dulu, jangan dibooking dulu, jangan dipesan dulu, belum fix
light: kalau bisa, kalau boleh, jika memungkinkan
maybe: sementara begitu, sementara ini, untuk sementara, pada prinsipnya
open: besok saya kabari, nanti saya kabari, saya kabari lagi, menunggu jadwal, tunggu jadwal
boss: tunggu kabar, tunggu kabarnya, tunggu kepastian, menunggu kabar, tunggu konfirmasi
maybe: kurang lebih, kira kira begitu"),
    ("ms", "open: belum buat keputusan, belum putuskan, belum pasti, belum confirm, cuma dengar, hanya dengar, nanti saya confirm, nanti saya sahkan, saya confirm nanti, nanti saya beritahu
boss: bos, majikan, pemilik
come: nanti saya datang
light: nama saya, nak tanya, boleh saya tanya
maybe: sepertinya, rasanya, nampaknya, rasa saya
wonders: nak tanya, saya nak tanya, ingin bertanya
idiom: jangan lupa, supaya tak lupa
open: jangan tempah dulu, jangan sahkan dulu
maybe: saya rasa
light: kalau boleh, jika boleh
maybe: buat sementara, pada dasarnya, setakat ini
open: esok saya beritahu, nanti saya beritahu, tunggu jadual
boss: tunggu khabar, tunggu pengesahan
maybe: lebih kurang"),
    ("jv", "open: durung mutusake, durung mutuske, durung mesthi, mung ngrungokake, mung ngrungokne, mengko tak konfirmasi, mengko tak kabari
maybe: kadose, kayane"),
    ("fil", "open: hindi pa ako nakapagpasya, wala pa akong desisyon, hindi pa sigurado, di pa sigurado, hindi pa ako sigurado, nakikinig lang, iwan mong bukas, kumpirmahin ko mamaya, i confirm ko mamaya, ikokonpirma ko mamaya, sasabihan kita, sasabihan ko kayo, balikan kita, balikan ko kayo
boss: boss, amo, may ari
light: itanong ko lang, may tanong ako, may tanong
maybe: parang, yata, palagay ko
wonders: itatanong ko lang, itatanong ko sana, tatanungin ko lang, tatanong ko lang, magtatanong lang, may tanong ako
idiom: huwag kalimutan, huwag mong kalimutan, huwag niyong kalimutan, para hindi ko makalimutan, para di ko makalimutan
open: hindi na muna, huwag na muna, huwag muna, wag muna, wag na muna, hindi muna natin, huwag munang isara
maybe: sa tingin ko, sa palagay ko, siguro naman
light: kung pwede, kung pwede po, kung maaari, kung okay lang
maybe: sa ngayon, pansamantala, tentative
open: sasabihan ko kayo, sasabihin ko bukas, balikan ko kayo, hinihintay ko pa
maybe: parang ganun na nga, halos ganun, sigurong
light: mas mabuti, isara, isarado, natin"),
    ("ceb", "open: wala pa ko nakadesisyon, wala pa koy desisyon, dili pa sigurado, dili pa ko sigurado, naminaw lang, i confirm ra nako unya, mokumpirma ko unya, pahibaw on tika
maybe: murag"),
    ("it", "open: non ho ancora deciso, non ho deciso, devo ancora decidere, stavo solo ascoltando, ascoltavo solo, ascoltavo e basta, lasciamo aperto, lasciate aperto, lasci aperto, senza impegno, non è sicuro, non sono sicuro, non sono sicura, confermo dopo, confermo più tardi, confermo più avanti, poi confermo, poi le confermo, le confermo dopo, le confermerò, richiamo per confermare
boss: il capo, titolare, il responsabile
light: volevo chiedere, volevo chiederle, una domanda
maybe: suppongo, probabilmente, credo di sì, penso di sì
wonders: volevo sapere, volevo chiedere, vorrei sapere, vorrei chiedere, volevo anche chiedere, volevo chiederle, una domanda, le chiedo
idiom: non dimentichi, non dimenticare, non dimenticatevi, per non dimenticare, non me ne dimentico, così non me lo dimentico
open: non lo fissi ancora, non fissiamo ancora, non blocchi ancora, per ora non fissiamo, non chiudiamo ancora
light: se possibile, se può, se è possibile, se non le dispiace
maybe: in linea di massima, in linea di principio, in teoria, per ora sì, provvisoriamente, di massima
open: le faccio sapere, ti faccio sapere, vi faccio sapere, le dico domani, aspetto la risposta, aspetto i turni
maybe: più o meno, all incirca"),
    ("ca", "open: encara no ho he decidit, no ho he decidit, no he decidit, només escoltava, només estava escoltant, deixem-ho obert, deixi-ho obert, deixa-ho obert, sense compromís, no és segur, no estic segur, no estic segura, ho confirmo més tard, ja ho confirmaré, ja li confirmaré, ja t'ho confirmaré, trucaré per confirmar
boss: el cap, la cap, l'encarregat
yes: entesos
ok: queda confirmat, em va genial, em va bé, em va súper bé
light: volia preguntar, una pregunta
maybe: suposo, probablement, crec que sí
wonders: volia preguntar, volia saber, voldria saber, una pregunta
idiom: no se m'oblidi, no me n'oblidi, no t'oblidis
light: si és possible, si pot ser
maybe: en principi, de moment sí, provisionalment
open: li diré alguna cosa, ja li dic, demà li dic
yes: exacta, exacte, exactament, aquesta mateixa, aquest mateix, confirmat, confirmada
maybe: més o menys"),
    ("gl", "open: aínda non decidín, non decidín, só escoitaba, só estaba escoitando, déixao aberto, sen compromiso, non é seguro, non estou seguro, non estou segura, confirmo despois, confirmo máis tarde, xa confirmarei
boss: o xefe, a xefa
light: quería preguntar, unha pregunta
maybe: supoño, probablemente, creo que si
maybe: en principio, de momento si, provisionalmente
open: xa lle digo, mañá dígolle
maybe: máis ou menos"),
    ("ro", "open: nu m-am hotărât, nu m-am decis, încă nu m-am decis, doar ascultam, lăsați deschis, lasă deschis, fără obligații, nu e sigur, nu sunt sigur, nu sunt sigură, confirm mai târziu, vă confirm mai târziu, o să confirm mai târziu, confirm ulterior, revin cu confirmarea, sun să confirm
boss: șeful, șefa, patronul, patroana
light: voiam să întreb, vreau să întreb, o întrebare
maybe: probabil, cred că, presupun
wonders: aș vrea să întreb, vreau să vă întreb, voiam să vă întreb, am o întrebare
idiom: nu uitați, nu uita, să nu uit
open: nu rezervați încă, nu rezerva încă, să nu fixăm încă
light: dacă se poate, dacă e posibil
hold: trebuie să întreb, o să întreb, am să întreb
wonders: aș vrea să știu, voiam să știu
maybe: în principiu, deocamdată, provizoriu, momentan da
open: vă spun mâine, vă anunț mâine, vă anunț, aștept răspuns, aștept programul
maybe: mai mult sau mai puțin, cam așa"),
    ("nl", "open: nog niet besloten, nog niet beslist, nog geen beslissing, nog niet uit, luisterde alleen, luisterde gewoon, laat het open, open laten, openlaten, vrijblijvend, nog niet zeker, niet zeker, bevestig het later, bevestig later, later bevestigen, laat het nog weten, laat nog weten
boss: de baas, uw baas, je baas, de eigenaar
light: wilde vragen, wou vragen, wil ik vragen, mag ik vragen, een vraag
maybe: waarschijnlijk, vermoedelijk, ik denk, ik neem aan
wonders: ik wilde ook vragen, wilde ook vragen, wilde nog vragen, wilde ook nog vragen, wou nog vragen, ik heb nog een vraag, wilde weten
idiom: niet vergeten, vergeet niet, vergeet het niet, dat ik het niet vergeet, zodat ik het niet vergeet
open: nog niet vastleggen, leg het nog niet vast, nog niet inplannen, nog niet boeken, boek het nog niet
yes: top
light: als het kan, als dat kan, als het mogelijk is
wonders: vroeg me af, vraag me af
wonders: wil graag weten, zou graag willen weten
boss: moet u dat nog bevestigen, moet je dat nog bevestigen
maybe: in principe, voorlopig, onder voorbehoud, voor nu wel
open: ik laat het weten, laat ik weten, zeg ik morgen, ik wacht nog op, ik wacht op mijn rooster
maybe: min of meer, ongeveer zo"),
    ("af", "open: nog nie besluit, nie besluit nie, het net geluister, luister net, los dit oop, nog nie seker, nie seker nie, bevestig later, later bevestig, laat weet later
boss: die baas, die eienaar
light: wou vra, wil vra, n vraag
maybe: waarskynlik, ek dink, seker maar
wonders: wou vra, wou ook vra, wil vra, ek het n vraag
idiom: moenie vergeet nie, moenie vergeet
light: as dit kan
wonders: wonder net
maybe: in beginsel, voorlopig
open: ek laat weet, ek laat jou weet, ek wag nog
maybe: min of meer"),
    ("sv", "open: inte bestämt mig, inte bestämt, lyssnade bara, bara lyssnade, lämna det öppet, inte säkert, inte säker, bekräftar senare, bekräftar sen, återkommer med besked
boss: chefen, din chef, ägaren
light: ville fråga, undrar, en fråga
fixed: tretton=13:00, fjorton=14:00, femton=15:00, sexton=16:00, sjutton=17:00, arton=18:00, nitton=19:00
fixed: niotiden=9:00, tiotiden=10:00, elvatiden=11:00, tolvtiden=12:00, tolvstiden=12:00, ettiden=13:00, tvåtiden=14:00, tretiden=15:00, fyratiden=16:00, femtiden=17:00
maybe: förmodligen, antagligen, troligen, jag tror
wonders: ville fråga, ville också fråga, undrar bara, har en fråga
idiom: glöm inte, så att jag inte glömmer, så jag inte glömmer
open: boka inte än, boka det inte än, vi bokar inte än
light: om det går, om möjligt
wonders: undrar om, undrade om
wonders: vill veta, skulle vilja veta
boss: måste du först bekräfta, behöver du bekräfta
maybe: i princip, preliminärt, tills vidare
open: jag återkommer, återkommer imorgon, säger till imorgon, väntar på schemat, väntar på svar
maybe: mer eller mindre, ungefär så"),
    ("nb", "open: ikke bestemt meg, ikke bestemt, bare hørte på, bare hører på, hold det åpent, la det stå åpent, ikke sikkert, ikke sikker, bekrefter senere, bekrefter det senere, gir beskjed senere, kommer tilbake med svar
boss: sjefen, eieren
light: ville spørre, lurer på, et spørsmål
fixed: tretten=13:00, fjorten=14:00, femten=15:00, seksten=16:00, sytten=17:00, atten=18:00, nitten=19:00
fixed: nitiden=9:00, titiden=10:00, ellevetiden=11:00, tolvtiden=12:00, ettiden=13:00, totiden=14:00, tretiden=15:00, firetiden=16:00, femtiden=17:00
maybe: sannsynligvis, antakelig, antagelig, jeg tror
wonders: ville spørre, ville også spørre, lurte på, har et spørsmål
idiom: ikke glem, så jeg ikke glemmer
open: ikke book ennå, ikke bestill ennå, vi bestiller ikke ennå
light: hvis det går, om mulig, hvis mulig
wonders: lurer på, lurte på om
wonders: vil gjerne vite, ville vite
maybe: i utgangspunktet, foreløpig, i prinsippet
open: gir beskjed, jeg gir beskjed, sier fra i morgen, venter på vaktlisten, venter på svar
maybe: mer eller mindre, sånn omtrent"),
    ("da", "open: ikke besluttet, ikke besluttet mig, ikke bestemt mig, lyttede bare, lytter bare, lad det stå åbent, holde det åbent, ikke sikkert, ikke sikker, bekræfter senere, bekræfter det senere, giver besked senere, vender tilbage
boss: chefen, ejeren
light: ville spørge, et spørgsmål
fixed: tretten=13:00, fjorten=14:00, femten=15:00, seksten=16:00, sytten=17:00, atten=18:00, nitten=19:00
maybe: sandsynligvis, formentlig, jeg tror
wonders: ville også spørge, vil gerne spørge, har et spørgsmål
idiom: glem ikke, glem det ikke, så jeg ikke glemmer
open: book det ikke endnu, ikke book endnu, vi booker ikke endnu
light: hvis det er muligt, hvis muligt
wonders: ville høre om
wonders: vil gerne vide, ville gerne vide
maybe: i princippet, foreløbig, som udgangspunkt
open: giver besked, jeg giver besked, siger til i morgen, venter på vagtplanen, venter på svar
maybe: mere eller mindre, sådan cirka"),
    ("is", "open: ekki búinn að ákveða, ekki búin að ákveða, ekki ákveðið, var bara að hlusta, bara að hlusta, hafa það opið, ekki viss, ekki víst, staðfesti seinna, staðfesti það seinna, læt vita seinna
boss: yfirmaður*, eigandi*
light: vildi spyrja, ein spurning
maybe: líklega, sennilega, ég held
wonders: mig langaði að spyrja, langaði að spyrja, ég vildi spyrja, ég er með spurningu
idiom: ekki gleyma, svo ég gleymi ekki
maybe: ætli það
light: ef hægt er, ef það er hægt
maybe: í grundvallaratriðum, til bráðabirgða, í bili
open: læt þig vita, læt vita, bíð eftir svari
maybe: meira og minna, meira eða minna"),
    ("fi", "open: en ole päättänyt, en ole vielä päättänyt, kuuntelin vain, vain kuuntelin, jätetään auki, jätä auki, ei ole varmaa, en ole varma, vahvistan myöhemmin, vahvistan sen myöhemmin, ilmoitan myöhemmin, palaan asiaan
boss: pomo*, omistaja*
light: halusin kysyä, haluaisin kysyä, yksi kysymys
maybe: varmaan, luultavasti, todennäköisesti, kai
wonders: halusin kysyä, haluaisin kysyä, piti vielä kysyä, vielä kysymys, yksi kysymys
idiom: älä unohda, älkää unohtako, etten unohda
open: älä varaa vielä, älkää varatko vielä, ei varata vielä, ei lyödä lukkoon
fixed: yhteentoista=11:00, kahteentoista=12:00, kolmeentoista=13:00, neljääntoista=14:00, viiteentoista=15:00, kuuteentoista=16:00, seitsemääntoista=17:00, kahdeksaantoista=18:00
light: jos mahdollista, jos sopii
wonders: haluaisin tietää, halusin tietää
boss: pitääkö sinun vielä varmistaa, pitääkö teidän vielä varmistaa, pitääkö se vielä varmistaa
maybe: periaatteessa, alustavasti, toistaiseksi
open: ilmoitan huomenna, kerron huomenna, odotan vastausta, odotan työvuoroja
maybe: suunnilleen, enemmän tai vähemmän"),
    ("et", "open: pole veel otsustanud, ei ole otsustanud, pole otsustanud, lihtsalt kuulasin, kuulasin ainult, jätame lahtiseks, jätke lahtiseks, pole kindel, ei ole kindel, kinnitan hiljem, kinnitan selle hiljem, annan hiljem teada
boss: ülemus*, šeff, omanik*
light: tahtsin küsida, üks küsimus
maybe: ilmselt, arvatavasti, tõenäoliselt, ma arvan
wonders: tahtsin küsida, tahaksin küsida, soovin küsida, üks küsimus
idiom: ärge unustage, ära unusta, et ma ei unustaks
open: ära veel broneeri, ärge veel broneerige
light: kui võimalik, kui saab
wonders: tahaksin teada, sooviksin teada
boss: kas pead veel kinnitama, kas peate veel kinnitama
maybe: põhimõtteliselt, esialgu, eeldatavasti
open: annan teada, annan homme teada, ootan vastust, ootan graafikut
maybe: enam vähem, enam-vähem"),
    ("hu", "open: még nem döntöttem, nem döntöttem el, nem döntöttem, csak hallgattam, csak hallgatom, hagyjuk nyitva, hagyja nyitva, nem biztos, nem vagyok biztos, később megerősítem, majd megerősítem, később visszajelzek, majd visszajelzek, később szólok
boss: főnök*, tulajdonos*
light: azt szeretném kérdezni, szeretném megkérdezni, meg akartam kérdezni, egy kérdés
fixed: tizenhárom=13:00, tizennégy=14:00, tizenöt=15:00, tizenhat=16:00, tizenhét=17:00, tizennyolc=18:00, tizenkilenc=19:00
maybe: valószínűleg, azt hiszem, gondolom
wonders: érdeklődnék, szeretném megkérdezni, meg szeretném kérdezni, azt szeretném kérdezni, lenne egy kérdésem, egy kérdés
idiom: ne felejtse el, ne felejtsd el, el ne felejtsem, nehogy elfelejtsem
open: még ne foglal*, egyelőre ne foglal*, még ne véglegesítsük
light: ha lehet, ha lehetséges, ha kérhetem
wonders: szeretném tudni, azt szeretném tudni
maybe: elvileg, egyelőre, előzetesen, alapvetően igen
open: holnap szólok, majd szólok, holnap megmondom, várom a beosztást, még várok
maybe: többé kevésbé, nagyjából"),
    ("pl", "open: jeszcze nie zdecydowałem, jeszcze nie zdecydowałam, nie zdecydowałem, nie zdecydowałam, tylko słuchałem, tylko słuchałam, tylko słucham, zostawmy otwarte, proszę zostawić otwarte, bez zobowiązań, to nie jest pewne, nie jestem pewien, nie jestem pewna, jeszcze niepewne, potwierdzę później, później potwierdzę, potem potwierdzę, dam znać później, oddzwonię i potwierdzę
boss: szef*, właściciel*
ok: idealnie
light: chciałem zapytać, chciałam zapytać, chcę zapytać, mam pytanie
fixed: trzynasta=13:00, czternasta=14:00, piętnasta=15:00, szesnasta=16:00, siedemnasta=17:00, osiemnasta=18:00, dziewiętnasta=19:00, dwudziesta=20:00, trzynastej=13:00, czternastej=14:00, piętnastej=15:00, szesnastej=16:00, siedemnastej=17:00, osiemnastej=18:00, dziewiętnastej=19:00, dwudziestej=20:00, trzynastą=13:00, czternastą=14:00, piętnastą=15:00, szesnastą=16:00, siedemnastą=17:00, osiemnastą=18:00, dziewiętnastą=19:00, dwudziestą=20:00
maybe: prawdopodobnie, raczej, myślę że
wonders: chciałem zapytać, chciałam zapytać, chciałbym zapytać, chciałabym zapytać, chciałem jeszcze zapytać, chciałam jeszcze zapytać, mam pytanie, jeszcze pytanie
idiom: nie zapomnij, niech pan nie zapomni, niech pani nie zapomni, żebym nie zapomniał, żebym nie zapomniała, żeby nie zapomnieć
open: jeszcze nie zapisuj*, na razie nie zapisuj*, jeszcze nie rezerwuj*, na razie nie rezerwuj*, nie ustalajmy
light: jeśli można, jeżeli można, jeśli to możliwe
wonders: chciałbym wiedzieć, chciałabym wiedzieć
boss: musi pan jeszcze potwierdzić, musi pani jeszcze potwierdzić
maybe: wstępnie, w zasadzie, na razie tak, orientacyjnie, prowizorycznie
open: dam znać, powiem jutro, jutro powiem, odezwę się jutro, czekam na grafik, czekam na odpowiedź
maybe: mniej więcej"),
    ("cs", "open: nerozhodl jsem se, nerozhodla jsem se, jsem se nerozhodl, jsem se nerozhodla, jen jsem poslouchal, jen jsem poslouchala, jen poslouchám, nechte to otevřené, nechme to otevřené, nezávazně, není to jisté, nejsem si jistý, nejsem si jistá, potvrdím později, později potvrdím, potvrdím to později, dám vědět později
boss: šéf*, majitel*
light: se chci zeptat, chtěl jsem se zeptat, chtěla jsem se zeptat, chci se zeptat, mám otázku
fixed: třináct=13:00, čtrnáct=14:00, patnáct=15:00, šestnáct=16:00, sedmnáct=17:00, osmnáct=18:00, devatenáct=19:00
maybe: pravděpodobně, snad, myslím že
wonders: chtěl jsem se zeptat, chtěla jsem se zeptat, chci se zeptat, chtěl bych se zeptat, chtěla bych se zeptat, ještě se zeptám
idiom: nezapomeňte, nezapomeň, abych nezapomněl, abych nezapomněla
open: ještě to nezapisujte, zatím to nezapisujte, ještě to nerezervujte, zatím to nerezervujte, nechme to zatím
yes: přesně
cancel: rušíme, ruším, zrušíme
light: jestli můžete, jestli to jde, pokud možno, pokud je to možné
wonders: chtěl bych vědět, chtěla bych vědět, rád bych věděl, ráda bych věděla
boss: musíte to ještě potvrdit, musí to ještě potvrdit
maybe: v zásadě, předběžně, zatím ano, zatím jo, prozatím
open: dám vědět, dám vám vědět, zítra vám řeknu, čekám na rozpis, čekám na odpověď
maybe: víceméně, víc méně, více méně, přibližně tak"),
    ("sk", "open: som sa nerozhodol, som sa nerozhodla, nerozhodol som sa, nerozhodla som sa, len som počúval, len som počúvala, len počúvam, nechajte to otvorené, nechajme to otvorené, nezáväzne, nie je to isté, nie som si istý, nie som si istá, potvrdím neskôr, neskôr potvrdím, potvrdím to neskôr, dám vedieť neskôr
boss: šéf*, majiteľ*
light: sa chcem opýtať, chcel som sa opýtať, chcela som sa opýtať, chcem sa opýtať, mám otázku
fixed: trinástej=13:00, štrnástej=14:00, pätnástej=15:00, šestnástej=16:00, sedemnástej=17:00, osemnástej=18:00, devätnástej=19:00
maybe: pravdepodobne, snáď, azda, myslím že
wonders: chcel som sa opýtať, chcela som sa opýtať, chcem sa opýtať, chcel by som sa opýtať, chcela by som sa opýtať, ešte sa opýtam
idiom: nezabudnite, nezabudni, aby som nezabudol, aby som nezabudla
open: ešte to nezapisujte, zatiaľ to nezapisujte, ešte to nerezervujte, nechajme to zatiaľ
cancel: rušíme, ruším, zrušíme
light: ak môžete, ak sa dá, ak je to možné
wonders: chcel by som vedieť, chcela by som vedieť, rád by som vedel
maybe: v zásade, predbežne, zatiaľ áno, nateraz
open: dám vedieť, dám vám vedieť, zajtra vám poviem, čakám na rozpis, čakám na odpoveď
maybe: viac menej, viacmenej, približne tak"),
    ("sl", "open: še nisem odločen, še nisem odločena, nisem se odločil, nisem se odločila, se še nisem odločil, se še nisem odločila, samo poslušal sem, samo poslušala sem, samo poslušam, pustite odprto, ni še sigurno, nisem prepričan, nisem prepričana, potrdim kasneje, potrdil bom kasneje, potrdila bom kasneje, kasneje potrdim
boss: šef*, lastnik*
light: da vas vprašam, sem hotel vprašati, sem hotela vprašati, me zanima, eno vprašanje
fixed: trinajstih=13:00, štirinajstih=14:00, petnajstih=15:00, šestnajstih=16:00, sedemnajstih=17:00, osemnajstih=18:00, devetnajstih=19:00
maybe: verjetno, najbrž, mislim da
wonders: hotel sem vprašati, hotela sem vprašati, želel sem vprašati, želela sem vprašati, rad bi vprašal, rada bi vprašala, imam vprašanje
idiom: ne pozabite, da ne pozabim
light: če je mogoče, če se da
wonders: rad bi vedel, rada bi vedela
maybe: načeloma, zaenkrat, okvirno, začasno
open: jutri povem, vam sporočim jutri, čakam na urnik, čakam odgovor
idiom: nič hudega, ni panike
maybe: bolj ali manj, približno tako"),
    ("hr", "open: još nisam odlučio, još nisam odlučila, nisam odlučio, nisam odlučila, samo sam slušao, samo sam slušala, samo slušam, ostavite otvoreno, nije sigurno, nisam siguran, nisam sigurna, potvrdit ću kasnije, kasnije ću potvrditi, potvrdiću kasnije, javit ću naknadno
boss: šef*, gazda*, vlasnik*
light: da vas pitam, htio bih pitati, htjela bih pitati, volio znati, voljela znati, jedno pitanje
fixed: trinaest=13:00, četrnaest=14:00, petnaest=15:00, šesnaest=16:00, sedamnaest=17:00, osamnaest=18:00, devetnaest=19:00
maybe: vjerojatno, vjerovatno, valjda, mislim da
wonders: htio sam pitati, htjela sam pitati, želio sam pitati, željela sam pitati, htio bih pitati, htjela bih pitati, da vas pitam, imam pitanje, jedno pitanje
idiom: nemojte zaboraviti, ne zaboravite, da ne zaboravim
open: nemojte još rezervirati, nemojmo još, još nemojte upisati
light: ako može, ako je moguće
ok: može, važi, može važi
wonders: volio bih znati, voljela bih znati, bih volio znati, bih voljela znati
maybe: u principu, u načelu, za sada, zasad, okvirno, privremeno
open: sutra ću vam reći, javim sutra, javit ću sutra, čekam odgovor, čekam raspored
idiom: nema veze, ma nema veze
maybe: manje više, manje-više, otprilike tako"),
    ("sq", "open: nuk kam vendosur, ende nuk kam vendosur, s'kam vendosur, vetëm po dëgjoja, thjesht po dëgjoja, lëreni të hapur, nuk është e sigurt, nuk jam i sigurt, nuk jam e sigurt, e konfirmoj më vonë, do ta konfirmoj më vonë, konfirmoj më vonë
boss: shefi, shefin, pronari, pronarin
light: doja të pyesja, një pyetje
maybe: ndoshta, besoj, mbase
wonders: ta pyes diçka, ju pyes diçka, të pyes diçka, doja të pyes, desha të pyes, një pyetje
idiom: mos harro, mos harroni, të mos harroj
light: nëse mundeni, nëse është e mundur, po të mundeni
maybe: në parim, përkohësisht, për momentin po
open: ju njoftoj, ju them nesër, pres përgjigje
maybe: pak a shumë"),
    ("lt", "open: dar neapsisprendžiau, neapsisprendžiau, dar nenusprendžiau, nenusprendžiau, tik klausiausi, tik klausau, palikime atvirą, palikite atvirą, dar neaišku, nesu tikras, nesu tikra, patvirtinsiu vėliau, vėliau patvirtinsiu, pranešiu vėliau
boss: vadov*, šef*, savinink*
light: norėjau paklausti, vienas klausimas
maybe: tikriausiai, turbūt, manau
wonders: norėjau paklausti, norėčiau paklausti, turiu klausimą, vienas klausimas
idiom: nepamirškite, nepamiršk, kad nepamirščiau
light: jei galima, jei įmanoma
wonders: norėčiau sužinoti, norėjau sužinoti
maybe: iš principo, preliminariai, kol kas taip
open: pranešiu, pasakysiu rytoj, laukiu atsakymo, laukiu grafiko
maybe: daugmaž, maždaug taip"),
    ("lv", "open: vēl neesmu izlēmis, vēl neesmu izlēmusi, neesmu izlēmis, neesmu izlēmusi, tikai klausījos, tikai klausos, atstājiet atvērtu, nav droši, neesmu drošs, neesmu droša, apstiprināšu vēlāk, vēlāk apstiprināšu, paziņošu vēlāk
boss: priekšniek*, šef*, īpašniek*
light: gribēju pajautāt, viens jautājums
maybe: laikam, droši vien, domāju ka
wonders: gribēju pajautāt, vēlējos pajautāt, gribētu pajautāt, man ir jautājums
idiom: neaizmirstiet, neaizmirsti, lai neaizmirstu
light: ja iespējams, ja var
wonders: gribētu zināt, gribēju zināt
maybe: principā, provizoriski, pagaidām jā
open: došu ziņu, pateikšu rīt, gaidu atbildi, gaidu grafiku
maybe: vairāk vai mazāk, apmēram tā"),
    ("tr", "open: henüz karar vermedim, daha karar vermedim, karar vermedim, sadece dinliyordum, sadece dinliyorum, açık bırakın, açık kalsın, kesin değil, henüz kesin değil, emin değilim, sonra teyit, sonra teyit ederim, daha sonra teyit, sonra onaylarım, sonra haber veririm
boss: patron*, müdür*, şef*
yes: tam olarak
ok: o şekilde
light: sormak istiyorum, bir şey sorayım, bir şey soracaktım, bir soru
maybe: herhalde, galiba, sanırım, muhtemelen
wonders: sormak istiyorum, sormak istedim, sormak istiyordum, bir şey sormak istiyorum, bir şey soracağım, bir sorum var, öğrenmek istiyorum
idiom: unutmayın, unutma, unutmayayım, unutmamak için
open: henüz ayırtmayın, şimdilik ayırtmayın, henüz kesinleştirmeyin, şimdilik kesinleştirmeyelim
light: mümkünse, eğer mümkünse, zahmet olmazsa
wonders: bilmek istiyorum
maybe: büyük ihtimalle, prensipte, şimdilik, geçici olarak
open: haber veririm, haber vereceğim, yarın söylerim, cevap bekliyorum, vardiyamı bekliyorum
maybe: aşağı yukarı, üç aşağı beş yukarı"),
    ("az", "open: hələ qərar verməmişəm, qərar verməmişəm, sadəcə dinləyirdim, sadəcə qulaq asırdım, açıq qalsın, dəqiq deyil, hələ dəqiq deyil, əmin deyiləm, sonra təsdiqləyərəm, sonra təsdiq edərəm, sonra xəbər verərəm
boss: müdir*, rəis*, sahib*
idiom: problem deyil
light: başa düşürəm, soruşmaq istəyirəm, bir şey soruşum, bir sual
maybe: yəqin, deyəsən, məncə, ehtimal ki
wonders: soruşmaq istəyirəm, soruşmaq istəyirdim, bir sualım var
idiom: unutmayın, unutmayım
light: mümkünsə
maybe: böyük ehtimalla, prinsipcə, hələlik
open: xəbər verərəm, sabah deyərəm, cavab gözləyirəm
maybe: təxminən elə, az çox"),
    ("eu", "open: ez dut erabaki, oraindik ez dut erabaki, entzuten bakarrik, entzuten ari nintzen, zabalik utzi, ez da segurua, ez nago ziur, gero baieztatuko dut, geroago baieztatuko dut, gero esango dizut
boss: nagusia, jabea
light: galdera bat, galdetu nahi nuen
maybe: ziurrenik, uste dut"),
    ("sw", "open: bado sijaamua, sijaamua, nilikuwa nasikiliza tu, nasikiliza tu, acha wazi, si hakika, sina uhakika, nitathibitisha baadaye, nitakujulisha baadaye, nitathibitisha kesho
boss: bosi, mmiliki
light: swali moja, nilitaka kuuliza
maybe: nadhani, huenda
wonders: nilitaka kuuliza, nataka kuuliza, nina swali
idiom: usisahau, nisisahau
light: kama inawezekana, ikiwezekana
maybe: kwa sasa, kwa muda
maybe: takriban"),
];
