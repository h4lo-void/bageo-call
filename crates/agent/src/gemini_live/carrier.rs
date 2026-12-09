// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Carrier recorded-warning detection, and the gate that holds the opening until it ends.

use std::time::Duration;

use super::{is_intl_caller, IntlGate, IntlGateStep, LOCAL_EOU_SILENCE_MS, LOCAL_MIN_VOICE_MS};
#[cfg(test)]
use super::turn_tells_language;
use crate::core_pack::words::gemini_live::{
    CALLER_OPENERS, HK_NEW_SIM_MARKS, KR_PROMPTS, PROMPT_ABROAD, PROMPT_BEWARE, PROMPT_WORDS, TW_HIDDEN_MARKS, TW_HIDDEN_WORDS, TW_WORDS,
};

/// Calls from abroad: the Taiwan carrier plays a recorded warning
/// (「這是國際電話，請注意小心詐騙」) to us ~0.3–1.9 s after pickup (~6 s long).
/// The held opening waits this long for
/// it: line voice → the opening is dropped and the model's 「喂？」 after the
/// prompt is the only one; quiet → the opening plays. (A greeting, then the
/// prompt, then 「喂？」 again sounds odd.)
pub(super) const INTL_OPENING_HOLD: Duration = Duration::from_millis(2_500);
/// How long the line voice that ends an international hold counts as the carrier's
/// prompt (~6 s long), whatever its transcript says: a foreign caller's speech
/// hints (en first, or none) can turn the Chinese prompt into other words, and the
/// prompt must never count as the caller (no hang-up on it).
pub(super) const CARRIER_PROMPT_SPAN: Duration = Duration::from_millis(7_500);
/// Hong Kong's "+852" alert is said three times, in Cantonese, Putonghua and
/// English (about 10 s), with a pause between the languages: the line counts as
/// the carrier's this long, and its end needs a longer quiet
/// ([`carrier_prompt_timing`]).
const HK_CARRIER_PROMPT_SPAN: Duration = Duration::from_millis(13_000);
pub(super) const HK_CARRIER_PROMPT_QUIET: Duration = Duration::from_millis(1_500);

/// How long the carrier's warning on a SIM of country `sim` may last, and the
/// quiet that ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CarrierTiming {
    pub(super) span: Duration,
    pub(super) quiet: Duration,
}

pub(super) fn carrier_prompt_timing(sim: Option<&str>) -> CarrierTiming {
    match sim.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("hk") => CarrierTiming { span: HK_CARRIER_PROMPT_SPAN, quiet: HK_CARRIER_PROMPT_QUIET },
        _ => CarrierTiming { span: CARRIER_PROMPT_SPAN, quiet: CARRIER_PROMPT_QUIET },
    }
}

/// The caller has only played the carrier's prompt so far: its words are in the
/// transcript, or all line voice so far came within the prompt's span.
pub(super) fn only_carrier_prompt_so_far(
    caller_text_all: &str,
    prompt_until: Option<tokio::time::Instant>,
    last_caller_voice_at: Option<tokio::time::Instant>,
) -> bool {
    looks_like_carrier_intl_prompt(caller_text_all)
        || prompt_until.is_some_and(|until| last_caller_voice_at.map_or(true, |t| t <= until))
}

/// What a piece of the caller's transcript was ([`CarrierPromptFilter::hear`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CarrierHeard {
    /// The caller's words.
    Caller,
    /// Only the carrier's warning so far: the caller's windows are emptied and
    /// the piece goes no further.
    Warning,
    /// The warning, then the caller's first words (「你好」, "Hi", 「여보세요」) in the
    /// same piece: the windows are emptied and keep only these words.
    WarningThenCaller(String),
}

/// Where the warning stands on this call.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CarrierStage {
    /// Nothing swallowed yet: the transcript so far is looked at as a whole.
    #[default]
    Before,
    /// Swallowed: each new piece is looked at on its own, the rest of the warning
    /// or the caller's first words.
    After,
    /// The caller has spoken after the warning: nothing more is swallowed.
    Done,
}

/// A carrier's recorded warning in the caller's transcript of a persona call
/// that came in (`active`): its words are no caller's words, and a turn that
/// held nothing else is no caller's turn. The caller's first words after it —
/// however short — are theirs.
#[derive(Debug, Default)]
pub(super) struct CarrierPromptFilter {
    stage: CarrierStage,
    /// Warning words were swallowed since the last turn ended.
    swallowed: bool,
    /// The transcript swallowed as the warning so far: a word the transcript
    /// split across two pieces is only whole again with the piece before it.
    heard: String,
}

impl CarrierPromptFilter {
    /// A piece of caller transcript (`piece`) came in and `caller_text_all` now
    /// holds it.
    pub(super) fn hear(&mut self, active: bool, caller_text_all: &str, piece: &str) -> CarrierHeard {
        if !active {
            return CarrierHeard::Caller;
        }
        match self.stage {
            CarrierStage::Done => CarrierHeard::Caller,
            CarrierStage::Before => {
                if let Some(i) = caller_opener_at_end(caller_text_all) {
                    if looks_like_carrier_intl_prompt(&caller_text_all[..i]) {
                        self.swallowed = true;
                        self.stage = CarrierStage::Done;
                        return CarrierHeard::WarningThenCaller(caller_text_all[i..].to_string());
                    }
                }
                if looks_like_carrier_intl_prompt(caller_text_all) {
                    self.swallowed = true;
                    self.stage = CarrierStage::After;
                    self.heard = caller_text_all.to_string();
                    return CarrierHeard::Warning;
                }
                CarrierHeard::Caller
            }
            CarrierStage::After => {
                // More of the warning adds nothing that is not its own words, read
                // together with what was swallowed: 「…請注意、小」 then 「心詐騙。」.
                let before = prompt_leftover(&self.heard);
                let joined = format!("{}{piece}", self.heard);
                if prompt_leftover(&joined) <= before {
                    self.heard = joined;
                    self.swallowed = true;
                    return CarrierHeard::Warning;
                }
                self.stage = CarrierStage::Done;
                if let Some(i) = caller_opener_at_end(piece) {
                    let head = format!("{}{}", self.heard, &piece[..i]);
                    if !prompt_norm(&piece[..i]).is_empty() && prompt_leftover(&head) <= before {
                        self.swallowed = true;
                        return CarrierHeard::WarningThenCaller(piece[i..].to_string());
                    }
                }
                CarrierHeard::Caller
            }
        }
    }

    /// The caller's turn ended with `caller_turn` left of it: `true` = it held
    /// only the warning (swallowed, or all that is left), so it must not count as
    /// what the caller said. A turn with no words at all and no warning — noise,
    /// or a transcript slower than the model — is the caller's turn as ever.
    pub(super) fn turn_is_carrier_only(&mut self, active: bool, caller_turn: &str) -> bool {
        let swallowed = std::mem::take(&mut self.swallowed);
        active
            && if caller_turn.trim().is_empty() {
                swallowed
            } else {
                looks_like_carrier_intl_prompt(caller_turn)
            }
    }
}

