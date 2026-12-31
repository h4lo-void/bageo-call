// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The sentences the program has by heart, per language. None of them turns
//! into a yes when a word of it is lost: there is no "not" in them to drop.
//! A language without them here gets no sentence in another one instead: the
//! call says nothing it cannot check, ends, and the owner is told.

use crate::errands::consent::Line;

pub(in crate::gemini_live) struct Lines {
    asking: &'static str,
    waiting: &'static str,
    not_settled: &'static str,
    declined: &'static str,
    close: &'static str,
}

impl Lines {
    pub(in crate::gemini_live) fn text(&self, line: Line) -> &'static str {
        match line {
            Line::Asking => self.asking,
            Line::Waiting => self.waiting,
            Line::NotSettled => self.not_settled,
            Line::Declined => self.declined,
            Line::Close => self.close,
        }
    }
}

/// The codes that have their sentences, for the report of which language goes which way.
#[allow(dead_code)]
pub(in crate::gemini_live) const READY: [&str; 20] = ["zh-TW", "zh-CN", "yue", "en", "ja", "ko", "es", "fr", "de", "pt", "ar", "it", "ru", "id", "th", "vi", "tr", "nl", "pl", "lt"];

/// `code`: the language spoken on the call now (`zh-TW`, `it`, `it-IT`).
pub(in crate::gemini_live) fn of(code: &str, cantonese: bool) -> Option<&'static Lines> {
    let low = code.trim().to_ascii_lowercase().replace('_', "-");
    let primary = low.split('-').next().unwrap_or_default();
    Some(match (primary, cantonese) {
        ("yue", _) | ("zh", true) => &YUE,
        ("zh", false) if low.contains("cn") || low.contains("hans") || low.contains("sg") => &ZH_CN,
        ("zh", false) => &ZH_TW,
        ("en", _) => &EN,
        ("ja", _) => &JA,
        ("ko", _) => &KO,
        ("es", _) => &ES,
        ("fr", _) => &FR,
        ("de", _) => &DE,
        ("pt", _) => &PT,
        ("ar", _) => &AR,
        ("it", _) => &IT,
        ("ru", _) => &RU,
        ("id", _) => &ID,
        ("th", _) => &TH,
        ("vi", _) => &VI,
        ("tr", _) => &TR,
        ("nl", _) => &NL,
        ("pl", _) => &PL,
        ("lt", _) => &LT,
        _ => return None,
    })
}

static ZH_TW: Lines = Lines {
    asking: "這件事我現在就問委託我的人，請稍等一下。",
    waiting: "謝謝您等候，我還在等委託人回覆。",
    not_settled: "這件事要由委託人本人決定，我先記下來。",
    declined: "委託人本人拒絕了這個條件。",
    close: "這件事要由委託人本人決定，我先記下來，之後由本人再跟您聯絡。謝謝，再見。",
};

static ZH_CN: Lines = Lines {
    asking: "这件事我现在就问委托我的人，请稍等一下。",
    waiting: "谢谢您等候，我还在等委托人回复。",
    not_settled: "这件事要由委托人本人决定，我先记下来。",
    declined: "委托人本人拒绝了这个条件。",
    close: "这件事要由委托人本人决定，我先记下来，之后由本人再跟您联系。谢谢，再见。",
};

static YUE: Lines = Lines {
    asking: "呢件事我而家即刻問返委託我嘅人，請等一等。",
    waiting: "多謝你等，我仲等緊委託人回覆。",
    not_settled: "呢件事要由委託人自己決定，我記低先。",
    declined: "委託人自己拒絕咗呢個條件。",
    close: "呢件事要由委託人自己決定，我記低先，之後佢本人會再聯絡你。多謝，拜拜。",
};

static EN: Lines = Lines {
    asking: "I am asking the person I am calling for about that right now. One moment, please.",
    waiting: "Thank you for waiting. I am still waiting for their answer.",
    not_settled: "That is for the person I am calling for to decide. I have noted it down.",
    declined: "The person I am calling for has declined that.",
    close: "That is for the person I am calling for to decide. I have noted it down, and they will get back to you themselves. Thank you, goodbye.",
};

static JA: Lines = Lines {
    asking: "その件は、依頼者本人にいま確認しています。少々お待ちください。",
    waiting: "お待たせしております。まだ本人の返事を待っています。",
    not_settled: "その件は依頼者本人が決めることですので、いったん控えておきます。",
    declined: "その件は、依頼者本人がお断りしました。",
    close: "その件は依頼者本人が決めることですので、控えておきます。後ほど本人から改めてご連絡します。ありがとうございました。失礼します。",
};

