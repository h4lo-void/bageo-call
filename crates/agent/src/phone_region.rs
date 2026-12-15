// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which country a caller's number belongs to. The caller ID is read the way
//! the SIM that took the call reads it: `0912 345 678` on a Taiwanese SIM is a
//! Taiwanese number, `(202) 555-0143` on a US SIM an American one, and `+…` or
//! `00…` carries its own country code.
//!
//! Only as much numbering as the language decisions need: each country's
//! calling code, the national trunk prefix, and which country a +1 area code or
//! a +7 number belongs to. Also remembered here: the SIM country each phone
//! reported last.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// A caller ID in international form, and the country it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerNumber {
    /// `+` and the digits (`+886912345678`).
    pub e164: String,
    /// ISO 3166 alpha-2, lowercase (`tw`).
    pub country: &'static str,
}

/// Country (ISO 3166 alpha-2, lowercase) and its calling code. Where countries
/// share a code, the main one comes first: a number of that code belongs to it
/// unless [`NANP_AREAS`] or the +7 rule say otherwise.
const COUNTRIES: &[(&str, &str)] = &[
    // North American Numbering Plan.
    ("us", "1"), ("ca", "1"), ("ag", "1"), ("ai", "1"), ("as", "1"), ("bb", "1"), ("bm", "1"),
    ("bs", "1"), ("dm", "1"), ("do", "1"), ("gd", "1"), ("gu", "1"), ("jm", "1"), ("kn", "1"),
    ("ky", "1"), ("lc", "1"), ("mp", "1"), ("ms", "1"), ("pr", "1"), ("sx", "1"), ("tc", "1"),
    ("tt", "1"), ("vc", "1"), ("vg", "1"), ("vi", "1"),
    ("ru", "7"), ("kz", "7"),
    ("eg", "20"), ("ss", "211"), ("ma", "212"), ("eh", "212"), ("dz", "213"), ("tn", "216"),
    ("ly", "218"), ("gm", "220"), ("sn", "221"), ("mr", "222"), ("ml", "223"), ("gn", "224"),
    ("ci", "225"), ("bf", "226"), ("ne", "227"), ("tg", "228"), ("bj", "229"), ("mu", "230"),
    ("lr", "231"), ("sl", "232"), ("gh", "233"), ("ng", "234"), ("td", "235"), ("cf", "236"),
    ("cm", "237"), ("cv", "238"), ("st", "239"), ("gq", "240"), ("ga", "241"), ("cg", "242"),
    ("cd", "243"), ("ao", "244"), ("gw", "245"), ("io", "246"), ("ac", "247"), ("sc", "248"),
    ("sd", "249"), ("rw", "250"), ("et", "251"), ("so", "252"), ("dj", "253"), ("ke", "254"),
    ("tz", "255"), ("ug", "256"), ("bi", "257"), ("mz", "258"), ("zm", "260"), ("mg", "261"),
    ("re", "262"), ("yt", "262"), ("zw", "263"), ("na", "264"), ("mw", "265"), ("ls", "266"),
    ("bw", "267"), ("sz", "268"), ("km", "269"), ("za", "27"), ("sh", "290"), ("ta", "290"),
    ("er", "291"), ("aw", "297"), ("fo", "298"), ("gl", "299"),
    ("gr", "30"), ("nl", "31"), ("be", "32"), ("fr", "33"), ("es", "34"), ("gi", "350"),
    ("pt", "351"), ("lu", "352"), ("ie", "353"), ("is", "354"), ("al", "355"), ("mt", "356"),
    ("cy", "357"), ("fi", "358"), ("ax", "358"), ("bg", "359"), ("hu", "36"), ("lt", "370"),
    ("lv", "371"), ("ee", "372"), ("md", "373"), ("am", "374"), ("by", "375"), ("ad", "376"),
    ("mc", "377"), ("sm", "378"), ("ua", "380"), ("rs", "381"), ("me", "382"), ("xk", "383"),
    ("hr", "385"), ("si", "386"), ("ba", "387"), ("mk", "389"), ("it", "39"), ("va", "39"),
    ("ro", "40"), ("ch", "41"), ("cz", "420"), ("sk", "421"), ("li", "423"), ("at", "43"),
    ("gb", "44"), ("gg", "44"), ("im", "44"), ("je", "44"), ("dk", "45"), ("se", "46"),
    ("no", "47"), ("sj", "47"), ("pl", "48"), ("de", "49"),
    ("fk", "500"), ("bz", "501"), ("gt", "502"), ("sv", "503"), ("hn", "504"), ("ni", "505"),
    ("cr", "506"), ("pa", "507"), ("pm", "508"), ("ht", "509"), ("pe", "51"), ("mx", "52"),
    ("cu", "53"), ("ar", "54"), ("br", "55"), ("cl", "56"), ("co", "57"), ("ve", "58"),
    ("gp", "590"), ("bl", "590"), ("mf", "590"), ("bo", "591"), ("gy", "592"), ("ec", "593"),
    ("gf", "594"), ("py", "595"), ("mq", "596"), ("sr", "597"), ("uy", "598"), ("cw", "599"),
    ("bq", "599"),
    ("my", "60"), ("au", "61"), ("cx", "61"), ("cc", "61"), ("id", "62"), ("ph", "63"),
    ("nz", "64"), ("sg", "65"), ("th", "66"), ("tl", "670"), ("nf", "672"), ("bn", "673"),
    ("nr", "674"), ("pg", "675"), ("to", "676"), ("sb", "677"), ("vu", "678"), ("fj", "679"),
    ("pw", "680"), ("wf", "681"), ("ck", "682"), ("nu", "683"), ("ws", "685"), ("ki", "686"),
    ("nc", "687"), ("tv", "688"), ("pf", "689"), ("tk", "690"), ("fm", "691"), ("mh", "692"),
    ("jp", "81"), ("kr", "82"), ("vn", "84"), ("kp", "850"), ("hk", "852"), ("mo", "853"),
    ("kh", "855"), ("la", "856"), ("cn", "86"), ("bd", "880"), ("tw", "886"),
    ("tr", "90"), ("in", "91"), ("pk", "92"), ("af", "93"), ("lk", "94"), ("mm", "95"),
    ("mv", "960"), ("lb", "961"), ("jo", "962"), ("sy", "963"), ("iq", "964"), ("kw", "965"),
    ("sa", "966"), ("ye", "967"), ("om", "968"), ("ps", "970"), ("ae", "971"), ("il", "972"),
    ("bh", "973"), ("qa", "974"), ("bt", "975"), ("mn", "976"), ("np", "977"), ("ir", "98"),
    ("tj", "992"), ("tm", "993"), ("az", "994"), ("ge", "995"), ("kg", "996"), ("uz", "998"),
];

