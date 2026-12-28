// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import com.pixelcallai.streamer.PhoneModeManager.ApplyLog
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The app follows the module's mode file; it never keeps a mode the file does not have. */
class PhoneModeOutcomeTest {
    private val ai = Prefs.PHONE_MODE_AI
    private val normal = Prefs.PHONE_MODE_NORMAL

    @Test
    fun no_result_in_time_keeps_the_mode_the_app_had() {
        // Switching to a normal phone: nothing came back, so the app is still the AI phone.
        val r = resolveOutcome(normal, ai, null, null)
        assertFalse(r.ok)
        assertEquals(ai, r.mode)
        assertEquals(PhoneModeManager.ERR_FAILED, r.error)
    }

    @Test
    fun a_switch_counts_only_when_the_file_says_the_target() {
        val done = ApplyLog("id1", normal, true, "")
        val r = resolveOutcome(normal, ai, done, normal)
        assertTrue(r.ok)
        assertEquals(normal, r.mode)
        assertEquals("", r.error)

        // The script says it worked but the file still has the old mode: not a success.
        val odd = resolveOutcome(normal, ai, done, ai)
        assertFalse(odd.ok)
        assertEquals(ai, odd.mode)
    }

    @Test
    fun failed_switch_to_normal_stays_ai_and_keeps_the_blocking_mode_name() {
        // The script put the AI phone back; the name of the mode that kept Do Not Disturb on
        // is passed on as written, whatever the phone's language.
        for (name in listOf("Schlafen", "睡眠", "Не беспокоить", "おやすみ時間", "Sono")) {
            val log = ApplyLog("id2", normal, true, PhoneModeManager.ERR_DND, name)
            val r = resolveOutcome(normal, ai, log, ai)
            assertFalse(r.ok)
            assertEquals(ai, r.mode)
            assertEquals(PhoneModeManager.ERR_DND, r.error)
            assertEquals(name, r.dndMode)
        }
    }

    @Test
    fun failed_switch_to_ai_ends_as_a_normal_phone() {
        // The script undid its steps and wrote the old mode back: the app follows the file.
        val log = ApplyLog("id3", ai, true, PhoneModeManager.ERR_DND)
        val r = resolveOutcome(ai, normal, log, normal)
        assertFalse(r.ok)
        assertEquals(normal, r.mode)
        assertEquals(PhoneModeManager.ERR_DND, r.error)
    }

    @Test
    fun mode_comes_from_the_file_even_when_the_app_had_another() {
        val log = ApplyLog("id4", ai, true, PhoneModeManager.ERR_DIALER)
        assertEquals(normal, resolveOutcome(ai, ai, log, normal).mode)
        // Unknown file: the app keeps what it had.
        assertEquals(normal, resolveOutcome(ai, normal, log, null).mode)
    }

    @Test
    fun a_ring_volume_that_did_not_come_back_is_a_done_switch_with_a_warning() {
        // The script made a normal phone but the ring volume still reads 0: the switch
        // counts, and the warning reaches the screen so the owner turns the ringer up.
        val log = ApplyLog("id6", normal, true, "", warning = PhoneModeManager.WARN_VOLUME)
        val r = resolveOutcome(normal, ai, log, normal)
        assertTrue(r.ok)
        assertEquals(normal, r.mode)
        assertEquals("", r.error)
        assertEquals(PhoneModeManager.WARN_VOLUME, r.warning)
        assertEquals("", resolveOutcome(normal, ai, ApplyLog("id7", normal, true, ""), normal).warning)
    }

    @Test
    fun a_late_finish_replaces_the_timeout_with_how_the_run_ended() {
        // Its own log came in: that decides, warning included.
        val log = ApplyLog("id8", normal, true, "", warning = PhoneModeManager.WARN_VOLUME)
        val r = lateOutcome(normal, ai, log, normal)
        assertTrue(r.ok)
        assertEquals(PhoneModeManager.WARN_VOLUME, r.warning)
        // No log of its own: the mode file says whether the switch got there.
        assertTrue(lateOutcome(normal, ai, null, normal).ok)
        val failed = lateOutcome(normal, ai, null, ai)
        assertFalse(failed.ok)
        assertEquals(ai, failed.mode)
        assertEquals(PhoneModeManager.ERR_FAILED, failed.error)
    }

    @Test
    fun roles_are_taken_only_on_an_ai_phone_with_no_other_run_going() {
        assertTrue(decideTakeRoles(ai, running = false, switchingToAi = false))
        // The module says normal phone, or a run this app did not start is going.
        assertFalse(decideTakeRoles(normal, running = false, switchingToAi = false))
        assertFalse(decideTakeRoles(ai, running = true, switchingToAi = false))
        // This app's own switch to AI (its script takes the roles anyway).
        assertTrue(decideTakeRoles(normal, running = true, switchingToAi = true))
    }

    @Test
    fun the_call_screener_silences_only_an_ai_phone() {
        // As before when both agree, or when the module's report is not there.
        assertTrue(screeningSilences(ai, ai))
        assertTrue(screeningSilences(ai, null))
        assertFalse(screeningSilences(normal, normal))
        assertFalse(screeningSilences(normal, null))
        // A normal phone in the module rings even when the app's copy is old.
        assertFalse(screeningSilences(ai, normal))
        // The app's copy cannot be read: silence only what the module confirms is AI.
        assertTrue(screeningSilences(null, ai))
        assertFalse(screeningSilences(null, null))
        assertFalse(screeningSilences(null, normal))
    }

    @Test
    fun call_waiting_is_not_silenced() {
        // Another call is up: muting can mute the call the owner is talking on.
        assertFalse(screeningSilence(anotherCallUp = true))
        // A new ring with nobody on the phone is still silenced when the mode says so.
        assertTrue(screeningSilence(anotherCallUp = false))
    }

    @Test
    fun an_unfinished_log_without_an_error_is_a_failure() {
        val r = resolveOutcome(ai, normal, ApplyLog("id5", ai, false, ""), normal)
        assertFalse(r.ok)
        assertEquals(PhoneModeManager.ERR_FAILED, r.error)
    }

    @Test
    fun the_start_up_check_also_releases_a_waiting_do_not_disturb() {
        fun run(reported: Boolean, free: Boolean): List<String> {
            val did = mutableListOf<String>()
            startUpCheck(reported, { free }, { it() }, { did += "check" }, { did += "release" })
            return did
        }
        // After the check, so the release sees no switch running.
        assertEquals(listOf("check", "release"), run(reported = true, free = true))
        // Another switch holds the phone: the release waits for it on its own.
        assertEquals(listOf("release"), run(reported = true, free = false))
        // No word from the module: a switch could not be made.
        assertEquals(emptyList<String>(), run(reported = false, free = true))
    }

    @Test
    fun the_owners_ringer_record_ends_when_the_phone_stays_or_returns_normal() {
        assertTrue(ownerQuietOver(normal, runGoing = false))
        // A switch to the AI that failed, the phone still normal.
        val failed = resolveOutcome(ai, normal, ApplyLog("id6", ai, true, PhoneModeManager.ERR_DIALER), normal)
        assertTrue(ownerQuietOver(failed.mode, runGoing = false))
        // The script may still finish, or AI answering holds: kept.
        assertFalse(ownerQuietOver(normal, runGoing = true))
        assertFalse(ownerQuietOver(ai, runGoing = false))
    }
}
