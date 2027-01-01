// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The languages a call opens in, and when its prompt keeps the carrier-warning note.

use super::{dialogue_verdict, shown_with_plus_852, DialogueVerdict, Outbound};

/// Caller ID from abroad (`+…`, not the SIM's own country code): the carrier plays its
/// international-call warning to us right after pickup.
pub fn is_intl_caller(caller_id: &str) -> bool {
    is_foreign_number(caller_id, &crate::locale::country_code())
}

/// `caller_id` is written `+…` with a country code other than `home` (digits).
fn is_foreign_number(caller_id: &str, home: &str) -> bool {
    let d: String = caller_id
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect();
    !home.is_empty()
        && d.strip_prefix('+')
            .is_some_and(|rest| rest.len() >= 6 && !rest.starts_with(home))
}

/// Country of a `+` number that is not the owner's, when the phone did not
/// report its SIM. Local numbers, hidden numbers and a `00` prefix are not:
/// those stay on the setting. `home_code` is the owner's calling code (digits).
fn no_sim_foreign_country(
    caller_id: &str,
    home_code: &str,
    number: Option<&crate::phone_region::CallerNumber>,
) -> Option<&'static str> {
    if !caller_id.trim().starts_with('+') {
        return None;
    }
    let home_iso = crate::phone_region::country_of_code(home_code)?;
    let number = number?;
    (number.country != home_iso).then_some(number.country)
}

/// The opening language of a call whose SIM is unknown (phone app older than
/// 0.2.5), when it is not the setting's: a `+` number whose country is not the
/// owner's ([`no_sim_foreign_country`]) and whose language the AI speaks
/// ([`crate::locale::country_lang`]). A country that only answers its own way
/// is not a language here ([`call_lang_plan_chosen`] sets `local_hello`).
/// Local, hidden and `00` numbers: `None`. Traditional and Simplified Chinese
/// do not switch for each other (both answer 「喂？」).
#[cfg(test)]
pub(super) fn opening_lang_for(
    caller_id: &str,
    home: &str,
    lang: crate::locale::Lang,
) -> Option<crate::locale::Lang> {
    call_lang_plan_chosen(caller_id, None, lang, home, &Default::default(), &Default::default()).opening
}

/// How a call's languages are set up ([`call_lang_plan`]): the opening line and
/// the hints for transcribing the caller. Fixed for the whole call (its Live
/// session, a fresh retry, the rotated and the stall sessions).
#[derive(Debug, Clone, Default)]
pub struct CallLangPlan {
    /// Persona mode opens in this language, and the prompt gets the note to answer
    /// in the caller's language; `None` = the setting `language`.
    pub opening: Option<crate::locale::Lang>,
    /// `languageCodes` for the caller's speech-to-text; `None` = none, it
    /// detects the language itself.
    pub caller_stt: Option<Vec<&'static str>>,
    /// The number is of the country of the SIM that took the call (read the way
    /// that SIM reads it); `None` = the SIM or the number is not known. The
    /// opening calls the number foreign only when this says another country.
    pub sim_local: Option<bool>,
    /// The SIM's own language (setting `sim_languages`) for a number of that SIM's
    /// country, when it is not the setting `language`: the call's prompt, its
    /// identity guard, the stalling prompt, the contact and appointment parts are
    /// in it. `None` = the setting's.
    pub prompt_lang: Option<crate::locale::Lang>,
    /// The main language the owner set for the SIM that took the call (setting
    /// `sim_languages`), whatever the number: one of the call's base languages
    /// ([`crate::lang_lock::CallLanguage::with_base`]). Not compared between plans.
    pub sim_lang: Option<crate::locale::Lang>,
    /// The call's other base languages ([`call_lang_plan_for`]): the SIM's main
    /// and second languages and the number's country's. Not compared between plans.
    pub base_langs: Vec<crate::locale::Lang>,
    /// What people speak where the other side is (the number's country, else the SIM's).
    pub there_langs: Vec<crate::locale::Lang>,
    /// A Hong Kong SIM and a number shown with "+852": its carrier plays its
    /// warning ([`carrier_warns`]), so the prompt keeps the note on it.
    pub hk_alert: bool,
    /// Speech-to-text code of the language of the caller's country when the AI has
    /// no setting for it (Thai, Russian, Arabic, Hindi: [`other_lang_stt_of_country`]):
    /// added to the hints for the AI's own voice, which answers the caller in it.
    pub caller_other_stt: Option<&'static str>,
    /// The SIM that took the call (ISO 3166 alpha-2, lowercase); None = not known.
    pub sim_country: Option<String>,
    /// Where the call is ([`crate::country_profile::resolve`]: the SIM's region, else
    /// the language setting's): the prompt gets that region's local rules only
    /// ([`crate::prompts::scope_to_region`]); the caller's language is followed
    /// whatever the region.
    pub region: Option<crate::country_profile::Region>,
    /// No opening language, but a country that answers the phone its own way
    /// ([`crate::prompts::local_hello`]: a SIM of Italy, a number from Thailand):
    /// persona mode opens that way instead of in the setting's language.
    pub local_hello: Option<crate::prompts::LocalHello>,
    /// The spoken variety of where the caller is, in the language the call
    /// opens in ([`crate::prompts::Dialect`]): the number's country, else the
    /// SIM's, else the owner's own country.
    pub dialect: Option<crate::prompts::Dialect>,
    /// The owner chose Cantonese for this call ([`cantonese_chosen`]): it opens
    /// and goes on in Cantonese (Hong Kong), the prompt says so and no prompt
    /// line sends it to Mandarin, and Cantonese is a speech-to-text hint.
    pub cantonese: bool,
}

