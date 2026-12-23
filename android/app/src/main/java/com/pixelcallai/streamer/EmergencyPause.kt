// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import com.pixelcallai.streamer.live.NotifyPolicy
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.text.format.DateFormat
import android.util.Log
import androidx.core.app.NotificationCompat
import java.util.Date

/**
 * The time after a call the owner dialed to an emergency number, decided on wall-clock
 * times so it is kept over a restart of the app or the phone. Plain Kotlin (the store is
 * an interface), so it is tested on a computer.
 */
internal class EmergencyPauseState(private val store: Store) {
    /** Where the time of the emergency call is kept; null = none. */
    interface Store {
        var dialedAt: Long?
    }

    /** The owner dialed an emergency number at [now] (ms since 1970). */
    fun onEmergencyDialed(now: Long) {
        store.dialedAt = now
    }

    /** "Resume AI answering": the pause ends at once. */
    fun resume() {
        store.dialedAt = null
    }

    /**
     * Within [WINDOW_MS] of the emergency call. A clock set back a little after the call
     * (the network's time) still counts as within it; a pause that is over is forgotten.
     */
    fun isPaused(now: Long): Boolean {
        val at = store.dialedAt ?: return false
        val paused = now < at + WINDOW_MS && at - now < WINDOW_MS
        if (!paused) store.dialedAt = null
        return paused
    }

    /** When the pause ends (ms since 1970); null when there is none. */
    fun endsAt(now: Long): Long? = if (isPaused(now)) store.dialedAt?.let { it + WINDOW_MS } else null

    companion object {
        /** The owner's emergency call keeps the AI off every incoming call for an hour. */
        const val WINDOW_MS = 60L * 60 * 1000
    }
}

/**
 * Standalone: after the owner dials an emergency number, the emergency service often
 * calls back as an ordinary call (on 4G/5G without the emergency callback mark). For
 * [EmergencyPauseState.WINDOW_MS] every incoming call then rings for the owner: the AI
 * does not answer or decline it, and no list blocks it. The AI does not dial either
 * (errands, call-backs): the line stays free, so the callback never meets a busy line;
 * the agent's calls wait until the pause is over. A notice says until when, with a
 * button that ends the pause early. Kept in device-protected storage.
 */
object EmergencyPause {
    private const val TAG = "EmergencyPause"
    private const val PREFS = "bageo_emergency_pause"
    private const val KEY_DIALED_AT = "dialed_at"
    private const val CHANNEL_ID = "bageo_emergency_pause"
    private const val NOTIF_ID = 47
    const val ACTION_RESUME = "com.pixelcallai.streamer.EMERGENCY_PAUSE_RESUME"

    private fun state(ctx: Context): EmergencyPauseState {
        val prefs = ctx.applicationContext.createDeviceProtectedStorageContext()
            .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        return EmergencyPauseState(object : EmergencyPauseState.Store {
            override var dialedAt: Long?
                get() = prefs.getLong(KEY_DIALED_AT, -1L).takeIf { it >= 0L }
                set(value) {
                    // Written at once: the phone may be stopped right after an emergency call.
                    val edit = prefs.edit()
                    if (value == null) edit.remove(KEY_DIALED_AT) else edit.putLong(KEY_DIALED_AT, value)
                    edit.commit()
                }
        })
    }

    /** The owner dialed an emergency number: every incoming call goes to the owner for an hour. */
    fun onEmergencyDialed(context: Context) {
        if (!BuildConfig.STANDALONE) return
        try {
            state(context).onEmergencyDialed(System.currentTimeMillis())
            Log.w(TAG, "emergency number dialed: AI answering paused for ${EmergencyPauseState.WINDOW_MS / 60_000} min")
        } catch (e: Exception) {
            Log.w(TAG, "emergency pause not saved: ${e.message}")
        }
        showNotice(context)
        CallAudioService.onEmergencyPauseChanged()
    }

    /** When the pause ends (ms since 1970); null when there is none. */
    fun endsAt(context: Context): Long? {
        if (!BuildConfig.STANDALONE) return null
        return try {
            state(context).endsAt(System.currentTimeMillis())
        } catch (_: Exception) {
            null
        }
    }

    /** Within an hour of an emergency call the owner dialed (and not resumed). */
    fun isActive(context: Context): Boolean {
        if (!BuildConfig.STANDALONE) return false
        return try {
            state(context).isPaused(System.currentTimeMillis())
        } catch (_: Exception) {
            false
        }
    }

    /** "Resume AI answering". */
    fun resume(context: Context) {
        try {
            state(context).resume()
        } catch (e: Exception) {
            Log.w(TAG, "emergency pause not cleared: ${e.message}")
        }
        cancelNotice(context)
        Log.i(TAG, "AI answering resumed by the owner")
        CallAudioService.onEmergencyPauseChanged()
    }

    /**
     * Show the notice while the pause lasts (after a restart of the app or the phone too),
     * remove it when there is none. It goes away by itself when the pause ends.
     */
    fun showNotice(context: Context) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        val now = System.currentTimeMillis()
        val ends = try {
            state(ctx).endsAt(now)
        } catch (_: Exception) {
            null
        }
        if (ends == null || !NotifyPolicy.allOn(ctx)) {
            cancelNotice(ctx)
            return
        }
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        try {
            NotifyPolicy.legacyChannel(
                ctx,
                CHANNEL_ID,
                Prefs.localized(ctx).getString(R.string.emergency_pause_channel),
                NotificationManager.IMPORTANCE_DEFAULT,
                silent = true,
            )
            val until = DateFormat.getTimeFormat(ctx).format(Date(ends))
            val resume = PendingIntent.getBroadcast(
                ctx,
                NOTIF_ID,
                Intent(ctx, EmergencyPauseReceiver::class.java).setAction(ACTION_RESUME),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val n = NotificationCompat.Builder(ctx, CHANNEL_ID)
                .setSmallIcon(BageoStatusIcon.ALERT).setColor(BageoStatusIcon.accent(ctx)).addExtras(BageoStatusIcon.extras())
                .setContentTitle(Prefs.localized(ctx).getString(R.string.emergency_pause_title, until))
                .setContentText(Prefs.localized(ctx).getString(R.string.emergency_pause_text))
                .setStyle(NotificationCompat.BigTextStyle().bigText(Prefs.localized(ctx).getString(R.string.emergency_pause_text)))
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setSilent(true)
                .setTimeoutAfter((ends - now).coerceAtLeast(1L))
                .addAction(android.R.drawable.ic_menu_revert, Prefs.localized(ctx).getString(R.string.emergency_pause_resume), resume)
                .build()
            nm.notify(NOTIF_ID, n)
        } catch (e: Exception) {
            Log.w(TAG, "emergency pause notice failed: ${e.message}")
        }
    }

    private fun cancelNotice(context: Context) {
        try {
            context.getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
        } catch (_: Exception) {
        }
    }
}

/** "Resume AI answering" on the notice shown after an emergency call. */
class EmergencyPauseReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action == EmergencyPause.ACTION_RESUME) EmergencyPause.resume(context)
    }
}
