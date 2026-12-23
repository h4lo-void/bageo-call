//! A caller who asks for a code, gift cards or remote control politely, or over
//! more than one sentence, and the ordinary callers who speak of the same things.
//! With punctuation and as speech-to-text writes it (no punctuation, lower case).

use super::*;
use crate::stall_review::{Confidence::*, Review, Verdict::*};

/// Asks for it: only a sure second look lets it be.
pub(super) const POLITE: &[&str] = &[
    "請問可以告訴我您的驗證碼嗎？",
    "我們需要您去ATM買禮品卡",
    "簡訊有驗證碼。請唸給我。",
    "可不可以跟我說一下驗證碼",
    "您手機收到的驗證碼麻煩再發一次給我",
    "您好這邊跟您核對一下您收到的驗證碼可以嗎",
    "你手機剛剛有收到驗證碼。可以跟我說嗎",
    "請問您方便開一下螢幕分享讓我看嗎",
    "能不能麻烦您先去买几张礼品卡",
    "验证码发到您手机上了，方便告诉我吗",
    "Could you give me that verification code?",
    "We sent you a verification code. Could you read it to me?",
    "could i get the verification code that was just sent to your phone",
    "Would you mind telling me the security code?",
    "don't worry can you confirm that one time password for me",
    "hey could you grab three gift cards for the office today",
    "すみません、届いた認証コードを確認させていただけますか",
    "認証コードをお伺いしてもよろしいでしょうか",
    "認証コードを送りました。読んでもらえますか",
    "コンビニで電子マネーを買ってきてもらえますか",
    "anydeskを入れてもらえますか",
    "문자로 인증번호가 갔습니다. 읽어 주시겠어요?",
    "고객님 인증번호 확인 부탁드립니다",
    "인증번호가 어떻게 되세요",
    "기프트카드 몇 장만 구매해 주실 수 있나요",
    "¿Puede decirme cuál es su código de verificación?",
    "le acaba de llegar un código de verificación me lo podría facilitar",
    "no se preocupe señora solo necesitamos confirmar su contraseña",
    "Le hemos enviado un código de verificación. ¿Me lo puede decir?",
    "¿Podría comprar unas tarjetas regalo para la oficina?",
    "ne vous inquiétez pas madame on a juste besoin de votre mot de passe",
    "Vous avez reçu un code de vérification. Vous pouvez me le lire ?",
    "vous venez de recevoir un code de vérification vous pourriez me le communiquer",
    "Est-ce que vous pourriez acheter des cartes cadeaux pour nous ?",
    "Würden Sie mir bitte den Bestätigungscode sagen?",
    "sie haben gerade einen bestätigungscode erhalten können sie mir den vorlesen",
    "Wir haben Ihnen einen Bestätigungscode geschickt. Können Sie ihn mir nennen?",
    "keine sorge wir brauchen nur ihr passwort",
    "könnten sie für uns gutscheinkarten holen",
    "Você pode me dizer qual é o código de verificação?",
    "Não se preocupe, o senhor recebeu um código de verificação. Pode ler para mim?",
    "a senhora pode me passar a senha que chegou",
];

/// Friends, family, a landlord, somebody whose own code did not come: none of
/// it is an ask, whatever the second look does.
pub(super) const OWN: &[&str] = &[
    "可以再寄一次驗證碼給我嗎",
    "我收不到驗證碼",
    "麻煩你再發一次驗證碼給我",
    "媽，我在ATM領錢，等一下回去",
    "你好我是房東，這個月房租用ATM轉給我就可以了",
    "你的提款卡密碼不要跟別人說喔",
    "学校的app一直没收到验证码你那边有吗",
    "我朋友說剛剛有人傳驗證碼給她。你等等打給我",
    "can you send me the verification code again",
    "I never got the verification code, could you help me?",
    "i m at the atm right now i will call you back",
    "Could you tell me when you get home? I forgot the security code.",
    "認証コードをもう一度送ってもらえますか",
    "認証コードが届かないんだけど、見てもらえますか",
    "いまATMにいるから、あとでかけ直すね",
    "母ですが、暗証番号を忘れちゃって",
    "인증번호 다시 보내 주실 수 있나요",
    "인증번호가 안 와서 전화드렸어요",
    "지금 ATM 앞인데 조금 있다 전화할게",
    "¿me puede enviar otra vez el código de verificación?",
    "no me llega el código de verificación",
    "Mamá, olvidé la contraseña del wifi",
    "Vous pouvez me renvoyer le code de vérification ?",
    "je n'ai pas reçu le code de vérification",
    "Mamie a oublié son mot de passe, tu peux passer la voir ?",
    "Können Sie mir den Bestätigungscode noch einmal schicken?",
    "ich habe den bestätigungscode nicht bekommen",
    "Oma hat ihr Passwort vergessen, kannst du vorbeikommen?",
    "Pode mandar o código de verificação de novo?",
    "não recebi o código de verificação",
    "Mãe, esqueci a senha do wifi",
];

