// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Opening text and the one send of an opening kick.

use super::{
    sanitize_owner_status, EN_LIVE_CALLBACK_KICK_CLIENT_CONTENT, ZH_LIVE_GREET_KICK_OPEN, ZH_LIVE_GREET_KICK_OPEN_WITH_STATUS,
    ZH_LIVE_GREET_KICK_STYLE_AWAY, ZH_LIVE_GREET_KICK_STYLE_HALLO, ZH_LIVE_GREET_KICK_STYLE_HELLO_LEAVE_MESSAGE,
    ZH_LIVE_GREET_KICK_STYLE_HI_NOTE, ZH_LIVE_GREET_KICK_STYLE_LISTENING, ZH_LIVE_GREET_KICK_STYLE_STATE_REASON,
    ZH_LIVE_STATUS_RETRY_KICK,
};
use anyhow::Result;
use serde_json::json;

/// Spoken opening styles rotated per call (kick picks one; do not recite as a script).
pub(super) static GREET_KICK_STYLES: [&crate::prompt_book::Text; 6] = [
    &ZH_LIVE_GREET_KICK_STYLE_HI_NOTE,
    &ZH_LIVE_GREET_KICK_STYLE_HELLO_LEAVE_MESSAGE,
    &ZH_LIVE_GREET_KICK_STYLE_LISTENING,
    &ZH_LIVE_GREET_KICK_STYLE_HALLO,
    &ZH_LIVE_GREET_KICK_STYLE_STATE_REASON,
    &ZH_LIVE_GREET_KICK_STYLE_AWAY,
];

pub(super) fn greets_kick_style_index(seed: u128) -> usize {
    (seed as usize) % GREET_KICK_STYLES.len()
}

pub(super) fn greets_kick_user_text(style_idx: usize) -> String {
    greets_kick_user_text_for(style_idx, "")
}

pub(super) fn greets_kick_user_text_for(style_idx: usize, owner_status: &str) -> String {
    let sample = GREET_KICK_STYLES[style_idx % GREET_KICK_STYLES.len()].get();
    let text = ZH_LIVE_GREET_KICK_OPEN.fill(&[("sample", &sample)]);
    let status = sanitize_owner_status(owner_status);
    if status.is_empty() {
        return text;
    }
    ZH_LIVE_GREET_KICK_OPEN_WITH_STATUS.fill(&[("status", &status)])
}

pub(super) fn status_retry_kick_client_content(owner_status: &str) -> String {
    let status = sanitize_owner_status(owner_status);
    json!({
        "clientContent": {
            "turns": [{
                "role": "user",
                "parts": [{
                    "text": ZH_LIVE_STATUS_RETRY_KICK.fill(&[("status", &status)])
                }]
            }],
            "turnComplete": true
        }
    })
    .to_string()
}

/// First-turn kick after call connects (warm pre-gen or cold post-unmute).
pub(super) fn greets_kick_client_content() -> String {
    greets_kick_client_content_for("", None)
}

/// The older flow's opening (Traditional Chinese only); in a `region` its
/// prompts are not written for, without Taiwan's own wording
/// ([crate::prompts::away_wording]).
pub(super) fn greets_kick_client_content_for(owner_status: &str, region: Option<crate::country_profile::Region>) -> String {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let text = greets_kick_user_text_for(greets_kick_style_index(seed), owner_status);
    json!({
        "clientContent": {
            "turns": [{
                "role": "user",
                "parts": [{
                    "text": crate::prompts::away_wording(&text, crate::locale::Lang::ZhTw, region)
                }]
            }],
            "turnComplete": true
        }
    })
    .to_string()
}

/// The opening instruction; `opening` = the call's opening language when it is
/// not the setting's ([`call_lang_plan`]). `from_abroad`: the number is from
/// another country than the SIM that took the call — only then does the
/// instruction say so (a US number on a US SIM set to English is a local call).
pub(super) fn persona_kick_client_content(opening: Option<crate::locale::Lang>, from_abroad: bool) -> String {
    persona_kick_with_local(opening, None, from_abroad, None, crate::locale::active().lang)
}