static KO: Lines = Lines {
    asking: "그 부분은 지금 의뢰하신 분께 여쭤보고 있습니다. 잠시만 기다려 주세요.",
    waiting: "기다려 주셔서 감사합니다. 아직 답을 기다리는 중입니다.",
    not_settled: "그 부분은 의뢰하신 분이 직접 정하실 일이라 일단 적어 두겠습니다.",
    declined: "그 부분은 의뢰하신 분이 거절하셨습니다.",
    close: "그 부분은 의뢰하신 분이 직접 정하실 일이라 적어 두겠습니다. 나중에 본인이 다시 연락드릴 겁니다. 감사합니다. 안녕히 계세요.",
};

static ES: Lines = Lines {
    asking: "Ahora mismo se lo estoy preguntando a la persona por la que llamo. Un momento, por favor.",
    waiting: "Gracias por esperar. Sigo esperando su respuesta.",
    not_settled: "Eso lo tiene que decidir la persona por la que llamo. Lo dejo anotado.",
    declined: "La persona por la que llamo ha rechazado eso.",
    close: "Eso lo tiene que decidir la persona por la que llamo. Lo dejo anotado y ella misma se pondrá en contacto con usted. Gracias, hasta luego.",
};

static FR: Lines = Lines {
    asking: "Je pose la question tout de suite à la personne pour qui j'appelle. Un instant, s'il vous plaît.",
    waiting: "Merci de patienter. J'attends encore sa réponse.",
    not_settled: "C'est à la personne pour qui j'appelle d'en décider. J'en prends note.",
    declined: "La personne pour qui j'appelle a refusé cela.",
    close: "C'est à la personne pour qui j'appelle d'en décider. J'en prends note, et elle vous recontactera elle-même. Merci, au revoir.",
};

static DE: Lines = Lines {
    asking: "Das frage ich gerade bei der Person nach, für die ich anrufe. Einen Moment bitte.",
    waiting: "Danke für Ihre Geduld. Ich warte noch auf die Antwort.",
    not_settled: "Das entscheidet die Person, für die ich anrufe. Ich habe es notiert.",
    declined: "Die Person, für die ich anrufe, hat das abgelehnt.",
    close: "Das entscheidet die Person, für die ich anrufe. Ich habe es notiert, und sie meldet sich selbst wieder bei Ihnen. Vielen Dank, auf Wiederhören.",
};

static PT: Lines = Lines {
    asking: "Estou perguntando isso agora mesmo à pessoa por quem estou ligando. Um momento, por favor.",
    waiting: "Agradeço por aguardar. Ainda estou esperando a resposta.",
    not_settled: "Isso quem decide é a pessoa por quem estou ligando. Deixei anotado.",
    declined: "A pessoa por quem estou ligando recusou isso.",
    close: "Isso quem decide é a pessoa por quem estou ligando. Deixei anotado, e ela mesma vai entrar em contato. Agradeço, até logo.",
};

static AR: Lines = Lines {
    asking: "أنا أسأل الآن الشخص الذي أتصل بالنيابة عنه عن ذلك. لحظة من فضلك.",
    waiting: "شكرًا على الانتظار. ما زلت أنتظر الرد.",
    not_settled: "هذا الأمر يقرره الشخص الذي أتصل بالنيابة عنه. لقد دوّنته.",
    declined: "الشخص الذي أتصل بالنيابة عنه رفض ذلك.",
    close: "هذا الأمر يقرره الشخص الذي أتصل بالنيابة عنه. لقد دوّنته، وسيتواصل معكم بنفسه. شكرًا، مع السلامة.",
};

static IT: Lines = Lines {
    asking: "Lo sto chiedendo proprio adesso alla persona per cui chiamo. Un momento, per favore.",
    waiting: "Grazie per l'attesa. Sto ancora aspettando la risposta.",
    not_settled: "Questo lo decide la persona per cui chiamo. Ne ho preso nota.",
    declined: "La persona per cui chiamo ha rifiutato questo.",
    close: "Questo lo decide la persona per cui chiamo. Ne ho preso nota, e vi ricontatterà lei stessa. Grazie, arrivederci.",
};

static RU: Lines = Lines {
    asking: "Я прямо сейчас уточняю это у человека, по поручению которого звоню. Одну минуту, пожалуйста.",
    waiting: "Спасибо за ожидание. Я всё ещё жду ответа.",
    not_settled: "Это решает человек, по поручению которого я звоню. Это записано.",
    declined: "Человек, по поручению которого я звоню, отказался от этого.",
    close: "Это решает человек, по поручению которого я звоню. Это записано, он сам свяжется с вами. Спасибо, до свидания.",
};

