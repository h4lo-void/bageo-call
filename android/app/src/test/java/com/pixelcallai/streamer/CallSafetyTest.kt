// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.media.AudioManager
import android.telecom.Call
import android.telecom.DisconnectCause
import android.telephony.TelephonyManager
import com.pixelcallai.streamer.RingHandoffRules.Ringer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Calls the AI must leave to the owner (emergency), the important alert, a ring answered
 * elsewhere, the call screen's own call, the call state kept over an app restart, and how
 * a call ended (contract B).
 */
class CallSafetyTest {
    // ------------------------------------------------------------- emergency calls

    @Test
    fun an_emergency_number_dialed_here_is_the_owners_call() {
        assertTrue(CallSafety.isOwnersOnly(outgoing = true, dialedEmergencyNumber = true, emergencyCallbackMode = false, networkEmergency = false))
        // The network says it is an emergency call although the phone's list did not.
        assertTrue(CallSafety.isOwnersOnly(outgoing = true, dialedEmergencyNumber = false, emergencyCallbackMode = false, networkEmergency = true))
        // An ordinary call dialed here is not.
        assertFalse(CallSafety.isOwnersOnly(outgoing = true, dialedEmergencyNumber = false, emergencyCallbackMode = false, networkEmergency = false))
    }

    @Test
    fun the_emergency_service_calling_back_is_the_owners_call() {
        assertTrue(CallSafety.isOwnersOnly(outgoing = false, dialedEmergencyNumber = false, emergencyCallbackMode = true, networkEmergency = false))
        // An incoming call from a number that looks like an emergency number, without the
        // callback mark, is an ordinary incoming call (the AI may take it).
        assertFalse(CallSafety.isOwnersOnly(outgoing = false, dialedEmergencyNumber = true, emergencyCallbackMode = false, networkEmergency = false))
    }

    @Test
    fun an_emergency_call_is_never_taken_for_the_agents_dial() {
        // The agent's place_call was pending when the owner dialed 112: still the owner's.
        assertFalse(CallSafety.isAgentCallback(outgoing = true, agentDialPending = true, ownersOnly = true))
        assertTrue(CallSafety.isAgentCallback(outgoing = true, agentDialPending = true, ownersOnly = false))
        assertFalse(CallSafety.isAgentCallback(outgoing = false, agentDialPending = true, ownersOnly = false))
        assertFalse(CallSafety.isAgentCallback(outgoing = true, agentDialPending = false, ownersOnly = false))
    }

    @Test
    fun an_emergency_call_is_never_muted_or_given_to_the_ai() {
        val info = SilentInCallService.CallInfo(
            instanceId = 7L,
            callerId = "112",
            simCountry = "",
            simSubId = null,
            outgoing = true,
            agentCallback = false,
            ownersOnly = true,
        )
        assertTrue(info.ownCall)
        // An emergency service calling back (incoming) counts as the owner's own call too.
        assertTrue(info.copy(outgoing = false).ownCall)
        // Ordinary calls as before.
        assertTrue(info.copy(ownersOnly = false).ownCall)
        assertFalse(info.copy(ownersOnly = false, agentCallback = true).ownCall)
        assertFalse(info.copy(ownersOnly = false, outgoing = false).ownCall)
    }

    @Test
    fun an_emergency_call_off_hook_is_the_owners_even_while_the_agent_dials() {
        assertEquals(
            CallAudioService.OffhookKind.OWN,
            CallAudioService.classifyOffhook(agentCallback = true, answeredRing = false, ownCall = false, emergency = true),
        )
        assertEquals(
            CallAudioService.OffhookKind.OWN,
            CallAudioService.classifyOffhook(agentCallback = false, answeredRing = true, ownCall = null, emergency = true),
        )
        // Without an emergency call nothing changes.
        assertEquals(
            CallAudioService.OffhookKind.AI,
            CallAudioService.classifyOffhook(agentCallback = true, answeredRing = false, ownCall = false),
        )
    }

    @Test
    fun the_fallback_emergency_list_covers_common_short_numbers_only() {
        // Written with separators, or with full-width or Arabic-Indic digits: the same number.
        for (n in listOf("112", "911", "999", "000", "110", "119", "1 1 2", "11-2", "+112", "(119)", "1.1.0", "11２", "１１２", "١١٢", "۹۱۱")) {
            assertTrue(n, CallSafety.isCommonEmergencyNumber(n))
        }
        for (n in listOf("", "1", "1234", "0912345678", "+886912345678", "*112#", "112#", "112a", "11 2,1", "１２３４")) {
            assertFalse(n, CallSafety.isCommonEmergencyNumber(n))
        }
    }

