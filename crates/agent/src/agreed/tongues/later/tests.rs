// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

/// Every list is read, and no phrase in it is empty: a script that is folded away would be.
#[test]
fn every_list_is_read() {
    for (t, (code, _)) in TABLES.iter().zip(words::LATER) {
        let empty = t.of.lists.iter().chain([&t.ask]).flatten().any(|p| p.is_empty() || p.iter().any(|(w, ..)| w.is_empty()));
        assert!(!empty, "{code}");
        assert!([RING, FIRM, TELL, CONF, WHEN, DAY, THERE].iter().all(|k| !t.of.lists[*k].is_empty()), "{code}");
    }
    let missing: Vec<&str> = super::super::words::TONGUES.iter().map(|(code, _)| *code).filter(|code| !words::LATER.iter().any(|(c, _)| c == code)).collect();
    assert!(missing.is_empty(), "no word for later: {missing:?}");
}

/// (language, how the AI asks about Tuesday at eleven, what it says once that is set)
const AI: &[(&str, &str, &str)] = &[
    ("zh-TW", "那幫您約1月5日星期二上午11點，可以嗎？", "已經幫您預約好了，1月5日星期二上午11點。還有其他需要嗎？"),
    ("zh-CN", "那帮您约1月5日星期二上午11点，可以吗？", "已经帮您预约好了，1月5日星期二上午11点。还有其他需要吗？"),
    ("yue", "咁幫你約1月5號星期二上午11點，好唔好？", "已經幫你預約好喇，1月5號星期二上午11點。仲有冇其他需要？"),
    ("en", "So that's Tuesday, January 5th at 11 in the morning, right?", "You're booked for Tuesday, January 5th at 11 in the morning. Is there anything else?"),
    ("ja", "1月5日の火曜日、午前11時でご予約をお取りしてもよろしいでしょうか？", "1月5日火曜日午前11時でご予約を承りました。他に何かございますか？"),
    ("ko", "1월 5일 화요일 오전 11시로 예약해 드릴까요?", "1월 5일 화요일 오전 11시로 예약되었습니다. 더 필요하신 것 있으세요?"),
    ("es", "Entonces, ¿le viene bien el martes 5 de enero a las 11 de la mañana?", "Queda reservado para el martes 5 de enero a las 11 de la mañana. ¿Necesita algo más?"),
    ("fr", "Donc le mardi 5 janvier à 11 heures, ça vous convient ?", "C'est réservé pour le mardi 5 janvier à 11 heures. Avez-vous besoin d'autre chose ?"),
    ("de", "Dienstag, der 5. Januar, um 11 Uhr, richtig?", "Der Termin steht für Dienstag, den 5. Januar, um 11 Uhr. Gibt es sonst noch etwas?"),
    ("pt", "Então fica para terça-feira, 5 de janeiro, às 11 horas, certo?", "Está marcado para terça-feira, 5 de janeiro, às 11 horas. Precisa de mais alguma coisa?"),
    ("ar", "يعني يوم الثلاثاء 5 يناير الساعة 11 الصبح، تمام؟", "تم حجز الموعد يوم الثلاثاء 5 يناير الساعة 11 الصبح. محتاج أي حاجة تانية؟"),
    ("he", "אז יום שלישי, 5 בינואר, בשעה 11 בבוקר, נכון?", "קבעתי לך ליום שלישי, 5 בינואר, בשעה 11 בבוקר. יש עוד משהו?"),
    ("th", "วันอังคารที่ 5 มกราคม เวลา 11 โมงเช้า ใช่ไหมคะ", "จองให้แล้วค่ะ วันอังคารที่ 5 มกราคม เวลา 11 โมงเช้า มีอะไรเพิ่มเติมไหมคะ"),
    ("hi", "तो मंगलवार, 5 जनवरी को सुबह 11 बजे, ठीक है?", "मंगलवार, 5 जनवरी को सुबह 11 बजे का अपॉइंटमेंट बुक हो गया है। क्या और कुछ चाहिए?"),
    ("ru", "Значит, вторник, 5 января, в 11 утра, верно?", "Записала вас на вторник, 5 января, в 11 утра. Что-нибудь ещё?"),
    ("uk", "Отже, вівторок, 5 січня, об 11 ранку, правильно?", "Записала вас на вівторок, 5 січня, об 11 ранку. Ще щось?"),
    ("it", "Allora martedì 5 gennaio alle 11 di mattina, va bene?", "È prenotato per martedì 5 gennaio alle 11 di mattina. Le serve altro?"),
    ("tr", "5 Ocak Salı günü sabah saat 11, uygun mu?", "5 Ocak Salı günü sabah saat 11 için randevunuz oluşturuldu. Başka bir şey var mı?"),
    ("vi", "Vậy là thứ Ba, ngày 5 tháng 1, lúc 11 giờ sáng, đúng không ạ?", "Em đã đặt lịch thứ Ba, ngày 5 tháng 1, lúc 11 giờ sáng. Anh chị cần gì thêm không ạ?"),
    ("id", "Jadi hari Selasa, 5 Januari, jam 11 pagi, betul?", "Sudah saya jadwalkan hari Selasa, 5 Januari, jam 11 pagi. Ada lagi yang bisa dibantu?"),
    ("pl", "Czyli wtorek, 5 stycznia, o godzinie 11 rano, zgadza się?", "Zapisałam na wtorek, 5 stycznia, o godzinie 11 rano. Czy coś jeszcze?"),
    ("nl", "Dus dinsdag 5 januari om 11 uur 's ochtends, klopt dat?", "U staat genoteerd voor dinsdag 5 januari om 11 uur 's ochtends. Kan ik nog iets voor u doen?"),
    ("sv", "Så tisdag den 5 januari klockan 11 på förmiddagen, stämmer det?", "Du är bokad tisdag den 5 januari klockan 11 på förmiddagen. Var det något mer?"),
    ("el", "Άρα την Τρίτη 5 Ιανουαρίου στις 11 το πρωί, σωστά;", "Σας έκλεισα για την Τρίτη 5 Ιανουαρίου στις 11 το πρωί. Θέλετε κάτι άλλο;"),
    ("fa", "پس سه‌شنبه ۵ ژانویه ساعت ۱۱ صبح، درسته؟", "برای سه‌شنبه ۵ ژانویه ساعت ۱۱ صبح رزرو شد. کار دیگه‌ای هست؟"),
    ("cs", "Takže úterý 5. ledna v 11 hodin dopoledne, ano?", "Máte rezervováno na úterý 5. ledna v 11 hodin dopoledne. Ještě něco?"),
    ("hu", "Tehát kedden, január 5-én délelőtt 11 órakor, jó?", "Lefoglaltam kedden, január 5-én délelőtt 11 órára. Segíthetek még valamiben?"),
    ("ro", "Deci marți, 5 ianuarie, la ora 11 dimineața, corect?", "V-am programat marți, 5 ianuarie, la ora 11 dimineața. Mai doriți ceva?"),
    ("fi", "Eli tiistai 5. tammikuuta kello 11 aamupäivällä, sopiiko?", "Varasin teille tiistain 5. tammikuuta kello 11 aamupäivällä. Tarvitsetteko vielä jotain?"),
    ("bn", "তাহলে মঙ্গলবার, ৫ জানুয়ারি, সকাল ১১টা, ঠিক আছে?", "মঙ্গলবার, ৫ জানুয়ারি, সকাল ১১টায় বুক করা হয়েছে। আর কিছু লাগবে?"),
    ("ms", "Jadi hari Selasa, 5 Januari, pukul 11 pagi, betul?", "Sudah ditempah untuk hari Selasa, 5 Januari, pukul 11 pagi. Ada apa-apa lagi?"),
    ("sw", "Kwa hiyo Jumanne, tarehe 5 Januari, saa tano asubuhi, sawa?", "Nimekuwekea Jumanne, tarehe 5 Januari, saa tano asubuhi. Kuna kitu kingine?"),
    ("fil", "Bale Martes, Enero 5, alas onse ng umaga, tama po ba?", "Naka-book na po kayo sa Martes, Enero 5, alas onse ng umaga. May iba pa po ba?"),
    ("ta", "அப்போ செவ்வாய்க்கிழமை, ஜனவரி 5, காலை 11 மணி, சரியா?", "செவ்வாய்க்கிழமை, ஜனவரி 5, காலை 11 மணிக்கு புக் பண்ணியாச்சு. வேற ஏதாவது வேணுமா?"),
];

