// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A long call dialogue cut down for the summary model.
//!
//! The old cut kept only the first 4,000 and the last 1,500 characters, so a
//! date, an amount or a promise made in the middle of a 30-minute call never
//! reached the summary. [`clip`] keeps the opening and the ending and, from
//! everything between, the *turns* that carry something the owner may have to
//! act on: dates, amounts, numbers, e-mail addresses, what the caller asked for,
//! what the AI agreed to, and the reply that follows such a turn. Turns are
//! kept whole (cut only past [`TURN_MAX`], and then on a grapheme boundary), in
//! their original order, with the "middle left out" mark where turns were dropped.
//!
//! Nothing here is tied to one language: digits of any script, `@` and
//! currency signs count by themselves; the word lists are only a help for the
//! languages the app writes its own prompts in plus a few more. A language
//! with no entry still keeps whatever has a number in it.

use unicode_segmentation::UnicodeSegmentation;

/// A dialogue up to this many characters goes to the summary model whole.
const LIMIT: usize = 8_000;
/// The opening and the ending always kept, in characters.
const HEAD: usize = 1_500;
const TAIL: usize = 1_500;
/// One turn longer than this is cut (on a grapheme boundary).
const TURN_MAX: usize = 600;
/// …and at most this many characters (a grapheme can be many).
const TURN_CHARS: usize = 900;

const CALLER_PREFIXES: &[&str] = &["對方：", "对方：", "Caller:", "Caller："];
const AI_PREFIXES: &[&str] = &["接聽：", "接听：", "AI:", "AI：", "Answer:"];

/// Words of agreeing / promising / paying / confirming, lower-case.
const PROMISE_WORDS: &[&str] = &[
    // zh (both scripts)
    "答應", "答应", "同意", "簽", "签", "匯", "汇", "轉帳", "转账", "繳", "缴", "付款", "還款", "还款", "保證", "保证", "承諾", "承诺",
    "沒問題", "没问题", "我會", "我会", "確認", "确认", "處理", "处理", "麻煩", "麻烦",
    // ja
    "約束", "承知", "署名", "サイン", "振込", "支払", "返済", "お願い", "確認", "了解",
    // ko
    "약속", "동의", "서명", "송금", "입금", "결제", "상환", "확인", "부탁",
    // en
    "promise", "agree", "sign", "transfer", "payment", "pay ", "owe", "refund", "deposit", "deadline", "confirm", "i will", "i'll",
    "appointment",
    // es
    "prometo", "acepto", "firmo", "firmar", "transferencia", "pagar", "pago", "deuda", "confirm", "voy a", "lo haré",
    // fr
    "promets", "accepte", "signe", "signer", "virement", "paiement", "payer", "dette", "je vais",
    // de
    "verspreche", "einverstanden", "unterschreib", "überweis", "zahlung", "bezahlen", "schulden", "bestätig", "ich werde",
    // pt
    "prometo", "concordo", "assino", "assinar", "pagamento", "dívida", "vou ",
    // ru
    "обещаю", "согласен", "согласна", "подпиш", "перевед", "оплат", "подтверд",
    // ar
    "أعدك", "موافق", "أوقع", "تحويل", "دفع", "أؤكد",
    // th
    "สัญญา", "ตกลง", "เซ็น", "โอน", "ชำระ", "ยืนยัน",
    // hi
    "वादा", "सहमत", "हस्ताक्षर", "भुगतान", "पुष्टि",
];

/// Words naming a piece of somebody's personal data, lower-case.
const PERSONAL_WORDS: &[&str] = &[
    "地址", "信箱", "身分證", "身份证", "帳號", "帳戶", "账号", "账户", "帳務", "账务", "卡號", "卡号", "驗證碼", "验证码", "密碼", "密码",
    "住所", "メール", "口座", "暗証",
    "주소", "이메일", "계좌", "비밀번호",
    "address", "e-mail", "email", "account", "password", "card number", "billing",
    "dirección", "correo", "cuenta", "contraseña",
    "adresse", "courriel", "compte", "mot de passe",
    "konto", "passwort",
    "endereço", "senha",
    "адрес", "почт", "счёт", "счет", "пароль",
    "عنوان", "بريد", "حساب", "كلمة المرور",
    "ที่อยู่", "อีเมล", "บัญชี", "รหัส",
    "पता", "ईमेल", "खाता", "पासवर्ड",
];