    @Test
    fun an_emergency_number_the_phones_list_misses_still_starts_the_pause() {
        // The phone's list says no (no SIM, list not loaded, written with spaces): the
        // fallback list still counts, so the hour after the call is kept for the owner.
        assertTrue(CallSafety.isEmergencyDial(phoneSays = false, number = "119"))
        assertTrue(CallSafety.isEmergencyDial(phoneSays = false, number = "1 1 2"))
        assertTrue(CallSafety.isEmergencyDial(phoneSays = null, number = "911"))
        // The phone's own list (a local number the fallback list does not have).
        assertTrue(CallSafety.isEmergencyDial(phoneSays = true, number = "1999"))
        // An ordinary number stays an ordinary call.
        assertFalse(CallSafety.isEmergencyDial(phoneSays = false, number = "0912345678"))
        assertFalse(CallSafety.isEmergencyDial(phoneSays = null, number = "*119#"))
        // And an emergency call dialed here is the owner's call.
        assertTrue(
            CallSafety.isOwnersOnly(
                outgoing = true,
                dialedEmergencyNumber = CallSafety.isEmergencyDial(phoneSays = false, number = "112"),
                emergencyCallbackMode = false,
                networkEmergency = false,
            ),
        )
    }

    // ------------------------------------------------------------- a second call during the pause

    @Test
    fun a_second_call_during_the_pause_is_never_declined_as_call_waiting() {
        // The owner is on a call; a second call rings an hour after an emergency call (it is
        // the owner's: ownersOnly). AI mode does not decline it.
        val ownersOnly = CallSafety.isOwnersOnly(
            outgoing = false,
            dialedEmergencyNumber = false,
            emergencyCallbackMode = false,
            networkEmergency = false,
            afterEmergencyDial = true,
        )
        assertTrue(ownersOnly)
        assertFalse(CallSafety.rejectsAsCallWaiting(madeByMerge = false, ownersOnly = ownersOnly, aiMode = true) { true })
        // Outside the pause an AI phone declines call waiting as before.
        assertTrue(CallSafety.rejectsAsCallWaiting(madeByMerge = false, ownersOnly = false, aiMode = true) { true })
        assertFalse(CallSafety.rejectsAsCallWaiting(madeByMerge = false, ownersOnly = false, aiMode = false) { true })
    }

    @Test
    fun a_second_call_rings_after_the_owner_answered_the_first_during_the_pause() {
        val calls = HandedCalls()
        // The first call during the pause rings for the owner, who answers it.
        val first = calls.add(instanceId = 3L, caller = "+15550100", aiMissed = false, emergency = true)
        assertTrue(first != null)
        assertTrue(calls.alerting() === first)
        calls.settle(3L)
        assertNull(calls.alerting())
        // The emergency service calls back while the owner talks: it is handed over too and alerts.
        val second = calls.add(instanceId = 4L, caller = "119", aiMissed = false, emergency = true)
        assertTrue(second != null)
        assertTrue(calls.alerting() === second)
        // Another call is up: the call-waiting tone (ring, vibration and its own notice and screen).
        val alert = RingHandoffRules.alertFor(RingHandoffRules.Kind.EMERGENCY, Ringer.SILENT, false, vibrateWhenRinging = false, aiQuiet = true)
        assertTrue(alert.vibrate)
        assertTrue(alert.passSilence)
        assertEquals(RingHandoffRules.Sound.CALL_WAITING_TONE, RingHandoffRules.soundFor(alert, otherCallUp = true))
        // The first call ends: the second rings on, now as a ringtone.
        assertTrue(calls.remove(3L, noCallsLeft = false).single() === first)
        assertTrue(calls.alerting() === second)
        assertEquals(RingHandoffRules.Sound.RINGTONE, RingHandoffRules.soundFor(alert, otherCallUp = false))
        // Not taken: it ends unanswered and gets a missed-call notice.
        val gone = calls.remove(4L, noCallsLeft = true)
        assertFalse(gone.single().settled)
        assertTrue(calls.isEmpty)
    }

    @Test
    fun a_second_call_rings_next_to_one_that_still_rings_during_the_pause() {
        val calls = HandedCalls()
        val first = calls.add(instanceId = 3L, caller = "", aiMissed = false, emergency = true)
        val second = calls.add(instanceId = 4L, caller = "119", aiMissed = false, emergency = true)
        assertTrue(second != null)
        // The newest one alerts; the owner declines it and the first one alerts again.
        assertTrue(calls.alerting() === second)
        calls.settle(4L)
        assertTrue(calls.alerting() === first)
        // The same call handed over again (SilentInCallService, then the call service) adds nothing.
        assertNull(calls.add(instanceId = 3L, caller = "", aiMissed = false, emergency = true))
        // A call not known (0) is not added next to handed calls (it may be one of them).
        assertNull(calls.add(instanceId = 0L, caller = "", aiMissed = true, emergency = false))
    }

