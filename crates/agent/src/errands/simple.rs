// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The simple errand: a call takes what the task asks for, just as the task has it (a
//! second choice the task itself names included), and nothing else; money never. Nobody is
//! asked while it lasts: no question and no card goes to the owner, what the other side
//! names beyond the task is not taken, and what the owner types on the call is passed on
//! but is no yes to it. The result says why, and the owner changes the errand and calls
//! again. The voice floor ([`super::consent`]) is on with it, as the last lock.
//!
//! Nothing here reads words: it only switches off the ways to the owner that were there.

use serde_json::{json, Value};

/// On: the simple errand. Off: a call asks the owner as it did before.
pub const ENABLED: bool = true;

/// [ENABLED]. Among tests it is off unless a test turns it on for itself
/// ([testing::on]), or `BAGEO_ERRAND_SIMPLE_TESTS=1` has every test run as shipped.
pub fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = testing::here() {
        return on;
    }
    ENABLED
}

/// The line of the call's script that goes before the others.
pub(crate) const LINE: &str = "This call settles only what the task asks for: nothing beyond it can be decided while it lasts, and nobody can be asked. This line goes before the lines above and before what a function's description says. When the other side can do what the task asks for just as it stands (its day, its time or a time within the range it gives, how many, what), with no price, deposit, fee, least to spend or other condition: take it, and give the name and the number. Where the task itself names a second choice or says that something it would like is not needed, that is the task too: ask for the first choice first, and take the second when they do not have the first. Anything else is not agreed on this call and not to be taken: no room then, another day or time, a price or a deposit of any amount, a limit, another thing, something the task wants and does not say it can do without. Do not give the name or the telephone number for it. Ask what they could offer instead (which times are free, what it costs) until that is clear, say that it cannot be settled now and that you will call again, thank them and say goodbye. A detail they ask for that you were not given (an allergy, a number plate, a first visit or not): say that you do not have it, and make none up; when they say it can be done without it, go on; when they need it, end in the same way. Never say that you are asking anyone or will ask right now, and never ask them to wait, hold on or keep anything meanwhile.";

/// Added to the read of the owner's terms before the dial: what the owner can do without
/// is no condition, and a second choice of theirs is room the call has.
pub(crate) const TERMS: &str = "A wish the person says they can do without (\"if possible\", \"would be nice\", \"if not, that is fine too\", \"otherwise any will do\") is no limit and no needs of visit: it stays in public_task only, with the words that say so. A thing they want with no such words is a needs as before. A second choice of time they name themselves (\"at 7, if that is taken 8 is fine\", \"any time from 7 to 8\") is one time limit whose window goes from the earliest to the latest of them, with all those words as its source.";

/// `ask_owner`'s answer: nobody is asked about `asked`.
pub(crate) fn unasked(asked: &str) -> Value {
    let asked = asked.replace(['«', '»'], "\"");
    json!({
        "answer": Value::Null,
        "owner_available": false,
        "instruction": format!("[System note, not said by the other person] Nobody can be asked during this call, and «{asked}» is not among what you were given. Do not say that anyone is being asked or that you are checking, and do not ask them to wait. If it is a detail they want that the task does not give (an allergy, a number plate, a date of birth, a first visit or not): say that you do not have it, make none up, and ask whether it can be done without it. If they say it can, go on with the task just as it stands. If they need it, or it is anything else (another day or time, a price, a deposit, a condition, another thing, a choice): agree to nothing, choose nothing, and do not give the name or the telephone number for it; ask what they can offer if they have not said (which times are free, what it costs), say that it cannot be settled now and that you will call again, thank them and say goodbye. {}", super::CALL_LANGUAGE.get()),
    })
}

/// `check_proposal`'s answer to an offer that is not what the task asks for.
pub(crate) fn not_agreed() -> Value {
    json!({
        "decision": "not_agreed",
        "next": "This is not what the task asks for, and nobody can be asked during this call: it is not agreed. Do not accept it, and do not give the name or the telephone number for it. Do not say that anyone is being asked or has to confirm it, and do not ask them to wait or to hold it. If it is not clear yet what they can offer (which times are free, what it costs in all), ask that; then say that it cannot be settled now and that you will call again, thank them and say goodbye.",
    })
}

/// What the voice floor tells the model of a reply that was not heard, while what they
/// named has no yes and never will have one on this call.
pub(crate) const FLOOR: &str = "What they have just named is not what the task asks for, and nobody can be asked during this call: it is not agreed, and it is not to be taken. In one short sentence in the language of this call: when it is not clear yet what they can offer instead (which times are free, what it costs), ask that; when it is, say that it cannot be settled now and that you will call again, and thank them. Do not say that you are asking anyone, and do not ask them to wait.";

/// For the model that reads the call afterwards: why nothing was made, and what is as asked.
pub(crate) const RESULT: &str = "Nobody was asked during this call, and nothing the other side offered beyond the errand is agreed. Where nothing was made, say in the summary why, and in the details what the other side said they have instead (which times are free, what it costs, a deposit) and what they needed that the AI did not have: the owner changes the errand and calls again. Where the errand itself gives a range of times, names a second choice or says that something it would like is not needed, and that is what was made, it is as asked (same true, differs empty, no need for it); say in the details which it was, as in \"no window seat: an ordinary table is booked\".\n";

/// With the owner's words typed on the call, as the model hears them.
pub(crate) const TYPED: &str = "On this call that changes nothing about what may be agreed: only what the task itself asks for. A detail in it you may give. A yes in it to a price, a deposit, another time or anything else the other side named is not to be acted on; tell them that you will call again.";

#[cfg(test)]
pub(crate) mod testing {
    //! The switch for one test, on this test's thread.

    use std::cell::Cell;

    thread_local! {
        static HERE: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// What this test set; else off, unless every test is to run as shipped (None).
    pub(super) fn here() -> Option<bool> {
        static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let all = || *ALL.get_or_init(|| std::env::var("BAGEO_ERRAND_SIMPLE_TESTS").is_ok_and(|v| v == "1"));
        HERE.with(Cell::get).or_else(|| (!all()).then_some(false))
    }

    /// As set until dropped.
    pub(crate) struct Set(());

    impl Drop for Set {
        fn drop(&mut self) {
            HERE.with(|here| here.set(None));
        }
    }

    pub(crate) fn on() -> Set {
        HERE.with(|here| here.set(Some(true)));
        Set(())
    }

    pub(crate) fn off() -> Set {
        HERE.with(|here| here.set(Some(false)));
        Set(())
    }
}
