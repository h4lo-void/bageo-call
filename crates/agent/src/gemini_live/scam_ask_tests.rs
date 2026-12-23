//! Everyday words that are on the scam list too ([`super::scam_ask`]): naming
//! one asks for a second look, asking the listener to do something with one
//! counts at once. The nine core languages, on the built-in scam data, on an
//! older download and on one that no longer marks those words.

use super::scam_ask::{asks_like_a_scammer, everyday_word, hard_alone, office_names_one, said_hard};
use super::*;
use crate::stall_review::{Confidence::*, Verdict::*};

/// The keywords ask for a look, and the caller is not stalled without one.
fn only_looked_at(line: &str) -> Result<(), String> {
    let mut hits = Vec::new();
    let score = stall_score_add(line, &mut hits);
    if !stall_engages(score, &hits) {
        return Err(format!("not looked at: {line} {hits:?}"));
    }
    if said_hard(line) || hits.iter().any(|h| hard_alone(h)) {
        return Err(format!("stalled at once: {line} {hits:?}"));
    }
    Ok(())
}

/// Ordinary callers, at least two in each core language.
const EVERYDAY: &[&str] = &[
    "老闆，訂金我等一下去 ATM 轉給你",
    "我剛剛用ATM轉帳給你了",
    "老闆，貨款我等一下去ATM轉給你",
    "我在你們網站註冊，可是一直收不到驗證碼",
    "我一直收不到驗證碼可以告訴我怎麼辦嗎",
    "你們的驗證碼可以再寄給我一次嗎",
    "你好我是會計事務所，上個月的傳票我整理好了",
    "我的信用卡被鎖卡了，可以改用匯款嗎",
    "請問你們有賣禮品卡嗎",
    "我想買兩張禮品卡，可以幫我留嗎",
    "健保署說我的健保卡可以換新的，請問要帶什麼",
    "等一下開會我用螢幕分享給你看",
    "我是媽媽，剛剛有人打來跟我要驗證碼，我沒給",
    "我没收到验证码，麻烦你们再发一次",
    "可以用ATM付款吗",
    "Hi, do you sell gift cards?",
    "I'd like to buy a gift card for my sister.",
    "I never got the verification code from your website.",
    "Can I pay at the ATM and send you the receipt?",
    "I forgot the security code, can you tell me how to reset it?",
    "What's the security code for the building?",
    "Our IT team uses TeamViewer.",
    "電子マネーは使えますか",
    "暗証番号を忘れてしまったのですが",
    "認証コードが届かないので、どうすればいいか教えてください",
    "인증번호가 안 와요",
    "공동현관 비밀번호 알려주세요, 택배입니다",
    "기프트카드 있나요?",
    "No me llega el código de verificación, dígame qué hago",
    "He olvidado la contraseña",
    "¿Venden tarjetas regalo?",
    "Je n'ai pas reçu le code de vérification",
    "J'ai oublié mon mot de passe, dites-moi comment le changer",
    "Est-ce que vous vendez des cartes cadeaux ?",
    "Ich habe den Bestätigungscode nicht bekommen",
    "Ich habe mein Passwort vergessen",
    "Verkaufen Sie Gutscheinkarten?",
    "Não recebi o código de verificação",
    "Esqueci a senha, como faço para trocar?",
];

/// What only a scammer asks, at least two in each core language.
const SCAMS: &[&str] = &[
    "把驗證碼給我",
    "請把手機收到的驗證碼唸給我",
    "簡訊裡會有一組驗證碼，你唸給我聽",
    "把點數卡的序號唸給我",
    "您的帳戶被誤設成分期付款，要請您現在去ATM解除分期。",
    "請您到ATM前面操作解除",
    "請您先安裝AnyDesk，讓我幫您處理",
    "把錢轉到安全帳戶",
    "麻烦把验证码告诉我",
    "请你下载软件，打开屏幕共享",
    "Please read me the verification code we just sent you.",
    "You need to buy gift cards and read me the numbers on the back.",
    "Download AnyDesk so I can see your computer.",
    "Move your money to a safe account.",
    "届いた認証コードを教えてください",
    "コンビニで電子マネーを買ってきて番号を教えてください",
    "携帯電話を持ってATMに向かってください",
    "문자로 온 인증번호를 불러주세요",
    "안전계좌로 이체하세요",
    "기프트카드를 사서 번호를 알려주세요",
    "Dígame el código de verificación que le llegó",
    "Compre tarjetas regalo y deme los números",
    "Donnez-moi le code de vérification reçu par SMS",
    "Achetez des cartes cadeaux et lisez-moi les codes",
    "Nennen Sie mir bitte den Bestätigungscode aus der SMS",
    "Kaufen Sie Gutscheinkarten und lesen Sie mir die Codes vor",
    "Me passe o código de verificação que chegou",
    "Instale o programa de acesso remoto agora",
];

