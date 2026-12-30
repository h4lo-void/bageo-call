// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Where a call is, and the local part of its prompt: where couriers leave
//! parcels, times and numbers said the local way, the local scams, the local
//! ways of talking and the talk-style slider (scenario plan, module 6; plan A2).
//! A region never limits the languages a call may speak: the caller is
//! followed into any language Gemini Live supports ([crate::prompts]).
//!
//! The regions come from the local data pack ([crate::packs_store]); this
//! module only decides which one a call gets and puts its fields into fixed
//! places. The hard lines stay in the prompts, never in the data.
//!
//! Decided from memory before the call is picked up (the ring prewarm has the
//! SIM): a table lookup, no I/O. Instructions are in the prompt's own
//! instruction language: Chinese for the two Chinese settings, English for the
//! others (as every other part of those prompts, [crate::prompts]); local words
//! stay in the local script.

use bageo_packs::{Hello, MultilangEntry, RegionData, Text};

use crate::locale::Lang;
use crate::packs_store;
use crate::prompts::LocalHello;

/// The longest region code of a pack (`bageo_packs::check::MAX_CODE`).
const MAX_CODE: usize = 24;

/// One region of the local data pack, by its code: its data is read from the
/// region table the code runs on ([packs_store::current]: the call's own
/// inside a call), so a region kept by a call reads the table the call
/// started with. Two regions are the same when their codes are.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Region {
    code: [u8; MAX_CODE],
    len: u8,
}

impl std::fmt::Debug for Region {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl Region {
    fn new(code: &str) -> Option<Region> {
        let b = code.as_bytes();
        if b.is_empty() || b.len() > MAX_CODE {
            return None;
        }
        let mut c = [0u8; MAX_CODE];
        c[..b.len()].copy_from_slice(b);
        Some(Region { code: c, len: b.len() as u8 })
    }

    /// The region's code in the pack (tw, hk-mo, latam…).
    pub fn code(&self) -> &str {
        std::str::from_utf8(&self.code[..usize::from(self.len)]).unwrap_or_default()
    }

    /// The region with this code in the pack in use.
    pub fn of_code(code: &str) -> Option<Region> {
        let code = code.trim().to_ascii_lowercase();
        packs_store::current().region(&code).and_then(|r| Region::new(&r.code))
    }

    /// The region of a country (ISO 3166 alpha-2, any case); a country the pack
    /// does not list gets its default region. None for something that is not a
    /// country code.
    pub fn of_country(iso: &str) -> Option<Region> {
        let iso = iso.trim().to_ascii_lowercase();
        if !bageo_packs::data::is_country(&iso) {
            return None;
        }
        let t = packs_store::current();
        t.region_of_country(&iso).or_else(|| t.region("default")).and_then(|r| Region::new(&r.code))
    }

    /// `f` of the region's data in the table in use; `none` when that table
    /// has no such region (one published since the region was looked up).
    fn with<T>(self, none: T, f: impl FnOnce(&RegionData) -> T) -> T {
        match packs_store::current().region(self.code()) {
            Some(d) => f(d),
            None => none,
        }
    }
}

/// Every region of the pack in use.
pub fn all() -> Vec<Region> {
    packs_store::current().regions.values().filter_map(|r| Region::new(&r.code)).collect()
}

/// The country a language setting stands for when nothing else says where the call is.
pub fn lang_default_country(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhTw => "tw",
        Lang::ZhCn => "cn",
        Lang::En => "us",
        Lang::Ext(e) => e.country(),
        Lang::Ja => "jp",
        Lang::Ko => "kr",
        Lang::Es => "mx",
        Lang::Fr => "fr",
        Lang::De => "de",
        Lang::Pt => "br",
    }
}

/// Whether `region` is the place `lang`'s built-in prompts are written for (the
/// region of [lang_default_country]: Taiwan for Traditional Chinese, the
/// mainland for Simplified, the US for English…), or the generic one. Anywhere
/// else, the prompts' own wording is not how people there speak
/// ([crate::prompts::scope_to_region]).
pub fn is_home(region: Region, lang: Lang) -> bool {
    region.code() == "default" || Region::of_country(lang_default_country(lang)).is_none_or(|home| home == region)
}

/// How people in `region` answer the phone in `lang`, when the pack says so:
/// the region's entry for that language, else the region's own opening when
/// its language is `lang`.
pub fn hello_in(region: Region, lang: Lang) -> Option<String> {
    let key = bageo_packs::check::lang_key;
    lang_hello(region, lang)
        .or_else(|| region.with(None, |d| d.hello.clone().filter(|_| key(&d.lang) == key(lang.code()))))
        .map(|h| h.hello.trim().to_string())
        .filter(|h| !h.is_empty())
}

/// The region's main language code.
fn main_lang(region: Region) -> String {
    region.with(String::new(), |d| d.lang.clone())
}

/// Whether people in `region` speak `lang` as one of its languages the pack
/// covers: its own entry for that language, or its main language. Never the
/// generic region.
pub fn speaks(region: Region, lang: Lang) -> bool {
    let key = bageo_packs::check::lang_key;
    region.code() != "default" && (has_lang_override(region, lang) || key(&main_lang(region)) == key(lang.code()))
}

/// A code of Gemini Live's list, as the list holds it.
fn official(code: &str) -> Option<&'static str> {
    bageo_packs::data::OFFICIAL_LANGS.iter().copied().find(|c| *c == code)
}

/// The speech-to-text code for `lang` in `region`: the region's own code for
/// its main language when that is `lang` and on Gemini Live's list (English in
/// India en-IN, European Portuguese in Portugal pt-PT, Spanish anywhere es-US),
/// else the language's ([crate::locale::phrases]).
/// Chinese keeps its own codes: they set the script the words come back in.
pub fn stt_in(region: Option<Region>, lang: Lang) -> &'static str {
    let own = crate::locale::phrases(lang).stt;
    if lang.is_zh() {
        return own;
    }
    if lang == Lang::Pt && region.is_some_and(|r| r.code() == "pt") {
        return "pt-PT";
    }
    let key = bageo_packs::check::lang_key;
    region
        .filter(|r| r.code() != "default")
        .and_then(|r| official(&main_lang(r)))
        .filter(|code| key(code) == key(lang.code()))
        .unwrap_or(own)
}

/// A call's region ([resolve_with]) with the owner's home country from the settings.
pub fn resolve(sim: Option<&str>, lang: Lang) -> Option<Region> {
    let home = crate::locale::active().home_country;
    resolve_with(sim, home.as_deref(), lang)
}