/// The carrier's international-call warning as it was first recognized: Taiwan's
/// 「這通是國際電話，請注意、小心詐騙」 (then 「…要小心喔，毋通乎人騙去」 in Taiwanese),
/// played on pickup of every call from abroad. Kept as it is; Hong Kong's is added
/// in [paired_carrier_prompt]. Mobile lines since October 2023 (carrier news):
/// https://www.feg.com.tw/tw/news/news_detail.aspx?id=10958
/// The exact wording, as Chunghwa Telecom publishes it for fixed lines:
/// https://www.cht.com.tw/home/consumer/broadband/service/valueadded/878
fn tw_carrier_prompt(caller_text: &str) -> bool {
    let t: String = crate::zh_tw::norm(caller_text)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let marked = ["國際電話", "國際來電", "小心詐騙", "注意詐騙", "謹防詐騙", "慎防詐騙", "防範詐騙"]
        .iter()
        .any(|m| t.contains(m));
    if !marked || t.chars().count() > 40 {
        return false;
    }
    // Drop the prompt's own words (ASR adds stray characters); a real sentence
    // from the caller leaves more than a few Han characters behind. A few letters
    // of non-Han auto-detect garble right after the prompt (경품기 / हेलो) do not
    // count; a Japanese caller's 「もしもし、国際電話ですが…」 leaves more.
    let mut rest = t;
    for w in *TW_WORDS {
        rest = rest.replace(w, "");
    }
    rest.chars().filter(is_han).count() <= 5
        && rest.chars().filter(|c| c.is_alphabetic() && !is_han(c)).count() <= PROMPT_REST_LETTERS
}

/// [tw_carrier_prompt]'s own words, dropped before counting what is left.
#[cfg(test)]
pub(super) const OLD_TW_WORDS: &[&str] = &[
    "這是", "此為", "這裡是", "國際電話", "國際來電", "國外來電", "請您", "請", "注意", "小心",
    "詐騙", "接通", "掛斷", "防範", "謹防", "慎防", "提防", "以免", "受騙", "喂",
];

/// "This call comes from abroad" in the warnings with a fraud half, as the words
/// read once normalized (Traditional characters, lower case, no spaces or
/// punctuation): Taiwan's (「這通是國際電話」) and Hong Kong's on a 「+852」 call
/// from outside Hong Kong (「來電源自香港境外」 / "Call is from outside Hong Kong").
/// The mainland's and Thailand's carriers show a notice on screen only; no
/// recording of theirs is played on the line, so none of their words are here.
#[cfg(test)]
pub(super) const OLD_PROMPT_ABROAD: &[&str] = &["國際電話", "國際來電", "香港境外", "callisfromoutsidehongkong"];

/// "Beware of fraud" in the same warnings: a caller who only mentions calling from
/// abroad, or only warns of fraud, has said one of the two, the carrier says both.
#[cfg(test)]
pub(super) const OLD_PROMPT_BEWARE: &[&str] = &["詐騙", "騙去", "bewareofdeception"];

/// The warnings' own words, longest first, dropped before counting what is left.
/// Taiwan's Taiwanese line 「要小心喔，毋通乎人騙去」 comes out of speech-to-text
/// as Mandarin characters that sound alike (「要小心哦。无通呼人骗去」).
#[cfg(test)]
pub(super) const OLD_PROMPT_WORDS: &[&str] = &[
    "callisfromoutsidehongkong", "bewareofdeception", "hello",
    "這通是", "來電源自", "香港境外", "要小心喔", "要小心哦", "毋通", "無通", "不通", "乎人", "呼人", "互人", "給人", "騙去",
    "這是", "此為", "這裡是", "國際電話", "國際來電", "國外來電", "請您", "請", "注意", "小心",
    "詐騙", "接通", "掛斷", "防範", "謹防", "慎防", "提防", "以免", "受騙", "喂",
];

/// Letters outside Han script a few garbled sounds after the warning may leave;
/// a sentence of the caller's own leaves more.
const PROMPT_REST_LETTERS: usize = 4;

/// Everything the caller "said" so far is a carrier's recorded warning
/// (「這通是國際電話，請注意、小心詐騙」 and the others below) — the real caller has
/// not spoken.
pub(crate) fn looks_like_carrier_intl_prompt(caller_text: &str) -> bool {
    tw_carrier_prompt(caller_text)
        || tw_hidden_number_prompt(caller_text)
        || paired_carrier_prompt(caller_text)
        || kr_carrier_prompt(caller_text)
        || hk_new_sim_prompt(caller_text)
}

fn is_han(c: &char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(c)
}