const CURRENCY: &[char] = &['$', '€', '£', '¥', '￥', '₩', '₹', '₽', '฿', '₺', '₫', '₱'];
const CJK_NUMERALS: &[char] = &['一', '二', '三', '四', '五', '六', '七', '八', '九', '十', '兩', '两', '〇', '零', '百', '千'];
const CJK_UNITS: &[char] = &['月', '日', '號', '号', '點', '点', '元', '塊', '块', '萬', '万', '円', '원', '週', '周', '年'];

/// The words a turn is made of, without its speaker label.
fn body(turn: &str) -> (Option<bool>, &str) {
    for p in CALLER_PREFIXES {
        if let Some(r) = turn.strip_prefix(p) {
            return (Some(true), r.trim_start());
        }
    }
    for p in AI_PREFIXES {
        if let Some(r) = turn.strip_prefix(p) {
            return (Some(false), r.trim_start());
        }
    }
    (None, turn)
}

fn has_amount_or_date(text: &str) -> bool {
    let digits = text.chars().filter(|c| c.is_numeric() && !CJK_NUMERALS.contains(c)).count();
    digits >= 2
        || text.contains(['@', '＠'])
        || text.contains(CURRENCY)
        || (text.contains(CJK_NUMERALS) && text.contains(CJK_UNITS))
}

fn has_any(lower: &str, words: &[&str]) -> bool {
    words.iter().any(|w| lower.contains(w))
}

/// How much a turn matters for the summary (0 = filler), from its own words.
fn base_score(turn: &str) -> u32 {
    let (_, text) = body(turn);
    let lower = text.to_lowercase();
    let mut s = 0;
    if has_amount_or_date(text) {
        s += 3;
    } else if text.chars().any(char::is_numeric) {
        s += 1;
    }
    if has_any(&lower, PROMISE_WORDS) {
        s += 2;
    }
    if has_any(&lower, PERSONAL_WORDS) {
        s += 2;
    }
    if text.chars().count() >= 60 {
        s += 1;
    }
    s
}

/// The first graphemes of `s`, at most `n` characters (and `…` when more followed): a
/// letter with its marks, an emoji sequence or a Hangul syllable is never cut in two.
fn head_graphemes(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut chars = 0;
    for g in s.graphemes(true) {
        let c = g.chars().count();
        if chars + c > n {
            out.push('…');
            break;
        }
        out.push_str(g);
        chars += c;
    }
    out
}

/// The last graphemes of `s`, at most `n` characters.
fn tail_graphemes(s: &str, n: usize) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut chars = 0;
    for g in s.graphemes(true).rev() {
        let c = g.chars().count();
        if chars + c > n {
            break;
        }
        kept.push(g);
        chars += c;
    }
    kept.reverse();
    kept.concat()
}

fn clipped(turn: &str) -> String {
    // At most TURN_MAX graphemes and TURN_CHARS characters (a grapheme can be
    // many characters: an emoji sequence), cut between graphemes.
    let mut out = String::new();
    let mut chars = 0;
    for (n, g) in turn.graphemes(true).enumerate() {
        let c = g.chars().count();
        if n >= TURN_MAX || chars + c > TURN_CHARS {
            out.push('…');
            return out;
        }
        out.push_str(g);
        chars += c;
    }
    out
}

/// `dialogue` for the summary model: whole when short, else the opening, the
/// ending and the turns in between that carry dates, amounts, numbers,
/// requests, promises and personal data (with the reply that follows each),
/// in order. `mark` is the "middle left out" line.
pub fn clip(dialogue: &str, mark: &str) -> String {
    clip_inner(dialogue, mark).0
}

