// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner tells the AI during a call from the phone ("Tell the AI",
//! [`crate::live_feed`]): the turn the Live model gets for it, and when a
//! call that came in may take one.
//!
//! The note goes in the first pause: the AI's turn is over and has played out,
//! its late words are in (the transcript trails the audio: a goodbye that comes
//! in then closes the call, and nothing is said after it), the caller is quiet
//! and nothing else is owed. It asks the model to speak now, in the call's
//! language and its own words, so the caller hears it without having to ask
//! again. A note sent as context only (no reply asked for) sat unsaid until
//! the caller spoke twice more.

use std::time::Duration;

use crate::locale::Lang;

crate::prompt_book::prompt_texts! {
    /// Answering as the owner: the news is the AI's own now.
    EN_OWNER_NOTE_PERSONA = "en/owner_note_persona";
    /// Answering as the owner's assistant: the owner just said it.
    EN_OWNER_NOTE_ASSISTANT = "en/owner_note_assistant";
}

/// The caller's voice this recent counts as still talking: a breath between
/// two sentences is no pause to speak into. Longer than the silence that ends
/// a caller's turn, so a turn that ends is answered first.
pub const CALLER_QUIET: Duration = Duration::from_millis(1200);

/// The turn for what the owner typed (`text`, already cleaned by
/// [`crate::live_feed`]): a `clientContent` that asks the model to pass it on
/// now. `lang`: the language the call's prompts are written in; `assistant`:
/// answering as the owner's assistant.
pub fn client_content(text: &str, lang: Lang, assistant: bool) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace(['«', '»'], "\"");
    let note = if assistant {
        let active = crate::locale::active();
        let owner = crate::prompts::owner_label(lang, active.caller_owner(lang));
        EN_OWNER_NOTE_ASSISTANT.fill(&[("owner", &owner), ("text", &text)])
    } else {
        EN_OWNER_NOTE_PERSONA.fill(&[("text", &text)])
    };
    crate::prompts::client_turn(&note)
}

/// Where a call stands, checked on every pass of the session's loop.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pause {
    /// Answering as a person (the persona call).
    pub persona: bool,
    /// An errand: its notes (the web console's too) go by [`errand_may_send`].
    pub errand: bool,
    /// A function call still owes its answer.
    pub tool_pending: bool,
    /// The model owes a reply (the caller just finished, or a turn was asked for).
    pub model_turn_pending: bool,
    /// The AI's turn is not over: it is still coming, or its end
    /// (`turnComplete`) has not come yet. A turn asked for then cuts it off.
    pub ai_turn_open: bool,
    /// The AI's turn has just ended: its words still play, or their late
    /// transcript may still come in. A goodbye there ("Okay, bye.") would
    /// have the AI speak again after the caller heard it.
    pub ai_turn_settling: bool,
    /// The caller is talking, or was a moment ago ([`CALLER_QUIET`]).
    pub caller_talking: bool,
    /// The caller has not said a word yet: the AI has only picked up.
    pub before_caller: bool,
    /// The call is closing (a goodbye, the time limit, an end_call).
    pub goodbye_pending: bool,
    /// A recording or voice menu is on the line.
    pub ivr: bool,
    /// The line is someone else's for now: the caller asked to hold, the
    /// carrier's recording plays, an urgent call keeps the AI quiet, a
    /// call-back waits for its callee (or holds a reply until they speak), a
    /// stalling hold-on is due. A call-back the callee picked up takes notes
    /// like any call.
    pub held: bool,
}

/// A note may go now.
pub fn may_send(p: Pause) -> bool {
    p.persona
        && !p.errand
        && !p.tool_pending
        && !p.model_turn_pending
        && !p.ai_turn_open
        && !p.ai_turn_settling
        && !p.caller_talking
        && !p.before_caller
        && !p.goodbye_pending
        && !p.ivr
        && !p.held
}

/// An errand's note (typed on the web console or the phone) may go now: the
/// same pause as on a call that came in. The session folds the errand's own
/// holds into `p`: the phone still ringing (`held`), a voice menu or a queue
/// playing (`ivr`), a question waiting for the owner (`tool_pending`). On
/// voicemail the session drops the notes instead.
pub fn errand_may_send(p: Pause) -> bool {
    p.errand && may_send(Pause { persona: true, errand: false, ..p })
}

/// The caller talks now or did within [`CALLER_QUIET`] (`since_voice`: since
/// their voice was last heard).
pub fn caller_talking(activity_open: bool, since_voice: Option<Duration>) -> bool {
    activity_open || since_voice.is_some_and(|d| d < CALLER_QUIET)
}