/// `caller_text` normalized: Traditional characters, lower case, letters and digits only.
fn prompt_norm(caller_text: &str) -> String {
    crate::zh_tw::norm(caller_text)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// What is left of `t` once `words` are dropped is no sentence of the caller's:
/// at most `han` Han characters and [PROMPT_REST_LETTERS] other letters.
fn prompt_rest_is_noise(mut t: String, words: &[&str], han: usize) -> bool {
    for w in words {
        t = t.replace(w, "");
    }
    t.chars().filter(is_han).count() <= han
        && t.chars().filter(|c| c.is_alphabetic() && !is_han(c)).count() <= PROMPT_REST_LETTERS
}

/// A warning with both halves ([PROMPT_ABROAD] and [PROMPT_BEWARE]): once its
/// words are dropped, next to nothing is left.
/// https://www.ofca.gov.hk/en/consumer_focus/guide/hot_topics/fraudulent_calls/index.html
fn paired_carrier_prompt(caller_text: &str) -> bool {
    let t = prompt_norm(caller_text);
    let both = PROMPT_ABROAD.iter().any(|m| t.contains(m)) && PROMPT_BEWARE.iter().any(|m| t.contains(m));
    if !both || t.chars().filter(is_han).count() > 40 || t.chars().count() > 160 {
        return false;
    }
    prompt_rest_is_noise(t, *PROMPT_WORDS, 5)
}

/// Taiwan's warning on a hidden number, with no fraud half: 「這通是隱藏號碼電話，
/// 請注意。」 then 「這通是嘸號碼電話，要小心喔。」 in Taiwanese (mobile and fixed
/// lines, from 2026-07-01).
/// https://www.ncc.gov.tw/chncc/app/data/view?module=news&id=50&serno=97343cff-79e1-4bee-8851-4b58928b30e2
fn tw_hidden_number_prompt(caller_text: &str) -> bool {
    let t = prompt_norm(caller_text);
    if !TW_HIDDEN_MARKS.iter().any(|m| t.contains(m)) || t.chars().count() > 40 {
        return false;
    }
    let words: Vec<&str> = TW_HIDDEN_MARKS.iter().chain(*TW_HIDDEN_WORDS).copied().chain(["喂"]).collect();
    prompt_rest_is_noise(t, &words, 3)
}

#[cfg(test)]
pub(super) const OLD_TW_HIDDEN_MARKS: &[&str] = &["隱藏號碼電話", "嘸號碼電話", "無號碼電話", "沒號碼電話"];
#[cfg(test)]
pub(super) const OLD_TW_HIDDEN_WORDS: &[&str] = &["這通是", "這是", "要小心喔", "要小心哦", "要小心", "請注意", "注意", "小心"];

/// Korea's three carriers (and the budget ones) on pickup of every call from
/// abroad, since July 2023: 「국제전화입니다」 or 「해외에서 걸려온 전화입니다」, one sentence
/// with no fraud half. Nothing else may be left but 「여보세요」.
/// https://www.msit.go.kr/bbs/view.do?sCode=user&mId=307&mPid=208&bbsSeqNo=94&nttSeqNo=3183234
fn kr_carrier_prompt(caller_text: &str) -> bool {
    let t = prompt_norm(caller_text);
    if !KR_PROMPTS.iter().any(|m| t.contains(m)) {
        return false;
    }
    let mut rest = t;
    for w in KR_PROMPTS.iter().chain(&["여보세요"]) {
        rest = rest.replace(w, "");
    }
    rest.is_empty()
}

#[cfg(test)]
pub(super) const OLD_KR_PROMPTS: &[&str] = &["해외에서걸려온전화입니다", "국제전화입니다"];

/// Hong Kong's carriers, before putting through a call from a newly activated
/// local pre-paid SIM (from 2024-12-31), in Cantonese and Putonghua:
/// 「來電由新儲值卡打出」 ("Call made from a new pre-paid SIM card"; OFCA's
/// English page words it "This call is made from a new pre-paid SIM card").
/// https://www.ofca.gov.hk/tc/consumer_focus/guide/hot_topics/fraudulent_calls/index.html
/// https://www.ofca.gov.hk/en/consumer_focus/guide/hot_topics/fraudulent_calls/
fn hk_new_sim_prompt(caller_text: &str) -> bool {
    let t = prompt_norm(caller_text);
    if !HK_NEW_SIM_MARKS.iter().any(|m| t.contains(m)) || t.chars().count() > 160 || t.chars().filter(is_han).count() > 40 {
        return false;
    }
    let words: Vec<&str> = HK_NEW_SIM_MARKS.iter().copied().chain(["喂", "hello"]).collect();
    prompt_rest_is_noise(t, &words, 2)
}

#[cfg(test)]
pub(super) const OLD_HK_NEW_SIM_MARKS: &[&str] =
    &["來電由新儲值卡打出", "來電由新儲值咭打出", "thiscallismadefromanewprepaidsimcard", "callmadefromanewprepaidsimcard"];

/// How many letters of `text` are not the warnings' own words, not counting the
/// start of one of them at its very end (a word the transcript has not finished).
/// A piece after a swallowed warning that adds none is more of it. Hello words
/// (「喂」, "hello", 「여보세요」) are not among the warnings' words — said after the
/// warning, they are the caller's.
fn prompt_leftover(text: &str) -> usize {
    let mut rest = prompt_norm(text);
    for w in carrier_words() {
        rest = rest.replace(w, "");
    }
    let chars: Vec<char> = rest.chars().collect();
    (0..chars.len())
        .find(|&i| {
            let end: String = chars[i..].iter().collect();
            carrier_words().iter().any(|w| w.starts_with(&end))
        })
        .unwrap_or(chars.len())
}

/// The warnings' own words without the hello words, longest first.
fn carrier_words() -> &'static [&'static str] {
    static WORDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        let mut w: Vec<&'static str> = PROMPT_WORDS
            .iter()
            .chain(*TW_WORDS)
            .chain(*TW_HIDDEN_MARKS)
            .chain(*TW_HIDDEN_WORDS)
            .chain(*KR_PROMPTS)
            .chain(*HK_NEW_SIM_MARKS)
            .copied()
            .filter(|w| !matches!(*w, "喂" | "hello"))
            .collect();
        w.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
        w.dedup();
        w
    })
}

/// Short first words of a caller, in the languages the AI answers in, normalized
/// as [prompt_norm] reads them (Simplified forms too: the transcript may be in either).
#[cfg(test)]
pub(super) const OLD_CALLER_OPENERS: &[&str] = &[
    "喂你好", "喂您好", "你好", "您好", "哈囉", "唔該", "唔该", "多謝", "多谢", "係", "嗯", "好的", "對", "对", "hello",
    "hi", "hey", "hola", "diga",
    "bueno", "allô", "allo", "oui", "hallo", "ja", "olá", "alô", "sim", "pronto", "yes", "okay", "ok", "もしもし",
    "はい", "여보세요", "네", "예",
];

/// Where `text` ends with a caller's short first words ([CALLER_OPENERS]), with
/// something before them: the byte index they start at.
fn caller_opener_at_end(text: &str) -> Option<usize> {
    let mut norm = String::new();
    let mut starts = Vec::new();
    for (i, c) in text.char_indices().filter(|(_, c)| c.is_alphanumeric()) {
        for l in c.to_lowercase() {
            norm.push(l);
            starts.push(i);
        }
    }
    let n = starts.len();
    let mut openers: Vec<&str> = CALLER_OPENERS.to_vec();
    openers.sort_by_key(|o| std::cmp::Reverse(o.chars().count()));
    openers
        .into_iter()
        .find(|o| norm.ends_with(o) && o.chars().count() < n)
        .map(|o| starts[n - o.chars().count()])
}

#[cfg(test)]
mod carrier_prompt_tests {
    use super::looks_like_carrier_intl_prompt as prompt;

