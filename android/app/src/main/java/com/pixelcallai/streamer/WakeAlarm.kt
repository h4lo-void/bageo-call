// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.FileObserver
import android.util.Log
import java.io.File

/**
 * Standalone: Android may close the app, and with it the Bageo inside it, so a scheduled
 * AI errand or a call-back would not go out on time. Bageo writes the next moment it must
 * be running to `wake_at.json` in its data folder; this alarm starts the app again before
 * that moment ([BootReceiver] handles [ACTION_WAKE]), and every [CHECK_EVERY_MS] anyway,
 * to see a time added since. While the app runs, each new time sets the alarm again at
 * once ([watch]).
 *
 * In normal phone mode the alarm starts the service only for a reminder text to a caller
 * (`remind_ms` in the same file), and it stops again once that has gone.
 *
 * Exact alarms are used when Android allows them; otherwise an inexact alarm, set early
 * enough that Android's allowed delay still lands it before the time ([triggerAt]).
 */
object WakeAlarm {
    private const val TAG = "WakeAlarm"
    const val ACTION_WAKE = "com.pixelcallai.streamer.WAKE_FOR_SCHEDULE"
    const val WAKE_FILE = "wake_at.json"

    /** Looked at again this often even with nothing due (a time may have been added). */
    const val CHECK_EVERY_MS = 15 * 60 * 1000L

    /** The app is up this long before the time. */
    const val LEAD_MS = 3 * 60 * 1000L

    /** The soonest the next alarm goes off. */
    const val MIN_STEP_MS = 60 * 1000L

    /** An inexact alarm may come up to this share of its delay late. */
    private const val INEXACT_LATE_SHARE = 0.75

    private val AT_MS = Regex("\"at_ms\"\\s*:\\s*(\\d{1,18})\\s*[,}]")

    /**
     * The time in [WAKE_FILE] (ms since 1970), or null when nothing is due or it cannot be read.
     * The file is Bageo's own one-field JSON (`{"at_ms": <ms> | null}`).
     */
    internal fun parseWakeAt(text: String): Long? =
        AT_MS.find(text)?.groupValues?.get(1)?.toLongOrNull()?.takeIf { it > 0L }

    private val REMIND_MS = Regex("\"remind_ms\"\\s*:\\s*(\\d{1,18})\\s*[,}]")

    /** The time of the next reminder text in [WAKE_FILE], or null when there is none. */
    internal fun parseRemindAt(text: String): Long? =
        REMIND_MS.find(text)?.groupValues?.get(1)?.toLongOrNull()?.takeIf { it > 0L }

    /** The reminder's time when it is due at this wake (the app is up [LEAD_MS] before it). */
    internal fun reminderDue(now: Long, wakeText: String?): Long? =
        wakeText?.let(::parseRemindAt)?.takeIf { it <= now + LEAD_MS + MIN_STEP_MS }

    /** [reminderDue] of the file as it is now. */
    fun reminderDue(ctx: Context): Long? = reminderDue(System.currentTimeMillis(), readWakeFile(ctx))

    private fun readWakeFile(ctx: Context): String? = try {
        wakeFile(ctx.applicationContext).takeIf { it.isFile }?.readText(Charsets.UTF_8)
    } catch (e: Exception) {
        Log.w(TAG, "wake time not read: ${e.message}")
        null
    }

    /**
     * When the next alarm goes off, `now` and `due` in ms since 1970 (`due` null: nothing due).
     * Exact: [LEAD_MS] before the time. Inexact: early enough that the delay Android may add
     * ([INEXACT_LATE_SHARE] of the wait) still ends before that; the next alarm comes closer.
     * Never later than [CHECK_EVERY_MS] from now, never sooner than [MIN_STEP_MS].
     */
    internal fun triggerAt(now: Long, due: Long?, exact: Boolean): Long {
        val check = now + CHECK_EVERY_MS
        if (due == null) return check
        val target = due - LEAD_MS
        val wait = target - now
        val at = when {
            wait <= MIN_STEP_MS -> now + MIN_STEP_MS
            exact -> target
            else -> now + (wait / (1.0 + INEXACT_LATE_SHARE)).toLong().coerceAtLeast(MIN_STEP_MS)
        }
        return minOf(at, check)
    }

    /** The events that mean a new [WAKE_FILE]: Bageo writes a side file and moves it in its place. */
    internal const val WAKE_FILE_EVENTS = FileObserver.CLOSE_WRITE or FileObserver.MOVED_TO

    /**
     * What [watch]'s observer does with an event in the data folder: [rearm] when it is a new
     * [WAKE_FILE] (not the side file, not another file).
     */
    internal class WakeFileEvents(private val rearm: () -> Unit) {
        fun onEvent(event: Int, path: String?) {
            if (path == WAKE_FILE && (event and WAKE_FILE_EVENTS) != 0) rearm()
        }
    }

    /** When the next alarm goes off, from [WAKE_FILE]'s text (null: no file). */
    internal fun nextAlarmAt(now: Long, wakeText: String?, exact: Boolean): Long =
        triggerAt(now, wakeText?.let(::parseWakeAt), exact)

    @Volatile private var watcher: FileObserver? = null

    fun wakeFile(ctx: Context): File = File(EmbeddedAgent.dataDir(ctx), WAKE_FILE)

    /**
     * The service is up: arm now, and again each time Bageo writes [WAKE_FILE], so a sooner
     * time takes the alarm's place at once (the app may be closed before the alarm already
     * set goes off). Standalone only; one observer per process.
     */
    fun watch(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val app = ctx.applicationContext
        arm(app)
        if (watcher != null) return
        synchronized(this) {
            if (watcher != null) return
            val events = WakeFileEvents { arm(app) }
            watcher = object : FileObserver(EmbeddedAgent.dataDir(app), WAKE_FILE_EVENTS) {
                override fun onEvent(event: Int, path: String?) = events.onEvent(event, path)
            }.also { it.startWatching() }
        }
    }

    /** Set the next alarm from [WAKE_FILE] (it takes the place of the one set before). Standalone only. */
    fun arm(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val app = ctx.applicationContext
        val am = app.getSystemService(AlarmManager::class.java) ?: return
        val text = readWakeFile(app)
        val due = text?.let(::parseWakeAt)
        val exact = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) am.canScheduleExactAlarms() else true
        val now = System.currentTimeMillis()
        val at = nextAlarmAt(now, text, exact)
        val pi = PendingIntent.getBroadcast(
            app,
            0,
            Intent(app, BootReceiver::class.java).setAction(ACTION_WAKE),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        try {
            if (exact) {
                am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
            } else {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
            }
            Log.i(TAG, "next wake in ${(at - now) / 1000}s exact=$exact due_in=${due?.let { (it - now) / 1000 }}s")
        } catch (e: Exception) {
            Log.w(TAG, "wake alarm not set: ${e.message}")
        }
    }
}
