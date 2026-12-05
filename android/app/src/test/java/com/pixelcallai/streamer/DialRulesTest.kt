// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DialRulesTest {
    @Test
    fun place_call_refuses_emergency_short_and_mmi_codes() {
        for (n in listOf("110", "119", "112", "911", "999", "165", "1999", "+886110", "0800")) {
            assertEquals(n, DialRules.NOT_ALLOWED, DialRules.check(n, "tw"))
        }
        assertEquals(DialRules.BAD_NUMBER, DialRules.check("*21*0912345678#", "tw"))
        assertEquals(DialRules.BAD_NUMBER, DialRules.check("#31#", ""))
        assertEquals(DialRules.BAD_NUMBER, DialRules.check("09-1234-abcd", "tw"))
        assertEquals(DialRules.BAD_NUMBER, DialRules.check("", "tw"))
    }

    @Test
    fun place_call_refuses_premium_and_abroad_by_prefix() {
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("0204123456", "tw"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("+886 204 123 456", "us"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("+1 900 555 0100", "tw"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("19005550100", "us"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("+44 909 879 0000", ""))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("0990123456", "jp"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("002 1 555 0100", "tw"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("0019175550100", ""))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("011 44 20 7946 0000", "us"))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.check("010 1 555 0100", "jp"))
    }

    @Test
    fun place_call_allows_ordinary_and_toll_free_numbers() {
        assertNull(DialRules.check("0912345678", "tw"))
        assertNull(DialRules.check("0912-345-678", "tw"))
        assertNull(DialRules.check("０９１２３４５６７８", "tw"))
        assertNull(DialRules.check("+886 912 345 678", ""))
        assertNull(DialRules.check("0800 000 123", "tw"))
        assertNull(DialRules.check("+1 415 555 0100", "tw"))
        assertNull(DialRules.check("(415) 555-0100", "us"))
        assertNull(DialRules.check("+81 3 1234 5678", "jp"))
        assertNull(DialRules.check("+33 1 23 45 67 89", ""))
    }

    @Test
    fun unknown_calling_codes_are_refused() {
        for (n in listOf("+882 16 900 000 000", "+979 1234 5678", "+870 7712 34567", "+888 1234 5678", "+999 1234 5678")) {
            assertEquals(n, DialRules.NOT_ALLOWED, DialRules.check(n, "tw"))
            assertEquals(n, DialRules.NOT_ALLOWED, DialRules.checkDial(n, "tw", true))
        }
        // Codes of any country are known, not only the ten with premium-rate rules.
        assertNull(DialRules.check("+960 000 0000", "tw"))
        assertNull(DialRules.check("+66 81 234 5678", "th"))
        assertNull(DialRules.check("+971 50 123 4567", ""))
    }

    @Test
    fun a_call_goes_to_the_sims_country_unless_bageo_says_abroad() {
        assertNull(DialRules.checkDial("+886 912 345 678", "tw", false))
        assertNull(DialRules.checkDial("0912345678", "tw", false))
        assertNull(DialRules.checkDial("+1 416 555 0100", "ca", false))
        assertNull(DialRules.checkDial("(415) 555-0100", "us", false))
        assertNull(DialRules.checkDial("+7 912 345 6789", "ru", false))
        for ((n, sim) in listOf(
            "+960 000 0000" to "tw",
            "+967 1 234 567" to "tw",
            "+81 3 1234 5678" to "tw",
            "+886 912 345 678" to "jp",
            "+1 415 555 0100" to "",
        )) {
            assertEquals("$n on $sim", DialRules.NOT_ALLOWED, DialRules.checkDial(n, sim, false))
        }
        // Abroad, when Bageo says so: still never premium-rate or by prefix.
        assertNull(DialRules.checkDial("+81 3 1234 5678", "tw", true))
        assertNull(DialRules.checkDial("+1 415 555 0100", "", true))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.checkDial("+1 900 555 0100", "tw", true))
        assertEquals(DialRules.NOT_ALLOWED, DialRules.checkDial("002 1 555 0100", "tw", true))
        // Texts and the call to the owner keep going abroad.
        assertNull(DialRules.check("+1 415 555 0100", "tw"))
    }
}