    /// Each region's recorded warning, worded as its regulator publishes it, is
    /// the carrier, not the caller; people saying "international", "abroad",
    /// "hidden number" or "beware of fraud" in a sentence of their own are
    /// callers. The mainland's and Thailand's carriers only show a notice on the
    /// screen, India has none on record: nothing in those languages is read as one.
    #[test]
    fn carrier_warnings_by_region_and_callers_who_mention_abroad() {
        let regions: &[(&str, &[&str], &[&str])] = &[
            (
                "tw",
                &[
                    "這通是國際電話，請注意，小心詐騙，毋通乎人騙去。",
                    "這通是國際電話，請注意小心詐騙。喂？",
                    "這通是國際電話，請注意、小心詐騙。這通是國際電話，要小心喔，毋通乎人騙去。",
                    // As speech-to-text wrote a simulated one down.
                    "这通是国际电话,请注意小心诈骗。这通是国际电话,要小心哦。无通呼人骗去。",
                    "這通是隱藏號碼電話，請注意。",
                    "這通是隱藏號碼電話，請注意。這通是嘸號碼電話，要小心喔。",
                    "这通是隐藏号码电话，请注意。这通是无号码电话，要小心哦。",
                    "這通是隱藏號碼電話，請注意。喂？",
                ],
                &[
                    "我人在國外，這通是國際電話，等一下再跟你說",
                    "你毋通乎人騙去啦，阿嬤",
                    "請注意，你的國際包裹明天會送到",
                    "不好意思，這通是國際電話",
                    "我是隱藏號碼電話，不好意思等一下",
                    "請注意，隱藏號碼來電是因為我在公司打的",
                    "隱藏號碼來電，我是銀行的，請小心詐騙集團",
                    "這通是隱藏號碼電話，請注意，我是你們社區管委會",
                    "我這支是無號碼電話，你要小心喔",
                ],
            ),
            (
                "hk-mo",
                &[
                    "來電源自香港境外，慎防詐騙。Call is from outside Hong Kong. Beware of deception.",
                    "Call is from outside Hong Kong, beware of deception.",
                    "來電源自香港境外，慎防詐騙",
                    "来电源自香港境外，慎防诈骗。来电源自香港境外，慎防诈骗。Call is from outside Hong Kong. Beware of deception.",
                    "來電由新儲值卡打出。",
                    "来电由新储值卡打出。",
                    "來電由新儲值卡打出。來電由新儲值卡打出。",
                    "來電由新儲值咭打出",
                    "Call made from a new pre-paid SIM card.",
                    "喂？來電由新儲值卡打出。",
                ],
                &[
                    "我用新儲值卡打比你，想問下份文件",
                    "I'm calling from a new prepaid SIM card about your parcel",
                    "來電由新儲值卡打出，我係銀行職員想同你核對資料",
                    "Call made from a new pre-paid SIM card, I'm from the bank about your account",
                    "I'm calling from outside Hong Kong about your parcel",
                    "我喺香港境外打嚟，想問你份文件",
                    "This call is from outside Hong Kong, it's the bank about your card",
                    "This call is from outside Hong Kong.",
                    "Beware of deception",
                    "來電源自香港境外",
                ],
            ),
            (
                "cn",
                &[],
                &[
                    "境外来电，请提高警惕。",
                    "国际及港澳台来电，谨防电信网络诈骗。",
                    "该来电为境外及港澳台号码，请注意防范电信诈骗。",
                    "您接听的号码是境外来电，请注意防范，谨防诈骗！",
                    "您好，该来电为境外号码，我是快递公司的，您有个包裹",
                    "请注意防范电信诈骗，我是银行的客服",
                    "我是反电信网络诈骗中心的，请提高警惕",
                    "境外来电？对，我在美国给你打的，有件事跟你说",
                    "你好，这里是国际快递，你的包裹到了",
                    "这里是银行，谨防电信网络诈骗",
                    "境外来电",
                ],
            ),
            (
                "kr",
                &[
                    "국제전화입니다.",
                    "해외에서 걸려온 전화입니다.",
                    "해외에서 걸려 온 전화입니다.",
                    "국제 전화입니다. 여보세요?",
                    "해외에서 걸려온 전화입니다. 여보세요?",
                ],
                &[
                    "해외에서 걸려온 전화라서 놀라셨죠? 택배 주소 확인차 연락드렸어요",
                    "국제전화로 연락드렸습니다",
                    "국제전화입니다, 고객님 카드 결제 건으로 연락드렸습니다",
                    "국제전화입니다. 고객님 안녕하세요",
                    "네 안녕하세요 국제전화입니다",
                    "보이스피싱에 주의하세요",
                ],
            ),
            (
                "th",
                &[],
                &[
                    "หมายเลขนี้โทรจากต่างประเทศ ระวังมิจฉาชีพ",
                    "สายเรียกเข้าจากต่างประเทศ ผมเป็นพนักงานธนาคารครับ",
                    "ฉันโทรจากต่างประเทศนะ จะถามเรื่องพัสดุ",
                    "ระวังมิจฉาชีพนะคะ",
                    "พัสดุจากต่างประเทศมาถึงแล้วค่ะ",
                    "ผมโทรจากต่างประเทศครับ",
                ],
            ),
            (
                "in",
                &[],
                &[
                    "This is an international call.",
                    "International call, sir",
                    "Hi, I'm calling from overseas about your order",
                    "This is an international call from your bank about your card",
                ],
            ),
        ];
        for (region, warnings, callers) in regions {
            for t in *warnings {
                assert!(prompt(t), "{region}: the carrier's warning: {t}");
            }
            for t in *callers {
                assert!(!prompt(t), "{region}: the caller speaking: {t}");
            }
        }
    }

    /// The function as it was before the regional warnings, word for word.
    fn before(caller_text: &str) -> bool {
        let t: String = crate::zh_tw::norm(caller_text).chars().filter(|c| c.is_alphanumeric()).collect();
        let marked = ["國際電話", "國際來電", "小心詐騙", "注意詐騙", "謹防詐騙", "慎防詐騙", "防範詐騙"].iter().any(|m| t.contains(m));
        if !marked || t.chars().count() > 40 {
            return false;
        }
        let mut rest = t;
        for w in [
            "這是", "此為", "這裡是", "國際電話", "國際來電", "國外來電", "請您", "請", "注意", "小心",
            "詐騙", "接通", "掛斷", "防範", "謹防", "慎防", "提防", "以免", "受騙", "喂",
        ] {
            rest = rest.replace(w, "");
        }
        rest.chars().filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c)).count() <= 5
    }

    /// Whatever was read as the warning before still is, and Chinese sentences
    /// that were not are not now, the regional warnings aside.
    #[test]
    fn chinese_sentences_read_as_before() {
        for t in [
            "小心詐騙, 接通國際電話愛注意。",
            "這是國際電話，請注意小心詐騙。",
            "这是国际电话，请注意小心诈骗",
            "這是國際電話，請注意小心詐騙。喂？",
            "是國際電話, 請注意小心詐騙, 接通請掛斷點為。경품기",
            "此為國際來電，請小心詐騙",
            "國際電話，請注意",
            "我是小李，这是国际电话",
            "請提防詐騙，謹防詐騙",
        ] {
            assert!(before(t), "{t}");
            assert!(prompt(t), "{t}");
        }
        for t in [
            "這是國際電話，請注意小心詐騙。喂？不好意思我打錯了",
            "您好，我是大吉銀行信貸專員",
            "",
            "不好意思，這通是國際電話",
            "我人在國外，這通是國際電話，等一下再跟你說",
            "这里是银行，谨防电信网络诈骗",
            "您好，我是银行的，谨防电信网络诈骗，请核对一下信息",
            "最近國際電話詐騙很多，你要小心，我是你表哥啦",
        ] {
            assert!(!before(t), "{t}");
            assert!(!prompt(t), "{t}");
        }
    }
}

#[cfg(test)]
mod carrier_filter_tests {
    use super::{caller_opener_at_end, CarrierHeard, CarrierPromptFilter};

    /// One persona call's caller transcript as `run_session` keeps it: everything
    /// so far, and the current turn's words.
    #[derive(Default)]
    struct Call {
        filter: CarrierPromptFilter,
        all: String,
        turn: String,
    }

    impl Call {
        /// A piece of transcript comes in: `true` = swallowed as the warning
        /// (the caller's first words after it, in the same piece, are kept).
        fn hear(&mut self, piece: &str) -> bool {
            self.all.push_str(piece);
            self.turn.push_str(piece);
            match self.filter.hear(true, &self.all, piece) {
                CarrierHeard::Caller => false,
                CarrierHeard::Warning => {
                    self.turn.clear();
                    true
                }
                CarrierHeard::WarningThenCaller(words) => {
                    self.turn = words;
                    true
                }
            }
        }

