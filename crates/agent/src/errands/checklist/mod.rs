// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Errand checklist specs, and the snapshot taken before a dial when the
//! hidden setting turns a spec on.
//!
//! [data::DEFAULT_SPECS] is empty, so a setting left empty still runs every
//! errand on the old path.

mod ask;
mod build;
mod data;
mod detect;
mod evidence;
mod outcome;
mod parse;
mod prompt;
mod reply;
mod resolve;
mod review;
mod state;

#[cfg(test)]
mod gap_tests;
#[cfg(test)]
mod recheck_tests;

pub use ask::{answer_void, answered, asked_terms, auto_ask, auto_note, deposit_moved, deposit_terms, mark_asked, on_ask, owner_question, unclear_response, void_response, AskCtx, AskRoute};
pub use build::{asked, build, build_from_snapshot, card, has_reference, moves_booking, shop_stamp, spec_of, take_each_time, time_passed, OwnerFacts};
pub use detect::{after_ai_turn, Nudge, Seen, TurnCtx};
#[allow(unused_imports)]
pub use reply::{parse_reply, parse_reply_for, Choice, Filled, Offered};
#[allow(unused_imports)]
pub use data::{each_time_ids, enabled, spec, DoneRule, Need, Resolved, Role, Share, SpecId, SpecItem, ValueType};
pub use evidence::{note, on_their_turn, replay, Change, Line, Side};
pub use outcome::{
    applies, brief, compute_with, item_label, keep_todo_line, merge_model_items, model_items_ask, notice_lines, set_todo_line, todo_text, words as outcome_words, CheckLine, NoticeLabels, Where, MASK,
};
#[allow(unused_imports)]
pub use outcome::compute;
pub use review::{apply as apply_review, review};
#[allow(unused_imports)]
pub use parse::Val;
#[cfg(test)]
pub(crate) use prompt::ALL_TEXTS as PROMPT_TEXTS;
pub use prompt::{
    ask_item_property, before_bye, extra_answers, item_words, note_item_declaration, note_item_response, prompt_block, status_note, tool_items, without_note_item, ScriptCtx, ToolItems, NOTE_EVENTS, NOTE_ITEM,
};
#[allow(unused_imports)]
pub use resolve::{clashes, forbidden, kind_alongside, kind_of, open_codes, KindGuess};
pub use state::{terms_complete, Checklist};

use crate::core_pack::words::errand_cues::{ACCEPT_PHRASES, BLOCKED_CARD_PHRASES, BLOCKED_CODE_PHRASES, BLOCKED_ID_PHRASES};
use crate::locale::Lang;

/// The call languages the checklist takes a call in (plan §14.0, 2026-12-21):
/// the core nine. Italian, Arabic, Russian, Thai, Hindi, Vietnamese and
/// Indonesian have their never-said words already, but too few yes words: on
/// a stand-in call no booking made in them read as done, every one asked the
/// owner to read the transcript (Italian also lacks its question endings and
/// number words). They go on the old path until plan E5-5 adds their words;
/// so does any other language, Cantonese included.
const CALL_LANGS: [&str; 9] = ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt"];

/// The checklist can read a call in `lang` (plan §8.6, §14.0): one of
/// [CALL_LANGS], with its words in `errand_cues.json` for their yes
/// (`ACCEPT_PHRASES`) and for each detail never said (`BLOCKED_*_PHRASES`).
/// A call in any other language goes on the old path, as with the setting off.
pub fn has_call_words(lang: Lang) -> bool {
    let code = lang.code();
    CALL_LANGS.contains(&code)
        && [*ACCEPT_PHRASES, *BLOCKED_CARD_PHRASES, *BLOCKED_CODE_PHRASES, *BLOCKED_ID_PHRASES]
            .into_iter()
            .all(|table| table.iter().any(|(c, words)| *c == code && !words.is_empty()))
}
