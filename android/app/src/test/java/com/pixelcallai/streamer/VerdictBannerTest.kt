// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The live-call label: three tags, and scam shows again after a softer one was closed. */
class VerdictBannerTest {
    @Test
    fun three_labels_and_scam_wins() {
        assertEquals("stall_list", VerdictBanner.tagOf("sales", "stall_list", "contact_stall_list", false))
        assertEquals("sales", VerdictBanner.tagOf("sales", "review", "", false))
        assertEquals("scam", VerdictBanner.tagOf("scam", "review", "", false))
        assertEquals("scam", VerdictBanner.tagOf("scam", "stall_list", "contact_stall_list", false))
        assertEquals("", VerdictBanner.tagOf("sales", "stall_list", "contact_stall_list", true))
        assertEquals("", VerdictBanner.tagOf("other", "review", "", false))
    }

    @Test
    fun closing_a_softer_label_hides_it_until_scam() {
        assertTrue(VerdictBanner.showAfterDismiss(null, "sales"))
        assertFalse(VerdictBanner.showAfterDismiss("sales", "sales"))
        assertFalse(VerdictBanner.showAfterDismiss("stall_list", "stall_list"))
        assertTrue(VerdictBanner.showAfterDismiss("sales", "scam"))
        assertTrue(VerdictBanner.showAfterDismiss("stall_list", "scam"))
        assertFalse(VerdictBanner.showAfterDismiss("scam", "scam"))
        assertFalse(VerdictBanner.showAfterDismiss("sales", ""))
    }
}