/// +1 area codes outside the United States, by country.
const NANP_AREAS: &[(&str, &[&str])] = &[
    (
        "ca",
        &[
            "204", "226", "236", "249", "250", "257", "263", "289", "306", "343", "354", "365",
            "367", "368", "382", "403", "416", "418", "428", "431", "437", "438", "450", "468",
            "474", "506", "514", "519", "548", "579", "581", "584", "587", "604", "613", "639",
            "647", "672", "683", "705", "709", "742", "753", "778", "780", "782", "807", "819",
            "825", "867", "873", "879", "902", "905", "942",
        ],
    ),
    ("ag", &["268"]),
    ("ai", &["264"]),
    ("as", &["684"]),
    ("bb", &["246"]),
    ("bm", &["441"]),
    ("bs", &["242"]),
    ("dm", &["767"]),
    ("do", &["809", "829", "849"]),
    ("gd", &["473"]),
    ("gu", &["671"]),
    ("jm", &["876", "658"]),
    ("kn", &["869"]),
    ("ky", &["345"]),
    ("lc", &["758"]),
    ("mp", &["670"]),
    ("ms", &["664"]),
    ("pr", &["787", "939"]),
    ("sx", &["721"]),
    ("tc", &["649"]),
    ("tt", &["868"]),
    ("vc", &["784"]),
    ("vg", &["284"]),
    ("vi", &["340"]),
];

/// Fewer digits after the country code: a service or garbled number.
const MIN_NATIONAL_DIGITS: usize = 4;
/// Unplussed domestic numbers shorter than this are carrier short codes (e.g. 165, 1999, 55688).
const MIN_DOMESTIC_NATIONAL_DIGITS: usize = 7;
/// E.164 numbers have at most 15 digits.
const MAX_DIGITS: usize = 15;

/// Countries whose numbers are dialled at home without a trunk prefix: calling
/// code and the fewest digits a full number written that way has. A cut-off
/// number (or a short code) is shorter. +1 and Italy have no floor here: their
/// own length rules apply after this check.
const NO_TRUNK_CODES: &[(&str, usize)] = &[
    ("1", 0),
    ("39", 0),
    // Russia, Kazakhstan (trunk 8 or none), Belarus (trunk 8)
    ("7", 10),
    ("375", 9),
    // Spain, Portugal
    ("34", 9),
    ("351", 9),
    // India (mobiles have 10 digits without trunk 0; landlines carry 0)
    ("91", 10),
    // China (mobiles and 400/800 lines; landlines carry the area code's 0)
    ("86", 10),
    // Singapore, Hong Kong, Macau, Brunei
    ("65", 8),
    ("852", 8),
    ("853", 8),
    ("673", 7),
    // Poland, Norway, Denmark, Greece, Czechia, Luxembourg, Estonia, Latvia, Iceland, Cyprus, Malta
    ("48", 9),
    ("47", 8),
    ("45", 8),
    ("30", 10),
    ("420", 9),
    ("352", 8),
    ("372", 7),
    ("371", 8),
    ("354", 7),
    ("357", 8),
    ("356", 8),
    // Gibraltar, Andorra, Monaco, San Marino, Liechtenstein
    ("350", 8),
    ("376", 6),
    ("377", 8),
    ("378", 6),
    ("423", 7),
    // Latin America: Mexico, Peru, Chile, Colombia, Brazil, Uruguay, Central America
    ("52", 10),
    ("51", 8),
    ("56", 9),
    ("57", 8),
    ("55", 10),
    ("598", 8),
    ("502", 8),
    ("503", 8),
    ("504", 8),
    ("505", 8),
    ("506", 8),
    ("507", 7),
    // Gulf states & Tunisia, Maldives, Bhutan
    ("965", 8),
    ("973", 8),
    ("974", 8),
    ("968", 8),
    ("216", 8),
    ("960", 7),
    ("975", 8),
];

