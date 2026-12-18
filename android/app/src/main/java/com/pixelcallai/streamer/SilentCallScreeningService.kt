// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Intent
import android.media.AudioManager
import android.os.Build
import android.telecom.Call
import android.telecom.CallScreeningService
import android.util.Log

/**
 * Call Screening role: silence ringtone when possible.
 * Blocklist **disabled** — never reject/disallow; every caller reaches the AI.
 *
 * **AOSP contract (must not throw):** for an *allowed* call
 * (`setDisallowCall(false)`), `setRejectCall` / `setSkipCallLog` /
 * `setSkipNotification` must all be false. Only `setSilenceCall(true)` is
 * valid on allow. Building an illegal [CallResponse] throws
 * `IllegalStateException: Invalid response state for allowed call` and, if
 * uncaught, kills the whole process — including [CallAudioService] when they
 * share a process → no TYPE_TELEPHONY inject after answer.
 *
 * This service runs in process `:screening` (manifest) so a residual crash
 * cannot tear down the streamer; [onScreenCall] is also fail-open try/catch.
 */
class SilentCallScreeningService : CallScreeningService() {
    override fun onScreenCall(callDetails: Call.Details) {
        // Outer try/catch is mandatory: never let screening kill the media path.
        try {
            screenIncoming(callDetails)
        } catch (t: Throwable) {
            Log.e(TAG, "onScreenCall uncaught — fail-open allow", t)
            respondAllowSilent(callDetails, forceDefaults = true)
        }
    }

    private fun screenIncoming(callDetails: Call.Details) {
        val direction = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            callDetails.callDirection
        } else {
            Call.Details.DIRECTION_INCOMING
        }
        Log.i(TAG, "onScreenCall direction=$direction")
        var caller = ""
        try {
            val handle = callDetails.handle?.schemeSpecificPart
            if (!handle.isNullOrBlank()) {
                caller = handle
                Log.i(TAG, "extracted caller_id from screening len=${handle.length}")
            }
        } catch (_: Exception) {
        }

        if (direction != Call.Details.DIRECTION_INCOMING) {
            respondAllowSilent(callDetails, silence = false)
            return
        }

        // This runs in its own process: read the mode file once per call (the switch is
        // made in the main process, so this process's cached copy may be old). The module's
        // own report counts too: a normal phone there rings even when the app's copy is old
        // or cannot be read (screeningSilences).
        val appMode = Prefs.readPhoneModeOrNull(this)
        val moduleMode = PhoneModeManager.settledModuleMode(this)
        if (!screeningSilences(appMode, moduleMode)) {
            // Normal phone mode: the call rings like on any phone. (This app normally
            // no longer holds the screening role then; this covers the moment between.)
            respondAllowSilent(callDetails, silence = false)
            Log.i(TAG, "normal phone mode (app ${appMode ?: "unreadable"}, module ${moduleMode ?: "unknown"}): let the call ring")
            return
        }

        // Call waiting: another call is up. The main process rejects this one. Muting here
        // could mute a call the owner is talking on, and this number must not replace the
        // number of the call in progress.
        if (isAnotherCallUp()) {
            // Muting here could mute a call the owner is talking on.
            respondAllowSilent(callDetails, silence = screeningSilence(anotherCallUp = true))
            Log.i(TAG, "another call is up (call waiting): no mute, no arm")
            return
        }

        // Allow + silence ring. Never skipCallLog / skipNotification on allow
        // (AOSP throws IllegalStateException → process death).
        respondAllowSilent(callDetails, silence = true)
        Log.i(TAG, "screened: silence=true reject=false skipNotification=false (allow-legal)")

        // Standalone: this process never touches the phone's volumes. Its audio guard is
        // separate from the main process's one and never restores, so a ring volume set to
        // zero here stayed zero after the call (and was saved as the "before" value).
        // The call itself is silenced by the response above, and Bageo's phone app does
        // not ring for a call the AI takes.
        if (!BuildConfig.STANDALONE) {
            try {
                LocalAudioGuard(this).silenceRingingCall()
            } catch (e: Exception) {
                Log.w(TAG, "silenceRingingCall: ${e.message}")
            }
        }

        // Arm streamer and signal RINGING early with EXTRA so the agent's answer_plan
        // starts even before TelephonyManager.callState transitions (or on VoWiFi).
        // Intent targets default process CallAudioService (screening is :screening).
        try {
            val i = Intent(this, CallAudioService::class.java)
                .setAction(CallAudioService.ACTION_CALL_RINGING)
            if (caller.isNotBlank()) {
                i.putExtra(CallAudioService.EXTRA_CALLER_ID, caller)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(i)
            } else {
                startService(i)
            }
        } catch (e: Exception) {
            Log.w(TAG, "arm CallAudioService failed: ${e.message}")
        }
    }

    /** A call is already connected or dialing (the audio mode is in-call). */
    private fun isAnotherCallUp(): Boolean = try {
        getSystemService(AudioManager::class.java)?.mode == AudioManager.MODE_IN_CALL
    } catch (_: Exception) {
        false
    }

    /**
     * Single respond path. Allowed-call legal matrix only.
     * @param forceDefaults if true, empty builder (all false) after prior failure
     * @param silence silence ringtone; only used when !forceDefaults
     */
    private fun respondAllowSilent(
        callDetails: Call.Details,
        silence: Boolean = true,
        forceDefaults: Boolean = false,
    ) {
        try {
            val response = if (forceDefaults) {
                CallResponse.Builder().build()
            } else {
                CallResponse.Builder()
                    .setDisallowCall(false)
                    .setRejectCall(false)
                    .setSilenceCall(silence)
                    .setSkipCallLog(false)
                    .setSkipNotification(false)
                    .build()
            }
            respondToCall(callDetails, response)
        } catch (t: Throwable) {
            Log.e(TAG, "respondToCall failed — last-chance empty allow", t)
            try {
                respondToCall(callDetails, CallResponse.Builder().build())
            } catch (t2: Throwable) {
                Log.e(TAG, "last-chance respondToCall failed", t2)
            }
        }
    }

    companion object {
        private const val TAG = "SilentCallScreen"
    }
}

/**
 * Silence flag for an allowed screening response. Call waiting must not silence: muting
 * can mute the call the owner is already talking on.
 */
internal fun screeningSilence(anotherCallUp: Boolean): Boolean = !anotherCallUp
