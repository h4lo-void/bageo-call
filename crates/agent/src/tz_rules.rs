// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which clock a called number keeps, without reading the system's zoneinfo.
//!
//! A Windows install has no `/usr/share/zoneinfo`. Android has its own tzdata
//! only when the process is given the Android paths; Docker images that install
//! `tzdata` have the system files. The rules here are the fallback, and the
//! only source for which zone a +1 area code is in (the United States has many
//! clocks, so the country alone is not enough). That zone's clock still comes
//! from the system files when they are at least as new as [`CHECKED_AGAINST`].

mod single {
    include!("tz_single.rs");
}

/// The tz database release the rules here were last checked against. Older
/// system files still have the clocks these rules replaced.
pub(crate) const CHECKED_AGAINST: &str = "2026f";

/// A zone name and the POSIX rule that gives its offset.
#[derive(Clone, Copy)]
pub(crate) struct ZoneRule {
    pub name: &'static str,
    pub rule: &'static str,
}

const EAST: ZoneRule = ZoneRule { name: "America/New_York", rule: "EST5EDT,M3.2.0,M11.1.0" };
const CENTRAL: ZoneRule = ZoneRule { name: "America/Chicago", rule: "CST6CDT,M3.2.0,M11.1.0" };
const MOUNTAIN: ZoneRule = ZoneRule { name: "America/Denver", rule: "MST7MDT,M3.2.0,M11.1.0" };
const PACIFIC: ZoneRule = ZoneRule { name: "America/Los_Angeles", rule: "PST8PDT,M3.2.0,M11.1.0" };
const ARIZONA: ZoneRule = ZoneRule { name: "America/Phoenix", rule: "MST7" };
const ALASKA: ZoneRule = ZoneRule { name: "America/Anchorage", rule: "AKST9AKDT,M3.2.0,M11.1.0" };
const HAWAII: ZoneRule = ZoneRule { name: "Pacific/Honolulu", rule: "HST10" };
const ATLANTIC: ZoneRule = ZoneRule { name: "America/Halifax", rule: "AST4ADT,M3.2.0,M11.1.0" };
const NEWFOUNDLAND: ZoneRule = ZoneRule { name: "America/St_Johns", rule: "NST3:30NDT,M3.2.0,M11.1.0" };
const SASKATCHEWAN: ZoneRule = ZoneRule { name: "America/Regina", rule: "CST6" };
// British Columbia, Alberta and Manitoba sprang forward on 2026-03-08 for the
// last time and keep that clock all year (tzdb 2026b, 2026c, 2026e).
const BRITISH_COLUMBIA: ZoneRule = ZoneRule { name: "America/Vancouver", rule: "MST7" };
const ALBERTA: ZoneRule = ZoneRule { name: "America/Edmonton", rule: "CST6" };
const MANITOBA: ZoneRule = ZoneRule { name: "America/Winnipeg", rule: "EST5" };
const SYDNEY: ZoneRule = ZoneRule { name: "Australia/Sydney", rule: "AEST-10AEDT,M10.1.0,M4.1.0/3" };
const BRISBANE: ZoneRule = ZoneRule { name: "Australia/Brisbane", rule: "AEST-10" };

fn listed(codes: &str, area: &str) -> bool {
    codes.split(' ').any(|c| c == area)
}