/// Whether `digits` (a number written without `+` or `00`) reads as a full
/// number dialled at home in the country with calling code `code`: written
/// with the trunk `0` (Taiwan, Japan, Germany, Korea, the United Kingdom…), with
/// the country code but no plus, or, in the countries that have no trunk prefix
/// (China `13800138000`, Spain `612345678`, Portugal, Singapore, Hong Kong,
/// Russia, North America, Italy…), as a national number long enough to be a
/// whole one. Anything else is a short code or a cut-off number.
pub fn dialled_at_home(code: &str, digits: &str) -> bool {
    if digits.starts_with('0') {
        return true;
    }
    if digits.starts_with(code) && digits.len() >= code.len() + 8 {
        return true;
    }
    NO_TRUNK_CODES
        .iter()
        .find(|&&(c, _)| c == code)
        .is_some_and(|&(_, min)| digits.len() >= min)
}

/// Every country this module knows, ISO 3166 alpha-2, lowercase.
pub fn countries() -> impl Iterator<Item = &'static str> {
    COUNTRIES.iter().map(|&(iso, _)| iso)
}

/// Synthetic routing fixture. Shared codes may place it in the main country.
#[cfg(test)]
pub(crate) fn routing_example(iso: &str) -> String {
    let code = calling_code(iso).unwrap();
    let local = match iso {
        "ax" => "1810000", "va" => "066980000", "gg" => "1481200000",
        "im" => "1624500000", "je" => "1534400000", "sj" => "79000000",
        "yt" => "269000000", "ta" => "8000", "bq" => "7150000",
        "cx" => "891640000", "cc" => "891620000", "mf" => "590000000",
        "bl" => "590270000", "eh" => "528800000",
        _ => "",
    };
    if !local.is_empty() {
        return format!("+{code}{local}");
    }
    match code {
        "1" => {
            let area = NANP_AREAS.iter().find(|(cc, _)| *cc == iso).map_or("312", |(_, areas)| areas[0]);
            format!("+1{area}5550100")
        }
        "7" if iso == "kz" => "+77000000000".into(),
        _ => format!("+{code}4000000000"),
    }
}

/// The calling code of a country (ISO 3166 alpha-2, any case): `tw` → `886`.
pub fn calling_code(iso: &str) -> Option<&'static str> {
    let iso = iso.trim();
    COUNTRIES
        .iter()
        .find(|&&(c, _)| c.eq_ignore_ascii_case(iso))
        .map(|&(_, code)| code)
}

/// The main country of a calling code (digits): `886` → `tw`, `1` → `us`.
pub fn country_of_code(code: &str) -> Option<&'static str> {
    let code = code.trim();
    COUNTRIES
        .iter()
        .find(|&&(_, c)| !code.is_empty() && c == code)
        .map(|&(iso, _)| iso)
}

/// The owner's country (ISO 3166 alpha-2) from the country calling code
/// setting; else the country of a connected phone's SIM, else the language's
/// own (never Taiwan unless that is the language,
/// [`crate::settings_store::RuntimeSettings::effective_country_code`]).
pub fn home_region(rt: &crate::settings_store::RuntimeSettings) -> String {
    country_of_code(&rt.effective_country_code())
        .unwrap_or_else(|| rt.default_region())
        .to_string()
}

/// The calling code that starts `digits` (calling codes are prefix-free, so
/// there is at most one) and the digits after it.
fn split_code(digits: &str) -> Option<(&'static str, &str)> {
    (1..=3).filter(|&n| digits.len() > n).find_map(|n| {
        let head = &digits[..n];
        COUNTRIES
            .iter()
            .find(|&&(_, code)| code == head)
            .map(|&(_, code)| (code, &digits[n..]))
    })
}

/// The country of a number with calling code `code` and national digits
/// `national`: the code's main country, except for +1 area codes of other
/// countries and Kazakhstan's +7 6… / +7 7… numbers.
fn country_in_code(code: &str, national: &str) -> Option<&'static str> {
    match code {
        "1" => {
            // A North American number is 10 digits with an area code 2-9xx
            // (0912345678 read on a US SIM is no US number).
            if national.len() != 10 || !national.starts_with(|c: char| ('2'..='9').contains(&c)) {
                return None;
            }
            let area = national.get(..3).unwrap_or("");
            Some(
                NANP_AREAS
                    .iter()
                    .find(|(_, areas)| areas.contains(&area))
                    .map_or("us", |&(iso, _)| iso),
            )
        }
        "7" if national.starts_with('6') || national.starts_with('7') => Some("kz"),
        _ => country_of_code(code),
    }
}

/// Known domestic number length bounds `(min, max)` (without trunk prefix)
/// for countries where numbers are commonly written without a leading `0`.
/// Prevents stripping a leading country-code prefix from a valid domestic
/// number (e.g. Italian `392…`, Indian `912…`, Brazilian `55…`, Kazakh `701…`).
fn domestic_length_bounds(code: &str) -> Option<(usize, usize)> {
    match code {
        "1" => Some((10, 10)),
        "7" => Some((10, 10)),
        "30" => Some((10, 10)),
        "34" => Some((9, 9)),
        "39" => Some((9, 10)),
        "45" => Some((8, 8)),
        "47" => Some((8, 8)),
        "48" => Some((9, 9)),
        "51" => Some((8, 9)),
        "52" => Some((10, 10)),
        "55" => Some((10, 11)),
        "56" => Some((9, 9)),
        "57" => Some((8, 10)),
        "65" => Some((8, 8)),
        "86" => Some((10, 11)),
        "91" => Some((10, 10)),
        "216" => Some((8, 8)),
        "350" => Some((8, 8)),
        "351" => Some((9, 9)),
        "352" => Some((8, 9)),
        "354" => Some((7, 7)),
        "356" => Some((8, 8)),
        "357" => Some((8, 8)),
        "371" => Some((8, 8)),
        "372" => Some((7, 8)),
        "375" => Some((9, 9)),
        "376" => Some((6, 9)),
        "377" => Some((8, 9)),
        "378" => Some((6, 10)),
        "420" => Some((9, 9)),
        "423" => Some((7, 7)),
        "502" | "503" | "504" | "505" | "506" => Some((8, 8)),
        "507" => Some((7, 8)),
        "598" => Some((8, 8)),
        "673" => Some((7, 7)),
        "852" | "853" => Some((8, 8)),
        "960" => Some((7, 7)),
        "965" | "968" | "973" | "974" | "975" => Some((8, 8)),
        _ => None,
    }
}

