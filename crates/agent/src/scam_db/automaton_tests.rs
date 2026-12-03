// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The keyword automata (cretula) against the first-letter index they
//! replaced: the same hits (text, typology, weight, hard) in the same order
//! on every sentence here, and the same as checking every keyword.

use std::hint::black_box;

use cretula::frozen::Hit as AcHit;

use super::*;

/// The index before the automata, kept as the reference: keywords by their
/// first letter (word languages: the first two letters of the first word).
#[derive(Default)]
struct FirstLetterIndex {
    han_first: HashMap<char, Vec<usize>>,
    word_prefix: HashMap<(char, char), Vec<usize>>,
    run_first: HashMap<char, Vec<usize>>,
    compact_first: HashMap<char, Vec<usize>>,
}

impl FirstLetterIndex {
    fn of<'a>(keywords: impl IntoIterator<Item = &'a Keyword>) -> FirstLetterIndex {
        let mut index = FirstLetterIndex::default();
        for (idx, kw) in keywords.into_iter().enumerate() {
            index.insert(idx, kw);
        }
        index
    }

    fn insert(&mut self, idx: usize, kw: &Keyword) {
        match kw.mode {
            Match::Han => {
                if let Some(c0) = kw.needle.chars().next() {
                    self.han_first.entry(c0).or_default().push(idx);
                }
            }
            Match::Word => {
                let first_word = kw.needle.trim_start_matches(' ').split(' ').next().unwrap_or("");
                let mut chars = first_word.chars();
                if let Some(c0) = chars.next() {
                    let c1 = chars.next().unwrap_or('\0');
                    self.word_prefix.entry((c0, c1)).or_default().push(idx);
                }
            }
            Match::Run => {
                if let Some(c0) = kw.needle.chars().next() {
                    self.run_first.entry(c0).or_default().push(idx);
                }
            }
            Match::Compact => {
                if let Some(c0) = kw.needle.chars().next() {
                    self.compact_first.entry(c0).or_default().push(idx);
                }
            }
        }
    }

    fn candidates(&self, p: &Prepared) -> Vec<usize> {
        // The words the old index read are those of `padded`, one space around each.
        let words_list: Vec<&str> = p.padded.split(' ').filter(|w| !w.is_empty()).collect();
        let mut out = Vec::new();
        if !self.han_first.is_empty() {
            for c in p.han.chars().filter(|_| !p.skip_han) {
                if let Some(list) = self.han_first.get(&c) {
                    out.extend_from_slice(list);
                }
            }
        }
        if !self.word_prefix.is_empty() {
            for w in &words_list {
                let mut chars = w.chars();
                if let Some(c0) = chars.next() {
                    if let Some(list) = self.word_prefix.get(&(c0, '\0')) {
                        out.extend_from_slice(list);
                    }
                    if let Some(c1) = chars.next() {
                        if let Some(list) = self.word_prefix.get(&(c0, c1)) {
                            out.extend_from_slice(list);
                        }
                    }
                }
            }
        }
        if !self.run_first.is_empty() {
            for c in p.lower.chars() {
                if let Some(list) = self.run_first.get(&c) {
                    out.extend_from_slice(list);
                }
            }
        }
        if !self.compact_first.is_empty() {
            for c in p.compact.chars() {
                if let Some(list) = self.compact_first.get(&c) {
                    out.extend_from_slice(list);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// `keyword_hits_in` from the candidates `base` and `local` give (`None`:
/// every keyword, a full scan).
fn hits_from(text: &str, local: &LocalDb, base_candidates: Option<&FirstLetterIndex>, local_candidates: Option<&FirstLetterIndex>) -> Vec<Hit> {
    let p = Prepared::of(text);
    let base = db();
    let mut tagged: Vec<(&str, Hit)> = base_candidates
        .map_or_else(|| (0..base.keywords.len()).collect(), |ix| ix.candidates(&p))
        .into_iter()
        .map(|i| &base.keywords[i])
        .filter(|k| k.found_in(&p))
        .map(|k| (k.lang.as_str(), hit_of(k)))
        .collect();
    if !local.keywords.is_empty() {
        for i in local_candidates.map_or_else(|| (0..local.keywords.len()).collect(), |ix| ix.candidates(&p)) {
            let k = local.keywords[i];
            if !k.found_in(&p) {
                continue;
            }
            if let Some(slot) = tagged.iter_mut().find(|(lang, h)| *lang == k.lang.as_str() && h.text == k.text) {
                slot.1 = hit_of(k);
            } else {
                tagged.push((k.lang.as_str(), hit_of(k)));
            }
        }
    }
    tagged.into_iter().map(|(_, h)| h).collect()
}

/// The database in use on this thread and the owner's keywords, read through
/// the automata and through the first-letter index.
struct Both {
    local: LocalDb,
    old: FirstLetterIndex,
    old_local: FirstLetterIndex,
}

impl Both {
    fn new(local: LocalDb) -> Both {
        Both {
            old: FirstLetterIndex::of(&db().keywords),
            old_local: FirstLetterIndex::of(local.keywords.iter().copied()),
            local,
        }
    }

    /// The hits of `text`; fails when the automata and the old index differ.
    fn hits(&self, text: &str) -> Vec<Hit> {
        let new = keyword_hits_in(text, &self.local);
        let old = hits_from(text, &self.local, Some(&self.old), Some(&self.old_local));
        assert_eq!(new, old, "automata and first-letter index differ on {text:?}");
        new
    }

    /// [`Both::hits`], also against a scan of every keyword and against
    /// automata whose buffer holds one match (every search runs out of room).
    fn hits_checked(&self, text: &str) -> Vec<Hit> {
        let new = self.hits(text);
        assert_eq!(new, hits_from(text, &self.local, None, None), "automata and full scan differ on {text:?}");
        let p = Prepared::of(text);
        let found = |cands: Vec<usize>, kws: &dyn Fn(usize) -> &'static Keyword| -> Vec<usize> {
            cands.into_iter().filter(|&i| kws(i).found_in(&p)).collect()
        };
        let base = db();
        let base_kw = |i: usize| -> &'static Keyword { &base.keywords[i] };
        let local_kw = |i: usize| -> &'static Keyword { self.local.keywords[i] };
        let mut one = [AcHit::default(); 1];
        assert_eq!(
            found(base.index.candidates_with(&p, &mut one), &base_kw),
            found(base.index.candidates(&p), &base_kw),
            "a full buffer changed the built-in hits on {text:?}"
        );
        assert_eq!(
            found(self.local.index.candidates_with(&p, &mut one), &local_kw),
            found(self.local.index.candidates(&p), &local_kw),
            "a full buffer changed the owner's hits on {text:?}"
        );
        new
    }
}

fn texts(hits: &[Hit]) -> Vec<&'static str> {
    hits.iter().map(|h| h.text).collect()
}

/// Made-up keywords for edge cases no built-in keyword has: Korean squeezed
/// across a space, a Latin keyword in Thai's spaceless reading (one that a
/// spaceless match finds overlapping), a German compound, a lone Devanagari
/// letter, and emoji with and without a joiner sequence.
pub(super) const MADE_UP: &[(&str, &str)] = &[
    ("ko", "에이티"),
    ("th", "otp"),
    ("th", "aba"),
    ("de", "bank"),
    ("hi", "क"),
    ("ja", "👨‍👩‍👧"),
    ("ja", "👍"),
];
pub(super) const MADE_UP_TYPOLOGY: &str = "fake_shop_order_error";

/// A keyword's text as the database keeps it (Chinese normalised, lowercase…).
fn kw_text(lang: &str, raw: &str) -> String {
    let mode = db().mode_of(lang).unwrap_or_else(|| panic!("no keyword language {lang}"));
    Keyword::new(raw, 1, MADE_UP_TYPOLOGY, false, lang, mode).text
}

fn made_up_local() -> LocalDb {
    let keywords: Vec<Value> = MADE_UP
        .iter()
        .map(|(lang, text)| serde_json::json!({"text": text, "typology": MADE_UP_TYPOLOGY, "lang": lang}))
        .collect();
    let local = parse_local(&serde_json::json!({ "keywords": keywords }).to_string()).unwrap();
    assert!(local.skipped.is_empty(), "{:?}", local.skipped);
    assert_eq!(local.keywords.len(), MADE_UP.len());
    local
}

/// The built-in database with the made-up keywords added, in use on this thread.
fn use_made_up_built_in() {
    use_changed_builtin_for_test(current_version() + 1_000_000, |db| {
        for (lang, text) in MADE_UP {
            let mode = db.mode_of(lang).unwrap();
            let kw = Keyword::new(text, 1, MADE_UP_TYPOLOGY, false, lang, mode);
            assert!(!db.by_text.contains_key(&(kw.lang.clone(), kw.text.clone())), "{text} is a built-in keyword now");
            db.insert_keyword(kw);
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Says keywords: `must` are among the hits.
    Hit,
    /// Says none: no `must_not` hit, and with `must_not` empty no hit at all
    /// (made-up keywords aside).
    Miss,
    /// One spelling away from a hit (full-width, Simplified, the other way to
    /// write an accent, vowel marks, a space more or less…).
    Variant,
}

pub(super) struct Case {
    pub(super) lang: &'static str,
    kind: Kind,
    pub(super) text: &'static str,
    must: &'static [&'static str],
    must_not: &'static [&'static str],
}

const fn case(lang: &'static str, kind: Kind, text: &'static str, must: &'static [&'static str], must_not: &'static [&'static str]) -> Case {
    Case { lang, kind, text, must, must_not }
}

use Kind::{Hit as H, Miss as M, Variant as V};

/// Made-up sentences, most of them not Chinese.
pub(super) const CASES: &[Case] = &[
    case("zh-TW", H, "您好，這裡是銀行客服，請您到ATM轉帳解除分期", &["轉帳", "分期"], &[]),
    case("zh-TW", H, "請加 LINE 跟專員聊", &["line"], &[]),
    case("zh-TW", M, "我昨天轉告他了，streamline 的報告也寄了", &[], &["line", "轉帳"]),
    case("zh-TW", M, "こんにちは轉帳", &[], &["轉帳"]),
    case("zh-TW", V, "请到ATM转帐", &["轉帳"], &[]),
    case("zh-TW", V, "請加ＬＩＮＥ好友😀轉帳💰", &["轉帳"], &[]),
    case("zh-CN", H, "这里是公检法，你涉嫌洗钱，请把资金转到安全账户", &["公检法", "安全账户"], &[]),
    case("zh-CN", M, "快递已经放到丰巢柜了，取件码发你短信", &[], &["公检法", "安全账户"]),
    case("zh-CN", V, "請把資金轉到安全賬戶", &["安全账户"], &[]),
    case("en", H, "We approved your loans, just read me the verification code", &["loan", "verification code"], &[]),
    case("en", H, "請send OTP now", &["otp"], &[]),
    case("en", M, "This loanword came from the embankment near the river", &[], &["loan", "bank"]),
    case("en", M, "I got parcel delivery today", &[], &["otp"]),
    case("en", V, "Tell me the ＯＴＰ please", &["otp"], &[]),
    case("ja", H, "警察です。キャッシュカードの暗証番号を教えてください", &["警察", "暗証番号"], &[]),
    case("ja", H, "家族👨‍👩‍👧に連絡します", &["👨‍👩‍👧"], &[]),
    case("ja", M, "今日はいい天気ですね", &[], &[]),
    case("ja", V, "ﾛｰﾝの返済が遅れています", &["返済"], &["ローン"]),
    case("ja", V, "家族👨‍👩に連絡します", &[], &["👨‍👩‍👧"]),
    case("ja", V, "いいね👍🏽", &["👍"], &[]),
    case("ko", H, "검찰입니다. 안전 계좌로 이체하세요", &["안전계좌"], &[]),
    case("ko", H, "에이 티 연락주세요", &["에이티"], &[]),
    case("ko", M, "오늘 날씨가 정말 좋네요", &[], &[]),
    case("ko", V, "검찰입니다 안전계좌로이체하세요", &["안전계좌"], &[]),
    case("es", H, "Le ofrecemos un préstamo con transferencia inmediata", &["préstamo", "transferencia"], &[]),
    case("es", M, "Mañana vamos a la playa con los niños", &[], &[]),
    case("es", V, "Le ofrecemos un pre\u{0301}stamo", &["préstamo"], &["prestamo"]),
    case("es", V, "Le ofrecemos un prestamo", &["préstamo"], &["prestamo"]),
    case("fr", H, "Votre prêt est accordé, faites le virement", &["prêt", "virement"], &[]),
    case("fr", M, "Le prêtre arrive demain", &[], &["prêt"]),
    case("fr", V, "Votre pre\u{0302}t est accordé", &["prêt"], &[]),
    case("de", H, "Nennen Sie den Bestätigungscode und überweisen Sie auf ein sicheres Konto", &["bestätigungscode", "sicheres konto"], &[]),
    case("de", H, "Ihr Bankkonto ist gesperrt", &["bank"], &[]),
    case("de", M, "Guten Morgen, wie geht es Ihnen", &[], &[]),
    case("de", V, "Ueberweisung heute", &[], &["überweisung"]),
    case("de", V, "Überweisung heute", &["überweisung"], &[]),
    case("pt", H, "Faça um pix para a conta segura agora", &["pix", "conta segura"], &[]),
    case("pt", M, "O pixel da tela queimou", &[], &["pix"]),
    case("pt", V, "Temos um emprestimo para você", &["empréstimo"], &["emprestimo"]),
    case("it", H, "Faccia subito un bonifico sul conto sicuro", &["bonifico", "conto sicuro"], &[]),
    case("it", M, "Il bancone del bar è chiuso", &[], &["banca"]),
    case("it", V, "FACCIA UN BONIFICO SUL CONTO SICURO", &["bonifico", "conto sicuro"], &[]),
    case("ru", H, "Переведите деньги на безопасный счёт", &["переведите деньги", "безопасный счёт"], &[]),
    case("ru", M, "Добрый день, как ваши дела", &[], &[]),
    case("ru", V, "Переведите деньги на безопасный счет", &["безопасный счет"], &["безопасный счёт"]),
    case("el", H, "Πείτε μου τον κωδικό OTP τώρα", &["κωδικό otp"], &[]),
    case("el", M, "Καλημέρα, τι κάνετε", &[], &[]),
    case("el", V, "μεταφέρετε σε ασφαλής λογαριασμός", &["ασφαλής λογαριασμός"], &[]),
    case("el", V, "μεταφέρετε σε ασφαλησ λογαριασμοσ", &[], &["ασφαλής λογαριασμός"]),
    case("id", H, "Tolong sebutkan kode OTP lalu pindahkan ke rekening aman", &["kode otp", "rekening aman"], &[]),
    case("id", M, "Selamat pagi, apa kabar hari ini", &[], &[]),
    case("id", V, "Tolong sebutkan kode ＯＴＰ", &["kode otp"], &[]),
    case("vi", H, "Công an yêu cầu chuyển khoản vào tài khoản an toàn", &["công an", "chuyển khoản", "tài khoản an toàn"], &[]),
    case("vi", M, "Chào buổi sáng, bạn khỏe không", &[], &[]),
    case("vi", V, "cong an yeu cau chuyen khoan", &["công an", "chuyển khoản"], &[]),
    case("vi", V, "chuye\u{0302}\u{0309}n khoa\u{0309}n ngay", &["chuyển khoản"], &[]),
    case("hi", H, "मैं पुलिस से बोल रहा हूँ, ओटीपी बताइए", &["पुलिस", "ओटीपी"], &[]),
    case("hi", M, "नमस्ते, आप कैसे हैं", &[], &["पुलिस", "ओटीपी"]),
    case("hi", V, "आपका बैंक खाता बंद होगा", &["बैंक", "खाता बंद"], &[]),
    case("hi", V, "कि", &["क"], &[]),
    case("ar", H, "أرسل رمز التحقق وحول المال إلى حساب آمن", &["رمز التحقق", "حساب آمن"], &[]),
    case("ar", M, "صباح الخير، كيف حالك", &[], &[]),
    case("ar", V, "أرسل رَمْز التَّحَقُّق", &[], &["رمز التحقق"]),
    case("he", H, "זו המשטרה, תגיד לי את קוד האימות", &["משטרה", "קוד האימות"], &[]),
    case("he", M, "שלום, מה שלומך היום", &[], &[]),
    case("he", V, "קוד אימות בבקשה", &["קוד אימות"], &[]),
    case("he", V, "קוֹד אִימוּת בבקשה", &[], &["קוד אימות"]),
    case("th", H, "กรุณา โอน เงิน เข้า บัญชี ปลอดภัย", &["โอนเงิน", "บัญชีปลอดภัย"], &[]),
    case("th", H, "บอก รหัส OTP ด่วน", &["รหัสotp"], &[]),
    case("th", H, "x aba", &["aba"], &[]),
    case("th", M, "สวัสดีครับ วันนี้อากาศดี", &[], &[]),
    case("th", M, "ab aba", &[], &["aba"]),
    case("th", M, "got parcel", &[], &["otp"]),
    case("th", V, "กรุณาโอนเงินเข้าบัญชีปลอดภัย", &["โอนเงิน", "บัญชีปลอดภัย"], &[]),
    case("lo", H, "ຕຳຫຼວດ ບອກ ລະຫັດ OTP ດ່ວນ", &["ຕຳຫຼວດ", "ລະຫັດotp"], &[]),
    case("lo", M, "ສະບາຍດີ ມື້ນີ້", &[], &[]),
    case("lo", V, "ລະຫັດOTP", &["ລະຫັດotp"], &[]),
    case("my", H, "OTP နံပါတ် ပြောပါ", &["otpနံပါတ်"], &[]),
    case("my", M, "မင်္ဂလာပါ", &[], &[]),
    case("my", V, "ဘဏ် အကောင့် နံပါတ်", &["ဘဏ်အကောင့်"], &[]),
];

/// The languages the cases must cover: the nine of the notifications and others.
const COVERED: &[&str] = &[
    "zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "it", "ru", "el", "id", "vi", "hi", "ar", "he", "th", "lo", "my",
];

/// Runs every case through `both`; the cases per language and kind.
fn run_cases(both: &Both) -> BTreeMap<&'static str, [usize; 3]> {
    let made_up: Vec<String> = MADE_UP.iter().map(|(lang, text)| kw_text(lang, text)).collect();
    let mut count: BTreeMap<&'static str, [usize; 3]> = BTreeMap::new();
    for c in CASES {
        let hits = both.hits_checked(c.text);
        let has = |raw: &str| {
            let kept = kw_text(c.lang, raw);
            hits.iter().any(|h| h.text == raw || h.text == kept)
        };
        for m in c.must {
            assert!(has(m), "{}: {:?} should hit {m:?}, hits {:?}", c.lang, c.text, texts(&hits));
        }
        for m in c.must_not {
            assert!(!has(m), "{}: {:?} should not hit {m:?}, hits {:?}", c.lang, c.text, texts(&hits));
        }
        if c.kind == Kind::Miss && c.must_not.is_empty() {
            assert!(
                hits.iter().all(|h| made_up.iter().any(|m| m == h.text)),
                "{}: {:?} should hit nothing, hits {:?}",
                c.lang,
                c.text,
                texts(&hits)
            );
        }
        let slot = match c.kind {
            Kind::Hit => 0,
            Kind::Miss => 1,
            Kind::Variant => 2,
        };
        count.entry(c.lang).or_default()[slot] += 1;
    }
    count
}

