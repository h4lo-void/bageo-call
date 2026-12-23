// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The phone's call state, read by the helper itself with
//! `/system/bin/dumpsys telephony.registry` (see [`crate::calls`]). Only the opening of its
//! output counts: when that arrived whole, it does not matter that the rest was too long
//! or too slow to be read. A command that is missing or fails, or whose output breaks off
//! before that, gives [`CallStatus::Unknown`], never a guess.

use std::process::Command;
use std::time::Duration;

use super::child;
use crate::calls::{status_from_output, CallStatus, HEAD_MAX};
use crate::control::CallState;

const TIMEOUT: Duration = Duration::from_secs(3);
/// More than is looked at: when the output is cut, its last few KiB before the limit can
/// have gaps.
const MAX_OUTPUT: usize = HEAD_MAX + (64 << 10);

pub fn call_status() -> CallStatus {
    let mut cmd = Command::new("/system/bin/dumpsys");
    cmd.arg("telephony.registry").env_clear().env("PATH", "/system/bin");
    match child::run(&mut cmd, TIMEOUT, MAX_OUTPUT, None) {
        // No status: it was still writing when its time was up.
        Ok(out) if out.status.is_none_or(|s| s.success()) => status_from_output(&out.stdout),
        _ => CallStatus::Unknown,
    }
}

pub struct DumpsysCalls;

impl CallState for DumpsysCalls {
    fn status(&mut self) -> CallStatus {
        call_status()
    }
}