        /// The caller's turn ends: whether it held only the warning, and what is
        /// left of it.
        fn turn_end(&mut self) -> (bool, String) {
            let turn = std::mem::take(&mut self.turn);
            (self.filter.turn_is_carrier_only(true, &turn), turn)
        }
    }

    /// Each kept region's warning, as transcript pieces: swallowed, and its turn
    /// is nobody's.
    const WARNINGS: &[&[&str]] = &[
        &["這通是國際電話，", "請注意、小心詐騙。", "這通是國際電話，要小心喔，", "毋通乎人騙去。"],
        &["這通是隱藏號碼電話，請注意。", "這通是嘸號碼電話，要小心喔。"],
        &["국제전화입니다."],
        &["해외에서 걸려온 ", "전화입니다."],
        &["來電源自香港境外，慎防詐騙。", "Call is from outside Hong Kong. ", "Beware of deception."],
        &["來電由新儲值卡打出。", "來電由新儲值卡打出。"],
    ];

    #[test]
    fn a_turn_of_only_the_warning_is_not_the_callers() {
        for pieces in WARNINGS {
            let mut call = Call::default();
            let swallowed: Vec<bool> = pieces.iter().map(|p| call.hear(p)).collect();
            assert!(swallowed.last() == Some(&true), "{pieces:?}: {swallowed:?}");
            assert_eq!(call.turn_end(), (true, String::new()), "{pieces:?}");
            // The next turn with no words is the caller's again.
            assert_eq!(call.turn_end(), (false, String::new()), "{pieces:?}");
        }
    }

    /// Speech-to-text may cut the warning anywhere, also inside a word
    /// (「…請注意、小」 + 「心詐騙。」): in two or three pieces it is still all
    /// swallowed and its turn nobody's, and the caller's short first words after it
    /// are still theirs.
    #[test]
    fn a_warning_cut_anywhere_is_still_the_warning() {
        let feed = |pieces: &[&str]| {
            let mut call = Call::default();
            for p in pieces {
                call.hear(p);
            }
            call
        };
        for pieces in WARNINGS {
            let whole: String = pieces.concat();
            let cuts: Vec<usize> = whole.char_indices().map(|(i, _)| i).skip(1).collect();
            for (n, &a) in cuts.iter().enumerate() {
                let two = [&whole[..a], &whole[a..]];
                assert_eq!(feed(&two).turn_end(), (true, String::new()), "{two:?}");
                for &b in &cuts[n + 1..] {
                    let three = [&whole[..a], &whole[a..b], &whole[b..]];
                    assert_eq!(feed(&three).turn_end(), (true, String::new()), "{three:?}");
                }
            }
            for &a in cuts.iter().step_by(3) {
                for words in ["你好", "Hi", "여보세요", "もしもし", "Hola"] {
                    let mut call = feed(&[&whole[..a], &whole[a..]]);
                    assert!(!call.hear(words), "{whole} cut at {a}, then {words}");
                    assert_eq!(call.turn_end(), (false, words.to_string()), "{whole} cut at {a}, then {words}");
                }
            }
        }
    }

    /// The real caller speaks right after the warning, in the same turn: their
    /// words are kept and the turn is theirs — in any language.
    #[test]
    fn the_caller_right_after_the_warning_is_kept() {
        let after = [
            "喂？我是王小姐，想問你們週六有沒有營業",
            "Hello? This is Kevin from the dental clinic about your appointment",
            "もしもし、山田と申しますが、ご予約の件でお電話しました",
            "여보세요? 김민수 고객님 맞으세요? 택배 때문에 연락드렸어요",
            "¿Hola? Le llamo de la clínica por su cita del martes",
        ];
        for pieces in WARNINGS {
            for words in after {
                let mut call = Call::default();
                for p in *pieces {
                    call.hear(p);
                }
                assert!(!call.hear(words), "{pieces:?} {words}");
                assert_eq!(call.turn_end(), (false, words.to_string()), "{pieces:?}");
            }
        }
    }

    /// People saying the warnings' own words in a sentence of their own, in each
    /// language: never swallowed, always their turn.
    #[test]
    fn callers_who_say_the_warnings_words_are_kept() {
        for words in [
            "我人在國外，這通是國際電話，等一下再跟你說",
            "我是隱藏號碼電話，不好意思等一下",
            "我用新儲值卡打比你，想問下份文件",
            "This is an international call from your bank, beware of deception",
            "I'm calling from outside Hong Kong about your parcel",
            "もしもし、国際電話ですが、山田と申します",
            "국제전화입니다, 고객님 카드 결제 건으로 연락드렸습니다",
            "해외에서 걸려온 전화라서 놀라셨죠? 택배 주소 확인차 연락드렸어요",
            "Hola, es una llamada internacional, cuidado con las estafas, soy de su banco",
            "Bonjour, c'est un appel international de votre banque",
        ] {
            let mut call = Call::default();
            assert!(!call.hear(words), "{words}");
            assert_eq!(call.turn_end(), (false, words.to_string()), "{words}");
        }
    }

    /// A turn with no words at all (line noise, or a transcript slower than the
    /// model) is the caller's turn, on every call: it is not taken for the warning.
    #[test]
    fn a_turn_with_no_words_is_the_callers() {
        for turn in ["", " ", "\n"] {
            let mut f = CarrierPromptFilter::default();
            assert!(!f.turn_is_carrier_only(true, turn), "{turn:?}");
        }
    }

    /// The warning alone, or with a short noise after it, never tells the call's
    /// language: Taiwan's in Chinese, Hong Kong's in Chinese and English, Korea's.
    #[test]
    fn the_warning_and_a_short_noise_after_it_tell_no_language() {
        use super::{turn_tells_language, CARRIER_PROMPT_SPAN};
        use crate::lang_lock::{CallLanguage, Spoken};
        use crate::locale::Lang;
        use std::time::Duration;
        // (warning, the call's opening language, its prompt's)
        for (pieces, opening, prompt) in [
            (WARNINGS[0], Lang::En, Lang::ZhTw),
            (WARNINGS[1], Lang::ZhTw, Lang::ZhTw),
            (WARNINGS[4], Lang::En, Lang::ZhTw),
            (WARNINGS[2], Lang::En, Lang::Ko),
            (WARNINGS[3], Lang::Ja, Lang::Ko),
        ] {
            for noise in ["", "Sí.", "Oi.", "Hallo", "das Frühstück", "Ja.", "喂？", "여보세요", "もしもし", "Hello?"] {
                let mut call = Call::default();
                for p in pieces {
                    call.hear(p);
                }
                if !noise.is_empty() {
                    call.hear(noise);
                }
                let (carrier_only, turn) = call.turn_end();
                let mut lang = CallLanguage::new(opening, prompt);
                if turn_tells_language(carrier_only, None, None) {
                    assert_eq!(lang.caller_turn(&turn), None, "{pieces:?} {noise}");
                }
                assert_eq!(lang.spoken(), Spoken::Lang(opening), "{pieces:?} {noise}");
            }
        }
        // All of the turn's voice within the warning's span: whatever its words
        // (a foreign caller's hints can turn the warning into Spanish), no language.
        let t0 = tokio::time::Instant::now();
        let until = t0 + CARRIER_PROMPT_SPAN;
        assert!(!turn_tells_language(false, Some(until), Some(t0 + Duration::from_millis(6_120))));
        assert!(!turn_tells_language(true, None, Some(t0)));
        // Voice after it, or no warning on the call: the caller's turn.
        assert!(turn_tells_language(false, Some(until), Some(until + Duration::from_millis(1))));
        assert!(turn_tells_language(false, None, Some(t0)));
        assert!(turn_tells_language(false, Some(until), None));
    }