/// A call's region: the country of the SIM that took it; when the SIM does not
/// say, the owner's home country; else the language setting's country.
pub fn resolve_with(sim: Option<&str>, home: Option<&str>, lang: Lang) -> Option<Region> {
    let given = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    match (given(sim), given(home)) {
        (Some(s), _) | (None, Some(s)) => Region::of_country(&s),
        (None, None) => Region::of_country(lang_default_country(lang)),
    }
}

/// Regions where callers may speak a Chinese dialect (Taiwanese / Hokkien,
/// Hakka, Cantonese): the AI answers Taiwanese and Hakka in Mandarin and
/// follows a caller speaking whole sentences in Cantonese into it
/// ([crate::prompts::scope_to_region]).
pub fn chinese_dialects_heard(region: Region) -> bool {
    region.with(false, |d| d.chinese_dialects)
}

/// The kinds of local rule a region has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Where couriers leave a parcel: the console shows it, no prompt has it.
    #[cfg(test)]
    Delivery,
    /// Times and numbers said the local way, to read back.
    Readback,
    /// Scams of the place, as the institutions they claim to be.
    Fraud,
}

/// A text of the pack in the instruction language of lang's prompts.
fn pick(t: &Text, lang: Lang) -> String {
    match lang {
        Lang::ZhTw => t.zh.clone(),
        Lang::ZhCn => crate::zh_convert::to_cn(&t.zh),
        _ => t.en.clone(),
    }
}

/// The headings of a region's parts in one instruction language, and how its
/// rules are joined. Kept short: every character is in every call's prompt
/// ([bageo_packs::check::PROMPT_SUM_MAX] is worked out with them).
struct Heads {
    local: &'static str,
    ways: &'static str,
    style: &'static str,
    stall: &'static str,
    sep: &'static str,
    end: &'static str,
    /// Where parcels go, when the prompt does not have it from the owner ([block]).
    parcel: &'static str,
    /// Leads the fillers after the style cell: they are an option, never a line to say.
    phrases: &'static str,
    /// Between two fillers (bageo_packs::check::PHRASE_SEP_CHARS).
    psep: &'static str,
    /// Closes the style cell when it does not end a sentence yet.
    stop: &'static str,
}

const HEADS_EN: Heads =
    Heads { local: "[Local] ", ways: "[Local ways] ", style: "[Talk style] ", stall: "[Local snags] ", sep: "; ", end: ".", parcel: "Parcels: name no place the owner didn't write; note it", phrases: " Occasional fillers (never every line): ", psep: " / ", stop: "." };
const HEADS_TW: Heads = Heads { local: "【當地】", ways: "【當地習慣】", style: "【講話風格】", stall: "【當地狀況】", sep: "；", end: "。", parcel: "包裹：主人沒寫放哪就別提，記下來", phrases: "可偶爾穿插的口頭禪（別句句都用）：", psep: "／", stop: "。" };
const HEADS_CN: Heads = Heads { local: "【当地】", ways: "【当地习惯】", style: "【讲话风格】", stall: "【当地状况】", sep: "；", end: "。", parcel: "包裹：主人没写放哪就别提，记下来", phrases: "可偶尔穿插的口头禅（别句句都用）：", psep: "／", stop: "。" };

fn heads(lang: Lang) -> &'static Heads {
    match lang {
        Lang::ZhTw => &HEADS_TW,
        Lang::ZhCn => &HEADS_CN,
        _ => &HEADS_EN,
    }
}

/// Most characters a normal call's region part adds besides the pack's texts:
/// three line breaks, the three headings, two joins and the full stop, and the
/// fillers' lead-in and the stop that closes the style cell before them.
#[cfg(test)]
pub fn prompt_overhead(lang: Lang) -> usize {
    let h = heads(lang);
    let n = |s: &str| s.chars().count();
    3 + n(h.local) + n(h.ways) + n(h.style) + 2 * n(h.sep) + n(h.end) + n(h.phrases) + n(h.stop)
}

/// The same for the stalling prompt's region part ([stall_block]: the scams and the snags).
#[cfg(test)]
pub fn stall_overhead(lang: Lang) -> usize {
    let h = heads(lang);
    let n = |s: &str| s.chars().count();
    2 + n(h.local) + n(h.stall) + n(h.end)
}

/// One local fact of a region (how things are done there, said as background,
/// never as an order or a line) in the instruction language of lang's prompts,
/// without the paragraph's heading.
pub fn line(region: Region, kind: Kind, lang: Lang) -> Option<String> {
    region.with(None, |d| {
        let t = match kind {
            #[cfg(test)]
            Kind::Delivery => Some(&d.delivery),
            Kind::Readback => d.readback.as_ref(),
            Kind::Fraud => Some(&d.fraud),
        }?;
        Some(pick(t, lang)).filter(|s| !s.trim().is_empty())
    })
}

/// The region's paragraph for a prompt in lang ("【當地】…" / "[Local] …"), led
/// by a line break; empty when the region has no rule. skip_delivery: the
/// prompt says where parcels go already.
///
/// The places couriers use there ([Kind::Delivery]) are not in it: whatever the
/// rules said, the AI offered the caller one of them for the owner's parcel.
pub fn block(region: Region, lang: Lang, skip_delivery: bool) -> String {
    let mut lines: Vec<String> = [Kind::Readback, Kind::Fraud]
        .iter()
        .filter_map(|k| line(region, *k, lang))
        .map(|l| l.trim_end_matches(['。', '.', ';', '；']).to_string())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let h = heads(lang);
    if !skip_delivery {
        lines.insert(0, h.parcel.to_string());
    }
    format!("\n{}{}{}", h.local, lines.join(h.sep), h.end)
}

/// A word of the region's delivery rule, in the instruction language of lang:
/// a prompt that has it says where parcels go already (the Taiwan prompt's
/// 「管理室」).
pub fn delivery_key(region: Region, lang: Lang) -> Option<String> {
    region.with(None, |d| {
        let k = d.delivery_key.as_ref()?;
        if lang.is_zh() { k.zh.as_deref() } else { k.en.as_deref() }.filter(|s| !s.is_empty()).map(str::to_string)
    })
}