/// [persona_kick_client_content], or the local way of answering when the call has
/// no opening language ([`CallLangPlan::local_hello`]). With no opening language
/// the opening is in `prompt_lang`, the language of the call's prompt (a SIM's
/// own, [`CallLangPlan::prompt_lang`]); answering as the owner, the way people
/// of the call's `region` answer when the pack says how ([crate::prompts::kick_open_region]).
pub(super) fn persona_kick_with_local(
    opening: Option<crate::locale::Lang>,
    local: Option<&crate::prompts::LocalHello>,
    from_abroad: bool,
    region: Option<crate::country_profile::Region>,
    prompt_lang: crate::locale::Lang,
) -> String {
    // A call reads the opening it started with. Outside a call (and before
    // settings have published one) the live switches are read, so a test that
    // never saved settings is unchanged.
    let text = match crate::call_snap::in_call().filter(|s| s.opening.set) {
        Some(snap) => kick_from_opening(&snap.opening, opening, local, from_abroad, region, prompt_lang),
        None => {
            let active = crate::locale::active();
            match &active.shop {
                Some(shop) => crate::prompts::kick_open_shop(shop, active.lang, prompt_lang, active.assistant, opening, local, from_abroad, region),
                None => persona_kick_text(active.lang, active.assistant, opening, local, from_abroad, region, prompt_lang),
            }
        }
    };
    crate::prompts::client_turn(&text)
}

/// The opening of a call that has one frozen in its snapshot. A line the owner
/// wrote is said as written. A blank line in shop mode is the shop's greeting
/// even when the owner's own prompt is in use (`shop()` would be None then).
fn kick_from_opening(
    saved: &crate::call_snap::Opening,
    opening: Option<crate::locale::Lang>,
    local: Option<&crate::prompts::LocalHello>,
    from_abroad: bool,
    region: Option<crate::country_profile::Region>,
    prompt_lang: crate::locale::Lang,
) -> String {
    if !saved.line.is_empty() {
        return crate::prompts::kick_open_own(
            &saved.line,
            &saved.shop_name,
            saved.shop,
            saved.lang,
            prompt_lang,
            saved.assistant,
            crate::locale::active().owner_admits_ai,
            opening,
            local,
            from_abroad,
            region,
        );
    }
    if saved.shop {
        return crate::prompts::kick_open_shop(
            &saved.shop_name,
            saved.lang,
            prompt_lang,
            saved.assistant,
            opening,
            local,
            from_abroad,
            region,
        );
    }
    persona_kick_text(saved.lang, saved.assistant, opening, local, from_abroad, region, prompt_lang)
}

/// [persona_kick_with_local]'s instruction for the setting's language `lang`
/// and answer style.
pub(super) fn persona_kick_text(
    lang: crate::locale::Lang,
    assistant: bool,
    opening: Option<crate::locale::Lang>,
    local: Option<&crate::prompts::LocalHello>,
    from_abroad: bool,
    region: Option<crate::country_profile::Region>,
    prompt_lang: crate::locale::Lang,
) -> String {
    let local_way = || region.filter(|_| !assistant).and_then(|r| crate::prompts::kick_open_region(prompt_lang, r));
    match (opening, local) {
        (None, Some(h)) => crate::prompts::kick_open_local(lang, assistant, h, from_abroad),
        (None, None) => local_way().unwrap_or_else(|| crate::prompts::kick_open_call(prompt_lang, assistant, None, from_abroad)),
        _ => crate::prompts::kick_open_call(lang, assistant, opening, from_abroad),
    }
}

/// Whether the opening line calls the number foreign: only with an opening in
/// another language than the setting's, and only for a number of another
/// country than the SIM's ([`CallLangPlan::sim_local`]). SIM or number unknown:
/// `carrier_warning` (the carrier's international-call warning is due).
pub(super) fn opening_from_abroad(
    opening: Option<crate::locale::Lang>,
    sim_local: Option<bool>,
    carrier_warning: impl FnOnce() -> bool,
) -> bool {
    opening.is_some() && sim_local.map_or_else(carrier_warning, |local| !local)
}

/// The AI's own call-back (an appointment's answer): nothing is asked for while
/// it rings (Gemini hears silence). Sent once the callee has picked up and
/// spoken ([`CallbackFloor::pickup`]), and again if the model stays quiet.
pub(super) fn callback_kick_client_content() -> String {
    crate::prompts::client_turn(
        &EN_LIVE_CALLBACK_KICK_CLIENT_CONTENT.get(),
    )
}

/// Everyday words of English that no other language of the calls writes alike
/// ("for", "in", "it" and "so" are Norwegian, Dutch, Polish or Portuguese too).
const ENGLISH_ONLY: &[&str] = &["i'm", "i'll", "let's", "listen", "hear", "here", "this", "the", "you", "your", "how", "what", "can't"];