    /// Hong Kong's new pre-paid SIM warning as OFCA's English page words it
    /// ("This call is made from…"), whole or cut in two, is the carrier's; a
    /// caller saying it in a sentence of their own, or right after it, is not.
    #[test]
    fn hong_kongs_new_sim_warning_in_ofcas_english_wording() {
        use super::looks_like_carrier_intl_prompt as prompt;
        for t in [
            "This call is made from a new pre-paid SIM card.",
            "This call is made from a new prepaid SIM card",
            "來電由新儲值卡打出。This call is made from a new pre-paid SIM card.",
            "Call made from a new pre-paid SIM card.",
        ] {
            assert!(prompt(t), "{t}");
        }
        for t in [
            "This call is made from a new pre-paid SIM card, I'm from the bank about your account",
            "I'm calling from a new prepaid SIM card about your parcel",
        ] {
            assert!(!prompt(t), "{t}");
        }
        let mut call = Call::default();
        assert!(!call.hear("This call is made "));
        assert!(call.hear("from a new pre-paid SIM card."));
        assert_eq!(call.turn_end(), (true, String::new()));
        let mut call = Call::default();
        assert!(call.hear("This call is made from a new pre-paid SIM card."));
        let words = "Hello? This is Kevin from the dental clinic about your appointment";
        assert!(!call.hear(words));
        assert_eq!(call.turn_end(), (false, words.to_string()));
    }

    /// A Hong Kong SIM taking a number shown with "+852": the AI waits for the
    /// carrier's alert, in Cantonese, Putonghua and English (about 10 s, pauses
    /// between the languages), which is not taken for the caller, and lets no
    /// language be read from it.
    #[test]
    fn hong_kongs_plus_852_alert_is_waited_for_and_never_the_caller() {
        use super::{
            carrier_prompt_timing, expects_carrier_intl_prompt, intl_gate_at_unmute, intl_gate_step_quiet, turn_tells_language,
            IntlGate, IntlGateStep, CARRIER_PROMPT_SPAN, INTL_OPENING_HOLD,
        };
        use crate::lang_lock::{CallLanguage, Spoken};
        use crate::locale::Lang;
        use std::time::Duration;
        let ms = Duration::from_millis;
        assert!(expects_carrier_intl_prompt(false, "+852 9123 4567", Some("hk")));
        assert!(!expects_carrier_intl_prompt(false, "9123 4567", Some("hk")));
        // Long enough for the three languages, and a pause between two of them is not its end.
        let hk = carrier_prompt_timing(Some("hk"));
        assert!(hk.span >= ms(12_000) && hk.span > CARRIER_PROMPT_SPAN, "{hk:?}");
        assert!(hk.quiet >= ms(1_200), "{hk:?}");
        assert_eq!(carrier_prompt_timing(Some("tw")).span, CARRIER_PROMPT_SPAN);
        let t0 = tokio::time::Instant::now();
        let waiting = intl_gate_at_unmute(true, true, t0);
        assert_eq!(intl_gate_step_quiet(waiting, t0 + ms(800), true, None, hk.quiet), IntlGateStep::PromptStarted);
        let prompt = IntlGate::Prompt { until: t0 + ms(800) + hk.span };
        assert_eq!(intl_gate_step_quiet(prompt, t0 + ms(4_000), true, Some(ms(900)), hk.quiet), IntlGateStep::Wait);
        assert_eq!(intl_gate_step_quiet(prompt, t0 + ms(11_500), true, Some(hk.quiet), hk.quiet), IntlGateStep::PromptOver);
        assert_eq!(intl_gate_step_quiet(prompt, t0 + ms(800) + hk.span, true, None, hk.quiet), IntlGateStep::PromptOver);
        // A carrier that sends the alert as a text: the line stays quiet, the opening plays.
        assert_eq!(intl_gate_step_quiet(waiting, t0 + INTL_OPENING_HOLD, false, Some(Duration::MAX), hk.quiet), IntlGateStep::Play);
        // The alert, said three times, in pieces: swallowed, nobody's turn.
        let mut call = Call::default();
        for p in ["來電源自香港境外，慎防詐騙。", "来电源自香港境外，慎防诈骗。", "Call is from outside Hong Kong. ", "Beware of deception."] {
            call.hear(p);
        }
        let (carrier_only, turn) = call.turn_end();
        assert_eq!((carrier_only, turn.as_str()), (true, ""));
        // Its voice, heard as another language, within the span: no language.
        let until = t0 + ms(800) + hk.span;
        assert!(!turn_tells_language(false, Some(until), Some(t0 + ms(10_500))));
        let mut lang = CallLanguage::new(Lang::En, Lang::ZhTw);
        for heard in ["Sí.", "Oi.", "Hallo", "喂？"] {
            assert_eq!(lang.caller_turn(heard), None, "{heard}");
        }
        assert_eq!(lang.spoken(), Spoken::Lang(Lang::En));
    }

    /// Calls the filter is off for (not persona, a call-back): nothing swallowed,
    /// every turn the caller's.
    #[test]
    fn off_for_calls_it_does_not_apply_to() {
        let mut f = CarrierPromptFilter::default();
        let w = "這通是國際電話，請注意、小心詐騙。";
        assert_eq!(f.hear(false, w, w), CarrierHeard::Caller);
        assert!(!f.turn_is_carrier_only(false, ""));
        assert!(!f.turn_is_carrier_only(false, w));
    }

    /// A caller's first words after the warning, however short, in each language.
    const SHORT: &[&str] = &["你好", "喂你好", "Hi", "嗯", "好的", "對", "もしもし", "여보세요", "Hola", "喂？", "您好！"];

    /// The warning has been swallowed; the caller then says only a word or two
    /// (a piece of its own): theirs, kept, and their turn.
    #[test]
    fn a_short_first_word_after_the_warning_is_the_callers() {
        for pieces in WARNINGS {
            for words in SHORT {
                let mut call = Call::default();
                for p in *pieces {
                    call.hear(p);
                }
                assert!(!call.hear(words), "{pieces:?} then {words}");
                assert_eq!(call.turn_end(), (false, words.to_string()), "{pieces:?} then {words}");
                // Later words are the caller's too, whatever they say.
                assert!(!call.hear("國際電話，請小心詐騙"), "{pieces:?} then {words}");
            }
        }
    }