fn trunk_prefix(iso: &str) -> &'static str {
    match iso {
        "it" | "sm" | "va" => "",
        "ru" | "kz" | "by" => "8",
        "hu" => "06",
        _ => "0",
    }
}

/// Whether calling code `code` never uses a leading `0` trunk prefix on
/// domestic numbers (excludes countries like IT, CN, IN, BR where `0` starts
/// landlines or STD codes).
pub(crate) fn no_trunk_without_zero(iso: &str) -> bool {
    let Some(code) = calling_code(iso) else {
        return false;
    };
    !matches!(code, "39" | "86" | "91" | "55")
        && NO_TRUNK_CODES.iter().any(|&(c, _)| c == code)
}

/// The national significant number of digits dialled inside country `iso`
/// (calling code `code`): without the trunk prefix (`0` in most countries, `8`
/// in Russia, Kazakhstan and Belarus, `06` in Hungary, kept in Italy), and for
/// +1 without the leading `1` of eleven digits. Digits that already start with
/// the country code are stripped only when they exceed domestic length bounds
/// (or, where domestic lengths are not bounded here, are long enough to carry
/// the code).
fn national_number<'a>(code: &str, iso: &str, digits: &'a str) -> &'a str {
    if code == "1" {
        return match digits.strip_prefix('1') {
            Some(rest) if digits.len() == 11 => rest,
            _ => digits,
        };
    }
    let trunk = trunk_prefix(iso);
    if !digits.starts_with('0') {
        if let Some(rest) = digits.strip_prefix(code) {
            let should_strip = match domestic_length_bounds(code) {
                Some((min, max)) => {
                    let unstripped_ok = (min..=max).contains(&digits.len());
                    let stripped_ok = (min..=max).contains(&rest.len())
                        || (iso == "it" && rest.starts_with('0') && (6..=11).contains(&rest.len()))
                        || (code == "52" && rest.starts_with('1') && rest.len() == 11)
                        || (code == "86" && rest.starts_with('0') && (10..=12).contains(&rest.len()))
                        || (trunk == "0"
                            && rest.starts_with('0')
                            && (min..=max).contains(&rest.trim_start_matches('0').len()));
                    (digits.len() > max && stripped_ok) || (!unstripped_ok && stripped_ok)
                }
                None => digits.len() >= code.len() + 8,
            };
            if should_strip {
                return if trunk == "0" && rest.starts_with('0') {
                    rest.strip_prefix('0').unwrap_or(rest)
                } else {
                    rest
                };
            }
        }
    }
    if trunk.is_empty() {
        return digits;
    }
    digits.strip_prefix(trunk).unwrap_or(digits)
}

/// Normalized E.164 string with any stray trunk `0` after the calling code
/// removed (except Italy, which keeps leading `0` on landlines).
pub(crate) fn canonical_e164(raw: &str, region: Option<&str>) -> Option<String> {
    normalize(raw, region).map(|n| {
        let split = calling_code(n.country)
            .and_then(|code| n.e164.strip_prefix('+')?.strip_prefix(code).map(|national| (code, national)));
        match split {
            Some((code, national)) if code != "39" && national.starts_with('0') => {
                format!("+{code}{}", national.trim_start_matches('0'))
            }
            _ => n.e164,
        }
    })
}

/// A caller ID in international form and its country. `+…` and `00…` carry
/// their own country code; any other number is read as dialled inside `region`
/// (the country of the SIM that took the call, ISO 3166 alpha-2), so without a
/// region it has none. Hidden numbers (`unknown`, `private`, empty), service
/// numbers too short to place and unknown country codes: `None`.
pub fn normalize(caller_id: &str, region: Option<&str>) -> Option<CallerNumber> {
    let t = caller_id.trim();
    if t.is_empty() || t.chars().any(char::is_alphabetic) {
        return None;
    }
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    let plus = t.chars().find(|c| c.is_ascii_digit() || *c == '+') == Some('+');
    let international = if plus {
        Some(digits.as_str())
    } else {
        digits.strip_prefix("00")
    };
    let (code, national) = match international {
        Some(rest) => split_code(rest)?,
        None => {
            let iso = region?.trim().to_ascii_lowercase();
            let code = calling_code(&iso)?;
            (code, national_number(code, &iso, &digits))
        }
    };
    let min_digits = if international.is_some() {
        MIN_NATIONAL_DIGITS
    } else if matches!(
        region.map(|r| r.trim().to_ascii_lowercase()).as_deref(),
        Some("ad" | "sm" | "gl" | "fo")
    ) {
        6
    } else {
        MIN_DOMESTIC_NATIONAL_DIGITS
    };
    if national.len() < min_digits || code.len() + national.len() > MAX_DIGITS {
        return None;
    }
    Some(CallerNumber {
        e164: format!("+{code}{national}"),
        country: country_in_code(code, national)?,
    })
}

