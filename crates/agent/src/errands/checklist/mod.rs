// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Errand checklist specs, and the snapshot taken before a dial when the
//! hidden setting turns a spec on.
//!
//! [data::DEFAULT_SPECS] is empty, so a setting left empty still runs every
//! errand on the old path.

mod build;
mod data;
mod evidence;
mod parse;
mod reply;
mod resolve;
mod state;

pub use build::{asked, build, build_from_snapshot, card, has_reference, moves_booking, shop_stamp, spec_of, take_each_time, OwnerFacts};
#[allow(unused_imports)]
pub use reply::{parse_reply, parse_reply_for, Choice, Filled, Offered};
#[allow(unused_imports)]
pub use data::{each_time_ids, enabled, spec, DoneRule, Need, Resolved, Role, Share, SpecId, SpecItem, ValueType};
#[allow(unused_imports)]
pub use parse::Val;
#[allow(unused_imports)]
pub use resolve::{forbidden, kind_alongside, kind_of, open_codes, KindGuess};
pub use state::Checklist;