    /// The warning and the caller's short first words come in one piece: the
    /// warning is swallowed, the words are kept as the caller's turn.
    #[test]
    fn a_short_first_word_in_the_warnings_own_piece_is_kept() {
        for pieces in WARNINGS {
            let warning = pieces.concat();
            for words in SHORT.iter().filter(|w| !matches!(**w, "喂？")) {
                let mut call = Call::default();
                let piece = format!("{warning}{words}");
                assert!(call.hear(&piece), "{piece}");
                assert_eq!(call.turn_end(), (false, words.to_string()), "{piece}");
                assert!(!call.hear("嗯"), "{piece}");
            }
            // Its own pieces, then the last one carries the caller's "Hi".
            let mut call = Call::default();
            for p in &pieces[..pieces.len() - 1] {
                call.hear(p);
            }
            let last = format!("{}Hi", pieces[pieces.len() - 1]);
            assert!(call.hear(&last), "{last}");
            assert_eq!(call.turn_end(), (false, "Hi".to_string()), "{last}");
        }
    }

    /// The opener check: short first words at the very end, with something before.
    #[test]
    fn caller_openers_are_found_at_the_end_only() {
        for (text, at) in [
            ("這通是國際電話。你好", Some("你好")),
            ("국제전화입니다. 여보세요?", Some("여보세요?")),
            ("Beware of deception. Hola", Some("Hola")),
            ("…小心詐騙。もしもし", Some("もしもし")),
            ("你好", None),
            ("這通是國際電話，請注意、小心詐騙。", None),
            ("這通是國際電話。喂？", None),
        ] {
            assert_eq!(caller_opener_at_end(text).map(|i| &text[i..]), at, "{text}");
        }
    }

    /// Hong Kong's new pre-paid SIM warning, then the caller's two-character
    /// Cantonese first words in the same piece: theirs, not left-over noise of
    /// the warning.
    #[test]
    fn cantonese_short_first_words_after_the_hong_kong_warning_are_kept() {
        for words in ["唔該。", "多謝！", "係？", "哈囉？", "多谢。", "唔该"] {
            for warning in ["來電由新儲值卡打出，", "來電由新儲值卡打出。來電由新儲值卡打出。"] {
                let mut call = Call::default();
                let piece = format!("{warning}{words}");
                assert!(call.hear(&piece), "{piece}");
                assert_eq!(call.turn_end(), (false, words.to_string()), "{piece}");
            }
            // In a piece of their own after the warning, too.
            let mut call = Call::default();
            assert!(call.hear("來電由新儲值卡打出。"));
            assert!(!call.hear(words), "{words}");
            assert_eq!(call.turn_end(), (false, words.to_string()), "{words}");
        }
        assert_eq!(
            caller_opener_at_end("來電由新儲值卡打出，唔該。").map(|i| &"來電由新儲值卡打出，唔該。"[i..]),
            Some("唔該。")
        );
    }
}

/// SIM countries (ISO 3166 alpha-2, lowercase) whose carriers play a recorded
/// warning to us right after pickup, each on its own calls ([`carrier_warns`]):
/// Taiwan's, Korea's and Hong Kong's.
///
/// Hong Kong's (since 2023-05-01, every mobile carrier): an incoming call whose
/// number is shown with "+852" comes from outside Hong Kong (a real local call
/// shows its 8 digits without "+"), and gets "Call is from outside Hong Kong.
/// Beware of deception." / 「來電源自香港境外，慎防詐騙」 in Cantonese, Putonghua and
/// English, about 10 s ([`paired_carrier_prompt`]; its timing:
/// [`carrier_prompt_timing`]). A carrier may send it as a text instead: the
/// hold then ends quiet after [`INTL_OPENING_HOLD`]. Not yet tried on a real
/// Hong Kong SIM.
/// https://www.ofca.gov.hk/en/news_info/press_releases/index_id_2316.html
///
/// Not waited for:
/// - The mainland: the carriers' alert is a notice on the screen.
///   https://news.cctv.cn/2025/06/20/ARTIIKy6K4h6Gdvfk1nrn7yG250620.shtml
/// - Thailand: only the number prefix (+697 / +698) is on record; no notice of a
///   recording played on the line was found.
///   https://www.nationthailand.com/thailand/general/40021975
const CARRIER_INTL_PROMPT_SIMS: &[&str] = &["tw", "kr", "hk"];

/// The number is shown with Hong Kong's "+852" (or "00852"), as Hong Kong's
/// carriers show a call from outside Hong Kong ([`CARRIER_INTL_PROMPT_SIMS`]).
pub(super) fn shown_with_plus_852(caller_id: &str) -> bool {
    let shown: String = caller_id.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
    shown.starts_with("+852") || shown.starts_with("00852")
}

/// Whether the carrier of a SIM of country `sim` plays its warning on a call from
/// `caller_id` (`hidden`: it has no digit at all). A number is read the way the
/// SIM reads it (`+…`, `00…`; [`crate::phone_region::normalize`]).
///
/// - tw: a number of another country, or a hidden one ([`tw_carrier_prompt`],
///   [`tw_hidden_number_prompt`]).
/// - kr: a number of another country ([`kr_carrier_prompt`]); nothing is on record
///   for hidden numbers.
/// - hk: a number shown with "+852" ([`shown_with_plus_852`], [`paired_carrier_prompt`]);
///   nothing is on record for other numbers from abroad or hidden ones.
fn carrier_warns(sim: &str, caller_id: &str, hidden: bool) -> bool {
    let foreign = || crate::phone_region::normalize(caller_id, Some(sim)).is_some_and(|n| n.country != sim);
    match sim {
        "tw" => hidden || foreign(),
        "kr" => !hidden && foreign(),
        "hk" => !hidden && shown_with_plus_852(caller_id),
        _ => false,
    }
}

/// Whether this call opens with the carrier's recorded warning, so the AI holds
/// its first words until it has played. There is no setting for it:
///
/// - With `sim_country` (the SIM the call came in on, sent by the phone app):
///   only on a SIM whose carrier plays the warning, and only on the calls it plays
///   it on ([`carrier_warns`]). A US SIM never gets it, so a caller from the US —
///   or from anywhere — hears 「喂？」 at once.
/// - SIM unknown (phone app older than 0.2.5): `zh_tw` (the language is
///   Traditional Chinese, so the SIM is assumed to be Taiwan's) and a caller from
///   abroad or a hidden one, as on a Taiwan SIM.
///
/// Waiting costs a caller who speaks first: line voice within [`INTL_OPENING_HOLD`]
/// is taken for the warning, so the AI answers only once the line is quiet.
pub fn expects_carrier_intl_prompt(
    zh_tw: bool,
    caller_id: &str,
    sim_country: Option<&str>,
) -> bool {
    let hidden = !caller_id.chars().any(|c| c.is_ascii_digit());
    match sim_country.map(str::trim).filter(|c| !c.is_empty()) {
        Some(sim) => {
            let sim = sim.to_ascii_lowercase();
            CARRIER_INTL_PROMPT_SIMS.contains(&sim.as_str()) && carrier_warns(&sim, caller_id, hidden)
        }
        None => zh_tw && (hidden || is_intl_caller(caller_id)),
    }
}

/// [`run_session`]'s pickup-time question: does this call open with the carrier's
/// international-call warning?
pub type IntlPromptCheck = Box<dyn Fn() -> bool + Send + Sync>;

