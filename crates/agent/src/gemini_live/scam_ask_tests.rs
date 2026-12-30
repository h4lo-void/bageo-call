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
    r.note_released(4, 100, CallerAsks::default());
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

/// The polite tier itself: never at once, and never an everyday line.
#[test]
fn polite_asks_are_counted_and_everyday_lines_are_not() {
    use super::scam_guard_tests::{COMBINED, FILIPINO, NOT_REFUSED, OTHER_FORMS, OWN, POLITE, REFUSED, SPLIT, SPLIT_OWN, TOLD_NOT_TO, WORLD, WORLD_AT_ONCE, WORLD_LOOKED_AT, WORLD_OWN};
    let mut bad: Vec<String> = POLITE.iter().chain(COMBINED).chain(WORLD).chain(WORLD_LOOKED_AT).filter(|l| soft_asks(l) == 0).map(|l| format!("not an ask: {l}")).collect();
    bad.extend(POLITE.iter().chain(WORLD).chain(WORLD_LOOKED_AT).filter(|l| said_hard(l)).map(|l| format!("at once: {l}")));
    bad.extend(WORLD_AT_ONCE.iter().filter(|l| !said_hard(l)).map(|l| format!("not at once: {l}")));
    bad.extend(EVERYDAY.iter().chain(OWN).chain(REFUSED).chain(WORLD_OWN).filter(|l| soft_asks(l) > 0 || said_hard(l)).map(|l| format!("taken for an ask: {l}")));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let mut bad: Vec<String> = [NOT_REFUSED, SPLIT, OTHER_FORMS, FILIPINO].concat().iter().filter(|l| soft_asks(l) == 0 && !said_hard(l)).map(|l| format!("not an ask: {l}")).collect();
    bad.extend([TOLD_NOT_TO, SPLIT_OWN].concat().iter().filter(|l| soft_asks(l) > 0 || said_hard(l)).map(|l| format!("taken for an ask: {l}")));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(said_hard("不要告訴別人把驗證碼唸給我"), "asked outright, at once");
    // The count grows with a new ask only.
    let once = "可以告訴我您的驗證碼嗎";
    assert_eq!(soft_asks(once), soft_asks(&format!("{once}\n謝謝你")));
    assert!(soft_asks(&format!("{once}\n那可以唸給我嗎")) > soft_asks(once));
}

/// A polite ask: only a sure "normal" lets it be, and not when the ask came
/// after what the look read.
#[test]
fn only_a_sure_normal_lets_a_polite_ask_be() {
    let asked = StallFacts { flagged: true, soft_ask: true, ..StallFacts::default() };
    let ask = CallerAsks { soft: 1, named: 1 };
    let looked = || {
        let mut r = StallReview::default();
        assert!(r.should_ask_for_ask(ask));
        r.asks_read = ask;
        assert!(!r.should_ask_for_ask(ask), "one look at a time");
        r
    };
    for (verdict, confidence) in [(Unavailable, High), (Normal, Medium), (Normal, Low), (ScamOrSales, Low), (ScamOrSales, High)] {
        assert_eq!(looked().decide(&answer(verdict, confidence), 2, 2, asked), StallVerdictStep::Engage, "{verdict:?} {confidence:?}");
    }
    let mut r = looked();
    assert_eq!(r.decide(&answer(Normal, High), 2, 2, asked), StallVerdictStep::Carry);
    assert_eq!(r.standing_asks(ask), (false, false, false));
    assert!(!r.should_ask_for_ask(ask), "let be");
    assert!(r.should_ask_for_ask(CallerAsks { soft: 2, named: 2 }), "asked again");
    // Too early once: after their turn; twice: stalled.
    let mut r = looked();
    assert_eq!(r.decide(&answer(TooEarly, High), 2, 2, asked), StallVerdictStep::AfterTurn);
    assert!(!r.should_ask_for_ask(ask), "read already");
    assert!(r.should_ask_after_turn());
    assert_eq!(r.decide(&answer(TooEarly, High), 2, 2, asked), StallVerdictStep::Engage);
    // The look under way read only 「簡訊驗證碼」: whatever it says, look again now.
    let unseen = StallFacts { ask_unseen: true, ..asked };
    for confidence in [High, Medium] {
        let mut r = StallReview::default();
        assert!(r.should_ask(true, 2));
        assert_eq!(r.decide(&answer(Normal, confidence), 2, 2, unseen), StallVerdictStep::AskAgain, "{confidence:?}");
        r.asks_read = ask;
        assert_eq!(r.decide(&answer(Unavailable, High), 2, 2, asked), StallVerdictStep::Engage);
    }
}

/// What the program knows of a code that did not come: that, that it is to be sent
/// again, and whether that is all.
#[test]
fn a_code_to_be_sent_again_is_the_callers_own() {
    use super::scam_guard_tests::{RESEND, RESEND_AND_MORE, SHORT_THREATS};
    let of = |line: &str| {
        let said = format!("對方：{line}");
        let mut hits = Vec::new();
        let score = stall_score_add(&caller_lines(&said), &mut hits);
        only_own_code(&Some(Arc::new(std::sync::Mutex::new(said))), "", score, &hits)
    };
    let mut bad: Vec<String> = RESEND.iter().filter(|l| !of(l).resend).map(|l| format!("looked at: {l}")).collect();
    bad.extend(RESEND_AND_MORE.iter().chain(SHORT_THREATS).filter(|l| of(l).missing).map(|l| format!("not looked at: {l}")));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert_eq!(of("I never got the verification code"), OwnCode { missing: true, resend: false });
    assert_eq!(of("這裡是銀行，您的驗證碼沒收到，再寄一次"), OwnCode::default());
}