/// Two plans set a session up the same way (a ring prewarm serves the call it
/// picks up): the same opening, hints and prompt language. Whether the number
/// is the SIM's own counts only with an opening in another language — only then
/// does the opening line say so (a hidden number and a local one are the same).
/// The region counts (its local rules are in the prompt); the SIM itself does not
/// (a ring that guessed the SIM from the language's region still serves the call).
impl PartialEq for CallLangPlan {
    fn eq(&self, other: &Self) -> bool {
        self.opening == other.opening
            && self.caller_stt == other.caller_stt
            && self.prompt_lang == other.prompt_lang
            && self.caller_other_stt == other.caller_other_stt
            && self.region == other.region
            && self.local_hello == other.local_hello
            && self.dialect == other.dialect
            && self.hk_alert == other.hk_alert
            && self.cantonese == other.cantonese
            && ((self.opening.is_none() && self.local_hello.is_none()) || self.sim_local == other.sim_local)
    }
}

impl Eq for CallLangPlan {}

/// Countries with more than one everyday language of their own: with no
/// language set for the SIM, the owner's setting language is the one there when
/// it is among them, not the country's first.
const SHARED_COUNTRIES: &[(&str, &[&str])] = &[
    ("be", &["nl", "fr", "de"]),
    ("ch", &["de", "fr", "it"]),
    ("lu", &["fr", "de", "lb"]),
    ("ca", &["en", "fr"]),
    ("fi", &["fi", "sv"]),
    ("ma", &["ar", "fr"]),
    ("dz", &["ar", "fr"]),
    ("tn", &["ar", "fr"]),
    ("mr", &["ar", "fr"]),
];

fn speaks_setting(country: &str, lang: crate::locale::Lang) -> bool {
    SHARED_COUNTRIES.iter().any(|(c, langs)| *c == country && langs.contains(&lang.code()))
}

/// Languages without a setting that people of a country hold their calls in beside its first one.
const OWN_TONGUES: &[(&str, &[&str])] = &[
    ("in", &["hi", "bn", "te", "mr", "ta", "gu", "kn", "ml", "pa", "or", "ur"]),
    ("lk", &["si", "ta"]),
    ("pk", &["ur", "pa", "sd", "ps"]),
    ("es", &["ca", "gl", "eu"]),
    ("il", &["he", "ar"]),
    ("za", &["af"]),
    ("ke", &["sw"]),
    ("ph", &["fil", "ceb"]),
];

/// The setting `lang` has no setting of its own ([`crate::locale::Lang::Ext`]) and is one people
/// of `country` speak at home: an errand of an owner there opens in it.
pub(crate) fn own_tongue(country: &str, lang: crate::locale::Lang) -> bool {
    matches!(lang, crate::locale::Lang::Ext(_)) && (speaks_setting(country, lang) || OWN_TONGUES.iter().any(|(c, langs)| *c == country && langs.contains(&lang.code())))
}