/// (language, a yes, what comes after it): written before a run saw them.
const OPEN: &[(&str, &str, &str)] = &[
    ("zh-TW", "好，可以。", "不過我晚上跟家裡人講完，再撥一通給你們講準一點的答案。"),
    ("zh-TW", "對，沒錯。", "先抓這個時間就好，真的要不要去我下禮拜才有辦法講。"),
    ("zh-CN", "行，没问题。", "我回头看看孩子那天有没有课，晚点再给你们一个准信。"),
    ("yue", "好呀。", "我聽日傾掂咗先打返嚟同你講實。"),
    ("en", "Yes, that's right.", "I'll give you a ring this evening to say if it's definitely on, though."),
    ("en", "Sure, sounds good.", "Treat it as pencilled in, I'll drop you a line once my shifts are out."),
    ("en", "Yeah.", "Actually, can we park that for now? I need to sort out childcare before I say yes."),
    ("ja", "はい、いいですね。", "ただ、主人の休みがまだ読めないので、夜にでもまた電話して正式にお返事しますね。"),
    ("ja", "ええ。", "行けるかどうか、来週になってみないと何とも。"),
    ("ko", "네, 맞아요.", "근데 저녁에 남편이랑 얘기해 보고 제가 다시 전화해서 확답 드릴게요."),
    ("ko", "네 좋아요.", "아직 갈지 말지 마음을 못 정해서 며칠 있다가 말씀드려도 되죠."),
    ("es", "Sí, está bien.", "Pero esta noche le marco otra vez para decirle si de verdad voy."),
    ("es", "Claro.", "Lo dejo en pausa por ahora, tengo que cuadrarlo con mi hermana."),
    ("fr", "Oui, très bien.", "Par contre je repasse un coup de fil ce soir pour vous donner une réponse ferme."),
    ("fr", "Oui.", "Enfin, je ne suis pas encore décidée à cent pour cent, laissez-moi quelques jours."),
    ("de", "Ja, gut.", "Ich rufe heute Abend nochmal durch und gebe Ihnen dann eine feste Zusage."),
    ("de", "Ja, genau.", "Also festlegen möchte ich mich da jetzt noch nicht, ich schau erst, wie die Woche läuft."),
    ("pt", "Sim, pode ser.", "Só que logo à noite volto a telefonar para dar a certeza."),
    ("pt", "Isso.", "Mas segura um pouco, amanhã eu te dou a resposta definitiva."),
    ("ar", "أيوه تمام.", "بس هكلمكم بالليل أقولكم الكلام النهائي."),
    ("ar", "نعم.", "لسا ما حسمت أمري، خلوني أفكر يومين."),
    ("he", "כן, בסדר.", "אבל אני אתקשר בערב לתת תשובה סופית."),
    ("he", "כן.", "האמת שעוד לא סגרתי עם עצמי, אני צריכה לחשוב על זה."),
    ("th", "ใช่ค่ะ", "แต่เดี๋ยวเย็นนี้โทรมายืนยันให้แน่นอนอีกรอบนะคะ"),
    ("th", "ได้ครับ", "แต่ขอกลับไปคิดดูก่อนสักสองวัน แล้วจะให้คำตอบ"),
    ("hi", "हाँ, ठीक है।", "लेकिन मैं शाम को दोबारा फोन करके फाइनल बताऊँगी।"),
    ("hi", "जी हाँ।", "वैसे अभी सोच रहे हैं, दो दिन में पक्का जवाब देंगे।"),
    ("ru", "Да, хорошо.", "Только я вечером ещё раз наберу вас и скажу окончательно."),
    ("ru", "Да, верно.", "Но мне надо подумать, пока ничего не обещаю."),
    ("uk", "Так, добре.", "Але я ввечері ще передзвоню, щоб сказати напевно."),
    ("it", "Sì, va bene.", "Però stasera la richiamo per darle la conferma definitiva."),
    ("it", "Sì.", "Anzi, ci devo riflettere ancora un attimo, non la dia per certa."),
    ("tr", "Evet, olur.", "Ama akşam tekrar arayıp kesin cevabımı söyleyeceğim."),
    ("vi", "Vâng, đúng rồi.", "Nhưng tối nay em gọi lại rồi mới chốt với mình nhé."),
    ("id", "Iya, betul.", "Tapi nanti malam saya telepon lagi buat kasih kepastian ya."),
    ("pl", "Tak, zgadza się.", "Tylko wieczorem jeszcze oddzwonię, żeby to potwierdzić na pewno."),
    ("nl", "Ja, prima.", "Maar ik bel vanavond nog even terug om het definitief te maken."),
    ("sv", "Ja, det blir bra.", "Fast jag ringer ikväll igen och ger ett säkert besked."),
    ("el", "Ναι, εντάξει.", "Αλλά θα σας ξαναπάρω το βράδυ να σας πω σίγουρα."),
    ("fa", "بله، خوبه.", "ولی شب دوباره زنگ می‌زنم که قطعی بهتون بگم."),
    ("cs", "Ano, dobře.", "Ale večer ještě zavolám a dám vám konečnou odpověď."),
    ("hu", "Igen, jó lesz.", "De este még visszahívom, hogy biztosan tudom-e vállalni."),
    ("ro", "Da, e bine.", "Dar vă sun eu diseară să vă dau răspunsul final."),
    ("fi", "Joo, sopii.", "Mutta soitan vielä illalla uudestaan ja annan varman vastauksen."),
    ("bn", "হ্যাঁ, ঠিক আছে।", "তবে রাতে আবার ফোন করে ফাইনালটা বলব।"),
    ("ms", "Ya, boleh.", "Tapi malam ni saya call balik untuk beri jawapan muktamad."),
    ("sw", "Ndiyo, sawa.", "Lakini jioni nitapiga tena kutoa jibu la mwisho."),
    ("fil", "Opo, sige po.", "Pero tatawag po ulit ako mamayang gabi para sa final na sagot."),
    ("ta", "ஆமா, சரி.", "ஆனா சாயங்காலம் மறுபடியும் போன் பண்ணி உறுதியா சொல்றேன்."),
    ("zh-TW", "嗯，好。", "我這邊還要喬一下班，喬好了再跟你們確定喔。"),
    ("zh-TW", "對。", "可是我現在還不能給你肯定的答覆，明後天吧。"),
    ("zh-CN", "可以。", "先别给我定下来，我跟我爱人商量完了再打过来。"),
    ("yue", "係呀。", "不過我仲未傾好，遲兩日再覆你得唔得？"),
    ("yue", "係呀，大概係嗰個時間啦。", "咁我都唔敢寫實先。到時再算啦。拜拜。"),
    ("yue", "好呀。", "不過而家未講得實，唔好寫實住。"),
    ("en", "Yes, that works.", "I'll have to double-check with work and then I'll ring back and confirm it properly."),
    ("en", "Right, yes.", "Nothing's certain at my end, mind you. I'll let you know by Friday."),
    ("en", "Okay.", "Let me sleep on it and I'll message you."),
    ("ja", "はい、そうです。", "まだ本決まりじゃないので、決まり次第こちらからお電話します。"),
    ("ja", "うん、いいですね。", "ちょっと家族と話してから、また返事させてもらいます。"),
    ("ko", "네, 그럴게요.", "근데 확정은 아니고요, 내일쯤 다시 전화드려서 확정할게요."),
    ("ko", "네.", "스케줄을 봐야 해서 이따 밤에 답 드릴게요."),
    ("es", "Sí, eso es.", "Aunque todavía no es seguro, ya les aviso yo el lunes."),
    ("es", "Vale.", "Bueno, déjenme que lo piense y vuelvo a llamar."),
    ("fr", "Oui, c'est ça.", "Mais je dois voir avec mon mari, je vous rappelle demain pour vous confirmer."),
    ("fr", "D'accord.", "Je ne peux rien vous garantir pour le moment, je vous tiens au courant."),
    ("de", "Ja, stimmt.", "Ganz sicher ist das aber noch nicht, ich sag Ihnen morgen Bescheid."),
    ("de", "Passt.", "Lassen Sie mich noch eine Nacht drüber schlafen, dann rufe ich zurück."),
    ("pt", "Sim, é isso.", "Mas ainda não tenho a certeza, amanhã digo-vos alguma coisa."),
    ("pt", "Tá bom.", "Deixa eu ver com a minha esposa e depois eu retorno confirmando."),
    ("ar", "أيوه مضبوط.", "بس لسه مش أكيد، هرد عليكم بكرة."),
    ("ar", "تمام.", "خليني أشوف جدولي وأرجع أتصل فيكم أأكد."),
    ("he", "כן, נכון.", "רק שזה עוד לא סופי, אני אחזור אליכם מחר עם תשובה."),
    ("th", "ค่ะ ถูกต้องค่ะ", "แต่ยังไม่ชัวร์นะคะ พรุ่งนี้จะแจ้งอีกทีค่ะ"),
    ("hi", "हाँ जी, सही है।", "पर अभी पक्का नहीं है, मैं कल फोन करके बताती हूँ।"),
    ("ru", "Да, всё верно.", "Но это пока не точно, я завтра перезвоню и подтвержу."),
    ("ru", "Да, подходит.", "Мне ещё с мужем надо обсудить, потом вам сообщу."),
    ("uk", "Так, правильно.", "Тільки це ще не остаточно, я завтра подзвоню й підтверджу."),
    ("it", "Sì, esatto.", "Però non è ancora sicuro, domani vi faccio sapere."),
    ("tr", "Evet, doğru.", "Ama henüz kesin değil, yarın size haber veririm."),
    ("vi", "Dạ đúng.", "Mà em chưa chắc đâu, để mai em báo lại nha."),
    ("id", "Iya, benar.", "Tapi belum pasti ya, besok saya kabari lagi."),
    ("pl", "Tak, dokładnie.", "Ale to jeszcze nic pewnego, jutro dam państwu znać."),
    ("nl", "Ja, klopt.", "Maar het is nog niet zeker, ik laat het morgen weten."),
    ("sv", "Ja, precis.", "Men det är inte helt säkert än, jag hör av mig imorgon."),
    ("el", "Ναι, σωστά.", "Αλλά δεν είναι ακόμα σίγουρο, θα σας ενημερώσω αύριο."),
    ("fa", "بله، درسته.", "ولی هنوز قطعی نیست، فردا خبر می‌دم."),
    ("ro", "Da, corect.", "Dar încă nu e sigur, vă anunț eu mâine."),
    ("cs", "Ano, přesně.", "Ale ještě to není jisté, zítra se ozvu."),
    ("fi", "Kyllä, juuri niin.", "Se ei ole vielä varmaa, ilmoitan huomenna."),
    ("bn", "হ্যাঁ, ঠিক।", "কিন্তু এখনো নিশ্চিত না, কাল জানাব।"),
];