    @Test
    fun outside_the_pause_a_second_ordinary_ring_next_to_a_ringing_one_adds_nothing() {
        val calls = HandedCalls()
        calls.add(instanceId = 3L, caller = "", aiMissed = true, emergency = false)
        assertNull(calls.add(instanceId = 4L, caller = "", aiMissed = true, emergency = false))
        // Once the owner answered the first one, a later ring is handed over (call waiting).
        calls.settle(3L)
        assertTrue(calls.add(instanceId = 4L, caller = "", aiMissed = false, emergency = false) != null)
        // A call handed as not known (0) stands for any call, as before.
        val unknown = HandedCalls()
        val h = unknown.add(instanceId = 0L, caller = "", aiMissed = true, emergency = false)
        assertTrue(unknown.settle(9L) === h)
        assertTrue(unknown.remove(9L, noCallsLeft = false).single() === h)
    }

    @Test
    fun no_sound_when_the_alert_has_none() {
        val buzz = RingHandoffRules.alertFor(Ringer.VIBRATE, dndAllowsCall = true, vibrateWhenRinging = true)
        assertEquals(RingHandoffRules.Sound.NONE, RingHandoffRules.soundFor(buzz, otherCallUp = true))
        assertEquals(RingHandoffRules.Sound.NONE, RingHandoffRules.soundFor(buzz, otherCallUp = false))
    }

    // ------------------------------------------------------------- the AI's last answer retry

    @Test
    fun the_answer_key_press_goes_out_only_for_the_one_call_that_rings() {
        assertTrue(CallAudioService.keyAnswerAllowed(target = 5L, onlyTargetRings = true, ownersOnlyRings = false))
        // Another call rings too (or instead): the key press could answer that one.
        assertFalse(CallAudioService.keyAnswerAllowed(target = 5L, onlyTargetRings = false, ownersOnlyRings = false))
        // The call is not known, or the in-call service cannot tell.
        assertFalse(CallAudioService.keyAnswerAllowed(target = 0L, onlyTargetRings = true, ownersOnlyRings = false))
        assertFalse(CallAudioService.keyAnswerAllowed(target = 5L, onlyTargetRings = null, ownersOnlyRings = false))
        // An emergency callback (or the hour after an emergency call) rings: never.
        assertFalse(CallAudioService.keyAnswerAllowed(target = 5L, onlyTargetRings = true, ownersOnlyRings = true))
    }

    // ------------------------------------------------------------- an hour after an emergency call

    private class MemoryStore : EmergencyPauseState.Store {
        override var dialedAt: Long? = null
    }

    private val minute = 60_000L
    private val dialedAt = 1_800_000_000_000L

    /** An ordinary incoming call (no callback mark) while [state] says paused or not. */
    private fun ordinaryCallIsOwners(state: EmergencyPauseState, now: Long): Boolean =
        CallSafety.isOwnersOnly(
            outgoing = false,
            dialedEmergencyNumber = false,
            emergencyCallbackMode = false,
            networkEmergency = false,
            afterEmergencyDial = state.isPaused(now),
        )

    @Test
    fun an_ordinary_call_59_minutes_after_an_emergency_call_rings_the_owner() {
        val state = EmergencyPauseState(MemoryStore())
        assertFalse(ordinaryCallIsOwners(state, dialedAt))
        state.onEmergencyDialed(dialedAt)
        assertTrue(ordinaryCallIsOwners(state, dialedAt + 59 * minute))
        assertEquals(dialedAt + 60 * minute, state.endsAt(dialedAt + 59 * minute))
        // Calls the owner dials meanwhile stay as before (only an emergency number is the owner's own).
        assertFalse(
            CallSafety.isOwnersOnly(outgoing = true, dialedEmergencyNumber = false, emergencyCallbackMode = false, networkEmergency = false, afterEmergencyDial = true),
        )
    }

    @Test
    fun the_ai_answers_again_61_minutes_after_an_emergency_call() {
        val state = EmergencyPauseState(MemoryStore())
        state.onEmergencyDialed(dialedAt)
        assertFalse(ordinaryCallIsOwners(state, dialedAt + 61 * minute))
        assertNull(state.endsAt(dialedAt + 61 * minute))
        // The emergency callback mark still counts on its own.
        assertTrue(
            CallSafety.isOwnersOnly(outgoing = false, dialedEmergencyNumber = false, emergencyCallbackMode = true, networkEmergency = false, afterEmergencyDial = false),
        )
    }

    @Test
    fun resume_ai_answering_ends_the_pause_at_once() {
        val state = EmergencyPauseState(MemoryStore())
        state.onEmergencyDialed(dialedAt)
        assertTrue(state.isPaused(dialedAt + 5 * minute))
        state.resume()
        assertFalse(ordinaryCallIsOwners(state, dialedAt + 5 * minute + 1))
        assertNull(state.endsAt(dialedAt + 5 * minute + 1))
    }

