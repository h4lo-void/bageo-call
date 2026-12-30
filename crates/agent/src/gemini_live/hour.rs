// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The part of the day where the call is ([`crate::prompts::DayPart`]), told to
//! the model with every session it opens and again when it changes during the
//! call: a call picked up at 11:50 says good afternoon at 12:10, one over
//! midnight wishes no nice day.

use serde_json::{json, Value};

use crate::prompts::DayPart;

/// The part of the day now: the owner's, or on an errand's call the other side's
/// ([`crate::errands::CallHooks::there_now`]). None when their clock is not known.
pub(super) fn now_part(errand: Option<&crate::errands::CallHooks>) -> Option<DayPart> {
    #[cfg(test)]
    if let Some(h) = testing::hour() {
        return Some(DayPart::at(h));
    }
    use chrono::Timelike;
    match errand {
        Some(e) => e.there_now().map(|t| DayPart::at(t.hour())),
        None => Some(DayPart::at(chrono::Local::now().hour())),
    }
}

/// `setup` with the part of the day after its system prompt, as a part of its
/// own: the prompt a setup carries stays what the call's next setups are made of.
pub(super) fn with_part(setup: &Value, part: Option<DayPart>, lang: crate::locale::Lang) -> Value {
    let mut s = setup.clone();
    let parts = s.pointer_mut("/setup/systemInstruction/parts").and_then(Value::as_array_mut);
    if let (Some(parts), Some(part)) = (parts, part) {
        parts.push(json!({ "text": crate::prompts::hour_note(lang, part) }));
    }
    s
}

#[cfg(test)]
pub(super) mod testing {
    use std::cell::Cell;

    thread_local!(static HOUR: Cell<Option<u32>> = const { Cell::new(None) });

    pub(super) fn hour() -> Option<u32> {
        HOUR.with(Cell::get)
    }

    /// The hour it is for the calls of this thread, until set again.
    pub(in crate::gemini_live) fn set(hour: Option<u32>) {
        HOUR.with(|h| h.set(hour));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Lang;

    #[test]
    fn each_part_of_the_day_names_what_does_not_fit_it() {
        for (hours, part, en_no, zh_no) in [
            (vec![22, 23, 0, 3, 4], DayPart::Night, "no wish for a nice day", "不祝今天愉快"),
            (vec![5, 8, 11], DayPart::Morning, "no good afternoon", "不說午安"),
            (vec![12, 15, 17], DayPart::Afternoon, "no good morning", "不說早安"),
            (vec![18, 21], DayPart::Evening, "no good morning or good afternoon", "不說早安、午安"),
        ] {
            for h in hours {
                assert_eq!(DayPart::at(h), part, "{h}");
            }
            let en = crate::prompts::hour_note(Lang::De, part);
            assert!(en.contains(en_no) && en.contains("even when the caller says it first") && en.contains("In every language"), "{en}");
            let zh = crate::prompts::hour_note(Lang::ZhTw, part);
            let zh = zh.replace("都不", "不").replace("也不", "不");
            assert!(zh.contains(zh_no) && zh.contains("就算對方先這樣說"), "{zh}");
            assert!(crate::prompts::hour_note(Lang::ZhCn, part).contains("现在"));
        }
    }

    #[test]
    fn the_part_of_the_day_leaves_the_prompt_as_it_is() {
        let setup = json!({ "setup": { "systemInstruction": { "parts": [{ "text": "sys" }] } } });
        let with = with_part(&setup, Some(DayPart::Night), Lang::En);
        assert_eq!(with.pointer("/setup/systemInstruction/parts/0/text"), Some(&json!("sys")));
        assert!(with.pointer("/setup/systemInstruction/parts/1/text").and_then(Value::as_str).is_some_and(|t| t.contains("It is night")));
        assert_eq!(with_part(&setup, None, Lang::En), setup);
    }
}