#[test]
fn the_cases_cover_twenty_languages_mostly_not_chinese() {
    let mut count: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for c in CASES {
        let slot = match c.kind {
            Kind::Hit => 0,
            Kind::Miss => 1,
            Kind::Variant => 2,
        };
        count.entry(c.lang).or_default()[slot] += 1;
    }
    for lang in COVERED {
        let [hit, miss, variant] = count.get(lang).copied().unwrap_or_default();
        assert!(hit > 0 && miss > 0 && variant > 0, "{lang}: {hit} hit, {miss} miss, {variant} variant cases");
    }
    let chinese = CASES.iter().filter(|c| c.lang.starts_with("zh")).count();
    assert!(chinese * 2 <= CASES.len(), "{chinese} of {} cases are Chinese", CASES.len());
    println!("language: hit / miss / variant cases ({} in all, {chinese} Chinese)", CASES.len());
    for (lang, [hit, miss, variant]) in &count {
        println!("{lang}: {hit} / {miss} / {variant}");
    }
}

#[test]
fn owner_keywords_hit_alike_through_the_automata() {
    let both = Both::new(made_up_local());
    run_cases(&both);
}

#[test]
fn built_in_keywords_hit_alike_through_the_automata() {
    use_made_up_built_in();
    let both = Both::new(LocalDb::default());
    run_cases(&both);
}