    @Test
    fun an_errand_due_during_the_pause_is_not_dialed_until_the_pause_is_over() {
        val state = EmergencyPauseState(MemoryStore())
        state.onEmergencyDialed(dialedAt)
        // A scheduled errand comes due 20 minutes after the emergency call: not dialed,
        // the agent is told to wait (its "a call came in" wait) and until when.
        val during = state.endsAt(dialedAt + 20 * minute)
        assertEquals(dialedAt + 60 * minute, during)
        assertEquals("incoming_call", CallAudioService.placeCallRefusalDuringPause(during))
        // Once the pause is over, the same errand is dialed.
        val after = state.endsAt(dialedAt + 60 * minute + 1)
        assertNull(after)
        assertNull(CallAudioService.placeCallRefusalDuringPause(after))
        // "Resume AI answering" ends the wait at once too.
        val resumed = EmergencyPauseState(MemoryStore())
        resumed.onEmergencyDialed(dialedAt)
        resumed.resume()
        assertNull(CallAudioService.placeCallRefusalDuringPause(resumed.endsAt(dialedAt + minute)))
    }

    @Test
    fun the_pause_keeps_its_time_over_a_restart_of_the_app_or_the_phone() {
        val store = MemoryStore()
        EmergencyPauseState(store).onEmergencyDialed(dialedAt)
        // A new process (or a phone that started again) reads the same wall-clock time.
        val afterRestart = EmergencyPauseState(store)
        assertTrue(ordinaryCallIsOwners(afterRestart, dialedAt + 30 * minute))
        assertEquals(dialedAt + 60 * minute, afterRestart.endsAt(dialedAt + 30 * minute))
        // A phone that was off past the hour: over.
        assertFalse(ordinaryCallIsOwners(EmergencyPauseState(store), dialedAt + 75 * minute))
        assertNull(store.dialedAt)
    }

    // ------------------------------------------------------------- important alert (H8)

    private fun importantAlert(ringer: Ringer, dndAllows: Boolean, aiQuiet: Boolean) =
        RingHandoffRules.alertFor(RingHandoffRules.Kind.IMPORTANT, ringer, dndAllows, vibrateWhenRinging = true, aiQuiet = aiQuiet)

    @Test
    fun a_whitelist_call_rings_through_the_silent_ai_modes_own_silence() {
        // Bageo turned the ring volume to zero and Do Not Disturb on, not the owner.
        for (ringer in Ringer.values()) {
            val a = importantAlert(ringer, dndAllows = false, aiQuiet = true)
            assertTrue(a.sound)
            assertTrue(a.vibrate)
            assertTrue(a.passSilence)
        }
    }

    @Test
    fun a_whitelist_call_does_not_ring_through_the_owners_own_do_not_disturb() {
        val dnd = importantAlert(Ringer.NORMAL, dndAllows = false, aiQuiet = false)
        assertFalse(dnd.sound)
        assertFalse(dnd.vibrate)
        assertFalse(dnd.passSilence)
        // Do Not Disturb that lets this caller through (the phone's own rules): it rings.
        val allowed = importantAlert(Ringer.NORMAL, dndAllows = true, aiQuiet = false)
        assertTrue(allowed.sound)
        assertFalse(allowed.passSilence)
    }

    @Test
    fun a_whitelist_call_follows_the_owners_own_vibrate_or_silent_ringer() {
        val buzz = importantAlert(Ringer.VIBRATE, dndAllows = true, aiQuiet = false)
        assertFalse(buzz.sound)
        assertTrue(buzz.vibrate)
        val silent = importantAlert(Ringer.SILENT, dndAllows = true, aiQuiet = false)
        assertFalse(silent.sound)
        assertFalse(silent.vibrate)
    }

    @Test
    fun an_emergency_callback_always_rings_and_an_ordinary_handoff_rings_without_a_saved_record() {
        for (ringer in Ringer.values()) {
            for (dnd in listOf(true, false)) {
                val e = RingHandoffRules.alertFor(RingHandoffRules.Kind.EMERGENCY, ringer, dnd, vibrateWhenRinging = false, aiQuiet = false)
                assertTrue(e.sound)
                assertTrue(e.vibrate)
                assertTrue(e.passSilence)
            }
        }
        // Was: an ordinary ring in the quiet AI mode followed the phone's current silence
        // and did not sound. A handed-back ordinary call now rings when no owner record
        // was saved (the silence on the phone is Bageo's).
        val ordinary = RingHandoffRules.alertFor(RingHandoffRules.Kind.ORDINARY, Ringer.NORMAL, false, vibrateWhenRinging = true, aiQuiet = true)
        assertTrue(ordinary.sound)
        assertTrue(ordinary.vibrate)
        assertTrue(ordinary.passSilence)
    }

