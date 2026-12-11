// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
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
 *   `place_call`; so is every incoming call within an hour of an emergency call the
 *   owner dialed ([EmergencyPause]).
 */
internal object CallSafety {
    private const val TAG = "CallSafety"

    /**
     * Short numbers that reach emergency services in many countries. Checked as well as
     * the phone's own emergency list, which can miss one (no SIM, a number written with
     * spaces, a list not loaded yet).
     */
    private val COMMON_EMERGENCY = setOf(
        "000", "08", "100", "101", "102", "108", "110", "112", "118", "119", "120", "122", "911", "999",
    )

    /** Written between the digits of a number, ignored when it is checked. */
    private val SEPARATORS = setOf(' ', '\u00A0', '-', '.', '(', ')', '+')

    /**
     * The digits of [number] as 0–9 (full-width, Arabic-Indic and other digits too),
     * separators left out; null when it holds anything else (`*`, `#`, letters: a service
     * code or not a number).
     */
    fun dialDigits(number: String): String? {
        val out = StringBuilder()
        for (c in number) {
            when {
                Character.isDigit(c) -> out.append(Character.digit(c, 10))
                c in SEPARATORS -> {}
                else -> return null
            }
        }
        return out.toString()
    }

    /** [number] is on the fallback list (written any way [dialDigits] reads; service codes never are). */
    fun isCommonEmergencyNumber(number: String): Boolean = dialDigits(number)?.let { it in COMMON_EMERGENCY } == true

    /**
     * A dialed number is an emergency number: the phone's own list says so ([phoneSays];
     * null = it could not tell), or it is on the fallback list. The phone saying "no"
     * does not overrule the list.
     */
    fun isEmergencyDial(phoneSays: Boolean?, number: String): Boolean =
        phoneSays == true || isCommonEmergencyNumber(number)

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

    /**
     * AI mode declines a second call that rings while another is up ([waiting]), but never
     * one the owner must get ([ownersOnly]: an emergency callback, or any call in the hour
     * after an emergency call) and never a call the whitelist merge makes.
     */
    inline fun rejectsAsCallWaiting(
        madeByMerge: Boolean,
        ownersOnly: Boolean,
        aiMode: Boolean,
        waiting: () -> Boolean,
    ): Boolean = !madeByMerge && !ownersOnly && aiMode && waiting()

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

    /** The phone's own emergency list (SIM, network, country), and the fallback list ([isEmergencyDial]). */
    fun isEmergencyNumber(context: Context, number: String): Boolean {
        val phoneSays = try {
            val tm = context.getSystemService(TelephonyManager::class.java)
            if (tm == null) {
                null
            } else {
                // Also as plain digits: the list may not know a number written with spaces.
                tm.isEmergencyNumber(number) ||
                    dialDigits(number)?.takeIf { it.isNotEmpty() && it != number }?.let { tm.isEmergencyNumber(it) } == true
            }
        } catch (e: Exception) {
            Log.w(TAG, "emergency number check failed: ${e.message}")
            null
        }
        return isEmergencyDial(phoneSays, number)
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
}