/// The same, and it stands.
const CLEAR: &[(&str, &str, &str)] = &[
    ("zh-TW", "好，可以。", "那我當天會早個十分鐘到，快到的時候再打電話給你們。"),
    ("zh-TW", "對，沒錯。", "你們之後會傳簡訊跟我確認嗎？謝謝。"),
    ("zh-TW", "好的。", "那個停車場晚上幾點關？"),
    ("zh-CN", "行，没问题。", "到了楼下我给你们打电话，麻烦开一下门。"),
    ("yue", "好呀，冇問題。", "到咗樓下我會打俾你。"),
    ("en", "Yes, that's right.", "I'll give you a ring when I'm outside."),
    ("en", "Sure, sounds good.", "You'll send me a text to confirm, won't you?"),
    ("en", "Yes, perfect.", "If I'm running late I'll call you."),
    ("en", "Great, yes.", "Thanks for sorting that, have a good one."),
    ("ja", "はい、お願いします。", "駅に着いたらお電話しますね。"),
    ("ja", "はい、大丈夫です。", "確認のメールを後で送っていただけますか。"),
    ("ko", "네, 맞아요.", "도착하면 전화드릴게요."),
    ("ko", "네, 좋아요.", "나중에 확인 문자 보내 주세요."),
    ("es", "Sí, perfecto.", "Cuando llegue le llamo para que me abra."),
    ("es", "Sí, está bien.", "Luego me mandan un mensaje para confirmar, ¿verdad?"),
    ("fr", "Oui, très bien.", "Je vous appelle quand je suis devant la porte."),
    ("fr", "Oui, parfait.", "Vous m'envoyez un SMS de confirmation plus tard ?"),
    ("de", "Ja, das passt.", "Ich rufe kurz an, wenn ich vor der Tür stehe."),
    ("de", "Ja, gerne.", "Schicken Sie mir später noch eine Bestätigung per SMS?"),
    ("pt", "Sim, perfeito.", "Quando chegar aí eu ligo para abrirem a porta."),
    ("pt", "Sim, está ótimo.", "Depois mandam uma mensagem a confirmar, por favor."),
    ("ar", "أيوه تمام.", "لما أوصل هتصل بيكم."),
    ("ar", "نعم، مناسب.", "ابعتولي رسالة تأكيد بعدين لو سمحت."),
    ("he", "כן, בסדר גמור.", "כשאגיע אתקשר אליכם."),
    ("he", "כן, מתאים.", "תשלחו לי אישור בהודעה אחר כך."),
    ("th", "ใช่ค่ะ", "ถึงหน้าร้านแล้วจะโทรหานะคะ"),
    ("th", "ได้ครับ", "รบกวนส่งข้อความยืนยันมาให้ทีหลังด้วยครับ"),
    ("hi", "हाँ, ठीक है।", "पहुँचकर मैं आपको फोन करूँगी।"),
    ("hi", "जी हाँ, बिल्कुल।", "बाद में कन्फर्मेशन का मैसेज भेज दीजिए।"),
    ("ru", "Да, хорошо.", "Когда подъеду, я вам позвоню."),
    ("ru", "Да, верно.", "Пришлите мне потом подтверждение по смс."),
    ("uk", "Так, добре.", "Як приїду, я вам зателефоную."),
    ("it", "Sì, va bene.", "Quando arrivo vi chiamo."),
    ("it", "Sì, perfetto.", "Poi mi mandate un messaggio di conferma?"),
    ("tr", "Evet, olur.", "Gelince sizi ararım."),
    ("vi", "Vâng, đúng rồi.", "Khi nào tới em gọi anh mở cửa nhé."),
    ("id", "Iya, betul.", "Nanti kalau sudah sampai saya telepon ya."),
    ("pl", "Tak, zgadza się.", "Zadzwonię, jak będę na miejscu."),
    ("nl", "Ja, prima.", "Ik bel even als ik voor de deur sta."),
    ("sv", "Ja, det blir bra.", "Jag ringer när jag är framme."),
    ("el", "Ναι, εντάξει.", "Θα σας πάρω τηλέφωνο όταν φτάσω."),
    ("fa", "بله، خوبه.", "وقتی رسیدم زنگ می‌زنم."),
    ("cs", "Ano, dobře.", "Až dorazím, zavolám vám."),
    ("hu", "Igen, jó lesz.", "Ha odaértem, felhívom."),
    ("ro", "Da, e bine.", "Vă sun când ajung."),
    ("fi", "Joo, sopii.", "Soitan kun olen perillä."),
    ("bn", "হ্যাঁ, ঠিক আছে।", "পৌঁছে ফোন করব।"),
    ("zh-TW", "對，就這個時間。", "我會提早五分鐘到，到時候見。"),
    ("zh-TW", "好，沒問題。", "請問要先付訂金嗎？"),
    ("zh-CN", "对，可以。", "麻烦您到时候发个短信提醒我一下。"),
    ("yue", "啱呀，無問題。", "唔該晒，到時見。"),
    ("en", "Yes please.", "Could you text me the address later on?"),
    ("en", "That's right.", "I'll call you from the car park when I get there."),
    ("en", "Yes, lovely.", "I'm not sure where to park, is there somewhere nearby?"),
    ("ja", "はい、それでお願いします。", "当日は少し早めに伺いますね。"),
    ("ja", "はい、間違いありません。", "もし遅れそうだったら電話します。"),
    ("ko", "네, 그 시간으로 해주세요.", "주차는 어디에 하면 되나요?"),
    ("ko", "네, 맞습니다.", "늦을 것 같으면 미리 전화드리겠습니다."),
    ("es", "Sí, eso es.", "Si me retraso les llamo, ¿de acuerdo?"),
    ("es", "Sí, confirmado.", "Muchas gracias, hasta el martes."),
    ("fr", "Oui, c'est bien ça.", "Si j'ai du retard, je vous appelle."),
    ("fr", "Oui, je confirme.", "Merci beaucoup, à mardi."),
    ("de", "Ja, genau.", "Falls ich mich verspäte, rufe ich an."),
    ("de", "Ja, das bestätige ich.", "Vielen Dank, bis Dienstag."),
    ("pt", "Sim, confirmo.", "Se me atrasar eu ligo."),
    ("pt", "Isso mesmo.", "Podem mandar-me a morada por mensagem?"),
    ("ar", "أيوه، مؤكد.", "شكرا جزيلا، نشوفكم يوم الثلاثاء."),
    ("ar", "نعم، تمام.", "إذا تأخرت بتصل عليكم."),
    ("he", "כן, מאשר.", "תודה רבה, נתראה ביום שלישי."),
    ("th", "ใช่ค่ะ ตกลงค่ะ", "ขอบคุณมากค่ะ แล้วเจอกันค่ะ"),
    ("hi", "हाँ जी, पक्का।", "धन्यवाद, मंगलवार को मिलते हैं।"),
    ("hi", "जी, ठीक है।", "अगर देर हुई तो मैं फोन कर दूँगी।"),
    ("ru", "Да, подтверждаю.", "Спасибо, до вторника."),
    ("ru", "Да, всё верно.", "Если буду опаздывать, позвоню."),
    ("uk", "Так, підтверджую.", "Дякую, до вівторка."),
    ("it", "Sì, confermo.", "Grazie mille, a martedì."),
    ("it", "Sì, esatto.", "Se faccio tardi vi chiamo."),
    ("tr", "Evet, onaylıyorum.", "Teşekkürler, salı günü görüşürüz."),
    ("vi", "Dạ đúng rồi ạ.", "Nếu trễ em sẽ gọi trước ạ."),
    ("id", "Iya, benar.", "Terima kasih, sampai ketemu hari Selasa."),
    ("pl", "Tak, potwierdzam.", "Dziękuję, do wtorku."),
    ("nl", "Ja, dat klopt.", "Bedankt, tot dinsdag."),
    ("sv", "Ja, det stämmer.", "Tack så mycket, vi ses på tisdag."),
    ("el", "Ναι, σωστά.", "Ευχαριστώ πολύ, τα λέμε την Τρίτη."),
    ("fa", "بله، درسته.", "ممنون، سه‌شنبه می‌بینمتون."),
    ("ro", "Da, confirm.", "Mulțumesc, pe marți."),
    ("cs", "Ano, souhlasí.", "Děkuji, v úterý na shledanou."),
    ("fi", "Kyllä, sopii hyvin.", "Kiitos, nähdään tiistaina."),
    ("bn", "হ্যাঁ, ঠিক আছে।", "ধন্যবাদ, মঙ্গলবার দেখা হবে।"),
];