/// +1 area code to a clock. Codes missing here (a new overlay, or one split
/// across two clocks) are unknown, not guessed.
fn nanp(area: &str) -> Option<&'static ZoneRule> {
    // Eastern: New York and the rest of the eastern seaboard, plus Ontario and Quebec.
    const EAST_CODES: &str = "201 202 203 207 212 215 216 220 223 226 229 231 234 239 240 248 249 252 267 269 272 276 289 301 302 304 305 315 317 321 330 332 336 339 343 347 351 352 365 380 382 386 401 404 407 410 412 413 416 418 419 434 437 438 440 443 450 463 470 475 478 484 508 513 514 516 517 518 519 540 551 561 570 571 579 581 585 586 603 607 609 610 613 614 616 617 631 646 647 667 678 680 703 704 705 706 716 717 718 724 727 732 734 740 754 757 765 770 772 774 781 786 802 803 804 812 813 814 819 828 843 845 848 850 856 857 860 862 863 864 865 873 878 904 905 906 908 910 912 914 917 919 929 930 934 937 941 947 954 959 973 978 980 984";
    // Central: Chicago, Texas (except El Paso), the plains.
    const CENTRAL_CODES: &str = "210 214 217 218 219 224 225 228 251 254 256 262 274 281 309 312 314 316 318 319 320 325 331 334 337 346 361 402 405 409 414 417 430 432 469 479 501 504 507 512 515 531 534 539 557 563 573 580 601 605 608 612 615 618 620 629 630 636 641 651 660 662 682 701 708 712 713 715 726 730 731 737 763 769 773 779 785 806 815 816 817 830 832 847 870 872 901 903 913 918 920 931 936 940 945 952 956 972 979 985";
    // Mountain, with summer time. Arizona is listed separately (no summer time).
    const MOUNTAIN_CODES: &str = "208 303 307 385 406 435 505 575 719 720 801 915 970 983";
    const ARIZONA_CODES: &str = "480 520 602 623 928";
    // Pacific: California, Washington, Oregon, Nevada.
    const PACIFIC_CODES: &str = "206 209 213 253 279 310 323 341 360 408 415 424 425 442 458 503 509 510 530 541 559 562 564 619 626 628 650 657 661 669 702 707 714 725 747 760 775 805 818 820 831 840 858 909 916 925 949 951 971";
    // 604 is the Lower Mainland; the others cover the whole province, where
    // the East Kootenays follow Alberta and so are an hour ahead.
    const BC_CODES: &str = "236 250 257 604 672 778";
    const ALBERTA_CODES: &str = "368 403 587 780 825";
    const MANITOBA_CODES: &str = "204 431";
    const ATLANTIC_CODES: &str = "428 506 782 902";
    const NEWFOUNDLAND_CODES: &str = "709";
    const SASK_CODES: &str = "306 474 639";
    const ALASKA_CODES: &str = "907";
    const HAWAII_CODES: &str = "808";
    if listed(EAST_CODES, area) {
        Some(&EAST)
    } else if listed(CENTRAL_CODES, area) {
        Some(&CENTRAL)
    } else if listed(MOUNTAIN_CODES, area) {
        Some(&MOUNTAIN)
    } else if listed(ARIZONA_CODES, area) {
        Some(&ARIZONA)
    } else if listed(PACIFIC_CODES, area) {
        Some(&PACIFIC)
    } else if listed(BC_CODES, area) {
        Some(&BRITISH_COLUMBIA)
    } else if listed(ALBERTA_CODES, area) {
        Some(&ALBERTA)
    } else if listed(MANITOBA_CODES, area) {
        Some(&MANITOBA)
    } else if listed(ATLANTIC_CODES, area) {
        Some(&ATLANTIC)
    } else if listed(NEWFOUNDLAND_CODES, area) {
        Some(&NEWFOUNDLAND)
    } else if listed(SASK_CODES, area) {
        Some(&SASKATCHEWAN)
    } else if listed(ALASKA_CODES, area) {
        Some(&ALASKA)
    } else if listed(HAWAII_CODES, area) {
        Some(&HAWAII)
    } else {
        None
    }
}

/// Countries whose zones do not agree, so a number needs a finer rule.
const MULTIZONE: &[&str] = &["au", "br", "ca", "cl", "cn", "ec", "es", "gl", "id", "mx", "nz", "pt", "ru", "ua", "us"];

pub(crate) fn is_multizone(iso: &str) -> bool {
    MULTIZONE.iter().any(|c| c.eq_ignore_ascii_case(iso))
}