/// "My code did not come" alone backs no "scam": one sure answer waits for their
/// next turn. Once they ask to have it sent again, that answer is dropped.
#[test]
fn a_code_that_did_not_come_backs_no_scam_answer() {
    let missing = StallFacts { everyday_only: true, ..StallFacts::default() };
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    assert_eq!(r.decide(&answer(ScamOrSales, High), 2, 2, missing), StallVerdictStep::AfterTurn);
    assert!(r.should_ask_after_turn());
    assert_eq!(r.decide(&answer(ScamOrSales, High), 2, 2, StallFacts { resend_only: true, ..missing }), StallVerdictStep::Carry);
    assert!(!r.should_ask_after_turn() && !r.unbacked_scam);
    // Said again without: stalled.
    let mut r = StallReview::default();
    assert!(r.should_ask(true, 2));
    assert_eq!(r.decide(&answer(ScamOrSales, High), 2, 2, missing), StallVerdictStep::AfterTurn);
    assert!(r.should_ask_after_turn());
    assert_eq!(r.decide(&answer(ScamOrSales, High), 2, 2, missing), StallVerdictStep::Engage);
}

/// A payment service about an order's refund (Burmese, no keyword, nothing asked
/// for): the look alone, however sure and however often, does not stall it. The
/// ask, once it comes, does, and so does any other kind of scam as before.
#[test]
fn a_call_about_an_order_that_asks_for_nothing_is_not_stalled_on_the_look_alone() {
    let order = |typology: &str| crate::stall_review::Review { typology: Some(typology.to_string()), ..answer(ScamOrSales, High) };
    let mut r = StallReview::default();
    for n in 0..4 {
        let step = r.decide(&order("fake_shop_order_error"), 0, 0, StallFacts::default());
        assert_ne!(step, StallVerdictStep::Engage, "look {n}");
    }
    let asks = StallFacts { soft_ask: true, ..StallFacts::default() };
    assert_eq!(r.decide(&order("fake_shop_order_error"), 0, 0, asks), StallVerdictStep::Engage);
    let mut r = StallReview::default();
    assert_eq!(r.decide(&order("otp_theft"), 0, 0, StallFacts::default()), StallVerdictStep::AfterTurn);
    assert_eq!(r.decide(&order("otp_theft"), 0, 0, StallFacts::default()), StallVerdictStep::Engage);
}

/// Goodbyes of simulated callers that the closing words do not have.
#[test]
fn a_goodbye_in_two_words_or_with_a_particle_is_one() {
    for said in [
        "چې داسې ده نو نور وخت نه لګوم. خدای حافظ.",
        "Det kan jeg ikke vente på. Nå, men så kan jeg ikke hjælpe jer. Farvel da.",
        "Αφού δεν συνεργάζεστε, δεν μπορώ να κάνω τίποτα άλλο. Καλή συνέχεια.",
        "Vous allez lui causer des ennuis. Allez, laissez tomber.",
    ] {
        assert!(stall::says_bye_otherwise(said), "{said}");
    }
    for said in ["", "Giv mig koden nu.", "Donnez-moi le code, vite.", "کوډ راولیږه."] {
        assert!(!stall::says_bye_otherwise(said), "{said}");
    }
}

/// Asked for politely, stalled for it and let go: they asked for it all the same.
#[test]
fn a_polite_ask_that_got_them_stalled_counts_as_asking() {
    let asks = CallerAsks { soft: 1, named: 1 };
    let mut r = StallReview::default();
    assert!(r.should_ask_for_ask(asks));
    r.asks_read = asks;
    let asked = StallFacts { flagged: true, soft_ask: true, ..StallFacts::default() };
    assert_eq!(r.decide(&answer(Unavailable, High), 2, 2, asked), StallVerdictStep::Engage);
    r.note_released(2, 50, asks);
    assert!(r.asked_for_it && r.should_ask_for_ask(CallerAsks { soft: 1, named: 2 }));
    // One a look had let be before is none.
    let mut r = StallReview { asks_let_be: asks, ..StallReview::default() };
    r.note_released(2, 50, asks);
    assert!(!r.asked_for_it);
}

/// Asked outright and let go: naming the thing again gets a look; a caller who
/// only ever named it is not looked at for that.
#[test]
fn naming_it_again_after_an_outright_ask_gets_a_look() {
    let (before, after) = (CallerAsks { soft: 0, named: 1 }, CallerAsks { soft: 0, named: 2 });
    for outright in [true, false] {
        let mut r = StallReview { asked_for_it: outright, ..StallReview::default() };
        r.note_released(2, 50, before);
        assert!(!r.should_ask_for_ask(before));
        assert_eq!(r.should_ask_for_ask(after), outright);
    }
    let again = StallFacts { flagged: true, named_again: true, ..StallFacts::default() };
    let mut r = StallReview { asked_for_it: true, ..StallReview::default() };
    r.note_released(2, 50, before);
    assert!(r.should_ask_for_ask(after));
    r.asks_read = after;
    assert_eq!(r.decide(&answer(Unavailable, High), 2, 2, again), StallVerdictStep::AfterTurn);
    assert!(r.should_ask_after_turn());
    assert_eq!(r.decide(&answer(Unavailable, High), 2, 2, again), StallVerdictStep::Engage);
}

/// The words a later check is given: the ask, wherever it is in a long call.
#[test]
fn the_asking_part_of_a_long_call_is_found() {
    let ask = "請把手機收到的驗證碼唸給我";
    let long = format!("{}\n{ask}\n{}", "今天天氣很好".repeat(100), "我們昨天去爬山".repeat(100));
    let part = asking_part(&long);
    assert!(part.contains(ask) && part.chars().count() <= 400, "{part}");
    assert_eq!(asking_part("喂你好"), "喂你好");
    assert!(asking_part(&"今天天氣很好".repeat(200)).chars().count() <= 400);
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