/// A call's languages, from the caller ID, the country of the SIM that took the
/// call (`sim`, ISO 3166 alpha-2; `None` = the phone app does not say), the
/// setting `language`, the owner's country calling code (`home_code`, digits:
/// `effective_country_code`) and the setting `sim_languages` (SIM country →
/// language code).
///
/// Opening: the number is read the way that SIM reads it
/// ([`crate::phone_region::normalize`]). From another country than the SIM's,
/// whose language the AI speaks ([`crate::locale::country_lang`]): that
/// language; whose country answers its own way ([`crate::prompts::local_hello`]:
/// Vietnam, Italy, Thailand…): that way, whatever the SIM's language. Otherwise
/// the SIM's main language (`sim_languages`), else
/// `language` when the SIM's country speaks it besides its first
/// ([`SHARED_COUNTRIES`]), else the language of the SIM's country (a Japanese
/// SIM opens in Japanese), else `language`. Chinese never switches between its two variants. SIM unknown: a
/// `+` number of another country than the owner's ([`opening_lang_for`], then
/// the country's own way of answering). A local number, a hidden one and a
/// `00` prefix stay on the setting.
///
/// Speech-to-text: a number of the owner's own country (or one whose country
/// speaks the setting's language) keeps the setting's language and English as
/// hints — auto-detect read a short 「喂？」 as Korean or German. Any other number
/// gets no hint: the language is detected. A number says little about what its
/// caller speaks (a Thai speaker on a US number came out as Chinese with
/// [en-US, zh-TW], and a closing "Thanks, bye." was lost).
pub fn call_lang_plan(
    caller_id: &str,
    sim: Option<&str>,
    lang: crate::locale::Lang,
    home_code: &str,
    sim_langs: &std::collections::BTreeMap<String, String>,
) -> CallLangPlan {
    let sims: std::collections::BTreeMap<String, crate::settings_store::SimLang> =
        sim_langs.iter().map(|(k, v)| (k.clone(), crate::settings_store::SimLang::main(v))).collect();
    call_lang_plan_for(caller_id, sim, lang, home_code, &sims)
}

/// [`call_lang_plan`] with each SIM's languages as the setting `sim_languages`
/// keeps them ([`crate::settings_store::SimLang`]): the main language and its
/// region, and second languages with theirs. A number from abroad whose country
/// is the region of one of the SIM's languages opens in that language, before
/// its country's; the main language's region sets the call's local ways. The
/// main and second languages, the number's country's, and the languages people
/// of the SIM's country or the number's country speak, are the call's base
/// languages ([`CallLangPlan::base_langs`]).
pub fn call_lang_plan_for(
    caller_id: &str,
    sim: Option<&str>,
    lang: crate::locale::Lang,
    home_code: &str,
    sim_langs: &std::collections::BTreeMap<String, crate::settings_store::SimLang>,
) -> CallLangPlan {
    call_lang_plan_chosen(caller_id, sim, lang, home_code, sim_langs, &Cantonese::default())
}

/// What makes a call speak Cantonese besides a SIM's own choice (setting
/// `sim_languages`, `speak`): the AI's voice (setting `gemini_voice_name`) and
/// the region picked for the setting `language` (`home_speak`).
#[derive(Debug, Clone, Default)]
pub struct Cantonese {
    pub voice: String,
    /// Setting `home_speak` is Cantonese.
    pub home: bool,
}

/// The owner chose Cantonese for a call on a SIM with these languages
/// (`sim_set`; none: no language of its own, or the SIM is not known), with
/// the setting `language` `lang` (2026-12-07, the owner: a Cantonese voice, or
/// the region "Hong Kong / Macau (Cantonese)"; another language's voice wins):
/// - a voice that speaks Cantonese natively: every SIM (in the calls held in
///   Chinese: [`call_lang_plan_chosen`]);
/// - the region on the SIM's row (its main language Traditional Chinese), or,
///   for a SIM with no main language of its own, the region of the setting
///   `language` (Traditional Chinese): unless the voice is one marked with another language. The
///   thirty older voices mark none and keep it.
///
/// A Hong Kong or Macau region or number alone is no choice: Mandarin.
pub fn cantonese_chosen(sim_set: Option<&crate::settings_store::SimLang>, lang: crate::locale::Lang, choice: &Cantonese) -> bool {
    if crate::region_voices::speaks_cantonese(&choice.voice) {
        return true;
    }
    let by_region = match sim_set.filter(|s| s.lang().is_some()) {
        Some(s) => s.speaks_cantonese(),
        None => choice.home && lang == crate::locale::Lang::ZhTw,
    };
    by_region && !crate::region_voices::speaks_other_language(&choice.voice)
}

/// Languages people of `country` speak that Gemini Live supports and that the
/// translations carry to the call stage ([`crate::country_profile::speaks`],
/// [`crate::locales_store::stage`]). Chinese is checked in both variants (`cmn`
/// parses as Traditional only). A language with no setting yet is left out.
fn spoken_in(country: &str) -> Vec<crate::locale::Lang> {
    use crate::locale::Lang;
    let Some(region) = crate::country_profile::Region::of_country(country) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut add = |l: Lang| {
        if out.contains(&l) {
            return;
        }
        if crate::country_profile::speaks(region, l) && crate::locales_store::stage(l) >= crate::locales_store::Stage::Call {
            out.push(l);
        }
    };
    for code in bageo_packs::data::OFFICIAL_LANGS {
        if let Some(l) = Lang::parse_any(code) {
            add(l);
        }
    }
    add(Lang::ZhTw);
    add(Lang::ZhCn);
    out
}

