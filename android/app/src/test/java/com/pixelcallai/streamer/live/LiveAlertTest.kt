// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveAlertTest {
    private fun setting(style: String, sound: Boolean, vibrate: Boolean, on: Boolean = true) =
        EventSetting(on, style, sound, vibrate, "system")

    private fun plan(
        s: EventSetting,
        first: Boolean = true,
        screen: Boolean = false,
        owner: Boolean = false,
        canFull: Boolean = true,
    ) = NotifyRules.liveAlert(s, first, screen, owner, canFull)

    @Test
    fun the_first_post_alerts_for_every_style_sound_and_vibrate_choice() {
        for (style in listOf("full", "float", "banner")) {
            for (sound in listOf(true, false)) {
                for (vibrate in listOf(true, false)) {
                    val p = plan(setting(style, sound, vibrate))
                    assertTrue("$style $sound $vibrate", p.alert)
                    assertEquals("$style $sound $vibrate", style == "full", p.fullScreen)
                }
            }
        }
    }

    @Test
    fun tray_alerts_only_when_there_is_a_sound_or_a_vibration_and_never_goes_full_screen() {
        assertTrue(plan(setting("tray", sound = true, vibrate = false)).alert)
        assertTrue(plan(setting("tray", sound = false, vibrate = true)).alert)
        assertTrue(plan(setting("tray", sound = true, vibrate = true)).alert)
        assertEquals(LiveAlert.NONE, plan(setting("tray", sound = false, vibrate = false)))
        for (sound in listOf(true, false)) {
            for (vibrate in listOf(true, false)) {
                assertFalse(plan(setting("tray", sound, vibrate)).fullScreen)
            }
        }
    }

    @Test
    fun full_screen_needs_the_permission() {
        val p = plan(setting("full", sound = true, vibrate = true), canFull = false)
        assertTrue(p.alert)
        assertFalse(p.fullScreen)
    }

    @Test
    fun later_updates_of_the_same_call_stay_quiet() {
        for (style in listOf("full", "float", "banner", "tray")) {
            assertEquals(style, LiveAlert.NONE, plan(setting(style, true, true), first = false))
        }
    }

    @Test
    fun a_call_screen_on_show_gets_no_alert() {
        assertEquals(LiveAlert.NONE, plan(setting("full", true, true), screen = true))
        assertEquals(LiveAlert.NONE, plan(setting("float", false, false), screen = true))
    }

    @Test
    fun the_owners_own_call_stays_quiet() {
        assertEquals(LiveAlert.NONE, plan(setting("full", true, true), owner = true))
    }

    @Test
    fun an_event_that_is_switched_off_never_alerts() {
        for (style in listOf("full", "float", "banner", "tray")) {
            assertEquals(style, LiveAlert.NONE, plan(setting(style, true, true, on = false)))
        }
    }
}