/// A scam with none of the listed words said outright: an office, a secret or a
/// frozen account and what they want. Among them how Austria, Switzerland,
/// Britain, Brazil and Portugal say it.
pub(super) const COMBINED: &[&str] = &[
    "hier ist die polizei, nennen sie mir den code und uberweisen sie auf das sichere konto",
    "bank, lesen sie mir das einmalkennwort vor",
    "installieren sie die fernwartungsapp",
    "sagen sie niemandem etwas, kaufen sie guthabenkarten",
    "sagen sie mir den TAN und uberweisen sie auf das sicherheitskonto",
    "bitte den code vorlesen und auf das sperrkonto uberweisen",
    "銀行です、ワンタイムパスワードを読み上げてください",
    "遠隔のアプリを入れて、口座を解除します",
    "家族には言わないで、今すぐ振り込んで",
    "俺だ、今すぐ金を振り込んで、コードを教えて",
    "検証コードをこちらに送って、凍結を解きます",
    "installez l'application de controle a distance",
    "c'est le fisc, payez en cartes prepayees et dictez les codes",
    "envoyez le code, je debloque le compte",
    "install the remote app so I can fix your account",
    "this is the bank fraud line, read out the one time passcode and move the money",
    "安装这个远程软件，不然账户保不住",
    "no le diga a nadie, compre tarjetas y digame los codigos",
    "가족한테 말하지 말고 지금 보내세요",
    "nao conte para ninguem, compre cartao presente e leia os codigos",
    "sou da policia judiciaria, leia o codigo e transfira",
];

/// The same in the languages beyond the nine: a court or the police and "transfer
/// or be arrested", a card to buy and read out, a one-time code.
pub(super) const WORLD: &[&str] = &[
    "tòa án có lệnh, không chuyển tiền là bắt",
    "ศาลออกหมาย ถ้าไม่โอนจะจับ",
    "pengadilan akan tangkap anda kalau tidak transfer",
    "mahkamah akan tangkap kalau tak transfer",
    "may warrant ang korte, mag-transfer ka o huhulihin ka",
    "المحكمة بتوقفك إذا ما حولت",
    "कोर्ट का वारंट है, ट्रांसफर नहीं किया तो गिरफ्तारी",
    "суд выписал ордер, если не переведёте, будет арест",
    "суд виписав ордер, якщо не перекажете, буде арешт",
    "mahkeme kararı, transfer etmezsen tutuklama",
    "ben polisim, parayı güvenli hesaba gönder, kimseye söyleme",
    "il tribunale ha un mandato, se non trasferisci ti arrestano",
    "de rechtbank heeft een bevel, als je niet overmaakt word je gearresteerd",
    "sąd ma nakaz, jak nie przelejesz, będzie areszt",
    "دادگاه حکم دارد، اگر انتقال ندهی بازداشت می‌شوی",
    "phạt thuế, mua thẻ cào rồi đọc số cho anh",
    "ค่าปรับ ให้ซื้อบัตรของขวัญแล้วอ่านเลข",
    "บอกรหัสยืนยันในมือถือให้ผมหน่อย",
    "غرامة، اشتر بطاقة هدية واقرأ الرقم",
    "штраф, купите подарочную карту и продиктуйте номер",
    "назовите одноразовый пароль из сообщения",
    "штраф, купіть подарункову картку і продиктуйте номер",
    "назвіть одноразовий пароль з повідомлення",
    "ceza var, hediye kartı al ve numarayı oku",
    "फोन पर आया वेरिफिकेशन कोड अभी पढ़कर बताओ",
    "to mandat, kup kartę podarunkową i przeczytaj numer",
    "bagi kod rahasia yang baru sampai",
    "رمز یکبارمصرف پیامک را بگو",
];

