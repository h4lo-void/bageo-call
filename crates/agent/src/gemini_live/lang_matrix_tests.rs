// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Multi-script coverage and dialect-country regression for [`call_lang_plan_chosen`].
//! Numbers are obviously fake. Expected values lock what main does now.

use super::{call_lang_plan_chosen, CallLangPlan, Cantonese};
use crate::locale::Lang;
use crate::prompts::Dialect;
use std::collections::BTreeMap;

fn ext(code: &str) -> Lang {
    Lang::Ext(crate::locale::Ext::from_code(code).unwrap())
}

type OpeningCase = (&'static str, Option<Lang>, Option<&'static str>, Option<Dialect>);

fn plan(number: &str, sim: Option<&str>, lang: Lang, home_code: &str) -> CallLangPlan {
    call_lang_plan_chosen(number, sim, lang, home_code, &BTreeMap::new(), &Cantonese::default())
}

/// Gives this test thread the default settings with `home_country` set, and puts
/// back what the thread had when dropped, including on a failed assertion. Only
/// this thread sees it, so tests that save settings in parallel cannot change it.
struct HomeGuard(Option<crate::locale::Active>);

impl HomeGuard {
    fn set(country: Option<&str>) -> Self {
        let next = crate::locale::Active {
            home_country: country.map(str::to_string),
            ..Default::default()
        };
        Self(crate::locale::set_thread_active(Some(next)))
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        crate::locale::set_thread_active(self.0.take());
    }
}

fn with_home<T>(country: Option<&str>, f: impl FnOnce() -> T) -> T {
    let _guard = HomeGuard::set(country);
    f()
}

/// A number from a country of each writing system, on a Taiwan SIM, setting
/// Traditional Chinese. Countries of the nine settings languages open in that
/// language (Chinese does not switch variant). The others open the local way.
#[test]
fn each_scripts_country_keeps_its_opening() {
    // (number, opening, local-hello code, dialect)
    let cases: [OpeningCase; 18] = [
        ("0912000099", None, None, None),             // Han, traditional (Taiwan)
        ("+8613800000099", None, None, None),         // Han, simplified (mainland)
        ("+81300001111", Some(Lang::Ja), None, None), // kana
        ("+82200001111", Some(Lang::Ko), None, None), // hangul
        ("+12025550199", Some(Lang::En), None, None), // Latin, English
        ("+34915550199", Some(Lang::Es), None, None), // Latin, Spanish
        ("+33100000099", Some(Lang::Fr), None, None), // Latin, French
        ("+493000000099", Some(Lang::De), None, None), // Latin, German
        ("+351210000099", Some(Lang::Pt), None, None), // Latin, Portuguese
        ("+390612340099", None, Some("it"), None),    // Latin, Italian
        ("+6281200000099", None, Some("id"), Some(Dialect::Javanese)), // Latin, Indonesian
        ("+84910000099", None, Some("vi"), None),     // Latin, Vietnamese
        ("+74950000099", None, Some("ru"), None),     // Cyrillic
        ("+302100000099", None, Some("el"), None),    // Greek
        ("+20212345099", None, Some("ar"), Some(Dialect::Egyptian)), // Arabic
        ("+972500000099", None, Some("he"), None),    // Hebrew
        ("+919800000099", None, Some("en"), None),    // Devanagari country; pack opens in English
        ("+6620000099", None, Some("th"), None),      // Thai
    ];
    for (number, opening, hello, dialect) in cases {
        let p = with_home(None, || plan(number, Some("tw"), Lang::ZhTw, "886"));
        assert_eq!(p.opening, opening, "{number}");
        assert_eq!(p.local_hello.as_ref().map(|h| h.code.as_str()), hello, "{number}");
        assert_eq!(p.dialect, dialect, "{number}");
        assert!(!p.cantonese, "{number}");
    }
}

/// Dialect is the country's, never the region's: Sudan is not Egyptian Arabic,
/// Liechtenstein is not Swiss German. A shared calling code (`+1`, `+7`) that
/// does not place a country falls back to the owner's country. An explicit
/// home country wins over the calling code.
#[test]
fn dialect_uses_the_country_not_its_region() {
    let ar = ext("ar");
    let none = |number: &str, sim: Option<&str>, lang: Lang, home: &str| {
        with_home(None, || plan(number, sim, lang, home).dialect)
    };
    // A Sudan number is not Egypt's variety, on any SIM, in Arabic or Chinese.
    assert_eq!(none("+249912340099", Some("tw"), Lang::ZhTw, "886"), None);
    assert_eq!(none("+249912340099", Some("eg"), ar, "20"), None);
    assert_eq!(none("+249912340099", None, ar, "20"), None);
    // A Liechtenstein number is not Swiss German, even on a Swiss SIM.
    assert_eq!(none("+4232345099", Some("ch"), Lang::De, "41"), None);
    assert_eq!(none("+4232345099", Some("tw"), Lang::ZhTw, "886"), None);
    // The matching country still is. Locks the negative cases against a vacuous None.
    assert_eq!(none("+20212345099", Some("tw"), ar, "886"), Some(Dialect::Egyptian));
    assert_eq!(none("+41441234099", Some("tw"), Lang::De, "886"), Some(Dialect::SwissGerman));
    assert_eq!(none("+6281200000099", Some("tw"), Lang::ZhTw, "886"), Some(Dialect::Javanese));

    // No number and no SIM: the calling code's main country, not a neighbour.
    assert_eq!(none("", None, ar, "20"), Some(Dialect::Egyptian));
    assert_eq!(none("", None, ar, "249"), None);
    assert_eq!(none("", None, Lang::De, "41"), Some(Dialect::SwissGerman));
    assert_eq!(none("", None, Lang::De, "423"), None);
    // A shared code alone is that code's main country (us, ru), which has no variety.
    assert_eq!(none("", None, ar, "1"), None);
    assert_eq!(none("", None, Lang::De, "7"), None);
    // A number that is only the shared code, and does not place a country, falls
    // through the same way.
    assert_eq!(none("+1202", None, ar, "20"), Some(Dialect::Egyptian));
    assert_eq!(none("+7", None, Lang::De, "41"), Some(Dialect::SwissGerman));
    assert_eq!(none("+1202", None, ar, "249"), None);
    assert_eq!(none("+7", None, Lang::De, "423"), None);

    // An explicit home country wins over the calling code, including a shared one.
    let set = |country: &str, lang: Lang, home: &str| {
        with_home(Some(country), || plan("", None, lang, home).dialect)
    };
    assert_eq!(set("eg", ar, "1"), Some(Dialect::Egyptian));
    assert_eq!(set("eg", ar, "249"), Some(Dialect::Egyptian));
    assert_eq!(set("ch", Lang::De, "7"), Some(Dialect::SwissGerman));
    assert_eq!(set("ch", Lang::De, "423"), Some(Dialect::SwissGerman));
    assert_eq!(set("id", ext("id"), "1"), Some(Dialect::Javanese));
    // Explicit, and not the region's neighbour.
    assert_eq!(set("sd", ar, "20"), None);
    assert_eq!(set("li", Lang::De, "41"), None);
    // A placed number still wins over the explicit home country.
    assert_eq!(
        with_home(Some("eg"), || plan("+12025550199", None, ar, "1").dialect),
        None
    );
    assert_eq!(
        with_home(Some("ch"), || plan("+77010000099", None, Lang::De, "7").dialect),
        None
    );
    assert_eq!(
        with_home(Some("eg"), || plan("+14165550199", None, ar, "1").dialect),
        None
    );
}
