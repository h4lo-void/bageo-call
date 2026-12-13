// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SmsTextLimitTest {
    @Test
    fun send_counts_letters_not_code_points() {
        val units = listOf(
            "e\u0301",
            "\uD83C\uDDF9\uD83C\uDDFC",
            "\u0E17\u0E35\u0E48",
            "\u0915\u093F",
            "\u0645\u064E",
            "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67",
            "字",
            "Я",
        )
        for (unit in units) {
            val at = unit.repeat(500)
            assertFalse(unit, smsTextOverLimit(at, 500))
        }
        assertFalse(smsTextOverLimit("\uD83C\uDDF9\uD83C\uDDFC".repeat(500), 500))
        assertTrue(smsTextOverLimit("a".repeat(8001), 500))
        assertFalse(smsTextOverLimit("a".repeat(8000), 500))
        assertFalse(smsTextOverLimit("字".repeat(500), 500))
        assertFalse(smsTextOverLimit("", 500))
    }
}
