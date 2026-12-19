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
        dailySound: Boolean = false,
    ) = NotifyRules.liveAlert(s, first, screen, owner, canFull, locked, inCall, dailySound)

    @Test
    fun the_first_post_alerts_for_every_style_sound_and_vibrate_choice() {
        for (style in listOf("full", "float", "banner")) {
            for (sound in listOf(true, false)) {
                for (vibrate in listOf(true, false)) {
                    val p = plan(setting(style, sound, vibrate))
                    assertTrue("$style $sound $vibrate", p.alert)
                    val locked = plan(setting(style, sound, vibrate), locked = true)
                    assertTrue("$style $sound $vibrate locked", locked.alert)
                    assertEquals("$style $sound $vibrate locked", style == "full", locked.fullScreen)
                    assertFalse("$style $sound $vibrate in use", p.fullScreen)
                }
            }
        }
    }

    @Test
    fun a_screen_in_use_gets_a_visible_alert_by_style() {
        for (sound in listOf(true, false)) {
            for (vibrate in listOf(true, false)) {
                assertEquals(HeadsUp.BANNER, plan(setting("banner", sound, vibrate)).headsUp)
                // Full opens the call screen itself; only without the permission it falls back to the banner.
                assertEquals(HeadsUp.NONE, plan(setting("full", sound, vibrate)).headsUp)
                assertEquals(HeadsUp.BANNER, plan(setting("full", sound, vibrate), canFull = false).headsUp)
                assertEquals(HeadsUp.CARD, plan(setting("float", sound, vibrate)).headsUp)
            }
        }
        assertEquals(HeadsUp.NONE, plan(setting("tray", true, true)).headsUp)
    }

    @Test
    fun a_locked_or_dark_screen_gets_no_heads_up() {
        for (style in listOf("full", "float", "banner", "tray")) {
            assertEquals(style, HeadsUp.NONE, plan(setting(style, true, true), locked = true).headsUp)
        }
    }

    @Test
    fun only_a_banner_notice_silences_the_ongoing_one_so_nothing_rings_twice() {
        assertTrue(plan(setting("banner", true, true)).quietOngoing)
        assertTrue(plan(setting("full", true, true), canFull = false).quietOngoing)
        assertFalse(plan(setting("full", true, true)).quietOngoing)
        assertFalse(plan(setting("float", true, true)).quietOngoing)
        assertFalse(plan(setting("tray", true, true)).quietOngoing)
        assertFalse(plan(setting("full", true, true), locked = true).quietOngoing)
        assertFalse(plan(setting("banner", true, true), first = false).quietOngoing)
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
    fun style_full_opens_the_call_screen_locked_or_not_unless_the_lock_screen_must_hide_it() {
        assertTrue(plan(setting("full", false, false), locked = true).launchScreen)
        assertTrue(plan(setting("full", true, true), locked = false).launchScreen)
        assertFalse(plan(setting("full", true, true), locked = true, canFull = false).launchScreen)
        assertFalse(plan(setting("full", true, true), locked = false, canFull = false).launchScreen)
        val hidden = plan(setting("full", true, true).copy(lock = "hidden"), locked = true)
        assertFalse(hidden.launchScreen)
        assertFalse(hidden.fullScreen)
        assertTrue(hidden.alert)
        // "Hidden" only guards the lock screen: an unlocked phone still gets the screen.
        assertTrue(plan(setting("full", true, true).copy(lock = "hidden"), locked = false).launchScreen)
        // The full-screen intent itself stays for the locked screen.
        assertFalse(plan(setting("full", true, true), locked = false).fullScreen)
        for (style in listOf("float", "banner", "tray")) {
            assertFalse(style, plan(setting(style, true, true), locked = true).launchScreen)
            assertFalse(style, plan(setting(style, true, true), locked = false).launchScreen)
        }
    }

    @Test
    fun full_and_banner_are_told_apart_on_a_screen_in_use() {
        val full = plan(setting("full", true, true))
        val banner = plan(setting("banner", true, true))
        assertTrue(full.launchScreen)
        assertEquals(HeadsUp.NONE, full.headsUp)
        assertFalse(banner.launchScreen)
        assertEquals(HeadsUp.BANNER, banner.headsUp)
    }

    @Test
    fun the_app_plays_the_notice_sound_once_when_the_system_holds_it_back() {
        // In a call Android plays only a short beep: the app plays the sound, the ongoing notice stays quiet.
        for (style in listOf("full", "float", "banner", "tray")) {
            val p = plan(setting(style, sound = true, vibrate = false), inCall = true, dailySound = true)
            assertTrue(style, p.appSound)
            assertTrue(style, p.quietOngoing)
            assertFalse(style, p.appVibrate)
        }
        // The floating card cannot ring: the app plays sound and vibration out of a call too.
        val card = plan(setting("float", sound = true, vibrate = true), dailySound = true)
        assertTrue(card.appSound)
        assertTrue(card.appVibrate)
        assertTrue(card.quietOngoing)
        // No sound set, the phone silenced for the AI mode, or a banner out of a call: nothing extra.
        assertFalse(plan(setting("float", sound = false, vibrate = true), inCall = true, dailySound = true).appSound)
        assertFalse(plan(setting("float", sound = true, vibrate = true), inCall = true, dailySound = false).appSound)
        assertFalse(plan(setting("banner", sound = true, vibrate = true), dailySound = true).appSound)
        assertFalse(plan(setting("float", true, true), first = false, inCall = true, dailySound = true).appSound)
        // The in-call vibration stays the one of vibrateInCall.
        assertTrue(plan(setting("float", true, true), inCall = true, dailySound = true).vibrateInCall)
    }

    @Test
    fun ai_live_switched_off_hides_the_call_notice_only_for_the_ais_call() {
        assertTrue(NotifyRules.hideAiLiveNotice(inAiCall = true, aiLiveOn = false))
        assertFalse(NotifyRules.hideAiLiveNotice(inAiCall = true, aiLiveOn = true))
        // The owner's own call and the standby notice are not the AI's call notice.
        assertFalse(NotifyRules.hideAiLiveNotice(inAiCall = false, aiLiveOn = false))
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

    @Test
    fun system_disabled_notifications_or_lowered_channels_hold_back_live_alerts() {
        for (style in listOf("full", "float", "banner", "tray")) {
            val s = setting(style, sound = true, vibrate = true)
            assertEquals(
                LiveAlert.NONE,
                NotifyRules.liveAlert(s, true, false, false, true, inCall = true, dailySound = true, notifEnabled = false),
            )
            assertEquals(
                LiveAlert.NONE,
                NotifyRules.liveAlert(s, true, false, false, true, inCall = true, dailySound = true, channelBlocked = true),
            )
        }
        val loweredFull = NotifyRules.liveAlert(
            setting("full", sound = true, vibrate = true),
            firstPublish = true,
            screenShowing = false,
            ownerOnCall = false,
            canFullScreen = true,
            inCall = true,
            dailySound = true,
            channelPopLow = true,
        )
        assertFalse(loweredFull.launchScreen)
        assertFalse(loweredFull.fullScreen)
        assertEquals(HeadsUp.NONE, loweredFull.headsUp)
        assertTrue(loweredFull.appSound)

        val silentLoweredBanner = NotifyRules.liveAlert(
            setting("banner", sound = false, vibrate = false),
            firstPublish = true,
            screenShowing = false,
            ownerOnCall = false,
            canFullScreen = true,
            channelPopLow = true,
        )
        assertEquals(LiveAlert.NONE, silentLoweredBanner)

        val mutedChannel = NotifyRules.liveAlert(
            setting("banner", sound = true, vibrate = true),
            firstPublish = true,
            screenShowing = false,
            ownerOnCall = false,
            canFullScreen = true,
            inCall = true,
            dailySound = true,
            channelSoundOff = true,
        )
        assertFalse(mutedChannel.appSound)
        assertTrue(mutedChannel.vibrateInCall)
    }
}
