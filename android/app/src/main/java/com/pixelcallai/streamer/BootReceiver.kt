// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log

/**
 * Start the service after a reboot, in both modes. In AI mode it answers calls; in
 * normal phone mode it only keeps the connection to the agent (for the web console's
 * mode switch) and leaves calls alone.
 *
 * Standalone: also the [WakeAlarm] that starts the app again before a scheduled AI
 * errand or a call-back is due (it is armed again each time). A reminder text to a caller
 * starts the service of a normal phone for that text only.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        val wake = action == WakeAlarm.ACTION_WAKE
        if (action != Intent.ACTION_BOOT_COMPLETED &&
            action != Intent.ACTION_LOCKED_BOOT_COMPLETED &&
            action != Intent.ACTION_MY_PACKAGE_REPLACED &&
            !wake
        ) {
            return
        }
        WakeAlarm.arm(context)
        if (wake && !BuildConfig.STANDALONE) return
        // A normal phone: the service only for a reminder text that is due.
        val remindAt = if (wake) WakeAlarm.reminderDue(context) else null
        if (remindAt != null && PhoneModeManager.reconcileLocalMirror(context) == Prefs.PHONE_MODE_NORMAL) {
            val svc = Intent(context, CallAudioService::class.java)
                .setAction(CallAudioService.ACTION_REMIND)
                .putExtra(CallAudioService.EXTRA_REMIND_AT, remindAt)
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    context.startForegroundService(svc)
                } else {
                    context.startService(svc)
                }
                Log.i(TAG, "wake: reminder text due, service started for it")
            } catch (e: Exception) {
                Log.e(TAG, "wake: reminder start failed: ${e.message}")
            }
            return
        }
        // The Bageo inside this app is up already: nothing to start.
        if (wake && EmbeddedAgent.status().running) {
            Log.i(TAG, "wake: Bageo is running")
            return
        }
        val mode = PhoneModeManager.reconcileLocalMirror(context)
        if (BuildConfig.STANDALONE && mode == Prefs.PHONE_MODE_NORMAL) {
            Log.i(TAG, "${if (wake) "wake" else "boot"}: standalone normal phone mode — leave service stopped")
            return
        }
        val svc = Intent(context, CallAudioService::class.java).setAction(CallAudioService.ACTION_START)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(svc)
            } else {
                context.startService(svc)
            }
            Log.i(TAG, "${if (wake) "wake" else "boot"}: started CallAudioService mode=${Prefs.phoneMode(context)}")
        } catch (e: Exception) {
            Log.e(TAG, "${if (wake) "wake" else "boot"} arm failed: ${e.message}")
        }
    }

    companion object {
        private const val TAG = "BootReceiver"
    }
}