/// Countries where people pick up in one of several languages, whatever the packs
/// have for them: what a call there may hear, and what the AI may say.
const MANY_LANGUAGES: &[(&str, &[&str])] = &[
    ("za", &["en", "af"]),
    ("na", &["en", "af"]),
    ("in", &["en", "hi", "bn", "te", "mr", "ta", "gu", "kn", "ml", "pa", "or", "ur"]),
    ("pk", &["ur", "en", "pa", "sd", "ps"]),
    ("lk", &["si", "ta", "en"]),
    ("np", &["ne", "hi", "en"]),
    ("ph", &["fil", "en", "ceb"]),
    ("sg", &["en", "zh-TW", "ms", "ta"]),
    ("my", &["ms", "en", "zh-TW", "ta"]),
    ("bn", &["ms", "en", "zh-TW"]),
    ("hk", &["zh-TW", "en"]),
    ("mo", &["zh-TW", "en", "pt"]),
    ("ke", &["sw", "en"]),
    ("tz", &["sw", "en"]),
    ("ug", &["en", "sw"]),
    ("ma", &["ar", "fr"]),
    ("dz", &["ar", "fr"]),
    ("tn", &["ar", "fr"]),
    ("lb", &["ar", "fr", "en"]),
    ("ae", &["ar", "en", "hi", "ur"]),
    ("il", &["he", "ar", "en", "ru"]),
    ("ch", &["de", "fr", "it"]),
    ("be", &["nl", "fr", "de"]),
    ("lu", &["fr", "de", "pt"]),
    ("es", &["es", "ca", "gl", "eu"]),
    ("ca", &["en", "fr"]),
    ("fi", &["fi", "sv"]),
];

/// What people speak in `country`: [`spoken_in`] and [`MANY_LANGUAGES`].
fn there_langs(country: &str) -> Vec<crate::locale::Lang> {
    let mut out = spoken_in(country);
    let more = MANY_LANGUAGES.iter().filter(|(c, _)| *c == country).flat_map(|(_, l)| l.iter());
    for l in more.filter_map(|c| crate::locale::Lang::parse_any(c)) {
        if !out.contains(&l) && (l.is_core() || crate::locales_store::stage(l) >= crate::locales_store::Stage::Call) {
            out.push(l);
        }
    }
    out
}

/// [`call_lang_plan_for`], and Cantonese when the owner chose it
/// ([`cantonese_chosen`]) for a call that would otherwise be held in Mandarin:
/// Cantonese takes the place of Chinese only. A call that opens in Japanese,
/// English or a local way of answering stays so, whether the number's country
/// or the SIM's (a Japanese number on any SIM, a local number on a Japanese or
/// US SIM, a Thai one the Thai way); with an English setting and no Chinese for
/// the SIM, a local call stays English.
pub fn call_lang_plan_chosen(
    caller_id: &str,
    sim: Option<&str>,
    lang: crate::locale::Lang,
    home_code: &str,
    sim_langs: &std::collections::BTreeMap<String, crate::settings_store::SimLang>,
    choice: &Cantonese,
) -> CallLangPlan {
    let home = crate::phone_region::country_of_code(home_code);
    let number = crate::phone_region::normalize(caller_id, sim.map(str::trim).filter(|s| !s.is_empty()).or(home));
    plan_for_number(caller_id, sim, lang, home_code, sim_langs, choice, number.as_ref(), true)
}

