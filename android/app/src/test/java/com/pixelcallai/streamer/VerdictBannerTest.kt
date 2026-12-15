// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

    @Test
    fun the_call_screen_uses_the_same_label_and_hides_when_it_is_closed() {
        VerdictBanner.begin()
        // Ordinary call: the sentence stays, and it is not a banner tag.
        assertEquals("scenario", VerdictBanner.callScreen("rec-en", "scenario"))
        assertEquals("scenario", VerdictBanner.callScreen("rec-es", "scenario"))
        assertEquals("scenario", VerdictBanner.callScreen("rec-ja", "scenario"))
        assertEquals("scenario", VerdictBanner.callScreen("rec-ko", "scenario"))
        // A sales judgement with no banner yet does not keep the long headline.
        assertNull(VerdictBanner.callScreen("rec-en", "sales"))
        assertTrue(VerdictBanner.offer("rec-en", "sales", true, "rec-en"))
        assertEquals("sales", VerdictBanner.callScreen("rec-en", "sales"))
        VerdictBanner.dismiss("rec-en", "sales")
        assertNull(VerdictBanner.callScreen("rec-en", "sales"))
        // Scam shows once more, in every script the screens share one code for.
        assertTrue(VerdictBanner.offer("rec-en", "scam", true, "rec-en"))
        assertEquals("scam", VerdictBanner.callScreen("rec-en", "scam"))
        VerdictBanner.dismiss("rec-en", "scam")
        assertNull(VerdictBanner.callScreen("rec-en", "scam"))
        VerdictBanner.begin()
    }

    @Test
    fun a_label_shows_on_its_own_call_only() {
        VerdictBanner.begin()
        assertFalse(VerdictBanner.offer("rec-1", "scam", false, null))
        assertNull(VerdictBanner.visible("rec-1"))
        assertTrue(VerdictBanner.offer("rec-1", "scam", true, "rec-1"))
        assertEquals(VerdictBanner.Snap("rec-1", "scam"), VerdictBanner.visible("rec-1"))
        assertNull(VerdictBanner.visible("rec-2"))
        assertNull(VerdictBanner.visible(null))
        // A late label of the call before is dropped and does not replace this one.
        assertFalse(VerdictBanner.offer("rec-0", "sales", true, "rec-1"))
        assertEquals(VerdictBanner.Snap("rec-1", "scam"), VerdictBanner.visible("rec-1"))
        VerdictBanner.clear()
        assertNull(VerdictBanner.visible("rec-1"))
    }

    @Test
    fun a_new_call_starts_clear() {
        VerdictBanner.begin()
        assertTrue(VerdictBanner.offer("rec-1", "sales", true, "rec-1"))
        VerdictBanner.dismiss("rec-1", "sales")
        assertNull(VerdictBanner.visible("rec-1"))
        // The call ended without the usual clean-up; the next one starts.
        VerdictBanner.begin()
        assertNull(VerdictBanner.visible("rec-1"))
        // Its record id is not known yet: kept, but shown only once it is that call.
        assertTrue(VerdictBanner.offer("rec-2", "sales", true, null))
        assertNull(VerdictBanner.visible("rec-1"))
        assertEquals(VerdictBanner.Snap("rec-2", "sales"), VerdictBanner.visible("rec-2"))
    }
}
