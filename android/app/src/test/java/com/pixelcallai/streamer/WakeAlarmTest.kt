// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.os.FileObserver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

class WakeAlarmTest {
    private val now = 1_800_000_000_000L
    private val min = 60 * 1000L

    /** Bageo's write: a side file, moved into [WakeAlarm.WAKE_FILE]'s place (the events it gives). */
    private fun write(dir: File, atMs: Long?, events: WakeAlarm.WakeFileEvents) {
        val tmp = File(dir, ".${WakeAlarm.WAKE_FILE}.tmp")
        tmp.writeText("{\"at_ms\":${atMs ?: "null"}}")
        events.onEvent(FileObserver.CLOSE_WRITE, tmp.name)
        Files.move(tmp.toPath(), File(dir, WakeAlarm.WAKE_FILE).toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
        events.onEvent(FileObserver.MOVED_TO, WakeAlarm.WAKE_FILE)
    }

    @Test
    fun the_file_is_read_as_bageo_writes_it() {
        assertEquals(1_796_977_800_000L, WakeAlarm.parseWakeAt("{\"at_ms\":1796977800000}"))
        assertEquals(1_796_977_800_000L, WakeAlarm.parseWakeAt("{ \"at_ms\" : 1796977800000 }"))
        assertNull(WakeAlarm.parseWakeAt("{\"at_ms\":null}"))
        assertNull(WakeAlarm.parseWakeAt("{\"at_ms\":0}"))
        assertNull(WakeAlarm.parseWakeAt("{\"at_ms\":-5}"))
        assertNull(WakeAlarm.parseWakeAt(""))
        assertNull(WakeAlarm.parseWakeAt("{\"at_ms\":17969778"))
    }

    /**
     * The alarm is set for a later time (or the next check); Bageo then writes a sooner one
     * and the app is closed before that alarm goes off: the write set the alarm again at once
     * (one alarm, like Android's for the same PendingIntent), at the sooner time.
     */
    @Test
    fun a_sooner_time_written_sets_the_alarm_again_before_the_app_is_closed() {
        val dir = Files.createTempDirectory("bageo-wake").toFile()
        try {
            var alarm: Long? = null
            var armed = 0
            val arm = {
                armed++
                val text = File(dir, WakeAlarm.WAKE_FILE).takeIf { it.isFile }?.readText()
                alarm = WakeAlarm.nextAlarmAt(now, text, exact = true)
            }
            val events = WakeAlarm.WakeFileEvents(arm)
            // The service starts: nothing due yet, the next check.
            arm()
            assertEquals(now + WakeAlarm.CHECK_EVERY_MS, alarm)
            // An errand two hours ahead.
            write(dir, now + 120 * min, events)
            assertEquals(2, armed)
            assertEquals(now + WakeAlarm.CHECK_EVERY_MS, alarm)
            // A call-back due in ten minutes, before that alarm would go off.
            write(dir, now + 10 * min, events)
            assertEquals(3, armed)
            assertEquals(now + 10 * min - WakeAlarm.LEAD_MS, alarm)
            // The app is closed here: the alarm left set is the sooner one.
            // Nothing due any more: back to the next check.
            write(dir, null, events)
            assertEquals(now + WakeAlarm.CHECK_EVERY_MS, alarm)
            // Other files and other events do not set it again.
            events.onEvent(FileObserver.CLOSE_WRITE, "contacts.json")
            events.onEvent(FileObserver.MODIFY, WakeAlarm.WAKE_FILE)
            events.onEvent(FileObserver.MOVED_TO, null)
            assertEquals(4, armed)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun without_exact_alarms_it_goes_off_early_enough() {
        val text = "{\"at_ms\":${now + 10 * min}}"
        val at = WakeAlarm.nextAlarmAt(now, text, exact = false)
        val target = now + 10 * min - WakeAlarm.LEAD_MS
        // Even with the most Android may add, it goes off before the time.
        assertTrue("at=$at target=$target", at + ((at - now) * 0.75).toLong() <= target)
        assertEquals(now + WakeAlarm.MIN_STEP_MS, WakeAlarm.nextAlarmAt(now, "{\"at_ms\":${now + 2 * min}}", exact = true))
    }

    @Test
    fun aReminderTimeIsReadAndIsDueOnlyNearIt() {
        val now = 1_796_977_800_000L
        val min = 60_000L
        val text = "{\"at_ms\":${now + 2 * min},\"remind_ms\":${now + 2 * min}}"
        assertEquals(now + 2 * min, WakeAlarm.parseWakeAt(text))
        assertEquals(now + 2 * min, WakeAlarm.reminderDue(now, text))
        assertEquals(now - 60 * min, WakeAlarm.reminderDue(now, "{\"remind_ms\":${now - 60 * min},\"at_ms\":1}"))
        assertNull(WakeAlarm.reminderDue(now, "{\"at_ms\":${now},\"remind_ms\":${now + 30 * min}}"))
        assertNull(WakeAlarm.reminderDue(now, "{\"at_ms\":$now}"))
        assertNull(WakeAlarm.reminderDue(now, null))
    }
}