/// Use one reading of the destination for the SIM's explicit choices, the
/// opening and all the speech hints, including when no SIM is reported.
pub(crate) fn plan_for_number(
    caller_id: &str,
    sim: Option<&str>,
    lang: crate::locale::Lang,
    home_code: &str,
    sim_langs: &std::collections::BTreeMap<String, crate::settings_store::SimLang>,
    choice: &Cantonese,
    number: Option<&crate::phone_region::CallerNumber>,
    // False for an errand: the shop's country keeps its first language.
    incoming: bool,
) -> CallLangPlan {
    use crate::locale::{country_lang, Lang};
    let at_call = |code: &str| crate::locales_store::lang_at(code, crate::locales_store::Stage::Call);
    let sim = sim
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let sim = sim.as_deref();
    let home = crate::phone_region::country_of_code(home_code);
    let foreign = || no_sim_foreign_country(caller_id, home_code, number);
    let sim_set = sim.and_then(|s| sim_langs.get(s));
    // The main language the owner set for this SIM's country.
    let sim_lang = sim_set.and_then(|s| s.lang()).map(at_call);
    // The country whose local ways the owner set for it.
    let sim_region = sim_set.and_then(|s| s.region());
    // Its second languages, with the country whose numbers open in each.
    let sim_more: Vec<(Lang, &str)> =
        sim_set.map(|s| s.more.iter().map(|m| (at_call(&m.lang), m.region.as_str())).collect()).unwrap_or_default();
    // For the opening only: with no language set for the SIM, its country's.
    // The prompt stays in the setting's language (`prompt_lang` below).
    let sim_main = sim_lang.or_else(|| sim.and_then(country_lang));
    // A number from abroad whose country is the region of one of the SIM's
    // languages (a second language's, or the main one's): that language.
    let set_for_number = match (sim, number) {
        (Some(sim), Some(n)) if n.country != sim => sim_more
            .iter()
            .find(|(_, r)| *r == n.country)
            .map(|(l, _)| *l)
            .or_else(|| sim_main.filter(|_| sim_region == Some(n.country))),
        _ => None,
    };
    // A number from another country than the SIM's that answers its own way (a
    // Vietnamese number on a French SIM): it opens that way, as a Japanese number
    // opens in Japanese on any SIM. The SIM's language would be neither the
    // caller's nor, often, the owner's.
    let caller_hello = match (sim, number) {
        (Some(sim), Some(n)) if n.country != sim && set_for_number.is_none() && country_lang(n.country).is_none() => {
            crate::prompts::local_hello(n.country)
        }
        _ => None,
    };
    let own = incoming && sim_lang.is_none() && sim.is_some_and(|s| speaks_setting(s, lang));
    let opening = match sim {
        Some(_) if caller_hello.is_some() => None,
        Some(sim) => {
            let main = sim_main.filter(|l| !own && !(l.is_zh() && lang.is_zh())).unwrap_or(lang);
            let caller = set_for_number
                .or_else(|| number.filter(|n| n.country != sim).and_then(|n| country_lang(n.country)))
                .filter(|l| !(l.is_zh() && main.is_zh()));
            Some(caller.unwrap_or(main)).filter(|l| *l != lang)
        }
        None => foreign().and_then(country_lang).filter(|l| *l != lang && !(l.is_zh() && lang.is_zh())),
    };
    // The languages the call moves between on one clear sentence of the
    // caller's, besides its opening's and its prompt's: the SIM's main language
    // (the owner's, else its country's) and second languages, the number's
    // country's, and the languages people of either country speak when Gemini
    // Live supports them and the translations reach the call stage (Malay on a
    // Malaysian number, Hindi on an Indian SIM). The opening itself is unchanged.
    let mut base_langs: Vec<Lang> = sim_main.into_iter().chain(sim_more.iter().map(|(l, _)| *l)).collect();
    base_langs.extend(number.and_then(|n| country_lang(n.country)));
    for country in sim.iter().copied().chain(number.map(|n| n.country)) {
        for l in spoken_in(country) {
            if !base_langs.contains(&l) {
                base_langs.push(l);
            }
        }
    }
    // A country whose language the AI has no setting for (Italy, Thailand…): its
    // way of answering, not the setting's language. A number from another country
    // than the SIM's counts first, as for an opening language; a local or hidden
    // one takes the SIM's country, unless the owner set a language for that SIM.
    let local_hello = match sim {
        Some(_) if caller_hello.is_some() => caller_hello,
        Some(sim) if opening.is_none() => {
            match number.map(|n| n.country).filter(|c| *c != sim) {
                Some(c) if country_lang(c).is_some() => None,
                Some(c) => crate::prompts::local_hello(c),
                None if sim_main.is_none() && !own => crate::prompts::local_hello(sim),
                None => None,
            }
        }
        // SIM unknown: a + number of another country, with no language of the
        // AI's, opens the local way — the same as when the SIM is the owner's
        // country. Local, hidden and `00` numbers do not.
        None if opening.is_none() => foreign()
            .filter(|c| country_lang(c).is_none())
            .and_then(crate::prompts::local_hello),
        _ => None,
    };
    // Cantonese takes the place of Chinese only: of a call that would be held in
    // Mandarin without it (its opening, else the setting's language), never of
    // one held in Japanese, English or a local way of answering, whatever made
    // it so (the number's country, the SIM's language or its country's).
    let cantonese = local_hello.is_none() && opening.unwrap_or(lang).is_zh() && cantonese_chosen(sim_set, lang, choice);
    // What the caller most likely speaks: the SIM's main language for a number of
    // the SIM's own country, else the language of the number's country.
    let caller_lang = number.and_then(|n| match sim_lang {
        Some(l) if sim == Some(n.country) => Some(l),
        _ => set_for_number.or_else(|| country_lang(n.country)),
    });
    let abroad = match (number, home.or(sim)) {
        (Some(n), Some(own)) => n.country != own,
        _ => false,
    };
    // When a SIM is explicitly assigned a language in `sim_languages` that does
    // not belong to that SIM's country (e.g. a US roaming/eSIM card set to
    // `zh-TW`), use that language's region instead of the SIM's country so the
    // call's speaking style and local habits match the language configured for it.
    // A region the owner set for the SIM's main language wins. A language people
    // of the SIM's region speak (the pack has the region in it, or it is the
    // region's main language: English on a Malaysian SIM, French on a Swiss one)
    // keeps the SIM's region. Chinese goes by the places where it is spoken, as before.
    let sim_speaks =
        |s: &str, l: Lang| !l.is_zh() && crate::country_profile::Region::of_country(s).is_some_and(|r| crate::country_profile::speaks(r, l));
    let region_sim = match (sim, sim_lang) {
        _ if sim_region.is_some() => sim_region,
        (Some(s), Some(sl)) if sim_speaks(s, sl) => sim,
        (Some(s), Some(sl))
            if (sl.is_zh() && !bageo_packs::data::DIALECT_COUNTRIES.contains(&s))
                || (!sl.is_zh()
                    && country_lang(s) != Some(sl)
                    && !(s == "ca" && sl == Lang::Fr)) =>
        {
            None
        }
        (Some(_), None) if crate::locale::active().home_country.is_some() => None,
        _ => sim,
    };
    let region = crate::country_profile::resolve(region_sim, sim_lang.unwrap_or(lang));
    // The setting's language heard the way the call's region writes it on Gemini
    // Live's list (English in India, Spanish as es-US), and English.
    let usual = || {
        let own = crate::country_profile::stt_in(region, lang);
        let mut codes = vec![own];
        codes.extend(stt_codes(&[Lang::En]).into_iter().filter(|c| *c != own));
        codes
    };
    let caller_stt = match caller_lang {
        _ if !abroad => Some(usual()),
        Some(l) if l == lang || (l.is_zh() && lang.is_zh()) => Some(usual()),
        _ => None,
    };
    let sim_local = match (sim, number) {
        (Some(s), Some(n)) => Some(n.country == s),
        _ => None,
    };
    let prompt_lang = sim_lang.filter(|l| sim_local == Some(true) && *l != lang);
    let caller_other_stt = number
        .filter(|n| country_lang(n.country).is_none())
        .and_then(|n| other_lang_stt_of_country(n.country));
    // The spoken variety of where the caller is (the number's country, else the
    // SIM's, else the owner's own country) in the language the call opens in.
    // Countries only: a region can hold several (Sudan is in Egypt's,
    // Liechtenstein in Switzerland's).
    let open_code = match (opening, local_hello.as_ref()) {
        (Some(l), _) => l.code(),
        (None, Some(h)) => h.code.as_str(),
        (None, None) => prompt_lang.unwrap_or(lang).code(),
    };
    let home_country = crate::locale::active().home_country.clone();
    let dialect = number
        .map(|n| n.country)
        .or(sim)
        .or(home_country.as_deref())
        .or(home)
        .and_then(|place| crate::prompts::Dialect::of(place, open_code));
    CallLangPlan {
        opening,
        caller_stt,
        sim_local,
        prompt_lang,
        sim_lang,
        base_langs,
        there_langs: number.map(|n| n.country).or(sim).map(there_langs).unwrap_or_default(),
        hk_alert: sim == Some("hk") && shown_with_plus_852(caller_id),
        caller_other_stt,
        sim_country: sim.map(str::to_string),
        region,
        local_hello,
        dialect,
        cantonese: false,
    }
    .speaking_cantonese(cantonese, lang, sim_lang)
}