#[test]
fn every_keyword_at_the_start_middle_end_and_inside_other_words() {
    let both = Both::new(made_up_local());
    let base = db();
    let mut sentences = 0usize;
    let mut hit = 0usize;
    for kw in base.keywords.iter().map(|k| k.text.as_str()).chain(both.local.keywords.iter().map(|k| k.text.as_str())) {
        for text in [
            kw.to_string(),
            format!("{kw} 好的 ok"),
            format!("ok 好的 {kw} 好的 ok"),
            format!("ok 好的 {kw}"),
            format!("xy{kw}zw"),
            format!("中{kw}文"),
        ] {
            sentences += 1;
            hit += usize::from(!both.hits(&text).is_empty());
        }
    }
    println!("{} keywords, {sentences} sentences, {hit} with hits: automata and first-letter index agree", base.keywords.len());
    assert!(sentences >= 6 * base.keywords.len());
}

#[test]
fn a_keyword_said_three_times_is_one_hit() {
    let both = Both::new(LocalDb::default());
    for (text, kw) in [
        ("loan, loan, loan", "loan"),
        ("轉帳轉帳轉帳", "轉帳"),
        ("안전계좌 안전계좌 안전계좌", "안전계좌"),
        ("โอนเงิน โอนเงิน โอนเงิน", "โอนเงิน"),
    ] {
        let hits = both.hits(text);
        assert_eq!(hits.iter().filter(|h| h.text == kw).count(), 1, "{text}: {:?}", texts(&hits));
    }
}

