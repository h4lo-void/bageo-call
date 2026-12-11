// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.io.InputStream

/**
 * The body of a 206 answer (one part of a recording) as the web view takes it.
 *
 * The web view applies the page's `Range` itself to the stream it gets from
 * shouldInterceptRequest: it checks the range against [available] and skips the
 * range's first byte before reading. The agent has already cut the answer to that
 * part, so a plain stream gets skipped into a second time: the player is handed the
 * wrong bytes, or none, and stops. This stream starts with [skipFirst] bytes that
 * can be skipped but are never read, so the web view's skip ends on the body's
 * first byte. Reads only ever return the body.
 */
internal class RangeBodyStream(private val body: ByteArray, skipFirst: Long) : InputStream() {
    private var prefix = skipFirst.coerceAtLeast(0)
    private var at = 0

    /** 0 past 2 GiB: the web view reads this as an int, and checks no range when it is 0. */
    override fun available(): Int {
        val total = prefix + (body.size - at)
        return if (total > Int.MAX_VALUE) 0 else total.toInt()
    }

    override fun skip(n: Long): Long {
        if (n <= 0) return 0
        if (prefix > 0) {
            // The web view reads each skip's result as an int.
            val skipped = minOf(n, prefix, Int.MAX_VALUE.toLong())
            prefix -= skipped
            return skipped
        }
        val skipped = minOf(n, (body.size - at).toLong()).toInt()
        at += skipped
        return skipped.toLong()
    }

    override fun read(): Int = if (at < body.size) body[at++].toInt() and 0xFF else -1

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (len == 0) return 0
        if (at >= body.size) return -1
        val n = minOf(len, body.size - at)
        System.arraycopy(body, at, b, off, n)
        at += n
        return n
    }

    companion object {
        private val FIRST_BYTE_RANGE_RE = Regex("^\\s*bytes\\s*=\\s*(\\d+)\\s*-\\s*\\d*\\s*$", RegexOption.IGNORE_CASE)
        private val CONTENT_RANGE_START_RE = Regex("^\\s*bytes\\s+(\\d+)\\s*-\\s*\\d+\\s*/\\s*(?:\\d+|\\*)\\s*$", RegexOption.IGNORE_CASE)

        /**
         * How many bytes the web view will skip before an answer's body: the first byte
         * of the page's `Range` when the answer is exactly the part it starts at. Null
         * when it skips none, or the answer is not that part: no range, a range from
         * byte 0, a suffix range (`bytes=-n`, counted from [available]), several ranges
         * (the web view applies none), or any answer but 206.
         */
        fun skipBefore(range: String?, status: Int, contentRange: String?): Long? {
            if (status != 206 || range == null || contentRange == null) return null
            val start = FIRST_BYTE_RANGE_RE.find(range)?.groupValues?.get(1)?.toLongOrNull() ?: return null
            if (start <= 0) return null
            val given = CONTENT_RANGE_START_RE.find(contentRange)?.groupValues?.get(1)?.toLongOrNull() ?: return null
            return if (given == start) start else null
        }
    }
}