/// Speech-to-text code of Cantonese (Hong Kong) on Gemini Live's list.
pub const CANTONESE_STT: &str = "yue-HK";

impl CallLangPlan {
    /// The plan with Cantonese when `on`: held in Chinese (`setting`'s
    /// Chinese, else the SIM's `sim_lang` when Chinese, else Traditional), no
    /// local way of answering, and Cantonese the first hint for the caller's
    /// speech when the caller's language is hinted at all.
    pub fn speaking_cantonese(mut self, on: bool, setting: crate::locale::Lang, sim_lang: Option<crate::locale::Lang>) -> Self {
        if !on {
            return self;
        }
        let zh = if setting.is_zh() { setting } else { sim_lang.filter(|l| l.is_zh()).unwrap_or(crate::locale::Lang::ZhTw) };
        self.opening = Some(zh).filter(|l| *l != setting);
        self.local_hello = None;
        if let Some(codes) = self.caller_stt.as_mut() {
            codes.retain(|c| *c != CANTONESE_STT);
            codes.insert(0, CANTONESE_STT);
        }
        self.dialect = None;
        self.cantonese = true;
        self
    }
}

/// Speech-to-text codes of languages the AI has no setting for but answers a
/// caller in, written in a script of their own: Thai, Russian, Arabic, Hindi,
/// Bengali, Tamil, Telugu, Hebrew (Gemini Live lists it as `he`).
const OTHER_LANG_STT: [&str; 8] = ["th-TH", "ru-RU", "ar-EG", "hi-IN", "bn-BD", "ta-IN", "te-IN", "he"];

