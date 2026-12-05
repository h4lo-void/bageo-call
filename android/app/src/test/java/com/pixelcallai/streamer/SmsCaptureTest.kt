// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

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
    private val part1 = byteArrayOf(0x07, 0x91.toByte(), 0x11, 0x22)
    private val part2 = byteArrayOf(0x44, 0x0b, 0x7f, 0x00)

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