/// "I can hear you", said to nobody: openings in Persian, Russian and Ukrainian
/// on simulated calls ("بله، هستم و صداتون رو می‌شنوم", "Да, я здесь, слышу вас").
const HEARS_THEM: &[&str] = &["صداتون رو می", "صداتون می", "صدای شما را می", "слышу вас", "вас слышу", "чую вас", "вас чую"];

/// An opening that is not one: English in another language's, or an answer to
/// someone who has not spoken.
pub(super) fn opening_slips(said: &str) -> bool {
    let lower = said.replace(['\u{200c}', '\u{a0}'], " ").to_lowercase();
    HEARS_THEM.iter().any(|h| lower.contains(h)) || opening_slips_into_english(said)
}

/// An opening in another language with a clause of English in it ("Алло? I'm
/// standing by.", "Sam's AI assistant here, Sam şu an…"). A finished clause of
/// three words or more: a shop's English name alone is none.
fn opening_slips_into_english(said: &str) -> bool {
    let said = said.replace('\u{2019}', "'").to_lowercase();
    said.split_inclusive(['.', '?', '!', ',', ';']).filter(|c| c.ends_with(['.', '?', '!', ',', ';'])).any(|clause| {
        let words: Vec<&str> = clause.split(|c: char| !(c.is_alphabetic() || c == '\'')).filter(|w| !w.is_empty()).collect();
        words.len() >= 3 && words.iter().any(|w| ENGLISH_ONLY.contains(w))
    })
}

/// The rest of an opening that was asked for again while the phone still rings.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum WarmDrop {
    #[default]
    No,
    /// It is still coming.
    Coming,
    /// Cut off: only its `turnComplete` may still come.
    Ending,
}

impl WarmDrop {
    pub(super) fn begin(&mut self) {
        *self = WarmDrop::Coming;
    }

    /// The server's message belongs to that opening (`speech`: sound or words).
    pub(super) fn drops(&mut self, speech: bool, interrupted: bool, turn_complete: bool) -> bool {
        match self {
            WarmDrop::No => false,
            _ if turn_complete => {
                *self = WarmDrop::No;
                true
            }
            WarmDrop::Coming => {
                if interrupted {
                    *self = WarmDrop::Ending;
                }
                true
            }
            WarmDrop::Ending => {
                if speech {
                    *self = WarmDrop::No;
                }
                !speech
            }
        }
    }
}

#[cfg(test)]
mod opening_in_english {
    use super::*;

    #[test]
    fn a_clause_of_english_in_an_opening_is_found_and_names_are_not() {
        for said in ["Halo? Let's hear it.", "Алло? I'm standing by.", "Alo? Listen to me.", "Sam's AI assistant here, Sam şu an telefona"] {
            assert!(opening_slips_into_english(said), "{said}");
        }
        for said in [
            "Halo?",
            "Hei! Jeg er en digital assistent for Sam, som ikke kan ta telefonen nå.",
            "Hallo, met de AI-assistent van Sam.",
            "Dobar dan, Nilora Phone Repair, izvolite.",
            "Bonjour, je suis l'assistant IA de Sam.",
            "Olá, sou o assistente de IA do Sam,",
            "Halo, Sam's",
        ] {
            assert!(!opening_slips(said), "{said}");
        }
    }

    #[test]
    fn an_opening_that_answers_somebody_is_found() {
        for said in ["بله، هستم و صداتون رو می‌شنوم. من دستیار", "Алло? Да, я здесь, слышу вас. Парикмахерская", "Алло, так, чую вас."] {
            assert!(opening_slips(said), "{said}");
        }
        for said in ["Алло, слушаю вас.", "Алло? Перукарня Нилора. Слухаю вас.", "الو؟ بفرمایید،", "بله، بفرمایید."] {
            assert!(!opening_slips(said), "{said}");
        }
    }

    #[test]
    fn the_rest_of_the_first_opening_is_dropped_and_the_second_kept() {
        let mut d = WarmDrop::default();
        assert!(!d.drops(true, false, false));
        d.begin();
        assert!(d.drops(true, false, false));
        assert!(d.drops(false, true, false));
        assert!(d.drops(false, false, true));
        assert!(!d.drops(true, false, false));
        // No turnComplete after `interrupted`.
        d.begin();
        assert!(d.drops(false, true, false));
        assert!(!d.drops(true, false, false));
    }
}