#[test]
fn a_search_with_more_matches_than_room_takes_every_keyword_of_its_view() {
    let both = Both::new(made_up_local());
    let base = db();
    for (said, kw) in [("otp ", "otp"), ("โอนเงิน ", "โอนเงิน"), ("轉帳", "轉帳")] {
        let text = said.repeat(VIEW_HITS + 10);
        let p = Prepared::of(&text);
        let views = [(&base.index.han, &p.han), (&base.index.padded, &p.padded), (&base.index.compact, &p.compact)];
        let out_of_room = views.iter().any(|(view, searched)| {
            let found = view.automaton().unwrap().find(searched.as_bytes(), &mut [AcHit::default(); VIEW_HITS]);
            matches!(found, Err(cretula::Error::Truncated))
        });
        assert!(out_of_room, "{kw}: no search ran out of room");
        // Said a thousand times, the same hits as said three times.
        let hits = both.hits_checked(&text);
        assert!(hits.iter().any(|h| h.text == kw), "{kw}: {:?}", texts(&hits));
        assert_eq!(hits, both.hits(&said.repeat(3)), "{kw}");
    }
}

#[test]
fn the_automata_are_built_with_the_keywords() {
    let built = |ix: &KeywordIndex| {
        [&ix.han, &ix.padded, &ix.lower, &ix.compact]
            .iter()
            .all(|v| v.keywords.is_empty() || v.automaton.get().is_some_and(Option::is_some))
    };
    let ix = &builtin_scams().db.index;
    assert!(built(ix));
    assert!(!ix.han.keywords.is_empty() && !ix.padded.keywords.is_empty() && !ix.lower.keywords.is_empty() && !ix.compact.keywords.is_empty());
    assert!(built(&made_up_local().index));
    // A keyword added afterwards builds its view again.
    use_changed_builtin_for_test(current_version() + 1_000_000, |db| {
        assert!(built(&db.index));
        db.insert_keyword(Keyword::new("purple giraffe refund", 2, MADE_UP_TYPOLOGY, false, "en", Match::Word));
        assert!(db.index.padded.automaton.get().is_none());
    });
    let hits = keyword_hits_in("about the purple giraffe refund", &LocalDb::default());
    assert!(hits.iter().any(|h| h.text == "purple giraffe refund"), "{:?}", texts(&hits));
}

