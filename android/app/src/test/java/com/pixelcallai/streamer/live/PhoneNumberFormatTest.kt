// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneNumberFormatTest {
    @Test
    fun us_numbers_group_properly_both_10_digit_and_7_digit() {
        assertEquals("+1 202-555-0100", PhoneNumberFormat.format("+12025550100", region = "us"))
        assertEquals("+1 202-555-0100", PhoneNumberFormat.format("+1-202-555-0100", region = "us"))
        assertEquals("+1 415-555-0199", PhoneNumberFormat.format("+1 (415) 555-0199", region = null))
        // Regression: 7-digit US number must not turn into "+1 5550100".
        assertEquals("+1 555-0100", PhoneNumberFormat.format("+1-555-0100", region = "us"))
        assertEquals("+1 555-0100", PhoneNumberFormat.format("+15550100", region = "us"))
    }

    @Test
    fun taiwan_numbers_group_mobile_and_landline() {
        assertEquals("+886 912 345 678", PhoneNumberFormat.format("+886912345678", region = "tw"))
        assertEquals("+886 912 345 678", PhoneNumberFormat.format("+886-912-345-678", region = null))
        assertEquals("+886 2 2345 6789", PhoneNumberFormat.format("+886223456789", region = "tw"))
        assertEquals("+886 4 2345 6789", PhoneNumberFormat.format("+886423456789", region = "tw"))
    }

    @Test
    fun japan_numbers_group_mobile_and_landline() {
        assertEquals("+81 90-1234-5678", PhoneNumberFormat.format("+819012345678", region = "jp"))
        assertEquals("+81 80-1234-5678", PhoneNumberFormat.format("+81-80-1234-5678", region = null))
        assertEquals("+81 3-1234-5678", PhoneNumberFormat.format("+81312345678", region = "jp"))
    }

    @Test
    fun uk_numbers_group_mobile_and_london() {
        assertEquals("+44 7700 900123", PhoneNumberFormat.format("+447700900123", region = "gb"))
        assertEquals("+44 20 7946 0123", PhoneNumberFormat.format("+442079460123", region = null))
    }

    @Test
    fun local_numbers_without_country_code_format_by_region_or_prefix() {
        assertEquals("0912 345 678", PhoneNumberFormat.format("0912345678", region = "tw"))
        assertEquals("0912 345 678", PhoneNumberFormat.format("0912345678", region = null))
        assertEquals("02 2345 6789", PhoneNumberFormat.format("0223456789", region = "tw"))
        assertEquals("090-1234-5678", PhoneNumberFormat.format("09012345678", region = "jp"))
        assertEquals("090-1234-5678", PhoneNumberFormat.format("09012345678", region = null))
        assertEquals("03-1234-5678", PhoneNumberFormat.format("0312345678", region = "jp"))
        assertEquals("(202) 555-0100", PhoneNumberFormat.format("2025550100", region = "us"))
        assertEquals("555-0100", PhoneNumberFormat.format("5550100", region = "us"))
        assertEquals("555-0100", PhoneNumberFormat.format("5550100", region = null))
        assertEquals("07700 900123", PhoneNumberFormat.format("07700900123", region = "gb"))
        assertEquals("090-0000-0000", PhoneNumberFormat.format("090-0000-0000", region = null))
    }

    @Test
    fun system_formatter_is_used_when_well_grouped_and_rejected_when_ungrouped() {
        val seenIsos = mutableListOf<String>()
        // Accepts properly grouped Android PhoneNumberUtils output.
        val good = PhoneNumberFormat.format("+12025550100", region = null) { _, iso ->
            seenIsos += iso
            "+1 202-555-0100"
        }
        assertEquals("+1 202-555-0100", good)
        assertEquals(listOf("US"), seenIsos)

        // Rejects Android's ungrouped "+1 5550100" for 7-digit NANP numbers and groups cleanly.
        val fixed = PhoneNumberFormat.format("+1-555-0100", region = "us") { _, _ -> "+1 5550100" }
        assertEquals("+1 555-0100", fixed)

        // Derives calling-code ISO even when region is absent or mismatched.
        var passedIso = ""
        PhoneNumberFormat.format("+886912345678", region = "us") { _, iso ->
            passedIso = iso
            "+886 912 345 678"
        }
        assertEquals("TW", passedIso)
    }

    @Test
    fun other_countries_and_edge_cases_stay_safe() {
        assertEquals("+966 55 000 0000", PhoneNumberFormat.format("+966550000000", region = "sa"))
        assertEquals("+82 10-1234-5678", PhoneNumberFormat.format("+821012345678", region = "kr"))
        assertEquals("+852 9123 4567", PhoneNumberFormat.format("+852912345678".take(12), region = "hk"))
        assertEquals("", PhoneNumberFormat.format("   "))
        assertEquals("110", PhoneNumberFormat.format("110", region = "tw"))
        assertEquals("911", PhoneNumberFormat.format("911", region = "us"))
        assertEquals("*67", PhoneNumberFormat.format("*67", region = "us"))
        assertEquals("Bageo", PhoneNumberFormat.format("Bageo", region = "us"))
    }
}