static ID: Lines = Lines {
    asking: "Saya sedang menanyakan hal itu sekarang kepada orang yang saya wakili. Mohon tunggu sebentar.",
    waiting: "Terima kasih sudah menunggu. Saya masih menunggu jawabannya.",
    not_settled: "Hal itu diputuskan oleh orang yang saya wakili. Sudah saya catat.",
    declined: "Orang yang saya wakili menolak hal itu.",
    close: "Hal itu diputuskan oleh orang yang saya wakili. Sudah saya catat, dan beliau sendiri yang akan menghubungi Anda lagi. Terima kasih, sampai jumpa.",
};

static TH: Lines = Lines {
    asking: "เรื่องนี้กำลังถามคนที่ฝากให้โทรมาอยู่ตอนนี้ กรุณารอสักครู่",
    waiting: "ขอบคุณที่รอ ตอนนี้ยังรอคำตอบอยู่",
    not_settled: "เรื่องนี้ต้องให้คนที่ฝากให้โทรมาเป็นคนตัดสินใจ ขอจดไว้ก่อน",
    declined: "คนที่ฝากให้โทรมาปฏิเสธเรื่องนี้",
    close: "เรื่องนี้ต้องให้คนที่ฝากให้โทรมาเป็นคนตัดสินใจ ขอจดไว้ก่อน แล้วเจ้าตัวจะติดต่อกลับไปเอง ขอบคุณ สวัสดี",
};

static VI: Lines = Lines {
    asking: "Tôi đang hỏi việc đó ngay bây giờ với người nhờ tôi gọi. Xin chờ một chút.",
    waiting: "Cảm ơn đã chờ. Tôi vẫn đang đợi câu trả lời.",
    not_settled: "Việc đó do người nhờ tôi gọi quyết định. Tôi đã ghi lại.",
    declined: "Người nhờ tôi gọi đã từ chối việc đó.",
    close: "Việc đó do người nhờ tôi gọi quyết định. Tôi đã ghi lại, và chính họ sẽ liên lạc lại sau. Cảm ơn, xin chào.",
};

static TR: Lines = Lines {
    asking: "Bunu şu anda adına aradığım kişiye soruyorum. Bir dakika lütfen.",
    waiting: "Beklediğiniz için teşekkürler. Hâlâ cevabını bekliyorum.",
    not_settled: "Buna adına aradığım kişi karar verecek. Not aldım.",
    declined: "Adına aradığım kişi bunu reddetti.",
    close: "Buna adına aradığım kişi karar verecek. Not aldım, kendisi sizinle tekrar iletişime geçecek. Teşekkürler, iyi günler.",
};

static NL: Lines = Lines {
    asking: "Dat vraag ik nu meteen na bij de persoon voor wie ik bel. Een ogenblik alstublieft.",
    waiting: "Bedankt voor het wachten. Ik wacht nog op het antwoord.",
    not_settled: "Dat beslist de persoon voor wie ik bel. Ik heb het genoteerd.",
    declined: "De persoon voor wie ik bel heeft dat afgewezen.",
    close: "Dat beslist de persoon voor wie ik bel. Ik heb het genoteerd, en die neemt zelf weer contact met u op. Dank u wel, tot ziens.",
};

static PL: Lines = Lines {
    asking: "Właśnie pytam o to osobę, w której imieniu dzwonię. Proszę chwilę poczekać.",
    waiting: "Dziękuję za cierpliwość. Nadal czekam na odpowiedź.",
    not_settled: "O tym decyduje osoba, w której imieniu dzwonię. Mam to zanotowane.",
    declined: "Osoba, w której imieniu dzwonię, odrzuciła to.",
    close: "O tym decyduje osoba, w której imieniu dzwonię. Mam to zanotowane, a ona sama się z Państwem skontaktuje. Dziękuję, do widzenia.",
};

static LT: Lines = Lines {
    asking: "Dabar pat to klausiu žmogaus, kurio vardu skambinu. Prašau minutėlę palaukti.",
    waiting: "Ačiū, kad laukiate. Vis dar laukiu atsakymo.",
    not_settled: "Tai sprendžia žmogus, kurio vardu skambinu. Tai užsirašiau.",
    declined: "Žmogus, kurio vardu skambinu, to atsisakė.",
    close: "Tai sprendžia žmogus, kurio vardu skambinu. Tai užsirašiau, ir jis pats su jumis susisieks. Ačiū, viso gero.",
};
