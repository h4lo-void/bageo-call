// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import org.json.JSONObject
import java.io.File

/**
 * Standalone: Android may close the app, and with it the Bageo inside it, so a scheduled
 * AI errand or a call-back would not go out on time. Bageo writes the next moment it must
 * be running to `wake_at.json` in its data folder; this alarm starts the app again before
 * that moment ([BootReceiver] handles [ACTION_WAKE]), and every [CHECK_EVERY_MS] anyway,
 * to see a time added since.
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

    /** The time in [WAKE_FILE] (ms since 1970), or null when nothing is due or it cannot be read. */
    internal fun parseWakeAt(text: String): Long? =
        try {
            val obj = JSONObject(text)
            if (obj.isNull("at_ms")) null else obj.optLong("at_ms", -1L).takeIf { it > 0L }
        } catch (_: Exception) {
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

    fun wakeFile(ctx: Context): File = File(EmbeddedAgent.dataDir(ctx), WAKE_FILE)

    /** Set the next alarm from [WAKE_FILE]. Standalone only. */
    fun arm(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val app = ctx.applicationContext
        val am = app.getSystemService(AlarmManager::class.java) ?: return
        val due = try {
            wakeFile(app).takeIf { it.isFile }?.readText(Charsets.UTF_8)?.let(::parseWakeAt)
        } catch (e: Exception) {
            Log.w(TAG, "wake time not read: ${e.message}")
            null
        }
        val exact = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) am.canScheduleExactAlarms() else true
        val now = System.currentTimeMillis()
        val at = triggerAt(now, due, exact)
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
