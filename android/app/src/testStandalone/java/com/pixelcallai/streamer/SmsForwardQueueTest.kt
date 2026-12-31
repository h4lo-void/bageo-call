// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SmsForwardQueueTest {
    private fun item(id: String, queued: Long = 1_000L) =
        SmsForwardQueue.Item(id, "+10000000000", "text", queued, 1, queued)

    @Test
    fun longTextIsOneMessageInOrder() {
        val (from, text) = SmsForwardQueue.merge(listOf("+10000000000" to "one\n", "+10000000000" to "two \uD83D\uDE00"))
        assertEquals("+10000000000", from)
        assertEquals("one\ntwo \uD83D\uDE00", text)
    }

    @Test
    fun theSameTextBeforeAndAfterTheUnlockHasOneId() {
        fun id(vararg parts: ByteArray) = SmsCapture.queueId(SmsCapture.pduKey(arrayOf(*parts)))
        val held = id(byteArrayOf(1, 2), byteArrayOf(3))
        assertEquals(held, id(byteArrayOf(1, 2), byteArrayOf(3)))
        assertNotEquals(held, id(byteArrayOf(1), byteArrayOf(2, 3)))
    }

    @Test
    fun sameTextIsQueuedOnce() {
        val once = SmsForwardQueue.add(emptyList(), item("a"), 1_000L).items
        val twice = SmsForwardQueue.add(once, item("a"), 1_000L)
        assertEquals(1, twice.items.size)
        assertEquals(0, twice.dropped)
        assertTrue(SmsForwardQueue.remove(twice.items, "a").isEmpty())
    }

    @Test
    fun oldestGoOverTheLimit() {
        val full = (0 until SmsForwardQueue.MAX_ITEMS).map { item("$it") }
        val added = SmsForwardQueue.add(full, item("new"), 1_000L)
        assertEquals(SmsForwardQueue.MAX_ITEMS, added.items.size)
        assertEquals(1, added.dropped)
        assertEquals("1", added.items.first().id)
        assertEquals("new", added.items.last().id)
    }

    @Test
    fun expiredTextsGo() {
        val now = 1_000L + SmsForwardQueue.MAX_AGE_MS
        val added = SmsForwardQueue.add(listOf(item("old")), item("new", now), now)
        assertEquals(listOf("new"), added.items.map { it.id })
        assertEquals(1, added.dropped)
    }

    @Test
    fun offUnlessTheSettingsSayOn() {
        assertFalse(SmsForwardQueue.enabledIn(null))
        assertFalse(SmsForwardQueue.enabledIn("{}"))
        assertFalse(SmsForwardQueue.enabledIn("{\"sms_receive\": true, \"sms_forward\": false}"))
        assertFalse(SmsForwardQueue.enabledIn("{\"knowledge_notes\": \"\\\"sms_forward\\\": true\"}"))
        assertTrue(SmsForwardQueue.enabledIn("{\n  \"sms_forward\": true\n}"))
    }
}
