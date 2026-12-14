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

    @Test
    fun a_text_held_until_the_unlock_stays_known_past_the_usual_time() {
        // A phone restarted and left locked: the hook queues the text at once, Android keeps it
        // until the unlock and dispatches it then, weeks later. It must not be queued again.
        val dir = Files.createTempDirectory("sms-seen").toFile()
        try {
            val now = System.currentTimeMillis()
            val day = 24L * 3600 * 1000
            val seen = SmsCapture.Seen(dir, keepMs = 10 * day, max = 3, heldKeepMs = 100 * day)
            val held = "h".repeat(32)
            seen.mark(held, now - 50 * day, held = true)
            seen.mark("p".repeat(32), now - 50 * day)
            seen.mark("q".repeat(32), now - 3000)
            assertTrue("held: kept past keepMs", seen.has(held))
            assertTrue(seen.isHeld(held))
            assertFalse("a plain mark is not", seen.has("p".repeat(32)))
            // Plain marks go first when there are too many, even newer ones.
            seen.mark("r".repeat(32), now - 2000)
            seen.mark("s".repeat(32), now - 1000)
            seen.mark("t".repeat(32), now)
            assertTrue(seen.has(held))
            assertFalse(seen.has("q".repeat(32)))
            assertFalse(seen.has("r".repeat(32)))
            assertTrue(seen.has("s".repeat(32)) && seen.has("t".repeat(32)))
            // The dispatch after the unlock settles it: then it ages like any other.
            seen.settle(held, now)
            assertFalse(seen.isHeld(held))
            assertTrue(seen.has(held))
            seen.settle("x".repeat(32), now)
            assertFalse("settling an unknown text makes no mark", seen.has("x".repeat(32)))
            seen.mark("u".repeat(32), now + 11 * day)
            assertFalse(seen.has(held))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun a_mark_past_its_time_is_none_even_with_no_new_mark_since() {
        // 400 days after a held mark, with no other text in between (nothing cleared the
        // folder), the first question about that text must find no mark.
        val dir = Files.createTempDirectory("sms-seen").toFile()
        try {
            val now = System.currentTimeMillis()
            val day = 24L * 3600 * 1000
            val seen = SmsCapture.Seen(dir)
            val held = "h".repeat(32)
            val plain = "p".repeat(32)
            seen.mark(held, now, held = true)
            seen.mark(plain, now)
            assertTrue(seen.has(plain, now + 29 * day))
            assertFalse("a plain mark lasts 30 days", seen.has(plain, now + 31 * day))
            assertFalse("and is cleared", File(dir, plain).exists())
            assertTrue("a held mark lasts longer", seen.has(held, now + 399 * day))
            assertFalse("but not past 400 days", seen.has(held, now + 401 * day))
            assertFalse(File(dir, held).exists())
            // Taken again later it is a new, plain mark, not the old held one.
            seen.mark(held, now + 401 * day)
            assertTrue(seen.has(held, now + 401 * day))
            assertFalse(seen.isHeld(held))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun the_text_reads_as_the_messages_app_writes_it() {
        assertEquals("line 1\nline 2", SmsCapture.messageText("line 1\u000cline 2"))
        // Nothing else changes: case, spaces and any script stay as they are.
        for (text in listOf("Code  ABC abc ", "您好，包裹明天送到。", "مرحبا، هذه رسالة", "e\u0301 é", "テスト\r\n")) {
            assertEquals(text, SmsCapture.messageText(text))
        }
    }
}