/// [`clip`], and whether the last guarantee ([`hard_cap`]) had to cut: the
/// budget itself should make it unnecessary, so the tests look at it.
fn clip_inner(dialogue: &str, mark: &str) -> (String, bool) {
    if dialogue.chars().count() <= LIMIT {
        return (dialogue.to_string(), false);
    }
    let turns: Vec<&str> = dialogue.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if turns.len() < 3 {
        // One enormous line: no turns to choose from.
        return (format!("{}\n{mark}\n{}", head_graphemes(dialogue, HEAD).trim_end_matches('…'), tail_graphemes(dialogue, TAIL)), false);
    }
    // What each turn costs in the output, as characters, with its line break.
    let shown: Vec<String> = turns.iter().map(|t| clipped(t)).collect();
    let cost: Vec<usize> = shown.iter().map(|s| s.chars().count() + 1).collect();
    // A "left out" line (and its break) is paid for every turn kept from the middle,
    // as if each stood alone, and once for the gap between the opening and the ending.
    let mark_cost = mark.chars().count() + 1;
    let mut keep = vec![false; turns.len()];
    let mut used = mark_cost;
    // The opening and the ending, at least one turn each.
    let mut head_used = 0;
    for (i, c) in cost.iter().enumerate() {
        if i > 0 && head_used >= HEAD {
            break;
        }
        keep[i] = true;
        head_used += c;
    }
    used += head_used;
    let mut tail_used = 0;
    for (i, c) in cost.iter().enumerate().rev() {
        if keep[i] || tail_used >= TAIL {
            break;
        }
        keep[i] = true;
        tail_used += c;
    }
    used += tail_used;
    // The turns in between: what matters most first, earlier first among equals;
    // the reply to a turn that matters is worth keeping with it.
    let mut score: Vec<u32> = turns.iter().map(|t| base_score(t)).collect();
    for i in 0..turns.len().saturating_sub(1) {
        if base_score(turns[i]) >= 3 {
            score[i + 1] = score[i + 1].max(2);
        }
    }
    let mut order: Vec<usize> = (0..turns.len()).filter(|&i| !keep[i] && score[i] > 0).collect();
    order.sort_by(|a, b| score[*b].cmp(&score[*a]).then(a.cmp(b)));
    for i in order {
        let c = cost[i] + mark_cost;
        if used + c <= LIMIT {
            keep[i] = true;
            used += c;
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut gap = false;
    for (i, s) in shown.iter().enumerate() {
        if keep[i] {
            if gap {
                out.push(mark.to_string());
                gap = false;
            }
            out.push(s.clone());
        } else {
            gap = true;
        }
    }
    let total = out.iter().map(|s| s.chars().count() + 1).sum::<usize>().saturating_sub(1);
    if total <= LIMIT {
        return (out.join("\n"), false);
    }
    (hard_cap(&out, mark), true)
}

/// `line` cut to at most `max` characters between graphemes, with a `…` when cut.
fn shorten(line: &str, max: usize) -> String {
    if line.chars().count() <= max {
        return line.to_string();
    }
    let mut out = String::new();
    let mut chars = 0;
    for g in line.graphemes(true) {
        let c = g.chars().count();
        if chars + c + 1 > max {
            break;
        }
        out.push_str(g);
        chars += c;
    }
    out.push('…');
    out
}

/// The last guarantee of the limit: lines from the start and from the end (a line
/// that does not fit is cut short between graphemes, never dropped), the "left
/// out" line between, never more than [`LIMIT`] characters.
fn hard_cap(lines: &[String], mark: &str) -> String {
    let half = LIMIT.saturating_sub(mark.chars().count() + 1) / 2;
    let mut head: Vec<String> = Vec::new();
    let mut used = 0;
    for l in lines {
        let c = l.chars().count() + 1;
        if used + c > half {
            // what room is left, when there is some, holds the start of this line
            if half.saturating_sub(used) > 2 {
                head.push(shorten(l, half - used - 1));
            }
            break;
        }
        used += c;
        head.push(l.clone());
    }
    let mut tail: Vec<String> = Vec::new();
    used = 0;
    for l in lines.iter().rev().take(lines.len().saturating_sub(head.len())) {
        let c = l.chars().count() + 1;
        if used + c > half {
            if half.saturating_sub(used) > 2 {
                tail.push(shorten(l, half - used - 1));
            }
            break;
        }
        used += c;
        tail.push(l.clone());
    }
    tail.reverse();
    let mut all = head;
    all.push(mark.to_string());
    all.extend(tail);
    all.join("\n")
}

/// Does the dialogue show the AI agreeing to something (a number, a date, an
/// amount, a promise word in one of its turns) or the caller giving personal
/// details (an address, an account, an e-mail)? Then the owner has something to
/// check, whatever else the call was: the stand-in summaries (no summary model)
/// then point at the transcript instead of saying nothing is to be done.
pub fn owner_should_check(dialogue: &str) -> bool {
    dialogue.lines().map(str::trim).any(|l| {
        let (who, text) = body(l);
        let lower = text.to_lowercase();
        match who {
            Some(false) => has_amount_or_date(text) || has_any(&lower, PROMISE_WORDS),
            Some(true) => text.contains(['@', '＠']) || has_any(&lower, PERSONAL_WORDS),
            None => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARK: &str = "…（中間省略）…";

    /// Filler of one language's size: no digit, no key word.
    fn filler(n: usize, who: &str, said: &str) -> String {
        (0..n).map(|_| format!("{who}{said}")).collect::<Vec<_>>().join("\n")
    }

    fn long_with(key: &[&str], said: &str) -> String {
        let mut d = filler(1000, "對方：", said);
        for k in key {
            d.push('\n');
            d.push_str(k);
            d.push('\n');
            d.push_str(&filler(500, "接聽：", said));
        }
        d.push('\n');
        d.push_str("對方：再見");
        d
    }

    #[test]
    fn short_dialogue_is_untouched() {
        let d = "對方：你好\n接聽：喂？";
        assert_eq!(clip(d, MARK), d);
    }

    #[test]
    fn middle_dates_amounts_and_promises_survive_with_the_opening_and_ending() {
        let key = [
            "對方：下個月五號之前要匯三萬兩千元到這個帳戶",
            "接聽：好的，我會簽名，這個日期可以",
            "對方：另外請寄到 amy.test@example.com 這個信箱",
        ];
        let d = long_with(&key, "嗯嗯我聽到了喔");
        assert!(d.chars().count() > 3 * LIMIT);
        let c = clip(&d, MARK);
        for k in key {
            assert!(c.contains(k), "{k} lost: {c}");
        }
        assert!(c.starts_with("對方：嗯嗯我聽到了喔") && c.ends_with("對方：再見"));
        assert!(c.contains(MARK));
        assert!(c.chars().count() <= LIMIT, "{}", c.chars().count());
        // original order
        let pos: Vec<usize> = key.iter().map(|k| c.find(k).unwrap()).collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn the_reply_to_a_dated_turn_is_kept_too() {
        let key = ["對方：一月五號前要入帳 30000 元\n接聽：好喔"];
        let d = long_with(&key, "對方在講別的事情啦");
        let c = clip(&d, MARK);
        assert!(c.contains("一月五號前要入帳 30000 元\n接聽：好喔"), "{c}");
    }

    #[test]
    fn one_huge_line_is_cut_head_and_tail() {
        let d = "對方：".to_string() + &"保".repeat(9_000);
        let c = clip(&d, MARK);
        assert!(c.contains("中間省略") && c.chars().count() < 3_100);
    }

    #[test]
    fn a_grapheme_is_never_cut_in_two() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let d = format!("對方：{}", family.repeat(3_000));
        let c = clip(&d, MARK);
        let lines: Vec<&str> = c.lines().collect();
        assert_eq!(lines.len(), 3, "{}", lines.len());
        assert!(lines[0].strip_prefix("對方：").unwrap().graphemes(true).all(|g| g == family));
        assert!(lines[2].graphemes(true).all(|g| g == family));
        // Thai with marks and a long single turn among many.
        let thai = "สวัสดีครับ";
        let mut v: Vec<String> = (0..200).map(|_| format!("對方：{thai}")).collect();
        v.push(format!("接聽：{}", thai.repeat(400)));
        v.extend((0..400).map(|_| format!("對方：{thai}")));
        let c = clip(&v.join("\n"), MARK);
        let long = c.lines().find(|l| l.starts_with("接聽：")).expect("the long turn is kept");
        assert!(long.graphemes(true).count() <= "接聽：".graphemes(true).count() + TURN_MAX + 1);
        assert!(long.ends_with('…'), "cut turns say so");
        // the cut falls between whole words' graphemes: nothing starts with a bare mark
        assert!(c.lines().all(|l| !l.starts_with('\u{0e31}') && !l.starts_with('\u{0e34}')));
    }

    #[test]
    fn key_turns_survive_in_many_scripts() {
        let cases: &[(&str, &str, &str)] = &[
            ("zh-TW", "對方：嗯嗯", "接聽：好的，我會簽名，月底前匯款"),
            ("português", "Caller: sim sim", "AI: Prometo assinar e pagar no dia 5"),
            ("日本語", "対方：うん", "接聽：了解しました。1月5日までに振込します"),
            ("한국어", "對方：네네", "接聽：서명하겠습니다. 3월 5일에 송금할게요"),
            ("español", "Caller: sí sí", "AI: Prometo firmar y pagar el 5 de enero"),
            ("français", "Caller: oui oui", "AI: Je vais virer 300 euros avant le 5"),
            ("Deutsch", "Caller: ja ja", "AI: Ich werde am 5. Januar überweisen"),
            ("русский", "Caller: да да", "AI: Обещаю подписать до 5 января"),
            ("العربية", "Caller: نعم نعم", "AI: أعدك بالتحويل قبل 5 يناير"),
            ("ไทย", "Caller: ครับครับ", "AI: ตกลงครับ จะโอน 3000 บาท"),
            ("हिन्दी", "Caller: हाँ हाँ", "AI: मैं 5 जनवरी तक भुगतान करूँगा"),
            ("English", "Caller: yeah yeah", "AI: I will sign it by the fifth"),
            ("简体", "对方：嗯嗯", "接听：好的，我会签名，月底前汇款"),
            ("emoji", "Caller: 😀😀", "Caller: call me on 0912 345 678 😀"),
        ];
        for (name, filler_line, key) in cases {
            // Well over the limit (30,000+ characters), so the cut really happens.
            let n = 30_000 / (filler_line.chars().count() + 1) + 1;
            let mut v: Vec<String> = (0..n).map(|_| filler_line.to_string()).collect();
            v.insert(n / 2, key.to_string());
            let d = v.join("\n");
            assert!(d.chars().count() >= 30_000, "{name}");
            let c = clip(&d, MARK);
            assert!(c.contains(key), "{name}: key turn lost");
            assert!(c.contains(MARK), "{name}: nothing was cut");
            assert!(c.chars().count() <= LIMIT, "{name}: {}", c.chars().count());
        }
    }

    /// The worst case for the limit: a turn worth keeping every third turn, in
    /// scripts with long characters (emoji sequences, Thai and Arabic marks).
    /// Whatever is kept, the whole stays within the limit, cut at whole lines.
    #[test]
    fn a_key_turn_every_third_turn_still_stays_within_the_limit() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        type Maker = Box<dyn Fn(usize) -> String>;
        let makers: Vec<(&str, Maker)> = vec![
            ("zh", Box::new(|n| format!("對方：第{n}期要付{}元", n * 100 + 1000))),
            ("emoji", Box::new(move |n| format!("Caller: {family}{family} pay {} now {family}", n * 100 + 1000))),
            ("th", Box::new(|n| format!("Caller: กรุณาชำระ {} บาท ภายในวันที่ {}", n * 100 + 1000, n % 28 + 1))),
            ("ar", Box::new(|n| format!("Caller: يجب دفع {} ريال قبل {} يناير", n * 100 + 1000, n % 28 + 1))),
        ];
        for (name, make) in &makers {
            for turns in [300usize, 3_000, 12_000] {
                let mut v: Vec<String> = Vec::new();
                for n in 0..turns {
                    v.push(if n % 3 == 1 { make(n) } else { "Caller: 嗯嗯".to_string() });
                }
                let d = v.join("\n");
                let c = clip(&d, MARK);
                let len = c.chars().count();
                assert!(len <= LIMIT, "{name} {turns}: {len}");
                if d.chars().count() > LIMIT {
                    assert!(c.contains(MARK), "{name} {turns}: cut without the mark");
                    assert!(c.starts_with(&v[0]) && c.ends_with(v.last().unwrap().as_str()), "{name} {turns}");
                    // something from the middle (not from the opening or the ending) is kept
                    let middle_kept = c.lines().filter(|l| *l != MARK && base_score(l) >= 3).count();
                    assert!(middle_kept > 20, "{name} {turns}: {middle_kept}");
                }
            }
        }
    }

    #[test]
    fn a_turn_with_nothing_in_it_is_dropped_from_the_middle() {
        let d = long_with(&["對方：再問一次，你確定嗎"], "對方啦啦啦啦啦啦");
        let c = clip(&d, MARK);
        assert!(c.lines().count() < 400 && d.lines().count() > 1_400, "filler cut: {}", c.lines().count());
    }

    /// The budget alone keeps the output within the limit (the mark and the line
    /// breaks are paid for): the last guarantee never has to cut, and the output
    /// uses the room (90% and more of it). A budget that forgot the "left out"
    /// lines would overflow and be caught here.
    #[test]
    fn the_budget_keeps_within_the_limit_without_the_last_guarantee() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        type Maker = Box<dyn Fn(usize) -> String>;
        let makers: Vec<Maker> = vec![
            Box::new(|n| format!("對方：第{n}期要付{}元", n * 100 + 1000)),
            Box::new(move |n| format!("Caller: {family} pay {} now {family}", n * 100 + 1000)),
            Box::new(|n| format!("Caller: กรุณาชำระ {} บาท", n * 100 + 1000)),
            Box::new(|n| format!("Caller: يجب دفع {} ريال", n * 100 + 1000)),
        ];
        for make in &makers {
            for turns in [3_000usize, 12_000] {
                let v: Vec<String> = (0..turns).map(|n| if n % 3 == 1 { make(n) } else { "Caller: 嗯嗯".to_string() }).collect();
                let (c, capped) = clip_inner(&v.join("\n"), MARK);
                let len = c.chars().count();
                assert!(!capped, "{turns}: the budget let the last guarantee cut");
                assert!(len <= LIMIT && len * 10 >= LIMIT * 9, "{turns}: {len} of {LIMIT}");
            }
        }
    }

    /// Very long turns (emoji sequences, many characters per grapheme): the
    /// opening, the ending and some of the middle's key turns stay; the output stays
    /// within the limit without the last guarantee.
    #[test]
    fn very_long_turns_keep_the_opening_the_ending_and_part_of_the_middle() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let v: Vec<String> = (0..12).map(|n| format!("Caller: 5000 #{n} {}", family.repeat(2_000))).collect();
        let (c, capped) = clip_inner(&v.join("\n"), MARK);
        assert!(!capped);
        assert!(c.chars().count() <= LIMIT, "{}", c.chars().count());
        assert!(c.starts_with("Caller: 5000 #0 ") && c.lines().last().unwrap().starts_with("Caller: 5000 #11 "), "{}", c.chars().count());
        assert!(c.contains("#2 ") && c.contains("#3 "), "part of the middle is kept");
        assert!(c.contains(MARK));
        // every line is whole graphemes of the family, or its beginning label
        for l in c.lines().filter(|l| *l != MARK) {
            let rest = l.split_once(" ").map(|(_, r)| r).unwrap_or("");
            let body = rest.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '#' || ch == ' ');
            assert!(body.trim_end_matches('…').graphemes(true).all(|g| g == family), "cut inside a grapheme");
        }
    }

    /// The last guarantee itself: a line that does not fit is cut short between
    /// graphemes (not dropped), so the opening and the ending stay.
    #[test]
    fn the_last_guarantee_cuts_a_long_line_short_instead_of_dropping_it() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let lines: Vec<String> = (0..12).map(|n| format!("Caller: #{n} {}", family.repeat(600))).collect();
        let c = hard_cap(&lines, MARK);
        assert!(c.chars().count() <= LIMIT, "{}", c.chars().count());
        assert!(c.starts_with("Caller: #0 ") && c.contains(MARK));
        assert!(c.lines().last().unwrap().chars().count() > 100, "the ending is kept, cut short");
        for l in c.lines().filter(|l| *l != MARK) {
            let body = l.trim_end_matches('…').trim_start_matches(|ch: char| ch.is_ascii_alphabetic() || ch.is_ascii_digit() || ":# ".contains(ch));
            assert!(body.graphemes(true).all(|g| g == family), "cut inside a grapheme");
        }
    }

    #[test]
    fn owner_check_sees_agreements_and_personal_data_only() {
        assert!(owner_should_check("接聽：好的我會簽名"));
        assert!(owner_should_check("接聽：1月5日前入帳"));
        assert!(owner_should_check("對方：請把 amy@example.com 給我"));
        assert!(owner_should_check("Caller: what is your home address?"));
        assert!(owner_should_check("AI: I will transfer it"));
        assert!(!owner_should_check("對方：我有保險想推薦給你\n接聽：喔？\n對方：你有聽到嗎"));
        assert!(!owner_should_check("對方：我的電話是 0912 345 678\n接聽：哦"));
    }
}
