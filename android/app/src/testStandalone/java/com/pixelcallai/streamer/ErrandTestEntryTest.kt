// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrandTestEntryTest {
    private val notAllowed = """{"status":403,"body":{"ok":false,"code":"caller_not_allowed","error":"caller_not_allowed"}}"""

    @Test
    fun onlyRootGetsThrough() {
        assertTrue(ErrandTestEntry.callerAllowed(0))
        assertNull(ErrandTestEntry.refusal(0, debuggingOn = true))
        // Ordinary apps, the system, the phone process, another user's shell.
        for (uid in listOf(10123, 1000, 1001, 1002000, 99999, -1)) {
            assertFalse("$uid", ErrandTestEntry.callerAllowed(uid))
            assertEquals(notAllowed, ErrandTestEntry.refusal(uid, debuggingOn = true))
        }
    }

    @Test
    fun adbShellIsRefused() {
        // uid 2000: adb's shell, and any app that runs as it (Shizuku, a paired wireless adb).
        assertFalse(ErrandTestEntry.callerAllowed(2000))
        assertEquals(notAllowed, ErrandTestEntry.refusal(2000, debuggingOn = true))
        assertEquals(notAllowed, ErrandTestEntry.refusal(2000, debuggingOn = false))
    }

    @Test
    fun nothingGetsThroughWithDebuggingOff() {
        assertEquals(
            """{"status":403,"body":{"ok":false,"code":"debugging_off","error":"debugging_off"}}""",
            ErrandTestEntry.refusal(0, debuggingOn = false),
        )
        // Another app is told it is not allowed, not that debugging is off.
        assertTrue(ErrandTestEntry.refusal(10123, debuggingOn = false)!!.contains("caller_not_allowed"))
    }

    @Test
    fun withTheAgentStoppedOnlyEnableStartsIt() {
        assertNull(ErrandTestEntry.whileStopped("enable"))
        for (action in listOf("status", "disable")) {
            assertEquals(
                """{"status":200,"body":{"ok":true,"on":false,"left_s":0}}""",
                ErrandTestEntry.whileStopped(action),
            )
        }
        for (action in listOf("create", "list", "live", "say", "cancel", "settings", "")) {
            assertEquals(
                """{"status":403,"body":{"ok":false,"code":"test_entry_off","error":"test_entry_off"}}""",
                ErrandTestEntry.whileStopped(action),
            )
        }
    }

    @Test
    fun onlyTheAgentsNotReadyAnswerIsWaitedOn() {
        // As the agent writes it (keys sorted), and as the app writes it.
        assertTrue(ErrandTestEntry.notReady("""{"body":{"code":"agent_not_ready","error":"agent_not_ready","ok":false},"status":503}"""))
        assertTrue(ErrandTestEntry.notReady(ErrandTestEntry.answer(503, "agent_not_ready")))
        assertFalse(ErrandTestEntry.notReady(ErrandTestEntry.answer(403, "test_entry_off")))
        assertFalse(ErrandTestEntry.notReady("""{"body":{"code":"internal_error","ok":false},"status":503}"""))
        // A task that only mentions it is not a not-ready answer.
        assertFalse(ErrandTestEntry.notReady("""{"body":{"errand":{"task":"\"status\":503 \"code\":\"agent_not_ready\""},"ok":true},"status":200}"""))
    }
}
