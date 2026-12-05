// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume
import org.junit.Test
import java.io.File
import java.nio.file.Files

class SmsCaptureTest {
    private class InboundSmsTracker
    private class SmsBroadcastReceiver

    private val part1 = byteArrayOf(0x07, 0x91.toByte(), 0x11, 0x22)
    private val part2 = byteArrayOf(0x44, 0x0b, 0x7f, 0x00)

    /** filterSms(pdus, destPort, tracker, receiver, userUnlocked, block, filters) */
    private fun args(
        pdus: Array<ByteArray>,
        port: Int = SmsCapture.NO_PORT,
        unlocked: Boolean = false,
        block: Boolean = false,
    ): Array<Any?> = arrayOf(pdus, port, InboundSmsTracker(), SmsBroadcastReceiver(), unlocked, block, emptyList<Any>())

    @Test
    fun a_text_kept_before_the_unlock_is_taken_whole() {
        val got = SmsCapture.keptWhileLocked(args(arrayOf(part1, part2)), false)
        assertEquals(2, got!!.size)
        assertArrayEquals(part1, got[0])
        assertArrayEquals(part2, got[1])
    }

    @Test
    fun after_the_unlock_the_dispatch_takes_it_instead() {
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1), unlocked = true), false))
    }

    @Test
    fun a_text_a_filter_took_is_not_taken() {
        // A carrier app still deciding, a visual voicemail or a missed-call notice.
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1)), true))
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1)), null))
    }

    @Test
    fun a_blocked_sender_is_not_taken() {
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1), block = true), false))
    }

    @Test
    fun data_texts_and_wap_push_are_not_taken() {
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1), port = 2948), false))
        assertNull(SmsCapture.keptWhileLocked(args(arrayOf(part1), port = 16999), false))
    }

    @Test
    fun the_older_call_without_block_still_counts() {
        val old = arrayOf<Any?>(arrayOf(part1), SmsCapture.NO_PORT, InboundSmsTracker(), SmsBroadcastReceiver(), false)
        assertEquals(1, SmsCapture.keptWhileLocked(old, false)!!.size)
    }

    @Test
    fun calls_that_do_not_look_like_filterSms_are_ignored() {
        assertNull(SmsCapture.keptWhileLocked(null, false))
        assertNull(SmsCapture.keptWhileLocked(arrayOf(), false))
        assertNull(SmsCapture.keptWhileLocked(arrayOf(emptyArray<ByteArray>(), -1, false, false), false))
        assertNull(SmsCapture.keptWhileLocked(arrayOf(arrayOf("x"), -1, false, false), false))
        assertNull(SmsCapture.keptWhileLocked(arrayOf(arrayOf(part1), -1), false))
    }

    @Test
    fun the_same_parts_give_the_same_queue_file() {
        val before = SmsCapture.queueId(SmsCapture.pduKey(arrayOf(part1, part2)))
        val after = SmsCapture.queueId(SmsCapture.pduKey(arrayOf(part1.copyOf(), part2.copyOf())))
        assertEquals(before, after)
        assertEquals(32, before.length)
        assertTrue(before.matches(Regex("[0-9a-f]{32}")))
        assertNotEquals(before, SmsCapture.queueId(SmsCapture.pduKey(arrayOf(part1))))
        assertNotEquals(before, SmsCapture.queueId(SmsCapture.pduKey(arrayOf(part2, part1))))
        assertEquals("4:7,145,17,34,", SmsCapture.pduKey(arrayOf(part1, "not a part")))
    }

    @Test
    fun a_text_queued_once_is_not_queued_again() {
        val dir = Files.createTempDirectory("sms-seen").toFile()
        try {
            val seen = SmsCapture.Seen(File(dir, "pixel-sms-seen"))
            val id = SmsCapture.queueId(SmsCapture.pduKey(arrayOf(part1)))
            assertFalse(seen.has(id))
            seen.mark(id, System.currentTimeMillis())
            assertTrue(seen.has(id))
            // A second hook object (the phone process restarted) still knows it.
            assertTrue(SmsCapture.Seen(File(dir, "pixel-sms-seen")).has(id))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun a_queue_folder_the_hook_cannot_write_is_named_without_the_text() {
        val dir = Files.createTempDirectory("sms-queue").toFile()
        try {
            val queue = File(dir, "pixel-sms-push")
            assertNull("missing: the hook makes it", SmsCapture.queueProblem(queue))
            assertTrue(queue.mkdir())
            assertNull(SmsCapture.queueProblem(queue))
            assertTrue(queue.setWritable(false, false))
            // Running as root ignores the mode: nothing to check then.
            Assume.assumeFalse(queue.canWrite())
            assertEquals(SmsCapture.QUEUE_NOT_WRITABLE, SmsCapture.queueProblem(queue))
            queue.setWritable(true, true)
            val file = File(dir, "pixel-sms-seen")
            file.writeText("")
            assertEquals("the queue path is not a folder", SmsCapture.queueProblem(file))
        } finally {
            File(dir, "pixel-sms-push").setWritable(true, true)
            dir.deleteRecursively()
        }
    }

    @Test
    fun old_and_extra_marks_are_cleared() {
        val dir = Files.createTempDirectory("sms-seen").toFile()
        try {
            val now = System.currentTimeMillis()
            val day = 24L * 3600 * 1000
            val seen = SmsCapture.Seen(dir, keepMs = 10 * day, max = 3)
            seen.mark("a".repeat(32), now - 20 * day)
            seen.mark("b".repeat(32), now - 2 * day)
            assertFalse("older than keepMs", seen.has("a".repeat(32)))
            assertTrue(seen.has("b".repeat(32)))
            seen.mark("c".repeat(32), now - day)
            seen.mark("d".repeat(32), now - 1000)
            seen.mark("e".repeat(32), now)
            assertFalse("the oldest goes past max", seen.has("b".repeat(32)))
            for (c in "cde") assertTrue(seen.has(c.toString().repeat(32)))
        } finally {
            dir.deleteRecursively()
        }
    }
}