    @Test
    fun turning_silence_off_during_a_call_still_lets_an_important_caller_ring() {
        // The setting already says daily sound, but the release has not run: a call is up,
        // or a switch has not finished. Bageo's Do Not Disturb is still on. An important
        // caller must not be treated as blocked by the owner's own silence.
        assertTrue(aiQuietForAlert(aiEnabled = true, dailySound = true, silenceReleasePending = true))
        val alert = RingHandoffRules.alertFor(
            RingHandoffRules.Kind.IMPORTANT,
            Ringer.SILENT,
            dndAllowsCall = false,
            vibrateWhenRinging = true,
            aiQuiet = true,
        )
        assertTrue(alert.sound)
        assertTrue(alert.vibrate)
        assertTrue(alert.passSilence)
    }

    @Test
    fun an_ordinary_call_handed_back_in_the_quiet_ai_mode_rings() {
        // No owner record: the silent ringer and Do Not Disturb are Bageo's. The call
        // the AI did not take must ring and vibrate.
        val ordinary = RingHandoffRules.alertFor(
            RingHandoffRules.Kind.ORDINARY,
            Ringer.SILENT,
            dndAllowsCall = false,
            vibrateWhenRinging = true,
            aiQuiet = true,
        )
        assertTrue(ordinary.sound)
        assertTrue(ordinary.vibrate)
        assertTrue(ordinary.passSilence)
    }

    @Test
    fun turning_silence_off_during_a_switch_queues_a_release_and_still_rings() {
        assertTrue(silenceReleaseNeeded(aiEnabled = true, dailySoundNow = true, couldNotApply = true))
        assertFalse(silenceReleaseNeeded(aiEnabled = true, dailySoundNow = true, couldNotApply = false))
        assertTrue(
            resyncAfterSwitch(
                aiEnabled = true,
                dailySoundNow = true,
                appliedNoDnd = false,
                releasePending = true,
            ),
        )
        // The switch that just ran already skipped Do Not Disturb: do not run it again.
        assertFalse(
            resyncAfterSwitch(
                aiEnabled = true,
                dailySoundNow = true,
                appliedNoDnd = true,
                releasePending = true,
            ),
        )
        assertTrue(aiQuietForAlert(aiEnabled = true, dailySound = true, silenceReleasePending = true))
    }

    @Test
    fun an_important_caller_rings_after_silence_is_turned_off_until_the_release_finishes() {
        val during = RingHandoffRules.alertFor(
            RingHandoffRules.Kind.IMPORTANT,
            Ringer.SILENT,
            dndAllowsCall = false,
            vibrateWhenRinging = true,
            aiQuiet = aiQuietForAlert(aiEnabled = true, dailySound = true, silenceReleasePending = true),
        )
        assertTrue(during.sound)
        assertTrue(during.passSilence)
        // Once the release has finished, the owner's own silence is followed.
        val after = RingHandoffRules.alertFor(
            RingHandoffRules.Kind.IMPORTANT,
            Ringer.SILENT,
            dndAllowsCall = false,
            vibrateWhenRinging = true,
            aiQuiet = aiQuietForAlert(aiEnabled = true, dailySound = true, silenceReleasePending = false),
        )
        assertFalse(after.sound)
        assertFalse(after.passSilence)
    }

    @Test
    fun an_ordinary_handoff_rings_when_the_owner_had_sound() {
        val a = handedOrdinary(RingHandoffRules.OwnerBefore(Ringer.NORMAL, dndAllowsCall = true))
        assertTrue(a.sound)
        assertTrue(a.vibrate)
        assertTrue(a.passSilence)
    }

    @Test
    fun an_ordinary_handoff_only_vibrates_when_the_owner_had_vibrate() {
        val a = handedOrdinary(RingHandoffRules.OwnerBefore(Ringer.VIBRATE, dndAllowsCall = true))
        assertFalse(a.sound)
        assertTrue(a.vibrate)
        assertTrue(a.passSilence)
    }

    @Test
    fun an_ordinary_handoff_stays_quiet_when_the_owner_had_silent() {
        val a = handedOrdinary(RingHandoffRules.OwnerBefore(Ringer.SILENT, dndAllowsCall = true))
        assertFalse(a.sound)
        assertFalse(a.vibrate)
        assertFalse(a.passSilence)
    }

    @Test
    fun an_ordinary_handoff_stays_quiet_when_the_owner_had_do_not_disturb() {
        val a = handedOrdinary(RingHandoffRules.OwnerBefore(Ringer.NORMAL, dndAllowsCall = false))
        assertFalse(a.sound)
        assertFalse(a.vibrate)
        assertFalse(a.passSilence)
    }

