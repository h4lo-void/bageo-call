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
    let active = crate::locale::active();
    crate::prompts::client_turn(&persona_kick_text(active.lang, active.assistant, opening, local, from_abroad, region, prompt_lang))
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

/// Sends one opening kick. Does not swallow the error: the caller decides.
pub(super) async fn send_kick(sink: &mut super::LiveSink, text: String, deadline: tokio::time::Instant, label: &'static str) -> Result<()> {
    super::send_text_before_deadline(sink, text, deadline, label).await
}
