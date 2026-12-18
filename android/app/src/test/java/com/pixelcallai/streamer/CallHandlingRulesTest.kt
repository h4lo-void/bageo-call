// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.telephony.TelephonyManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Ring handling and the normal-phone volumes: rules that decide what the phone does. */
class CallHandlingRulesTest {
    private val ringing = TelephonyManager.CALL_STATE_RINGING
    private val offhook = TelephonyManager.CALL_STATE_OFFHOOK
    private val idle = TelephonyManager.CALL_STATE_IDLE
    private val noSignal = Long.MAX_VALUE

    @Test
    fun idle_from_telephony_does_not_cancel_a_call_telecom_still_rings() {
        // The service was just woken by the ring: TelephonyManager says IDLE, Telecom rings.
        assertTrue(CallAudioService.shouldHoldIdleForRing(false, true, ringing, true, noSignal))
        // Same while the call is up (VoWiFi lag), even with the AI session running.
        assertTrue(CallAudioService.shouldHoldIdleForRing(true, false, offhook, true, noSignal))
    }

    @Test
    fun idle_right_after_the_ring_signal_waits_for_telecom_to_add_the_call() {
        // InCallService bound (state IDLE, no call yet) or not bound (null): both wait.
        assertTrue(CallAudioService.shouldHoldIdleForRing(false, true, idle, false, 300L))
        assertTrue(CallAudioService.shouldHoldIdleForRing(false, true, null, false, 300L))
        // The wait is short: after it, IDLE is believed.
        assertFalse(
            CallAudioService.shouldHoldIdleForRing(false, true, idle, false, CallAudioService.RING_SIGNAL_GRACE_MS),
        )
    }

    @Test
    fun a_real_idle_is_not_held() {
        // Telecom removed the call (the ring signal is cleared then).
        assertFalse(CallAudioService.shouldHoldIdleForRing(false, true, idle, false, noSignal))
        // Nothing scheduled: an ordinary IDLE.
        assertFalse(CallAudioService.shouldHoldIdleForRing(false, false, idle, false, 300L))
        // An AI call ended and Telecom agrees.
        assertFalse(CallAudioService.shouldHoldIdleForRing(true, false, idle, false, 300L))
        // Telecom lists a call that neither rings nor is up (an outgoing one not dialing yet).
        assertFalse(CallAudioService.shouldHoldIdleForRing(false, true, idle, true, 300L))
    }

    @Test
    fun the_earpiece_bageo_turned_down_is_never_saved_as_the_normal_volume() {
        // Earpiece at its lowest step (1) during AI mode: keep the 8 saved before.
        assertEquals(8, chooseSavedVolume(current = 1, previous = 8, min = 1))
        // A real change by the owner is saved.
        assertEquals(10, chooseSavedVolume(current = 10, previous = 8, min = 1))
        // Nothing saved before: the current value is all there is.
        assertEquals(1, chooseSavedVolume(current = 1, previous = null, min = 1))
        assertEquals(8, chooseSavedVolume(current = null, previous = 8, min = 1))
        assertNull(chooseSavedVolume(current = null, previous = null, min = 0))
    }

    @Test
    fun a_ring_or_notification_volume_the_owner_set_to_its_lowest_is_saved_as_it_is() {
        // Only the earpiece keeps the older value; the owner's own low ring volume counts.
        assertEquals(1, chooseSavedVolume(current = 1, previous = 5, min = 1, keepPreviousAtMin = false))
        assertEquals(0, chooseSavedVolume(current = 0, previous = 5, min = 0, keepPreviousAtMin = false))
    }

    @Test
    fun the_owner_taking_a_call_hears_their_own_earpiece_volume() {
        // The volume from before the call wins over the saved normal-phone one.
        assertEquals(6, ownCallEarpieceVolume(beforeCall = 6, savedNormal = 9, min = 1, max = 15))
        // Bageo kept the earpiece at its lowest before the call: the normal-phone value.
        assertEquals(9, ownCallEarpieceVolume(beforeCall = 1, savedNormal = 9, min = 1, max = 15))
        // Nothing known: half of the maximum, never the lowest step.
        assertEquals(8, ownCallEarpieceVolume(beforeCall = null, savedNormal = 1, min = 1, max = 15))
    }

    @Test
    fun normal_phone_volumes_use_the_owners_own_values() {
        // Daily Sound: the owner's current ring volume wins over an old saved one.
        assertEquals(6, pickNormalVolume(current = 6, saved = 4, min = 0, max = 7, trustCurrent = true))
        // Silent AI mode (volumes held at zero by Bageo): the saved value.
        assertEquals(4, pickNormalVolume(current = 0, saved = 4, min = 0, max = 7, trustCurrent = false))
        // Earpiece left at its lowest step: never taken as the owner's volume.
        assertEquals(8, pickNormalVolume(current = 1, saved = 8, min = 1, max = 15, trustCurrent = true))
        // Nothing usable: half of the maximum, never zero.
        assertEquals(8, pickNormalVolume(current = 0, saved = 0, min = 0, max = 15, trustCurrent = true))
        // A stream the phone lacks is skipped.
        assertEquals(0, pickNormalVolume(current = 3, saved = 3, min = 0, max = 0, trustCurrent = true))
    }