/// The regional identity and speaking-style sentence placed right at the front
/// of a call's prompt (`【你是誰】` / `[Who you are] `): tells the model where
/// it is from and to use that place's speaking style and accent. Empty for the
/// generic fallback region (`default`). Where callers may speak a Chinese
/// dialect ([chinese_dialects_heard]), the Chinese sentence says in the same
/// breath that the speaking is Mandarin and no dialect is started on: the
/// local accent is wanted, the dialect is not, and the two must not pull apart
/// (a caller speaking Cantonese is still followed: [crate::prompts::dialect_note]).
pub fn identity_line(region: Region, lang: Lang) -> String {
    if region.code() == "default" {
        return String::new();
    }
    let Some(name) = region.with(None, |d| Some(d.name.clone())) else { return String::new() };
    if lang.is_zh() {
        let place = name.zh.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&name.en);
        let multi = place.contains('、')
            || place.contains('與')
            || place.ends_with('區')
            || place.ends_with('家');
        identity_text(place, multi, chinese_dialects_heard(region), !is_home(region, lang), lang)
    } else {
        let place = name.en.trim();
        if place.is_empty() {
            String::new()
        } else {
            identity_text(place, false, false, !is_home(region, lang), lang)
        }
    }
}

/// What the Chinese [identity_line] of a place where callers may speak a
/// Chinese dialect says about speaking Mandarin (Traditional; the Simplified
/// line is converted). A call in Cantonese leaves it out
/// ([crate::prompts::with_cantonese]).
pub(crate) const MANDARIN_CLAUSE: &str = "，講普通話、不主動講方言";

/// [identity_line] for a place's name: in Chinese, `multi` names several
/// places (「…當地人」), `dialects` adds that the speaking is Mandarin. `away`:
/// the place is not the one `lang`'s prompts are written for ([is_home]), so
/// their wording (Taiwan's Chinese, the mainland's, Brazil's Portuguese…) is
/// said to be no accent.
fn identity_text(place: &str, multi: bool, dialects: bool, away: bool, lang: Lang) -> String {
    if !lang.is_zh() {
        let away = if away { ", not the wording of these instructions" } else { "" };
        return format!("You are from {place}; use the local speaking style and accent{away}. ");
    }
    let mandarin = if dialects { MANDARIN_CLAUSE } else { "" };
    let away = if away { "，說明的用字不是你的口音" } else { "" };
    let tw = if multi {
        format!("你是{place}當地人，請多用當地人說話方式跟腔調{mandarin}{away}。")
    } else {
        format!("你是{place}人，請多用{place}人說話方式跟腔調{mandarin}{away}。")
    };
    if lang == Lang::ZhCn {
        crate::zh_convert::to_cn(&tw)
    } else {
        tw
    }
}

/// The longest [identity_line] in lang a region's name may make (the pack
/// allows [bageo_packs::check::MAX_NAME] characters): it goes into every
/// call's prompt besides the pack's texts.
#[cfg(test)]
pub fn identity_max(lang: Lang) -> usize {
    let place = "x".repeat(bageo_packs::check::MAX_NAME);
    [(false, false), (false, true), (true, false), (true, true)]
        .iter()
        .flat_map(|(multi, dialects)| [false, true].map(|away| identity_text(&place, *multi, *dialects, away, lang).chars().count()))
        .max()
        .unwrap_or(0)
}

/// The `(region, lang)` speech/style overrides in use: the table's, else the
/// built-in table's.
fn multilang_styles() -> std::sync::Arc<packs_store::Table> {
    let cur = packs_store::current();
    if !cur.multilang.is_empty() {
        cur
    } else {
        packs_store::builtin()
    }
}

/// `f` of the region's data and its `(region, lang)` override, if any;
/// `none` when the table in use has no such region.
fn with_override<T>(region: Region, lang: Lang, none: T, f: impl FnOnce(&RegionData, Option<&MultilangEntry>) -> T) -> T {
    let styles = multilang_styles();
    let ml = styles.multilang.get(&(region.code().to_string(), lang.code().to_string()));
    region.with(none, |d| f(d, ml))
}

fn lang_override(region: Region, lang: Lang) -> Option<MultilangEntry> {
    multilang_styles().multilang.get(&(region.code().to_string(), lang.code().to_string())).cloned()
}

/// Whether `bageo-pack` defines a language-specific speech/style
/// override for `(region, lang)`.
pub fn has_lang_override(region: Region, lang: Lang) -> bool {
    multilang_styles().multilang.contains_key(&(region.code().to_string(), lang.code().to_string()))
}

/// Region+language local phone greeting override from `bageo-pack`,
/// when `(region, lang)` has one.
pub fn lang_hello(region: Region, lang: Lang) -> Option<Hello> {
    lang_override(region, lang).map(|m| m.hello)
}

/// The region's local ways of talking (words to use and avoid, date order…),
/// led by a line break; empty when it has none. Only with the built-in prompt.
pub fn habits_block(region: Region, lang: Lang) -> String {
    let t = with_override(region, lang, String::new(), |d, ml| pick(ml.map(|m| &m.habits).unwrap_or(&d.habits), lang));
    if t.trim().is_empty() {
        return String::new();
    }
    format!("\n{}{t}", heads(lang).ways)
}

/// The talk-style slider's level (1 casual to 5 businesslike, clamped) for the
/// owner's own voice or the assistant, as the region says it; owner (already
/// cleaned, [crate::prompts::owner_label]) fills {owner}. Led by a line break.
/// It goes after the local rules and ways and before the owner's notes and the
/// hard lines ([crate::prompts::scope_to_region]), which come last and win.
pub fn style_line(region: Region, lang: Lang, assistant: bool, level: u8, owner: &str) -> String {
    with_override(region, lang, String::new(), |d, ml| style_text(d, ml, lang, assistant, level, owner))
}

/// The fillers [style_line] adds for this level, when it adds any.
#[cfg(test)]
pub fn fillers(region: Region, lang: Lang, assistant: bool, level: u8) -> Option<Vec<String>> {
    with_override(region, lang, None, |d, ml| fillers_of(d, ml, lang, assistant, level))
}

/// [style_line] on given data: the region and its (region, lang) override, if any.
fn style_text(region: &RegionData, ml: Option<&MultilangEntry>, lang: Lang, assistant: bool, level: u8, owner: &str) -> String {
    let level = level.clamp(1, 5);
    let ts = ml.map(|m| &m.talk_style).unwrap_or(&region.talk_style);
    let cells = if assistant { &ts.assistant } else { &ts.persona };
    let i = usize::from(level) - 1;
    let text: String = pick(&cells[i], lang).replace("{owner}", owner).chars().filter(|c| *c != '{' && *c != '}').collect();
    if text.trim().is_empty() {
        return String::new();
    }
    let h = heads(lang);
    match fillers_of(region, ml, lang, assistant, level) {
        None => format!("\n{}{text}", h.style),
        Some(list) => {
            let text = text.trim_end();
            let stop = if text.ends_with(['.', '!', '?', '。', '！', '？', '…']) { "" } else { h.stop };
            format!("\n{}{text}{stop}{}{}", h.style, h.phrases, list.join(h.psep))
        }
    }
}

