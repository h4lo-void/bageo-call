// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.media.AudioManager
import android.telecom.DisconnectCause
import android.telephony.TelephonyManager
import com.pixelcallai.streamer.RingHandoffRules.Ringer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Calls the AI must leave to the owner (emergency, internet calls), the important alert,
 * the call state kept over an app restart, and how a call ended (contract B).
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
        for (n in listOf("112", "911", "999", "000", "110", "119", "1 1 2", "11-2", "+112")) {
            assertTrue(n, CallSafety.isCommonEmergencyNumber(n))
        }
        for (n in listOf("", "1", "1234", "0912345678", "+886912345678", "*112#", "112#", "11２", "１１２")) {
            assertFalse(n, CallSafety.isCommonEmergencyNumber(n))
        }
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

    // ------------------------------------------------------------- internet calls

    @Test
    fun an_internet_call_keeps_the_ai_off_a_ringing_phone_call() {
        assertTrue(CallSafety.isInternetCallUp(AudioManager.MODE_IN_COMMUNICATION, false, false, ownSessionUp = false))
        assertTrue(CallSafety.isInternetCallUp(AudioManager.MODE_RINGTONE, voicePlaybackActive = true, voiceRecordingActive = false, ownSessionUp = false))
        assertTrue(CallSafety.isInternetCallUp(AudioManager.MODE_NORMAL, voicePlaybackActive = false, voiceRecordingActive = true, ownSessionUp = false))
        assertFalse(CallSafety.isInternetCallUp(AudioManager.MODE_NORMAL, false, false, ownSessionUp = false))
        assertFalse(CallSafety.isInternetCallUp(AudioManager.MODE_RINGTONE, false, false, ownSessionUp = false))
        // Bageo's own AI call audio is not an internet call of the owner's.
        assertFalse(CallSafety.isInternetCallUp(AudioManager.MODE_IN_COMMUNICATION, true, true, ownSessionUp = true))
    }

    // ------------------------------------------------------------- important alert

    @Test
    fun the_important_alert_reaches_the_owner_in_the_silent_ai_mode() {
        // Bageo set the ringer silent and Do Not Disturb on, not the owner.
        for (ringer in Ringer.values()) {
            val a = RingHandoffRules.importantAlertFor(ringer, dndAllowsCall = false, vibrateWhenRinging = false, aiQuiet = true)
            assertTrue(a.sound)
            assertTrue(a.vibrate)
            assertTrue(a.forced)
        }
    }

    @Test
    fun the_important_alert_vibrates_on_a_phone_set_to_vibrate_or_silent() {
        for (dnd in listOf(true, false)) {
            val buzz = RingHandoffRules.importantAlertFor(Ringer.VIBRATE, dndAllowsCall = dnd, vibrateWhenRinging = false, aiQuiet = false)
            assertFalse(buzz.sound)
            assertTrue(buzz.vibrate)
            val silent = RingHandoffRules.importantAlertFor(Ringer.SILENT, dndAllowsCall = dnd, vibrateWhenRinging = false, aiQuiet = false)
            assertFalse(silent.sound)
            assertTrue(silent.vibrate)
        }
    }

    @Test
    fun the_important_alert_gets_past_do_not_disturb() {
        val dnd = RingHandoffRules.importantAlertFor(Ringer.NORMAL, dndAllowsCall = false, vibrateWhenRinging = false, aiQuiet = false)
        assertTrue(dnd.sound)
        assertTrue(dnd.vibrate)
        assertTrue(dnd.forced)
        // No Do Not Disturb: the phone's own ring, vibrating as the owner set it.
        val plain = RingHandoffRules.importantAlertFor(Ringer.NORMAL, dndAllowsCall = true, vibrateWhenRinging = false, aiQuiet = false)
        assertTrue(plain.sound)
        assertFalse(plain.vibrate)
        assertFalse(plain.forced)
        // The ordinary ring for the owner is unchanged: Do Not Disturb holds it back.
        val ordinary = RingHandoffRules.alertFor(Ringer.NORMAL, dndAllowsCall = false, vibrateWhenRinging = true)
        assertFalse(ordinary.sound)
        assertFalse(ordinary.vibrate)
        assertFalse(ordinary.forced)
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

    // ------------------------------------------------------------- call state over a restart

    @Test
    fun the_owners_call_and_the_ais_dial_come_back_after_a_restart() {
        val owner = CallStateStore.Saved(ownerHandling = true, agentDial = null)
        assertEquals(owner, CallStateStore.decode(CallStateStore.encode(owner, savedAt = 1_000L), now = 5_000L))
        val dial = CallStateStore.Saved(
            ownerHandling = false,
            agentDial = CallStateStore.AgentDial(callId = "c-1", number = "+15550100", taskId = "t=1&x\n2", dialed = true),
        )
        assertEquals(dial, CallStateStore.decode(CallStateStore.encode(dial, savedAt = 1_000L), now = 5_000L))
        // Ids in any script come back unchanged.
        val words = CallStateStore.Saved(
            ownerHandling = true,
            agentDial = CallStateStore.AgentDial(callId = "預約-早上", number = "", taskId = "مهمة ١", dialed = false),
        )
        assertEquals(words, CallStateStore.decode(CallStateStore.encode(words, savedAt = 10L), now = 20L))
    }

    @Test
    fun a_call_state_from_before_a_reboot_or_too_old_is_dropped() {
        val owner = CallStateStore.Saved(ownerHandling = true, agentDial = null)
        val text = CallStateStore.encode(owner, savedAt = 600_000L)
        // The clock since boot is earlier than the save: the phone restarted.
        assertNull(CallStateStore.decode(text, now = 5_000L))
        assertNull(CallStateStore.decode(text, now = 600_000L + CallStateStore.MAX_AGE_MS + 1))
        assertEquals(owner, CallStateStore.decode(text, now = 600_000L + CallStateStore.MAX_AGE_MS))
    }

    @Test
    fun a_damaged_call_state_is_dropped() {
        assertNull(CallStateStore.decode("", now = 1L))
        assertNull(CallStateStore.decode("v=1\nat=1", now = 2L))
        assertNull(CallStateStore.decode("v=2\nat=1\nowner=1", now = 2L))
        assertNull(CallStateStore.decode("v=1\nat=x\nowner=1", now = 2L))
        assertNull(CallStateStore.decode("v=1\nat=1\nowner=yes", now = 2L))
        assertNull(CallStateStore.decode("v=1\nat=1\nowner=0\ndial_id=", now = 2L))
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