    @Test
    fun daily_sound_requests_are_told_apart_like_the_script_does() {
        assertTrue(isNoDndId(formatModeRequestId(noDnd = true, suffix = "x1")))
        assertTrue(isNoDndId("nodnd-agent-7"))
        assertFalse(isNoDndId(formatModeRequestId(noDnd = false, suffix = "x2")))
        assertFalse(isNoDndId("agent-nodnd-7"))
    }

    @Test
    fun a_failed_switch_retry_keeps_the_daily_sound_flag() {
        // scheduleRetry uses newModeRequestId, which is retryModeRequestId. A plain local
        // id (app- + uuid) would drop nodnd- and the retry would apply full silent DND.
        val daily = retryModeRequestId(dailySound = true, suffix = "retry1")
        val silent = retryModeRequestId(dailySound = false, suffix = "retry2")
        assertEquals("app-nodnd-retry1", daily)
        assertTrue(isNoDndId(daily))
        assertEquals("app-retry2", silent)
        assertFalse(isNoDndId(silent))
        assertFalse(isNoDndId("${PhoneModeManager.LOCAL_ID_PREFIX}11111111-2222-3333-4444-555555555555"))
    }

    @Test
    fun an_offhook_from_either_source_wins_over_a_lagging_ring() {
        // VoWiFi / secondary eSIM: Telecom is already OFFHOOK, TelephonyManager still RINGING.
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(ringing, offhook))
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(offhook, ringing))
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(offhook, idle))
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(offhook, null))
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(null, offhook))
        assertEquals(offhook, CallAudioService.resolveEffectiveCallState(idle, offhook))
    }

    @Test
    fun a_ring_from_either_source_wins_over_idle() {
        assertEquals(ringing, CallAudioService.resolveEffectiveCallState(ringing, idle))
        assertEquals(ringing, CallAudioService.resolveEffectiveCallState(ringing, null))
        assertEquals(ringing, CallAudioService.resolveEffectiveCallState(idle, ringing))
        assertEquals(ringing, CallAudioService.resolveEffectiveCallState(null, ringing))
    }

    @Test
    fun idle_or_unknown_falls_through_to_telephony_then_telecom() {
        assertEquals(idle, CallAudioService.resolveEffectiveCallState(idle, idle))
        assertEquals(idle, CallAudioService.resolveEffectiveCallState(idle, null))
        assertEquals(idle, CallAudioService.resolveEffectiveCallState(null, idle))
        assertNull(CallAudioService.resolveEffectiveCallState(null, null))
    }

    @Test
    fun an_emergency_callback_is_left_alone_on_both_flavors() {
        // Bridge: ownersOnly still blocks mute / scheduled answer. The hour-after pause does not.
        assertTrue(CallAudioService.leaveRingForOwner(ownersOnly = true, emergencyPause = false, standalone = false))
        assertFalse(CallAudioService.leaveRingForOwner(ownersOnly = false, emergencyPause = true, standalone = false))
        // Standalone: either reason leaves the ring for the owner.
        assertTrue(CallAudioService.leaveRingForOwner(ownersOnly = false, emergencyPause = true, standalone = true))
        assertTrue(CallAudioService.leaveRingForOwner(ownersOnly = true, emergencyPause = false, standalone = true))
        assertFalse(CallAudioService.leaveRingForOwner(ownersOnly = false, emergencyPause = false, standalone = true))
        assertFalse(CallAudioService.leaveRingForOwner(ownersOnly = false, emergencyPause = false, standalone = false))
    }

    @Test
    fun the_ai_does_not_answer_or_decline_an_emergency_callback() {
        assertFalse(CallAudioService.aiMayTouchOwnersOnly(ownersOnly = true))
        assertFalse(CallAudioService.aiMayTouchOwnersOnly(ownersOnly = true, byOwner = false))
        // The owner's own decline may.
        assertTrue(CallAudioService.aiMayTouchOwnersOnly(ownersOnly = true, byOwner = true))
        assertTrue(CallAudioService.aiMayTouchOwnersOnly(ownersOnly = false))
        // Bridge answerActiveIfHeld: ownersOnly, or not a ringing incoming call.
        assertTrue(bridgeRefusesHeldAnswer(ownersOnly = true, ringingIncoming = true))
        assertTrue(bridgeRefusesHeldAnswer(ownersOnly = false, ringingIncoming = false))
        assertFalse(bridgeRefusesHeldAnswer(ownersOnly = false, ringingIncoming = true))
    }
}