/// Destination for an errand's conversation, clock and business customs only.
/// Keep SIM selection, international confirmation and number validation on
/// normalize(). Geographic hints must never grant permission to dial.
pub(crate) fn errand_destination(raw: &str, region: Option<&str>) -> Option<CallerNumber> {
    let mut n = normalize(raw, region)?;
    let code = calling_code(n.country)?;
    let local = n.e164.strip_prefix('+')?.strip_prefix(code)?;
    // Distinct ranges checked against Google's libphonenumber metadata.
    // Do not decide by SIM or by a shared mobile range. In particular +212
    // 5288/9 overlaps MA/EH and +590 59027 overlaps BL/MF.
    n.country = match (code, local.len()) {
        ("358", 6..=9) if local.starts_with("18") && matches!(local.as_bytes()[2], b'1'..=b'8') => "ax",
        ("39", 6..=11) if local.starts_with("06698") => "va",
        ("44", 10) if local.starts_with("1481") => "gg",
        ("44", 10) if local.starts_with("1534") => "je",
        ("44", 10) if local.starts_with("1624") || local.starts_with("7624")
            || local.starts_with("7524") || local.starts_with("74576") => "im",
        ("47", 8) if local.starts_with("79") => "sj",
        ("262", 9) if local.starts_with("269") || local.starts_with("2689") || local.starts_with("639")
            || matches!(&local[..5], "70935" | "70936" | "70937") => "yt",
        ("290", 4) if local.starts_with('8') => "ta",
        ("599", 7) if matches!(local.as_bytes()[0], b'3' | b'4' | b'7') => "bq",
        ("61", 9) if local.starts_with("89164") => "cx",
        ("61", 9) if local.starts_with("89162") => "cc",
        ("590", 9) if matches!(&local[..5], "59000" | "59007" | "59009" | "59013" | "59030"
            | "59043" | "59050" | "59056" | "59077" | "59079") => "mf",
        _ => n.country,
    };
    Some(n)
}

/// What kind of line a caller's number is, for the call screens: `mobile`,
/// `toll_free`, `premium`, `hidden` or `unknown`, read with the rules this
/// program already has (the mobile prefixes of the countries whose mobiles
/// can be told apart, and the +1 toll-free and premium codes). Nothing is
/// looked up anywhere: a number those rules do not place is `unknown`.
pub fn number_kind(number: &str, region: Option<&str>) -> &'static str {
    use crate::core_pack::words::appointments::{MOBILE_NUMBERS, NANP_NO_TEXT};
    if crate::is_unknown_or_hidden_caller(number) {
        return "hidden";
    }
    let Some(n) = normalize(number, region) else {
        return "unknown";
    };
    let Some(code) = calling_code(n.country) else {
        return "unknown";
    };
    let Some(national) = n.e164.strip_prefix('+').and_then(|d| d.strip_prefix(code)) else {
        return "unknown";
    };
    // `+886 0912…`: the trunk 0 written after the country code (Italy keeps its 0).
    let national = if code == "39" { national } else { national.trim_start_matches('0') };
    if code == "1" {
        return match national.get(..3) {
            Some("900") if national.len() == 10 => "premium",
            Some(area) if national.len() == 10 && NANP_NO_TEXT.contains(&area) => "toll_free",
            _ => "unknown",
        };
    }
    match MOBILE_NUMBERS.iter().find(|(c, ..)| *c == n.country) {
        Some((_, prefixes, min, max))
            if (*min..=*max).contains(&national.len()) && prefixes.iter().any(|p| national.starts_with(p)) =>
        {
            "mobile"
        }
        _ => "unknown",
    }
}

/// Phone (canonical serial) → the SIM country it reported last.
fn last_sims() -> &'static Mutex<BTreeMap<String, String>> {
    static M: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Remember the SIM country (`sim_country` of `incoming` / `hello`) a phone
/// reported. Anything but two letters is ignored.
pub fn note_sim(phone: &str, iso: &str) {
    let iso = iso.trim().to_ascii_lowercase();
    if iso.len() != 2 || !iso.bytes().all(|b| b.is_ascii_lowercase()) {
        return;
    }
    last_sims()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(phone.to_string(), iso);
}

/// The SIM country a phone reported on its last call (since the agent started).
/// While a call rings the phone may not have said yet; this stands in.
pub fn last_sim(phone: &str) -> Option<String> {
    last_sims()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(phone)
        .cloned()
}

