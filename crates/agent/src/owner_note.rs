// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner tells the AI during a call from the phone ("Tell the AI",
//! [`crate::live_feed`]): the note the Live model gets for it, and when a
//! call that came in may take one.
//!
//! The note goes in a pause, the way the language notes do: after the AI's
//! turn, while nobody talks and nothing else is owed, asking for no reply.
//! The model brings it up itself when it fits, in the call's language and its
//! own words.

use crate::locale::Lang;

crate::prompt_book::prompt_texts! {
    /// Answering as the owner: the news is the AI's own now.
    EN_OWNER_NOTE_PERSONA = "en/owner_note_persona";
    /// Answering as the owner's assistant: the owner just said it.
    EN_OWNER_NOTE_ASSISTANT = "en/owner_note_assistant";
}

/// The note for what the owner typed (`text`, already cleaned by
/// [`crate::live_feed`]): a `clientContent` that asks for no reply now.
/// `lang`: the language the call's prompts are written in; `assistant`:
/// answering as the owner's assistant.
pub fn client_content(text: &str, lang: Lang, assistant: bool) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace(['«', '»'], "\"");
    let note = if assistant {
        let owner = crate::prompts::owner_label(lang, &crate::locale::active().owner);
        EN_OWNER_NOTE_ASSISTANT.fill(&[("owner", &owner), ("text", &text)])
    } else {
        EN_OWNER_NOTE_PERSONA.fill(&[("text", &text)])
    };
    crate::stall_script::client_note(&note)
}

/// Where a call stands at the end of the AI's turn.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pause {
    /// Answering as a person (the persona call).
    pub persona: bool,
    /// An errand: its notes go another way, at once.
    pub errand: bool,
    /// A function call still owes its answer.
    pub tool_pending: bool,
    /// The model already works on its next reply (the caller just finished).
    pub model_turn_pending: bool,
    /// The caller is talking.
    pub caller_talking: bool,
    /// The call is closing.
    pub goodbye_pending: bool,
    /// A recording or voice menu is on the line.
    pub ivr: bool,
}

/// A note may go now: the same moment as the language notes.
pub fn may_send(p: Pause) -> bool {
    p.persona && !p.errand && !p.tool_pending && !p.model_turn_pending && !p.caller_talking && !p.goodbye_pending && !p.ivr
}