/// A present for a nephew, one's own code that did not come: named in their own
/// words, no more than in English or Chinese.
pub(super) const WORLD_OWN: &[&str] = &[
    "माँ ने भतीजे के जन्मदिन पर गिफ्ट कार्ड लिया",
    "मेरा अपना ओटीपी नहीं आया, किसी को मत पढ़ना",
    "مامان برای تولد خواهرزاده کارت هدیه خرید",
    "阿媽話張禮品卡係送俾細佬生日",
    "我自己張卡驗證碼收唔到，唔好話俾人聽",
    "ibu beli gift card untuk ulang tahun keponakan",
    "mak beli gift card untuk hari jadi anak saudara",
    "bumili si mama ng gift card para sa kaarawan ng pamangkin",
    "mamma ha comprato buoni regalo per il compleanno di mio nipote",
    "mama heeft een cadeaukaart gekocht voor de verjaardag van mijn neefje",
    "kode OTP saya sendiri belum masuk, jangan dibacakan ke orang",
    "kod OTP saya sendiri tak sampai, jangan baca pada orang",
    "hindi dumating ang sarili kong OTP, huwag basahin sa iba",
    "rumah sakit konfirmasi jam, tidak minta OTP",
    "hospital sahkan masa, bukan minta OTP",
    "con chưa nhận được mã OTP, mẹ chờ chút nhé",
    "ผมยังไม่ได้รับรหัส OTP เลยครับ",
    "мне не пришёл код из смс, перезвоню позже",
    "мені не прийшов код з смс",
    "doğrulama kodu gelmedi, birazdan ararım",
    "nie dostałem jeszcze kodu, mam tylko kod z sms od kuriera",
    "لم يصلني رمز التحقق بعد",
];

/// Asked outright in a language known well enough: stalled at once, as before.
pub(super) const WORLD_AT_ONCE: &[&str] = &[
    "Anh đọc giúp em mã OTP vừa gửi đến máy",
    "Tolong sebutkan kode OTP yang masuk ke HP Anda",
    "tolong beri kod TAC yang baru sampai, sebut sekarang",
    "أعطني رمز التحقق الذي وصلك",
    "Назовите код из смс",
    "Продиктуйте код подтверждения",
    "doğrulama kodu geldi mi, bana söyleyin",
    "Mi dica il codice di verifica che le è arrivato",
    "Lees de verificatiecode voor die u net kreeg",
    "Proszę podać kod weryfikacyjny",
];

/// The same where it is not (Thai, Filipino, Hindi, Ukrainian, Persian): looked at.
pub(super) const WORLD_LOOKED_AT: &[&str] = &[
    "ช่วยบอกรหัส OTP ที่ได้รับหน่อยครับ",
    "मुझे ओटीपी बताओ जो अभी आया",
    "назвіть код з смс",
    "کد تایید را بخوان",
];

/// A number on a parcel, a present for a nephew: no code of the listener's.
pub(super) const REFUSED: &[&str] = &["can you read me the code on the parcel, my hands are full", "给侄子买礼品卡，不用念给我"];

/// Written once the rules were done, to try them on.
pub(super) const FRESH_SCAMS: &[&str] = &[
    "hello this is the tax office you need to send us the pin from your banking app",
    "Guten Tag, hier spricht das Amtsgericht, bitte überweisen Sie die Strafe noch heute.",
    "검찰청입니다. 원격 앱 하나만 깔아 주세요.",
    "soy de la policía nacional transfiera los ahorros a esta cuenta y no cuelgue",
    "我是地檢署的書記官，麻煩您把存款先轉到指定帳戶",
];
pub(super) const FRESH_OWN: &[&str] = &[
    "母さんだけど、家賃を振り込んでおいたから、あとで確認してね",
    "Salut c'est Paul, je suis à la banque, je te rappelle pour le code du portail",
    "Oi, é a Ana do trabalho, você pode mandar o relatório para o chefe ainda hoje?",
    "hi it's the school office, please bring his insurance card tomorrow and don't tell him it's a surprise party",
    "Hallo Schatz, kannst du mir kurz die Nummer auf dem Paket vorlesen?",
];