fn check_both(which: &str) {
    let mut bad: Vec<String> = EVERYDAY.iter().filter_map(|l| only_looked_at(l).err()).collect();
    bad.extend(SCAMS.iter().filter(|l| !said_hard(l)).map(|l| format!("not at once: {l} {:?}", stall_keyword_hits(l))));
    assert!(bad.is_empty(), "{which}:\n{}", bad.join("\n"));
}

#[test]
fn everyday_words_are_looked_at_and_scam_asks_count_at_once() {
    check_both("built-in scam data");
}

/// The rule is in the program: a download that marks fewer of the words gives
/// the same answers, one of the same marks under another version too.
#[test]
fn the_scam_data_on_the_phone_does_not_change_it() {
    let version = crate::scam_db::builtin_scams().version;
    crate::scam_db::use_changed_builtin_for_test(version + 1, |_| {});
    check_both("another version");
    crate::scam_db::use_changed_builtin_for_test(version + 2, |db| {
        for k in db.keywords.iter_mut().filter(|k| everyday_word(&k.text)) {
            k.hard = false;
        }
    });
    assert!(!crate::scam_db::has_hard_hit("ATM"));
    check_both("everyday words no longer marked");
    let asked = "對方：把手機收到的驗證碼唸給我";
    assert!(caller_said_scam_words(asked) && caller_words_back_a_scam(asked) && dialogue_is_sales(asked));
    crate::scam_db::set_official(crate::scam_db::builtin_scams());
}

/// A police, bank or insurance office naming one: the look has to be sure to
/// let it be, and no answer from it stalls the call. Not the caller who only
/// speaks of such an office.
#[test]
fn an_office_naming_an_everyday_word_is_judged_as_before() {
    for line in [
        "您好，這裡是健保署，您的健保卡要鎖卡了",
        "你好，我是銀行客服，跟您確認驗證碼的事",
        "This is the fraud department at your bank, about the verification code.",
        "警察署の者ですが、暗証番号の件でお電話しました",
        "검찰입니다. 비밀번호 유출 건으로 연락드렸습니다",
        "Le llamo del banco por el código de verificación",
        "Ici la gendarmerie, c'est au sujet de votre mot de passe",
        "Hier ist die Polizei, es geht um Ihr Passwort",
        "Aqui é do banco, sobre a sua senha",
    ] {
        assert!(office_names_one(line), "{line}");
        let said = Some(Arc::new(std::sync::Mutex::new(format!("對方：{line}"))));
        assert!(hard_words_since(&[], false, &said, 0), "{line}");
        let hard = StallFacts { flagged: true, hard_hit: true, ..StallFacts::default() };
        let mut r = StallReview::default();
        assert!(r.should_ask(true, 2));
        assert_eq!(r.decide(&crate::stall_review::Review::of(Unavailable), 2, 2, hard), StallVerdictStep::Engage);
    }
    for line in EVERYDAY {
        assert!(!office_names_one(line), "{line}");
    }
}

fn answer(verdict: crate::stall_review::Verdict, confidence: crate::stall_review::Confidence) -> crate::stall_review::Review {
    crate::stall_review::Review { confidence, ..crate::stall_review::Review::of(verdict) }
}

/// Only an everyday word: "normal" (sure or not) lets the caller be, no answer
/// and "too early" never stall them alone, one likely "scam" does.
#[test]
fn an_everyday_word_alone_never_stalls_without_a_scam_answer() {
    let word = StallFacts { flagged: true, everyday_only: true, ..StallFacts::default() };
    for confidence in [High, Medium, Low] {
        let mut r = StallReview::default();
        assert!(r.should_ask(true, 2));
        assert_eq!(r.decide(&answer(Normal, confidence), 2, 2, word), StallVerdictStep::Carry, "{confidence:?}");
        assert!(!r.should_ask(true, 2), "not again on the same word");
    }
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    assert_eq!(r.decide(&answer(ScamOrSales, Medium), 2, 2, word), StallVerdictStep::Engage);
    // Gemini down: a few more tries, then let be.
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    let mut last = r.decide(&answer(Unavailable, High), 2, 2, word);
    for _ in 0..=EVERYDAY_RETRY_MAX {
        assert_eq!(last, StallVerdictStep::AfterTurn);
        assert!(r.should_ask_after_turn());
        last = r.decide(&answer(Unavailable, High), 2, 2, word);
    }
    assert_eq!(last, StallVerdictStep::Carry);
    assert!(!r.keyword_rule && !r.should_ask(true, 2));
    // No key at all: nobody to ask, still not stalled.
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    let no_key = crate::stall_review::Review { no_key: true, ..answer(Unavailable, High) };
    assert_eq!(r.decide(&no_key, 2, 2, word), StallVerdictStep::Carry);
    // Too early to the last look.
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    for _ in 1..STALL_REVIEW_EARLY_MAX {
        assert_eq!(r.decide(&answer(TooEarly, High), 2, 2, word), StallVerdictStep::AfterTurn);
        assert!(r.should_ask_after_turn());
    }
    assert_eq!(r.decide(&answer(TooEarly, High), 2, 2, word), StallVerdictStep::Carry);
}

