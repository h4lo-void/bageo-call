// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Share and text-file codes for the question book. The page supplies the words. */
class FaqBridgeTest {
    @Test
    fun shareNeedsAnApp() {
        assertEquals("no_app", FaqBridge.shareCode(0))
        assertEquals("ok", FaqBridge.shareCode(1))
        assertEquals("ok", FaqBridge.shareCode(4))
    }

    @Test
    fun pickCancelIsItsOwnCode() {
        assertEquals("cancelled", FaqBridge.pickCode(true, 12, FaqBridge.MAX_BYTES, "text/plain", "notes.txt", false))
    }

    @Test
    fun pickTooLargeDoesNotReadAsText() {
        assertEquals("too_large", FaqBridge.pickCode(false, FaqBridge.MAX_BYTES + 1L, FaqBridge.MAX_BYTES, "text/plain", "notes.txt", false))
        assertNull(FaqBridge.pickCode(false, FaqBridge.MAX_BYTES.toLong(), FaqBridge.MAX_BYTES, "text/plain", "notes.txt", false))
        assertNull(FaqBridge.pickCode(false, -1, FaqBridge.MAX_BYTES, "text/plain", "a.md", false))
    }

    @Test
    fun pickRejectsBinaryAndKeepsPlainText() {
        assertEquals("not_text", FaqBridge.pickCode(false, 20, FaqBridge.MAX_BYTES, "application/pdf", "menu.pdf", false))
        assertEquals("not_text", FaqBridge.pickCode(false, 20, FaqBridge.MAX_BYTES, "image/png", "photo.png", false))
        assertEquals("not_text", FaqBridge.pickCode(false, 4, FaqBridge.MAX_BYTES, "text/plain", "notes.txt", true))
        assertNull(FaqBridge.pickCode(false, 4, FaqBridge.MAX_BYTES, "application/octet-stream", "notes.txt", false))
        assertNull(FaqBridge.pickCode(false, 4, FaqBridge.MAX_BYTES, null, "notes.md", false))
        assertTrue(FaqBridge.allowsText("text/markdown; charset=utf-8", "x.bin"))
        assertFalse(FaqBridge.allowsText("application/zip", "pack.zip"))
        assertTrue(FaqBridge.hasNul(byteArrayOf(65, 0, 66)))
        assertFalse(FaqBridge.hasNul("紅茶".toByteArray(Charsets.UTF_8)))
    }
}
