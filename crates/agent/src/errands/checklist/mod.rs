// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Errand checklist specs, read from the built-in pack.
//!
//! Nothing in the call path calls this yet. [data::DEFAULT_SPECS] is empty, so
//! a built program still runs every errand on the old path.

mod data;
mod evidence;
mod parse;
mod resolve;
mod state;

pub use data::{enabled, spec, DoneRule, Need, Resolved, Role, Share, SpecId, SpecItem, ValueType, DEFAULT_SPECS};