    @Test
    fun an_ordinary_ring_through_silence_is_put_back_when_it_stops() {
        val a = handedOrdinary(RingHandoffRules.OwnerBefore(Ringer.NORMAL, dndAllowsCall = true))
        assertTrue(a.passSilence)
        // Raised 0 -> 5 for the ring, then stopped: back to 0. passSilence does not turn
        // Do Not Disturb off, so it stays on when the alert stops.
        assertEquals(0, RingHandoffRules.ringVolumeToRestore(before = 0, raisedTo = 5, current = 5, sameModeAsRaise = true))
        assertTrue(RingHandoffRules.dndStaysAfterPassedSilence(wasOn = true))
    }

    @Test
    fun the_owners_quiet_settings_are_saved_only_when_entering_ai_from_a_normal_phone() {
        assertTrue(shouldSaveOwnerQuiet(hasRecord = false, bageoMuting = false, enteringFromNormal = true))
        assertFalse(shouldSaveOwnerQuiet(hasRecord = true, bageoMuting = false, enteringFromNormal = true))
        assertFalse(shouldSaveOwnerQuiet(hasRecord = false, bageoMuting = true, enteringFromNormal = true))
        assertFalse(shouldSaveOwnerQuiet(hasRecord = false, bageoMuting = false, enteringFromNormal = false))
        assertTrue(ownerDndAllows(filter = 1, all = 1, unknown = 0))
        assertFalse(ownerDndAllows(filter = 3, all = 1, unknown = 0))
    }

    private fun handedOrdinary(before: RingHandoffRules.OwnerBefore?) =
        RingHandoffRules.alertFor(
            RingHandoffRules.Kind.ORDINARY,
            Ringer.SILENT,
            dndAllowsCall = false,
            vibrateWhenRinging = true,
            aiQuiet = true,
            ownerBefore = before,
        )

    @Test
    fun a_ring_volume_left_raised_by_a_stopped_app_goes_back_at_the_next_start() {
        // Raised 0 -> 5 for an alert, the app was stopped: back to 0 at start.
        assertEquals(0, RingHandoffRules.ringVolumeToRestore(before = 0, raisedTo = 5, current = 5, sameModeAsRaise = true))
        // The owner (or a switch to a normal phone) changed it since: left alone.
        assertNull(RingHandoffRules.ringVolumeToRestore(before = 0, raisedTo = 5, current = 7, sameModeAsRaise = true))
        assertNull(RingHandoffRules.ringVolumeToRestore(before = 0, raisedTo = 5, current = 5, sameModeAsRaise = false))
    }

    // ------------------------------------------------------------- mode switch during a call

    @Test
    fun a_wifi_or_second_sim_call_is_a_call_for_the_mode_switch() {
        val idle = TelephonyManager.CALL_STATE_IDLE
        // TelephonyManager says IDLE, but Telecom or Bageo has the call (Wi-Fi calling, eSIM).
        assertFalse(decidePhoneIdle(idle, telecomInCall = true, bageoSeesCall = false, audioMode = AudioManager.MODE_IN_CALL))
        assertFalse(decidePhoneIdle(idle, telecomInCall = false, bageoSeesCall = true, audioMode = AudioManager.MODE_NORMAL))
        assertFalse(decidePhoneIdle(TelephonyManager.CALL_STATE_OFFHOOK, telecomInCall = false, bageoSeesCall = false, audioMode = null))
        assertTrue(decidePhoneIdle(idle, telecomInCall = false, bageoSeesCall = false, audioMode = AudioManager.MODE_NORMAL))
        assertTrue(decidePhoneIdle(idle, telecomInCall = null, bageoSeesCall = false, audioMode = null))
        // Nothing readable: the audio mode decides.
        assertFalse(decidePhoneIdle(null, telecomInCall = null, bageoSeesCall = false, audioMode = AudioManager.MODE_IN_CALL))
        assertTrue(decidePhoneIdle(null, telecomInCall = null, bageoSeesCall = false, audioMode = AudioManager.MODE_NORMAL))
    }

    // ------------------------------------------------------------- answered on a headset (H5)

    @Test
    fun a_ring_answered_before_the_ai_sent_its_answer_is_the_owners() {
        // Nothing sent yet: a headset, the car or a watch answered.
        assertTrue(CallAudioService.answeredOutsideBageo(answerScheduled = true, issuedFor = null, activeInstance = 7L))
        // The AI's answer went out for this very call: the AI's.
        assertFalse(CallAudioService.answeredOutsideBageo(answerScheduled = true, issuedFor = 7L, activeInstance = 7L))
        // The answer went out for call 7, but call 8 went up: not the AI's answer.
        assertTrue(CallAudioService.answeredOutsideBageo(answerScheduled = true, issuedFor = 7L, activeInstance = 8L))
        // Calls not known: the answer counts.
        assertFalse(CallAudioService.answeredOutsideBageo(answerScheduled = true, issuedFor = 0L, activeInstance = 8L))
        assertFalse(CallAudioService.answeredOutsideBageo(answerScheduled = true, issuedFor = 7L, activeInstance = 0L))
        // No ring waiting for the AI: nothing to decide.
        assertFalse(CallAudioService.answeredOutsideBageo(answerScheduled = false, issuedFor = null, activeInstance = 7L))
    }