/// The line counts as quiet again after this much silence (as the local end of turn).
pub(super) const CARRIER_PROMPT_QUIET: Duration = Duration::from_millis(LOCAL_EOU_SILENCE_MS as u64);

/// `line_voice`: the line has carried voice since pickup; `line_quiet_for`:
/// how long since it last did, `None` while it talks.
#[cfg(test)]
pub(super) fn intl_gate_step(
    gate: IntlGate,
    now: tokio::time::Instant,
    line_voice: bool,
    line_quiet_for: Option<Duration>,
) -> IntlGateStep {
    intl_gate_step_quiet(gate, now, line_voice, line_quiet_for, CARRIER_PROMPT_QUIET)
}

/// [`intl_gate_step`] where the warning is over after `quiet` of silence
/// ([`carrier_prompt_timing`]).
pub(super) fn intl_gate_step_quiet(
    gate: IntlGate,
    now: tokio::time::Instant,
    line_voice: bool,
    line_quiet_for: Option<Duration>,
    quiet: Duration,
) -> IntlGateStep {
    match gate {
        IntlGate::Open => IntlGateStep::Wait,
        IntlGate::Waiting { .. } if line_voice => IntlGateStep::PromptStarted,
        IntlGate::Waiting { until } if now >= until => IntlGateStep::Play,
        IntlGate::Waiting { .. } => IntlGateStep::Wait,
        IntlGate::Prompt { until }
            if now >= until || line_quiet_for.is_some_and(|q| q >= quiet) =>
        {
            IntlGateStep::PromptOver
        }
        IntlGate::Prompt { .. } => IntlGateStep::Wait,
    }
}

/// The gate a call starts with at unmute: every persona call that expects the
/// carrier's warning waits for it, whether or not an opening was prepared.
pub(super) fn intl_gate_at_unmute(persona: bool, expects_warning: bool, now: tokio::time::Instant) -> IntlGate {
    if persona && expects_warning {
        IntlGate::Waiting { until: now + INTL_OPENING_HOLD }
    } else {
        IntlGate::Open
    }
}

/// What to do about the opening after the carrier's international-call prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptKick {
    /// Ask the model for its opening now (the one retry kick of the call).
    Send,
    /// The turn it answered the prompt with is still open: decide when it ends.
    WaitForTurn,
    /// Nothing to add (it has spoken, was kicked already, or the line is talking).
    Skip,
}

/// The model's opening was kept off the line for the carrier's prompt, and the
/// turn it spent on it ends with nothing heard. Nothing makes it speak again, so
/// the caller hears silence until they say 「喂」 first. When the prompt is over
/// (`prompt_over`) or the turn kept off the line has ended (`kick_owed`), ask once.
/// A caller who is already talking is answered as usual, not talked over.
pub(super) fn kick_after_carrier_prompt(
    prompt_over: bool,
    kick_owed: bool,
    delivered_bytes: u64,
    prebuf_empty: bool,
    turn_open: bool,
    kick_retried: bool,
    line_talking: bool,
) -> PromptKick {
    if !(prompt_over || kick_owed) || kick_retried || delivered_bytes > 0 || !prebuf_empty || line_talking {
        PromptKick::Skip
    } else if turn_open {
        PromptKick::WaitForTurn
    } else {
        PromptKick::Send
    }
}

/// After the carrier's international-call prompt, the model sometimes answers the
/// warning itself with a wordless turn (`"..."`, silent audio) right after the gate
/// opens. That turn has audio bytes so the first-audio watchdog is satisfied, yet the
/// caller heard no greeting. When a turn ends with no words spoken (`turn_out_text`
/// has no letters or digits) and the AI has still not spoken a word in the call,
/// ask for the opening once.
pub(super) fn silence_turn_after_carrier_prompt(
    had_carrier_prompt: bool,
    ai_said_words: bool,
    turn_out_text: &str,
    silence_rekicked: bool,
    line_talking: bool,
) -> bool {
    had_carrier_prompt
        && !ai_said_words
        && !turn_out_text.chars().any(char::is_alphanumeric)
        && !silence_rekicked
        && !line_talking
}

/// How long after the carrier's prompt the model's answer to that prompt is still
/// expected (its end of turn comes with the line going quiet). Its audio is not played.
pub(super) const PROMPT_REPLY_WAIT: Duration = Duration::from_millis(1_200);

/// The window in which the model's answer to the carrier's prompt is dropped:
/// opened when the prompt is over, never when no prompt came (`Play`).
pub(super) fn prompt_reply_window(step: IntlGateStep, now: tokio::time::Instant) -> Option<tokio::time::Instant> {
    (step == IntlGateStep::PromptOver).then(|| now + PROMPT_REPLY_WAIT)
}

/// Whether the model's audio is kept off the line right now.
pub(super) fn intl_drops_model_audio(gate: IntlGate, reply_window: Option<tokio::time::Instant>, voice_menu: bool) -> bool {
    matches!(gate, IntlGate::Prompt { .. }) || reply_window.is_some() || voice_menu
}

/// The prompt's tail is still on the line when the window opens: the window
/// lasts until the line has been quiet for [CARRIER_PROMPT_QUIET], at most this
/// long after it opened (a caller who talks on without a pause is not held off).
pub(super) const PROMPT_TAIL_MAX: Duration = Duration::from_millis(3_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptTail {
    /// Still on the line: the window ends no sooner than this.
    Talking(tokio::time::Instant),
    /// It ended: the window ends then, and only voice from now on counts as the caller's.
    Over(tokio::time::Instant),
}

/// The window `until`, opened at `since` with the prompt's tail on the line;
/// `quiet_for`: how long the line has been quiet (None while it talks); `quiet`:
/// the pause that ends the prompt in the SIM's region ([carrier_prompt_timing]).
pub(super) fn prompt_tail_step(
    until: tokio::time::Instant,
    since: tokio::time::Instant,
    now: tokio::time::Instant,
    quiet_for: Option<Duration>,
    quiet: Duration,
) -> PromptTail {
    let over = quiet_for.is_some_and(|q| q >= quiet) || now.saturating_duration_since(since) >= PROMPT_TAIL_MAX;
    let end = until.max(now + PROMPT_REPLY_WAIT);
    if over {
        PromptTail::Over(end)
    } else {
        PromptTail::Talking(end)
    }
}

/// The caller really talks (not a click) while the window is open: it ends.
/// Only voice after the prompt's tail counts (`voice_after_tail_ms`); the tail
/// itself is the carrier's.
pub(super) fn caller_spoke_in_reply_window(window_open: bool, tail_on_line: bool, voice_after_tail_ms: u32) -> bool {
    window_open && !tail_on_line && voice_after_tail_ms >= LOCAL_MIN_VOICE_MS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptReplyStep {
    /// Still inside the window (or its turn is open): keep dropping.
    Hold,
    /// The window is over and the model is idle: ask for the opening, once.
    Kick,
}

pub(super) fn prompt_reply_step(until: tokio::time::Instant, now: tokio::time::Instant, turn_open: bool) -> PromptReplyStep {
    if now >= until && !turn_open {
        PromptReplyStep::Kick
    } else {
        PromptReplyStep::Hold
    }
}
