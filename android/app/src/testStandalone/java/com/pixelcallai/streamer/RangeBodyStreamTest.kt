// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RangeBodyStreamTest {
    private val file = ByteArray(1000) { (it % 251).toByte() }

    /** The agent's answer to a single range: 206, its Content-Range and the part (at most [cap] bytes). */
    private class Part(val status: Int, val contentRange: String, val body: ByteArray)

    private fun agent(first: Int, last: Int = file.size - 1, cap: Int = Int.MAX_VALUE): Part {
        val end = minOf(last.toLong(), file.size - 1L, first.toLong() + cap - 1).toInt()
        return Part(206, "bytes $first-$end/${file.size}", file.copyOfRange(first, end + 1))
    }

    /**
     * What the web view hands the page for an intercepted answer, the way Chromium's
     * AndroidStreamReaderURLLoader and InputStreamReader do it: one range from the
     * `Range` header (none for several), checked against available() as
     * HttpByteRange::ComputeBounds does, its first byte skipped, then read to the end.
     * Null where the web view fails the request.
     */
    private fun webView(stream: InputStream, range: String?): ByteArray? {
        var first = -1L
        var last = -1L
        var suffix = -1L
        val spec = range?.trim()?.removePrefix("bytes=")
        if (spec != null && !spec.contains(',')) {
            val (a, b) = spec.split('-', limit = 2).map { it.trim() }
            if (a.isEmpty()) suffix = b.toLong() else first = a.toLong()
            if (a.isNotEmpty() && b.isNotEmpty()) last = b.toLong()
        }
        val size = stream.available().toLong()
        val ranged = first >= 0 || suffix >= 0
        var expected = -1L
        if (ranged && size > 0) {
            if (suffix >= 0) {
                first = maxOf(0, size - suffix)
                last = size - 1
            } else {
                if (first >= size) return null
                if (last < 0 || last >= size) last = size - 1
            }
            expected = last - first + 1
        }
        if (ranged && first > 0) {
            var left = first
            while (left > 0) {
                val skipped = stream.skip(left)
                if (skipped <= 0) return null
                left -= skipped
            }
        }
        val out = ByteArrayOutputStream()
        val buf = ByteArray(64)
        while (true) {
            val n = stream.read(buf, 0, buf.size)
            if (n < 0) break
            out.write(buf, 0, n)
        }
        val got = out.toByteArray()
        if (expected >= 0) assertEquals("Content-Length the web view sends", expected, got.size.toLong())
        return got
    }

    /** The stream the app hands the web view for this answer. */
    private fun answer(range: String?, part: Part): InputStream {
        val skip = RangeBodyStream.skipBefore(range, part.status, part.contentRange)
        return if (skip != null) RangeBodyStream(part.body, skip) else ByteArrayInputStream(part.body)
    }

    @Test
    fun aPlainStreamIsSkippedIntoTwice() {
        // The fault this stream fixes: the part read again from its own byte 300, or refused.
        assertArrayEquals(file.copyOfRange(600, 1000), webView(ByteArrayInputStream(agent(300).body), "bytes=300-"))
        assertNull(webView(ByteArrayInputStream(agent(700).body), "bytes=700-"))
    }

    @Test
    fun theRestFromAByteIsThatPart() {
        for (first in listOf(1, 300, 499, 500, 700, 999)) {
            val range = "bytes=$first-"
            assertArrayEquals("from $first", file.copyOfRange(first, 1000), webView(answer(range, agent(first)), range))
        }
    }

    @Test
    fun aRangeWithAnEndIsThatPart() {
        assertArrayEquals(file.copyOfRange(300, 500), webView(answer("bytes=300-499", agent(300, 499)), "bytes=300-499"))
        assertArrayEquals(file.copyOfRange(700, 1000), webView(answer("bytes=700-5000", agent(700, 5000)), "bytes=700-5000"))
        assertArrayEquals(file.copyOfRange(10, 11), webView(answer("bytes=10-10", agent(10, 10)), "bytes=10-10"))
        assertEquals(10L, RangeBodyStream.skipBefore(" Bytes = 10 - 10 ", 206, "bytes 10-10/1000"))
    }

    @Test
    fun aPartCutShorterByTheAppIsThatPiece() {
        // embedded.rs cuts a recording to LOCAL_AUDIO_SLICE: the player asks again for the rest.
        val part = agent(300, cap = 256)
        assertArrayEquals(file.copyOfRange(300, 556), webView(answer("bytes=300-", part), "bytes=300-"))
        val next = agent(556, cap = 256)
        assertArrayEquals(file.copyOfRange(556, 812), webView(answer("bytes=556-", next), "bytes=556-"))
    }

    @Test
    fun fromTheStartOrTheEndStaysPlain() {
        assertNull(RangeBodyStream.skipBefore("bytes=0-", 206, "bytes 0-999/1000"))
        assertArrayEquals(file, webView(answer("bytes=0-", agent(0)), "bytes=0-"))
        // A suffix range: the web view counts its start from available(), right for the part as it is.
        val tail = Part(206, "bytes 900-999/1000", file.copyOfRange(900, 1000))
        assertNull(RangeBodyStream.skipBefore("bytes=-100", tail.status, tail.contentRange))
        assertArrayEquals(file.copyOfRange(900, 1000), webView(answer("bytes=-100", tail), "bytes=-100"))
        // No range: the whole answer (or the app's first piece), nothing skipped.
        assertNull(RangeBodyStream.skipBefore(null, 206, "bytes 0-255/1000"))
        assertArrayEquals(file.copyOfRange(0, 256), webView(answer(null, agent(0, cap = 256)), null))
    }

    @Test
    fun otherAnswersStayPlain() {
        assertNull(RangeBodyStream.skipBefore("bytes=0-1,5-6", 206, "bytes 0-1/1000"))
        assertNull(RangeBodyStream.skipBefore("bytes=300-", 200, null))
        assertNull(RangeBodyStream.skipBefore("bytes=300-", 200, "bytes 300-999/1000"))
        assertNull(RangeBodyStream.skipBefore("bytes=300-", 416, "bytes */1000"))
        assertNull(RangeBodyStream.skipBefore("bytes=300-", 206, null))
        assertNull(RangeBodyStream.skipBefore("bytes=300-", 206, "bytes 200-999/1000"))
        assertNull(RangeBodyStream.skipBefore("items=300-", 206, "bytes 300-999/1000"))
        assertNull(RangeBodyStream.skipBefore("bytes=abc-", 206, "bytes 300-999/1000"))
        assertEquals(300L, RangeBodyStream.skipBefore("bytes=300-", 206, "bytes 300-999/*"))
    }

    @Test
    fun readsNeverReturnTheSkippedBytes() {
        val body = byteArrayOf(1, 2, 3)
        val s = RangeBodyStream(body, 5)
        assertEquals(8, s.available())
        assertEquals(1, s.read())
        val rest = ByteArray(8)
        assertEquals(2, s.read(rest, 0, rest.size))
        assertArrayEquals(byteArrayOf(2, 3), rest.copyOf(2))
        assertEquals(-1, s.read())
        assertEquals(-1, s.read(rest, 0, rest.size))
        assertEquals(0, s.read(rest, 0, 0))
    }

    @Test
    fun pastTwoGibibytesTheRangeIsNotChecked() {
        val body = byteArrayOf(7, 8, 9)
        val first = 3L * 1024 * 1024 * 1024
        val s = RangeBodyStream(body, first)
        assertEquals(0, s.available())
        var left = first
        while (left > 0) {
            val skipped = s.skip(left)
            assertTrue(skipped in 1..Int.MAX_VALUE.toLong())
            left -= skipped
        }
        assertEquals(3, s.available())
        assertArrayEquals(body, s.readBytes())
        assertEquals(0L, s.skip(0))
    }
}
