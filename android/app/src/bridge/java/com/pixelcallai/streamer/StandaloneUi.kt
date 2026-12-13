// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.Manifest
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.webkit.JavascriptInterface
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

/**
 * No-op stub for the `bridge` flavor; the full hybrid UI implementation lives in
 * `src/standalone/java/.../StandaloneUi.kt`.
 */
@Suppress("UNUSED_PARAMETER")
class StandaloneUi(private val activity: Activity) {
    fun onCreate(savedInstanceState: Bundle?) {}
    fun onNewIntent(intent: Intent) {}
    fun onConfigurationChanged() {}
    fun onStart() {}
    fun onStop() {}
    fun onResume() {}
    fun onPause() {}
    fun onDestroy() {}
    fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {}
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {}
    fun onBackPressed(): Boolean = false

    private fun isLocalConsoleUri(uri: Uri): Boolean {
        val scheme = uri.scheme?.lowercase().orEmpty()
        val host = uri.host?.lowercase().orEmpty()
        val port = uri.port
        if (host.isEmpty()) return true
        if (host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]") return true
        return scheme == "https" && host == CONSOLE_HOST && (port == -1 || port == 443)
    }

    private fun cancelUpdateNotice(ctx: Context) {
        try {
            ctx.getSystemService(NotificationManager::class.java)?.cancel(NOTIF_UPDATE_ID)
        } catch (_: Exception) {
        }
    }

