// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrandTestEntryTest {
    @Test
    fun onlyAdbShellAndRootGetThrough() {
        assertTrue(ErrandTestEntry.callerAllowed(2000))
        assertTrue(ErrandTestEntry.callerAllowed(0))
        // Ordinary apps, the system, the phone process, another user's shell.
        for (uid in listOf(10123, 1000, 1001, 1002000, 99999, -1)) {
            assertFalse("$uid", ErrandTestEntry.callerAllowed(uid))
            assertEquals(
                """{"status":403,"body":{"ok":false,"code":"caller_not_allowed","error":"caller_not_allowed"}}""",
                ErrandTestEntry.refusal(uid, debuggingOn = true),
            )
        }
        assertNull(ErrandTestEntry.refusal(2000, debuggingOn = true))
        assertNull(ErrandTestEntry.refusal(0, debuggingOn = true))
    }

    @Test
    fun nothingGetsThroughWithDebuggingOff() {
        for (uid in listOf(2000, 0)) {
            assertEquals(
                """{"status":403,"body":{"ok":false,"code":"debugging_off","error":"debugging_off"}}""",
                ErrandTestEntry.refusal(uid, debuggingOn = false),
            )
        }
        // Another app is told it is not allowed, not that debugging is off.
        assertTrue(ErrandTestEntry.refusal(10123, debuggingOn = false)!!.contains("caller_not_allowed"))
    }
}