fn has_ukrainian_letters(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'і' | 'ї' | 'є' | 'ґ' | 'І' | 'Ї' | 'Є' | 'Ґ'))
}

fn arabic_script_stt(text: &str) -> &'static str {
    let (mut ur_only, mut fa_letters, mut ar_only) = (0usize, 0usize, 0usize);
    for c in text.chars() {
        match c {
            // Urdu retroflexes, noon ghunna, bari ye, do-chashmi he.
            'ٹ' | 'ڈ' | 'ڑ' | 'ں' | 'ے' | 'ھ' => ur_only += 1,
            // Pashto-specific letters keep generic Arabic fallback unless Pashto is added.
            'ښ' | 'ږ' | 'څ' | 'ځ' | 'ډ' | 'ټ' | 'ړ' | 'ڼ' => return "ar-EG",
            // Persian-distinctive letters (shared by Urdu, absent from standard Arabic).
            'پ' | 'چ' | 'ژ' | 'گ' | 'ک' | 'ی' => fa_letters += 1,
            // Arabic taa marbuta & alef maksura (not used in Persian/Urdu).
            'ة' | 'ى' => ar_only += 1,
            _ => {}
        }
    }
    if ur_only >= 1 && ar_only == 0 {
        return "ur-PK";
    }
    if fa_letters >= 2 && ar_only == 0 {
        return "fa-IR";
    }
    "ar-EG"
}

/// The speech-to-text code of a country's main language when the AI has no
/// setting for it (ISO 3166 alpha-2, any case); None for any other country.
pub fn other_lang_stt_of_country(iso: &str) -> Option<&'static str> {
    crate::country_profile::stt_of_country(iso)
}

/// Which non-Latin script language `text` is written in, by its letters:
/// Thai, Cyrillic (Ukrainian or Russian), Arabic, Devanagari (Hindi), Bengali,
/// Tamil, Telugu or Hebrew — the one with the most letters and at least
/// [`OTHER_SCRIPT_MIN_LETTERS`] of them (one stray word of a speech-to-text slip,
/// 「सात」 for 「七」, is not enough). None for anything else.
pub fn other_script_lang(text: &str) -> Option<&'static str> {
    let mut counts = [0usize; 8];
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        let i = match c {
            '\u{0E00}'..='\u{0E7F}' => 0,
            '\u{0400}'..='\u{04FF}' => 1,
            '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' => 2,
            '\u{0900}'..='\u{097F}' => 3,
            '\u{0980}'..='\u{09FF}' => 4,
            '\u{0B80}'..='\u{0BFF}' => 5,
            '\u{0C00}'..='\u{0C7F}' => 6,
            '\u{0590}'..='\u{05FF}' | '\u{FB1D}'..='\u{FB4F}' => 7,
            _ => continue,
        };
        counts[i] += 1;
    }
    let (i, n) = counts.iter().copied().enumerate().max_by_key(|&(_, n)| n)?;
    if n < OTHER_SCRIPT_MIN_LETTERS {
        return None;
    }
    if i == 1 && has_ukrainian_letters(text) {
        return Some("uk-UA");
    }
    if i == 2 {
        return Some(arabic_script_stt(text));
    }
    Some(OTHER_LANG_STT[i])
}

/// Fewest letters of one script for [`other_script_lang`].
const OTHER_SCRIPT_MIN_LETTERS: usize = 6;

/// The call was held in a language the AI has no setting for: its dialogue
/// tells no language of the nine ([`dialogue_lang`] is None) and is either written
/// in Latin letters of a language without a setting (Italian, Turkish…,
/// [`crate::urgency::unlisted_language`]) or in Thai, Cyrillic, Arabic or
/// Devanagari ([`other_script_lang`]).
pub(crate) fn dialogue_in_other_language(dialogue: &str, owner: crate::locale::Lang) -> bool {
    match dialogue_verdict(dialogue, owner) {
        DialogueVerdict::Lang(_) => false,
        DialogueVerdict::Unlisted => true,
        DialogueVerdict::Unknown => other_script_lang(dialogue).is_some(),
    }
}