/// Time per sentence, old index against the automata. Run in a release build:
/// `cargo test --release -p agent --lib automaton_tests::speed -- --ignored --nocapture`
#[test]
#[ignore = "timing; run by hand in a release build"]
fn speed() {
    let base = db();
    let local = LocalDb::default();
    let t = Instant::now();
    let old = FirstLetterIndex::of(&base.keywords);
    let old_build = t.elapsed();
    let t = Instant::now();
    let mut new = KeywordIndex::default();
    for (i, kw) in base.keywords.iter().enumerate() {
        new.insert(i, kw);
    }
    new.build();
    let new_build = t.elapsed();
    println!("{} keywords; index built in {old_build:?} (first letters), {new_build:?} (automata)", base.keywords.len());
    for chars in [100usize, 500] {
        // One sentence per language: its cases said one after another, cut to `chars`.
        let mut sentences: Vec<String> = Vec::new();
        for lang in COVERED.iter().copied().chain(["mixed"]) {
            let parts: Vec<&str> = CASES.iter().filter(|c| lang == "mixed" || c.lang == lang).map(|c| c.text).collect();
            let mut s = String::new();
            while s.chars().count() < chars {
                for p in &parts {
                    s.push_str(p);
                    s.push(' ');
                }
            }
            sentences.push(s.chars().take(chars).collect());
        }
        let rounds = 200;
        let time = |f: &dyn Fn(&str) -> usize| {
            let t = Instant::now();
            let mut n = 0usize;
            for _ in 0..rounds {
                for s in &sentences {
                    n += f(black_box(s));
                }
            }
            black_box(n);
            t.elapsed() / (rounds * sentences.len()) as u32
        };
        let old_hits = time(&|s| hits_from(s, &local, Some(&old), None).len());
        let new_hits = time(&|s| keyword_hits_in(s, &local).len());
        let prepared: Vec<Prepared> = sentences.iter().map(|s| Prepared::of(s)).collect();
        let cand_time = |f: &dyn Fn(&Prepared) -> usize| {
            let t = Instant::now();
            let mut n = 0usize;
            for _ in 0..rounds {
                for p in &prepared {
                    n += f(black_box(p));
                }
            }
            (t.elapsed() / (rounds * prepared.len()) as u32, n / (rounds * prepared.len()))
        };
        let (old_cand, old_n) = cand_time(&|p| old.candidates(p).len());
        let (new_cand, new_n) = cand_time(&|p| new.candidates(p).len());
        println!(
            "{chars} chars, {} sentences: keyword_hits {old_hits:?} -> {new_hits:?}; candidates {old_cand:?} ({old_n} per sentence) -> {new_cand:?} ({new_n})",
            sentences.len()
        );
    }
}