/// The opening client content: an errand, a call-back, a persona opening
/// (Cantonese included), or the older greeting. The Cantonese branch is the
/// same check as before.
#[allow(clippy::too_many_arguments)]
pub(super) fn choose_greets_kick(
    errand: bool,
    callback: bool,
    persona: bool,
    opening_lang: Option<crate::locale::Lang>,
    sim_local: Option<bool>,
    cantonese: bool,
    local_hello: Option<&crate::prompts::LocalHello>,
    carrier_warning: impl FnOnce() -> bool,
    prompt_lang: crate::locale::Lang,
    scope_region: Option<crate::country_profile::Region>,
    owner_status: &str,
    legacy_region: Option<crate::country_profile::Region>,
) -> String {
    if errand {
        crate::errands::kick_client_content()
    } else if callback {
        callback_kick_client_content()
    } else if persona {
        // Said to be from abroad only when the number is of another country than
        // the SIM's (CallLangPlan::sim_local); a SIM's own language is no foreign
        // call. SIM unknown: when the carrier's international-call warning is due
        // (expects_carrier_intl_prompt).
        let from_abroad = opening_from_abroad(opening_lang, sim_local, carrier_warning);
        if cantonese {
            // Opens in Cantonese, as a local way of answering does.
            let yue = crate::prompts::cantonese_hello();
            persona_kick_with_local(None, Some(&yue), from_abroad || sim_local == Some(false), None, prompt_lang)
        } else {
            let local = local_hello.filter(|_| opening_lang.is_none());
            let from_abroad = from_abroad || (local.is_some() && sim_local == Some(false));
            persona_kick_with_local(opening_lang, local, from_abroad, scope_region, prompt_lang)
        }
    } else {
        greets_kick_client_content_for(owner_status, legacy_region)
    }
}

/// What an errand's caller is called by when it has no usable name: empty, a
/// placeholder never filled in (「〇〇」, `{owner}`), a role word the model
/// would read out as a name ("the owner"), or too long to be a name.
fn errand_owner_ref(owner_ref: &str) -> Option<String> {
    let name: String = owner_ref
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    const PLACEHOLDER_MARKS: &[char] = &['{', '}', '<', '>', '[', ']', '〇', '○', '◯', '●', '＿', '_', '…', '＊', '*', '?', '？'];
    const ROLE_WORDS: &[&str] = &[
        "owner", "the owner", "my owner", "user", "the user", "customer", "主人", "屋主", "用戶", "用户", "使用者", "客人", "本人",
        "オーナー", "ご主人", "주인", "사용자", "dueño", "propriétaire", "inhaber", "dono", "xx", "xxx",
    ];
    let lower = name.to_lowercase();
    if name.is_empty()
        || name.chars().count() > 40
        || name.chars().any(|c| PLACEHOLDER_MARKS.contains(&c))
        || ROLE_WORDS.iter().any(|w| lower == *w)
    {
        return None;
    }
    Some(name)
}