/// Speech-to-text codes of `langs`, in order, each once.
pub(super) fn stt_codes(langs: &[crate::locale::Lang]) -> Vec<&'static str> {
    let mut codes: Vec<&'static str> = Vec::new();
    for l in langs {
        let code = crate::locale::phrases(*l).stt;
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes
}

/// The languages of an AI call-back: the one spoken on the call it answers
/// (`spoken`, [`dialogue_lang`]) for the AI, and with English for the callee's
/// speech-to-text — whatever the number or the SIM would suggest (a caller who
/// spoke Chinese from a US number was called back in English).
pub fn callback_lang_plan(spoken: crate::locale::Lang, setting: crate::locale::Lang) -> CallLangPlan {
    CallLangPlan {
        opening: Some(spoken).filter(|l| *l != setting),
        caller_stt: Some(stt_codes(&[spoken, crate::locale::Lang::En])),
        ..Default::default()
    }
}

/// The language a call starts held in and its base languages
/// ([`crate::lang_lock::CallLanguage`]): the opening's (`opening`, else the
/// prompt's), the prompt's (`prompt`), the SIM's main language (setting
/// `sim_languages`, else its country's), its second languages and the number's
/// country's ([`CallLangPlan::base_langs`]), and a local way of answering's when the
/// call opened that way (persona mode, [`CallLangPlan::local_hello`]). The call
/// leaves them only when it follows the caller into their language: a call that
/// came in whose prompt has the note (setting `reply_in_caller_language`), and
/// every call the phone dials ([`session_prompt`] gives those the note).
pub(super) fn call_language_for(
    plan: &CallLangPlan,
    opening: Option<crate::locale::Lang>,
    prompt: crate::locale::Lang,
    persona: bool,
    outbound: Outbound,
    system_prompt: &str,
) -> crate::lang_lock::CallLanguage {
    use crate::locale::Lang;
    let local = plan
        .local_hello
        .as_ref()
        .filter(|_| persona && opening.is_none())
        .and_then(|h| Lang::parse_any(&h.code));
    // A language without a setting that the translations do not carry to calls
    // is read as one without a setting.
    let local_lang = local.filter(|l| {
        !matches!(l, Lang::Ext(_)) || crate::locales_store::stage(*l) >= crate::locales_store::Stage::Call
    });
    let follows = outbound != Outbound::Incoming || crate::prompts::has_caller_language_note(system_prompt);
    // The language of the caller's country the AI has no setting for (Hindi on a
    // number from India, whose way of answering is English): a base one too.
    let caller_other = plan
        .caller_other_stt
        .and_then(Lang::parse_any)
        .filter(|l| !matches!(l, Lang::Ext(_)) || crate::locales_store::stage(*l) >= crate::locales_store::Stage::Call);
    // A call opened the local way is held in that way's language from the start.
    crate::lang_lock::CallLanguage::new(opening.or(local_lang).unwrap_or(prompt), prompt)
        .with_base(
            std::iter::once(plan.sim_lang.unwrap_or(prompt))
                .chain(plan.base_langs.iter().copied())
                .chain(local_lang)
                .chain(caller_other),
            local.is_some() && local_lang.is_none(),
        )
        .spoken_there(plan.there_langs.iter().copied())
        .following_others(follows)
}

/// The caller's turn can tell the call's language: not when it held only the
/// carrier's recorded warning (`carrier_only`: its words), nor when all its
/// voice came within the warning's span (`prompt_until`, `last_voice`): a
/// foreign caller's speech hints can turn the warning into other words
/// (「Sí.」, 「Oi.」).
pub(super) fn turn_tells_language(
    carrier_only: bool,
    prompt_until: Option<tokio::time::Instant>,
    last_voice: Option<tokio::time::Instant>,
) -> bool {
    !carrier_only && !prompt_until.is_some_and(|until| last_voice.is_some_and(|t| t <= until))
}

/// The call can hear a carrier's recorded warning, so its prompt keeps the note
/// on it ([`carrier_warns`]): on a Taiwan SIM a number from abroad or a hidden
/// one, on a Korean SIM a number from abroad, on a Hong Kong SIM a number shown
/// with "+852". SIM not known (older app): as
/// before, only when the setting's language is Traditional Chinese (`zh_tw`, a
/// Taiwan SIM assumed).
pub(super) fn carrier_note_due(plan: &CallLangPlan, zh_tw: bool) -> bool {
    match plan.sim_country.as_deref() {
        Some("tw") => plan.sim_local != Some(true),
        Some("kr") => plan.sim_local == Some(false),
        Some("hk") => plan.hk_alert,
        Some(_) => false,
        None => zh_tw,
    }
}