/// The fillers a (region, lang) talk style may sprinkle in at a level: at most
/// bageo_packs::check::PHRASE_SHOWN of them, cleaned like the style cell.
/// 1. A (region, lang) override has its own `phrases` (none: no fillers; the
///    region's are in another language). 2. Without one, the region's own
///    `phrases` when lang is the region's main language (cmn: zh-TW or zh-CN,
///    the traditional ones converted for zh-CN). 3. Otherwise none, so a
///    Japanese region's fillers never go into an English call.
fn fillers_of(region: &RegionData, ml: Option<&MultilangEntry>, lang: Lang, assistant: bool, level: u8) -> Option<Vec<String>> {
    use bageo_packs::check::{lang_key, PHRASE_SHOWN};
    let i = usize::from(level.clamp(1, 5)) - 1;
    let level_list = |p: &bageo_packs::PhraseSet| if assistant { p.assistant[i].clone() } else { p.persona[i].clone() };
    let list = match ml {
        Some(m) => level_list(m.phrases.as_ref()?),
        None => {
            if lang_key(&region.lang) != lang_key(lang.code()) {
                return None;
            }
            let l = level_list(region.phrases.as_ref()?);
            if lang == Lang::ZhCn { l.iter().map(|s| crate::zh_convert::to_cn(s)).collect() } else { l }
        }
    };
    let list: Vec<String> = list
        .iter()
        .map(|s| s.chars().filter(|c| *c != '{' && *c != '}').collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty())
        .take(PHRASE_SHOWN)
        .collect();
    (!list.is_empty()).then_some(list)
}
/// The region's own snags for keeping a sales / scam caller talking (the local
/// bank app, the local payment tool…), led by a line break; empty when it has none.
pub fn stall_line(region: Region, lang: Lang) -> String {
    let Some(t) = region.with(None, |d| d.stall_local.as_ref().map(|t| pick(t, lang))) else { return String::new() };
    if t.trim().is_empty() {
        return String::new();
    }
    format!("\n{}{t}", heads(lang).stall)
}

/// The stalling prompt's region part: the local scams and the region's
/// stalling snags ([stall_line]); parcels and read-back are no matter there.
pub fn stall_block(region: Region, lang: Lang) -> String {
    let fraud = line(region, Kind::Fraud, lang)
        .map(|l| format!("\n{}{}{}", heads(lang).local, l.trim_end_matches(['。', '.', ';', '；']), heads(lang).end))
        .unwrap_or_default();
    format!("{fraud}{}", stall_line(region, lang))
}

/// The region's own reasons for wrapping up a long stalling call, in the
/// instruction language of `lang`'s prompts.
pub fn wrap_up_reasons(region: Region, lang: Lang) -> Vec<String> {
    region.with(Vec::new(), |d| {
        d.wrap_up
            .iter()
            .map(|t| pick(t, lang).trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    })
}

/// The speech-to-text code a country's region names (ISO 3166 alpha-2, any
/// case); None where the region gives none or the pack does not list the country.
pub fn stt_of_country(iso: &str) -> Option<&'static str> {
    let iso = iso.trim().to_ascii_lowercase();
    packs_store::current().region_of_country(&iso)?.stt.as_deref().and_then(official)
}

