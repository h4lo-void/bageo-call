// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.media.AudioManager
import android.telecom.Call
import android.telecom.DisconnectCause
import android.telephony.TelephonyManager
import android.util.Log

/**
 * Calls the AI must never touch, and how a call ended. The decisions are plain Kotlin so
 * they are tested on a computer; the Android lookups around them only gather the facts.
 *
 * - Emergency: a call this phone dials to an emergency number, a call the network marks
 *   as an emergency call, and a call that comes in while the phone is in emergency
 *   callback mode (the emergency service calling back) are always the owner's own:
 *   never muted, never answered or declined by the AI, and never taken for the agent's
 *   `place_call`.
 * - Internet call: the owner is talking in an app (LINE, WhatsApp…) when a phone call
 *   rings. The AI must not answer it (that would hold or end the owner's call): it rings
 *   for the owner like on any phone.
 */
internal object CallSafety {
    private const val TAG = "CallSafety"

    /**
     * Short numbers that reach emergency services in many countries. Only used when the
     * phone's own emergency list cannot be read.
     */
    private val COMMON_EMERGENCY = setOf(
        "000", "08", "100", "101", "102", "108", "110", "112", "118", "119", "120", "122", "911", "999",
    )

    /** [number] is on the fallback list (`+`, spaces and dashes ignored; service codes never are). */
    fun isCommonEmergencyNumber(number: String): Boolean {
        if (number.any { !(it in '0'..'9' || it == '+' || it == ' ' || it == '-') }) return false
        return number.filter { it in '0'..'9' } in COMMON_EMERGENCY
    }

    /**
     * The owner's own call whatever else is going on: an emergency number dialed from
     * this phone, a call the network says is an emergency call, an incoming call while
     * the phone is in emergency callback mode, or any incoming call within an hour of an
     * emergency call the owner dialed ([afterEmergencyDial], [EmergencyPause]): on 4G/5G
     * the emergency service often calls back as an ordinary call, without the mark.
     */
    fun isOwnersOnly(
        outgoing: Boolean,
        dialedEmergencyNumber: Boolean,
        emergencyCallbackMode: Boolean,
        networkEmergency: Boolean,
        afterEmergencyDial: Boolean = false,
    ): Boolean =
        (outgoing && dialedEmergencyNumber) || emergencyCallbackMode || networkEmergency ||
            (!outgoing && afterEmergencyDial)

    /** A call placed for the agent's `place_call`; an emergency call never is one. */
    fun isAgentCallback(outgoing: Boolean, agentDialPending: Boolean, ownersOnly: Boolean): Boolean =
        outgoing && agentDialPending && !ownersOnly

    /** Android lookups for [isOwnersOnly]; any failure counts as "not an emergency" for that fact only. */
    fun ownersOnlyCall(
        context: Context,
        call: Call,
        outgoing: Boolean,
        number: String,
        afterEmergencyDial: Boolean = false,
    ): Boolean {
        val details = try {
            call.details
        } catch (_: Exception) {
            null
        }
        val callback = try {
            details?.hasProperty(Call.Details.PROPERTY_EMERGENCY_CALLBACK_MODE) == true
        } catch (_: Exception) {
            false
        }
        val network = try {
            details?.hasProperty(Call.Details.PROPERTY_NETWORK_IDENTIFIED_EMERGENCY_CALL) == true
        } catch (_: Exception) {
            false
        }
        val dialed = outgoing && number.isNotBlank() && isEmergencyNumber(context, number)
        return isOwnersOnly(outgoing, dialed, callback, network, afterEmergencyDial)
    }

    /** The phone's own emergency list first (SIM, network, country); the fallback list when it cannot answer. */
    fun isEmergencyNumber(context: Context, number: String): Boolean {
        try {
            val tm = context.getSystemService(TelephonyManager::class.java)
            if (tm != null) return tm.isEmergencyNumber(number)
        } catch (e: Exception) {
            Log.w(TAG, "emergency number check failed: ${e.message}")
        }
        return isCommonEmergencyNumber(number)
    }

    /**
     * Contract B: Telecom's `DisconnectCause` code as its name for `call_end`
     * (`disconnect_cause`); null when there is none or it is unknown (not sent then).
     */
    fun disconnectCauseName(code: Int?): String? = when (code) {
        DisconnectCause.ERROR -> "ERROR"
        DisconnectCause.LOCAL -> "LOCAL"
        DisconnectCause.REMOTE -> "REMOTE"
        DisconnectCause.CANCELED -> "CANCELED"
        DisconnectCause.MISSED -> "MISSED"
        DisconnectCause.REJECTED -> "REJECTED"
        DisconnectCause.BUSY -> "BUSY"
        DisconnectCause.RESTRICTED -> "RESTRICTED"
        DisconnectCause.OTHER -> "OTHER"
        DisconnectCause.CONNECTION_MANAGER_NOT_SUPPORTED -> "CONNECTION_MANAGER_NOT_SUPPORTED"
        DisconnectCause.ANSWERED_ELSEWHERE -> "ANSWERED_ELSEWHERE"
        DisconnectCause.CALL_PULLED -> "CALL_PULLED"
        else -> null
    }

    /**
     * An internet call (LINE, WhatsApp…) is up: the audio mode is the one those apps set,
     * or some app plays or records call audio. [ownSessionUp]: Bageo's own AI call audio
     * is running (it uses the same kind of audio), so it says nothing then.
     */
    fun isInternetCallUp(
        audioMode: Int,
        voicePlaybackActive: Boolean,
        voiceRecordingActive: Boolean,
        ownSessionUp: Boolean,
    ): Boolean {
        if (ownSessionUp) return false
        return audioMode == AudioManager.MODE_IN_COMMUNICATION || voicePlaybackActive || voiceRecordingActive
    }
}