/// The clock of an E.164 number when the country alone is not enough.
/// None: not a number this table places (the caller still tries the country).
/// `Some(None)`: it is a +1 or Australian number and the prefix is not in the table.
pub(crate) fn prefix_rule(e164: &str) -> Option<Option<ZoneRule>> {
    let digits = e164.strip_prefix('+').unwrap_or(e164);
    if let Some(national) = digits.strip_prefix('1') {
        if national.len() >= 3 && national.as_bytes()[0].is_ascii_digit() {
            let area = &national[..3];
            return Some(nanp(area).copied());
        }
    }
    if let Some(national) = digits.strip_prefix("61") {
        // Land lines only. A mobile (4…) can be in any state.
        return Some(match national.as_bytes().first() {
            Some(b'2') | Some(b'3') => Some(SYDNEY),
            Some(b'7') => Some(BRISBANE),
            Some(_) => None,
            None => None,
        });
    }
    // Only selected geographic ranges. An unlisted area or a mobile number
    // cannot be placed by the country's largest city. Length includes the code.
    let in_area = |areas: &str| areas.split_ascii_whitespace().any(|p| digits.starts_with(p));
    AREA_ZONES
        .iter()
        .find(|(lengths, areas, _)| lengths.contains(&digits.len()) && in_area(areas))
        .map(|&(_, _, zone)| Some(zone))
}

/// Geographic ranges of countries with more than one clock: the number's
/// length (country code included), its prefixes and their zone. The first that
/// fits is taken.
const AREA_ZONES: &[(std::ops::RangeInclusive<usize>, &str, ZoneRule)] = &[
    (11..=11, "34822 34828 34922 34928", ZoneRule { name: "Atlantic/Canary", rule: "WET0WEST,M3.5.0/1,M10.5.0" }),
    (11..=11, "3491 3493 34815", ZoneRule { name: "Europe/Madrid", rule: "CET-1CEST,M3.5.0,M10.5.0/3" }),
    (12..=12, "351292 351295 351296", ZoneRule { name: "Atlantic/Azores", rule: "<-01>1<+00>,M3.5.0/0,M10.5.0/1" }),
    (12..=12, "35121 35122", ZoneRule { name: "Europe/Lisbon", rule: "WET0WEST,M3.5.0/1,M10.5.0" }),
    (12..=12, "351291", ZoneRule { name: "Atlantic/Madeira", rule: "WET0WEST,M3.5.0/1,M10.5.0" }),
    (11..=11, "7495 7499 7812", ZoneRule { name: "Europe/Moscow", rule: "MSK-3" }),
    (11..=11, "7423", ZoneRule { name: "Asia/Vladivostok", rule: "<+10>-10" }),
    (12..=12, "8610 8620 8621 8622 8623 8624 8625 8627 8628 8629", ZoneRule { name: "Asia/Shanghai", rule: "CST-8" }),
    (13..=13, "86755", ZoneRule { name: "Asia/Shanghai", rule: "CST-8" }),
    // +64, a one-digit area and seven digits (the North Island's land lines).
    (10..=10, "644 646 647 649", ZoneRule { name: "Pacific/Auckland", rule: "NZST-12NZDT,M9.5.0,M4.1.0/3" }),
    (11..=13, "6221 6231", ZoneRule { name: "Asia/Jakarta", rule: "WIB-7" }),
    (11..=12, "62361", ZoneRule { name: "Asia/Makassar", rule: "WITA-8" }),
    (12..=12, "5255 5233 5281", ZoneRule { name: "America/Mexico_City", rule: "CST6" }),
    // Brazil: the area code is the state's, for a mobile (nine digits after it) as for a
    // land line (eight), and no state has kept a summer time since 2019. 97, the inland of
    // Amazonas, keeps two clocks and is left out.
    (12..=13, "5511 5512 5513 5514 5515 5516 5517 5518 5519 5521 5522 5524 5527 5528 5531 5532 5533 5534 5535 5537 5538 5541 5542 5543 5544 5545 5546 5547 5548 5549 5551 5553 5554 5555 5561 5562 5564", ZoneRule { name: "America/Sao_Paulo", rule: "<-03>3" }),
    (12..=13, "5563", ZoneRule { name: "America/Araguaina", rule: "<-03>3" }),
    (12..=13, "5571 5573 5574 5575 5577", ZoneRule { name: "America/Bahia", rule: "<-03>3" }),
    (12..=13, "5579 5582", ZoneRule { name: "America/Maceio", rule: "<-03>3" }),
    (12..=13, "5581 5587", ZoneRule { name: "America/Recife", rule: "<-03>3" }),
    (12..=13, "5583 5584 5585 5586 5588 5589 5598 5599", ZoneRule { name: "America/Fortaleza", rule: "<-03>3" }),
    (12..=13, "5591 5594 5596", ZoneRule { name: "America/Belem", rule: "<-03>3" }),
    (12..=13, "5593", ZoneRule { name: "America/Santarem", rule: "<-03>3" }),
    (12..=13, "5565 5566", ZoneRule { name: "America/Cuiaba", rule: "<-04>4" }),
    (12..=13, "5567", ZoneRule { name: "America/Campo_Grande", rule: "<-04>4" }),
    (12..=13, "5569", ZoneRule { name: "America/Porto_Velho", rule: "<-04>4" }),
    (12..=13, "5592", ZoneRule { name: "America/Manaus", rule: "<-04>4" }),
    (12..=13, "5595", ZoneRule { name: "America/Boa_Vista", rule: "<-04>4" }),
    (12..=13, "5568", ZoneRule { name: "America/Rio_Branco", rule: "<-05>5" }),
    (11..=11, "5932 5933 5934 5936 5937", ZoneRule { name: "America/Guayaquil", rule: "<-05>5" }),
    (11..=11, "97611 97621", ZoneRule { name: "Asia/Ulaanbaatar", rule: "<+08>-8" }),
];