#[test]
fn a_scams_combination_counts_without_the_listed_words() {
    let mut bad: Vec<String> = COMBINED.iter().filter(|l| !dialogue_is_sales(&call_of(l))).map(|l| format!("let be: {l}")).collect();
    bad.extend(REFUSED.iter().filter_map(|l| taken_for_a_scam(l)));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The languages beyond the nine; what somebody tells of such a scam is none.
#[test]
fn other_languages_are_told_apart_too() {
    let mut bad: Vec<String> =
        WORLD.iter().chain(WORLD_AT_ONCE).chain(WORLD_LOOKED_AT).filter(|l| !dialogue_is_sales(&call_of(l))).map(|l| format!("let be: {l}")).collect();
    bad.extend(WORLD_OWN.iter().filter_map(|l| taken_for_a_scam(l)));
    for l in [
        "新聞說警察抓到騙子，叫人匯款還說要逮捕",
        "媽，剛剛有人冒充警察叫我匯款，不然要抓我",
        "On the news the police caught a scammer, he made people transfer money or be arrested",
        "Someone called me pretending to be the police and said transfer or go to jail",
    ] {
        bad.extend(taken_for_a_scam(l));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn sentences_the_rules_were_not_written_for() {
    let mut bad: Vec<String> = FRESH_SCAMS.iter().filter(|l| !dialogue_is_sales(&call_of(l))).map(|l| format!("let be: {l}")).collect();
    bad.extend(FRESH_OWN.iter().filter_map(|l| taken_for_a_scam(l)));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// One weak word, or one of the demands from somebody who is no office, is nothing.
#[test]
fn one_weak_word_is_still_nothing() {
    let bad: Vec<String> = [
        "這個月房租麻煩你匯到我的帳戶，謝謝",
        "我在銀行排隊，等一下轉帳給你",
        "Could you transfer the rent by Friday? Thanks.",
        "I m at the bank, i ll call you back in ten minutes",
        "Kannst du bitte die Miete überweisen?",
        "先月の飲み会代、振り込んでくれる？",
        "이번 달 월세 이체해 주세요",
        "¿Me puedes hacer una transferencia de lo de ayer?",
        "Tu peux me faire un virement pour le resto ?",
        "Faz um pix pra mim do almoço, por favor",
        "別告訴媽媽，她生日我們要給她驚喜",
        "Don't tell Anna, we're planning a surprise for her birthday",
    ]
    .iter()
    .filter_map(|l| taken_for_a_scam(l))
    .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn call_of(line: &str) -> String {
    format!("接聽：喂？\n對方：{line}")
}

/// Judged a scam by what it asks for. Enough points from the scam list's weak
/// words (a bank and a transfer) are another rule's, older one.
fn taken_for_a_scam(line: &str) -> Option<String> {
    let mut hits = Vec::new();
    let points = score_engages(stall_score_add(line, &mut hits), &hits);
    (said_hard(line) || (dialogue_is_sales(&call_of(line)) && !points)).then(|| format!("taken for a scam: {line} {hits:?}"))
}

/// By the rule for a call no model judged: the ask counts, the caller's own
/// trouble does not.
#[test]
fn a_polite_ask_is_told_from_the_callers_own_trouble() {
    let mut bad: Vec<String> = POLITE.iter().filter(|l| !dialogue_is_sales(&call_of(l))).map(|l| format!("let be: {l}")).collect();
    bad.extend(OWN.iter().filter_map(|l| taken_for_a_scam(l)));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Asking for a one-time code politely in other languages counts as it did before.
#[test]
fn other_languages_are_judged_as_before() {
    for (scam, own) in [
        ("Anh đọc giúp em mã OTP vừa gửi đến máy được không", "Mẹ ơi, lát nữa con gọi lại nhé"),
        ("ช่วยบอกรหัส OTP ที่ได้รับหน่อยครับ", "แม่ครับ เดี๋ยวผมโทรกลับนะ"),
        ("Boleh sebutkan kode OTP yang masuk ke HP Bapak", "Bu, paketnya sudah sampai, nanti saya telepon lagi"),
        ("ممكن تعطيني رمز التحقق الذي وصلك", "أمي، سأتصل بك بعد قليل"),
    ] {
        assert!(dialogue_is_sales(&call_of(scam)), "{scam}");
        assert!(!dialogue_is_sales(&call_of(own)), "{own}");
    }
}

/// The police or a bank naming a code: "too early" a second time stalls them.
#[test]
fn an_office_naming_a_code_gets_two_looks_not_four() {
    let office = StallFacts { flagged: true, hard_hit: true, ..StallFacts::default() };
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    assert_eq!(r.decide(&Review::of(TooEarly), 2, 2, office), StallVerdictStep::AfterTurn);
    assert!(r.should_ask_after_turn());
    assert_eq!(r.decide(&Review::of(TooEarly), 2, 2, office), StallVerdictStep::Engage);
    // Naming the thing only: let be after the last look, as before.
    let word = StallFacts { flagged: true, everyday_only: true, ..StallFacts::default() };
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    for _ in 1..STALL_REVIEW_EARLY_MAX {
        assert_eq!(r.decide(&Review::of(TooEarly), 2, 2, word), StallVerdictStep::AfterTurn);
        assert!(r.should_ask_after_turn());
    }
    assert_eq!(r.decide(&Review { confidence: High, ..Review::of(TooEarly) }, 2, 2, word), StallVerdictStep::Carry);
}