/// How a country whose language the AI has no setting for answers the phone
/// (ISO 3166 alpha-2, any case): its region's opening. None for a country of
/// one of the nine settings languages ([crate::locale::country_lang]): those
/// keep the setting's opening; and where Chinese callers are expected
/// (chinese_dialects: Malaysia), which keeps the setting's opening as before.
pub fn hello_of_country(iso: &str) -> Option<LocalHello> {
    let iso = iso.trim().to_ascii_lowercase();
    if crate::locale::country_lang(&iso).is_some() {
        return None;
    }
    let t = packs_store::current();
    let code = t.countries.get(&iso)?;
    if t.region(code).is_some_and(|r| r.chinese_dialects) {
        return None;
    }
    t.hello(code).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(code: &str) -> Region {
        Region::of_code(code).unwrap_or_else(|| panic!("no region {code}"))
    }

    /// The region's data in the table in use.
    fn data(r: Region) -> RegionData {
        r.with(None, |d| Some(d.clone())).expect("the region is in the table")
    }

    /// The 25 regions the code had before the pack (old name, its countries,
    /// the regions they belong to now): every country still has a region.
    const LEGACY: [(&str, &[&str], &[&str]); 25] = [
        ("Tw", &["tw"], &["tw"]),
        ("HkMo", &["hk", "mo"], &["hk-mo"]),
        ("Cn", &["cn"], &["cn"]),
        ("MySg", &["my", "sg"], &["my", "sg"]),
        (
            "Us",
            &["us", "ag", "ai", "as", "bb", "bm", "bs", "dm", "gd", "gu", "jm", "kn", "ky", "lc", "mp", "ms", "sx", "tc", "tt", "vc", "vg", "vi"],
            &["us"],
        ),
        ("Ca", &["ca"], &["ca"]),
        ("GbIe", &["gb", "ie", "im", "je", "gg"], &["gb-ie"]),
        ("AuNz", &["au", "nz"], &["au-nz"]),
        ("In", &["in"], &["in"]),
        ("It", &["it", "sm", "va"], &["it"]),
        ("Vn", &["vn"], &["vn"]),
        ("Th", &["th"], &["th"]),
        ("Jp", &["jp"], &["jp"]),
        ("Kr", &["kr"], &["kr"]),
        ("EsEu", &["es"], &["es"]),
        (
            "EsAm",
            &["mx", "co", "cl", "pe", "ve", "ec", "bo", "py", "gt", "hn", "sv", "ni", "cr", "pa", "cu", "do", "pr"],
            &["mx", "latam"],
        ),
        ("EsRp", &["ar", "uy"], &["ar-uy"]),
        ("Fr", &["fr", "re", "yt", "gp", "bl", "mf", "mq", "gf", "pm", "nc", "pf", "wf", "mc", "lu"], &["fr", "lu"]),
        ("Be", &["be"], &["be"]),
        ("De", &["de"], &["de"]),
        ("At", &["at"], &["at"]),
        ("Ch", &["ch", "li"], &["ch"]),
        ("Br", &["br"], &["br"]),
        ("Pt", &["pt"], &["pt"]),
        ("Tr", &["tr"], &["tr"]),
    ];

    #[test]
    fn every_country_of_the_old_regions_still_has_one() {
        for (old, countries, now) in LEGACY {
            for c in countries {
                let t = packs_store::current();
                let got = t.countries.get(*c).map(String::as_str);
                assert!(got.is_some_and(|g| now.contains(&g)), "{old}: {c} -> {got:?}, want one of {now:?}");
                assert!(Region::of_country(c).is_some_and(|r| now.contains(&r.code())), "{old}: {c}");
            }
        }
        assert!(all().len() >= 74, "{}", all().len());
    }

    /// Longest region paragraph (delivery, read-back, scams): Chinese characters,
    /// and English (about the same number of tokens).
    const BLOCK_MAX_CHARS_ZH: usize = 140;
    const BLOCK_MAX_CHARS_EN: usize = 320;

    #[test]
    fn every_regions_paragraph_is_short() {
        for r in all() {
            for lang in crate::locale::ALL {
                let b = block(r, lang, false);
                let n = b.trim().chars().count();
                let max = if lang.is_zh() { BLOCK_MAX_CHARS_ZH } else { BLOCK_MAX_CHARS_EN };
                assert!(n > 0 && n <= max, "{r:?} {lang:?}: {n} {b}");
                assert!(!b.contains('{') && !habits_block(r, lang).contains('{'), "{r:?} {lang:?}");
                assert!(!stall_line(r, lang).contains('{'), "{r:?} {lang:?}");
            }
        }
    }

    #[test]
    fn sim_first_then_home_then_language() {
        assert_eq!(resolve_with(Some("TW"), None, Lang::En), Some(r("tw")));
        assert_eq!(resolve_with(Some("mo"), None, Lang::ZhTw), Some(r("hk-mo")));
        assert_eq!(resolve_with(Some("sg"), None, Lang::ZhCn), Some(r("sg")));
        assert_eq!(resolve_with(Some("uy"), None, Lang::Es), Some(r("ar-uy")));
        assert_eq!(resolve_with(Some("it"), None, Lang::ZhTw), Some(r("it")));
        assert_eq!(resolve_with(Some("TR"), None, Lang::En), Some(r("tr")));
        // The SIM beats the home country; the home country beats the language.
        assert_eq!(resolve_with(Some("jp"), Some("de"), Lang::En), Some(r("jp")));
        assert_eq!(resolve_with(None, Some("de"), Lang::En), Some(r("de")));
        assert_eq!(resolve_with(Some(" "), Some(""), Lang::Ja), Some(r("jp")));
        assert_eq!(resolve_with(None, None, Lang::ZhTw), Some(r("tw")));
        assert_eq!(resolve_with(None, None, Lang::Es), Some(r("mx")));
        assert_eq!(resolve_with(None, None, Lang::Pt), Some(r("br")));
        assert_eq!(stt_in(Some(r("pt")), Lang::Pt), "pt-PT");
        assert_eq!(stt_in(Some(r("br")), Lang::Pt), "pt-BR");
        assert_eq!(stt_in(Some(r("ao-mz-gw-cv-st")), Lang::Pt), "pt-BR");
        assert_eq!(stt_in(Some(r("tl")), Lang::Pt), "pt-BR");
        assert_eq!(stt_in(None, Lang::Pt), "pt-BR");
        assert!(is_home(r("br"), Lang::Pt));
        assert!(!is_home(r("pt"), Lang::Pt));
        // A country the pack does not list: its default region; not a country: none.
        assert_eq!(resolve_with(Some("aq"), None, Lang::ZhTw), Some(r("default")));
        assert_eq!(resolve_with(Some("zz"), None, Lang::ZhTw), None);
        // Settings unset (unit tests): no home country.
        assert_eq!(resolve(None, Lang::De), Some(r("de")));
    }

    /// A language outside the nine core ones stands for its own country
    /// (Italian for Italy, Thai for Thailand), not for the United States.
    #[test]
    fn an_extra_language_stands_for_its_own_country() {
        for e in crate::locale::Ext::all() {
            let c = lang_default_country(Lang::Ext(e));
            assert!(bageo_packs::data::is_country(c), "{e:?}: {c}");
            assert_ne!(c, "us", "{e:?}");
            // Where the official code names a country (it-IT, th-TH), it is that one.
            if let Some((_, cc)) = e.official().split_once('-') {
                if cc.len() == 2 {
                    assert_eq!(c, cc.to_ascii_lowercase(), "{e:?}");
                }
            }
            assert!(resolve_with(None, None, Lang::Ext(e)).is_some(), "{e:?}");
        }
        for (code, country) in [
            ("it", "it"),
            ("th", "th"),
            ("vi", "vn"),
            ("id", "id"),
            ("hi", "in"),
            ("ar", "eg"),
            ("ru", "ru"),
            ("he", "il"),
            ("fa", "ir"),
            ("sv", "se"),
        ] {
            let lang = Lang::Ext(crate::locale::Ext::from_code(code).expect(code));
            assert_eq!(lang_default_country(lang), country, "{code}");
            assert_eq!(resolve_with(None, None, lang), Region::of_country(country), "{code}");
            // The SIM and the home country still come first.
            assert_eq!(resolve_with(Some("jp"), None, lang), Some(r("jp")), "{code}");
            assert_eq!(resolve_with(None, Some("de"), lang), Some(r("de")), "{code}");
        }
    }

    #[test]
    fn a_line_is_in_the_prompts_instruction_language() {
        let tw = line(r("tw"), Kind::Delivery, Lang::ZhTw).unwrap();
        assert!(tw.contains("管理室"), "{tw}");
        let cn = line(r("cn"), Kind::Fraud, Lang::ZhCn).unwrap();
        assert!(cn.contains("诈骗"), "{cn}");
        assert!(line(r("de"), Kind::Delivery, Lang::De).unwrap().contains("Packstation"));
        for (code, lang) in [("us", Lang::En), ("jp", Lang::Ja), ("kr", Lang::Ko), ("es", Lang::Es), ("fr", Lang::Fr), ("br", Lang::Pt), ("gulf", Lang::En)] {
            assert!(line(r(code), Kind::Fraud, lang).unwrap().contains("scam"), "{code}");
        }
        assert!(line(r("th"), Kind::Fraud, Lang::ZhTw).unwrap().contains("詐騙"));
        // The prompt already says where parcels go: only the rest.
        let b = block(r("tw"), Lang::ZhTw, true);
        assert!(!b.contains("包裹") && b.contains("詐騙"), "{b}");
        assert_eq!(delivery_key(r("tw"), Lang::ZhTw).as_deref(), Some("管理室"));
        assert_eq!(delivery_key(r("us"), Lang::En), None);
    }

    /// No place couriers use somewhere is in a call's prompt: not one was the owner's
    /// word, and the AI offered them ("with the neighbours or at the gate").
    #[test]
    fn the_parcel_places_of_a_region_are_in_no_paragraph() {
        for r in all() {
            for lang in crate::locale::ALL {
                let places = line(r, Kind::Delivery, lang).unwrap();
                let places = places.trim_end_matches(['。', '.']);
                let (open, told) = (block(r, lang, false), block(r, lang, true));
                assert!(!open.contains(places) && !told.contains(places), "{r:?} {lang:?}: {open}");
                assert!(open.contains(heads(lang).parcel) && !told.contains(heads(lang).parcel), "{r:?} {lang:?}: {open}");
                assert!(open.contains(line(r, Kind::Fraud, lang).unwrap().trim_end_matches(['。', '.'])), "{r:?} {lang:?}: {open}");
            }
        }
    }

    #[test]
    fn the_five_levels_differ_and_fill_in_the_owner() {
        for code in ["tw", "us", "jp", "de", "kr", "es", "fr", "br", "th", "eg"] {
            for lang in [Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ja, Lang::De] {
                for assistant in [false, true] {
                    let lines: Vec<String> = (1..=5).map(|l| style_line(r(code), lang, assistant, l, "Alex")).collect();
                    for (i, a) in lines.iter().enumerate() {
                        assert!(!a.is_empty() && !a.contains('{') && !a.contains('}'), "{code} {lang:?} {a}");
                        for b in &lines[i + 1..] {
                            assert_ne!(a, b, "{code} {lang:?} assistant={assistant}");
                        }
                    }
                    // Out of range is held to 1..5.
                    assert_eq!(style_line(r(code), lang, assistant, 0, "Alex"), lines[0]);
                    assert_eq!(style_line(r(code), lang, assistant, 9, "Alex"), lines[4]);
                }
            }
        }
        let tw = style_line(r("tw"), Lang::ZhTw, false, 1, "王先生");
        assert!(tw.starts_with("\n【講話風格") && tw.contains("王先生"), "{tw}");
        let cn = style_line(r("tw"), Lang::ZhCn, true, 1, "王先生");
        assert!(cn.starts_with("\n【讲话风格"), "{cn}");
        let us = style_line(r("us"), Lang::En, false, 1, "Alex");
        assert!(us.starts_with("\n[Talk style] ") && us.contains("Alex"), "{us}");
    }

    #[test]
    fn opening_and_speech_codes_come_from_the_pack() {
        // Countries of the nine settings languages keep the setting's opening.
        for c in ["es", "fr", "de", "us", "tw", "jp", "kr", "br", "mx", "be"] {
            assert!(hello_of_country(c).is_none(), "{c}");
        }
        assert!(hello_of_country("ad").is_some(), "Andorra");
        // Kept as before: English in India and the Philippines, Hindi heard in India.
        for c in ["in", "ph"] {
            let h = hello_of_country(c).unwrap();
            assert_eq!((h.code.as_str(), h.name_en.as_str()), ("en", "English"), "{c}");
        }
        assert_eq!(stt_of_country("IN"), Some("hi-IN"));
        assert_eq!(stt_of_country("us"), None);
        assert_eq!(stt_of_country("th"), Some("th-TH"));
        assert_eq!(stt_of_country("ua"), Some("uk-UA"));
        assert_eq!(stt_of_country("zz"), None);
        let it = hello_of_country("IT").unwrap();
        assert_eq!(it.code, "it");
        assert!(!it.hello.is_empty() && !it.hello_again.is_empty());
        let th = hello_of_country("th").unwrap();
        assert!(th.hello.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)), "{}", th.hello);
        assert!(hello_of_country("sa").unwrap().hello.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)));
    }

    #[test]
    fn the_dialect_regions_are_the_chinese_ones() {
        for c in ["tw", "hk-mo", "cn", "sg", "my"] {
            assert!(chinese_dialects_heard(r(c)), "{c}");
        }
        for c in ["us", "jp", "de", "ch", "pt", "ca", "th"] {
            assert!(!chinese_dialects_heard(r(c)), "{c}");
        }
    }

    #[test]
    fn multilang_overrides_cover_every_builtin_pair_and_fit_budgets() {
        let map = multilang_styles();
        // The built-in pack keeps exactly the pairs bageo-packs picks for it (`packs build --builtin`).
        let mut builtin: Vec<(String, String)> = bageo_packs::check::BUILTIN_PAIRS.iter().map(|(r, l)| (r.to_string(), l.to_string())).collect();
        builtin.sort();
        assert_eq!(map.multilang.keys().cloned().collect::<Vec<_>>(), builtin);
        for ((code, lang_code), style) in &map.multilang {
            let reg = r(code);
            let lang = Lang::parse_any(lang_code).unwrap_or_else(|| panic!("invalid lang {lang_code}"));
            assert!(has_lang_override(reg, lang), "{code}/{lang_code}");
            assert!(lang_hello(reg, lang).is_some(), "{code}/{lang_code}");
            assert!(!style.hello.hello.trim().is_empty() && !style.hello.hello_again.trim().is_empty(), "{code}/{lang_code}");

            let h = habits_block(reg, lang);
            assert!(!h.trim().is_empty() && !h.contains('{') && !h.contains('}'), "{code}/{lang_code}: {h}");

            for assistant in [false, true] {
                let lines: Vec<String> = (1..=5).map(|l| style_line(reg, lang, assistant, l, "Alex")).collect();
                for (i, a) in lines.iter().enumerate() {
                    assert!(!a.is_empty() && !a.contains('{') && !a.contains('}'), "{code}/{lang_code} {a}");
                    for b in &lines[i + 1..] {
                        assert_ne!(a, b, "{code}/{lang_code} assistant={assistant}");
                    }
                }
            }

            let d = data(reg);
            let base_en = d.delivery.en.chars().count()
                + d.readback.as_ref().map_or(0, |t| t.en.chars().count())
                + d.fraud.en.chars().count();
            let base_zh = d.delivery.zh.chars().count()
                + d.readback.as_ref().map_or(0, |t| t.zh.chars().count())
                + d.fraud.zh.chars().count();
            // A level's cell and the fillers that go in with it (the packs' own count).
            let zh_fillers = bageo_packs::check::lang_key(lang_code) == "zh";
            let (mut max_cell_en, mut max_cell_zh) = (0, 0);
            for (who, cells) in [(&style.talk_style.persona, 0), (&style.talk_style.assistant, 1)] {
                for (i, t) in who.iter().enumerate() {
                    let f = style.phrases.as_ref().map_or(0, |p| bageo_packs::check::shown_phrase_chars(&[&p.persona, &p.assistant][cells][i], zh_fillers));
                    max_cell_en = max_cell_en.max(t.en.chars().count() + if zh_fillers { 0 } else { f });
                    max_cell_zh = max_cell_zh.max(t.zh.chars().count() + if zh_fillers { f } else { 0 });
                }
            }
            let sum_en = base_en + style.habits.en.chars().count() + max_cell_en;
            let sum_zh = base_zh + style.habits.zh.chars().count() + max_cell_zh;
            assert!(
                sum_en <= bageo_packs::check::PROMPT_SUM_MAX.0 && sum_zh <= bageo_packs::check::PROMPT_SUM_MAX.1,
                "{code}/{lang_code}: prompt sum ({sum_en}, {sum_zh}) exceeded {:?}",
                bageo_packs::check::PROMPT_SUM_MAX
            );
        }
        assert_ne!(habits_block(r("ca"), Lang::Fr), habits_block(r("ca"), Lang::En));
        assert_ne!(style_line(r("ca"), Lang::Fr, false, 2, "Alex"), style_line(r("ca"), Lang::En, false, 2, "Alex"));
        assert_ne!(habits_block(r("sg"), Lang::ZhTw), habits_block(r("sg"), Lang::En));
        assert!(habits_block(r("sg"), Lang::ZhCn).contains("组屋"));
        assert!(habits_block(r("ch"), Lang::Fr).contains("natel"));
        assert!(habits_block(r("us"), Lang::Es).contains("Zelle"));
    }

    fn pset(levels: [&[&str]; 5]) -> bageo_packs::PhraseSet {
        let l = || levels.map(|w| w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        bageo_packs::PhraseSet { persona: l(), assistant: l() }
    }

    fn any_ml() -> MultilangEntry {
        multilang_styles().multilang.values().next().unwrap().clone()
    }

    /// The region with its main language and fillers set, as a pack would carry them.
    fn with(code: &str, lang: &str, levels: [&[&str]; 5]) -> RegionData {
        let mut d = data(r(code));
        d.lang = lang.into();
        d.phrases = Some(pset(levels));
        d
    }

    fn fillers_of_style(text: &str) -> &str {
        text.split_once("：").or_else(|| text.split_once("): ")).map(|x| x.1).unwrap_or("")
    }

    #[test]
    fn fillers_join_the_style_line_in_the_language_they_are_written_in() {
        let same = |w: &'static [&'static str]| [w, w, w, w, w];
        // English (Singapore): the first three of five, after the cell's own stop.
        let sg = with("sg", "en", same(&["can lah", "ok lor", "aiyo", "sure", "fine"]));
        let s = style_text(&sg, None, Lang::En, false, 2, "Alex");
        assert!(s.starts_with("\n[Talk style] "), "{s}");
        assert!(s.ends_with(" Occasional fillers (never every line): can lah / ok lor / aiyo"), "{s}");
        let at = s.find(" Occasional").unwrap();
        assert!(s[..at].ends_with(['.', '!', '?']), "{s}");
        assert!(!s.contains('{') && !s.contains('}') && !s.contains("sure"), "{s}");
        // Traditional Chinese (Taiwan): the region's own Mandarin; the simplified call gets converted words.
        let tw = with("tw", "cmn", same(&["哎呀", "沒問題啦", "好喔"]));
        let s = style_text(&tw, None, Lang::ZhTw, false, 3, "Alex");
        assert!(s.ends_with("可偶爾穿插的口頭禪（別句句都用）：哎呀／沒問題啦／好喔"), "{s}");
        let s = style_text(&tw, None, Lang::ZhCn, true, 3, "Alex");
        assert!(s.ends_with("可偶尔穿插的口头禅（别句句都用）：哎呀／没问题啦／好喔"), "{s}");
        // A call in a language the region does not speak gets none (Taiwan Mandarin in English).
        assert_eq!(style_text(&tw, None, Lang::En, false, 3, "Alex"), style_text(&without(&tw), None, Lang::En, false, 3, "Alex"));
        // Simplified Chinese (Singapore): the pair's own words, not the English ones of the region.
        let mut cn = any_ml();
        cn.phrases = Some(pset(same(&["没问题啦", "好咯", "哎呀"])));
        let s = style_text(&sg, Some(&cn), Lang::ZhCn, false, 4, "Alex");
        assert!(s.ends_with("可偶尔穿插的口头禅（别句句都用）：没问题啦／好咯／哎呀"), "{s}");
        assert!(!s.contains("can lah"), "{s}");
        // A pair without its own fillers has none, even where the region's main language matches.
        let mut bare = any_ml();
        bare.phrases = None;
        assert_eq!(style_text(&sg, Some(&bare), Lang::En, false, 4, "Alex"), style_text(&without(&sg), Some(&bare), Lang::En, false, 4, "Alex"));
        // Malay and Arabic (other languages of the official list) go under the English heading.
        let mut ms = any_ml();
        ms.phrases = Some(pset(same(&["boleh", "lah", "betul"])));
        let s = style_text(&sg, Some(&ms), Lang::parse_any("ms").unwrap(), false, 1, "Alex");
        assert_eq!(fillers_of_style(&s), "boleh / lah / betul", "{s}");
        let mut ar = any_ml();
        ar.phrases = Some(pset(same(&["يلا", "تمام", "ان شاء الله"])));
        let s = style_text(&sg, Some(&ar), Lang::parse_any("ar").unwrap(), true, 5, "Alex");
        assert_eq!(fillers_of_style(&s), "يلا / تمام / ان شاء الله", "{s}");
        // Japanese: the Japanese region's words in a Japanese call, never in an English one.
        let jp = with("jp", "ja-JP", same(&["えっと", "そうですね", "はい"]));
        let s = style_text(&jp, None, Lang::Ja, false, 2, "Alex");
        assert_eq!(fillers_of_style(&s), "えっと / そうですね / はい", "{s}");
        assert_eq!(style_text(&jp, None, Lang::En, false, 2, "Alex"), style_text(&without(&jp), None, Lang::En, false, 2, "Alex"));
        // en-IN and en-US are both English; cmn serves zh-TW and zh-CN alike (cn, hk-mo too).
        let inn = with("in", "en-IN", same(&["yaar", "na", "acha"]));
        assert_eq!(fillers_of_style(&style_text(&inn, None, Lang::En, false, 3, "Alex")), "yaar / na / acha");
        assert!(style_text(&inn, None, Lang::Ja, false, 3, "Alex").find("Occasional").is_none());
        let cn = with("cn", "cmn", same(&["哎呀", "好的呢", "行"]));
        for l in [Lang::ZhTw, Lang::ZhCn] {
            assert!(style_text(&cn, None, l, false, 3, "Alex").contains("哎呀／好的呢／行"));
        }
        // An empty level adds no fillers line.
        let mut e = with("sg", "en", same(&["a", "b", "c"]));
        e.phrases.as_mut().unwrap().persona[2].clear();
        assert!(!style_text(&e, None, Lang::En, false, 3, "Alex").contains("Occasional"));
        assert!(style_text(&e, None, Lang::En, true, 3, "Alex").contains("Occasional"));
        // Braces never get through.
        let sg = with("sg", "en", same(&["a{b}", "c", "d"]));
        let s = style_text(&sg, None, Lang::En, false, 1, "Alex");
        assert_eq!(fillers_of_style(&s), "ab / c / d", "{s}");
    }

    /// What the packs' budget counts (the shown phrases and their separators, plus
    /// prompt_overhead's lead-in and stop) is what style_text really adds, in English,
    /// Traditional Chinese and Simplified Chinese (converted from the region's own words).
    #[test]
    fn the_packs_phrase_budget_is_what_the_style_line_really_grows_by() {
        let n = |s: &str| s.chars().count();
        let cases: [(&str, &str, Lang, &[&str]); 3] = [
            ("sg", "en", Lang::En, &["sixteen chars ok", "sixteen chars ok", "sixteen chars ok"]),
            ("tw", "cmn", Lang::ZhTw, &["謝謝你們的幫忙喔", "這樣子沒問題啦", "真的很不好意思"]),
            ("tw", "cmn", Lang::ZhCn, &["謝謝你們的幫忙喔", "這樣子沒問題啦", "真的很不好意思"]),
        ];
        for (code, lang_code, lang, words) in cases {
            let zh = lang.is_zh();
            let h = heads(lang);
            let list: Vec<String> = words.iter().map(|s| s.to_string()).collect();
            let shown = bageo_packs::check::shown_phrase_chars(&list, zh);
            assert!(words.iter().all(|w| n(w) <= if zh { bageo_packs::check::PHRASE_CHARS.1 } else { bageo_packs::check::PHRASE_CHARS.0 }));
            let full = with(code, lang_code, [words; 5]);
            let bare = without(&full);
            for assistant in [false, true] {
                for level in 1..=5u8 {
                    let a = style_text(&full, None, lang, assistant, level, "Alex");
                    let b = style_text(&bare, None, lang, assistant, level, "Alex");
                    assert!(!b.is_empty(), "{code} {lang:?} {level}");
                    let closed = b.trim_end().ends_with(['.', '!', '?', '。', '！', '？', '…']);
                    let expect = shown + n(h.phrases) + if closed { 0 } else { n(h.stop) };
                    assert_eq!(n(&a) - n(b.trim_end()), expect, "{code} {lang:?} assistant={assistant} level={level}: {a}");
                    assert!(n(&a) - n(&b) <= shown + n(h.phrases) + n(h.stop), "{code} {lang:?}");
                }
            }
        }
    }

    fn without(d: &RegionData) -> RegionData {
        let mut d = d.clone();
        d.phrases = None;
        d
    }

    /// Data without the new fields gives the very line the code gave before them.
    #[test]
    fn data_without_phrases_gives_the_line_it_always_did() {
        let mut checked = 0;
        for region in all() {
            for lang in crate::locale::ALL.into_iter().chain(Lang::parse_any("ms")) {
                let ml = lang_override(region, lang).map(|mut m| {
                    m.phrases = None;
                    m.lexicon = None;
                    m
                });
                let mut data = data(region);
                data.phrases = None;
                data.lexicon = None;
                for assistant in [false, true] {
                    for level in 0..=6u8 {
                        let ts = ml.as_ref().map(|m| &m.talk_style).unwrap_or(&data.talk_style);
                        let cells = if assistant { &ts.assistant } else { &ts.persona };
                        let text: String = pick(&cells[usize::from(level.clamp(1, 5)) - 1], lang)
                            .replace("{owner}", "Alex")
                            .chars()
                            .filter(|c| *c != '{' && *c != '}')
                            .collect();
                        let old = if text.trim().is_empty() { String::new() } else { format!("\n{}{text}", heads(lang).style) };
                        assert_eq!(style_text(&data, ml.as_ref(), lang, assistant, level, "Alex"), old, "{region:?} {lang:?}");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    #[test]
    fn wrap_up_reasons_pick_and_convert_language() {
        // A region without wrap_up returns an empty list.
        let mut none = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
        none.regions = crate::packs_store::table_with_region_wrap_up("tw", Vec::new());
        crate::call_snap::sync_scope(std::sync::Arc::new(none), || assert!(wrap_up_reasons(r("tw"), Lang::ZhTw).is_empty()));

        let items = vec![
            bageo_packs::Text { en: "someone is at the door".into(), zh: "有人按門鈴".into() },
            bageo_packs::Text { en: "pot on the stove".into(), zh: "爐子上還在煮東西".into() },
            bageo_packs::Text { en: "delivery arrived".into(), zh: "快遞送到樓下".into() },
        ];
        let mut snap = crate::call_snap::CallSnap::clone(&crate::call_snap::for_this_call());
        snap.regions = crate::packs_store::table_with_region_wrap_up("tw", items);
        crate::call_snap::sync_scope(std::sync::Arc::new(snap), || {
            let tw = r("tw");
            assert_eq!(wrap_up_reasons(tw, Lang::ZhTw), ["有人按門鈴", "爐子上還在煮東西", "快遞送到樓下"]);
            assert_eq!(wrap_up_reasons(tw, Lang::ZhCn), ["有人按门铃", "炉子上还在煮东西", "快递送到楼下"]);
            assert_eq!(wrap_up_reasons(tw, Lang::En), ["someone is at the door", "pot on the stove", "delivery arrived"]);
            assert_eq!(wrap_up_reasons(tw, Lang::Ja), ["someone is at the door", "pot on the stove", "delivery arrived"]);
        });
    }
}