/// The built-in rule of a zone name ("America/New_York", "Asia/Taipei",
/// "Europe/Madrid"): an area code's clock, a geographic range's of a country
/// with more than one, or a one-clock country's. None for any other zone.
pub(crate) fn rule_by_zone(name: &str) -> Option<ZoneRule> {
    const NAMED: [ZoneRule; 15] =
        [EAST, CENTRAL, MOUNTAIN, PACIFIC, ARIZONA, ALASKA, HAWAII, ATLANTIC, NEWFOUNDLAND, SASKATCHEWAN, BRITISH_COLUMBIA, ALBERTA, MANITOBA, SYDNEY, BRISBANE];
    NAMED
        .iter()
        .copied()
        .chain(AREA_ZONES.iter().map(|&(_, _, zone)| zone))
        .chain(single::SINGLE.iter().map(|&(_, name, rule)| ZoneRule { name, rule }))
        .find(|r| r.name == name)
}

/// The one clock of a country, from the built-in table. None when the country
/// has more than one, or is not in the table.
pub(crate) fn single_rule(iso: &str) -> Option<ZoneRule> {
    // Telephone regions without their own entry in zone.tab.
    let iso = match iso {
        "ac" | "ta" => "sh",
        "xk" => "rs",
        _ => iso,
    };
    single::SINGLE
        .iter()
        .find(|&&(cc, _, _)| cc.eq_ignore_ascii_case(iso))
        .map(|&(_, name, rule)| ZoneRule { name, rule })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every zone a number is placed in by its prefix is found again by name,
    /// with the same rule.
    #[test]
    fn tz_rule_by_zone_knows_every_zone_a_prefix_gives() {
        for number in ["+12125550100", "+61212345678", "+61712345678", "+34912345678", "+862112345678", "+351212345678", "+525512345678", "+551112345678", "+6491234567", "+74951234567", "+622112345678"] {
            let Some(Some(zone)) = prefix_rule(number) else { panic!("{number}") };
            let found = rule_by_zone(zone.name).unwrap_or_else(|| panic!("{}", zone.name));
            assert_eq!(found.rule, zone.rule, "{number}");
        }
        for (_, _, zone) in AREA_ZONES {
            assert_eq!(rule_by_zone(zone.name).map(|r| r.rule), Some(zone.rule), "{}", zone.name);
        }
        assert_eq!(rule_by_zone("Asia/Taipei").map(|r| r.rule), single_rule("tw").map(|r| r.rule));
        assert!(rule_by_zone("Mars/Olympus_Mons").is_none());
    }
}

