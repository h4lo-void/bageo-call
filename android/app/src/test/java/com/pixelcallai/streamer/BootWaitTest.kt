// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Boot-wait decisions. A switch must not become harder than the ordinary request:
 * a skewed clock, a missing module, or the end of the wait still sends that request.
 */
class BootWaitTest {
    private val waitLimit = PhoneModeManager.SYNC_WAIT_MS
    private val slack = PhoneModeManager.SAME_BOOT_SLACK_SEC

    @Test
    fun the_boot_wait_limits_are_unchanged() {
        assertEquals(300_000L, waitLimit)
        assertEquals(180_000L, PhoneModeManager.BOOT_GRACE_MS)
        assertEquals(30L, slack)
    }

    @Test
    fun a_state_file_with_its_clock_off_is_tried_and_tried_again() {
        // This boot's file, its wall time 60 s before the boot: the clock moved.
        val bootSec = 1_700_000_000L
        assertFalse(stateLooksCurrent(bootSec - 60, 15L, bootSec, slack))
        assertTrue(stateUptimeFitsThisBoot(15L, 40L, slack))
        // The boot before can leave a file that looks the same while the helper is not up
        // yet: nobody takes the request, and the wait goes on.
        assertEquals(HeldResult.AGAIN, afterHeldSwitch(false, PhoneModeManager.ERR_BUSY, held = true, withinWindow = true))
        assertEquals(HeldResult.AGAIN, afterHeldSwitch(false, PhoneModeManager.ERR_IN_CALL, held = true, withinWindow = true))
        assertEquals(HeldResult.SHOW, afterHeldSwitch(true, "", held = true, withinWindow = true))
        // At the limit, or for another failure, the owner sees how it went.
        assertEquals(HeldResult.SHOW, afterHeldSwitch(false, PhoneModeManager.ERR_BUSY, held = true, withinWindow = false))
        assertEquals(HeldResult.SHOW, afterHeldSwitch(false, PhoneModeManager.ERR_NO_ROOT, held = true, withinWindow = true))
        // A longer boot before this one is no such case: keep waiting.
        assertFalse(stateUptimeFitsThisBoot(10_000L, 40L, slack))
        assertEquals(BootReadiness.WAIT, decideBootReadiness(false, moduleOk = true, 40_000L, waitLimit))
    }

    @Test
    fun a_failed_try_is_not_shown_after_a_newer_owner_switch() {
        assertEquals(HeldResult.HIDE, afterHeldSwitch(false, PhoneModeManager.ERR_BUSY, held = false, withinWindow = true))
        assertEquals(HeldResult.HIDE, afterHeldSwitch(false, PhoneModeManager.ERR_FAILED, held = false, withinWindow = false))
    }

    @Test
    fun the_wait_limit_still_sends_the_ordinary_request() {
        assertEquals(
            BootReadiness.SEND,
            decideBootReadiness(false, moduleOk = true, waitLimit, waitLimit),
        )
    }

    @Test
    fun a_newer_owner_switch_drops_the_held_target_a_silence_release_does_not() {
        val held = 3
        val afterOwner = nextOwnerEpoch(held, ownerChoice = true)
        assertEquals(HeldSwitch.DROP, heldSwitchAfter(held, afterOwner))
        // Do Not Disturb re-apply is not an owner choice: the held target stays.
        val afterRelease = nextOwnerEpoch(held, ownerChoice = false)
        assertEquals(held, afterRelease)
        assertEquals(HeldSwitch.KEEP, heldSwitchAfter(held, afterRelease))
    }

    @Test
    fun leaving_ai_mode_ends_the_dialer_wait_without_an_error() {
        assertEquals(DialerWatch.STOP, decideDialerWatch(isDefault = false, aiEnabled = false, switchingToNormal = false))
        assertEquals(DialerWatch.STOP, decideDialerWatch(isDefault = false, aiEnabled = true, switchingToNormal = true))
        assertEquals(DialerWatch.WAIT, decideDialerWatch(isDefault = false, aiEnabled = true, switchingToNormal = false))
        assertEquals(DialerWatch.DONE, decideDialerWatch(isDefault = true, aiEnabled = true, switchingToNormal = false))
    }

    @Test
    fun a_call_during_the_boot_wait_is_not_an_immediate_in_call_failure() {
        assertEquals(BootCall.KEEP_WAITING, decideCallDuringBootWait(inCall = true, elapsedMs = 90_000L, limitMs = waitLimit))
        assertEquals(BootCall.SEND, decideCallDuringBootWait(inCall = false, elapsedMs = 90_000L, limitMs = waitLimit))
        // The same limit still ends the wait; it does not grow.
        assertEquals(BootCall.SEND, decideCallDuringBootWait(inCall = true, elapsedMs = waitLimit, limitMs = waitLimit))
    }

    @Test
    fun a_missing_module_does_not_wait() {
        assertEquals(
            BootReadiness.SEND,
            decideBootReadiness(false, moduleOk = false, elapsedMs = 5_000L, waitLimitMs = waitLimit),
        )
    }
}