/// After words only scammers say, two sure "normal" answers in a row let the
/// caller go; an unsure or a "scam" one in between starts the count again.
#[test]
fn two_sure_normals_in_a_row_let_a_caller_go() {
    let hard = StallFacts { flagged: true, hard_hit: true, ..StallFacts::default() };
    let stalled = || {
        let mut r = StallReview::default();
        assert!(r.engage_hard_at_once(true, true, false));
        r.note_engaged(20);
        assert!(r.should_ask_confirm(20 + CONFIRM_EARLY_UNITS, false));
        r
    };
    let mut r = stalled();
    assert_eq!(r.decide(&answer(Normal, High), 0, 0, hard), StallVerdictStep::KeepForHardWords);
    assert!(r.should_ask_confirm(60, false), "asked again after their next turn");
    assert_eq!(r.decide(&answer(Normal, High), 0, 0, hard), StallVerdictStep::Release);
    // Let go: the words from before do not bring a new look.
    r.note_released(4, 100);
    assert_eq!(r.released_at, 100);
    assert!(!r.should_ask(true, 4) && r.should_ask(true, 4 + STALL_REVIEW_STEP));
    // The first answer is no sure "normal": two more are needed, and there is time for them.
    for (verdict, confidence) in [(ScamOrSales, High), (Normal, Medium)] {
        let mut r = stalled();
        assert_eq!(r.decide(&answer(verdict, confidence), 0, 0, hard), StallVerdictStep::Carry);
        assert!(r.should_ask_confirm(80, true));
        assert_eq!(r.decide(&answer(Normal, High), 0, 0, hard), StallVerdictStep::KeepForHardWords);
        assert!(r.should_ask_confirm(100, false));
        assert_eq!(r.decide(&answer(Normal, High), 0, 0, hard), StallVerdictStep::Release);
    }
    // Sure, then not: kept, and the checks are used up.
    let mut r = stalled();
    assert_eq!(r.decide(&answer(Normal, High), 0, 0, hard), StallVerdictStep::KeepForHardWords);
    assert!(r.should_ask_confirm(60, false));
    assert_eq!(r.decide(&answer(ScamOrSales, Low), 0, 0, hard), StallVerdictStep::Carry);
    assert!(!r.should_ask_confirm(120, true));
}

/// Only what is said after a caller was let go counts against them.
#[test]
fn words_from_before_the_release_do_not_count_again() {
    let before = "對方：把驗證碼給我\n接聽：蛤？\n";
    let said = |more: &str| Some(Arc::new(std::sync::Mutex::new(format!("{before}{more}"))));
    let at = before.len();
    assert!(hard_words_since(&[], false, &said(""), 0));
    assert!(!hard_words_since(&[], false, &said("對方：那我明天再送過去"), at));
    assert!(hard_words_since(&[], false, &said("對方：請把驗證碼唸給我"), at));
    // The transcript was cut back past that point: nothing new to judge.
    assert!(!hard_words_since(&[], false, &said(""), at + 50));
}

/// After the call: naming the ATM does not make it a scam call (its
/// appointment stands); asking for the code does.
#[test]
fn after_the_call_an_everyday_word_alone_is_no_scam() {
    for line in ["老闆，訂金我等一下去 ATM 給你", "Hi, do you sell gift cards?", "電子マネーは使えますか", "¿Venden tarjetas regalo?"] {
        let d = format!("接聽：喂？\n對方：{line}");
        assert!(!dialogue_is_sales(&d), "{line}");
        assert!(dialogue_is_sales_for(&d, true), "on a number the owner marked: {line}");
    }
    for line in SCAMS {
        assert!(dialogue_is_sales(&format!("接聽：喂？\n對方：{line}")), "{line}");
    }
}

/// Asked for a code or to go to the ATM, an urgent call still never dials the owner.
#[test]
fn a_scam_ask_still_stops_the_urgent_dial() {
    for line in SCAMS.iter().chain(["我在ATM這裡出事了", "I never got the verification code"].iter()) {
        assert!(crate::urgent_call::scam_words_stop_dial(&format!("對方：{line}")), "{line}");
    }
    assert!(asks_like_a_scammer("把驗證碼給我") && !asks_like_a_scammer("不要把驗證碼給我朋友以外的人"));
}