    // ------------------------------------------------------------- the call screen's own call (H4, H10)

    @Test
    fun the_call_screen_closes_only_when_its_own_call_ended() {
        assertTrue(CallScreenRules.shouldClose(CallScreenRules.Seen.GONE, null))
        assertTrue(CallScreenRules.shouldClose(CallScreenRules.Seen.LIVE, Call.STATE_DISCONNECTED))
        assertTrue(CallScreenRules.shouldClose(CallScreenRules.Seen.LIVE, Call.STATE_DISCONNECTING))
        assertFalse(CallScreenRules.shouldClose(CallScreenRules.Seen.LIVE, Call.STATE_RINGING))
        assertFalse(CallScreenRules.shouldClose(CallScreenRules.Seen.LIVE, Call.STATE_ACTIVE))
        // The in-call service is not bound for a moment: the screen stays.
        assertFalse(CallScreenRules.shouldClose(CallScreenRules.Seen.NOT_BOUND, null))
    }

    @Test
    fun an_old_screen_does_not_touch_the_next_call() {
        // Call 3 rang and ended; call 4 rings now. Call 3's screen buttons act on nothing.
        assertFalse(CallScreenRules.buttonTargets(buttonInstance = 3L, targetInstance = 4L))
        assertTrue(CallScreenRules.buttonTargets(buttonInstance = 4L, targetInstance = 4L))
        // Nothing rings (or the AI has no call): nothing to act on.
        assertFalse(CallScreenRules.buttonTargets(buttonInstance = 3L, targetInstance = 0L))
        // A button that names no call (an older notice) acts on nothing, not on the call there is now.
        assertFalse(CallScreenRules.buttonTargets(buttonInstance = 0L, targetInstance = 4L))
        assertFalse(CallScreenRules.buttonTargets(buttonInstance = 0L, targetInstance = 0L))
    }

    @Test
    fun a_ring_because_the_ai_cannot_answer_is_not_shown_as_an_important_call() {
        assertTrue(CallScreenRules.isAiUnavailable("ai_unavailable"))
        assertTrue(CallScreenRules.isAiUnavailable(" ai_unavailable "))
        // A whitelist caller (reason "whitelist") or none: the important-call screen as before.
        assertFalse(CallScreenRules.isAiUnavailable("whitelist"))
        assertFalse(CallScreenRules.isAiUnavailable(""))
    }

    @Test
    fun the_screen_shows_the_call_controls_only_once_the_call_is_up() {
        val sent = 10_000L
        assertEquals(CallScreenRules.AnswerWait.WAITING, CallScreenRules.answerWait(sent, sent + 500, Call.STATE_RINGING))
        assertEquals(CallScreenRules.AnswerWait.CONNECTED, CallScreenRules.answerWait(sent, sent + 500, Call.STATE_ACTIVE))
        assertEquals(
            CallScreenRules.AnswerWait.FAILED,
            CallScreenRules.answerWait(sent, sent + CallScreenRules.ANSWER_WAIT_MS, Call.STATE_RINGING),
        )
    }

    // ------------------------------------------------------------- call state over a restart (H14)

    private val boot = CallStateStore.BootStamp(count = 41, startedAt = 1_800_000_000_000L)

    @Test
    fun the_owners_call_and_the_ais_dial_come_back_for_that_very_call() {
        val owner = CallStateStore.Saved(ownerHandling = true, agentDial = null, callKey = "1800000100000:in")
        val back = CallStateStore.decode(CallStateStore.encode(owner, savedAt = 1_000L, boot = boot), now = 5_000L, boot = boot)
        assertEquals(owner, back)
        // Telecom hands the same call over again: applied.
        assertEquals(owner, CallStateStore.stateFor(back!!, "1800000100000:in"))
        // Another call (a call that came in after the old one ended): not applied.
        assertNull(CallStateStore.stateFor(back, "1800000200000:in"))
        assertNull(CallStateStore.stateFor(back, null))
        val dial = CallStateStore.Saved(
            ownerHandling = false,
            agentDial = CallStateStore.AgentDial(callId = "預約-早上", taskId = "t=1&x\nمهمة ١", dialed = true),
            callKey = "1800000300000:out",
        )
        val text = CallStateStore.encode(dial, savedAt = 10L, boot = boot)
        assertEquals(dial, CallStateStore.decode(text, now = 20L, boot = boot))
        // No number is kept.
        assertFalse(text.contains("number"))
    }