/// The errand's opening identity line, given by the program (plan §10.4 P2,
/// §10.5): who is calling, in the call's language `lang`. `as_owner`: the AI
/// calls as the owner (says only the name it is given); otherwise it is an AI
/// assistant calling for `owner_ref`. No usable name: no name at all — never a
/// placeholder, a relative, a friend or someone else's assistant. Being asked
/// whether it is an AI is answered by the call's prompt as before (an
/// assistant always admits it; as the owner, `persona_stay_owner` decides).
/// A language without its own line gets the English one.
pub(crate) fn errand_opening_identity_line(lang: crate::locale::Lang, as_owner: bool, owner_ref: &str) -> String {
    use crate::locale::Lang;
    let name = errand_owner_ref(owner_ref);
    // (assistant with a name, assistant without, as the owner with a name, as the owner without)
    let (named, unnamed, owner_named, owner_unnamed): (&str, &str, &str, &str) = match lang {
        Lang::ZhTw => ("您好，我是 AI 助理，替{o}打這通電話。", "您好，我是 AI 助理，代人打這通電話。", "您好，我是{o}。", "您好，打擾一下。"),
        Lang::ZhCn => ("您好，我是 AI 助理，替{o}打这通电话。", "您好，我是 AI 助理，代人打这通电话。", "您好，我是{o}。", "您好，打扰一下。"),
        Lang::Ja => (
            "お忙しいところ失礼いたします。{o}の代わりにお電話しているAIアシスタントです。",
            "お忙しいところ失礼いたします。ご依頼を受けてお電話しているAIアシスタントです。",
            "お忙しいところ失礼いたします。{o}と申します。",
            "お忙しいところ失礼いたします。",
        ),
        Lang::Ko => (
            "안녕하세요, {o} 님을 대신해 전화드린 AI 비서입니다.",
            "안녕하세요, 의뢰를 받아 대신 전화드린 AI 비서입니다.",
            "안녕하세요, {o}입니다.",
            "안녕하세요, 잠시 실례하겠습니다.",
        ),
        Lang::Es => (
            "Hola, soy un asistente de IA y llamo de parte de {o}.",
            "Hola, soy un asistente de IA y llamo en nombre de otra persona.",
            "Hola, soy {o}.",
            "Hola, disculpe la molestia.",
        ),
        Lang::Fr => (
            "Bonjour, je suis un assistant IA et j'appelle de la part de {o}.",
            "Bonjour, je suis un assistant IA et j'appelle pour le compte d'une autre personne.",
            "Bonjour, ici {o}.",
            "Bonjour, excusez-moi de vous déranger.",
        ),
        Lang::De => (
            "Guten Tag, hier ist ein KI-Assistent, ich rufe im Auftrag von {o} an.",
            "Guten Tag, hier ist ein KI-Assistent, ich rufe im Auftrag einer anderen Person an.",
            "Guten Tag, hier ist {o}.",
            "Guten Tag, entschuldigen Sie die Störung.",
        ),
        Lang::Pt => (
            "Olá, sou um assistente de IA e ligo em nome de {o}.",
            "Olá, sou um assistente de IA e ligo em nome de outra pessoa.",
            "Olá, aqui é {o}.",
            "Olá, desculpe incomodar.",
        ),
        Lang::Ext(e) => match e.code() {
            "ar" => (
                "مرحبًا، أنا مساعد ذكاء اصطناعي أتصل نيابةً عن {o}.",
                "مرحبًا، أنا مساعد ذكاء اصطناعي أتصل نيابةً عن شخص آخر.",
                "مرحبًا، معك {o}.",
                "مرحبًا، آسف على الإزعاج.",
            ),
            "th" => (
                "สวัสดี นี่คือผู้ช่วย AI ที่โทรมาแทน{o}",
                "สวัสดี นี่คือผู้ช่วย AI ที่โทรมาแทนอีกท่านหนึ่ง",
                "สวัสดี นี่คือ{o}",
                "สวัสดี ขอรบกวนสักครู่",
            ),
            "it" => (
                "Buongiorno, sono un assistente IA e chiamo per conto di {o}.",
                "Buongiorno, sono un assistente IA e chiamo per conto di un'altra persona.",
                "Buongiorno, sono {o}.",
                "Buongiorno, mi scusi il disturbo.",
            ),
            "vi" => (
                "Xin chào, tôi là trợ lý AI gọi thay mặt cho {o}.",
                "Xin chào, tôi là trợ lý AI gọi thay mặt cho một người khác.",
                "Xin chào, tôi là {o}.",
                "Xin chào, xin lỗi đã làm phiền.",
            ),
            "id" => (
                "Halo, saya asisten AI yang menelepon atas nama {o}.",
                "Halo, saya asisten AI yang menelepon atas nama orang lain.",
                "Halo, saya {o}.",
                "Halo, maaf mengganggu.",
            ),
            "ru" => (
                "Здравствуйте, это ИИ-ассистент, звоню по поручению {o}.",
                "Здравствуйте, это ИИ-ассистент, звоню по поручению другого человека.",
                "Здравствуйте, это {o}.",
                "Здравствуйте, извините за беспокойство.",
            ),
            _ => EN_IDENTITY,
        },
        Lang::En => EN_IDENTITY,
    };
    match (as_owner, name) {
        (false, Some(n)) => named.replace("{o}", &n),
        (false, None) => unnamed.to_string(),
        (true, Some(n)) => owner_named.replace("{o}", &n),
        (true, None) => owner_unnamed.to_string(),
    }
}

const EN_IDENTITY: (&str, &str, &str, &str) = (
    "Hello, this is an AI assistant calling on behalf of {o}.",
    "Hello, this is an AI assistant calling on someone's behalf.",
    "Hello, this is {o}.",
    "Hello, sorry to bother you.",
);

/// Sends one opening kick. Does not swallow the error: the caller decides.
pub(super) async fn send_kick(sink: &mut super::LiveSink, text: String, deadline: tokio::time::Instant, label: &'static str) -> Result<()> {
    super::send_text_before_deadline(sink, text, deadline, label).await
}