/// Every SIM country the phones have reported since the agent started, sorted,
/// each once (the settings page lists them).
pub fn seen_sims() -> Vec<String> {
    let mut v: Vec<String> = last_sims()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn country(caller: &str, region: Option<&str>) -> Option<&'static str> {
        normalize(caller, region).map(|n| n.country)
    }

    fn e164(caller: &str, region: Option<&str>) -> Option<String> {
        normalize(caller, region).map(|n| n.e164)
    }

    #[test]
    fn numbers_are_read_the_way_the_sim_reads_them() {
        // Taiwan: national forms, +886, 00886, and the digits written without +.
        assert_eq!(
            normalize("0912-345-678", Some("tw")),
            Some(CallerNumber { e164: "+886912345678".to_string(), country: "tw" })
        );
        assert_eq!(e164("(02) 2345-6789", Some("tw")).as_deref(), Some("+886223456789"));
        assert_eq!(e164("+886 912 345 678", None).as_deref(), Some("+886912345678"));
        assert_eq!(e164("00886912345678", Some("us")).as_deref(), Some("+886912345678"));
        assert_eq!(e164("886912345678", Some("tw")).as_deref(), Some("+886912345678"));
        // The same national digits on another SIM belong to that SIM's country.
        assert_eq!(country("0912345678", Some("TW")), Some("tw"));
        assert_eq!(country("0312345678", Some("jp")), Some("jp"));
        // +1: ten digits, or eleven with the leading 1.
        assert_eq!(e164("(202) 555-0143", Some("us")).as_deref(), Some("+12025550143"));
        assert_eq!(e164("1-202-555-0143", Some("us")).as_deref(), Some("+12025550143"));
        assert_eq!(e164("0012025550143", Some("tw")).as_deref(), Some("+12025550143"));
        // Trunk prefixes: 0 almost everywhere, kept in Italy, 8 in Russia.
        assert_eq!(e164("03-1234-5678", Some("jp")).as_deref(), Some("+81312345678"));
        assert_eq!(e164("020 7946 0018", Some("gb")).as_deref(), Some("+442079460018"));
        assert_eq!(e164("06 1234 5678", Some("it")).as_deref(), Some("+390612345678"));
        assert_eq!(e164("8 912 345-67-89", Some("ru")).as_deref(), Some("+79123456789"));
    }

    #[test]
    fn errand_area_hints_do_not_change_dialing_or_guess_shared_mobile_ranges() {
        for cc in ["ax", "va", "gg", "im", "je", "sj", "yt", "ta", "bq", "cx", "cc", "mf"] {
            let raw = routing_example(cc);
            let dial = normalize(&raw, None).unwrap();
            assert_eq!(dial.country, country_of_code(calling_code(cc).unwrap()).unwrap());
            for number in [raw.clone(), raw.replacen('+', "00", 1)] {
                let target = errand_destination(&number, Some("tw")).unwrap();
                assert_eq!(target.e164, dial.e164);
                assert_eq!(target.country, cc);
            }
        }
        for (n, sim, main) in [("+61400000000", "cx", "au"), ("+590690000000", "bl", "gp"),
            ("+358400000000", "ax", "fi"), ("+447700900000", "je", "gb"), ("+212528800000", "eh", "ma")] {
            assert_eq!(errand_destination(n, Some(sim)).unwrap().country, main);
        }
        assert_eq!(errand_destination("01481200000", Some("gb")).unwrap().country, "gg");
    }

    #[test]
    fn shared_calling_codes_go_to_the_right_country() {
        assert_eq!(country("+12025550143", None), Some("us"));
        assert_eq!(country("+14165550123", None), Some("ca"));
        assert_eq!(country("5145550123", Some("us")), Some("ca"));
        // Not a North American number: no area code 2-9xx, or not 10 digits.
        assert_eq!(country("0912345678", Some("us")), None);
        assert_eq!(country("+1091234567", None), None);
        assert_eq!(country("+18765551234", None), Some("jm"));
        assert_eq!(country("+17875551234", None), Some("pr"));
        assert_eq!(country("+18095551234", None), Some("do"));
        assert_eq!(country("+79123456789", None), Some("ru"));
        assert_eq!(country("+77012345678", None), Some("kz"));
        assert_eq!(country("+447700900123", None), Some("gb"));
        assert_eq!(country("+390612345678", None), Some("it"));
    }

    #[test]
    fn other_countries_by_their_code() {
        assert_eq!(country("+8613800138000", Some("tw")), Some("cn"));
        assert_eq!(country("+85291234567", Some("tw")), Some("hk"));
        assert_eq!(country("+85361234567", Some("tw")), Some("mo"));
        assert_eq!(country("+84912345678", Some("tw")), Some("vn"));
        assert_eq!(country("+66812345678", Some("tw")), Some("th"));
        assert_eq!(country("+6281234567890", Some("tw")), Some("id"));
        assert_eq!(country("+81312345678", Some("us")), Some("jp"));
        assert_eq!(country("+821012345678", None), Some("kr"));
        assert_eq!(country("+5215512345678", None), Some("mx"));
        assert_eq!(country("+351912345678", None), Some("pt"));
        assert_eq!(country("+353871234567", None), Some("ie"));
    }

    #[test]
    fn hidden_short_and_unplaceable_numbers_have_no_country() {
        for caller in [
            "", "  ", "unknown", "Private", "anonymous", "-2", "+12", "+1202", "165", "1234", "1999", "55688", "+999123456",
            "+80012345678", "+1 202 555 0143 0000 0000",
        ] {
            assert_eq!(normalize(caller, Some("tw")), None, "{caller}");
        }
        assert_eq!(normalize("411", Some("us")), None);
        assert_eq!(normalize("123456", Some("us")), None);
        assert!(normalize("+8861234", None).is_some());
        // A national number without a region, or a region nobody knows.
        assert_eq!(normalize("0912345678", None), None);
        assert_eq!(normalize("0912345678", Some("zz")), None);
    }

    #[test]
    fn calling_code_table_is_consistent() {
        assert_eq!(calling_code("tw"), Some("886"));
        assert_eq!(calling_code(" US "), Some("1"));
        assert_eq!(calling_code("zz"), None);
        assert_eq!(country_of_code("1"), Some("us"));
        assert_eq!(country_of_code("44"), Some("gb"));
        assert_eq!(country_of_code("886"), Some("tw"));
        assert_eq!(country_of_code(""), None);
        assert_eq!(country_of_code("999"), None);
        let mut seen = std::collections::HashSet::new();
        for &(iso, code) in COUNTRIES {
            assert!(iso.len() == 2 && iso.bytes().all(|b| b.is_ascii_lowercase()), "{iso}");
            assert!(seen.insert(iso), "{iso} twice");
            assert!(
                (1..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit()),
                "{code}"
            );
            // Prefix-free: a number has one way to be read.
            for &(_, other) in COUNTRIES {
                assert!(other == code || !other.starts_with(code), "{code} starts {other}");
            }
        }
        assert_eq!(countries().count(), COUNTRIES.len());
        for &(iso, areas) in NANP_AREAS {
            assert_eq!(calling_code(iso), Some("1"), "{iso}");
            for area in areas {
                assert!(area.len() == 3 && area.bytes().all(|b| b.is_ascii_digit()), "{area}");
            }
        }
    }

    #[test]
    fn a_phone_keeps_its_last_sim() {
        note_sim("phone-region-test-a", "us");
        note_sim("phone-region-test-a", " TW ");
        assert_eq!(last_sim("phone-region-test-a").as_deref(), Some("tw"));
        assert_eq!(last_sim("phone-region-test-none"), None);
        note_sim("phone-region-test-b", "usa");
        note_sim("phone-region-test-b", "");
        assert_eq!(last_sim("phone-region-test-b"), None);
        let seen = seen_sims();
        assert!(seen.contains(&"tw".to_string()));
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn numbers_dialled_at_home_follow_each_countrys_own_rules() {
        // No trunk prefix: the national number as it is.
        for (code, digits) in [
            ("86", "13800138000"),
            ("34", "612345678"),
            ("34", "915551234"),
            ("351", "912345678"),
            ("65", "91234567"),
            ("852", "91234567"),
            ("7", "89121234567"),
            ("7", "9121234567"),
            ("1", "2025550143"),
            ("39", "3123456789"),
        ] {
            assert!(dialled_at_home(code, digits), "+{code} {digits}");
        }
        // The trunk 0, or the country code without its plus, anywhere.
        for (code, digits) in [("886", "0912345678"), ("81", "09012345678"), ("49", "015112345678"), ("886", "886912345678"), ("86", "01012345678")] {
            assert!(dialled_at_home(code, digits), "+{code} {digits}");
        }
        // Countries with a trunk 0 keep the rule: bare digits are cut off; so
        // is a number too short to be a whole one where there is no trunk.
        for (code, digits) in [
            ("886", "912345678"),
            ("886", "223456789"),
            ("81", "9012345678"),
            ("49", "15112345678"),
            ("82", "1012345678"),
            ("44", "7912345678"),
            ("34", "1234"),
            ("86", "138001"),
            ("65", "9123"),
            ("91", "987654321"),
            ("91", "912345678"),
        ] {
            assert!(!dialled_at_home(code, digits), "+{code} {digits}");
        }
        assert!(dialled_at_home("91", "9876543210"));
        assert!(dialled_at_home("91", "9123456789"));
        assert!(dialled_at_home("91", "01123456789"));
        assert!(dialled_at_home("45", "45123456"));
        assert!(dialled_at_home("47", "47123456"));
        for &(code, _) in NO_TRUNK_CODES {
            assert!(country_of_code(code).is_some(), "unknown no-trunk code {code}");
        }
    }

    #[test]
    fn table_driven_international_and_domestic_prefix_cases() {
        let cases: &[(&str, Option<&str>, Option<(&str, &str)>)] = &[
            // Taiwan: mobile, 9-digit Taipei landline (02), 8-digit Kaohsiung (07) / Miaoli (037)
            ("0912-345-678", Some("tw"), Some(("+886912345678", "tw"))),
            ("+886 912 345 678", None, Some(("+886912345678", "tw"))),
            ("00886912345678", Some("jp"), Some(("+886912345678", "tw"))),
            ("02-2345-6789", Some("tw"), Some(("+886223456789", "tw"))),
            ("+886 2 2345 6789", None, Some(("+886223456789", "tw"))),
            ("00886223456789", Some("us"), Some(("+886223456789", "tw"))),
            ("07-234-5678", Some("tw"), Some(("+88672345678", "tw"))),
            ("+88672345678", None, Some(("+88672345678", "tw"))),
            ("0088672345678", Some("us"), Some(("+88672345678", "tw"))),
            ("88672345678", Some("tw"), Some(("+88672345678", "tw"))),
            ("037-123456", Some("tw"), Some(("+88637123456", "tw"))),
            ("+88637123456", None, Some(("+88637123456", "tw"))),
            ("0088637123456", Some("us"), Some(("+88637123456", "tw"))),
            // US (+1)
            ("2025550143", Some("us"), Some(("+12025550143", "us"))),
            ("1-202-555-0143", Some("us"), Some(("+12025550143", "us"))),
            ("+12025550143", None, Some(("+12025550143", "us"))),
            ("0012025550143", Some("tw"), Some(("+12025550143", "us"))),
            // Japan (+81)
            ("090-1234-5678", Some("jp"), Some(("+819012345678", "jp"))),
            ("+819012345678", None, Some(("+819012345678", "jp"))),
            ("00819012345678", Some("tw"), Some(("+819012345678", "jp"))),
            ("81312345678", Some("jp"), Some(("+81312345678", "jp"))),
            // UK (+44)
            ("07700 900123", Some("gb"), Some(("+447700900123", "gb"))),
            ("+447700900123", None, Some(("+447700900123", "gb"))),
            ("00447700900123", Some("tw"), Some(("+447700900123", "gb"))),
            ("442079460018", Some("gb"), Some(("+442079460018", "gb"))),
            // Italy (+39): 9-10 digit mobiles starting 39x must NOT strip 39; 11-12 digit unplussed international DOES strip 39; landline keeps leading 0
            ("3921234567", Some("it"), Some(("+393921234567", "it"))),
            ("392123456", Some("it"), Some(("+39392123456", "it"))),
            ("393921234567", Some("it"), Some(("+393921234567", "it"))),
            ("39312345678", Some("it"), Some(("+39312345678", "it"))),
            ("0612345678", Some("it"), Some(("+390612345678", "it"))),
            ("390612345678", Some("it"), Some(("+390612345678", "it"))),
            ("+393921234567", None, Some(("+393921234567", "it"))),
            ("00390612345678", Some("tw"), Some(("+390612345678", "it"))),
            // India (+91): 10-digit mobile starting 91 must NOT strip 91; 12-digit unplussed DOES strip 91
            ("9123456789", Some("in"), Some(("+919123456789", "in"))),
            ("9876543210", Some("in"), Some(("+919876543210", "in"))),
            ("919123456789", Some("in"), Some(("+919123456789", "in"))),
            ("01123456789", Some("in"), Some(("+911123456789", "in"))),
            ("+919123456789", None, Some(("+919123456789", "in"))),
            ("00919876543210", Some("tw"), Some(("+919876543210", "in"))),
            // Brazil (+55): 10-11 digit domestic with area code 55 must NOT strip 55; 12-13 digit unplussed DOES strip 55
            ("55991234567", Some("br"), Some(("+5555991234567", "br"))),
            ("5532123456", Some("br"), Some(("+555532123456", "br"))),
            ("5555991234567", Some("br"), Some(("+5555991234567", "br"))),
            ("+5555991234567", None, Some(("+5555991234567", "br"))),
            ("005511991234567", Some("tw"), Some(("+5511991234567", "br"))),
            // Kazakhstan (+7): 10-digit domestic starting 7 must NOT strip 7; 11-digit DOES strip 7
            ("7012345678", Some("kz"), Some(("+77012345678", "kz"))),
            ("87012345678", Some("kz"), Some(("+77012345678", "kz"))),
            ("77012345678", Some("kz"), Some(("+77012345678", "kz"))),
            ("+77012345678", None, Some(("+77012345678", "kz"))),
            ("0077012345678", Some("tw"), Some(("+77012345678", "kz"))),
            // Singapore (+65)
            ("65123456", Some("sg"), Some(("+6565123456", "sg"))),
            ("6565123456", Some("sg"), Some(("+6565123456", "sg"))),
            ("+6591234567", None, Some(("+6591234567", "sg"))),
            ("006591234567", Some("tw"), Some(("+6591234567", "sg"))),
            // Hong Kong (+852)
            ("85212345", Some("hk"), Some(("+85285212345", "hk"))),
            ("91234567", Some("hk"), Some(("+85291234567", "hk"))),
            ("85291234567", Some("hk"), Some(("+85291234567", "hk"))),
            ("+85291234567", None, Some(("+85291234567", "hk"))),
            ("0085291234567", Some("tw"), Some(("+85291234567", "hk"))),
            // Denmark (+45)
            ("45123456", Some("dk"), Some(("+4545123456", "dk"))),
            ("4545123456", Some("dk"), Some(("+4545123456", "dk"))),
            ("+4545123456", None, Some(("+4545123456", "dk"))),
            ("004545123456", Some("tw"), Some(("+4545123456", "dk"))),
        ];
        for &(raw, region, want) in cases {
            let got = normalize(raw, region);
            let want = want.map(|(e, c)| CallerNumber { e164: e.to_string(), country: c });
            assert_eq!(got, want, "raw={raw:?} region={region:?}");
        }
    }

    /// Mobiles where the rules tell them apart, +1 toll-free and premium
    /// codes, hidden numbers; anything else is not guessed.
    #[test]
    fn number_kind_uses_only_the_rules_it_has() {
        let cases: &[(&str, Option<&str>, &str)] = &[
            ("0912345678", Some("tw"), "mobile"),
            ("+886 912 345 678", None, "mobile"),
            ("+886 0912 345 678", None, "mobile"),
            ("0223456789", Some("tw"), "unknown"),
            ("09012345678", Some("jp"), "mobile"),
            ("0312345678", Some("jp"), "unknown"),
            ("+82 10 1234 5678", None, "mobile"),
            ("+1 800 555 0100", None, "toll_free"),
            ("(888) 555-0100", Some("us"), "toll_free"),
            ("+1 900 555 0100", None, "premium"),
            ("+1 555 0100", None, "unknown"),
            ("+1 202 555 0143", None, "unknown"),
            ("", Some("tw"), "hidden"),
            ("anonymous", None, "hidden"),
            ("Private", Some("us"), "hidden"),
        ];
        for &(number, region, want) in cases {
            assert_eq!(number_kind(number, region), want, "{number:?} {region:?}");
        }
    }
}