    @Test
    fun a_call_state_of_another_boot_or_too_old_is_not_applied() {
        val owner = CallStateStore.Saved(ownerHandling = true, agentDial = null, callKey = "1800000100000:in")
        val text = CallStateStore.encode(owner, savedAt = 600_000L, boot = boot)
        // The phone started again (boot count moved on), even with a time since boot that fits.
        assertNull(CallStateStore.decode(text, now = 700_000L, boot = boot.copy(count = 42)))
        // No boot count: the boot time tells (another boot hours later).
        val noCount = CallStateStore.BootStamp(count = null, startedAt = boot.startedAt)
        val noCountText = CallStateStore.encode(owner, savedAt = 600_000L, boot = noCount)
        assertNull(CallStateStore.decode(noCountText, now = 700_000L, boot = noCount.copy(startedAt = boot.startedAt + 3_600_000L)))
        assertEquals(owner, CallStateStore.decode(noCountText, now = 700_000L, boot = noCount.copy(startedAt = boot.startedAt + 30_000L)))
        // Too old.
        assertNull(CallStateStore.decode(text, now = 600_000L + CallStateStore.MAX_AGE_MS + 1, boot = boot))
        assertEquals(owner, CallStateStore.decode(text, now = 600_000L + CallStateStore.MAX_AGE_MS, boot = boot))
    }

    @Test
    fun a_call_telecom_hands_back_late_still_gets_its_state() {
        val readAt = 100_000L
        // Telecom hands the call over 20 s or 59 s after the restart (a busy phone): still matched.
        assertTrue(CallStateStore.stillWaiting(readAt, readAt + 20_000L))
        assertTrue(CallStateStore.stillWaiting(readAt, readAt + 59_000L))
        assertTrue(CallStateStore.MATCH_WINDOW_MS >= 60_000L)
        // Much later: that call did not come back; the state is dropped.
        assertFalse(CallStateStore.stillWaiting(readAt, readAt + CallStateStore.MATCH_WINDOW_MS + 1))
        // A time since boot before the read (another boot): not waiting.
        assertFalse(CallStateStore.stillWaiting(readAt, readAt - 1))
    }

    @Test
    fun a_damaged_call_state_is_dropped() {
        assertNull(CallStateStore.decode("", now = 1L, boot = boot))
        assertNull(CallStateStore.decode("v=2\nat=1", now = 2L, boot = boot))
        assertNull(CallStateStore.decode("v=1\nat=1\nboot_count=41\nboot_at=1800000000000\nowner=1", now = 2L, boot = boot))
        assertNull(CallStateStore.decode("v=2\nat=x\nboot_count=41\nboot_at=1800000000000\nowner=1", now = 2L, boot = boot))
        assertNull(CallStateStore.decode("v=2\nat=1\nboot_count=41\nboot_at=1800000000000\nowner=yes", now = 2L, boot = boot))
        assertNull(CallStateStore.decode("v=2\nat=1\nboot_count=41\nboot_at=1800000000000\nowner=0\ndial_id=", now = 2L, boot = boot))
    }

    // ------------------------------------------------------------- contract B

    @Test
    fun call_end_says_how_the_call_ended() {
        assertEquals("LOCAL", CallSafety.disconnectCauseName(DisconnectCause.LOCAL))
        assertEquals("REMOTE", CallSafety.disconnectCauseName(DisconnectCause.REMOTE))
        assertEquals("REJECTED", CallSafety.disconnectCauseName(DisconnectCause.REJECTED))
        assertEquals("MISSED", CallSafety.disconnectCauseName(DisconnectCause.MISSED))
        assertEquals("BUSY", CallSafety.disconnectCauseName(DisconnectCause.BUSY))
        assertEquals("ERROR", CallSafety.disconnectCauseName(DisconnectCause.ERROR))
        assertEquals("OTHER", CallSafety.disconnectCauseName(DisconnectCause.OTHER))
        assertNull(CallSafety.disconnectCauseName(DisconnectCause.UNKNOWN))
        assertNull(CallSafety.disconnectCauseName(null))

        val withCause = BridgeClient.callEndFields("pixel-1", "+15550100", "LOCAL")
        assertEquals("call_end", withCause["type"])
        assertEquals("LOCAL", withCause["disconnect_cause"])
        // Not known: the field is left out, as the contract says.
        val without = BridgeClient.callEndFields("pixel-1", "", null)
        assertFalse(without.containsKey("disconnect_cause"))
        assertEquals("", without["caller_id"])
    }
}
