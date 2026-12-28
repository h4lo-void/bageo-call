// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A switch right after boot waits for the helper, then finishes or shows the mode
 * the phone already has. The wait limits stay the ones the start-up check already uses.
 */
class BootWaitTest {
    private val ai = Prefs.PHONE_MODE_AI
    private val normal = Prefs.PHONE_MODE_NORMAL
    private val waitLimit = PhoneModeManager.SYNC_WAIT_MS
    private val grace = PhoneModeManager.BOOT_GRACE_MS

    @Test
    fun the_boot_wait_limits_are_unchanged() {
        assertEquals(300_000L, waitLimit)
        assertEquals(180_000L, grace)
    }

    @Test
    fun a_switch_right_after_boot_is_held_and_a_second_press_does_not_start_another() {
        // Helper has not reported since this boot, still inside the existing window.
        assertEquals(BootSwitch.HOLD, decideBootSwitch(false, 90_000L, waitLimit))
        assertEquals(BootPress.HOLD, decideBootPress(false, false, 90_000L, waitLimit))
        // One hold is already going: another press must not start a second switch.
        assertEquals(BootPress.IGNORE, decideBootPress(true, false, 90_000L, waitLimit))
        assertEquals(BootPress.IGNORE, decideBootPress(true, true, 1_000L, waitLimit))
    }

    @Test
    fun a_ready_phone_shows_the_mode_it_already_has_or_runs_the_switch() {
        // A state written since this boot: the ordinary switch, even early after boot.
        assertEquals(BootSwitch.PROCEED, decideBootSwitch(true, 0L, waitLimit))
        assertEquals(BootSwitch.PROCEED, decideBootSwitch(true, 90_000L, waitLimit))
        assertEquals(BootPress.PROCEED, decideBootPress(false, true, 90_000L, waitLimit))
        // Already in the mode that was asked for: show that, do not run the script again.
        assertEquals(BootResume.RESTORE, decideBootResume(ai, ai))
        assertEquals(BootResume.RESTORE, decideBootResume(normal, normal))
        // Otherwise complete the switch that was asked for.
        assertEquals(BootResume.COMPLETE, decideBootResume(ai, normal))
        assertEquals(BootResume.COMPLETE, decideBootResume(normal, ai))
    }

    @Test
    fun a_boot_wait_that_runs_out_uses_the_existing_failure() {
        assertEquals(BootSwitch.GIVE_UP, decideBootSwitch(false, waitLimit, waitLimit))
        assertEquals(BootSwitch.GIVE_UP, decideBootSwitch(false, waitLimit + 1, waitLimit))
        assertEquals(BootPress.GIVE_UP, decideBootPress(false, false, waitLimit, waitLimit))
        // Past the grace the missed pickup already reports "module not running".
        assertEquals(PhoneModeManager.ERR_NO_ROOT, bootGiveUpError(waitLimit, grace))
        // Inside the grace it is still the existing "busy" result, not a new one.
        assertEquals(PhoneModeManager.ERR_BUSY, bootGiveUpError(grace - 1, grace))
        // A state that has arrived is never a give-up, even after the window.
        assertEquals(BootSwitch.PROCEED, decideBootSwitch(true, waitLimit + 5_000L, waitLimit))
    }
}