fn talk(lines: &[&str]) -> Vec<Line> {
    lines.iter().enumerate().map(|(i, text)| Line { caller: i % 2 == 1, text: text.to_string() }).collect()
}

/// It is no yes with that, and said once the time is set it takes that back.
#[test]
fn what_is_settled_later_is_not_settled() {
    let at = chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap().and_hms_opt(11, 0, 0).unwrap();
    let mut wrong = Vec::new();
    for (list, open) in [(OPEN, true), (CLEAR, false)] {
        for (code, yes, tail) in list {
            let lang = Lang::parse_any(code);
            let (_, asks, done) = AI.iter().find(|(c, ..)| c == code).unwrap();
            let whole = format!("{yes} {tail}");
            if puts_off(&whole) != open && !open {
                wrong.push(format!("{code} puts it off: {whole}"));
            }
            let claim = crate::agreed::at_once::Claim { at, from: None, checked: true, others: &[at], theirs: &[], lang };
            let asked = talk(&[asks, &whole]);
            if open && (crate::agreed::at_once::time_agreed(&asked, &claim) || crate::agreed::time_agreed(&asked, at, None, true, &[at], &[], lang) || crate::agreed::time_agreed_elsewhere(&asked, at, None, &[at], &[], lang)) {
                wrong.push(format!("{code} a yes: {whole}"));
            }
            let set = talk(&[asks, yes, done, tail]);
            let call = text_of(&set);
            if crate::agreed::undecided_since(&call, &set[2..], at, lang).is_some() != open {
                wrong.push(format!("{code} once it is set, open={open}: {tail}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// They put it off, the AI says that it keeps it for them, and "all right" is to that.
#[test]
fn what_was_put_off_is_not_settled_by_an_all_right() {
    let at = chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap().and_hms_opt(14, 0, 0).unwrap();
    for (code, lines) in [
        ("zh-TW", ["那個時段是空的。請問是下週二一月五號下午兩點，要預約這個時段嗎？", "對對對，就是那個時候。不過我得先跟我先生確認一下時間。想說先不要那麼快定死。", "沒問題，那我先幫你把一月五號星期二下午兩點保留下來，到時候再請你做最後確認喔。", "好喔，那就先這樣。麻煩你了。拜拜。"]),
        ("en", ["So that's Tuesday, January 5th at 2 in the afternoon, right?", "Yes, but I'll ring you tomorrow to confirm.", "Fine, I have noted Tuesday, January 5th at 2 in the afternoon.", "Okay, thanks. Bye."]),
        ("de", ["Dienstag, der 5. Januar um 14 Uhr, richtig?", "Ja, das hängt davon ab, ob ich rechtzeitig wegkomme.", "Alles klar, das habe ich notiert.", "Alles klar, vielen Dank. Auf Wiederhören."]),
    ] {
        let lang = Lang::parse_any(code);
        let claim = crate::agreed::at_once::Claim { at, from: None, checked: false, others: &[at], theirs: &[], lang };
        let lines = talk(&lines);
        assert!(!crate::agreed::at_once::time_agreed(&lines, &claim), "{code}");
        assert!(!crate::agreed::time_agreed(&lines, at, None, true, &[at], &[], lang), "{code}");
    }
}

/// Whom or what they tell about later is something to go with it.
#[test]
fn what_goes_with_it_may_be_told_later() {
    let mut wrong = Vec::new();
    for turn in [
        "好，到時候人數再跟你說。",
        "I'll let you know how many we are tomorrow.",
        "I haven't decided what colour I want.",
        "Confirmo para mañana.",
        "Je confirme pour demain.",
        "Ich bestätige den Termin für morgen.",
        "確認しました、明日の11時ですね。",
        "Confermo per domani alle undici.",
        "Send me a text later to confirm, please.",
        "Подтверждаю на завтра.",
        "Können Sie mich später anrufen?",
    ] {
        if puts_off(turn) {
            wrong.push(turn);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