    private fun postUpdateNotice(ctx: Context, body: String, batchId: String) {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        if (!nm.areNotificationsEnabled()) return
        val prefs = ctx.applicationContext.createDeviceProtectedStorageContext()
            .getSharedPreferences(UPDATE_NOTICE_PREFS, Context.MODE_PRIVATE)
        if (batchId.isNotEmpty()) {
            val lastBatch = prefs.getString(KEY_UPDATE_LAST_BATCH, null)
            val dismissedBatch = prefs.getString(KEY_UPDATE_DISMISSED_BATCH, null)
            if (batchId == lastBatch || batchId == dismissedBatch) return
        }
        try {
            val lc = Prefs.localized(ctx)
            val channel = NotificationChannel(
                UPDATE_CHANNEL_ID,
                lc.getString(R.string.sa_update_channel),
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                setSound(null, null)
                enableVibration(false)
                setShowBadge(false)
            }
            nm.createNotificationChannel(channel)
            val openIntent = Intent(ctx, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            }
            val openPi = PendingIntent.getActivity(
                ctx,
                REQ_UPDATE_OPEN,
                openIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val deleteIntent = Intent(ctx, UpdateNoticeDismissReceiver::class.java).apply {
                action = ACTION_UPDATE_NOTICE_DISMISSED
                putExtra(EXTRA_UPDATE_BATCH_ID, batchId)
            }
            val deletePi = PendingIntent.getBroadcast(
                ctx,
                REQ_UPDATE_DISMISS,
                deleteIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val notification = NotificationCompat.Builder(ctx, UPDATE_CHANNEL_ID)
                .setSmallIcon(BageoStatusIcon.NORMAL)
                .setContentTitle(lc.getString(R.string.app_name))
                .setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setSilent(true)
                .setOnlyAlertOnce(true)
                .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
                .setAutoCancel(true)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setContentIntent(openPi)
                .setDeleteIntent(deletePi)
                .build()
            nm.notify(NOTIF_UPDATE_ID, notification)
            if (batchId.isNotEmpty()) {
                prefs.edit().putString(KEY_UPDATE_LAST_BATCH, batchId).apply()
            }
        } catch (e: Exception) {
            Log.w(TAG, "update notice failed: ${e.message}")
        }
    }

    private fun truncateGraphemes(raw: String, max: Int): String {
        // No control characters, and never more than 16 UTF-16 units per letter allowed in all.
        val s = raw.filterNot { Character.isISOControl(it) }.take(max * 16)
            .let { if (it.isNotEmpty() && it.last().isHighSurrogate()) it.dropLast(1) else it }.trim()
        if (s.isEmpty() || max <= 0) return ""
        val it = android.icu.text.BreakIterator.getCharacterInstance()
        it.setText(s)
        var end = 0
        var count = 0
        while (count < max) {
            val next = it.next()
            if (next == android.icu.text.BreakIterator.DONE) return s
            end = next
            count++
        }
        if (it.next() == android.icu.text.BreakIterator.DONE) return s
        return s.substring(0, end)
    }

    @Suppress("unused")
    inner class MobileAppJsBridge {
        /** A web address (calendar, update page) opened in the phone's browser. */
        @JavascriptInterface
        fun openExternal(url: String) {
            val uri = try {
                Uri.parse(url.trim())
            } catch (_: Exception) {
                null
            } ?: return
            val scheme = uri.scheme?.lowercase().orEmpty()
            // Only a real web site over https.
            if (scheme != "https" || uri.host.isNullOrEmpty() || isLocalConsoleUri(uri)) return
            activity.runOnUiThread {
                try {
                    activity.startActivity(Intent(Intent.ACTION_VIEW, uri))
                } catch (e: Exception) {
                    Log.w(TAG, "openExternal failed: ${e.message}")
                }
            }
        }

        /** Post or cancel the quiet system update notice for [batchId] (blank [text] cancels). */
        @JavascriptInterface
        fun setUpdateNotice(text: String?, batchId: String?) {
            val body = truncateGraphemes(text.orEmpty(), UPDATE_TEXT_MAX_GRAPHEMES)
            // The page's ids joined by commas; anything else is not a batch this app keeps.
            val cleanBatch = batchId.orEmpty().trim().takeIf { it.length <= 512 && it.all { c -> c in 'a'..'z' || c in '0'..'9' || c in "@._,-" } }.orEmpty()
            if (body.isEmpty()) {
                cancelUpdateNotice(activity)
                return
            }
            postUpdateNotice(activity, body, cleanBatch)
        }

        /** Current Android app version name (`BuildConfig.VERSION_NAME`). */
        @JavascriptInterface
        fun appVersion(): String = BuildConfig.VERSION_NAME
    }

    companion object {
        const val ENABLED = false
        fun wrapContext(base: Context): Context = base

        private const val TAG = "StandaloneUi"
        private const val CONSOLE_HOST = "appassets.androidplatform.net"
        private const val UPDATE_CHANNEL_ID = "bageo_updates"
        private const val NOTIF_UPDATE_ID = 49
        private const val REQ_UPDATE_OPEN = 49
        private const val REQ_UPDATE_DISMISS = 50
        private const val UPDATE_TEXT_MAX_GRAPHEMES = 200
        internal const val UPDATE_NOTICE_PREFS = "bageo_update_notice"
        internal const val KEY_UPDATE_LAST_BATCH = "last_batch_id"
        internal const val KEY_UPDATE_DISMISSED_BATCH = "dismissed_batch_id"
        internal const val ACTION_UPDATE_NOTICE_DISMISSED = "com.pixelcallai.streamer.UPDATE_NOTICE_DISMISSED"
        internal const val EXTRA_UPDATE_BATCH_ID = "batch_id"
    }
}

/** Records a swiped-away update notice so the same batch does not re-notify on the next open. */
class UpdateNoticeDismissReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != StandaloneUi.ACTION_UPDATE_NOTICE_DISMISSED) return
        val batchId = intent.getStringExtra(StandaloneUi.EXTRA_UPDATE_BATCH_ID)?.trim().orEmpty()
        if (batchId.isEmpty()) return
        context.applicationContext.createDeviceProtectedStorageContext()
            .getSharedPreferences(StandaloneUi.UPDATE_NOTICE_PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(StandaloneUi.KEY_UPDATE_DISMISSED_BATCH, batchId)
            .apply()
    }
}
