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
    // +52 1 and ten digits: a Mexican mobile as it was dialled from abroad until 2019. Its
    // area code comes after that 1.
    let without_one;
    let digits = if digits.len() == 13 && digits.starts_with("521") {
        without_one = format!("52{}", &digits[3..]);
        without_one.as_str()
    } else {
        digits
    };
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
    // Mexico: the area code (two digits for Guadalajara, Mexico City and Monterrey, else
    // three) is a town's, for a mobile as for a land line. Central time has kept no summer
    // time since 2022 and takes in Chihuahua but for its border; Quintana Roo, the Pacific
    // states, Sonora and Baja California keep clocks of their own. Left out, and so not
    // placed: a code with a town of a municipality that keeps the clock across the border
    // (656, 626, 636, 867, 868, 899 and others) or of Bahía de Banderas (322, 327, 329), and
    // one that lies in two states of different clocks (615, 653, 983, 997).
    (12..=12, "52220 52221 52222 52223 52224 52225 52226 52227 52228 52229 52231 52232 52233 52235 52236 52237 52238 52241 52243 52244 52245 52246 52247 52248 52249 52271 52272 52273 52274 52275 52276 52278 52279 52281 52282 52283 52284 52285 52287 52288 52294 52296 52297 52312 52313 52314 52315 52316 52317 52321 52326 52328 5233 52341 52342 52343 52344 52345 52346 52347 52348 52349 52351 52352 52353 52354 52355 52356 52357 52358 52359 52371 52372 52373 52374 52375 52376 52377 52378 52381 52382 52383 52384 52385 52386 52387 52388 52391 52392 52393 52394 52395 52411 52412 52413 52414 52415 52417 52418 52419 52421 52422 52423 52424 52425 52426 52427 52428 52429 52431 52432 52433 52434 52435 52436 52437 52438 52440 52441 52442 52443 52444 52445 52446 52447 52448 52449 52451 52452 52453 52454 52455 52456 52457 52458 52459 52461 52462 52463 52464 52465 52466 52467 52468 52469 52471 52472 52473 52474 52475 52476 52477 52478 52479 52481 52482 52483 52485 52486 52487 52488 52489 52492 52493 52494 52495 52496 52498 52499 5255 5256 52588 52591 52592 52593 52594 52595 52596 52597 52599 52614 52618 52621 52625 52627 52628 52629 52635 52639 52648 52649 52652 52671 52674 52675 52676 52677 52711 52712 52713 52714 52715 52716 52717 52718 52719 52721 52722 52723 52724 52725 52726 52727 52728 52729 52731 52732 52733 52734 52735 52736 52737 52738 52739 52741 52742 52743 52744 52745 52746 52747 52748 52749 52751 52753 52754 52755 52756 52757 52758 52759 52761 52762 52763 52764 52765 52766 52767 52768 52769 52771 52772 52773 52774 52775 52776 52777 52778 52779 52781 52782 52783 52784 52785 52786 52789 52791 52797 5281 52821 52823 52824 52825 52826 52828 52829 52831 52832 52833 52834 52835 52836 52841 52842 52844 52845 52846 52861 52864 52866 52872 52892 52913 52914 52916 52917 52918 52919 52921 52922 52923 52924 52932 52933 52934 52936 52937 52938 52951 52953 52954 52958 52961 52962 52963 52964 52965 52966 52967 52968 52969 52971 52972 52981 52982 52985 52986 52988 52991 52992 52993 52994 52995 52996 52999", ZoneRule { name: "America/Mexico_City", rule: "CST6" }),
    (12..=12, "52984 52987 52998", ZoneRule { name: "America/Cancun", rule: "EST5" }),
    (12..=12, "52311 52319 52323 52324 52325 52389 52612 52613 52624 52667 52668 52669 52672 52673 52687 52694 52695 52696 52697 52698", ZoneRule { name: "America/Mazatlan", rule: "MST7" }),
    (12..=12, "52622 52623 52631 52632 52633 52634 52637 52638 52641 52642 52643 52644 52645 52647 52651 52662", ZoneRule { name: "America/Hermosillo", rule: "MST7" }),
    (12..=12, "52616 52646 52658 52661 52663 52664 52665 52686", ZoneRule { name: "America/Tijuana", rule: "PST8PDT,M3.2.0,M11.1.0" }),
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

    /// A Mexican number is placed by its area code, with the 1 of an old mobile number or
    /// without; a code on the border, one in two states of different clocks and one that is
    /// no area code at all are not placed.
    #[test]
    fn tz_rule_mexico_is_placed_by_its_area_code() {
        let zone = |number: &str| prefix_rule(number).flatten().map(|z| (z.name, z.rule));
        for (number, name, rule) in [
            ("+525512345678", "America/Mexico_City", "CST6"),
            ("+523312345678", "America/Mexico_City", "CST6"),
            ("+528112345678", "America/Mexico_City", "CST6"),
            ("+529511234567", "America/Mexico_City", "CST6"),
            ("+526141234567", "America/Mexico_City", "CST6"),
            ("+529991234567", "America/Mexico_City", "CST6"),
            ("+529981234567", "America/Cancun", "EST5"),
            ("+526691234567", "America/Mazatlan", "MST7"),
            ("+526621234567", "America/Hermosillo", "MST7"),
            ("+526641234567", "America/Tijuana", "PST8PDT,M3.2.0,M11.1.0"),
        ] {
            assert_eq!(zone(number), Some((name, rule)), "{number}");
            assert_eq!(zone(&number.replacen("+52", "+521", 1)), Some((name, rule)), "{number} with the 1 of a mobile");
        }
        for number in ["+526561234567", "+528991234567", "+523221234567", "+529831234567", "+529521234567", "+5219521234567", "+52195212345", "+5255123456"] {
            assert_eq!(zone(number), None, "{number}");
        }
        assert_eq!(zone("+12125550100").map(|z| z.0), Some("America/New_York"));
    }
}

