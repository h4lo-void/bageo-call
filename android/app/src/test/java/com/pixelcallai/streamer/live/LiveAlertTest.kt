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
        locked: Boolean = false,
        inCall: Boolean = false,
    ) = NotifyRules.liveAlert(s, first, screen, owner, canFull, locked, inCall)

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
    fun in_a_call_the_app_vibrates_itself_only_when_vibration_is_on() {
        for (style in listOf("full", "float", "banner", "tray")) {
            assertTrue(style, plan(setting(style, sound = false, vibrate = true), inCall = true).vibrateInCall)
            assertFalse(style, plan(setting(style, sound = true, vibrate = false), inCall = true).vibrateInCall)
            assertFalse(style, plan(setting(style, sound = true, vibrate = true), inCall = false).vibrateInCall)
        }
    }

    @Test
    fun the_call_screen_opens_by_itself_only_for_full_on_a_locked_or_dark_screen() {
        assertTrue(plan(setting("full", false, false), locked = true).launchScreen)
        assertTrue(plan(setting("full", true, true), locked = true, canFull = false).launchScreen)
        assertFalse(plan(setting("full", true, true), locked = false).launchScreen)
        for (style in listOf("float", "banner", "tray")) {
            assertFalse(style, plan(setting(style, true, true), locked = true).launchScreen)
        }
    }

    @Test
    fun quiet_cases_never_vibrate_or_open_the_screen() {
        val s = setting("full", true, true)
        for (p in listOf(
            plan(s, first = false, locked = true, inCall = true),
            plan(s, screen = true, locked = true, inCall = true),
            plan(s, owner = true, locked = true, inCall = true),
            plan(setting("full", true, true, on = false), locked = true, inCall = true),
        )) {
            assertEquals(LiveAlert.NONE, p)
        }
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
